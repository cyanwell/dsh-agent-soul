//! AgentSoulNative v2.5 统一临界阻尼弹簧与一镜到底动效引擎 (`SpringPool` / `RectSpring`)。
//!
//! 特性：
//! - 二阶阻尼弹簧亚步积分（Semi-Implicit Euler with sub-stepping），`dt` 强制钳制在 `[0.0, 0.05]` 秒；
//! - 严守 **0% CPU 空闲休眠铁律**：所有弹簧落稳后自动 snap 并停帧；
//! - 全链路感知 `MotionMode` (`Full / Reduced / Off`)：
//!   - `Full`：标准 6 档弹簧物理（`SNAPPY_TAB` / `MODAL_POP` / `DRAWER_SLIDE` / `HERO_MORPH` / `THEME_CROSSFADE` / `MICRO_HOVER`）；
//!   - `Reduced`：`SpatialGeometry` 通道 0ms 瞬切（无晕动症大位移），`OpacityOrColor` 通道 90ms 平滑淡入；
//!   - `Off`：全通道 0ms 瞬切，`0 repaint` 零额外重绘。

use crate::theme::MotionMode;
use std::collections::HashMap;
use std::time::Instant;

/// 弹簧静止收敛阈值（常规归一化位移）
pub const SPRING_EPSILON_POS: f32 = 0.002;
/// 弹簧静止收敛阈值（常规归一化速度）
pub const SPRING_EPSILON_VEL: f32 = 0.01;
/// 矩形像素弹簧收敛阈值（位移 px）
pub const RECT_SPRING_EPSILON_POS: f32 = 0.25;
/// 矩形像素弹簧收敛阈值（速度 px/s）
pub const RECT_SPRING_EPSILON_VEL: f32 = 0.80;
/// 遗留常量：保留仅作向后兼容导出（闭式阻尼弹簧与单调 `Instant` 动画路径已不再使用该钳制上限，避免卡顿慢动作）
#[allow(dead_code)]
pub const SPRING_MAX_FRAME_DT: f32 = 0.05;
/// `MotionMode::Reduced` 下透明度/色彩通道的标准 90ms 过渡时长
pub const REDUCED_FADE_SEC: f32 = 0.09;

// ── ION Style v3.0 五拍语义动效常量（严格静息 0Hz / 580ms 并发硬帽 / 0ms 瞬收 / 640ms 非截断完成涟漪） ──

/// 第 1 拍：按压微馈 (`feedbackMs = 120ms`)
pub const ION_FEEDBACK_SEC: f32 = 0.12;
/// 第 2 拍：家族转场 / 场景切入 (`transitionMs = 280ms`)
pub const ION_TRANSITION_SEC: f32 = 0.28;
/// 第 3 拍：ECHO 回溯显影 / 证据连线 (`recallMs = 320ms`)
pub const ION_RECALL_SEC: f32 = 0.32;
/// 第 4 拍：单次确认落位 (`commitMs = 420ms`)
pub const ION_COMMIT_SEC: f32 = 0.42;
/// 场景显影标称时长 (`sceneMs = 720ms`，经由 `oneshot_progress` 时受 `ION_CONCURRENT_CAP_SEC = 580ms` 约束)
pub const ION_SCENE_SEC: f32 = 0.72;
/// 星金任务完成单次涟漪 (`ring = 640ms`，经由 `oneshot_ring_progress` 运行完整时长、永不循环)
pub const ION_RING_SEC: f32 = 0.64;
/// 并发动画硬帽 `G-050` (`580ms`)
pub const ION_CONCURRENT_CAP_SEC: f32 = 0.58;
/// 错误/超时抢占旁路响应上限 (`< 60ms`)
pub const ION_ERROR_PREEMPT_SEC: f32 = 0.06;

/// ION Style v2.0/v3.0 标准缓动曲线 `cubic-bezier(0.2, 0.75, 0.2, 1.0)`。
/// 保证端点精确 `0.0 -> 0.0`、`1.0 -> 1.0`，单调非减且无 NaN。
pub fn cubic_ion_ease(t: f32) -> f32 {
    if !t.is_finite() || t <= 0.0 {
        return 0.0;
    }
    if t >= 1.0 {
        return 1.0;
    }
    let x_target = t as f64;
    // Cubic Bezier control points P1=(0.2, 0.75), P2=(0.2, 1.0)
    const X1: f64 = 0.2;
    const Y1: f64 = 0.75;
    const X2: f64 = 0.2;
    const Y2: f64 = 1.0;

    let sample_x = |u: f64| -> f64 {
        let inv = 1.0 - u;
        3.0 * inv * inv * u * X1 + 3.0 * inv * u * u * X2 + u * u * u
    };
    let sample_dx = |u: f64| -> f64 {
        let inv = 1.0 - u;
        3.0 * inv * inv * X1 + 6.0 * inv * u * (X2 - X1) + 3.0 * u * u * (1.0 - X2)
    };
    let sample_y = |u: f64| -> f64 {
        let inv = 1.0 - u;
        3.0 * inv * inv * u * Y1 + 3.0 * inv * u * u * Y2 + u * u * u
    };

    let mut u = x_target;
    for _ in 0..6 {
        let err = sample_x(u) - x_target;
        if err.abs() < 1e-6 {
            break;
        }
        let dx = sample_dx(u);
        if dx.abs() < 1e-6 {
            break;
        }
        u = (u - err / dx).clamp(0.0, 1.0);
    }
    (sample_y(u) as f32).clamp(0.0, 1.0)
}

#[derive(Debug, Clone, Copy, Default)]
struct OneshotAnimState {
    last_seq: u64,
    start_instant: Option<Instant>,
    start_time_s: Option<f64>,
    max_elapsed: f32,
    done: bool,
}

/// Pure monotonic `Instant`-driven oneshot evaluator `(progress, active)`.
/// Never clamps frame delta, so stalled frames immediately catch up without slow-motion.
pub fn oneshot_progress_at(
    start: Instant,
    now: Instant,
    duration_s: f32,
    mode: MotionMode,
    cap_concurrent: bool,
) -> (f32, bool) {
    if !duration_s.is_finite() || duration_s <= 0.0 || mode == MotionMode::Off {
        return (1.0, false);
    }
    let eff_dur = match mode {
        MotionMode::Full => {
            if cap_concurrent {
                duration_s.clamp(0.01, ION_CONCURRENT_CAP_SEC)
            } else {
                duration_s.max(0.01)
            }
        }
        MotionMode::Reduced => duration_s.min(REDUCED_FADE_SEC).max(0.01),
        MotionMode::Off => return (1.0, false),
    };
    let elapsed = now.saturating_duration_since(start).as_secs_f32();
    if elapsed >= eff_dur {
        return (1.0, false);
    }
    let raw = (elapsed / eff_dur).clamp(0.0, 1.0);
    let eased = match mode {
        MotionMode::Full => cubic_ion_ease(raw),
        MotionMode::Reduced => raw,
        MotionMode::Off => 1.0,
    };
    (eased, true)
}

/// Pure monotonic `Instant`-driven completion ring evaluator (`ION_RING_SEC = 0.64s`, never capped at `0.58s`).
#[allow(dead_code)]
pub fn oneshot_ring_progress_at(start: Instant, now: Instant, mode: MotionMode) -> (f32, bool) {
    oneshot_progress_at(start, now, ION_RING_SEC, mode, false)
}

/// 一次性单拍动效进度驱动（`0.0..=1.0`，采用 `cubic_ion_ease`）：
/// - `trigger_seq == 0`：静息已收敛，直接返回 `1.0` 且 **0 重绘**；
/// - `trigger_seq` 变化：重启单次 0→1 时间轴，受 `ION_CONCURRENT_CAP_SEC (580ms)` 硬帽限制；
/// - `MotionMode::Off` 或 `duration_s <= 0.0`：`0ms` 瞬收直达 `1.0`，**0 重绘**；
/// - `MotionMode::Reduced`：压缩至 `REDUCED_FADE_SEC (90ms)` 轻淡入；
/// - 到达 `1.0` 后标记 `done = true` 并立即停止请求重绘（严格 **0Hz 静息**）。
pub fn oneshot_progress(
    ctx: &egui::Context,
    id: egui::Id,
    trigger_seq: u64,
    duration_s: f32,
) -> f32 {
    oneshot_progress_with_mode(
        ctx,
        id,
        trigger_seq,
        duration_s,
        crate::theme::active_motion_mode(),
    )
}

pub fn oneshot_progress_with_mode(
    ctx: &egui::Context,
    id: egui::Id,
    trigger_seq: u64,
    duration_s: f32,
    mode: MotionMode,
) -> f32 {
    oneshot_progress_inner(ctx, id, trigger_seq, duration_s, mode, true)
}

