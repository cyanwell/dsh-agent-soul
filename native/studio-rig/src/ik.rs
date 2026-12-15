//! SoulRig v4 逆运动学（IK）求解器模块：
//! 1. **2-Bone Analytical Soft-IK**（余弦定理解析求肩/肘旋转角 + $C^1$ 指数软限幅 `d_soft = 0.92*(L1+L2)`
//!    彻底消灭伸直瞬间肘部弹跳 Pop + 肘极向锁定 `pole_sign`）；
//! 2. **多节柔性链 FABRIK（Forward And Backward Reaching Inverse Kinematics）**
//!    （供长发/飘带/多节袖带牵引，严格保持全部段长且支持单节最大角约束）；
//! 3. **`IkChainDef`** 序列化定义，无缝接入 `SoulRigDocument` 与 `eval.rs` 运行时求值链。

use std::f32::consts::PI;

use serde::{Deserialize, Serialize};

use crate::ir::Point2;

/// 2-Bone Analytical Soft-IK 输入参数。
#[derive(Debug, Clone, Copy)]
pub struct TwoBoneIkInput {
    /// 肩关节（根）世界坐标
    pub root: Point2,
    /// 上臂长度 $L_1 > 0$
    pub l1: f32,
    /// 前臂长度 $L_2 > 0$
    pub l2: f32,
    /// 手腕（末端）目标世界坐标
    pub target: Point2,
    /// 肘极向锁定（`+1.0` 或 `-1.0`，决定肘关节朝身体外侧还是内侧弯曲，永不翻转）
    pub pole_sign: f32,
    /// 软限幅启动比例（默认 `0.92`，即 $d_{\text{soft}} = 0.92 (L_1 + L_2)$）
    pub soft_ratio: f32,
}

/// 2-Bone Analytical Soft-IK 解析解。
#[derive(Debug, Clone, Copy)]
pub struct TwoBoneIkSolution {
    /// 上臂世界方位角（弧度，相对 `+X` 轴，Y 向下顺时针为正）
    pub shoulder_world_rad: f32,
    /// 前臂相对上臂的肘部弯折角（弧度）
    pub elbow_local_rad: f32,
    /// 解析还原的肘关节坐标
    pub elbow_pos: Point2,
    /// 解析还原的末端手腕坐标
    pub end_pos: Point2,
    /// 经过软限幅后的有效根-末端距离
    pub effective_dist: f32,
}

/// 2-Bone Analytical Soft-IK 求解器。
///
/// 软限幅数学公式（$C^1$ 连续，彻底消灭直臂瞬间速度奇异 Pop）：
/// 设 $L_{\max} = L_1 + L_2,\ d_{\text{soft}} = r \cdot L_{\max},\ s = L_{\max} - d_{\text{soft}}$。
/// 当目标距离 $d > d_{\text{soft}}$ 时：
/// $$d_{\text{eff}} = d_{\text{soft}} + s \cdot \left(1 - e^{-(d - d_{\text{soft}}) / s}\right)$$
/// 在 $d = d_{\text{soft}}$ 处 $d_{\text{eff}} = d_{\text{soft}}$ 且 $\frac{dd_{\text{eff}}}{dd} = 1$；
/// 当 $d \to \infty$ 时平滑渐近于 $L_{\max}$，肘部弯角平缓趋近 0° 而绝无弹跳。
#[inline]
fn finite_or(v: f32, fallback: f32) -> f32 {
    if v.is_finite() { v } else { fallback }
}

#[inline]
fn finite_point_or(p: Point2, fallback: Point2) -> Point2 {
    if p[0].is_finite() && p[1].is_finite() {
        p
    } else {
        fallback
    }
}

