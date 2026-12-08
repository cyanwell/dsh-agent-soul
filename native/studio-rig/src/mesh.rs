//! 纯 Rust Alpha 轮廓追踪与约束近似 Delaunay 三角网格生成器。
//!
//! 流水线：
//! 1. 双次可分离 `[1, 2, 1]` 低通模糊 + 95 分位自适应阈值；
//! 2. 像素角点格网右手法则（Right-Hand Rule）外轮廓与孔洞提取；
//! 3. Douglas-Peucker 闭合多边形简化 + 限幅斜接法向外扩 `outer_margin`（默认 2.0px）；
//! 4. 边界细分 + 内部自适应网格撒点 + `f64` 鲁棒 Bowyer-Watson Delaunay 三角剖分；
//! 5. 域外与孔洞裁切 + 长边中点加密 + 零退化面积剔除；
//! 6. `alpha > 0` 像素全覆盖自检安全网 + UV 精准归一化。

use std::collections::{HashMap, HashSet};

use crate::ir::{Point2, SemanticPart};
use crate::psd::PsdLayer;

#[derive(Debug, Clone)]
pub struct MeshGenOptions {
    /// 轮廓外扩安全边距（像素，默认 2.0）
    pub outer_margin: f32,
    /// Douglas-Peucker 轮廓简化容差（像素，默认 1.8）
    pub simplify_epsilon: f32,
    /// 内部自适应撒点与最大边长基准（像素，默认 18.0；小部件自动加密）
    pub grid_step: f32,
    /// 忽略面积小于此值的微小孔洞（平方像素，默认 64.0）
    pub min_hole_area: f32,
    /// 长边加密最大迭代轮数（默认 2）
    pub max_refine_rounds: usize,
}

impl Default for MeshGenOptions {
    fn default() -> Self {
        Self {
            outer_margin: 2.0,
            simplify_epsilon: 1.8,
            grid_step: 18.0,
            min_hole_area: 64.0,
            max_refine_rounds: 2,
        }
    }
}

#[derive(Debug, Clone)]
pub struct GeneratedMesh {
    /// 画布坐标空间顶点
    pub positions: Vec<Point2>,
    /// 对应图层纹理的归一化 UV `[0..1, 0..1]`
    pub uvs: Vec<Point2>,
    /// 三角形索引（3 的倍数，统一顺时针屏幕绕序，无退化三角形）
    pub indices: Vec<u32>,
    /// 提取出的外轮廓数量（含多连通分量如双眼/双侧发）
    pub outer_contour_count: usize,
    /// 识别并挖空的有效孔洞数量
    pub hole_count: usize,
    /// 是否触发了规则网格回退（正常高质量轮廓 Delaunay 剖分为 `false`）
    pub used_fallback: bool,
}

/// 根据部位语义自动调优网格采样密度（眼睑、嘴唇、肘部/手臂自动加密边界与内部网格）。
pub fn tune_mesh_options_for_semantic(base: &MeshGenOptions, sem: SemanticPart) -> MeshGenOptions {
    let mut opt = base.clone();
    if sem.is_eye_white()
        || sem.is_eye_lash()
        || sem.is_eyelid_skin()
        || sem.is_eyelid_crease()
        || sem.is_eye_iris()
        || sem.is_eye_pupil()
        || sem.is_eye_highlight()
        || sem.is_eyebrow()
        || sem.is_mouth_skin()
        || sem.is_teeth()
        || matches!(
            sem,
            SemanticPart::MouthInterior | SemanticPart::MouthLip | SemanticPart::Tongue
        )
    {
        opt.grid_step = opt.grid_step.min(9.0);
        opt.simplify_epsilon = opt.simplify_epsilon.min(1.0);
        opt.max_refine_rounds = opt.max_refine_rounds.max(3);
    } else if sem.is_arm() {
        // 肘部/上臂/前臂/袖口加密以支持 120° Dual-Complex 调和蒙皮柔顺弯曲
        opt.grid_step = opt.grid_step.min(13.0);
        opt.simplify_epsilon = opt.simplify_epsilon.min(1.3);
        opt.max_refine_rounds = opt.max_refine_rounds.max(2);
    }
    opt
}

/// 带语义密度自适应的三角网格生成入口。
pub fn generate_mesh_for_layer_with_semantic(
    layer: &PsdLayer,
    options: &MeshGenOptions,
    semantic: SemanticPart,
) -> GeneratedMesh {
    let tuned = tune_mesh_options_for_semantic(options, semantic);
    generate_mesh_for_layer(layer, &tuned)
}

/// 计算网格中所有三角形的最小内角（单位：度），供画质与平滑优化评估使用。
pub fn mesh_min_triangle_angle_deg(mesh: &GeneratedMesh) -> f32 {
    let mut min_ang = 180.0f32;
    for tri in mesh.indices.chunks_exact(3) {
        let a = mesh.positions[tri[0] as usize];
        let b = mesh.positions[tri[1] as usize];
        let c = mesh.positions[tri[2] as usize];
        let ang = tri_min_angle_rad(
            [a[0] as f64, a[1] as f64],
            [b[0] as f64, b[1] as f64],
            [c[0] as f64, c[1] as f64],
        )
        .to_degrees() as f32;
        min_ang = min_ang.min(ang);
    }
    min_ang
}

