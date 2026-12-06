//! SoulRig v4 关节零撕裂核心算法：
//! 1. **2D 余切拉普拉斯调和权重求解器（Cotangent Harmonic Weights）**：
//!    纯 Rust 稀疏 M-matrix 构造 + Gauss-Seidel/SOR 迭代求解，严格保证 $0 \le w \le 1$、
//!    $\sum w = 1$，并仅沿真实网格拓扑边传播，彻底杜绝跨凹缝/腋下/指缝渗漏；
//! 2. **2D 对偶复数蒙皮（2D Dual-Complex Skinning, 3D DQS 二维精确等价形式）**：
//!    将每个骨骼刚体变换编码为对偶复数 $\hat{q} = r + \epsilon d$（$r = e^{i\theta/2},\ d = \frac{1}{2} t \bar{r}$），
//!    经同半球符号对齐加权混合与归一化还原 2D 变换，保证手臂大角度弯曲 $120^\circ$ 时肘部体积饱满不捏瘪！

use serde::{Deserialize, Serialize};

use crate::ir::Point2;

/// 单根 2D 骨骼定义（可用于自由手臂/飘带/柔软躯干蒙皮）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BoneDef {
    pub id: String,
    #[serde(default)]
    pub name: String,
    /// 父骨骼在 `SkinBinding::bones` 中的下标（根节点为 `None`）
    #[serde(default)]
    pub parent_bone_index: Option<usize>,
    /// 休息位骨骼起点（画布像素坐标）
    pub head: Point2,
    /// 休息位骨骼终点（画布像素坐标）
    pub tail: Point2,
    /// 可选关联参数 ID（当未绑定 `deformer_id` 时直接用该参数旋转角度）
    #[serde(default)]
    pub param_id: Option<String>,
    /// 旋转方向与幅度系数（默认 `1.0`；字符左臂肩常为 `-1.0` 等）
    #[serde(default = "default_one")]
    pub angle_scale: f32,
    /// 可选关联的 `DeformerNode::id`（优先读取该 Rotation Deformer 的实时角度与偏移）
    #[serde(default)]
    pub deformer_id: Option<String>,
}

fn default_one() -> f32 {
    1.0
}

/// 单个顶点的稀疏骨骼权重（典型 1–4 根影响骨骼，满足 $0 \le w \le 1$ 且 $\sum w = 1$）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VertexSkinWeight {
    #[serde(default)]
    pub influences: Vec<(u16, f32)>,
}

/// 附加在 `ArtMesh` 上的纯 Rust 蒙皮绑定（完全向后兼容，`#[serde(default)]`）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SkinBinding {
    #[serde(default)]
    pub bones: Vec<BoneDef>,
    #[serde(default)]
    pub weights: Vec<VertexSkinWeight>,
    /// 默认启用 2D Dual-Complex Skinning（`false` 时退化为 LBS 便于对比调试）
    #[serde(default = "default_true")]
    pub use_dual_complex: bool,
}

fn default_true() -> bool {
    true
}

impl SkinBinding {
    pub fn is_empty(&self) -> bool {
        self.bones.is_empty() || self.weights.is_empty()
    }
}

/// 2D 对偶复数 $\hat{q} = r + \epsilon d$（3D 单位对偶四元数限制在 XY 平面刚体运动的精确二维形式）。
///
/// - 实部单位复数：$r = (r_x, r_y) = (\cos\frac{\theta}{2}, \sin\frac{\theta}{2})$
/// - 对偶部复数：$d = \frac{1}{2} t \bar{r}$，其中 $t = (t_x, t_y)$ 为 2D 刚体变换 $p' = R(\theta) p + t$ 的平移。
/// - 还原公式：
///   - 旋转复数 $R = r^2 = (r_x^2 - r_y^2, 2 r_x r_y) = (\cos\theta, \sin\theta)$
///   - 平移向量 $t = 2 d r$
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DualComplex2D {
    pub r: [f32; 2],
    pub d: [f32; 2],
}

impl Default for DualComplex2D {
    fn default() -> Self {
        Self::identity()
    }
}

