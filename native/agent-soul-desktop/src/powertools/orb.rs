//! 40×40 的 128 粒子 3D 状态球（设计稿 3.2 节 `ProgressOrb`，算法逐项移植自 `index.html`）。
//!
//! ★ 10 种任务态各有一套粒子目标形态，切换时每个粒子按指数阻尼 `k = 1 - exp(-dt * 6.2)` 向新目标收敛；
//!   静态终态（完成 / 待命 / 已停止 / 报错）收敛到 `maxDelta < 0.004` 且视差归零后停帧，
//!   之后不再请求重绘，空闲时不占 CPU。

use crate::onyx::{css_rgba, OnyxTokens};
use egui::{pos2, Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke};
use std::f32::consts::{PI, TAU};
use std::sync::OnceLock;

pub const ORB_N: usize = 128;
/// 收敛阈值（设计稿 `maxDelta < 0.004`）。
pub const SETTLE_EPS: f32 = 0.004;
/// 指数阻尼速率。
pub const DAMPING_RATE: f32 = 6.2;

/// 每帧的阻尼系数 `k = 1 - exp(-dt * 6.2)`。
pub fn damping_factor(dt: f32) -> f32 {
    1.0 - (-dt * DAMPING_RATE).exp()
}

/// `ProgressOrb` 的 10 种语义态（与 `/api/powertools/live` 的 `orb.mode` 一一对应）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrbMode {
    Complete,
    Idle,
    Stopped,
    Error,
    Solving,
    Searching,
    Working,
    Composing,
    Connecting,
    Breathing,
}

#[allow(dead_code)]
impl OrbMode {
    pub const ALL: [OrbMode; 10] = [
        OrbMode::Complete,
        OrbMode::Idle,
        OrbMode::Stopped,
        OrbMode::Error,
        OrbMode::Solving,
        OrbMode::Searching,
        OrbMode::Working,
        OrbMode::Composing,
        OrbMode::Connecting,
        OrbMode::Breathing,
    ];

    /// 解析内核给出的 `orb.mode`；不认识的值按「待命」处理。
    pub fn from_api(raw: &str) -> OrbMode {
        match raw.trim().to_ascii_lowercase().as_str() {
            "complete" | "completed" | "done" => OrbMode::Complete,
            "stopped" | "aborted" | "cancelled" | "canceled" => OrbMode::Stopped,
            "error" | "failed" => OrbMode::Error,
            "solving" | "thinking" => OrbMode::Solving,
            "searching" => OrbMode::Searching,
            "working" => OrbMode::Working,
            "composing" | "streaming" => OrbMode::Composing,
            "connecting" => OrbMode::Connecting,
            "breathing" | "waiting" => OrbMode::Breathing,
            _ => OrbMode::Idle,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            OrbMode::Complete => "complete",
            OrbMode::Idle => "idle",
            OrbMode::Stopped => "stopped",
            OrbMode::Error => "error",
            OrbMode::Solving => "solving",
            OrbMode::Searching => "searching",
            OrbMode::Working => "working",
            OrbMode::Composing => "composing",
            OrbMode::Connecting => "connecting",
            OrbMode::Breathing => "breathing",
        }
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            OrbMode::Complete => "已完成",
            OrbMode::Idle => "待命",
            OrbMode::Stopped => "已停止",
            OrbMode::Error => "报错",
            OrbMode::Solving => "思考",
            OrbMode::Searching => "检索",
            OrbMode::Working => "执行工具",
            OrbMode::Composing => "流式回复",
            OrbMode::Connecting => "协作中",
            OrbMode::Breathing => "等待确认",
        }
    }

    /// 动画态持续运动、永不停帧；其余是会收敛停帧的终态。
    pub fn is_animated(self) -> bool {
        matches!(
            self,
            OrbMode::Solving
                | OrbMode::Searching
                | OrbMode::Working
                | OrbMode::Composing
                | OrbMode::Connecting
                | OrbMode::Breathing
        )
    }
}

#[derive(Debug, Clone, Copy)]
struct Seed {
    fx: f32,
    fy: f32,
    fz: f32,
    fth: f32,
    row: usize,
    lat_phi: f32,
    lat_th: f32,
    h1: f32,
    h2: f32,
    h3: f32,
    node_phi: f32,
    node_th: f32,
}