/// 根据图层 Alpha 通道自动生成高质量三角网格（含轮廓外扩增量重试、局部补片与轮廓锁定 Laplacian 平滑）。
pub fn generate_mesh_for_layer(layer: &PsdLayer, options: &MeshGenOptions) -> GeneratedMesh {
    let w = layer.width as usize;
    let h = layer.height as usize;
    if w == 0 || h == 0 || layer.rgba.len() < w * h * 4 {
        return GeneratedMesh {
            positions: Vec::new(),
            uvs: Vec::new(),
            indices: Vec::new(),
            outer_contour_count: 0,
            hole_count: 0,
            used_fallback: false,
        };
    }

    // 1. 提取原始 Alpha 并执行双次 [1, 2, 1] 可分离低通模糊
    let mut alpha_f = vec![0.0f32; w * h];
    let mut has_any_solid = false;
    for i in 0..(w * h) {
        let a = layer.rgba[i * 4 + 3];
        if a > 0 {
            has_any_solid = true;
        }
        alpha_f[i] = a as f32;
    }
    if !has_any_solid {
        return GeneratedMesh {
            positions: Vec::new(),
            uvs: Vec::new(),
            indices: Vec::new(),
            outer_contour_count: 0,
            hole_count: 0,
            used_fallback: false,
        };
    }

    let blurred = blur_121_twice(&alpha_f, w, h);

    // 2. 95 分位自适应阈值（过滤孤立半透明极微噪点进入主轮廓，防止碎点撕裂轮廓）
    let mut non_zero: Vec<f32> = blurred.iter().copied().filter(|&v| v > 0.5).collect();
    let threshold = if non_zero.is_empty() {
        8.0
    } else {
        non_zero.sort_by(|a, b| a.total_cmp(b));
        let p95_idx = ((non_zero.len() as f32) * 0.95) as usize;
        let p95 = non_zero[p95_idx.min(non_zero.len() - 1)];
        (p95 * 0.08).clamp(3.0, 24.0)
    };

    let mut solid = vec![false; w * h];
    for i in 0..(w * h) {
        solid[i] = blurred[i] >= threshold || layer.rgba[i * 4 + 3] >= 12;
    }
    // 若整层全是极低透明（1..11），兜底纳入全部 alpha > 0
    if !solid.iter().any(|&v| v) {
        for i in 0..(w * h) {
            solid[i] = layer.rgba[i * 4 + 3] > 0;
        }
    }

    // SoulRig v6：轮廓追踪前执行 1–2px 形态学闭运算（膨胀→腐蚀 + 保底原前景），
    // 消除 1–2px 针孔与细微断裂碎片，产出连贯整体网格并大幅减少离散补片矩形。
    if w >= 6 && h >= 6 {
        let radius: isize = if w.min(h) >= 48 { 2 } else { 1 };
        solid = morphological_close_mask(&solid, w, h, radius);
    }

    // 3. 像素角点格网右手法则轮廓追踪
    let raw_loops = trace_pixel_corner_contours(&solid, w, h);
    let mut outers: Vec<Vec<[f64; 2]>> = Vec::new();
    let mut holes: Vec<Vec<[f64; 2]>> = Vec::new();

    for lp in raw_loops {
        if lp.len() < 3 {
            continue;
        }
        let area = polygon_signed_area(&lp);
        if area > 1.0 {
            outers.push(lp);
        } else if area < -(options.min_hole_area as f64) {
            holes.push(lp);
        }
    }

    if outers.is_empty() {
        return fallback_grid_mesh(layer, options);
    }

    // 根据图层尺寸自适应网格密度：小五官更细密，2K 大块长发适度放宽步长以控点在高效柔和区间
    let diag = ((w * w + h * h) as f32).sqrt();
    let scaled_large_step = if diag > 640.0 {
        (diag / 26.0).max(options.grid_step)
    } else {
        options.grid_step
    };
    let eff_step = (scaled_large_step.min((diag / 8.0).max(7.0))).max(6.0) as f64;
    let eff_eps = (options.simplify_epsilon.min(eff_step as f32 * 0.25)).max(0.8) as f64;
    let base_margin = options.outer_margin.max(1.0) as f64;

    // 将孔洞分配到包含它的最小外轮廓
    let mut outer_holes: Vec<Vec<Vec<[f64; 2]>>> = vec![Vec::new(); outers.len()];
    let mut kept_holes = 0usize;
    for hole in holes {
        let probe = hole[0];
        let mut best_outer: Option<(usize, f64)> = None;
        for (oi, outer) in outers.iter().enumerate() {
            if point_in_polygon(probe, outer) {
                let area = polygon_signed_area(outer);
                if best_outer.is_none_or(|(_, ba)| area < ba) {
                    best_outer = Some((oi, area));
                }
            }
        }
        if let Some((oi, _)) = best_outer {
            outer_holes[oi].push(hole);
            kept_holes += 1;
        }
    }

    // 4. 轮廓三角剖分 + 覆盖率自检 + 外扩增量重试（严禁因少量边界/孤立半透明碎像素误杀为死矩格！）
    let margin_attempts = [base_margin, base_margin + 2.5, base_margin + 5.0];
    let mut best_pts: Vec<[f64; 2]> = Vec::new();
    let mut best_indices: Vec<u32> = Vec::new();
    let mut best_report = CoverageReport::default();

    for (attempt_idx, &margin) in margin_attempts.iter().enumerate() {
        let (mut cand_pts, mut cand_indices) = build_contours_triangulation(
            &outers,
            &outer_holes,
            eff_step,
            if attempt_idx == 0 { eff_eps } else { (eff_eps * 0.72).max(0.7) },
            margin,
            options.min_hole_area as f64,
            options.max_refine_rounds,
            w as f64,
            h as f64,
        );

        if cand_indices.is_empty() {
            continue;
        }

        let mut report = analyze_alpha_coverage(layer, &cand_pts, &cand_indices);

        // 若仅有少量未覆盖实心或边界碎点，追加局部包围补片，绝不丢弃整张轮廓三角网
        if report.uncovered_solid > 0 && report.solid_coverage_ratio() >= 0.96 {
            append_local_uncovered_patches(
                &report.uncovered_clusters,
                w as f64,
                h as f64,
                &mut cand_pts,
                &mut cand_indices,
            );
            report = analyze_alpha_coverage(layer, &cand_pts, &cand_indices);
        }

        let better = best_indices.is_empty()
            || report.solid_coverage_ratio() > best_report.solid_coverage_ratio() + 1e-6
            || (report.solid_coverage_ratio() >= best_report.solid_coverage_ratio() - 1e-6
                && report.all_coverage_ratio() > best_report.all_coverage_ratio());
        if better {
            best_pts = cand_pts;
            best_indices = cand_indices;
            best_report = report;
        }

        // 达到高实心面积覆盖阈值即采纳（孤立半透明边缘碎像素绝不触发全图退化！）
        if best_report.solid_coverage_ratio() >= 0.996
            && (best_report.all_coverage_ratio() >= 0.990 || best_report.uncovered_solid == 0)
        {
            break;
        }
    }

    // 仅当网格为空或实心面积覆盖率显著低于 99.0% 时才触发自适应高密网格回退（上限 48×48）
    if best_indices.is_empty() || best_report.solid_coverage_ratio() < 0.990 {
        return fallback_grid_mesh(layer, options);
    }

    // 6. 映射到画布世界坐标与精准归一化 UV
    let mut positions = Vec::with_capacity(best_pts.len());
    let mut uvs = Vec::with_capacity(best_pts.len());
    let wf = w as f32;
    let hf = h as f32;
    for pt in best_pts {
        let lx = pt[0] as f32;
        let ly = pt[1] as f32;
        positions.push([layer.left as f32 + lx, layer.top as f32 + ly]);
        uvs.push([(lx / wf).clamp(0.0, 1.0), (ly / hf).clamp(0.0, 1.0)]);
    }

    GeneratedMesh {
        positions,
        uvs,
        indices: best_indices,
        outer_contour_count: outers.len(),
        hole_count: kept_holes,
        used_fallback: false,
    }
}