impl DualComplex2D {
    #[inline]
    pub const fn identity() -> Self {
        Self {
            r: [1.0, 0.0],
            d: [0.0, 0.0],
        }
    }

    /// 由 2D 旋转角 `angle_rad`（屏幕顺时针为正）和平移 `translation` 构造单位对偶复数。
    #[inline]
    pub fn from_rigid(angle_rad: f32, translation: [f32; 2]) -> Self {
        let half = angle_rad * 0.5;
        let (s, c) = half.sin_cos();
        let rx = c;
        let ry = s;
        // d = 0.5 * t * conj(r) = 0.5 * (tx + i ty)(rx - i ry)
        let dx = 0.5 * (translation[0] * rx + translation[1] * ry);
        let dy = 0.5 * (translation[1] * rx - translation[0] * ry);
        Self {
            r: [rx, ry],
            d: [dx, dy],
        }
    }

    /// 由枢轴 `pivot`、绕该枢轴的旋转角 `angle_rad` 与枢轴偏移 `pivot_offset` 构造单位对偶复数。
    /// 对应刚体变换：$p' = R(\theta)(p - o) + o + \Delta o$。
    #[inline]
    pub fn from_pivot_rotation(pivot: Point2, angle_rad: f32, pivot_offset: [f32; 2]) -> Self {
        let (s, c) = angle_rad.sin_cos();
        let rot_ox = pivot[0] * c - pivot[1] * s;
        let rot_oy = pivot[0] * s + pivot[1] * c;
        let tx = pivot[0] + pivot_offset[0] - rot_ox;
        let ty = pivot[1] + pivot_offset[1] - rot_oy;
        Self::from_rigid(angle_rad, [tx, ty])
    }

    /// 对偶复数复合乘法（先应用 `rhs`，再应用 `self`）：对应刚体矩阵乘积 $T_{\text{self}} \circ T_{\text{rhs}}$。
    #[inline]
    pub fn compose(self, rhs: Self) -> Self {
        // 旋转角相加 -> r = r1 * r2
        let r = cmul(self.r, rhs.r);
        // 平移 t = R1(t2) + t1 = r1^2 * t2 + t1
        // 对应 d = 0.5 * t * conj(r1 * r2) = d1 * conj(r2) + r1 * d2
        let d1_conj_r2 = cmul(self.d, cconj(rhs.r));
        let r1_d2 = cmul(self.r, rhs.d);
        let d = [d1_conj_r2[0] + r1_d2[0], d1_conj_r2[1] + r1_d2[1]];
        Self { r, d }.normalized()
    }

    /// 归一化至单位对偶复数（$|r| = 1$）。
    #[inline]
    pub fn normalized(self) -> Self {
        let len = self.r[0].hypot(self.r[1]);
        if !len.is_finite() || len < 1e-7 {
            return Self::identity();
        }
        let inv = 1.0 / len;
        let out = Self {
            r: [self.r[0] * inv, self.r[1] * inv],
            d: [self.d[0] * inv, self.d[1] * inv],
        };
        if out.r[0].is_finite()
            && out.r[1].is_finite()
            && out.d[0].is_finite()
            && out.d[1].is_finite()
        {
            out
        } else {
            Self::identity()
        }
    }