fn seeds() -> &'static [Seed; ORB_N] {
    static SEEDS: OnceLock<[Seed; ORB_N]> = OnceLock::new();
    SEEDS.get_or_init(|| {
        let ga = PI * (3.0 - 5f32.sqrt());
        let (rings, per_ring) = (8.0_f32, 16usize);
        std::array::from_fn(|i| {
            let fi = i as f32;
            let fy = 1.0 - ((fi + 0.5) / ORB_N as f32) * 2.0;
            let fr = (1.0 - fy * fy).max(0.0).sqrt();
            let fth = ga * fi;
            let row = i / per_ring;
            let col = i % per_ring;
            let k26 = (i % 26) as f32;
            Seed {
                fx: fth.cos() * fr,
                fy,
                fz: fth.sin() * fr,
                fth,
                row,
                lat_phi: ((row as f32 + 0.8) / (rings + 0.6)) * PI,
                lat_th: (col as f32 / per_ring as f32) * TAU,
                h1: ((i * 37 + 13) % 97) as f32 / 97.0,
                h2: ((i * 53 + 29) % 89) as f32 / 89.0,
                h3: ((i * 71 + 7) % 83) as f32 / 83.0,
                node_phi: (1.0 - (2.0 * (k26 + 0.5)) / 26.0).clamp(-1.0, 1.0).acos(),
                node_th: PI * (1.0 + 5f32.sqrt()) * k26,
            }
        })
    })
}

/// 绕 Y 轴转 `ay`、再绕 X 轴转 `ax`（与 Demo 的 `rot3` 完全一致）。
fn rot3(x: f32, y: f32, z: f32, ax: f32, ay: f32) -> (f32, f32, f32) {
    let (sa, ca) = ay.sin_cos();
    let x1 = x * ca + z * sa;
    let z1 = -x * sa + z * ca;
    let (sb, cb) = ax.sin_cos();
    (x1, y * cb - z1 * sb, y * sb + z1 * cb)
}

/// 单个粒子的位置、不透明度与半径系数。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Particle {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub a: f32,
    pub r: f32,
}

fn p(x: f32, y: f32, z: f32, a: f32, r: f32) -> Particle {
    Particle { x, y, z, a, r }
}