/// 星金任务完成单次涟漪专用进度驱动（`0.0..=1.0`，运行完整 `ION_RING_SEC = 0.64s`，不受 `0.58s` 并发硬帽截断）：
/// - `trigger_seq == 0`：静息已收敛，直接返回 `1.0` 且 **0 重绘**；
/// - `MotionMode::Full`：运行完整 `ION_RING_SEC (0.64s)`；
/// - `MotionMode::Reduced`：压缩至 `REDUCED_FADE_SEC (90ms)`；
/// - `MotionMode::Off`：`0ms` 瞬收直达 `1.0`，**0 重绘**；
/// - 到达 `done == true` 后立即停止请求重绘（严格 **0Hz 静息**）。
pub fn oneshot_ring_progress(ctx: &egui::Context, id: egui::Id, trigger_seq: u64) -> f32 {
    oneshot_ring_progress_with_mode(ctx, id, trigger_seq, crate::theme::active_motion_mode())
}

pub fn oneshot_ring_progress_with_mode(
    ctx: &egui::Context,
    id: egui::Id,
    trigger_seq: u64,
    mode: MotionMode,
) -> f32 {
    oneshot_progress_inner(ctx, id, trigger_seq, ION_RING_SEC, mode, false)
}

fn oneshot_progress_inner(
    ctx: &egui::Context,
    id: egui::Id,
    trigger_seq: u64,
    duration_s: f32,
    mode: MotionMode,
    cap_concurrent: bool,
) -> f32 {
    if trigger_seq == 0 || !duration_s.is_finite() || duration_s <= 0.0 || mode == MotionMode::Off {
        ctx.data_mut(|d| {
            d.insert_temp(
                id,
                OneshotAnimState {
                    last_seq: trigger_seq,
                    start_instant: None,
                    start_time_s: None,
                    max_elapsed: duration_s.max(0.0),
                    done: true,
                },
            );
        });
        return 1.0;
    }

    let eff_dur = match mode {
        MotionMode::Full => {
            if cap_concurrent {
                duration_s.clamp(0.01, ION_CONCURRENT_CAP_SEC)
            } else {
                duration_s.max(0.01)
            }
        }
        MotionMode::Reduced => duration_s.min(REDUCED_FADE_SEC).max(0.01),
        MotionMode::Off => return 1.0,
    };

    let now = Instant::now();
    let input_time = ctx.input(|i| i.time);
    let valid_input_time = input_time.is_finite().then_some(input_time);

    let mut state = ctx.data_mut(|d| d.get_temp::<OneshotAnimState>(id).unwrap_or_default());
    if state.last_seq != trigger_seq {
        state = OneshotAnimState {
            last_seq: trigger_seq,
            start_instant: Some(now),
            start_time_s: valid_input_time,
            max_elapsed: 0.0,
            done: false,
        };
    }

    if state.done {
        return 1.0;
    }

    // Strict monotonic elapsed time: never clamps frame dt (eliminates G-049/G-051 slow-motion).
    let wall_elapsed = state
        .start_instant
        .map_or(0.0, |s| now.saturating_duration_since(s).as_secs_f32());
    let egui_elapsed = match (state.start_time_s, valid_input_time) {
        (Some(s), Some(t)) => (t - s).max(0.0) as f32,
        _ => 0.0,
    };
    let elapsed = wall_elapsed.max(egui_elapsed).max(state.max_elapsed);
    state.max_elapsed = elapsed;

    let progress = if elapsed >= eff_dur {
        state.done = true;
        state.max_elapsed = eff_dur;
        1.0
    } else {
        let raw = (elapsed / eff_dur).clamp(0.0, 1.0);
        match mode {
            MotionMode::Full => cubic_ion_ease(raw),
            MotionMode::Reduced => raw,
            MotionMode::Off => 1.0,
        }
    };

    let still_running = !state.done;
    ctx.data_mut(|d| d.insert_temp(id, state));
    if still_running {
        crate::frame_scheduler::request_repaint_after_if_visible(
            ctx,
            crate::frame_scheduler::TARGET_FRAME_PERIOD,
        );
    }
    progress
}

/// 关闭/取消/错误抢占时的 `0ms` 瞬收辅助：立即标记指定单拍动效为完成态，零后续唤醒。
pub fn oneshot_reset_instant(ctx: &egui::Context, id: egui::Id, seq: u64) {
    ctx.data_mut(|d| {
        d.insert_temp(
            id,
            OneshotAnimState {
                last_seq: seq,
                start_instant: None,
                start_time_s: None,
                max_elapsed: ION_CONCURRENT_CAP_SEC.max(ION_RING_SEC),
                done: true,
            },
        );
    });
}

/// 动效通道语义标记：决定在 `MotionMode::Reduced` 下的降级策略。
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MotionChannel {
    /// 纯透明度 / 色彩过渡：`Reduced` 下走 90ms 淡入；`Off` 下 0ms 瞬切
    OpacityOrColor,
    /// 位移 / 缩放 / 宽度几何过渡：`Reduced` 与 `Off` 下均 0ms 瞬切（防晕动症位移）
    #[default]
    SpatialGeometry,
}

/// 集中式布尔值过渡辅助（全仓替代裸 `ctx.animate_bool_with_time`，严格响应 `MotionMode`）。
/// `MotionMode::Off` 时绝不调用 egui 动画，保证零额外重绘。
#[inline]
pub fn animate_bool(ctx: &egui::Context, id: egui::Id, target: bool, full_sec: f32) -> f32 {
    match crate::theme::active_motion_mode() {
        MotionMode::Full => ctx.animate_bool_with_time(id, target, full_sec),
        MotionMode::Reduced => ctx.animate_bool_with_time(id, target, REDUCED_FADE_SEC),
        MotionMode::Off => {
            if target {
                1.0
            } else {
                0.0
            }
        }
    }
}

/// 集中式周期呼吸脉冲辅助（`0.0..=1.0`）：
/// `Full` 正常呼吸，`Reduced` 降速 0.25x，`Off` 返回恒定 `0.68`（静息不请求重绘）。
#[inline]
pub fn motion_pulse(elapsed: f64, speed: f64) -> f32 {
    match crate::theme::active_motion_mode() {
        MotionMode::Full => (0.5 + 0.5 * (elapsed * speed).sin()) as f32,
        MotionMode::Reduced => (0.5 + 0.5 * (elapsed * speed * 0.25).sin()) as f32,
        MotionMode::Off => 0.68,
    }
}

/// Context-persisted scalar spring for small, local hover effects.
/// Spatial effects snap outside Full mode, advance via monotonic `Instant` without
/// `dt` clamping slow-motion, preserve velocity on mid-flight reversals, and only
/// request frames while moving (gated by the hidden-window visibility check).
pub fn spring_value(
    ctx: &egui::Context,
    id: egui::Id,
    target: f32,
    initial: f32,
    config: SpringConfig,
    mode: MotionMode,
) -> (f32, bool) {
    let clock_id = id.with("_clock");
    let now = Instant::now();
    let mut state = ctx.data_mut(|data| {
        data.get_temp::<SpringState>(id)
            .unwrap_or_else(|| SpringState::new(initial, target, config))
    });
    state.config = config;
    if mode != MotionMode::Full {
        state.snap(target);
        ctx.data_mut(|data| {
            data.insert_temp(id, state);
            data.insert_temp(clock_id, Option::<Instant>::None);
        });
        return (target, false);
    }
    let was_settled = state.settled;
    // Preserves position and velocity when reversing target mid-flight.
    state.set_target(target);
    let dt = if was_settled {
        0.0
    } else {
        let wall_dt = ctx
            .data(|data| data.get_temp::<Option<Instant>>(clock_id).flatten())
            .map(|last| now.saturating_duration_since(last).as_secs_f32())
            .unwrap_or(0.0);
        if wall_dt >= 1.0e-4 {
            wall_dt
        } else {
            ctx.input(|input| {
                if input.unstable_dt.is_finite() && input.unstable_dt > 0.0 {
                    input.unstable_dt
                } else {
                    input.predicted_dt
                }
            })
            .max(0.0)
        }
    };
    let active = state.step(dt);
    let value = state.value;
    ctx.data_mut(|data| {
        data.insert_temp(id, state);
        if active {
            data.insert_temp(clock_id, Some(now));
        } else {
            data.insert_temp(clock_id, Option::<Instant>::None);
        }
    });
    if active {
        crate::frame_scheduler::request_repaint_after_if_visible(
            ctx,
            crate::frame_scheduler::TARGET_FRAME_PERIOD,
        );
    }
    (value, active)
}

/// 二阶弹簧物理参数配置（刚度 `stiffness` 与阻尼比 `damping_ratio`，1.0 = 严格临界阻尼无过冲）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpringConfig {
    pub stiffness: f32,
    pub damping_ratio: f32,
}

#[allow(dead_code)]
impl SpringConfig {
    /// 顶栏/子页激活滑块、方向切 Tab（~145ms 临界收敛）
    pub const SNAPPY_TAB: Self = Self {
        stiffness: 420.0,
        damping_ratio: 1.0,
    };

    /// L2 模态弹窗、指令板、皮肤试穿坞入场（~170ms 微润收敛）
    pub const MODAL_POP: Self = Self {
        stiffness: 380.0,
        damping_ratio: 0.90,
    };

    /// L2 模态弹窗退场（关闭比打开快 ~25%，临界干脆收起）
    pub const MODAL_CLOSE: Self = Self {
        stiffness: 520.0,
        damping_ratio: 1.0,
    };