pub fn solve_two_bone_soft_ik(input: TwoBoneIkInput) -> TwoBoneIkSolution {
    let root = finite_point_or(input.root, [0.0, 0.0]);
    let l1 = finite_or(input.l1, 1.0).max(1e-3);
    let l2 = finite_or(input.l2, 1.0).max(1e-3);
    let l_max = l1 + l2;
    let l_min = (l1 - l2).abs() + 1e-3;
    let target = finite_point_or(input.target, [root[0], root[1] + l_max]);

    let vx = target[0] - root[0];
    let vy = target[1] - root[1];
    let raw_dist = finite_or(vx.hypot(vy), l_max);
    let phi = if raw_dist > 1e-6 && vx.is_finite() && vy.is_finite() {
        vy.atan2(vx)
    } else {
        std::f32::consts::FRAC_PI_2
    };

    let ratio = finite_or(input.soft_ratio, 0.92).clamp(0.50, 0.995);
    let d_soft = ratio * l_max;
    let s = (l_max - d_soft).max(1e-4);

    let soft_dist = if raw_dist > d_soft {
        d_soft + s * (1.0 - (-(raw_dist - d_soft) / s).exp())
    } else {
        raw_dist
    };
    let d_eff = finite_or(soft_dist, l_min).clamp(l_min, l_max - 1e-5);

    // 余弦定理求内角 alpha (肩-根-末端夹角) 与 beta (上臂-前臂内夹角)
    let cos_alpha = finite_or((l1 * l1 + d_eff * d_eff - l2 * l2) / (2.0 * l1 * d_eff), 1.0)
        .clamp(-1.0, 1.0);
    let cos_beta = finite_or((l1 * l1 + l2 * l2 - d_eff * d_eff) / (2.0 * l1 * l2), 1.0)
        .clamp(-1.0, 1.0);
    let alpha = cos_alpha.acos();
    let beta = cos_beta.acos();

    let pole = if finite_or(input.pole_sign, 1.0) >= 0.0 {
        1.0
    } else {
        -1.0
    };
    // 肘极向锁定：pole=+1 使肘向 +法线侧弯曲，pole=-1 向 -法线侧弯曲
    let shoulder_world_rad = phi - pole * alpha;
    let elbow_local_rad = pole * (PI - beta);

    let elbow_pos = [
        root[0] + l1 * shoulder_world_rad.cos(),
        root[1] + l1 * shoulder_world_rad.sin(),
    ];
    let fore_world_rad = shoulder_world_rad + elbow_local_rad;
    let end_pos = [
        elbow_pos[0] + l2 * fore_world_rad.cos(),
        elbow_pos[1] + l2 * fore_world_rad.sin(),
    ];

    TwoBoneIkSolution {
        shoulder_world_rad,
        elbow_local_rad,
        elbow_pos,
        end_pos,
        effective_dist: d_eff,
    }
}

/// 将角度规范到 `[-PI, PI]`。
#[inline]
pub fn wrap_angle_rad(mut a: f32) -> f32 {
    if !a.is_finite() {
        return 0.0;
    }
    let tau = std::f32::consts::TAU;
    a = (a + PI).rem_euclid(tau) - PI;
    a
}

/// 多节柔性链 FABRIK（Forward And Backward Reaching Inverse Kinematics）求解器。
///
/// 适用场景：长发牵引、飘带、多节袖带、银吊链等任意 $N \ge 2$ 节点柔性链。
/// - 严格保持每一节段长 $L_i = |p_{i+1} - p_i|$；
/// - `pin_root = true` 时根节点严格锁定不动；
/// - `max_bend_rad = Some(limit)` 时对相邻两节施加最大转折角约束防止硬折；
/// - 迭代至末端距离小于 `tolerance` 或达到 `max_iters`。
pub fn solve_fabrik(
    initial_joints: &[Point2],
    target: Point2,
    pin_root: bool,
    max_bend_rad: Option<f32>,
    tolerance: f32,
    max_iters: usize,
) -> Vec<Point2> {
    let n = initial_joints.len();
    if n == 0 {
        return Vec::new();
    }
    let mut pts = Vec::with_capacity(n);
    let mut prev = [0.0f32, 0.0f32];
    for &p in initial_joints {
        let clean = finite_point_or(p, prev);
        pts.push(clean);
        prev = clean;
    }
    if n <= 1 || !target[0].is_finite() || !target[1].is_finite() {
        return pts;
    }

    let mut lengths = Vec::with_capacity(n - 1);
    let mut total_len = 0.0f32;
    for i in 0..(n - 1) {
        let len = finite_or(
            (pts[i + 1][0] - pts[i][0]).hypot(pts[i + 1][1] - pts[i][1]),
            1.0,
        )
        .max(1e-4);
        lengths.push(len);
        total_len += len;
    }

    let root = pts[0];
    let root_to_target = (target[0] - root[0]).hypot(target[1] - root[1]);
    if !root_to_target.is_finite() {
        return pts;
    }

    // 目标不可达：若固定根节点，沿直线向目标伸展并严格保持全部段长
    if pin_root && root_to_target >= total_len - 1e-4 {
        let dir = if root_to_target > 1e-6 {
            [
                (target[0] - root[0]) / root_to_target,
                (target[1] - root[1]) / root_to_target,
            ]
        } else {
            [0.0, 1.0]
        };
        pts[0] = root;
        for i in 0..(n - 1) {
            pts[i + 1] = [
                pts[i][0] + dir[0] * lengths[i],
                pts[i][1] + dir[1] * lengths[i],
            ];
        }
        return pts;
    }

    let tol = finite_or(tolerance, 1e-3).max(1e-4);
    let iters = max_iters.clamp(1, 64);
    let clean_max_bend = max_bend_rad.filter(|v| v.is_finite());

    for _ in 0..iters {
        let end_err = (pts[n - 1][0] - target[0]).hypot(pts[n - 1][1] - target[1]);
        if !end_err.is_finite() || end_err <= tol {
            break;
        }

        // Forward reaching: 末端拉向目标
        pts[n - 1] = target;
        for i in (0..(n - 1)).rev() {
            let dx = pts[i][0] - pts[i + 1][0];
            let dy = pts[i][1] - pts[i + 1][1];
            let d = dx.hypot(dy);
            if !d.is_finite() || d <= 1e-6 {
                pts[i] = [pts[i + 1][0], pts[i + 1][1] - lengths[i]];
            } else {
                let lambda = lengths[i] / d;
                pts[i] = [
                    pts[i + 1][0] + dx * lambda,
                    pts[i + 1][1] + dy * lambda,
                ];
            }
        }

        // Backward reaching: 从根节点拉回（固定根时强制归位）
        if pin_root {
            pts[0] = root;
            for i in 0..(n - 1) {
                let mut dx = pts[i + 1][0] - pts[i][0];
                let mut dy = pts[i + 1][1] - pts[i][1];
                let d = dx.hypot(dy);
                if !d.is_finite() || d <= 1e-6 {
                    dx = 0.0;
                    dy = 1.0;
                } else {
                    dx /= d;
                    dy /= d;
                }

                // 可选单节最大弯折角限制（相对上一节方向）
                if let Some(max_ang) = clean_max_bend {
                    if i > 0 {
                        let px = pts[i][0] - pts[i - 1][0];
                        let py = pts[i][1] - pts[i - 1][1];
                        let prev_ang = py.atan2(px);
                        let cur_ang = dy.atan2(dx);
                        let delta = wrap_angle_rad(cur_ang - prev_ang);
                        let lim = max_ang.clamp(0.05, PI);
                        if delta.abs() > lim {
                            let clamped_ang = prev_ang + delta.clamp(-lim, lim);
                            dx = clamped_ang.cos();
                            dy = clamped_ang.sin();
                        }
                    }
                }

                pts[i + 1] = [
                    pts[i][0] + dx * lengths[i],
                    pts[i][1] + dy * lengths[i],
                ];
            }
        }
    }

    pts
}