#[allow(clippy::too_many_arguments)]
fn build_contours_triangulation(
    outers: &[Vec<[f64; 2]>],
    outer_holes: &[Vec<Vec<[f64; 2]>>],
    eff_step: f64,
    eff_eps: f64,
    margin: f64,
    min_hole_area: f64,
    max_refine_rounds: usize,
    max_w: f64,
    max_h: f64,
) -> (Vec<[f64; 2]>, Vec<u32>) {
    let mut all_local_pts: Vec<[f64; 2]> = Vec::new();
    let mut all_indices: Vec<u32> = Vec::new();

    for (oi, raw_outer) in outers.iter().enumerate() {
        let simp_outer = simplify_closed_polygon(raw_outer, eff_eps);
        let expanded_outer = expand_polygon_outward(&simp_outer, margin, max_w, max_h);
        if expanded_outer.len() < 3 || polygon_signed_area(&expanded_outer) <= 1.0 {
            continue;
        }

        let mut simp_holes: Vec<Vec<[f64; 2]>> = Vec::new();
        for h_poly in &outer_holes[oi] {
            let sh = simplify_closed_polygon(h_poly, eff_eps);
            let shrunk = shrink_hole_polygon(&sh, 0.5);
            if shrunk.len() >= 3 && polygon_signed_area(&shrunk).abs() >= min_hole_area {
                simp_holes.push(shrunk);
            }
        }

        let (mut pts, tris) = triangulate_domain(
            &expanded_outer,
            &simp_holes,
            eff_step,
            max_refine_rounds,
        );
        if tris.is_empty() {
            continue;
        }

        // 轮廓锁定最小角 Laplacian 平滑优化（消除内部狭长锐角三角形，严格锁定外轮廓与孔洞边界）
        laplacian_smooth_interior(&mut pts, &tris, 4, 0.35);

        let base_idx = all_local_pts.len() as u32;
        all_local_pts.extend(pts);
        for [a, b, c] in tris {
            all_indices.push(base_idx + a as u32);
            all_indices.push(base_idx + b as u32);
            all_indices.push(base_idx + c as u32);
        }
    }

    (all_local_pts, all_indices)
}

/// 回退保护：为极端奇异形状生成带 `outer_margin` 的自适应高密规则剖分（上限提升至 48×48 保持曲面柔顺）。
fn fallback_grid_mesh(layer: &PsdLayer, options: &MeshGenOptions) -> GeneratedMesh {
    let w = layer.width as usize;
    let h = layer.height as usize;
    let mut min_x = w;
    let mut min_y = h;
    let mut max_x = 0usize;
    let mut max_y = 0usize;
    let mut any = false;
    for y in 0..h {
        for x in 0..w {
            if layer.rgba[(y * w + x) * 4 + 3] > 0 {
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x + 1);
                max_y = max_y.max(y + 1);
                any = true;
            }
        }
    }
    if !any {
        return GeneratedMesh {
            positions: Vec::new(),
            uvs: Vec::new(),
            indices: Vec::new(),
            outer_contour_count: 0,
            hole_count: 0,
            used_fallback: false,
        };
    }

    let m = options.outer_margin.max(1.0);
    let x0 = (min_x as f32 - m).max(0.0);
    let y0 = (min_y as f32 - m).max(0.0);
    let x1 = (max_x as f32 + m).min(w as f32);
    let y1 = (max_y as f32 + m).min(h as f32);
    let step = options.grid_step.max(8.0);
    let cols = (((x1 - x0) / step).ceil() as usize).clamp(2, 48);
    let rows = (((y1 - y0) / step).ceil() as usize).clamp(2, 48);

    let mut positions = Vec::with_capacity((cols + 1) * (rows + 1));
    let mut uvs = Vec::with_capacity((cols + 1) * (rows + 1));
    for r in 0..=rows {
        let ty = r as f32 / rows as f32;
        let ly = y0 + (y1 - y0) * ty;
        for c in 0..=cols {
            let tx = c as f32 / cols as f32;
            let lx = x0 + (x1 - x0) * tx;
            positions.push([layer.left as f32 + lx, layer.top as f32 + ly]);
            uvs.push([
                (lx / w as f32).clamp(0.0, 1.0),
                (ly / h as f32).clamp(0.0, 1.0),
            ]);
        }
    }
    let mut indices = Vec::with_capacity(cols * rows * 6);
    for r in 0..rows {
        for c in 0..cols {
            let i00 = (r * (cols + 1) + c) as u32;
            let i10 = i00 + 1;
            let i01 = ((r + 1) * (cols + 1) + c) as u32;
            let i11 = i01 + 1;
            indices.extend_from_slice(&[i00, i10, i11, i00, i11, i01]);
        }
    }
    GeneratedMesh {
        positions,
        uvs,
        indices,
        outer_contour_count: 1,
        hole_count: 0,
        used_fallback: true,
    }
}

// ============================================================================
// 1. 双次可分离 [1, 2, 1] 模糊 & 形态学闭运算
// ============================================================================

/// 对二值前景掩码执行半径 `radius`（1 或 2 像素）的形态学闭运算（圆盘膨胀→腐蚀，并保持 `close(S) ⊇ S`）。
fn morphological_close_mask(src: &[bool], w: usize, h: usize, radius: isize) -> Vec<bool> {
    let r2 = if radius <= 1 { 2 } else { radius * radius + 1 };
    let mut offsets: Vec<(isize, isize)> = Vec::new();
    for dy in -radius..=radius {
        for dx in -radius..=radius {
            if dx * dx + dy * dy <= r2 {
                offsets.push((dx, dy));
            }
        }
    }

    let mut dilated = vec![false; w * h];
    for y in 0..h {
        let yi = y as isize;
        let row = y * w;
        for x in 0..w {
            if !src[row + x] {
                continue;
            }
            let xi = x as isize;
            for &(dx, dy) in &offsets {
                let nx = xi + dx;
                let ny = yi + dy;
                if nx >= 0 && nx < w as isize && ny >= 0 && ny < h as isize {
                    dilated[ny as usize * w + nx as usize] = true;
                }
            }
        }
    }

    let mut closed = vec![false; w * h];
    for y in 0..h {
        let yi = y as isize;
        let row = y * w;
        for x in 0..w {
            let idx = row + x;
            if src[idx] {
                closed[idx] = true;
                continue;
            }
            if !dilated[idx] {
                continue;
            }
            let xi = x as isize;
            let mut all_in = true;
            for &(dx, dy) in &offsets {
                let nx = xi + dx;
                let ny = yi + dy;
                if nx < 0 || nx >= w as isize || ny < 0 || ny >= h as isize {
                    all_in = false;
                    break;
                }
                if !dilated[ny as usize * w + nx as usize] {
                    all_in = false;
                    break;
                }
            }
            closed[idx] = all_in;
        }
    }
    closed
}