    /// 对话左右栏折叠、五维微调抽屉、工具折叠（~195ms 临界收敛）
    pub const DRAWER_SLIDE: Self = Self {
        stiffness: 260.0,
        damping_ratio: 1.0,
    };

    /// 提案 A 灵境 ↔ 对话右翼 Live2D 共享坐标镜头推移（~275ms 剧场微刹）
    pub const HERO_MORPH: Self = Self {
        stiffness: 210.0,
        damping_ratio: 0.94,
    };

    /// 8 主题切换全站色彩插值与背景换场（~240ms 临界收敛）
    pub const THEME_CROSSFADE: Self = Self {
        stiffness: 220.0,
        damping_ratio: 1.0,
    };

    /// 按钮/芯片/卡片悬停与激活微反馈（~110ms 临界收敛）
    pub const MICRO_HOVER: Self = Self {
        stiffness: 520.0,
        damping_ratio: 1.0,
    };

    /// 终末地精密仪器快门吸附（~95ms 临界零过冲，144Hz 刻度锁止手感）
    pub const INSTRUMENT_SNAP: Self = Self {
        stiffness: 680.0,
        damping_ratio: 1.0,
    };

    /// 终末地单次 45° 精密扫光脉冲（~220ms 轻阻尼平滑收尾，收敛即休眠 0Hz）
    pub const SCANLINE_SWEEP: Self = Self {
        stiffness: 290.0,
        damping_ratio: 0.96,
    };

    /// 次世代 ION 星潮激进液态弹性（适度欠阻尼水滴回弹过冲，~240ms 收束，严格回归 0Hz）
    #[allow(dead_code)]
    pub const LIQUID_SNAP: Self = Self {
        stiffness: 390.0,
        damping_ratio: 0.68,
    };

    // ── 向后兼容旧常量别名 ──
    pub const SNAPPY: Self = Self::SNAPPY_TAB;
    pub const SMOOTH: Self = Self::DRAWER_SLIDE;
    pub const GENTLE: Self = Self::THEME_CROSSFADE;
    pub const BOUNCY: Self = Self::MODAL_POP;

    #[inline]
    pub fn damping_coeff(self) -> f32 {
        let k = self.stiffness.max(1.0);
        let z = self.damping_ratio.clamp(0.1, 4.0);
        2.0 * z * k.sqrt()
    }
}

impl Default for SpringConfig {
    fn default() -> Self {
        Self::DRAWER_SLIDE
    }
}

/// 单个命名 `f32` 弹簧的实时物理状态。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpringState {
    pub value: f32,
    pub velocity: f32,
    pub target: f32,
    pub config: SpringConfig,
    pub channel: MotionChannel,
    pub settled: bool,
}

impl SpringState {
    pub fn new(initial: f32, target: f32, config: SpringConfig) -> Self {
        Self::new_with_channel(initial, target, config, MotionChannel::SpatialGeometry)
    }

    pub fn new_with_channel(
        initial: f32,
        target: f32,
        config: SpringConfig,
        channel: MotionChannel,
    ) -> Self {
        let init = sanitize_f32(initial, 0.0);
        let tgt = sanitize_f32(target, init);
        let settled = (init - tgt).abs() <= SPRING_EPSILON_POS;
        Self {
            value: if settled { tgt } else { init },
            velocity: 0.0,
            target: tgt,
            config,
            channel,
            settled,
        }
    }

    /// 仅当位移或速度超过静止阈值时返回 `true`。
    #[inline]
    pub fn is_active(&self) -> bool {
        self.is_active_eps(SPRING_EPSILON_POS, SPRING_EPSILON_VEL)
    }

    #[inline]
    pub fn is_active_eps(&self, eps_pos: f32, eps_vel: f32) -> bool {
        if self.settled {
            return false;
        }
        (self.value - self.target).abs() > eps_pos || self.velocity.abs() > eps_vel
    }

    /// 设定新目标值；若目标偏离当前位置超出阈值则自动唤醒弹簧。
    pub fn set_target(&mut self, target: f32) {
        self.set_target_eps(target, SPRING_EPSILON_POS, SPRING_EPSILON_VEL);
    }

    pub fn set_target_eps(&mut self, target: f32, eps_pos: f32, eps_vel: f32) {
        let tgt = sanitize_f32(target, self.target);
        self.target = tgt;
        if (self.value - self.target).abs() > eps_pos || self.velocity.abs() > eps_vel {
            self.settled = false;
        } else {
            self.value = self.target;
            self.velocity = 0.0;
            self.settled = true;
        }
    }

    /// 瞬移锁定到指定值并立即进入休眠。
    pub fn snap(&mut self, value: f32) {
        let v = sanitize_f32(value, 0.0);
        self.value = v;
        self.target = v;
        self.velocity = 0.0;
        self.settled = true;
    }

    /// 以钳制步长推进一帧弹簧物理（默认 Full 物理），返回步进后是否仍处于活跃状态。
    pub fn step(&mut self, raw_dt: f32) -> bool {
        self.step_eps(raw_dt, SPRING_EPSILON_POS, SPRING_EPSILON_VEL)
    }

    /// 感知 `MotionMode` 推进一帧弹簧物理。
    pub fn step_with_mode(&mut self, raw_dt: f32, mode: MotionMode) -> bool {
        match mode {
            MotionMode::Off => {
                self.snap(self.target);
                false
            }
            MotionMode::Reduced => match self.channel {
                MotionChannel::SpatialGeometry => {
                    self.snap(self.target);
                    false
                }
                MotionChannel::OpacityOrColor => {
                    if self.settled {
                        return false;
                    }
                    let dt = sanitize_f32(raw_dt, 0.0).max(0.0);
                    if dt <= 0.0 {
                        return self.is_active();
                    }
                    let step_delta = (dt / REDUCED_FADE_SEC).clamp(0.0, 1.0);
                    let diff = self.target - self.value;
                    if diff.abs() <= step_delta.max(SPRING_EPSILON_POS) {
                        self.snap(self.target);
                        false
                    } else {
                        self.value += diff.signum() * step_delta;
                        self.velocity = 0.0;
                        true
                    }
                }
            },
            MotionMode::Full => self.step(raw_dt),
        }
    }

    pub fn step_eps(&mut self, raw_dt: f32, eps_pos: f32, eps_vel: f32) -> bool {
        if self.settled {
            return false;
        }
        // Closed-form damped spring solver is unconditionally stable for any dt >= 0,
        // so never clamp dt to 50ms (prevents slow-motion under frame stalls).
        let dt = sanitize_f32(raw_dt, 0.0).max(0.0);
        if dt <= 0.0 {
            return self.is_active_eps(eps_pos, eps_vel);
        }

        let (value, velocity) = solve_damped_spring_closed_form(
            self.value as f64,
            self.velocity as f64,
            self.target as f64,
            self.config.stiffness.clamp(1.0, 2000.0) as f64,
            self.config.damping_ratio.clamp(0.1, 4.0) as f64,
            dt as f64,
        );
        self.value = value as f32;
        self.velocity = velocity as f32;

        if !self.value.is_finite() || !self.velocity.is_finite() {
            self.value = self.target;
            self.velocity = 0.0;
            self.settled = true;
            return false;
        }

        if (self.value - self.target).abs() <= eps_pos && self.velocity.abs() <= eps_vel {
            self.value = self.target;
            self.velocity = 0.0;
            self.settled = true;
            false
        } else {
            true
        }
    }
}

fn solve_damped_spring_closed_form(
    value: f64,
    velocity: f64,
    target: f64,
    stiffness: f64,
    damping_ratio: f64,
    dt: f64,
) -> (f64, f64) {
    let omega = stiffness.sqrt();
    let y0 = value - target;
    let zeta = damping_ratio;
    let (y, v) = if zeta < 1.0 - 1.0e-7 {
        let damped_omega = omega * (1.0 - zeta * zeta).sqrt();
        let decay = (-zeta * omega * dt).exp();
        let sin = (damped_omega * dt).sin();
        let cos = (damped_omega * dt).cos();
        let b = (velocity + zeta * omega * y0) / damped_omega;
        let inner = y0 * cos + b * sin;
        let inner_v = -y0 * damped_omega * sin + b * damped_omega * cos;
        (decay * inner, decay * (inner_v - zeta * omega * inner))
    } else if zeta <= 1.0 + 1.0e-7 {
        let decay = (-omega * dt).exp();
        let c = velocity + omega * y0;
        let inner = y0 + c * dt;
        (decay * inner, decay * (c - omega * inner))
    } else {
        let root = (zeta * zeta - 1.0).sqrt();
        let r1 = -omega * (zeta - root);
        let r2 = -omega * (zeta + root);
        let denom = r1 - r2;
        let a = (velocity - r2 * y0) / denom;
        let b = (r1 * y0 - velocity) / denom;
        let e1 = (r1 * dt).exp();
        let e2 = (r2 * dt).exp();
        (a * e1 + b * e2, a * r1 * e1 + b * r2 * e2)
    };
    (target + y, v)
}