/// 持久化于 `SoulRigDocument::ik_chains` 的 2-Bone Soft-IK 链定义（向后兼容 `#[serde(default)]`）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IkChainDef {
    pub id: String,
    #[serde(default)]
    pub name: String,
    /// `true` = 角色左臂（画面右侧），`false` = 角色右臂（画面左侧）
    pub is_char_left: bool,
    pub shoulder_deformer_id: String,
    pub elbow_deformer_id: String,
    pub rest_shoulder: Point2,
    pub rest_elbow: Point2,
    pub rest_wrist: Point2,
    /// 肘部弯曲极向（`+1.0` 或 `-1.0`）
    #[serde(default = "default_pole_sign")]
    pub pole_sign: f32,
    /// 软限幅系数（默认 `0.92`）
    #[serde(default = "default_soft_ratio")]
    pub soft_ratio: f32,
    pub target_x_param: String,
    pub target_y_param: String,
    pub weight_param: String,
    pub shoulder_param: String,
    pub elbow_param: String,
    /// 归一化目标 `[-1, 1]` 映射到以肩为中心的画布工作空间半径（默认 `0.95 * (L1 + L2)`）
    #[serde(default)]
    pub workspace_radius: f32,
}

fn default_pole_sign() -> f32 {
    1.0
}

fn default_soft_ratio() -> f32 {
    0.92
}