    /// 加权混合多个骨骼的对偶复数（含同半球符号对齐 Antipodality Correction，零翻转与 NaN 免疫）。
    pub fn blend(transforms: &[DualComplex2D], influences: &[(u16, f32)]) -> Self {
        let mut r_sum = [0.0f32; 2];
        let mut d_sum = [0.0f32; 2];
        let mut ref_r: Option<[f32; 2]> = None;
        let mut total_w = 0.0f32;

        for &(bone_idx, w) in influences {
            if !w.is_finite() || w <= 1e-7 {
                continue;
            }
            let Some(&dc) = transforms.get(bone_idx as usize) else {
                continue;
            };
            if !dc.r[0].is_finite()
                || !dc.r[1].is_finite()
                || !dc.d[0].is_finite()
                || !dc.d[1].is_finite()
            {
                continue;
            }
            let sign = match ref_r {
                None => {
                    ref_r = Some(dc.r);
                    1.0f32
                }
                Some(rr) => {
                    if rr[0] * dc.r[0] + rr[1] * dc.r[1] < 0.0 {
                        -1.0
                    } else {
                        1.0
                    }
                }
            };
            let sw = w * sign;
            r_sum[0] += dc.r[0] * sw;
            r_sum[1] += dc.r[1] * sw;
            d_sum[0] += dc.d[0] * sw;
            d_sum[1] += dc.d[1] * sw;
            total_w += w;
        }

        if !total_w.is_finite() || total_w <= 1e-7 {
            return Self::identity();
        }
        let len = r_sum[0].hypot(r_sum[1]);
        if !len.is_finite() || len < 1e-6 {
            // 极端 180° 精确对冲退化或数值溢出时回退至最大有限权重骨骼
            if let Some(&(best_idx, _)) = influences
                .iter()
                .filter(|(_, w)| w.is_finite() && *w > 1e-7)
                .max_by(|a, b| a.1.total_cmp(&b.1))
            {
                if let Some(&dc) = transforms.get(best_idx as usize) {
                    return dc.normalized();
                }
            }
            return Self::identity();
        }
        let inv = 1.0 / len;
        let out = Self {
            r: [r_sum[0] * inv, r_sum[1] * inv],
            d: [d_sum[0] * inv, d_sum[1] * inv],
        };
        if out.r[0].is_finite()
            && out.r[1].is_finite()
            && out.d[0].is_finite()
            && out.d[1].is_finite()
        {
            out
        } else {
            Self::identity()
        }
    }

    /// 提取当前刚体旋转角（弧度）与平移向量。
    #[inline]
    pub fn to_angle_and_translation(self) -> (f32, [f32; 2]) {
        let u = self.normalized();
        let angle = 2.0 * u.r[1].atan2(u.r[0]);
        let dr = cmul(u.d, u.r);
        (angle, [2.0 * dr[0], 2.0 * dr[1]])
    }

    /// 将当前 2D 对偶复数刚体变换作用到点 `p`。
    #[inline]
    pub fn transform_point(self, p: Point2) -> Point2 {
        // R = r^2 = (rx^2 - ry^2, 2 rx ry)
        let cos_t = self.r[0] * self.r[0] - self.r[1] * self.r[1];
        let sin_t = 2.0 * self.r[0] * self.r[1];
        // t = 2 * d * r
        let tx = 2.0 * (self.d[0] * self.r[0] - self.d[1] * self.r[1]);
        let ty = 2.0 * (self.d[0] * self.r[1] + self.d[1] * self.r[0]);
        [
            p[0] * cos_t - p[1] * sin_t + tx,
            p[0] * sin_t + p[1] * cos_t + ty,
        ]
    }
}

#[inline]
fn cmul(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [a[0] * b[0] - a[1] * b[1], a[0] * b[1] + a[1] * b[0]]
}

#[inline]
fn cconj(a: [f32; 2]) -> [f32; 2] {
    [a[0], -a[1]]
}

/// 按 `SkinBinding` 对网格顶点执行 2D Dual-Complex Skinning（或 LBS 回退）。
pub fn deform_mesh_dcs(
    rest_positions: &[Point2],
    binding: &SkinBinding,
    bone_transforms: &[DualComplex2D],
) -> Vec<Point2> {
    if binding.weights.len() != rest_positions.len() || bone_transforms.is_empty() {
        return rest_positions.to_vec();
    }
    let mut out = Vec::with_capacity(rest_positions.len());
    if binding.use_dual_complex {
        for (p, vw) in rest_positions.iter().zip(binding.weights.iter()) {
            if vw.influences.is_empty() {
                out.push(*p);
            } else {
                let blended = DualComplex2D::blend(bone_transforms, &vw.influences);
                let tp = blended.transform_point(*p);
                if tp[0].is_finite() && tp[1].is_finite() {
                    out.push(tp);
                } else {
                    out.push(*p);
                }
            }
        }
    } else {
        // Linear Blend Skinning（仅作对照或显式关闭 DCS 时）
        for (p, vw) in rest_positions.iter().zip(binding.weights.iter()) {
            if vw.influences.is_empty() {
                out.push(*p);
            } else {
                let mut acc = [0.0f32; 2];
                let mut w_sum = 0.0f32;
                for &(bi, w) in &vw.influences {
                    if !w.is_finite() || w <= 1e-7 {
                        continue;
                    }
                    if let Some(&dc) = bone_transforms.get(bi as usize) {
                        let tp = dc.transform_point(*p);
                        if tp[0].is_finite() && tp[1].is_finite() {
                            acc[0] += tp[0] * w;
                            acc[1] += tp[1] * w;
                            w_sum += w;
                        }
                    }
                }
                if w_sum.is_finite() && w_sum > 1e-6 {
                    let res = [acc[0] / w_sum, acc[1] / w_sum];
                    if res[0].is_finite() && res[1].is_finite() {
                        out.push(res);
                    } else {
                        out.push(*p);
                    }
                } else {
                    out.push(*p);
                }
            }
        }
    }
    out
}