/// 4 通道屏幕矩形弹簧（专供提案 A 灵境 ↔ 对话右翼 Live2D 共享坐标镜头推移）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RectSpring {
    pub x: SpringState,
    pub y: SpringState,
    pub w: SpringState,
    pub h: SpringState,
}

impl Default for RectSpring {
    fn default() -> Self {
        Self::from_rect(egui::Rect::NOTHING, SpringConfig::HERO_MORPH)
    }
}

impl RectSpring {
    pub fn from_rect(rect: egui::Rect, cfg: SpringConfig) -> Self {
        let (x, y, w, h) = if rect.is_finite() {
            (
                rect.min.x,
                rect.min.y,
                rect.width().max(0.0),
                rect.height().max(0.0),
            )
        } else {
            (0.0, 0.0, 0.0, 0.0)
        };
        Self {
            x: SpringState::new(x, x, cfg),
            y: SpringState::new(y, y, cfg),
            w: SpringState::new(w, w, cfg),
            h: SpringState::new(h, h, cfg),
        }
    }

    pub fn snap(&mut self, rect: egui::Rect) {
        if !rect.is_finite() {
            return;
        }
        self.x.snap(rect.min.x);
        self.y.snap(rect.min.y);
        self.w.snap(rect.width().max(0.0));
        self.h.snap(rect.height().max(0.0));
    }

    pub fn set_target(&mut self, target: egui::Rect, cfg: SpringConfig, mode: MotionMode) {
        if !target.is_finite() {
            return;
        }
        self.x.config = cfg;
        self.y.config = cfg;
        self.w.config = cfg;
        self.h.config = cfg;
        if matches!(mode, MotionMode::Off | MotionMode::Reduced) {
            self.snap(target);
            return;
        }
        self.x.set_target_eps(
            target.min.x,
            RECT_SPRING_EPSILON_POS,
            RECT_SPRING_EPSILON_VEL,
        );
        self.y.set_target_eps(
            target.min.y,
            RECT_SPRING_EPSILON_POS,
            RECT_SPRING_EPSILON_VEL,
        );
        self.w.set_target_eps(
            target.width().max(0.0),
            RECT_SPRING_EPSILON_POS,
            RECT_SPRING_EPSILON_VEL,
        );
        self.h.set_target_eps(
            target.height().max(0.0),
            RECT_SPRING_EPSILON_POS,
            RECT_SPRING_EPSILON_VEL,
        );
    }

    /// 推进一帧矩形弹簧，返回是否仍活跃；`Off` / `Reduced` 立即 `snap` 返回 `false`。
    pub fn step(&mut self, dt: f32, mode: MotionMode) -> bool {
        if matches!(mode, MotionMode::Off | MotionMode::Reduced) {
            let tgt = egui::Rect::from_min_size(
                egui::pos2(self.x.target, self.y.target),
                egui::vec2(self.w.target.max(0.0), self.h.target.max(0.0)),
            );
            self.snap(tgt);
            return false;
        }
        let ax = self
            .x
            .step_eps(dt, RECT_SPRING_EPSILON_POS, RECT_SPRING_EPSILON_VEL);
        let ay = self
            .y
            .step_eps(dt, RECT_SPRING_EPSILON_POS, RECT_SPRING_EPSILON_VEL);
        let aw = self
            .w
            .step_eps(dt, RECT_SPRING_EPSILON_POS, RECT_SPRING_EPSILON_VEL);
        let ah = self
            .h
            .step_eps(dt, RECT_SPRING_EPSILON_POS, RECT_SPRING_EPSILON_VEL);
        let active = ax || ay || aw || ah;
        if !active {
            // 全部收敛时精确 snap 目标值，消除残余亚像素误差
            let tgt = egui::Rect::from_min_size(
                egui::pos2(self.x.target, self.y.target),
                egui::vec2(self.w.target.max(0.0), self.h.target.max(0.0)),
            );
            self.snap(tgt);
        }
        active
    }

    #[inline]
    pub fn current_rect(&self) -> egui::Rect {
        egui::Rect::from_min_size(
            egui::pos2(self.x.value, self.y.value),
            egui::vec2(self.w.value.max(1.0), self.h.value.max(1.0)),
        )
    }

    /// 计算相对 `(from, to)` 的 0.0..=1.0 推移进度，用于同步驱动背景暗纱与 HUD 视差。
    pub fn progress(&self, from: egui::Rect, to: egui::Rect) -> f32 {
        let total_dx = to.center().x - from.center().x;
        let total_dy = to.center().y - from.center().y;
        let total_dw = to.width() - from.width();
        let total_dh = to.height() - from.height();
        let total_dist =
            (total_dx * total_dx + total_dy * total_dy + total_dw * total_dw + total_dh * total_dh)
                .sqrt();
        if total_dist < 1.0 {
            return 1.0;
        }
        let cur = self.current_rect();
        let cur_dx = cur.center().x - from.center().x;
        let cur_dy = cur.center().y - from.center().y;
        let cur_dw = cur.width() - from.width();
        let cur_dh = cur.height() - from.height();
        let cur_dist =
            (cur_dx * cur_dx + cur_dy * cur_dy + cur_dw * cur_dw + cur_dh * cur_dh).sqrt();
        (cur_dist / total_dist).clamp(0.0, 1.0)
    }
}

/// 统一管理全局或面板级命名 `f32` 弹簧的动效池（自动感知全局 `MotionMode`）。
#[derive(Debug, Default, Clone)]
pub struct SpringPool {
    springs: HashMap<String, SpringState>,
    active_keys: Vec<String>,
    active_indices: HashMap<String, usize>,
}

#[allow(dead_code)]
impl SpringPool {
    pub fn new() -> Self {
        Self {
            springs: HashMap::new(),
            active_keys: Vec::new(),
            active_indices: HashMap::new(),
        }
    }

    /// 更新或创建命名弹簧的目标值（默认使用 `SpringConfig::DRAWER_SLIDE`，新建时从 `target` 起步以免首帧闪烁）。
    pub fn set_target(&mut self, key: impl Into<String>, target: f32) {
        let key_s = key.into();
        let mode = crate::theme::active_motion_mode();
        if let Some(st) = self.springs.get_mut(&key_s) {
            if mode == MotionMode::Off
                || (mode == MotionMode::Reduced && st.channel == MotionChannel::SpatialGeometry)
            {
                st.snap(target);
            } else {
                st.set_target(target);
            }
        } else {
            self.springs.insert(
                key_s.clone(),
                SpringState::new(target, target, SpringConfig::DRAWER_SLIDE),
            );
        }
        self.refresh_active_key(&key_s);
    }

    /// 更新或创建带自定义初值与物理参数的命名弹簧（默认 `SpatialGeometry` 通道）。
    pub fn set_target_with(
        &mut self,
        key: impl Into<String>,
        target: f32,
        initial: f32,
        config: SpringConfig,
    ) {
        self.set_target_channel(key, target, initial, config, MotionChannel::SpatialGeometry);
    }

    /// 更新或创建带明确动效通道的命名弹簧（自动遵循 `MotionMode`）。
    pub fn set_target_channel(
        &mut self,
        key: impl Into<String>,
        target: f32,
        initial: f32,
        config: SpringConfig,
        channel: MotionChannel,
    ) {
        let key_s = key.into();
        let mode = crate::theme::active_motion_mode();
        let should_snap = mode == MotionMode::Off
            || (mode == MotionMode::Reduced && channel == MotionChannel::SpatialGeometry);
        if let Some(st) = self.springs.get_mut(&key_s) {
            st.config = config;
            st.channel = channel;
            if should_snap {
                st.snap(target);
            } else {
                st.set_target(target);
            }
        } else {
            let mut st = SpringState::new_with_channel(initial, target, config, channel);
            if should_snap {
                st.snap(target);
            }
            self.springs.insert(key_s.clone(), st);
        }
        self.refresh_active_key(&key_s);
    }

    /// 显式重置弹簧初值并向目标值运动（适用于每次 Tab 切入 / 主题换肤重新起步）。
    pub fn restart_channel(
        &mut self,
        key: impl Into<String>,
        from: f32,
        to: f32,
        config: SpringConfig,
        channel: MotionChannel,
    ) {
        let key_s = key.into();
        let mode = crate::theme::active_motion_mode();
        let should_snap = mode == MotionMode::Off
            || (mode == MotionMode::Reduced && channel == MotionChannel::SpatialGeometry);
        let mut st = SpringState::new_with_channel(from, to, config, channel);
        if should_snap {
            st.snap(to);
        }
        self.springs.insert(key_s.clone(), st);
        self.refresh_active_key(&key_s);
    }

    /// 一站式便捷接口：设置目标值并返回当前弹簧实时值（适合在 UI 渲染循环内直接调用）。
    pub fn animate(&mut self, key: &str, target: f32, initial: f32, config: SpringConfig) -> f32 {
        self.animate_channel(key, target, initial, config, MotionChannel::SpatialGeometry)
    }