fn blur_121_once(src: &[f32], w: usize, h: usize) -> Vec<f32> {
    let mut tmp = vec![0.0f32; w * h];
    for y in 0..h {
        let row = y * w;
        for x in 0..w {
            let l = if x > 0 { src[row + x - 1] } else { 0.0 };
            let c = src[row + x];
            let r = if x + 1 < w { src[row + x + 1] } else { 0.0 };
            tmp[row + x] = (l + 2.0 * c + r) * 0.25;
        }
    }
    let mut dst = vec![0.0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            let u = if y > 0 { tmp[(y - 1) * w + x] } else { 0.0 };
            let c = tmp[y * w + x];
            let d = if y + 1 < h { tmp[(y + 1) * w + x] } else { 0.0 };
            dst[y * w + x] = (u + 2.0 * c + d) * 0.25;
        }
    }
    dst
}

fn blur_121_twice(src: &[f32], w: usize, h: usize) -> Vec<f32> {
    let p1 = blur_121_once(src, w, h);
    blur_121_once(&p1, w, h)
}

// ============================================================================
// 2. 像素角点格网右手法则轮廓追踪
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DirectedEdge {
    from: (usize, usize),
    to: (usize, usize),
    /// 方向编码：0=Right(+x), 1=Down(+y), 2=Left(-x), 3=Up(-y)
    dir: u8,
}

fn trace_pixel_corner_contours(solid: &[bool], w: usize, h: usize) -> Vec<Vec<[f64; 2]>> {
    let is_solid = |x: isize, y: isize| -> bool {
        if x < 0 || y < 0 || x >= w as isize || y >= h as isize {
            false
        } else {
            solid[(y as usize) * w + (x as usize)]
        }
    };

    let mut edges: Vec<DirectedEdge> = Vec::new();
    let mut adj: HashMap<(usize, usize), Vec<usize>> = HashMap::new();

    for y in 0..h {
        for x in 0..w {
            if !solid[y * w + x] {
                continue;
            }
            let xi = x as isize;
            let yi = y as isize;
            // 顶边 (x,y)->(x+1,y)
            if !is_solid(xi, yi - 1) {
                let idx = edges.len();
                edges.push(DirectedEdge { from: (x, y), to: (x + 1, y), dir: 0 });
                adj.entry((x, y)).or_default().push(idx);
            }
            // 右边 (x+1,y)->(x+1,y+1)
            if !is_solid(xi + 1, yi) {
                let idx = edges.len();
                edges.push(DirectedEdge { from: (x + 1, y), to: (x + 1, y + 1), dir: 1 });
                adj.entry((x + 1, y)).or_default().push(idx);
            }
            // 底边 (x+1,y+1)->(x,y+1)
            if !is_solid(xi, yi + 1) {
                let idx = edges.len();
                edges.push(DirectedEdge { from: (x + 1, y + 1), to: (x, y + 1), dir: 2 });
                adj.entry((x + 1, y + 1)).or_default().push(idx);
            }
            // 左边 (x,y+1)->(x,y)
            if !is_solid(xi - 1, yi) {
                let idx = edges.len();
                edges.push(DirectedEdge { from: (x, y + 1), to: (x, y), dir: 3 });
                adj.entry((x, y + 1)).or_default().push(idx);
            }
        }
    }

    let mut visited = vec![false; edges.len()];
    let mut loops = Vec::new();

    for start_idx in 0..edges.len() {
        if visited[start_idx] {
            continue;
        }
        let mut loop_pts: Vec<(usize, usize)> = Vec::new();
        let mut curr_idx = start_idx;
        let start_node = edges[start_idx].from;

        loop {
            if visited[curr_idx] {
                break;
            }
            visited[curr_idx] = true;
            let e = edges[curr_idx];
            loop_pts.push(e.from);

            let next_node = e.to;
            if next_node == start_node {
                break;
            }
            let Some(candidates) = adj.get(&next_node) else {
                break;
            };
            // 右手法则选下一步：优先相对当前入方向最右转（顺时针保持实体在右侧）
            // 方向编码 0=R, 1=D, 2=L, 3=U；右转优先级顺序：(dir+1)%4, dir, (dir+3)%4, (dir+2)%4
            let pref = [
                (e.dir + 1) % 4,
                e.dir,
                (e.dir + 3) % 4,
                (e.dir + 2) % 4,
            ];
            let mut chosen: Option<usize> = None;
            for &want_dir in &pref {
                if let Some(&cand) = candidates
                    .iter()
                    .find(|&&ci| !visited[ci] && edges[ci].dir == want_dir)
                {
                    chosen = Some(cand);
                    break;
                }
            }
            match chosen {
                Some(next_i) => curr_idx = next_i,
                None => break,
            }
        }

        if loop_pts.len() >= 3 {
            let compressed = remove_collinear_grid_points(&loop_pts);
            if compressed.len() >= 3 {
                loops.push(
                    compressed
                        .into_iter()
                        .map(|(px, py)| [px as f64, py as f64])
                        .collect(),
                );
            }
        }
    }

    loops
}

fn remove_collinear_grid_points(pts: &[(usize, usize)]) -> Vec<(usize, usize)> {
    let n = pts.len();
    if n < 3 {
        return pts.to_vec();
    }
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let prev = pts[(i + n - 1) % n];
        let curr = pts[i];
        let next = pts[(i + 1) % n];
        let dx1 = curr.0 as isize - prev.0 as isize;
        let dy1 = curr.1 as isize - prev.1 as isize;
        let dx2 = next.0 as isize - curr.0 as isize;
        let dy2 = next.1 as isize - curr.1 as isize;
        if dx1 * dy2 - dy1 * dx2 != 0 {
            out.push(curr);
        }
    }
    out
}