/// 根据骨骼父子层级与每根骨骼相对其父骨骼的局部旋转角（弧度）和枢轴偏移，
/// 前向运动学（FK）计算每根骨骼在网格空间中的最终 `DualComplex2D` 刚体变换。
pub fn compute_bone_world_transforms(
    bones: &[BoneDef],
    local_angles_rad: &[f32],
    local_offsets: &[[f32; 2]],
) -> Vec<DualComplex2D> {
    let n = bones.len();
    let mut world = vec![DualComplex2D::identity(); n];
    for i in 0..n {
        let ang = local_angles_rad.get(i).copied().unwrap_or(0.0);
        let off = local_offsets.get(i).copied().unwrap_or([0.0, 0.0]);
        let local_dc = DualComplex2D::from_pivot_rotation(bones[i].head, ang, off);
        world[i] = match bones[i].parent_bone_index {
            Some(pi) if pi < i => world[pi].compose(local_dc),
            _ => local_dc,
        };
    }
    world
}

// ============================================================================
// 2D 余切拉普拉斯调和权重求解器（Cotangent Harmonic Weights）
// ============================================================================

/// 计算点 `p` 到线段 `(a, b)` 的平方距离与投影参数 `t ∈ [0, 1]`。
#[inline]
fn point_segment_dist_sq(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> (f64, f64) {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let len2 = dx * dx + dy * dy;
    if len2 < 1e-12 {
        return ((p[0] - a[0]).powi(2) + (p[1] - a[1]).powi(2), 0.0);
    }
    let t = (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len2).clamp(0.0, 1.0);
    let qx = a[0] + dx * t;
    let qy = a[1] + dy * t;
    ((p[0] - qx).powi(2) + (p[1] - qy).powi(2), t)
}

/// 计算三角形 `(a, b, c)` 在顶点 `a` 处的内角余切值 $\cot(\angle BAC)$（安全夹紧避免退化无穷大）。
#[inline]
fn safe_cotangent(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    let ux = b[0] - a[0];
    let uy = b[1] - a[1];
    let vx = c[0] - a[0];
    let vy = c[1] - a[1];
    let dot = ux * vx + uy * vy;
    let cross = (ux * vy - uy * vx).abs();
    if cross < 1e-10 {
        0.0
    } else {
        (dot / cross).clamp(-100.0, 100.0)
    }
}

/// 2D 余切拉普拉斯调和权重求解器（Cotangent Harmonic Weights）。
///
/// 算法步骤：
/// 1. 在三角网格上装配对称正定余切拉普拉斯邻接权 $w_{ij} = \max(10^{-6}, \frac{1}{2}(\cot\alpha_{ij} + \cot\beta_{ij}))$
///    （M-matrix 夹紧保证严格满足离散极大值原理，所有解天然落在 $[0, 1]$ 区间内）；
/// 2. 自动将最贴近每根骨骼主干的网格顶点绑定为 Dirichlet 约束句柄（每根骨骼至少锁定最近顶点，
///    且确保相邻骨骼交界处留出自然平滑过渡带）；
/// 3. 对每根骨骼采用对称 Gauss-Seidel / SOR 迭代求解 $\sum_{j \in N(i)} w_{ij}(u_i - u_j) = 0$；
/// 4. 归一化并过滤极小权重（保留最多 4 根主影响骨骼再重归一），严格保证：
///    - $0 \le w_{i,b} \le 1$
///    - $\sum_b w_{i,b} = 1$
///    - 权重仅沿网格真实拓扑传播，绝不跨越凹缝/空隙渗漏。
pub fn compute_harmonic_weights(
    positions: &[Point2],
    indices: &[u32],
    bones: &[BoneDef],
) -> Vec<VertexSkinWeight> {
    let n_verts = positions.len();
    let n_bones = bones.len();
    if n_verts == 0 || n_bones == 0 {
        return vec![VertexSkinWeight::default(); n_verts];
    }
    if n_bones == 1 {
        return vec![
            VertexSkinWeight {
                influences: vec![(0, 1.0)],
            };
            n_verts
        ];
    }

    // 1. 装配稀疏余切权重表（无向边累计）
    let mut edge_weights: std::collections::HashMap<(usize, usize), f64> =
        std::collections::HashMap::with_capacity(indices.len());
    let pts64: Vec<[f64; 2]> = positions
        .iter()
        .map(|p| [p[0] as f64, p[1] as f64])
        .collect();

    for tri in indices.chunks_exact(3) {
        let i = tri[0] as usize;
        let j = tri[1] as usize;
        let k = tri[2] as usize;
        if i >= n_verts || j >= n_verts || k >= n_verts || i == j || j == k || k == i {
            continue;
        }
        let pi = pts64[i];
        let pj = pts64[j];
        let pk = pts64[k];
        // 对边 (j,k) 的对角在 i，对边 (k,i) 在 j，对边 (i,j) 在 k
        let cot_i = safe_cotangent(pi, pj, pk);
        let cot_j = safe_cotangent(pj, pk, pi);
        let cot_k = safe_cotangent(pk, pi, pj);

        let add_edge = |map: &mut std::collections::HashMap<(usize, usize), f64>,
                        u: usize,
                        v: usize,
                        w: f64| {
            let key = if u < v { (u, v) } else { (v, u) };
            *map.entry(key).or_insert(0.0) += 0.5 * w;
        };
        add_edge(&mut edge_weights, j, k, cot_i);
        add_edge(&mut edge_weights, k, i, cot_j);
        add_edge(&mut edge_weights, i, j, cot_k);
    }

    let mut adj: Vec<Vec<(usize, f64)>> = vec![Vec::new(); n_verts];
    let mut diag: Vec<f64> = vec![0.0; n_verts];
    for ((u, v), raw_w) in edge_weights {
        // M-matrix 正权夹紧：确保严格满足离散极大值原理 0 <= w <= 1 且稀疏矩阵严格对称正定
        let w = raw_w.max(1e-5);
        adj[u].push((v, w));
        adj[v].push((u, w));
        diag[u] += w;
        diag[v] += w;
    }

    // 2. 自动选取每根骨骼的 Dirichlet 边界约束顶点（避开关节交界留出柔顺过渡带）
    let mut fixed_bone: Vec<Option<usize>> = vec![None; n_verts];

    // 估算网格平均边长用于判定骨骼捕获半径
    let mut edge_len_sum = 0.0f64;
    let mut edge_cnt = 0usize;
    for u in 0..n_verts {
        for &(v, _) in &adj[u] {
            if u < v {
                edge_len_sum += (pts64[u][0] - pts64[v][0]).hypot(pts64[u][1] - pts64[v][1]);
                edge_cnt += 1;
            }
        }
    }
    let avg_edge = if edge_cnt > 0 {
        (edge_len_sum / edge_cnt as f64).max(2.0)
    } else {
        12.0
    };

    // 先为每根骨骼计算每个顶点到该骨骼主干中段（远离关节端点的核心区）的距离
    let mut bone_core_dists: Vec<Vec<(f64, usize)>> = Vec::with_capacity(n_bones);
    for b in bones {
        let a = [b.head[0] as f64, b.head[1] as f64];
        let c = [b.tail[0] as f64, b.tail[1] as f64];
        let bone_len = (c[0] - a[0]).hypot(c[1] - a[1]).max(1.0);
        // 骨骼内缩 15% 避开肘/肩关节中心，让关节处自由调和过渡！
        let p0 = [
            a[0] + (c[0] - a[0]) * 0.18,
            a[1] + (c[1] - a[1]) * 0.18,
        ];
        let p1 = [
            a[0] + (c[0] - a[0]) * 0.85,
            a[1] + (c[1] - a[1]) * 0.85,
        ];
        let mut dists: Vec<(f64, usize)> = Vec::with_capacity(n_verts);
        for (vi, &pt) in pts64.iter().enumerate() {
            let (d2, _) = point_segment_dist_sq(pt, p0, p1);
            // 归一化距离（按骨骼长度与平均边长）
            dists.push((d2.sqrt() / bone_len.max(avg_edge), vi));
        }
        dists.sort_by(|x, y| x.0.total_cmp(&y.0));
        bone_core_dists.push(dists);
    }

    // 对每个顶点检查是否落在唯一一根骨骼的近邻核心带内
    let capture_radius = (avg_edge * 0.95).max(4.0);
    for vi in 0..n_verts {
        let pt = pts64[vi];
        let mut best: Option<(usize, f64)> = None;
        let mut second_d = f64::INFINITY;
        for (bi, b) in bones.iter().enumerate() {
            let a = [b.head[0] as f64, b.head[1] as f64];
            let c = [b.tail[0] as f64, b.tail[1] as f64];
            let p0 = [a[0] + (c[0] - a[0]) * 0.18, a[1] + (c[1] - a[1]) * 0.18];
            let p1 = [a[0] + (c[0] - a[0]) * 0.85, a[1] + (c[1] - a[1]) * 0.85];
            let (d2, _) = point_segment_dist_sq(pt, p0, p1);
            let d = d2.sqrt();
            match best {
                None => best = Some((bi, d)),
                Some((_, bd)) if d < bd => {
                    second_d = bd;
                    best = Some((bi, d));
                }
                Some(_) if d < second_d => {
                    second_d = d;
                }
                _ => {}
            }
        }
        if let Some((bi, bd)) = best {
            // 明显贴近该骨骼核心且远于其他骨骼，则锁定为 Dirichlet 句柄
            if bd <= capture_radius && bd < second_d * 0.65 {
                fixed_bone[vi] = Some(bi);
            }
        }
    }

    // 保障每根骨骼至少锁定 1 个最核心顶点，避免零约束退化
    for (bi, dists) in bone_core_dists.iter().enumerate() {
        let has_any = fixed_bone.iter().any(|&fb| fb == Some(bi));
        if !has_any {
            for &(_, vi) in dists {
                if fixed_bone[vi].is_none() {
                    fixed_bone[vi] = Some(bi);
                    break;
                }
            }
        }
    }

    // 3. 逐骨骼执行稀疏 Gauss-Seidel / SOR 调和方程求解 (L * u = 0)
    let mut weights_mat: Vec<Vec<f64>> = vec![vec![0.0; n_bones]; n_verts];
    let free_verts: Vec<usize> = (0..n_verts)
        .filter(|&v| fixed_bone[v].is_none() && diag[v] > 1e-12)
        .collect();

    let max_iters = 320usize;
    let omega = 1.45f64; // 温和超松弛加速收敛，同时保持严格 [0, 1] 夹紧稳定性
    let tol = 1e-5f64;

    for bi in 0..n_bones {
        let mut u = vec![0.0f64; n_verts];
        for v in 0..n_verts {
            if fixed_bone[v] == Some(bi) {
                u[v] = 1.0;
            }
        }
        for _iter in 0..max_iters {
            let mut max_diff = 0.0f64;
            for &v in &free_verts {
                let mut sum = 0.0f64;
                for &(nb, w) in &adj[v] {
                    sum += w * u[nb];
                }
                let gs_val = sum / diag[v];
                let next = (u[v] + omega * (gs_val - u[v])).clamp(0.0, 1.0);
                let diff = (next - u[v]).abs();
                if diff > max_diff {
                    max_diff = diff;
                }
                u[v] = next;
            }
            if max_diff < tol {
                break;
            }
        }
        for v in 0..n_verts {
            weights_mat[v][bi] = u[v].clamp(0.0, 1.0);
        }
    }

    // 4. 稀疏截断（最多 4 根主骨骼）并严格归一化（孤立无连通分量顶点按最近骨骼兜底）
    let mut out = Vec::with_capacity(n_verts);
    for vi in 0..n_verts {
        let mut pairs: Vec<(u16, f32)> = weights_mat[vi]
            .iter()
            .enumerate()
            .filter(|&(_, &w)| w > 1e-5)
            .map(|(bi, &w)| (bi as u16, w as f32))
            .collect();

        if pairs.is_empty() {
            // 孤立无句柄连通岛：按到骨骼的欧氏距离分配最近骨骼
            let pt = pts64[vi];
            let mut best_bi = 0usize;
            let mut best_d2 = f64::INFINITY;
            for (bi, b) in bones.iter().enumerate() {
                let (d2, _) = point_segment_dist_sq(
                    pt,
                    [b.head[0] as f64, b.head[1] as f64],
                    [b.tail[0] as f64, b.tail[1] as f64],
                );
                if d2 < best_d2 {
                    best_d2 = d2;
                    best_bi = bi;
                }
            }
            pairs.push((best_bi as u16, 1.0));
        } else {
            pairs.sort_by(|a, b| b.1.total_cmp(&a.1));
            pairs.truncate(4);
            let sum: f32 = pairs.iter().map(|(_, w)| *w).sum();
            if sum > 1e-6 {
                for (_, w) in &mut pairs {
                    *w = (*w / sum).clamp(0.0, 1.0);
                }
                // 消除浮点舍入微差，确保严格归一化
                let exact_sum: f32 = pairs.iter().map(|(_, w)| *w).sum();
                if let Some(first) = pairs.first_mut() {
                    first.1 = (first.1 + (1.0 - exact_sum)).clamp(0.0, 1.0);
                }
            } else {
                pairs = vec![(0, 1.0)];
            }
        }
        out.push(VertexSkinWeight { influences: pairs });
    }

    out
}

#[cfg(test)]
mod nan_guard_tests {
    use super::*;

    #[test]
    fn dual_complex_blend_and_deform_mesh_resist_nan_and_infinity() {
        let valid_dc = DualComplex2D::from_pivot_rotation([10.0, 20.0], 0.5, [3.0, -4.0]);
        let nan_dc = DualComplex2D {
            r: [f32::NAN, 0.0],
            d: [f32::INFINITY, f32::NAN],
        };
        let transforms = [valid_dc, nan_dc];

        let blended = DualComplex2D::blend(&transforms, &[(0, f32::NAN), (1, 0.5), (0, 0.8)]);
        assert!(blended.r[0].is_finite() && blended.r[1].is_finite());
        assert!(blended.d[0].is_finite() && blended.d[1].is_finite());

        let all_bad = DualComplex2D::blend(&transforms, &[(0, f32::NAN), (1, f32::INFINITY)]);
        assert_eq!(all_bad.r, DualComplex2D::identity().r);
        assert_eq!(all_bad.d, DualComplex2D::identity().d);

        let rest = vec![[15.0, 25.0], [30.0, 40.0]];
        let weights = vec![
            VertexSkinWeight {
                influences: vec![(0, f32::NAN), (0, 0.7), (1, 0.3)],
            },
            VertexSkinWeight {
                influences: vec![(0, f32::NAN), (1, f32::NAN)],
            },
        ];

        for use_dcs in [true, false] {
            let binding = SkinBinding {
                bones: Vec::new(),
                weights: weights.clone(),
                use_dual_complex: use_dcs,
            };
            let deformed = deform_mesh_dcs(&rest, &binding, &transforms);
            assert_eq!(deformed.len(), rest.len());
            for p in &deformed {
                assert!(p[0].is_finite() && p[1].is_finite(), "use_dcs={use_dcs}, got {p:?}");
            }
            assert_eq!(deformed[1], rest[1]);
        }
    }
}