    /// 一站式带语义通道便捷接口：设置目标值并返回当前弹簧实时值。
    pub fn animate_channel(
        &mut self,
        key: &str,
        target: f32,
        initial: f32,
        config: SpringConfig,
        channel: MotionChannel,
    ) -> f32 {
        let mode = crate::theme::active_motion_mode();
        let should_snap = mode == MotionMode::Off
            || (mode == MotionMode::Reduced && channel == MotionChannel::SpatialGeometry);
        let value = if let Some(st) = self.springs.get_mut(key) {
            st.config = config;
            st.channel = channel;
            if should_snap {
                st.snap(target);
            } else {
                st.set_target(target);
            }
            st.value
        } else {
            let mut st = SpringState::new_with_channel(initial, target, config, channel);
            if should_snap {
                st.snap(target);
            }
            let val = st.value;
            self.springs.insert(key.to_string(), st);
            val
        };
        self.refresh_active_key(key);
        value
    }

    /// 瞬时锁定弹簧值（无过渡动画，立即休眠）。
    pub fn snap(&mut self, key: impl Into<String>, value: f32) {
        let key_s = key.into();
        if let Some(st) = self.springs.get_mut(&key_s) {
            st.snap(value);
        } else {
            self.springs.insert(
                key_s.clone(),
                SpringState::new(value, value, SpringConfig::DRAWER_SLIDE),
            );
        }
        self.refresh_active_key(&key_s);
    }

    /// 读取当前弹簧值。
    pub fn get(&self, key: &str) -> Option<f32> {
        self.springs.get(key).map(|s| s.value)
    }

    /// 读取当前弹簧值，不存在时返回 `default`。
    pub fn get_or(&self, key: &str, default: f32) -> f32 {
        self.springs.get(key).map(|s| s.value).unwrap_or(default)
    }

    /// 读取完整状态快照。
    pub fn state(&self, key: &str) -> Option<SpringState> {
        self.springs.get(key).copied()
    }

    /// 当前是否仍有至少一个未收敛的活跃弹簧。
    pub fn is_active(&self) -> bool {
        !self.active_keys.is_empty()
    }

    /// 当前未收敛的活跃弹簧数量。
    pub fn active_count(&self) -> usize {
        self.active_keys.len()
    }

    /// 推进全部弹簧一帧（自动感知全局 `MotionMode`），返回是否仍需要下一帧重绘。
    pub fn tick(&mut self, raw_dt: f32) -> bool {
        self.tick_with_mode(raw_dt, crate::theme::active_motion_mode())
    }

    /// 按显式指定的 `MotionMode` 推进全部弹簧一帧（便于无全局状态依赖的单元测试）。
    pub fn tick_with_mode(&mut self, raw_dt: f32, mode: MotionMode) -> bool {
        let dt = sanitize_f32(raw_dt, 0.0).max(0.0);
        let mut index = 0usize;
        while index < self.active_keys.len() {
            let active = {
                let key = &self.active_keys[index];
                self.springs
                    .get_mut(key)
                    .is_some_and(|state| state.step_with_mode(dt, mode))
            };
            if active {
                index += 1;
            } else {
                let removed = self.active_keys.swap_remove(index);
                self.active_indices.remove(&removed);
                if index < self.active_keys.len() {
                    let moved_key = &self.active_keys[index];
                    if let Some(moved_index) = self.active_indices.get_mut(moved_key) {
                        *moved_index = index;
                    }
                }
            }
        }
        !self.active_keys.is_empty()
    }

    /// 推进弹簧并在且仅在仍有活跃弹簧时请求 `egui::Context` 重绘（静止或 `MotionMode::Off` 时 0% CPU 休眠，并尊重隐藏窗口门禁）。
    pub fn tick_and_request_repaint(&mut self, ctx: &egui::Context, raw_dt: f32) -> bool {
        let active = self.tick(raw_dt);
        if active {
            crate::frame_scheduler::request_repaint_after_if_visible(
                ctx,
                crate::frame_scheduler::TARGET_FRAME_PERIOD,
            );
        }
        active
    }

    pub fn remove(&mut self, key: &str) {
        self.springs.remove(key);
        self.remove_active_key(key);
    }

    pub fn clear(&mut self) {
        self.springs.clear();
        self.active_keys.clear();
        self.active_indices.clear();
    }

    pub fn len(&self) -> usize {
        self.springs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.springs.is_empty()
    }

    fn refresh_active_key(&mut self, key: &str) {
        if self.springs.get(key).is_some_and(SpringState::is_active) {
            if !self.active_indices.contains_key(key) {
                let index = self.active_keys.len();
                self.active_keys.push(key.to_string());
                self.active_indices.insert(key.to_string(), index);
            }
        } else {
            self.remove_active_key(key);
        }
    }

    fn remove_active_key(&mut self, key: &str) {
        let Some(index) = self.active_indices.remove(key) else {
            return;
        };
        self.active_keys.swap_remove(index);
        if index < self.active_keys.len() {
            let moved_key = &self.active_keys[index];
            if let Some(moved_index) = self.active_indices.get_mut(moved_key) {
                *moved_index = index;
            }
        }
    }
}

/// 触发一次有限时单次扫光脉冲（`0.0 -> 1.0`，由 `SpringConfig::SCANLINE_SWEEP` 闭式阻尼弹簧驱动）：
/// - `MotionMode::Full`：~220ms 单次扫描，收敛后自动移出 `SpringPool` 活跃集合回落严格 0Hz；
/// - `MotionMode::Reduced`：走 `OpacityOrColor` 90ms 轻短渐变；
/// - `MotionMode::Off` 或低功耗极简模式：0ms 瞬切至 `1.0`（关闭态），0 唤醒、0 活跃弹簧。
#[allow(dead_code)]
pub fn trigger_one_shot_sweep(pool: &mut SpringPool, key: &str) {
    if crate::theme::is_low_power_lite_mode()
        || crate::theme::active_motion_mode() == MotionMode::Off
    {
        pool.snap(key, 1.0);
        return;
    }
    pool.restart_channel(
        key,
        0.0,
        1.0,
        SpringConfig::SCANLINE_SWEEP,
        MotionChannel::OpacityOrColor,
    );
}

/// 读取 `trigger_one_shot_sweep` 对应的单次扫光进度：仅在未收敛且处于 `(0.001..0.999)` 返回有效值，其余返回 `-1.0`（着色器关闭态）。
#[allow(dead_code)]
#[inline]
pub fn one_shot_sweep_progress(pool: &SpringPool, key: &str) -> f32 {
    match pool.state(key) {
        Some(st) if !st.settled && st.value > 0.001 && st.value < 0.999 => st.value.clamp(0.0, 1.0),
        _ => -1.0,
    }
}