/// 第 `i` 个粒子在 `mode` 态、时间 `t` 下的目标形态。
pub fn particle_target(mode: OrbMode, i: usize, t: f32) -> Particle {
    let s = &seeds()[i % ORB_N];
    let fi = i as f32;
    match mode {
        OrbMode::Complete | OrbMode::Stopped | OrbMode::Error => {
            let ang = (fi / ORB_N as f32) * TAU - PI / 2.0;
            let jitter = if mode == OrbMode::Error {
                (((i * 3) % 5) as f32 - 2.0) * 0.045
            } else {
                0.0
            };
            let visible = i % 3 == 0;
            let rad = 1.02 + jitter;
            let (x, y, z) = rot3(ang.cos() * rad, ang.sin() * rad, 0.0, 0.12, -0.08);
            let a = if visible {
                if mode == OrbMode::Stopped {
                    0.52
                } else {
                    0.78
                }
            } else {
                0.0
            };
            p(x, y, z, a, if visible { 0.78 } else { 0.4 })
        }
        OrbMode::Idle => {
            let ang = (fi / ORB_N as f32) * TAU;
            let visible = i % 4 == 0;
            p(
                ang.cos() * 0.94,
                ang.sin() * 0.94,
                0.0,
                if visible { 0.42 } else { 0.0 },
                0.72,
            )
        }
        OrbMode::Breathing => {
            let b = (t * 1.9).sin();
            let outer = i < 84;
            let (idx, cnt) = if outer { (i, 84) } else { (i - 84, 44) };
            let ang = (idx as f32 / cnt as f32) * TAU + if outer { t * 0.22 } else { -t * 0.3 };
            let rad = if outer {
                0.98 + b * 0.07
            } else {
                0.66 - b * 0.05
            };
            let visible = idx % 2 == 0;
            let (x, y, z) = rot3(
                ang.cos() * rad,
                ang.sin() * rad,
                (ang * 2.0).sin() * 0.06,
                0.12,
                (t * 0.5).sin() * 0.12,
            );
            let a = if visible {
                if outer {
                    0.82
                } else {
                    0.42
                }
            } else {
                0.0
            };
            p(x, y, z, a, if outer { 0.74 } else { 0.6 })
        }
        OrbMode::Solving => {
            let lock = (t * 0.85).sin();
            let row_dir = if s.row % 2 == 0 { 1.0 } else { -1.0 };
            let twist = lock.max(0.0) * 0.55 * row_dir;
            let th = s.lat_th + t * 0.42 * row_dir + twist;
            let (sp, cp) = (s.lat_phi.sin(), s.lat_phi.cos());
            let (x, y, z) = rot3(sp * th.cos(), cp, sp * th.sin(), 0.32, t * 0.38);
            p(x, y, z, 0.84, 0.72)
        }
        OrbMode::Searching => {
            let (x, y, z) = rot3(s.fx, s.fy, s.fz, 0.26, t * 0.52);
            let scan = (t * 2.1).rem_euclid(TAU);
            let ang = x.atan2(z).rem_euclid(TAU);
            let mut diff = (ang - scan).abs();
            if diff > PI {
                diff = TAU - diff;
            }
            let beam = (1.0 - diff / 0.52).max(0.0);
            p(x, y, z, 0.36 + beam * 0.64, 0.62 + beam * 0.44)
        }
        OrbMode::Composing => {
            let col = (i % 16) as f32;
            let row = (i / 16) as f32;
            let u = (col / 16.0) * TAU + t * 0.42;
            let v = ((row + 0.6) / 8.2) * PI;
            let (sp, cp) = (v.sin(), v.cos());
            let wave = (u * 2.0 - t * 2.8 + row * 0.65).sin();
            let rad = 0.98 + wave * 0.11 * sp;
            let (x, y, z) = rot3(
                sp * u.cos() * rad,
                cp * rad,
                sp * u.sin() * rad,
                0.26,
                t * 0.32,
            );
            let crest = 0.5 + 0.5 * wave;
            p(x, y, z, 0.32 + crest * 0.66, 0.62 + crest * 0.3)
        }
        OrbMode::Working => {
            let phi0 = s.fy.clamp(-1.0, 1.0).acos();
            let flow = t * (0.9 + 0.55 * (phi0 * 2.0 - t * 1.2).sin());
            let th = s.fth + flow;
            let phi = (phi0 + (t * 1.7 + s.h1 * 6.283).sin() * 0.16).clamp(0.14, PI - 0.14);
            let (sp, cp) = (phi.sin(), phi.cos());
            let rad = 0.96 + 0.06 * (t * 2.4 + s.h2 * 6.283).sin();
            let (x, y, z) = rot3(
                sp * th.cos() * rad,
                cp * rad,
                sp * th.sin() * rad,
                0.24,
                t * 0.45,
            );
            let pulse = 0.5 + 0.5 * (t * 3.2 + s.h3 * 6.283).sin();
            p(x, y, z, 0.34 + pulse * 0.62, 0.6 + pulse * 0.34)
        }
        OrbMode::Connecting => {
            if i < 26 {
                let phi = s.node_phi + (t * (0.24 + s.h1 * 0.3) + s.h2 * 6.283).sin() * 0.22;
                let th = s.node_th + t * (0.28 + s.h3 * 0.26);
                let (x, y, z) = rot3(
                    phi.sin() * th.cos(),
                    phi.cos(),
                    phi.sin() * th.sin(),
                    0.22,
                    t * 0.22,
                );
                p(x, y, z, 0.94, 0.86)
            } else {
                let (x, y, z) = rot3(s.fx * 0.96, s.fy * 0.96, s.fz * 0.96, 0.22, t * 0.26);
                p(x, y, z, 0.2, 0.52)
            }
        }
    }
}

/// 中心终态符号与星座连线的淡入通道。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct OrbChannels {
    pub edge: f32,
    pub check: f32,
    pub stop: f32,
    pub err: f32,
}

impl OrbChannels {
    pub fn target(mode: OrbMode) -> OrbChannels {
        OrbChannels {
            edge: if mode == OrbMode::Connecting {
                1.0
            } else {
                0.0
            },
            check: if mode == OrbMode::Complete { 1.0 } else { 0.0 },
            stop: if mode == OrbMode::Stopped { 1.0 } else { 0.0 },
            err: if mode == OrbMode::Error { 1.0 } else { 0.0 },
        }
    }
}

/// 状态球的全部运行时状态（与绘制尺寸无关，侧栏 40px 主球与收起栏 22px 迷你球共用一份）。
#[derive(Debug, Clone)]
pub struct OrbState {
    mode: OrbMode,
    t: f32,
    tilt_x: f32,
    tilt_y: f32,
    target_x: f32,
    target_y: f32,
    particles: Vec<Particle>,
    channels: OrbChannels,
    settled: bool,
}

impl Default for OrbState {
    fn default() -> Self {
        Self::new(OrbMode::Idle)
    }
}

impl OrbState {
    /// 直接以 `mode` 的收敛态开局（首帧即停帧，不做多余动画）。
    pub fn new(mode: OrbMode) -> Self {
        let t = 1.2;
        Self {
            mode,
            t,
            tilt_x: 0.0,
            tilt_y: 0.0,
            target_x: 0.0,
            target_y: 0.0,
            particles: (0..ORB_N).map(|i| particle_target(mode, i, t)).collect(),
            channels: OrbChannels::target(mode),
            settled: !mode.is_animated(),
        }
    }

