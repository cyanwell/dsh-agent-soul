use crate::models::{GraphTopologyEdge, GraphTopologyNode, GraphTopologyResponse};
use crate::panels::{StarMapState, StarMapViewMode, StarRelationKind};
use crate::theme::{active_palette, palette};
use egui::{
    pos2, vec2, Color32, CornerRadius, CursorIcon, FontId, Pos2, Rect, Response, Sense, Stroke,
    StrokeKind, Ui,
};
use std::collections::HashMap;
use std::f32::consts::{PI, TAU};

// ════════════════════════════════════════════════════════════════════════════
// 子页 2：60FPS 交互式 3D 天文记忆星图画布 (`EchoSubTab::StarMap`)
// ════════════════════════════════════════════════════════════════════════════

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StarNodeClass {
    MoAnchor,
    Dsh,
    Antigravity,
    NativeOther,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StarMagnitude {
    /// 一等亮星（枢纽/锚点）：核心 4.6px，外晕 r*1.9，alpha <= 24，选中/悬停展开十字星芒
    First,
    /// 二等星：核心 3.1px，外晕 r*1.6，alpha <= 18
    Second,
    /// 三等伴星：核心 2.0px，无厚重光晕
    Third,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct ProjectedStar {
    pub index: usize,
    pub screen: Pos2,
    pub depth_z: f32,
    #[allow(dead_code)]
    pub persp: f32,
    pub radius: f32,
}

/// 零分配大小写不敏感子串匹配（`needle_lower` 必须已预先转小写）。
/// - 当 `needle_lower` 为纯 ASCII 时，利用 UTF-8 自同步特性直接走字节窗口快路径（对含 CJK 文本同样 100% 合法，全程 0 堆分配）；
/// - 当 `needle_lower` 含非 ASCII 字符时，流式 Unicode 折叠比较，全程 0 堆分配。
pub(crate) fn contains_case_insensitive(haystack: &str, needle_lower: &str) -> bool {
    let nb = needle_lower.as_bytes();
    if nb.is_empty() {
        return true;
    }
    if needle_lower.is_ascii() {
        let hb = haystack.as_bytes();
        let nlen = nb.len();
        if nlen > hb.len() {
            return false;
        }
        return hb.windows(nlen).any(|w| w.eq_ignore_ascii_case(nb));
    }
    let Some(first_nc) = needle_lower.chars().next() else {
        return true;
    };
    let rest_needle = needle_lower.chars().skip(1);
    for (start, ch) in haystack.char_indices() {
        let mut ch_lower = ch.to_lowercase();
        let Some(first_hc) = ch_lower.next() else {
            continue;
        };
        if first_hc != first_nc {
            continue;
        }
        let Some(after) = haystack.get(start + ch.len_utf8()..) else {
            return rest_needle.clone().next().is_none() && ch_lower.next().is_none();
        };
        let mut h_iter = ch_lower.chain(after.chars().flat_map(|c| c.to_lowercase()));
        if rest_needle.clone().all(|nc| h_iter.next() == Some(nc)) {
            return true;
        }
    }
    false
}

/// 分类星图节点平台/锚点归属（用于平台拓扑视图分层与星点主色，零堆分配）。
pub(crate) fn classify_star_node(node: &GraphTopologyNode) -> StarNodeClass {
    let k = node.kind.trim();
    let s = node.source.trim();
    if k.eq_ignore_ascii_case("mo")
        || k.eq_ignore_ascii_case("mo_anchor")
        || s.eq_ignore_ascii_case("mo")
        || node.ptr.starts_with("墨:")
    {
        StarNodeClass::MoAnchor
    } else if contains_case_insensitive(s, "dsh") {
        StarNodeClass::Dsh
    } else if contains_case_insensitive(s, "antigravity") || contains_case_insensitive(s, "agy") {
        StarNodeClass::Antigravity
    } else {
        StarNodeClass::NativeOther
    }
}

pub(super) fn star_class_color(class: StarNodeClass) -> Color32 {
    let tp = active_palette();
    match class {
        StarNodeClass::MoAnchor => StarRelationKind::MoAnchor.color(),
        StarNodeClass::Dsh => tp.semantic_info,
        StarNodeClass::Antigravity => StarRelationKind::CoEntity.color(),
        StarNodeClass::NativeOther => StarRelationKind::SemanticBridge.color(),
    }
}

pub(super) fn classify_star_magnitude(node: &GraphTopologyNode, class: StarNodeClass) -> StarMagnitude {
    if class == StarNodeClass::MoAnchor
        || node.is_primary_chain
        || node.degree >= 5
        || node.calls >= 5
        || node.active_pulse > 0.35
    {
        StarMagnitude::First
    } else if node.degree >= 2 || node.calls >= 2 || node.active_pulse > 0.05 {
        StarMagnitude::Second
    } else {
        StarMagnitude::Third
    }
}

/// 零耦合推算每个节点的主关系类别：
/// 1) 优先读取后端返回的 `primary_relation`；
/// 2) 其次真《墨》锚点节点归入 `MoAnchor`；
/// 3) 其次读取后端 `relation_counts` 按语义加权择优（抑制高频 `adjacent` 淹没语义关系）；
/// 4) 否则直接扫描 `edges` 自行推算，100% 兼容旧后端！
pub(crate) fn infer_node_primary_relations(
    nodes: &[GraphTopologyNode],
    edges: &[GraphTopologyEdge],
) -> Vec<StarRelationKind> {
    // 语义优先权重（对非《墨》节点，优先突出语义桥/推理链/共现归属，避免全部吸回核心环）
    const SEMANTIC_WEIGHTS: [f32; 5] = [3.2, 5.4, 4.4, 4.8, 0.55];

    let n = nodes.len();
    let mut id_to_idx: HashMap<&str, usize> = HashMap::with_capacity(n);
    for (i, node) in nodes.iter().enumerate() {
        id_to_idx.insert(node.id.as_str(), i);
    }

    let mut edge_scores: Vec<[f32; 5]> = vec![[0.0; 5]; n];
    for e in edges {
        let rk = StarRelationKind::from_str_lossy(&e.kind);
        let w = (e.weight as f32).clamp(0.4, 2.5);
        if let Some(&ia) = id_to_idx.get(e.src.as_str()) {
            edge_scores[ia][rk.index()] += w;
        }
        if let Some(&ib) = id_to_idx.get(e.dst.as_str()) {
            edge_scores[ib][rk.index()] += w;
        }
    }

    let pick_best = |raw_scores: [f32; 5]| -> Option<StarRelationKind> {
        let mut best_idx: Option<usize> = None;
        let mut best_val = 0.0_f32;
        for i in 0..5 {
            let v = raw_scores[i] * SEMANTIC_WEIGHTS[i];
            if v > best_val {
                best_val = v;
                best_idx = Some(i);
            }
        }
        best_idx.map(|i| StarRelationKind::ALL[i])
    };

    let mut out = Vec::with_capacity(n);
    for (i, node) in nodes.iter().enumerate() {
        // 1. 优先采用后端显式给出的 primary_relation
        if let Some(rk) = node
            .primary_relation
            .as_deref()
            .and_then(StarRelationKind::from_str_opt)
        {
            out.push(rk);
            continue;
        }

        // 2. 真《墨》锚点节点归入核心《墨》星环
        if classify_star_node(node) == StarNodeClass::MoAnchor {
            out.push(StarRelationKind::MoAnchor);
            continue;
        }

        // 3. 若后端提供 relation_counts，按语义加权择优
        if !node.relation_counts.is_empty() {
            let mut counts_arr = [0.0_f32; 5];
            for (k, &c) in &node.relation_counts {
                let rk = StarRelationKind::from_str_lossy(k);
                counts_arr[rk.index()] += c as f32;
            }
            if let Some(rk) = pick_best(counts_arr) {
                out.push(rk);
                continue;
            }
        }

        // 4. 从采样 edges 自行推算
        if let Some(rk) = pick_best(edge_scores[i]) {
            out.push(rk);
            continue;
        }

        // 5. 孤立节点兜底归类
        if node.is_primary_chain {
            out.push(StarRelationKind::BlockChain);
        } else if node.kind.eq_ignore_ascii_case("summary") {
            out.push(StarRelationKind::SemanticBridge);
        } else {
            out.push(StarRelationKind::Adjacent);
        }
    }
    out
}

fn fnv1a_hash_str(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

pub(crate) fn topology_fingerprint(nodes: &[GraphTopologyNode], edges: &[GraphTopologyEdge]) -> u64 {
    fn mix(hash: &mut u64, value: u64) {
        *hash ^= value;
        *hash = hash.wrapping_mul(0x100000001b3);
    }
    fn mix_str(hash: &mut u64, value: &str) {
        mix(hash, value.len() as u64);
        for byte in value.as_bytes() {
            mix(hash, *byte as u64);
        }
    }
    let mut h = 0xcbf29ce484222325;
    mix(&mut h, nodes.len() as u64);
    mix(&mut h, edges.len() as u64);
    for node in nodes {
        mix_str(&mut h, &node.id);
        mix_str(&mut h, &node.kind);
        mix_str(&mut h, &node.source);
        mix_str(&mut h, &node.ptr);
        mix(&mut h, node.degree as u64);
        mix(&mut h, node.calls);
        mix(&mut h, node.is_primary_chain as u64);
        if let Some(relation) = node.primary_relation.as_deref() {
            mix_str(&mut h, relation);
        } else {
            mix(&mut h, u64::MAX);
        }
        let mut relation_counts = node.relation_counts.iter().collect::<Vec<_>>();
        relation_counts.sort_unstable_by(|left, right| left.0.cmp(right.0));
        for (relation, count) in relation_counts {
            mix_str(&mut h, relation);
            mix(&mut h, *count as u64);
        }
    }
    for edge in edges {
        mix_str(&mut h, &edge.src);
        mix_str(&mut h, &edge.dst);
        mix_str(&mut h, &edge.kind);
        mix(&mut h, edge.weight.to_bits());
        mix(&mut h, edge.cross_session as u64);
        mix(&mut h, edge.cross_platform as u64);
        if let Some(value) = edge.src_sid.as_deref() {
            mix_str(&mut h, value);
        }
        if let Some(value) = edge.src_node_id.as_deref() {
            mix_str(&mut h, value);
        }
        if let Some(value) = edge.dst_sid.as_deref() {
            mix_str(&mut h, value);
        }
        if let Some(value) = edge.dst_node_id.as_deref() {
            mix_str(&mut h, value);
        }
    }
    h
}

const BARNES_HUT_THRESHOLD: usize = 180;
const OCTREE_LEAF_CAPACITY: usize = 8;
const OCTREE_MAX_DEPTH: usize = 18;
const BARNES_HUT_THETA: f32 = 0.58;
const REPULSION_CUTOFF_SQ: f32 = 0.42;
const SAME_GROUP_BOOST_SQ: f32 = 0.16;
const REPULSION_RADIUS_SQ: f32 = REPULSION_CUTOFF_SQ - 0.012;
const SAME_GROUP_BOOST_RADIUS_SQ: f32 = SAME_GROUP_BOOST_SQ - 0.012;

struct OctreeNode {
    center: [f32; 3],
    half: f32,
    count: usize,
    center_of_mass: [f32; 3],
    children: [Option<Box<OctreeNode>>; 8],
    points: Vec<usize>,
}

impl OctreeNode {
    fn new(center: [f32; 3], half: f32) -> Self {
        Self {
            center,
            half,
            count: 0,
            center_of_mass: [0.0; 3],
            children: std::array::from_fn(|_| None),
            points: Vec::with_capacity(OCTREE_LEAF_CAPACITY),
        }
    }

    fn insert(&mut self, positions: &[[f32; 3]], point_index: usize, depth: usize) {
        let point = positions[point_index];
        self.count += 1;
        let count = self.count as f32;
        for axis in 0..3 {
            self.center_of_mass[axis] += (point[axis] - self.center_of_mass[axis]) / count;
        }

        let leaf = self.children.iter().all(Option::is_none);
        if leaf && (self.points.len() < OCTREE_LEAF_CAPACITY || depth >= OCTREE_MAX_DEPTH) {
            self.points.push(point_index);
            return;
        }
        if leaf {
            let existing = std::mem::take(&mut self.points);
            for old_index in existing {
                self.insert_into_child(positions, old_index, depth);
            }
        }
        self.insert_into_child(positions, point_index, depth);
    }

    fn insert_into_child(&mut self, positions: &[[f32; 3]], point_index: usize, depth: usize) {
        let point = positions[point_index];
        let mut child_index = 0usize;
        for axis in 0..3 {
            if point[axis] >= self.center[axis] {
                child_index |= 1 << axis;
            }
        }
        let child_half = self.half * 0.5;
        let child = self.children[child_index].get_or_insert_with(|| {
            let mut center = self.center;
            for axis in 0..3 {
                center[axis] += if child_index & (1 << axis) == 0 {
                    -child_half
                } else {
                    child_half
                };
            }
            Box::new(Self::new(center, child_half))
        });
        child.insert(positions, point_index, depth + 1);
    }

    fn accumulate_repulsion(
        &self,
        query: [f32; 3],
        query_index: usize,
        same_group: bool,
        positions: &[[f32; 3]],
        force: &mut [f32; 3],
    ) {
        if self.count == 0 {
            return;
        }
        let leaf = self.children.iter().all(Option::is_none);
        if leaf {
            for &source_index in &self.points {
                if source_index == query_index {
                    continue;
                }
                let dx = query[0] - positions[source_index][0];
                let dy = query[1] - positions[source_index][1];
                let dz = query[2] - positions[source_index][2];
                let distance_sq = dx * dx + dy * dy + dz * dz + 0.012;
                if distance_sq < REPULSION_CUTOFF_SQ {
                    let boost = if same_group && distance_sq < SAME_GROUP_BOOST_SQ {
                        1.55
                    } else {
                        1.0
                    };
                    let scale = (0.0085 * boost) / distance_sq;
                    force[0] += dx * scale;
                    force[1] += dy * scale;
                    force[2] += dz * scale;
                }
            }
            return;
        }

        let dx = query[0] - self.center_of_mass[0];
        let dy = query[1] - self.center_of_mass[1];
        let dz = query[2] - self.center_of_mass[2];
        let distance_sq = dx * dx + dy * dy + dz * dz;
        let distance = distance_sq.sqrt();
        let radius = self.half * 1.732_050_8;
        let contains_query = (0..3).all(|axis| {
            query[axis] >= self.center[axis] - self.half
                && query[axis] <= self.center[axis] + self.half
        });
        if !contains_query
            && distance - radius >= REPULSION_RADIUS_SQ.sqrt()
        {
            return;
        }

        let fully_inside_cutoff = distance + radius < REPULSION_RADIUS_SQ.sqrt();
        let boost = if same_group {
            if distance + radius < SAME_GROUP_BOOST_RADIUS_SQ.sqrt() {
                Some(1.55)
            } else if distance - radius >= SAME_GROUP_BOOST_RADIUS_SQ.sqrt() {
                Some(1.0)
            } else {
                None
            }
        } else {
            Some(1.0)
        };
        if !contains_query
            && fully_inside_cutoff
            && boost.is_some()
            && distance > 1.0e-6
            && radius / distance < BARNES_HUT_THETA
        {
            let scale = (0.0085 * boost.unwrap_or(1.0) * self.count as f32)
                / (distance_sq + 0.012);
            force[0] += dx * scale;
            force[1] += dy * scale;
            force[2] += dz * scale;
            return;
        }
        for child in self.children.iter().flatten() {
            child.accumulate_repulsion(query, query_index, same_group, positions, force);
        }
    }
}

fn build_relation_octrees(
    positions: &[[f32; 3]],
    node_groups: &[usize],
) -> [Option<Box<OctreeNode>>; 5] {
    let mut min_bounds = [[f32::INFINITY; 3]; 5];
    let mut max_bounds = [[f32::NEG_INFINITY; 3]; 5];
    let mut counts = [0usize; 5];
    for (index, point) in positions.iter().enumerate() {
        let group = node_groups[index].min(4);
        counts[group] += 1;
        for axis in 0..3 {
            min_bounds[group][axis] = min_bounds[group][axis].min(point[axis]);
            max_bounds[group][axis] = max_bounds[group][axis].max(point[axis]);
        }
    }
    let mut trees: [Option<Box<OctreeNode>>; 5] = std::array::from_fn(|_| None);
    for group in 0..5 {
        if counts[group] == 0 {
            continue;
        }
        let mut center = [0.0; 3];
        let mut half = 1.0e-4_f32;
        for axis in 0..3 {
            center[axis] = (min_bounds[group][axis] + max_bounds[group][axis]) * 0.5;
            half = half.max((max_bounds[group][axis] - min_bounds[group][axis]) * 0.500_001);
        }
        trees[group] = Some(Box::new(OctreeNode::new(center, half)));
    }
    for (index, point_group) in node_groups.iter().copied().enumerate() {
        if let Some(tree) = trees[point_group.min(4)].as_mut() {
            tree.insert(positions, index, 0);
        }
    }
    trees
}

/// 确定性 3D 天文星图布局默认入口（默认走「关系星座视图」，保留旧签名以兼容单测与调用方）。
#[allow(dead_code)]
pub(crate) fn compute_starmap_layout(
    nodes: &[GraphTopologyNode],
    edges: &[GraphTopologyEdge],
) -> Vec<[f32; 3]> {
    let primary_rels = infer_node_primary_relations(nodes, edges);
    compute_starmap_layout_for_mode(
        nodes,
        edges,
        StarMapViewMode::RelationConstellation,
        &primary_rels,
    )
}

/// 双视角 3D 球面分层力导布局器：
/// - 「关系星座视图」：按 5 大关系类别划分 5 个天球星区（半径 0.42..1.28）+ 28 轮增强斥力松弛，彻底消除中心堆叠毛球；
/// - 「平台拓扑视图」：按来源平台（MoAnchor / DSH / Antigravity / Native）清晰分区舒展。
pub(crate) fn compute_starmap_layout_for_mode(
    nodes: &[GraphTopologyNode],
    edges: &[GraphTopologyEdge],
    mode: StarMapViewMode,
    primary_rels: &[StarRelationKind],
) -> Vec<[f32; 3]> {
    let n = nodes.len();
    if n == 0 {
        return Vec::new();
    }

    let mut pos: Vec<[f32; 3]> = Vec::with_capacity(n);
    let mut anchor_pos: Vec<[f32; 3]> = Vec::with_capacity(n);
    let mut target_r_bounds: Vec<(f32, f32)> = Vec::with_capacity(n);
    let mut is_true_mo: Vec<bool> = Vec::with_capacity(n);
    let mut id_to_idx: HashMap<&str, usize> = HashMap::with_capacity(n);

    // 预统计各分区节点总数与组内序号，采用均匀黄金格点铺开避免同区扎堆
    let mut group_counts = [0usize; 5];
    let mut node_group = vec![0usize; n];
    let mut node_local_idx = vec![0usize; n];

    for (i, node) in nodes.iter().enumerate() {
        id_to_idx.insert(node.id.as_str(), i);
        let class = classify_star_node(node);
        is_true_mo.push(class == StarNodeClass::MoAnchor);
        let g = match mode {
            StarMapViewMode::RelationConstellation => primary_rels
                .get(i)
                .copied()
                .unwrap_or(StarRelationKind::Adjacent)
                .index(),
            StarMapViewMode::PlatformTopology => match class {
                StarNodeClass::MoAnchor => 0,
                StarNodeClass::Dsh => 1,
                StarNodeClass::Antigravity => 2,
                StarNodeClass::NativeOther => 3,
            },
        };
        node_group[i] = g;
        node_local_idx[i] = group_counts[g];
        group_counts[g] += 1;
    }

    let golden_ratio_frac = 0.618_034_f32;
    for (i, node) in nodes.iter().enumerate() {
        let g = node_group[i];
        let local_i = node_local_idx[i];
        let g_total = group_counts[g].max(1) as f32;
        let frac = (local_i as f32 + 0.5) / g_total;
        let gold_u = (local_i as f32 * golden_ratio_frac).fract();

        let h = fnv1a_hash_str(&node.id);
        let jitter_a = ((h & 0xFFFF) as f32 / 65535.0) - 0.5;
        let jitter_b = (((h >> 16) & 0xFFFF) as f32 / 65535.0) - 0.5;
        let jitter_c = (((h >> 32) & 0xFFFF) as f32 / 65535.0) - 0.5;
        let deg_pull = (node.degree as f32 / 14.0).clamp(0.0, 1.0);

        let (theta, y_unit, base_r, r_min, r_max) = match mode {
            StarMapViewMode::RelationConstellation => {
                let rel = StarRelationKind::ALL[g];
                match rel {
                    StarRelationKind::MoAnchor => {
                        // 北天拱极核心星环：半径 0.42..0.62 均匀环形展开，彻底告别 0.22 小球毛球
                        let th = frac * TAU + jitter_a * 0.14;
                        let (r, rmin, rmax) = if is_true_mo[i] {
                            let tier = (local_i % 3) as f32 * 0.042;
                            let rr = (0.43 + tier + jitter_c.abs() * 0.032).clamp(0.42, 0.55);
                            (rr, 0.41, 0.56)
                        } else {
                            let rr = (0.57 + jitter_c.abs() * 0.05).clamp(0.56, 0.63);
                            (rr, 0.56, 0.64)
                        };
                        let y_ring = (0.20 + 0.22 * (th * 2.0 + 0.4).sin() + jitter_b * 0.16)
                            .clamp(-0.26, 0.58);
                        (th, y_ring, r, rmin, rmax)
                    }
                    StarRelationKind::SemanticBridge => {
                        // 东天扇区（0 deg ~ 90 deg，留边界缓冲 7 deg ~ 83 deg），半径 0.68..1.18
                        let th = 0.12 + frac * (PI * 0.5 - 0.24) + jitter_a * 0.08;
                        let r = (0.72 + (1.0 - deg_pull * 0.55) * 0.36 + (gold_u - 0.5) * 0.16)
                            .clamp(0.68, 1.18);
                        let y_u =
                            ((gold_u * 2.0 - 1.0) * 0.54 + jitter_b * 0.14).clamp(-0.62, 0.62);
                        (th, y_u, r, 0.66, 1.20)
                    }
                    StarRelationKind::CoEntity => {
                        // 南天扇区（90 deg ~ 180 deg），半径 0.68..1.18
                        let th = PI * 0.5 + 0.12 + frac * (PI * 0.5 - 0.24) + jitter_a * 0.08;
                        let r = (0.72 + (1.0 - deg_pull * 0.55) * 0.36 + (gold_u - 0.5) * 0.16)
                            .clamp(0.68, 1.18);
                        let y_u =
                            ((gold_u * 2.0 - 1.0) * 0.54 + jitter_b * 0.14).clamp(-0.62, 0.62);
                        (th, y_u, r, 0.66, 1.20)
                    }
                    StarRelationKind::BlockChain => {
                        // 西天扇区（180 deg ~ 270 deg），半径 0.68..1.18
                        let th = PI + 0.12 + frac * (PI * 0.5 - 0.24) + jitter_a * 0.08;
                        let r = (0.72 + (1.0 - deg_pull * 0.55) * 0.36 + (gold_u - 0.5) * 0.16)
                            .clamp(0.68, 1.18);
                        let y_u =
                            ((gold_u * 2.0 - 1.0) * 0.54 + jitter_b * 0.14).clamp(-0.62, 0.62);
                        (th, y_u, r, 0.66, 1.20)
                    }
                    StarRelationKind::Adjacent => {
                        // 外环银道带（270 deg ~ 360 deg 为主扇区，半径 0.85..1.28）
                        let span = if group_counts[g] > 36 {
                            PI * 0.62
                        } else {
                            PI * 0.5 - 0.22
                        };
                        let center_th = PI * 1.75;
                        let th = center_th + (frac - 0.5) * span + jitter_a * 0.08;
                        let r = (0.88 + gold_u * 0.36 + jitter_c * 0.05).clamp(0.85, 1.28);
                        // 优雅银道倾斜面
                        let y_u = ((frac - 0.5) * 0.52 + (gold_u - 0.5) * 0.34 + jitter_b * 0.12)
                            .clamp(-0.46, 0.46);
                        (th, y_u, r, 0.84, 1.30)
                    }
                }
            }
            StarMapViewMode::PlatformTopology => match g {
                0 => {
                    // MoAnchor 核心星环
                    let th = frac * TAU + jitter_a * 0.14;
                    let r = (0.43 + (local_i % 3) as f32 * 0.042 + jitter_c.abs() * 0.03)
                        .clamp(0.42, 0.55);
                    let y_u = (0.18 + 0.24 * (th * 2.0).sin() + jitter_b * 0.18).clamp(-0.35, 0.56);
                    (th, y_u, r, 0.41, 0.56)
                }
                1 => {
                    // DSH 东半球星团
                    let th = -PI * 0.36 + frac * (PI * 0.72) + jitter_a * 0.12;
                    let r = (0.76 + (1.0 - deg_pull * 0.5) * 0.32 + (gold_u - 0.5) * 0.14)
                        .clamp(0.70, 1.18);
                    let y_u = ((gold_u * 2.0 - 1.0) * 0.58 + jitter_b * 0.14).clamp(-0.68, 0.68);
                    (th, y_u, r, 0.68, 1.20)
                }
                2 => {
                    // Antigravity 西半球星团
                    let th = PI - PI * 0.36 + frac * (PI * 0.72) + jitter_a * 0.12;
                    let r = (0.76 + (1.0 - deg_pull * 0.5) * 0.32 + (gold_u - 0.5) * 0.14)
                        .clamp(0.70, 1.18);
                    let y_u = ((gold_u * 2.0 - 1.0) * 0.58 + jitter_b * 0.14).clamp(-0.68, 0.68);
                    (th, y_u, r, 0.68, 1.20)
                }
                _ => {
                    // Native / 其它外环星带
                    let th = frac * TAU + 0.35 + jitter_a * 0.16;
                    let r = (0.86 + gold_u * 0.36 + jitter_c * 0.05).clamp(0.84, 1.26);
                    let y_u = ((gold_u * 2.0 - 1.0) * 0.50 + jitter_b * 0.14).clamp(-0.60, 0.60);
                    (th, y_u, r, 0.82, 1.28)
                }
            },
        };

        let radial_xy = (1.0 - y_unit * y_unit).max(0.08).sqrt();
        let x = theta.cos() * radial_xy * base_r;
        let y = y_unit * base_r;
        let z = theta.sin() * radial_xy * base_r;
        pos.push([x, y, z]);
        anchor_pos.push([x, y, z]);
        target_r_bounds.push((r_min, r_max));
    }

    // 预构建力导向弹簧边（跨星区边设定较长理想距离，防止把分区拉塌回圆心）
    let edge_pairs: Vec<(usize, usize, f32, f32)> = edges
        .iter()
        .filter_map(|e| {
            let a = *id_to_idx.get(e.src.as_str())?;
            let b = *id_to_idx.get(e.dst.as_str())?;
            if a == b {
                return None;
            }
            let rk = StarRelationKind::from_str_lossy(&e.kind);
            let same_group = node_group[a] == node_group[b];
            let base_s = match rk {
                StarRelationKind::MoAnchor => 0.018,
                StarRelationKind::SemanticBridge => 0.016,
                StarRelationKind::BlockChain => 0.020,
                StarRelationKind::CoEntity => 0.015,
                StarRelationKind::Adjacent => 0.006,
            };
            let strength =
                base_s * (e.weight as f32).clamp(0.4, 2.0) * if same_group { 1.0 } else { 0.45 };
            let ideal = if same_group { 0.30 } else { 0.68 };
            Some((a, b, strength, ideal))
        })
        .collect();

    // 28 轮增强 3D 斥力 + 轻量弹簧 + 扇区软锚定松弛
    let mut disp = vec![[0.0_f32; 3]; n];
    for _iter in 0..28 {
        for d in &mut disp {
            *d = [0.0, 0.0, 0.0];
        }

        // 增强排斥力：确保同区星点与核心星环均匀疏朗、零毛球堆叠
        if n > BARNES_HUT_THRESHOLD {
            let octrees = build_relation_octrees(&pos, &node_group);
            for i in 0..n {
                for (group, tree) in octrees.iter().enumerate() {
                    if let Some(tree) = tree {
                        tree.accumulate_repulsion(
                            pos[i],
                            i,
                            node_group[i] == group,
                            &pos,
                            &mut disp[i],
                        );
                    }
                }
            }
        } else {
            for i in 0..n {
                for j in (i + 1)..n {
                    let dx = pos[i][0] - pos[j][0];
                    let dy = pos[i][1] - pos[j][1];
                    let dz = pos[i][2] - pos[j][2];
                    let d2 = dx * dx + dy * dy + dz * dz + 0.012;
                    if d2 < REPULSION_CUTOFF_SQ {
                        let boost = if node_group[i] == node_group[j] && d2 < SAME_GROUP_BOOST_SQ {
                            1.55
                        } else {
                            1.0
                        };
                        let f = (0.0085 * boost) / d2;
                        let fx = dx * f;
                        let fy = dy * f;
                        let fz = dz * f;
                        disp[i][0] += fx;
                        disp[i][1] += fy;
                        disp[i][2] += fz;
                        disp[j][0] -= fx;
                        disp[j][1] -= fy;
                        disp[j][2] -= fz;
                    }
                }
            }
        }

        // 柔和弹簧引力：拉近同星座关联恒星
        for &(a, b, strength, ideal) in &edge_pairs {
            let dx = pos[b][0] - pos[a][0];
            let dy = pos[b][1] - pos[a][1];
            let dz = pos[b][2] - pos[a][2];
            let dist = (dx * dx + dy * dy + dz * dz).sqrt().max(0.001);
            let delta = (dist - ideal) * strength / dist;
            disp[a][0] += dx * delta;
            disp[a][1] += dy * delta;
            disp[a][2] += dz * delta;
            disp[b][0] -= dx * delta;
            disp[b][1] -= dy * delta;
            disp[b][2] -= dz * delta;
        }

        // 积分更新 + 扇区软锚定 + 轨道壳层限幅
        for i in 0..n {
            let step_len =
                (disp[i][0] * disp[i][0] + disp[i][1] * disp[i][1] + disp[i][2] * disp[i][2])
                    .sqrt();
            let cap = 0.065_f32;
            let scale = if step_len > cap { cap / step_len } else { 1.0 };
            pos[i][0] += disp[i][0] * scale;
            pos[i][1] += disp[i][1] * scale;
            pos[i][2] += disp[i][2] * scale;

            // 16% 柔拉向初始星座扇区锚点，保持 5 大天区边界清朗
            pos[i][0] = pos[i][0] * 0.84 + anchor_pos[i][0] * 0.16;
            pos[i][1] = pos[i][1] * 0.84 + anchor_pos[i][1] * 0.16;
            pos[i][2] = pos[i][2] * 0.84 + anchor_pos[i][2] * 0.16;

            let cur_r = (pos[i][0] * pos[i][0] + pos[i][1] * pos[i][1] + pos[i][2] * pos[i][2])
                .sqrt()
                .max(0.01);
            let (r_min, r_max) = target_r_bounds[i];
            let clamped_r = cur_r.clamp(r_min, r_max);
            if (clamped_r - cur_r).abs() > 1e-4 {
                let r_ratio = clamped_r / cur_r;
                pos[i][0] *= r_ratio;
                pos[i][1] *= r_ratio;
                pos[i][2] *= r_ratio;
            }
        }
    }

    pos
}

/// 3D 球面星图透视投影器（先绕 Y 轴偏航 `yaw`，再绕 X 轴俯仰 `pitch`，最后透视投影到画布像素坐标）。
pub(crate) fn project_star_3d(
    pos: [f32; 3],
    yaw: f32,
    pitch: f32,
    zoom: f32,
    rect: Rect,
) -> (Pos2, f32, f32) {
    let cy = yaw.cos();
    let sy = yaw.sin();
    let cp = pitch.cos();
    let sp = pitch.sin();

    // 绕 Y 轴旋转
    let x1 = pos[0] * cy + pos[2] * sy;
    let y1 = pos[1];
    let z1 = -pos[0] * sy + pos[2] * cy;

    // 绕 X 轴旋转
    let x2 = x1;
    let y2 = y1 * cp - z1 * sp;
    let z2 = y1 * sp + z1 * cp;

    let cam_dist = 3.45_f32;
    let persp = cam_dist / (cam_dist - z2).max(0.45);
    let base_scale = rect.width().min(rect.height()) * 0.34 * zoom.clamp(0.4, 3.0);
    let center = rect.center();
    let screen = pos2(
        center.x + x2 * base_scale * persp,
        center.y - y2 * base_scale * persp,
    );
    (screen, z2, persp)
}

/// 星图点击/悬停精准命中测试：按距离优先并偏向最前景节点（较大 `depth_z`）。
pub(crate) fn hit_test_projected_stars(
    projected: &[ProjectedStar],
    pointer: Pos2,
) -> Option<usize> {
    let mut best: Option<(usize, f32, f32)> = None;
    for st in projected {
        let hit_r = (st.radius + 7.5).max(11.0);
        let dist = pointer.distance(st.screen);
        if dist <= hit_r {
            let take = match best {
                None => true,
                Some((_, best_dist, best_z)) => {
                    if (dist - best_dist).abs() < 3.0 {
                        st.depth_z > best_z
                    } else {
                        dist < best_dist
                    }
                }
            };
            if take {
                best = Some((st.index, dist, st.depth_z));
            }
        }
    }
    best.map(|(idx, _, _)| idx)
}

pub(super) fn ensure_starmap_layout(
    star_map: &mut StarMapState,
    topo: &GraphTopologyResponse,
    fp: u64,
) {
    let needs_recompute = star_map.layout_fingerprint != fp
        || star_map.layout_positions.len() != topo.nodes.len()
        || star_map.node_primary_relations.len() != topo.nodes.len()
        || star_map.layout_mode_cached != star_map.view_mode;
    if needs_recompute {
        if star_map.layout_fingerprint != fp
            || star_map.node_primary_relations.len() != topo.nodes.len()
        {
            star_map.node_primary_relations =
                infer_node_primary_relations(&topo.nodes, &topo.edges);
        }
        star_map.layout_positions = compute_starmap_layout_for_mode(
            &topo.nodes,
            &topo.edges,
            star_map.view_mode,
            &star_map.node_primary_relations,
        );
        star_map.layout_fingerprint = fp;
        star_map.layout_mode_cached = star_map.view_mode;
    }
}

pub(super) fn render_relation_filter_pill(
    ui: &mut Ui,
    kind: StarRelationKind,
    sampled_cnt: usize,
    total_cnt: usize,
    enabled: bool,
    solo_active: bool,
) -> Response {
    let tp = active_palette();
    let col = kind.color();
    let label_txt = format!("{} {}", kind.label_zh(), sampled_cnt);
    let galley = ui.painter().layout_no_wrap(
        label_txt,
        FontId::proportional(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)),
        if enabled {
            tp.text_primary
        } else {
            tp.text_muted
        },
    );
    let desired = vec2(galley.size().x + 26.0, 24.0);
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let cr = CornerRadius::same(12);
        let fill = if enabled {
            let mix = if solo_active {
                0.24
            } else if resp.hovered() {
                0.19
            } else {
                0.13
            };
            palette::mix_color(tp.bg_input, col, mix, 232)
        } else if resp.hovered() {
            palette::with_alpha(tp.bg_input, 190)
        } else {
            palette::with_alpha(tp.bg_input, 128)
        };
        let stroke_col = if enabled {
            palette::with_alpha(
                col,
                if solo_active {
                    220
                } else if resp.hovered() {
                    195
                } else {
                    145
                },
            )
        } else {
            palette::with_alpha(tp.border_glass, 95)
        };
        p.rect_filled(rect, cr, fill);
        p.rect_stroke(
            rect,
            cr,
            Stroke::new(if solo_active { 1.35_f32 } else { 1.0_f32 }, stroke_col),
            StrokeKind::Inside,
        );

        let dot_c = pos2(rect.left() + 11.0, rect.center().y);
        if enabled {
            p.circle_filled(dot_c, 5.0, palette::with_alpha(col, 46));
            p.circle_filled(dot_c, 3.2, col);
            p.circle_filled(
                dot_c,
                1.1,
                palette::with_alpha(Color32::WHITE, if tp.is_light { 160 } else { 220 }),
            );
        } else {
            p.circle_stroke(
                dot_c,
                3.0,
                Stroke::new(1.0_f32, palette::with_alpha(col, 110)),
            );
        }

        let txt_pos = pos2(rect.left() + 20.0, rect.center().y - galley.size().y * 0.5);
        p.galley(
            txt_pos,
            galley,
            if enabled {
                tp.text_primary
            } else {
                tp.text_muted
            },
        );
    }

    resp.on_hover_text(format!(
        "{} ({})\n当前采样 {} 条 · 全库 {} 条\n单击开关该关系星群 · 双击独奏该星区",
        kind.sector_title(),
        kind.key(),
        sampled_cnt,
        total_cnt.max(sampled_cnt)
    ))
}