#[inline]
fn sanitize_f32(v: f32, fallback: f32) -> f32 {
    if v.is_finite() {
        v
    } else {
        fallback
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spring_critically_damped_converges_without_overshoot_and_sleeps() {
        let _guard = crate::theme::TEST_GLOBAL_THEME_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let prev = crate::theme::active_theme_overrides();
        let mut full_ov = prev.clone();
        full_ov.motion_mode = MotionMode::Full;
        crate::theme::set_active_theme_overrides(full_ov);

        let mut pool = SpringPool::new();
        pool.set_target_with("drawer_w", 280.0, 0.0, SpringConfig::SNAPPY);
        assert!(pool.is_active());
        assert_eq!(pool.active_count(), 1);

        let mut max_val = 0.0_f32;
        let mut settled_at = None;
        for frame in 0..240 {
            let active = pool.tick_with_mode(1.0 / 60.0, MotionMode::Full);
            let v = pool.get("drawer_w").unwrap();
            assert!(v.is_finite());
            max_val = max_val.max(v);
            if !active {
                settled_at = Some(frame);
                break;
            }
        }

        assert!(
            settled_at.is_some(),
            "critically damped spring must converge within 4 seconds"
        );
        assert!(
            max_val <= 280.5,
            "critically damped spring should not meaningfully overshoot target: max_val={max_val}"
        );
        assert_eq!(pool.get("drawer_w"), Some(280.0));
        assert!(!pool.is_active(), "settled spring must go idle (0% CPU)");
        assert_eq!(pool.active_count(), 0);
        // 再次 tick 仍然返回 false，绝不无故唤醒
        assert!(!pool.tick_with_mode(1.0 / 60.0, MotionMode::Full));
        crate::theme::set_active_theme_overrides(prev);
    }

    #[test]
    fn closed_form_spring_matches_60_hz_and_144_hz_at_equal_elapsed_time() {
        for damping_ratio in [0.72, 1.0, 1.65] {
            let config = SpringConfig {
                stiffness: 64.0,
                damping_ratio,
            };
            let mut at_60 = SpringState::new(0.0, 1.0, config);
            let mut at_144 = at_60;
            for _ in 0..60 {
                at_60.step(1.0 / 60.0);
            }
            for _ in 0..144 {
                at_144.step(1.0 / 144.0);
            }
            assert!((at_60.value - at_144.value).abs() < 1.0e-4);
            assert!((at_60.velocity - at_144.velocity).abs() < 1.0e-3);
            assert!(at_60.value.is_finite() && at_60.velocity.is_finite());
        }
    }

    #[test]
    fn spring_pool_ticks_only_the_active_set_and_removes_settled_keys() {
        let _guard = crate::theme::TEST_GLOBAL_THEME_LOCK
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let previous = crate::theme::active_theme_overrides();
        let mut full = previous.clone();
        full.motion_mode = MotionMode::Full;
        crate::theme::set_active_theme_overrides(full);
        let mut pool = SpringPool::new();
        for index in 0..2000 {
            pool.snap(format!("idle_{index}"), index as f32);
        }
        pool.set_target_channel(
            "moving",
            1.0,
            0.0,
            SpringConfig::SNAPPY_TAB,
            MotionChannel::SpatialGeometry,
        );
        assert_eq!(pool.active_count(), 1);
        for _ in 0..180 {
            pool.tick_with_mode(1.0 / 144.0, MotionMode::Full);
        }
        assert_eq!(pool.active_count(), 0);
        assert_eq!(pool.len(), 2001);
        crate::theme::set_active_theme_overrides(previous);
    }

    #[test]
    fn spring_clamps_huge_dt_after_background_resume() {
        let _guard = crate::theme::TEST_GLOBAL_THEME_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let prev = crate::theme::active_theme_overrides();
        let mut full_ov = prev.clone();
        full_ov.motion_mode = MotionMode::Full;
        crate::theme::set_active_theme_overrides(full_ov);

        let mut pool = SpringPool::new();
        pool.set_target_with("panel_alpha", 1.0, 0.0, SpringConfig::SNAPPY);
        // 模拟切后台 30 秒后唤醒，或传入 NaN/负值
        let _ = pool.tick_with_mode(30.0, MotionMode::Full);
        let v1 = pool.get("panel_alpha").unwrap();
        assert!(v1.is_finite() && (0.0..=1.1).contains(&v1), "v1={v1}");

        let _ = pool.tick_with_mode(f32::NAN, MotionMode::Full);
        let _ = pool.tick_with_mode(-5.0, MotionMode::Full);
        let v2 = pool.get("panel_alpha").unwrap();
        assert!(v2.is_finite(), "NaN/negative dt must not poison spring");
        crate::theme::set_active_theme_overrides(prev);
    }

    #[test]
    fn spring_zero_wakeup_when_already_at_target_or_snapped() {
        let _guard = crate::theme::TEST_GLOBAL_THEME_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let prev = crate::theme::active_theme_overrides();
        let mut full_ov = prev.clone();
        full_ov.motion_mode = MotionMode::Full;
        crate::theme::set_active_theme_overrides(full_ov);

        let mut pool = SpringPool::new();
        pool.set_target("idle_key", 1.0);
        assert!(!pool.is_active());
        assert!(!pool.tick_with_mode(0.016, MotionMode::Full));

        pool.set_target_with("snap_key", 100.0, 0.0, SpringConfig::SMOOTH);
        assert!(pool.is_active());
        pool.snap("snap_key", 100.0);
        assert!(!pool.is_active());
        assert!(!pool.tick_with_mode(0.016, MotionMode::Full));
        crate::theme::set_active_theme_overrides(prev);
    }

    #[test]
    fn rect_spring_converges_cleanly_in_full_and_snaps_in_off_and_reduced() {
        let from = egui::Rect::from_min_size(egui::pos2(540.0, 60.0), egui::vec2(680.0, 720.0));
        let to = egui::Rect::from_min_size(egui::pos2(920.0, 96.0), egui::vec2(340.0, 640.0));

        // 1. Full 模式：平滑收敛且最终误差 < 0.25px
        let mut rs = RectSpring::from_rect(from, SpringConfig::HERO_MORPH);
        rs.set_target(to, SpringConfig::HERO_MORPH, MotionMode::Full);
        let mut settled_frames = None;
        for f in 0..180 {
            let active = rs.step(1.0 / 60.0, MotionMode::Full);
            if !active {
                settled_frames = Some(f);
                break;
            }
        }
        assert!(settled_frames.is_some(), "RectSpring must settle cleanly");
        let fin = rs.current_rect();
        assert!((fin.min.x - to.min.x).abs() <= RECT_SPRING_EPSILON_POS);
        assert!((fin.min.y - to.min.y).abs() <= RECT_SPRING_EPSILON_POS);
        assert!((fin.width() - to.width()).abs() <= RECT_SPRING_EPSILON_POS);
        assert!((fin.height() - to.height()).abs() <= RECT_SPRING_EPSILON_POS);
        assert!((rs.progress(from, to) - 1.0).abs() < 1e-3);

        // 2. MotionMode::Off & Reduced：零帧瞬切且 step 返回 false（零唤醒）
        for mode in [MotionMode::Off, MotionMode::Reduced] {
            let mut rs2 = RectSpring::from_rect(from, SpringConfig::HERO_MORPH);
            rs2.set_target(to, SpringConfig::HERO_MORPH, mode);
            assert!(!rs2.step(1.0 / 60.0, mode));
            assert_eq!(rs2.current_rect(), to);
        }
    }

    #[test]
    fn motion_mode_off_and_reduced_respect_channels_with_zero_wakeup() {
        let mut pool = SpringPool::new();
        pool.springs.insert(
            "geo".into(),
            SpringState::new_with_channel(
                0.0,
                100.0,
                SpringConfig::DRAWER_SLIDE,
                MotionChannel::SpatialGeometry,
            ),
        );
        pool.refresh_active_key("geo");
        pool.springs.insert(
            "alpha".into(),
            SpringState::new_with_channel(
                0.0,
                1.0,
                SpringConfig::THEME_CROSSFADE,
                MotionChannel::OpacityOrColor,
            ),
        );
        pool.refresh_active_key("alpha");

        // Reduced 模式：geo 立即 snap 到 100.0，alpha 走 90ms 渐进
        assert!(pool.tick_with_mode(0.016, MotionMode::Reduced));
        assert_eq!(pool.get("geo"), Some(100.0));
        let a1 = pool.get("alpha").unwrap();
        assert!(a1 > 0.1 && a1 < 1.0, "reduced alpha should fade: a1={a1}");
        for _ in 0..8 {
            pool.tick_with_mode(0.016, MotionMode::Reduced);
        }
        assert_eq!(pool.get("alpha"), Some(1.0));
        assert!(!pool.tick_with_mode(0.016, MotionMode::Reduced));

        // Off 模式：全部 0ms 瞬切且返回 false
        pool.springs.insert(
            "alpha2".into(),
            SpringState::new_with_channel(
                0.0,
                1.0,
                SpringConfig::MODAL_POP,
                MotionChannel::OpacityOrColor,
            ),
        );
        pool.refresh_active_key("alpha2");
        assert!(!pool.tick_with_mode(0.016, MotionMode::Off));
        assert_eq!(pool.get("alpha2"), Some(1.0));
        assert!(!pool.is_active());
    }

    #[test]
    fn headless_egui_animate_bool_in_motion_off_requests_zero_repaint() {
        let _guard = crate::theme::TEST_GLOBAL_THEME_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let prev = crate::theme::active_theme_overrides();
        let mut off_ov = prev.clone();
        off_ov.motion_mode = MotionMode::Off;
        crate::theme::set_active_theme_overrides(off_ov);

        let ctx = egui::Context::default();
        let id = egui::Id::new("test_motion_off_zero_repaint");
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::pos2(0.0, 0.0),
                egui::vec2(640.0, 480.0),
            )),
            ..Default::default()
        };
        let mut val_frame1 = -1.0_f32;
        let out1 = ctx.run(raw.clone(), |ctx| {
            val_frame1 = animate_bool(ctx, id, true, 0.20);
        });
        assert_eq!(val_frame1, 1.0);

        let mut val_frame2 = -1.0_f32;
        let out2 = ctx.run(raw, |ctx| {
            val_frame2 = animate_bool(ctx, id, false, 0.20);
        });
        assert_eq!(val_frame2, 0.0);
        // 第 2 帧在 MotionMode::Off 下不得安排连续重绘
        let delay2 = out2
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map(|v| v.repaint_delay)
            .unwrap_or(std::time::Duration::MAX);
        assert_eq!(
            delay2,
            std::time::Duration::MAX,
            "MotionMode::Off must not schedule continuous repaints (out1={:?}, out2={:?})",
            out1.viewport_output
                .get(&egui::ViewportId::ROOT)
                .map(|v| v.repaint_delay),
            delay2
        );

        crate::theme::set_active_theme_overrides(prev);
    }
}

#[cfg(test)]
mod v422_hover_spring_tests {
    use super::*;

    #[test]
    fn v422_hover_spring_settles_and_off_reduced_are_idle() {
        let mut spring = SpringState::new(1.0, 1.26, SpringConfig::MICRO_HOVER);
        let mut last = spring.value;
        let mut settled = false;
        for _ in 0..180 {
            let active = spring.step(1.0 / 60.0);
            assert!(spring.value + 0.001 >= last);
            last = spring.value;
            if !active {
                settled = true;
                break;
            }
        }
        assert!(settled);
        assert!(!spring.step(1.0 / 60.0));
        for mode in [MotionMode::Off, MotionMode::Reduced] {
            spring.set_target(1.0);
            assert!(!spring.step_with_mode(1.0 / 60.0, mode));
            assert_eq!(spring.value, 1.0);
        }
    }