// ============================================================================
// 3. 多边形几何辅助、Douglas-Peucker 简化与限幅外扩
// ============================================================================

/// 屏幕坐标（Y 向下）下，顺时针外轮廓返回正面积，逆时针孔洞返回负面积。
fn polygon_signed_area(poly: &[[f64; 2]]) -> f64 {
    let n = poly.len();
    if n < 3 {
        return 0.0;
    }
    let mut sum = 0.0;
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        sum += a[0] * b[1] - b[0] * a[1];
    }
    sum * 0.5
}

fn dist_sq_point_segment(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let len2 = dx * dx + dy * dy;
    if len2 < 1e-12 {
        return (p[0] - a[0]).powi(2) + (p[1] - a[1]).powi(2);
    }
    let t = (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len2).clamp(0.0, 1.0);
    let qx = a[0] + dx * t;
    let qy = a[1] + dy * t;
    (p[0] - qx).powi(2) + (p[1] - qy).powi(2)
}

fn dp_open(pts: &[[f64; 2]], eps_sq: f64, out: &mut Vec<[f64; 2]>) {
    if pts.len() <= 2 {
        out.extend_from_slice(pts);
        return;
    }
    let first = pts[0];
    let last = pts[pts.len() - 1];
    let mut max_d2 = -1.0f64;
    let mut split = 0usize;
    for (i, &p) in pts.iter().enumerate().skip(1).take(pts.len() - 2) {
        let d2 = dist_sq_point_segment(p, first, last);
        if d2 > max_d2 {
            max_d2 = d2;
            split = i;
        }
    }
    if max_d2 > eps_sq {
        let mut left = Vec::new();
        dp_open(&pts[..=split], eps_sq, &mut left);
        let mut right = Vec::new();
        dp_open(&pts[split..], eps_sq, &mut right);
        out.extend_from_slice(&left[..left.len().saturating_sub(1)]);
        out.extend_from_slice(&right);
    } else {
        out.push(first);
        out.push(last);
    }
}

fn simplify_closed_polygon(poly: &[[f64; 2]], eps: f64) -> Vec<[f64; 2]> {
    let n = poly.len();
    if n <= 4 {
        return poly.to_vec();
    }
    // 找距离首点最远的对角顶点，将闭合环拆成两段开折线
    let mut far_idx = n / 2;
    let mut max_d2 = -1.0f64;
    for (i, &p) in poly.iter().enumerate().skip(1) {
        let d2 = (p[0] - poly[0][0]).powi(2) + (p[1] - poly[0][1]).powi(2);
        if d2 > max_d2 {
            max_d2 = d2;
            far_idx = i;
        }
    }
    let eps_sq = eps * eps;
    let mut seg1 = Vec::new();
    dp_open(&poly[..=far_idx], eps_sq, &mut seg1);
    let mut part2: Vec<[f64; 2]> = poly[far_idx..].to_vec();
    part2.push(poly[0]);
    let mut seg2 = Vec::new();
    dp_open(&part2, eps_sq, &mut seg2);

    let mut res = Vec::with_capacity(seg1.len() + seg2.len());
    res.extend_from_slice(&seg1[..seg1.len().saturating_sub(1)]);
    res.extend_from_slice(&seg2[..seg2.len().saturating_sub(1)]);

    if res.len() < 3 {
        poly.to_vec()
    } else {
        res
    }
}

/// 对顺时针外轮廓沿角平分线外推 `margin`（斜接限幅防尖角爆炸）
fn expand_polygon_outward(poly: &[[f64; 2]], margin: f64, max_w: f64, max_h: f64) -> Vec<[f64; 2]> {
    let n = poly.len();
    if n < 3 {
        return poly.to_vec();
    }
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let prev = poly[(i + n - 1) % n];
        let curr = poly[i];
        let next = poly[(i + 1) % n];

        let e1 = [curr[0] - prev[0], curr[1] - prev[1]];
        let e2 = [next[0] - curr[0], next[1] - curr[1]];
        let l1 = (e1[0] * e1[0] + e1[1] * e1[1]).sqrt();
        let l2 = (e2[0] * e2[0] + e2[1] * e2[1]).sqrt();

        if l1 < 1e-9 || l2 < 1e-9 {
            out.push(curr);
            continue;
        }
        // Y 向下且轮廓顺时针（实体在边右侧）：外法线为左侧法线 `(dy, -dx)`
        let n1 = [e1[1] / l1, -e1[0] / l1];
        let n2 = [e2[1] / l2, -e2[0] / l2];
        let mut bx = n1[0] + n2[0];
        let mut by = n1[1] + n2[1];
        let bl = (bx * bx + by * by).sqrt();
        let offset = if bl < 1e-6 {
            [n1[0] * margin, n1[1] * margin]
        } else {
            bx /= bl;
            by /= bl;
            let dot = (bx * n1[0] + by * n1[1]).max(0.45); // 斜接限幅 <= 2.2x
            let scale = margin / dot;
            [bx * scale, by * scale]
        };

        out.push([
            (curr[0] + offset[0]).clamp(-margin, max_w + margin),
            (curr[1] + offset[1]).clamp(-margin, max_h + margin),
        ]);
    }
    out
}

/// 孔洞（逆时针）略向孔洞内部收缩，避免切掉边缘实心像素
fn shrink_hole_polygon(hole: &[[f64; 2]], amount: f64) -> Vec<[f64; 2]> {
    let n = hole.len();
    if n < 3 {
        return hole.to_vec();
    }
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let prev = hole[(i + n - 1) % n];
        let curr = hole[i];
        let next = hole[(i + 1) % n];
        let e1 = [curr[0] - prev[0], curr[1] - prev[1]];
        let e2 = [next[0] - curr[0], next[1] - curr[1]];
        let l1 = (e1[0] * e1[0] + e1[1] * e1[1]).sqrt();
        let l2 = (e2[0] * e2[0] + e2[1] * e2[1]).sqrt();
        if l1 < 1e-9 || l2 < 1e-9 {
            out.push(curr);
            continue;
        }
        // 逆时针孔洞内部在边左侧 `(dy, -dx)`
        let n1 = [e1[1] / l1, -e1[0] / l1];
        let n2 = [e2[1] / l2, -e2[0] / l2];
        let mut bx = n1[0] + n2[0];
        let mut by = n1[1] + n2[1];
        let bl = (bx * bx + by * by).sqrt();
        if bl < 1e-6 {
            out.push([curr[0] + n1[0] * amount, curr[1] + n1[1] * amount]);
        } else {
            bx /= bl;
            by /= bl;
            let dot = (bx * n1[0] + by * n1[1]).max(0.5);
            out.push([curr[0] + bx * amount / dot, curr[1] + by * amount / dot]);
        }
    }
    out
}