    #[allow(dead_code)]
    pub fn mode(&self) -> OrbMode {
        self.mode
    }

    #[allow(dead_code)]
    pub fn particles(&self) -> &[Particle] {
        &self.particles
    }

    #[allow(dead_code)]
    pub fn channels(&self) -> OrbChannels {
        self.channels
    }

    /// 已停帧：不需要再推进，也不需要请求重绘。
    pub fn is_settled(&self) -> bool {
        self.settled
    }

    #[allow(dead_code)]
    pub fn tilt(&self) -> (f32, f32) {
        (self.tilt_x, self.tilt_y)
    }

    /// 切换语义态；只有真正变化时才唤醒动画。
    pub fn set_mode(&mut self, mode: OrbMode) {
        if mode == self.mode {
            return;
        }
        self.mode = mode;
        if !mode.is_animated() {
            self.target_x = 0.0;
            self.target_y = 0.0;
        }
        self.settled = false;
    }

    /// 鼠标视差：`rel` 为指针在球内的相对坐标（-1..=1），离开时传 `None`。只有动画态才倾斜（±0.28 rad）。
    pub fn set_pointer(&mut self, rel: Option<(f32, f32)>) {
        let (tx, ty) = match rel {
            Some((rx, ry)) if self.mode.is_animated() => {
                (-ry.clamp(-1.0, 1.0) * 0.28, rx.clamp(-1.0, 1.0) * 0.28)
            }
            _ => (0.0, 0.0),
        };
        if (tx - self.target_x).abs() > 1e-4 || (ty - self.target_y).abs() > 1e-4 {
            self.target_x = tx;
            self.target_y = ty;
            self.settled = false;
        }
    }

    /// 推进一帧。返回 `true` 表示还在运动、需要继续请求重绘；`false` 表示已停帧。
    pub fn step(&mut self, dt: f32) -> bool {
        if self.settled {
            return false;
        }
        let dt = if dt.is_finite() {
            dt.clamp(0.001, 0.05)
        } else {
            0.016
        };
        let animated = self.mode.is_animated();
        if animated {
            self.t += dt;
        }
        let k = damping_factor(dt);
        let tk = (dt * 10.0).min(1.0);
        self.tilt_x += (self.target_x - self.tilt_x) * tk;
        self.tilt_y += (self.target_y - self.tilt_y) * tk;

        let mut max_delta = 0.0_f32;
        for (i, pt) in self.particles.iter_mut().enumerate() {
            let tg = particle_target(self.mode, i, self.t);
            let (dx, dy, dz, da, dr) = (
                tg.x - pt.x,
                tg.y - pt.y,
                tg.z - pt.z,
                tg.a - pt.a,
                tg.r - pt.r,
            );
            pt.x += dx * k;
            pt.y += dy * k;
            pt.z += dz * k;
            pt.a += da * k;
            pt.r += dr * k;
            max_delta = max_delta.max(dx.abs() + dy.abs() + dz.abs() + da.abs());
        }

        let target = OrbChannels::target(self.mode);
        let ch = &mut self.channels;
        for (cur, tg) in [
            (&mut ch.edge, target.edge),
            (&mut ch.check, target.check),
            (&mut ch.stop, target.stop),
            (&mut ch.err, target.err),
        ] {
            let diff = tg - *cur;
            *cur += diff * k;
            max_delta = max_delta.max(diff.abs());
        }

        if !animated
            && max_delta < SETTLE_EPS
            && self.tilt_x.abs() < 0.002
            && self.tilt_y.abs() < 0.002
        {
            self.settled = true;
            return false;
        }
        true
    }