    #[test]
    fn v43_endfield_instrument_snap_scanline_sweep_and_one_shot_converge_to_0hz_idle() {
        let _guard = crate::theme::TEST_GLOBAL_THEME_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let prev = crate::theme::active_theme_overrides();
        let mut full_ov = prev.clone();
        full_ov.motion_mode = MotionMode::Full;
        crate::theme::set_active_theme_overrides(full_ov);

        // 1. INSTRUMENT_SNAP (~95ms 临界零过冲，144Hz 步进稳定收敛)
        assert_eq!(SpringConfig::INSTRUMENT_SNAP.stiffness, 680.0);
        assert_eq!(SpringConfig::INSTRUMENT_SNAP.damping_ratio, 1.0);
        let mut snap_sp = SpringState::new(0.0, 1.0, SpringConfig::INSTRUMENT_SNAP);
        let mut snap_settled = None;
        for f in 0..144 {
            let active = snap_sp.step(1.0 / 144.0);
            assert!(
                snap_sp.value <= 1.0005,
                "INSTRUMENT_SNAP must be critically damped without overshoot: {}",
                snap_sp.value
            );
            if !active {
                snap_settled = Some(f);
                break;
            }
        }
        assert!(snap_settled.is_some(), "INSTRUMENT_SNAP must settle within 1s");
        assert!(!snap_sp.step(1.0 / 144.0));

        // 2. SCANLINE_SWEEP + trigger_one_shot_sweep 在有限时间收敛并移出活跃集合（静止 0Hz 守恒）
        assert_eq!(SpringConfig::SCANLINE_SWEEP.stiffness, 290.0);
        assert_eq!(SpringConfig::SCANLINE_SWEEP.damping_ratio, 0.96);
        let mut pool = SpringPool::new();
        trigger_one_shot_sweep(&mut pool, "hud_card_sweep");
        assert!(pool.is_active());
        assert_eq!(pool.active_count(), 1);
        let mut saw_mid = false;
        let mut settled_at = None;
        for f in 0..240 {
            let active = pool.tick_with_mode(1.0 / 144.0, MotionMode::Full);
            let p = one_shot_sweep_progress(&pool, "hud_card_sweep");
            if p > 0.05 && p < 0.95 {
                saw_mid = true;
            }
            if !active {
                settled_at = Some(f);
                break;
            }
        }
        assert!(saw_mid, "one-shot sweep should progress smoothly through 0..1");
        assert!(settled_at.is_some(), "one-shot sweep must settle cleanly");
        assert_eq!(pool.active_count(), 0);
        assert!(!pool.is_active());
        assert!(one_shot_sweep_progress(&pool, "hud_card_sweep") < 0.0);
        assert!(!pool.tick_with_mode(1.0 / 144.0, MotionMode::Full));

        // 3. MotionMode::Off 与低功耗极简模式：0 唤醒、0 活跃弹簧
        let mut off_ov = prev.clone();
        off_ov.motion_mode = MotionMode::Off;
        crate::theme::set_active_theme_overrides(off_ov);
        trigger_one_shot_sweep(&mut pool, "hud_card_sweep_off");
        assert_eq!(pool.active_count(), 0);
        assert!(!pool.is_active());
        assert!(one_shot_sweep_progress(&pool, "hud_card_sweep_off") < 0.0);

        crate::theme::set_active_theme_overrides(prev);
    }