fn point_in_polygon(p: [f64; 2], poly: &[[f64; 2]]) -> bool {
    let n = poly.len();
    if n < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        let pi = poly[i];
        let pj = poly[j];
        let intersect = ((pi[1] > p[1]) != (pj[1] > p[1]))
            && (p[0] < (pj[0] - pi[0]) * (p[1] - pi[1]) / (pj[1] - pi[1] + 1e-18) + pi[0]);
        if intersect {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn min_dist_sq_to_poly_edges(p: [f64; 2], poly: &[[f64; 2]]) -> f64 {
    let n = poly.len();
    let mut best = f64::INFINITY;
    for i in 0..n {
        let d2 = dist_sq_point_segment(p, poly[i], poly[(i + 1) % n]);
        if d2 < best {
            best = d2;
        }
    }
    best
}

fn subdivide_polygon_points(poly: &[[f64; 2]], max_seg_len: f64, out: &mut Vec<[f64; 2]>) {
    let n = poly.len();
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        let dist = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
        let segs = (dist / max_seg_len).ceil().max(1.0) as usize;
        for s in 0..segs {
            let t = s as f64 / segs as f64;
            out.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
        }
    }
}

// ============================================================================
// 4. Bowyer-Watson Delaunay 三角剖分 + 域外/孔洞裁切 + 长边加密
// ============================================================================

#[inline]
fn orient2d(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

/// 判断点 `p` 是否严格位于三角形 `(a, b, c)` 外接圆内（假设 `orient2d(a,b,c) > 0`）。
fn in_circumcircle(a: [f64; 2], b: [f64; 2], c: [f64; 2], p: [f64; 2]) -> bool {
    let ax = a[0] - p[0];
    let ay = a[1] - p[1];
    let bx = b[0] - p[0];
    let by = b[1] - p[1];
    let cx = c[0] - p[0];
    let cy = c[1] - p[1];

    let a2 = ax * ax + ay * ay;
    let b2 = bx * bx + by * by;
    let c2 = cx * cx + cy * cy;

    let det = a2 * (bx * cy - by * cx)
        - b2 * (ax * cy - ay * cx)
        + c2 * (ax * by - ay * bx);
    det > 1e-10
}

fn bowyer_watson_delaunay(points: &[[f64; 2]]) -> Vec<[usize; 3]> {
    let n = points.len();
    if n < 3 {
        return Vec::new();
    }

    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for &p in points {
        min_x = min_x.min(p[0]);
        min_y = min_y.min(p[1]);
        max_x = max_x.max(p[0]);
        max_y = max_y.max(p[1]);
    }
    let dx = (max_x - min_x).max(1.0);
    let dy = (max_y - min_y).max(1.0);
    let dmax = dx.max(dy);
    let mid_x = (min_x + max_x) * 0.5;
    let mid_y = (min_y + max_y) * 0.5;

    // 构造足够大的 Super-Triangle（统一 orient2d > 0 绕序）
    let mut pts = points.to_vec();
    let s0 = n;
    let s1 = n + 1;
    let s2 = n + 2;
    pts.push([mid_x - 20.0 * dmax, mid_y - 10.0 * dmax]);
    pts.push([mid_x + 20.0 * dmax, mid_y - 10.0 * dmax]);
    pts.push([mid_x, mid_y + 25.0 * dmax]);

    let mut super_tri = [s0, s1, s2];
    if orient2d(pts[s0], pts[s1], pts[s2]) < 0.0 {
        super_tri.swap(1, 2);
    }

    let mut tris: Vec<[usize; 3]> = vec![super_tri];

    for p_idx in 0..n {
        let p = pts[p_idx];
        let mut bad_flags = vec![false; tris.len()];
        let mut any_bad = false;
        for (ti, &[a, b, c]) in tris.iter().enumerate() {
            if in_circumcircle(pts[a], pts[b], pts[c], p) {
                bad_flags[ti] = true;
                any_bad = true;
            }
        }
        if !any_bad {
            continue;
        }

        // 收集坏三角形空腔的外边界有向边（只出现 1 次的无向边）
        let mut edge_counts: HashMap<(usize, usize), (usize, usize, usize)> = HashMap::new();
        for (ti, &[a, b, c]) in tris.iter().enumerate() {
            if !bad_flags[ti] {
                continue;
            }
            for &(u, v) in &[(a, b), (b, c), (c, a)] {
                let key = if u < v { (u, v) } else { (v, u) };
                edge_counts
                    .entry(key)
                    .and_modify(|e| e.2 += 1)
                    .or_insert((u, v, 1));
            }
        }

        // 保留好三角形
        let mut next_tris = Vec::with_capacity(tris.len() + edge_counts.len());
        for (ti, tri) in tris.into_iter().enumerate() {
            if !bad_flags[ti] {
                next_tris.push(tri);
            }
        }

        // 用空腔边界边与新点建立新三角形
        for (_, (u, v, count)) in edge_counts {
            if count == 1 {
                let mut tri = [u, v, p_idx];
                let area2 = orient2d(pts[tri[0]], pts[tri[1]], pts[tri[2]]);
                if area2.abs() < 1e-9 {
                    continue;
                }
                if area2 < 0.0 {
                    tri.swap(1, 2);
                }
                next_tris.push(tri);
            }
        }
        tris = next_tris;
    }

    // 移除包含 Super-Triangle 顶点的三角形和退化三角形
    tris.retain(|&[a, b, c]| {
        a < n
            && b < n
            && c < n
            && orient2d(points[a], points[b], points[c]).abs() > 1e-4
    });
    tris
}

fn deduplicate_points(pts: Vec<[f64; 2]>, min_dist: f64) -> Vec<[f64; 2]> {
    let min_d2 = min_dist * min_dist;
    let mut kept: Vec<[f64; 2]> = Vec::with_capacity(pts.len());
    for p in pts {
        if !kept
            .iter()
            .any(|q| (p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) < min_d2)
        {
            kept.push(p);
        }
    }
    kept
}

fn filter_domain_triangles(
    pts: &[[f64; 2]],
    tris: Vec<[usize; 3]>,
    outer: &[[f64; 2]],
    holes: &[Vec<[f64; 2]>],
) -> Vec<[usize; 3]> {
    let mut kept = Vec::with_capacity(tris.len());
    for [a, b, c] in tris {
        let pa = pts[a];
        let pb = pts[b];
        let pc = pts[c];
        if orient2d(pa, pb, pc).abs() <= 1e-4 {
            continue;
        }
        let centroid = [
            (pa[0] + pb[0] + pc[0]) / 3.0,
            (pa[1] + pb[1] + pc[1]) / 3.0,
        ];
        if !point_in_polygon(centroid, outer) {
            continue;
        }
        if holes.iter().any(|h| point_in_polygon(centroid, h)) {
            continue;
        }
        let tri = if orient2d(pa, pb, pc) > 0.0 {
            [a, b, c]
        } else {
            [a, c, b]
        };
        kept.push(tri);
    }
    kept
}

fn triangulate_domain(
    outer: &[[f64; 2]],
    holes: &[Vec<[f64; 2]>],
    grid_step: f64,
    max_refine_rounds: usize,
) -> (Vec<[f64; 2]>, Vec<[usize; 3]>) {
    let mut pts: Vec<[f64; 2]> = Vec::new();
    // 边界细分点
    subdivide_polygon_points(outer, grid_step, &mut pts);
    for h in holes {
        subdivide_polygon_points(h, grid_step, &mut pts);
    }

    // 内部自适应六边形/错位格网撒点
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for &p in outer {
        min_x = min_x.min(p[0]);
        min_y = min_y.min(p[1]);
        max_x = max_x.max(p[0]);
        max_y = max_y.max(p[1]);
    }
    let min_clearance_sq = (grid_step * 0.35).powi(2);
    let dy = grid_step * 0.866;
    let mut row = 0usize;
    let mut y = min_y + dy * 0.5;
    while y < max_y {
        let x_off = if row % 2 == 1 { grid_step * 0.5 } else { 0.0 };
        let mut x = min_x + x_off + grid_step * 0.5;
        while x < max_x {
            let p = [x, y];
            if point_in_polygon(p, outer)
                && !holes.iter().any(|h| point_in_polygon(p, h))
                && min_dist_sq_to_poly_edges(p, outer) >= min_clearance_sq
                && holes
                    .iter()
                    .all(|h| min_dist_sq_to_poly_edges(p, h) >= min_clearance_sq)
            {
                pts.push(p);
            }
            x += grid_step;
        }
        y += dy;
        row += 1;
    }

    pts = deduplicate_points(pts, 0.75);
    let mut tris = filter_domain_triangles(&pts, bowyer_watson_delaunay(&pts), outer, holes);

    // 长边加密：将超长内部边插入中点后重新执行 Delaunay 剖分
    let long_edge_sq = (grid_step * 1.48).powi(2);
    for _ in 0..max_refine_rounds {
        let mut new_pts: Vec<[f64; 2]> = Vec::new();
        for &[a, b, c] in &tris {
            for &(u, v) in &[(a, b), (b, c), (c, a)] {
                let pu = pts[u];
                let pv = pts[v];
                let d2 = (pu[0] - pv[0]).powi(2) + (pu[1] - pv[1]).powi(2);
                if d2 > long_edge_sq {
                    let mid = [(pu[0] + pv[0]) * 0.5, (pu[1] + pv[1]) * 0.5];
                    if point_in_polygon(mid, outer)
                        && !holes.iter().any(|h| point_in_polygon(mid, h))
                    {
                        new_pts.push(mid);
                    }
                }
            }
        }
        if new_pts.is_empty() {
            break;
        }
        let prev_len = pts.len();
        pts.extend(new_pts);
        pts = deduplicate_points(pts, grid_step * 0.28);
        if pts.len() == prev_len {
            break;
        }
        tris = filter_domain_triangles(&pts, bowyer_watson_delaunay(&pts), outer, holes);
    }

    (pts, tris)
}

// ============================================================================
// 5. 轮廓锁定最小角 Laplacian 平滑优化 + 面积覆盖率分析与局部补片
// ============================================================================

#[inline]
fn tri_min_angle_rad(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    let ab = (b[0] - a[0]).hypot(b[1] - a[1]).max(1e-9);
    let bc = (c[0] - b[0]).hypot(c[1] - b[1]).max(1e-9);
    let ca = (a[0] - c[0]).hypot(a[1] - c[1]).max(1e-9);
    let cos_a = ((ab * ab + ca * ca - bc * bc) / (2.0 * ab * ca)).clamp(-1.0, 1.0);
    let cos_b = ((ab * ab + bc * bc - ca * ca) / (2.0 * ab * bc)).clamp(-1.0, 1.0);
    let cos_c = ((bc * bc + ca * ca - ab * ab) / (2.0 * bc * ca)).clamp(-1.0, 1.0);
    cos_a.acos().min(cos_b.acos()).min(cos_c.acos())
}

/// 保持全部外轮廓与孔洞边界顶点严格锁定，对内部顶点执行带最小角保护的 Laplacian 平滑优化。
fn laplacian_smooth_interior(
    pts: &mut [[f64; 2]],
    tris: &[[usize; 3]],
    rounds: usize,
    lambda: f64,
) {
    let n = pts.len();
    if n < 4 || tris.is_empty() {
        return;
    }

    // 统计有向边出现情况：仅有单向边（无反向配对）的边即边界边，端点严格锁定
    let mut directed_edges: HashSet<(usize, usize)> = HashSet::with_capacity(tris.len() * 3);
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut incident_tris: Vec<Vec<usize>> = vec![Vec::new(); n];

    for (ti, &[a, b, c]) in tris.iter().enumerate() {
        for &(u, v) in &[(a, b), (b, c), (c, a)] {
            directed_edges.insert((u, v));
            if !adj[u].contains(&v) {
                adj[u].push(v);
            }
            if !adj[v].contains(&u) {
                adj[v].push(u);
            }
        }
        incident_tris[a].push(ti);
        incident_tris[b].push(ti);
        incident_tris[c].push(ti);
    }

    let mut locked = vec![false; n];
    for &(u, v) in &directed_edges {
        if !directed_edges.contains(&(v, u)) {
            locked[u] = true;
            locked[v] = true;
        }
    }

    let min_keep_angle = 20.0f64.to_radians();
    for _ in 0..rounds {
        for v in 0..n {
            if locked[v] || adj[v].is_empty() || incident_tris[v].is_empty() {
                continue;
            }
            let mut sx = 0.0;
            let mut sy = 0.0;
            for &nb in &adj[v] {
                sx += pts[nb][0];
                sy += pts[nb][1];
            }
            let inv = 1.0 / adj[v].len() as f64;
            let orig = pts[v];
            let cand = [
                orig[0] + (sx * inv - orig[0]) * lambda,
                orig[1] + (sy * inv - orig[1]) * lambda,
            ];

            // 校验移动后所有邻接三角形均严格保持正向无翻转且最小角改善或不恶化
            let mut before_min = f64::INFINITY;
            let mut after_min = f64::INFINITY;
            let mut valid = true;

            for &ti in &incident_tris[v] {
                let [a, b, c] = tris[ti];
                let pa = pts[a];
                let pb = pts[b];
                let pc = pts[c];
                before_min = before_min.min(tri_min_angle_rad(pa, pb, pc));

                let qa = if a == v { cand } else { pa };
                let qb = if b == v { cand } else { pb };
                let qc = if c == v { cand } else { pc };
                if orient2d(qa, qb, qc) <= 1e-3 {
                    valid = false;
                    break;
                }
                after_min = after_min.min(tri_min_angle_rad(qa, qb, qc));
            }

            if valid && (after_min >= before_min - 1e-4 || after_min >= min_keep_angle) {
                pts[v] = cand;
            }
        }
    }
}

#[derive(Debug, Default)]
struct CoverageReport {
    solid_pixels: usize,
    uncovered_solid: usize,
    all_alpha_pixels: usize,
    uncovered_all: usize,
    /// 按 16x16 单元格聚合的未覆盖实心局部包围盒 `(min_x, min_y, max_x, max_y)`
    uncovered_clusters: Vec<[f64; 4]>,
}

impl CoverageReport {
    fn solid_coverage_ratio(&self) -> f64 {
        if self.solid_pixels == 0 {
            if self.all_alpha_pixels == 0 {
                1.0
            } else {
                1.0 - (self.uncovered_all as f64 / self.all_alpha_pixels as f64)
            }
        } else {
            1.0 - (self.uncovered_solid as f64 / self.solid_pixels as f64)
        }
    }

    fn all_coverage_ratio(&self) -> f64 {
        if self.all_alpha_pixels == 0 {
            1.0
        } else {
            1.0 - (self.uncovered_all as f64 / self.all_alpha_pixels as f64)
        }
    }
}

fn analyze_alpha_coverage(
    layer: &PsdLayer,
    local_pts: &[[f64; 2]],
    indices: &[u32],
) -> CoverageReport {
    let w = layer.width as usize;
    let h = layer.height as usize;
    let mut covered = vec![false; w * h];

    let tri_count = indices.len() / 3;
    for t in 0..tri_count {
        let a = local_pts[indices[t * 3] as usize];
        let b = local_pts[indices[t * 3 + 1] as usize];
        let c = local_pts[indices[t * 3 + 2] as usize];
        let area = orient2d(a, b, c);
        if area.abs() <= 1e-6 {
            continue;
        }
        let sign = if area > 0.0 { 1.0 } else { -1.0 };

        let min_x = (a[0].min(b[0]).min(c[0]).floor() as isize).max(0) as usize;
        let max_x = (a[0].max(b[0]).max(c[0]).ceil() as isize)
            .min(w as isize - 1)
            .max(0) as usize;
        let min_y = (a[1].min(b[1]).min(c[1]).floor() as isize).max(0) as usize;
        let max_y = (a[1].max(b[1]).max(c[1]).ceil() as isize)
            .min(h as isize - 1)
            .max(0) as usize;

        for y in min_y..=max_y {
            let py = y as f64 + 0.5;
            let row_off = y * w;
            for x in min_x..=max_x {
                let px = x as f64 + 0.5;
                let p = [px, py];
                let e0 = orient2d(a, b, p) * sign;
                let e1 = orient2d(b, c, p) * sign;
                let e2 = orient2d(c, a, p) * sign;
                if e0 >= -1e-4 && e1 >= -1e-4 && e2 >= -1e-4 {
                    covered[row_off + x] = true;
                }
            }
        }
    }

    let mut report = CoverageReport::default();
    let mut cell_boxes: HashMap<(usize, usize), [f64; 4]> = HashMap::new();

    for y in 0..h {
        let row_off = y * w;
        for x in 0..w {
            let a = layer.rgba[(row_off + x) * 4 + 3];
            if a == 0 {
                continue;
            }
            report.all_alpha_pixels += 1;
            let is_solid = a >= 16;
            if is_solid {
                report.solid_pixels += 1;
            }
            if !covered[row_off + x] {
                report.uncovered_all += 1;
                if is_solid {
                    report.uncovered_solid += 1;
                    let cell = (x / 24, y / 24);
                    let xf = x as f64;
                    let yf = y as f64;
                    cell_boxes
                        .entry(cell)
                        .and_modify(|b| {
                            b[0] = b[0].min(xf);
                            b[1] = b[1].min(yf);
                            b[2] = b[2].max(xf + 1.0);
                            b[3] = b[3].max(yf + 1.0);
                        })
                        .or_insert([xf, yf, xf + 1.0, yf + 1.0]);
                }
            }
        }
    }
    report.uncovered_clusters = cell_boxes.into_values().take(64).collect();
    report
}

/// 对极少数孤立未覆盖碎点/边角块追加局部外扩三角补片，避免整张高清剪影网格退化回矩形框。
fn append_local_uncovered_patches(
    clusters: &[[f64; 4]],
    max_w: f64,
    max_h: f64,
    pts: &mut Vec<[f64; 2]>,
    indices: &mut Vec<u32>,
) {
    let pad = 2.0f64;
    for &[x0, y0, x1, y1] in clusters {
        let ax = (x0 - pad).clamp(0.0, max_w);
        let ay = (y0 - pad).clamp(0.0, max_h);
        let bx = (x1 + pad).clamp(0.0, max_w);
        let by = (y1 + pad).clamp(0.0, max_h);
        if bx - ax < 0.5 || by - ay < 0.5 {
            continue;
        }
        let base = pts.len() as u32;
        pts.push([ax, ay]);
        pts.push([bx, ay]);
        pts.push([bx, by]);
        pts.push([ax, by]);
        // 统一屏幕顺时针绕序 (orient2d > 0)
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
}