    /// 在 `rect`（正方形）里绘制状态球；尺寸任意，半径 `R = size * 0.39`。
    pub fn paint(&self, painter: &Painter, rect: Rect, tokens: &OnyxTokens) {
        let size = rect.width().min(rect.height());
        if size < 4.0 {
            return;
        }
        let (cx, cy) = (rect.center().x, rect.center().y);
        let big_r = size * 0.39;
        let fov = 3.4_f32;
        let unit = size / 44.0;
        let mono = tokens.orb_mono();
        let [mr, mg, mb, _] = mono.to_array();
        // 与 Canvas `rgba(244,244,246,a)` 同一合成模型（gamma 空间预乘），粒子明暗与设计稿一致
        let rgba = |a: f32| -> Color32 { css_rgba(mr as f32, mg as f32, mb as f32, a) };
        let dark = tokens.dark;
        let tilted = self.tilt_x.abs() > 1e-5 || self.tilt_y.abs() > 1e-5;

        struct Proj {
            sx: f32,
            sy: f32,
            z: f32,
            s: f32,
            d: f32,
            a: f32,
            r: f32,
        }
        let projected: Vec<Proj> = self
            .particles
            .iter()
            .map(|pt| {
                let (rx, ry, rz) = if tilted {
                    rot3(pt.x, pt.y, pt.z, self.tilt_x, self.tilt_y)
                } else {
                    (pt.x, pt.y, pt.z)
                };
                let sc = fov / (fov - rz);
                Proj {
                    sx: cx + rx * big_r * sc,
                    sy: cy + ry * big_r * sc,
                    z: rz,
                    s: sc,
                    d: (rz + 1.0) * 0.5,
                    a: pt.a,
                    r: pt.r,
                }
            })
            .collect();

        // 星座模式：26 颗主节点间欧氏距离 < 0.95 连线，最多 4 颗流动脉冲光点
        if self.channels.edge > 0.01 {
            let lw = (unit * 0.6).max(0.55);
            let mut active: Vec<(Pos2, Pos2)> = Vec::with_capacity(4);
            for i in 0..26.min(ORB_N) {
                let (a0, pa) = (&self.particles[i], &projected[i]);
                for j in (i + 1)..26.min(ORB_N) {
                    let b0 = &self.particles[j];
                    let dist =
                        ((a0.x - b0.x).powi(2) + (a0.y - b0.y).powi(2) + (a0.z - b0.z).powi(2))
                            .sqrt();
                    if dist < 0.95 {
                        let pb = &projected[j];
                        let fade = (1.0 - dist / 0.95)
                            * (0.2 + 0.8 * ((pa.d + pb.d) * 0.5))
                            * self.channels.edge;
                        painter.line_segment(
                            [pos2(pa.sx, pa.sy), pos2(pb.sx, pb.sy)],
                            Stroke::new(lw, rgba(fade * if dark { 0.46 } else { 0.36 })),
                        );
                        if active.len() < 4 && fade > 0.22 {
                            active.push((pos2(pa.sx, pa.sy), pos2(pb.sx, pb.sy)));
                        }
                    }
                }
            }
            for (k, (a, b)) in active.iter().enumerate() {
                let u = (self.t * 0.85 + k as f32 * 0.33).rem_euclid(1.0);
                painter.circle_filled(
                    pos2(a.x + (b.x - a.x) * u, a.y + (b.y - a.y) * u),
                    (unit * 0.95).max(0.75),
                    rgba(0.9 * self.channels.edge),
                );
            }
        }

        // 粒子按深度由远及近绘制
        let mut order: Vec<usize> = (0..projected.len()).collect();
        order.sort_by(|&a, &b| {
            projected[a]
                .z
                .partial_cmp(&projected[b].z)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        for idx in order {
            let pr = &projected[idx];
            if pr.a < 0.015 {
                continue;
            }
            let depth_alpha = pr.a * (0.16 + 0.84 * pr.d.max(0.0).powf(1.15));
            painter.circle_filled(
                pos2(pr.sx, pr.sy),
                (pr.r * unit * pr.s).max(0.45),
                rgba(depth_alpha * if dark { 0.96 } else { 0.88 }),
            );
        }

        // 终态中心符号交叉淡入：对勾 / 圆角方块 / 感叹号
        let ch = self.channels;
        let lw = (size * 0.042).max(1.65);
        if ch.check > 0.02 {
            painter.add(Shape::line(
                vec![
                    pos2(cx - size * 0.12, cy + size * 0.01),
                    pos2(cx - size * 0.03, cy + size * 0.10),
                    pos2(cx + size * 0.13, cy - size * 0.09),
                ],
                Stroke::new(lw, rgba(0.88 * ch.check)),
            ));
        }
        if ch.stop > 0.02 {
            let half = size * 0.1;
            painter.rect_filled(
                Rect::from_center_size(pos2(cx, cy), egui::vec2(half * 2.0, half * 2.0)),
                CornerRadius::same((size * 0.05).round().clamp(1.0, 6.0) as u8),
                rgba(0.62 * ch.stop),
            );
        }
        if ch.err > 0.02 {
            let c = rgba(0.88 * ch.err);
            painter.line_segment(
                [pos2(cx, cy - size * 0.12), pos2(cx, cy + size * 0.03)],
                Stroke::new(lw, c),
            );
            painter.circle_filled(pos2(cx, cy + size * 0.11), (size * 0.026).max(1.1), c);
        }
    }
}