    #[test]
    fn v451_cubic_ion_ease_and_oneshot_progress_cap_and_zero_hz_idle() {
        // 1. cubic_ion_ease 端点与单调性
        assert_eq!(cubic_ion_ease(-1.0), 0.0);
        assert_eq!(cubic_ion_ease(0.0), 0.0);
        assert_eq!(cubic_ion_ease(1.0), 1.0);
        assert_eq!(cubic_ion_ease(2.0), 1.0);
        assert_eq!(cubic_ion_ease(f32::NAN), 0.0);
        let mut prev_y = 0.0_f32;
        for step in 1..=20 {
            let x = step as f32 / 20.0;
            let y = cubic_ion_ease(x);
            assert!(
                y >= prev_y - 1e-5 && y <= 1.0,
                "cubic_ion_ease must be monotonic: x={x}, prev={prev_y}, y={y}"
            );
            prev_y = y;
        }
        // cubic-bezier(0.2, 0.75, 0.2, 1.0) 前段快出（t=0.5 时明显 > 0.75）
        assert!(cubic_ion_ease(0.5) > 0.75);

        // 2. oneshot_progress：720ms 场景受 580ms 硬帽限制，完成后进入 0Hz 零重绘
        let ctx = egui::Context::default();
        let id = egui::Id::new("v451_oneshot_test");
        let make_raw = |time_s: f64| egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::pos2(0.0, 0.0),
                egui::vec2(640.0, 480.0),
            )),
            time: Some(time_s),
            ..Default::default()
        };

        // egui 0.31 新建 Context 前两帧默认会请求一次初始化重绘，先预热两空帧
        let _ = ctx.run(make_raw(0.0), |_| {});
        let _ = ctx.run(make_raw(0.01), |_| {});

        // trigger_seq=0 静息直接 1.0 且零重绘
        let mut v0 = 0.0_f32;
        let out0 = ctx.run(make_raw(0.02), |ctx| {
            v0 = oneshot_progress_with_mode(ctx, id, 0, ION_RECALL_SEC, MotionMode::Full);
        });
        assert_eq!(v0, 1.0);
        assert_eq!(
            out0.viewport_output
                .get(&egui::ViewportId::ROOT)
                .map(|v| v.repaint_delay)
                .unwrap_or(std::time::Duration::MAX),
            std::time::Duration::MAX
        );

        // 触发 720ms（硬帽 580ms）：每帧推进 50ms，<= 15 帧必落稳至 1.0 并停止请求重绘
        let mut mid_seen = false;
        let mut settled = false;
        for step in 1..=16 {
            let mut val = 0.0_f32;
            let out = ctx.run(make_raw(step as f64 * 0.05), |ctx| {
                val = oneshot_progress_with_mode(ctx, id, 1, ION_SCENE_SEC, MotionMode::Full);
            });
            if val > 0.05 && val < 0.99 {
                mid_seen = true;
            }
            if (val - 1.0).abs() < 1e-6
                && out
                    .viewport_output
                    .get(&egui::ViewportId::ROOT)
                    .map(|v| v.repaint_delay)
                    .unwrap_or(std::time::Duration::MAX)
                    == std::time::Duration::MAX
            {
                settled = true;
                break;
            }
        }
        assert!(mid_seen, "oneshot_progress should ease through intermediate values");
        assert!(settled, "oneshot_progress must settle within 580ms cap and stop repainting");

        // Off 模式 0ms 瞬收零重绘
        let mut off_val = 0.0_f32;
        let out_off = ctx.run(make_raw(2.0), |ctx| {
            off_val = oneshot_progress_with_mode(ctx, id, 2, ION_COMMIT_SEC, MotionMode::Off);
        });
        assert_eq!(off_val, 1.0);
        assert_eq!(
            out_off
                .viewport_output
                .get(&egui::ViewportId::ROOT)
                .map(|v| v.repaint_delay)
                .unwrap_or(std::time::Duration::MAX),
            std::time::Duration::MAX
        );
    }

    #[test]
    fn v453_oneshot_ring_progress_runs_full_640ms_and_preempt_resets_to_0hz() {
        assert!((ION_FEEDBACK_SEC - 0.12).abs() < 1e-6);
        assert!((ION_TRANSITION_SEC - 0.28).abs() < 1e-6);
        assert!((ION_RECALL_SEC - 0.32).abs() < 1e-6);
        assert!((ION_COMMIT_SEC - 0.42).abs() < 1e-6);
        assert!((ION_SCENE_SEC - 0.72).abs() < 1e-6);
        assert!((ION_RING_SEC - 0.64).abs() < 1e-6);
        assert!((ION_CONCURRENT_CAP_SEC - 0.58).abs() < 1e-6);
        assert!((ION_ERROR_PREEMPT_SEC - 0.06).abs() < 1e-6);

        let ctx = egui::Context::default();
        let make_raw = |time_s: f64| egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::pos2(0.0, 0.0),
                egui::vec2(640.0, 480.0),
            )),
            time: Some(time_s),
            ..Default::default()
        };

        // 预热 egui 初始帧
        let _ = ctx.run(make_raw(0.0), |_| {});
        let _ = ctx.run(make_raw(0.01), |_| {});

        // 1. 对比测试：在 trigger(t=0.01) 后 t_elapsed = 0.60s（t=0.61，12 * 0.05s）时：
        //    - oneshot_progress(ION_SCENE_SEC) 已受 0.58s 硬帽封顶完成 (1.0)
        //    - oneshot_ring_progress(0.64s) 仍未完成 (< 1.0)，且在 0.65s 时落稳到 1.0 并停帧 (0Hz)
        let cap_id = egui::Id::new("v453_cap_check");
        let ring_id = egui::Id::new("v453_ring_check");
        let mut cap_at_600ms = 0.0_f32;
        let mut ring_at_600ms = 0.0_f32;
        let mut ring_repaint_at_600ms = std::time::Duration::MAX;
        for step in 0..=12 {
            let t = 0.01 + step as f64 * 0.05;
            let out = ctx.run(make_raw(t), |ctx| {
                cap_at_600ms =
                    oneshot_progress_with_mode(ctx, cap_id, 1, ION_SCENE_SEC, MotionMode::Full);
                ring_at_600ms = oneshot_ring_progress_with_mode(ctx, ring_id, 1, MotionMode::Full);
            });
            if step == 12 {
                ring_repaint_at_600ms = out
                    .viewport_output
                    .get(&egui::ViewportId::ROOT)
                    .map(|v| v.repaint_delay)
                    .unwrap_or(std::time::Duration::MAX);
            }
        }
        assert_eq!(
            cap_at_600ms, 1.0,
            "oneshot_progress must clamp Full mode at ION_CONCURRENT_CAP_SEC (0.58s)"
        );
        assert!(
            ring_at_600ms < 1.0 && ring_at_600ms > 0.8,
            "oneshot_ring_progress must NOT clamp at 0.58s (0.60s < 0.64s), got {ring_at_600ms}"
        );
        assert_ne!(
            ring_repaint_at_600ms,
            std::time::Duration::MAX,
            "ring at 0.60s should still schedule next frame until 0.64s"
        );

        // 再推进 0.05s -> 0.65s (>= 0.64s)，ring 必须落稳 1.0 并返回 0Hz 零重绘
        let mut ring_settled = 0.0_f32;
        let out_done = ctx.run(make_raw(0.66), |ctx| {
            ring_settled = oneshot_ring_progress_with_mode(ctx, ring_id, 1, MotionMode::Full);
        });
        assert_eq!(ring_settled, 1.0);
        assert_eq!(
            out_done
                .viewport_output
                .get(&egui::ViewportId::ROOT)
                .map(|v| v.repaint_delay)
                .unwrap_or(std::time::Duration::MAX),
            std::time::Duration::MAX,
            "oneshot_ring_progress must stop repainting (0Hz) once done == true"
        );

        // 2. Reduced 模式遵守 REDUCED_FADE_SEC (0.09s)：首帧 0.0 起步，+45ms 在途中，+100ms 收敛 0Hz
        let red_id = egui::Id::new("v453_ring_reduced");
        let mut red_start = -1.0_f32;
        let _ = ctx.run(make_raw(1.00), |ctx| {
            red_start = oneshot_ring_progress_with_mode(ctx, red_id, 1, MotionMode::Reduced);
        });
        assert_eq!(red_start, 0.0, "fresh monotonic trigger must start at 0.0");
        let mut red_mid = 0.0_f32;
        let _ = ctx.run(make_raw(1.045), |ctx| {
            red_mid = oneshot_ring_progress_with_mode(ctx, red_id, 1, MotionMode::Reduced);
        });
        assert!(red_mid > 0.0 && red_mid < 1.0, "red_mid={red_mid}");
        let mut red_done = 0.0_f32;
        let out_red = ctx.run(make_raw(1.10), |ctx| {
            red_done = oneshot_ring_progress_with_mode(ctx, red_id, 1, MotionMode::Reduced);
        });
        assert_eq!(red_done, 1.0);
        assert_eq!(
            out_red
                .viewport_output
                .get(&egui::ViewportId::ROOT)
                .map(|v| v.repaint_delay)
                .unwrap_or(std::time::Duration::MAX),
            std::time::Duration::MAX
        );

        // 3. Off 模式与 trigger_seq == 0 均为 0ms 瞬收零重绘
        let off_id = egui::Id::new("v453_ring_off");
        let mut off_val = 0.0_f32;
        let mut zero_val = 0.0_f32;
        let out_zero = ctx.run(make_raw(1.20), |ctx| {
            off_val = oneshot_ring_progress_with_mode(ctx, off_id, 3, MotionMode::Off);
            zero_val = oneshot_ring_progress_with_mode(ctx, off_id, 0, MotionMode::Full);
        });
        assert_eq!(off_val, 1.0);
        assert_eq!(zero_val, 1.0);
        assert_eq!(
            out_zero
                .viewport_output
                .get(&egui::ViewportId::ROOT)
                .map(|v| v.repaint_delay)
                .unwrap_or(std::time::Duration::MAX),
            std::time::Duration::MAX
        );

        // 4. oneshot_reset_instant 立即抢占瞬收至 1.0 且停止后续重绘（锁定全局 MotionMode::Full 以免受并行单测干扰）
        let _guard = crate::theme::TEST_GLOBAL_THEME_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let prev = crate::theme::active_theme_overrides();
        let mut full_ov = prev.clone();
        full_ov.motion_mode = MotionMode::Full;
        crate::theme::set_active_theme_overrides(full_ov);

        let preempt_id = egui::Id::new("v453_preempt");
        let mut started = 0.0_f32;
        let _ = ctx.run(make_raw(2.00), |ctx| {
            started = oneshot_ring_progress(ctx, preempt_id, 7);
        });
        assert!(started < 1.0, "started={started}");
        oneshot_reset_instant(&ctx, preempt_id, 7);
        let mut after_reset = 0.0_f32;
        let out_reset = ctx.run(make_raw(2.02), |ctx| {
            after_reset = oneshot_ring_progress_with_mode(ctx, preempt_id, 7, MotionMode::Full);
        });
        assert_eq!(after_reset, 1.0);
        assert_eq!(
            out_reset
                .viewport_output
                .get(&egui::ViewportId::ROOT)
                .map(|v| v.repaint_delay)
                .unwrap_or(std::time::Duration::MAX),
            std::time::Duration::MAX
        );
        crate::theme::set_active_theme_overrides(prev);
    }

    #[test]
    fn v462_monotonic_instant_progress_stall_parity_and_interruptible_reversal() {
        use std::time::Duration;

        // 1. Pure Instant-driven oneshot: simulated frame stalls jump straight to exact progress
        //    (zero 50ms dt clamping slow-motion), 580ms cap honored, 640ms ring runs full length.
        let t0 = Instant::now();
        let (p0, a0) = oneshot_progress_at(t0, t0, ION_COMMIT_SEC, MotionMode::Full, true);
        assert_eq!(p0, 0.0);
        assert!(a0);

        let (p_stall, a_stall) = oneshot_progress_at(
            t0,
            t0 + Duration::from_millis(210),
            ION_COMMIT_SEC,
            MotionMode::Full,
            true,
        );
        assert!(a_stall);
        assert!(
            (p_stall - cubic_ion_ease(0.5)).abs() < 1e-4,
            "stalled 210ms jump on 420ms commit must match exact eased(0.5), got {p_stall}"
        );

        let (p_cap, a_cap) = oneshot_progress_at(
            t0,
            t0 + Duration::from_millis(580),
            ION_SCENE_SEC,
            MotionMode::Full,
            true,
        );
        assert_eq!(p_cap, 1.0);
        assert!(!a_cap);

        let (r_mid, r_active) =
            oneshot_ring_progress_at(t0, t0 + Duration::from_millis(600), MotionMode::Full);
        assert!(r_mid < 1.0 && r_active);
        let (r_done, r_active_end) =
            oneshot_ring_progress_at(t0, t0 + Duration::from_millis(640), MotionMode::Full);
        assert_eq!(r_done, 1.0);
        assert!(!r_active_end);

        // Off mode = 0ms instant dismiss
        let (off_p, off_a) = oneshot_progress_at(t0, t0, ION_SCENE_SEC, MotionMode::Off, true);
        assert_eq!(off_p, 1.0);
        assert!(!off_a);

        // 2. Closed-form SpringState stall parity: one 200ms stalled step == 12x 16.667ms steps
        let mut stalled = SpringState::new(0.0, 1.0, SpringConfig::DRAWER_SLIDE);
        let mut smooth = stalled;
        stalled.step(0.20);
        for _ in 0..12 {
            smooth.step(0.20 / 12.0);
        }
        assert!(
            (stalled.value - smooth.value).abs() < 1e-4,
            "stalled 200ms spring must not slow-motion: stalled={} smooth={}",
            stalled.value,
            smooth.value
        );

        // 3. Interruptible mid-flight reversal preserves position & velocity without snapping
        let mut rev = SpringState::new(0.0, 1.0, SpringConfig::SNAPPY_TAB);
        assert!(rev.step(0.06));
        let pos_before = rev.value;
        let vel_before = rev.velocity;
        assert!(pos_before > 0.1 && pos_before < 0.9);
        assert!(vel_before > 0.0);

        rev.set_target(0.0);
        assert_eq!(rev.value, pos_before, "reversal must not snap position");
        assert_eq!(rev.velocity, vel_before, "reversal must preserve momentum");
        assert!(rev.is_active());

        let mut settled = false;
        for _ in 0..180 {
            if !rev.step(1.0 / 60.0) {
                settled = true;
                break;
            }
        }
        assert!(settled, "reversed spring must converge to 0Hz idle");
        assert_eq!(rev.value, 0.0);
        assert_eq!(rev.velocity, 0.0);
        assert!(!rev.step(1.0 / 60.0));
    }
}