impl IkChainDef {
    /// 由归一化参数 `(nx, ny) ∈ [-1, 1]^2` 计算解析 Soft-IK 驱动的 `(shoulder_param_deg, elbow_param_deg)`。
    ///
    /// 坐标约定：
    /// - `nx > 0` 向画面右侧（`+X`），`ny > 0` 向画面上方（`-Y`，直觉抬手）；
    /// - 返回值严格对齐 SoulRig 既有肩/肘参数方向约定：
    ///   - 角色左臂（画面右侧）：`shoulder_param > 0` 为逆时针向上抬（`-deg`），`elbow_param > 0` 为顺时针向内弯（`+deg`）；
    ///   - 角色右臂（画面左侧）：`shoulder_param > 0` 为顺时针向上抬（`+deg`），`elbow_param > 0` 为逆时针向内弯（`-deg`）。
    pub fn solve_to_param_degrees(&self, nx: f32, ny: f32) -> (f32, f32, TwoBoneIkSolution) {
        let rest_sh = finite_point_or(self.rest_shoulder, [0.0, 0.0]);
        let rest_el = finite_point_or(self.rest_elbow, [rest_sh[0], rest_sh[1] + 50.0]);
        let rest_wr = finite_point_or(self.rest_wrist, [rest_el[0], rest_el[1] + 50.0]);
        let nx_clean = finite_or(nx, 0.0).clamp(-1.5, 1.5);
        let ny_clean = finite_or(ny, 0.0).clamp(-1.5, 1.5);

        let l1 = finite_or(
            (rest_el[0] - rest_sh[0]).hypot(rest_el[1] - rest_sh[1]),
            50.0,
        )
        .max(10.0);
        let l2 = finite_or(
            (rest_wr[0] - rest_el[0]).hypot(rest_wr[1] - rest_el[1]),
            50.0,
        )
        .max(10.0);
        let reach = if self.workspace_radius.is_finite() && self.workspace_radius > 1.0 {
            self.workspace_radius
        } else {
            (l1 + l2) * 0.96
        };

        // 归一化目标转为以肩部为原点的画布目标点（ny > 0 对应画面上方即 Y 减小）
        let target = [rest_sh[0] + nx_clean * reach, rest_sh[1] - ny_clean * reach];

        let sol = solve_two_bone_soft_ik(TwoBoneIkInput {
            root: rest_sh,
            l1,
            l2,
            target,
            pole_sign: finite_or(self.pole_sign, if self.is_char_left { -1.0 } else { 1.0 }),
            soft_ratio: finite_or(self.soft_ratio, 0.92),
        });

        let rest_upper_rad = (rest_el[1] - rest_sh[1]).atan2(rest_el[0] - rest_sh[0]);
        let rest_fore_rad = (rest_wr[1] - rest_el[1]).atan2(rest_wr[0] - rest_el[0]);
        let rest_elbow_local = wrap_angle_rad(rest_fore_rad - rest_upper_rad);

        let delta_sh_deg = wrap_angle_rad(sol.shoulder_world_rad - rest_upper_rad).to_degrees();
        let delta_el_deg = wrap_angle_rad(sol.elbow_local_rad - rest_elbow_local).to_degrees();

        let sh_sign = if self.is_char_left { -1.0f32 } else { 1.0f32 };
        let el_sign = if self.is_char_left { 1.0f32 } else { -1.0f32 };

        (delta_sh_deg * sh_sign, delta_el_deg * el_sign, sol)
    }
}

#[cfg(test)]
mod nan_guard_tests {
    use super::*;

    #[test]
    fn ik_solvers_sanitize_nan_and_non_finite_inputs_to_finite_outputs() {
        let sol = solve_two_bone_soft_ik(TwoBoneIkInput {
            root: [f32::NAN, 100.0],
            l1: f32::NAN,
            l2: f32::INFINITY,
            target: [f32::NAN, f32::NEG_INFINITY],
            pole_sign: f32::NAN,
            soft_ratio: f32::NAN,
        });
        assert!(sol.shoulder_world_rad.is_finite());
        assert!(sol.elbow_local_rad.is_finite());
        assert!(sol.elbow_pos[0].is_finite() && sol.elbow_pos[1].is_finite());
        assert!(sol.end_pos[0].is_finite() && sol.end_pos[1].is_finite());
        assert!(sol.effective_dist.is_finite());

        let chain = IkChainDef {
            id: "ik_nan_test".into(),
            name: "NanTest".into(),
            is_char_left: true,
            shoulder_deformer_id: "sh".into(),
            elbow_deformer_id: "el".into(),
            rest_shoulder: [100.0, 200.0],
            rest_elbow: [110.0, 300.0],
            rest_wrist: [140.0, 420.0],
            pole_sign: f32::NAN,
            soft_ratio: f32::NAN,
            target_x_param: "x".into(),
            target_y_param: "y".into(),
            weight_param: "w".into(),
            shoulder_param: "sh".into(),
            elbow_param: "el".into(),
            workspace_radius: f32::NAN,
        };
        let (sh_deg, el_deg, chain_sol) = chain.solve_to_param_degrees(f32::NAN, f32::INFINITY);
        assert!(sh_deg.is_finite() && el_deg.is_finite());
        assert!(chain_sol.end_pos[0].is_finite() && chain_sol.end_pos[1].is_finite());

        let fab_nan_target = solve_fabrik(
            &[[0.0, 0.0], [0.0, 50.0], [f32::NAN, 100.0]],
            [f32::NAN, 80.0],
            true,
            Some(f32::NAN),
            f32::NAN,
            12,
        );
        assert_eq!(fab_nan_target.len(), 3);
        for p in &fab_nan_target {
            assert!(p[0].is_finite() && p[1].is_finite(), "fabrik nan target produced {p:?}");
        }

        let fab_valid_target = solve_fabrik(
            &[[0.0, 0.0], [0.0, 50.0], [0.0, 100.0]],
            [40.0, 60.0],
            true,
            Some(f32::NAN),
            f32::NAN,
            12,
        );
        for p in &fab_valid_target {
            assert!(p[0].is_finite() && p[1].is_finite(), "fabrik nan tol produced {p:?}");
        }
    }
}
