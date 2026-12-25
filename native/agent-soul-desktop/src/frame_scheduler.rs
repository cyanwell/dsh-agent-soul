use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

static MAIN_WINDOW_HIDDEN: AtomicBool = AtomicBool::new(false);
static MAIN_WINDOW_HWND: AtomicUsize = AtomicUsize::new(0);

/// Records whether the main native window is hidden to the system tray.
pub fn set_main_window_hidden(hidden: bool) {
    MAIN_WINDOW_HIDDEN.store(hidden, Ordering::Release);
}

/// Registers the Win32 HWND of the main native window so background threads
/// can verify `IsWindowVisible` even when hidden externally via `SW_HIDE`.
pub fn set_main_window_hwnd(hwnd: usize) {
    MAIN_WINDOW_HWND.store(hwnd, Ordering::Release);
}

/// Returns the cached main window HWND, if registered.
pub fn main_window_hwnd() -> usize {
    MAIN_WINDOW_HWND.load(Ordering::Acquire)
}

/// Returns `true` when the main window is explicitly marked hidden OR Win32
/// reports `IsWindowVisible(hwnd) == 0`.
pub fn is_main_window_hidden() -> bool {
    if MAIN_WINDOW_HIDDEN.load(Ordering::Acquire) {
        return true;
    }
    #[cfg(windows)]
    {
        let raw = MAIN_WINDOW_HWND.load(Ordering::Acquire);
        if raw != 0 {
            // Safety: HWND is queried read-only via Win32 IsWindowVisible.
            let visible = unsafe {
                windows_sys::Win32::UI::WindowsAndMessaging::IsWindowVisible(
                    raw as windows_sys::Win32::Foundation::HWND,
                ) != 0
            };
            if !visible {
                return true;
            }
        }
    }
    false
}

/// Shared visibility gate for `ctx.request_repaint()`.
/// Returns `true` when the repaint was dispatched, or `false` when suppressed
/// because the main window is hidden.
pub fn request_repaint_if_visible(ctx: &egui::Context) -> bool {
    if is_main_window_hidden() {
        return false;
    }
    ctx.request_repaint();
    true
}

/// Shared visibility gate for `ctx.request_repaint_after(delay)`.
/// Returns `true` when the repaint was dispatched, or `false` when suppressed
/// because the main window is hidden.
pub fn request_repaint_after_if_visible(ctx: &egui::Context, delay: Duration) -> bool {
    if is_main_window_hidden() {
        return false;
    }
    ctx.request_repaint_after(delay);
    true
}

/// 高刷交互节拍：144 Hz（拖拽、弹簧动画等对跟手度敏感的交互）
pub const TARGET_FRAME_PERIOD: Duration = Duration::from_micros(6944);
/// 144 Hz 单帧预算上限（纳秒）：6.944 ms
#[allow(dead_code)]
pub const TARGET_FRAME_BUDGET_NS: u64 = 6_944_000;
/// 144 Hz 单帧预算上限（毫秒）
#[allow(dead_code)]
pub const TARGET_FRAME_BUDGET_MS: f64 = 6.944;
/// 连续静态 0 Hz 零唤醒验收窗口：10 秒
#[allow(dead_code)]
pub const IDLE_ZERO_WAKEUP_WINDOW: Duration = Duration::from_secs(10);
/// 中刷流畅节拍：60 Hz（SSE 流式打字、Live2D 口型/微动、主题淡入淡出、浮窗桌宠、星图交互）
pub const MEDIUM_FRAME_PERIOD: Duration = Duration::from_micros(16_667);
/// 低功耗待机节拍：30 Hz（动态壁纸环境呼吸、背景粒子、星图慢速自转等柔和动画）
pub const AMBIENT_FRAME_PERIOD: Duration = Duration::from_micros(33_333);

pub const MAIN_VIEWPORT_KEY: u64 = 0;
pub const FLOATING_VIEWPORT_KEY: u64 = 1;

const HIGH_CADENCE_MASK: u32 = ActivityReason::PointerDrag.bit() | ActivityReason::Spring.bit();
const MEDIUM_CADENCE_MASK: u32 = ActivityReason::SseStream.bit()
    | ActivityReason::Live2d.bit()
    | ActivityReason::StarMap.bit()
    | ActivityReason::ThemeTransition.bit()
    | ActivityReason::FloatingCompanion.bit();

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameCadenceTier {
    /// 无任何活跃动画与未到期截止时间：严格 0 Hz 零唤醒
    Idle,
    /// 待机柔和动画档：30 Hz (`AMBIENT_FRAME_PERIOD`)
    Ambient30Hz,
    /// 常规动效/流式交互档：60 Hz (`MEDIUM_FRAME_PERIOD`)
    Medium60Hz,
    /// 高刷跟手交互档：144 Hz (`TARGET_FRAME_PERIOD`)
    High144Hz,
}

impl FrameCadenceTier {
    #[allow(dead_code)]
    pub const fn period(self) -> Option<Duration> {
        match self {
            Self::Idle => None,
            Self::Ambient30Hz => Some(AMBIENT_FRAME_PERIOD),
            Self::Medium60Hz => Some(MEDIUM_FRAME_PERIOD),
            Self::High144Hz => Some(TARGET_FRAME_PERIOD),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ActivityReason {
    PointerDrag = 0,
    Spring = 1,
    SseStream = 2,
    Live2d = 3,
    StarMap = 4,
    AutoRotate = 5,
    ThemeTransition = 6,
    FloatingCompanion = 7,
    Wallpaper = 8,
}

impl ActivityReason {
    const fn bit(self) -> u32 {
        1 << self as u8
    }

    #[allow(dead_code)]
    pub const fn tier(self) -> FrameCadenceTier {
        match self {
            Self::PointerDrag | Self::Spring => FrameCadenceTier::High144Hz,
            Self::SseStream
            | Self::Live2d
            | Self::StarMap
            | Self::ThemeTransition
            | Self::FloatingCompanion => FrameCadenceTier::Medium60Hz,
            Self::AutoRotate | Self::Wallpaper => FrameCadenceTier::Ambient30Hz,
        }
    }

    #[allow(dead_code)]
    pub const fn frame_period(self) -> Duration {
        match self.tier() {
            FrameCadenceTier::High144Hz => TARGET_FRAME_PERIOD,
            FrameCadenceTier::Medium60Hz => MEDIUM_FRAME_PERIOD,
            FrameCadenceTier::Ambient30Hz | FrameCadenceTier::Idle => AMBIENT_FRAME_PERIOD,
        }
    }
}

const fn tier_for_bits(active_reasons: u32) -> FrameCadenceTier {
    if active_reasons == 0 {
        FrameCadenceTier::Idle
    } else if (active_reasons & HIGH_CADENCE_MASK) != 0 {
        FrameCadenceTier::High144Hz
    } else if (active_reasons & MEDIUM_CADENCE_MASK) != 0 {
        FrameCadenceTier::Medium60Hz
    } else {
        FrameCadenceTier::Ambient30Hz
    }
}

#[derive(Debug, Default, Clone, Copy)]
struct ViewportSchedule {
    active_reasons: u32,
    last_frame: Option<Instant>,
    deadline: Option<Instant>,
    idle_since: Option<Instant>,
    idle_wakeup_violations: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub struct IdleZeroWakeupAudit {
    pub ok: bool,
    pub settled_to_idle: bool,
    pub window_secs: u64,
    pub idle_wakeup_violations: u64,
    pub floating_idle_ok: bool,
}

/// Per-viewport on-demand cadence with tiered refresh rates (144Hz / 60Hz / 30Hz / 0Hz).
/// An idle viewport has no scheduled wakeup.
#[derive(Debug, Default, Clone)]
pub struct FrameScheduler {
    viewports: HashMap<u64, ViewportSchedule>,
}

impl FrameScheduler {
    pub fn set_active(&mut self, viewport: u64, reason: ActivityReason, active: bool) {
        let state = self.viewports.entry(viewport).or_default();
        if active {
            state.active_reasons |= reason.bit();
            state.idle_since = None;
        } else {
            state.active_reasons &= !reason.bit();
        }
    }

    pub fn set_deadline(&mut self, viewport: u64, deadline: Option<Instant>) {
        let state = self.viewports.entry(viewport).or_default();
        state.deadline = deadline;
        if deadline.is_some() {
            state.idle_since = None;
        }
    }

    #[allow(dead_code)]
    pub fn activity_bits(&self, viewport: u64) -> u32 {
        self.viewports
            .get(&viewport)
            .map_or(0, |state| state.active_reasons)
    }

    #[allow(dead_code)]
    pub fn cadence_tier(&self, viewport: u64) -> FrameCadenceTier {
        tier_for_bits(self.activity_bits(viewport))
    }

    #[allow(dead_code)]
    pub fn target_period(&self, viewport: u64) -> Option<Duration> {
        self.cadence_tier(viewport).period()
    }

    /// Records a rendered frame and returns its next bounded repaint delay.
    pub fn on_frame(&mut self, viewport: u64, now: Instant) -> Option<Duration> {
        let state = self.viewports.entry(viewport).or_default();
        let elapsed = state.last_frame.map(|last| now.saturating_duration_since(last));
        state.last_frame = Some(now);

        let active_delay = tier_for_bits(state.active_reasons).period().map(|period| {
            elapsed
                .map(|spent| period.saturating_sub(spent))
                .unwrap_or(period)
        });
        let deadline_delay = state.deadline.map(|deadline| deadline.saturating_duration_since(now));
        if deadline_delay.is_some_and(|delay| delay.is_zero()) {
            state.deadline = None;
        }
        let deadline_delay = deadline_delay.filter(|delay| !delay.is_zero());
        let next_delay = match (active_delay, deadline_delay) {
            (Some(active), Some(deadline)) => Some(active.min(deadline)),
            (Some(active), None) => Some(active),
            (None, Some(deadline)) => Some(deadline),
            (None, None) => None,
        };
        if next_delay.is_some() {
            state.idle_since = None;
        } else if state.idle_since.is_none() {
            state.idle_since = Some(now);
        }
        next_delay
    }

    pub fn has_activity_or_deadline(&self, viewport: u64, now: Instant) -> bool {
        self.viewports.get(&viewport).is_some_and(|state| {
            state.active_reasons != 0 || state.deadline.is_some_and(|deadline| deadline > now)
        })
    }

    #[allow(dead_code)]
    pub fn record_idle_static_repaint(&mut self, viewport: u64) {
        let state = self.viewports.entry(viewport).or_default();
        state.idle_wakeup_violations = state.idle_wakeup_violations.saturating_add(1);
    }

    #[allow(dead_code)]
    pub fn idle_wakeup_violations(&self, viewport: u64) -> u64 {
        self.viewports
            .get(&viewport)
            .map_or(0, |state| state.idle_wakeup_violations)
    }

    #[allow(dead_code)]
    pub fn idle_duration(&self, viewport: u64, now: Instant) -> Duration {
        self.viewports
            .get(&viewport)
            .and_then(|state| state.idle_since)
            .map_or(Duration::ZERO, |since| now.saturating_duration_since(since))
    }

    /// 连续 10 秒严格 0 Hz 零无效唤醒判定：
    /// 视口无活跃原因、无未到期截止时间、已进入静息至少 `IDLE_ZERO_WAKEUP_WINDOW (10s)`，且静息期间零多余重绘。
    #[allow(dead_code)]
    pub fn idle_10s_zero_wakeups(&self, viewport: u64, now: Instant) -> bool {
        !self.has_activity_or_deadline(viewport, now)
            && self.cadence_tier(viewport) == FrameCadenceTier::Idle
            && self.target_period(viewport).is_none()
            && self.idle_duration(viewport, now) >= IDLE_ZERO_WAKEUP_WINDOW
            && self.idle_wakeup_violations(viewport) == 0
    }
}

/// 无头自检：验证 `FrameScheduler` 从 144Hz -> 60Hz -> 30Hz 收敛到连续 10 秒 0Hz 零唤醒。
#[allow(dead_code)]
pub fn run_idle_10s_zero_wakeups_audit() -> IdleZeroWakeupAudit {
    let t0 = Instant::now();
    let mut scheduler = FrameScheduler::default();

    scheduler.set_active(MAIN_VIEWPORT_KEY, ActivityReason::PointerDrag, true);
    scheduler.set_active(MAIN_VIEWPORT_KEY, ActivityReason::Spring, true);
    let high_delay = scheduler.on_frame(MAIN_VIEWPORT_KEY, t0);
    let high_ok = high_delay == Some(TARGET_FRAME_PERIOD)
        && scheduler.cadence_tier(MAIN_VIEWPORT_KEY) == FrameCadenceTier::High144Hz;

    scheduler.set_active(MAIN_VIEWPORT_KEY, ActivityReason::PointerDrag, false);
    scheduler.set_active(MAIN_VIEWPORT_KEY, ActivityReason::Spring, false);
    scheduler.set_active(MAIN_VIEWPORT_KEY, ActivityReason::SseStream, true);
    let med_ok = scheduler.cadence_tier(MAIN_VIEWPORT_KEY) == FrameCadenceTier::Medium60Hz
        && scheduler.target_period(MAIN_VIEWPORT_KEY) == Some(MEDIUM_FRAME_PERIOD);

    scheduler.set_active(MAIN_VIEWPORT_KEY, ActivityReason::SseStream, false);
    scheduler.set_active(MAIN_VIEWPORT_KEY, ActivityReason::Wallpaper, true);
    let amb_ok = scheduler.cadence_tier(MAIN_VIEWPORT_KEY) == FrameCadenceTier::Ambient30Hz
        && scheduler.target_period(MAIN_VIEWPORT_KEY) == Some(AMBIENT_FRAME_PERIOD);

    scheduler.set_active(MAIN_VIEWPORT_KEY, ActivityReason::Wallpaper, false);
    let settle_time = t0 + Duration::from_millis(50);
    let settled_delay = scheduler.on_frame(MAIN_VIEWPORT_KEY, settle_time);
    let settled_to_idle = settled_delay.is_none()
        && scheduler.cadence_tier(MAIN_VIEWPORT_KEY) == FrameCadenceTier::Idle
        && !scheduler.has_activity_or_deadline(MAIN_VIEWPORT_KEY, settle_time);

    // 模拟 10 秒连续静态观察：任意时刻调度查询均不得恢复唤醒，且不触发 10s 阈值前误报
    let before_10s = !scheduler.idle_10s_zero_wakeups(
        MAIN_VIEWPORT_KEY,
        settle_time + Duration::from_secs(9),
    );
    let at_10s = scheduler.idle_10s_zero_wakeups(
        MAIN_VIEWPORT_KEY,
        settle_time + IDLE_ZERO_WAKEUP_WINDOW,
    );
    let still_none_at_10s = scheduler
        .on_frame(MAIN_VIEWPORT_KEY, settle_time + IDLE_ZERO_WAKEUP_WINDOW)
        .is_none();

    // 独立验证副视口（浮窗桌宠）在有限截止时间到期后亦严格回归 0Hz
    scheduler.set_deadline(
        FLOATING_VIEWPORT_KEY,
        Some(settle_time + Duration::from_millis(120)),
    );
    let floating_active = scheduler
        .on_frame(FLOATING_VIEWPORT_KEY, settle_time)
        .is_some();
    let floating_settled = scheduler
        .on_frame(
            FLOATING_VIEWPORT_KEY,
            settle_time + Duration::from_millis(150),
        )
        .is_none()
        && scheduler.idle_10s_zero_wakeups(
            FLOATING_VIEWPORT_KEY,
            settle_time + Duration::from_millis(150) + IDLE_ZERO_WAKEUP_WINDOW,
        );

    let ok = high_ok
        && med_ok
        && amb_ok
        && settled_to_idle
        && before_10s
        && at_10s
        && still_none_at_10s
        && floating_active
        && floating_settled;

    IdleZeroWakeupAudit {
        ok,
        settled_to_idle,
        window_secs: IDLE_ZERO_WAKEUP_WINDOW.as_secs(),
        idle_wakeup_violations: scheduler.idle_wakeup_violations(MAIN_VIEWPORT_KEY),
        floating_idle_ok: floating_active && floating_settled,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn active_viewports_target_144_hz_and_static_viewports_sleep() {
        let start = Instant::now();
        let mut scheduler = FrameScheduler::default();
        scheduler.set_active(MAIN_VIEWPORT_KEY, ActivityReason::Spring, true);
        assert_eq!(scheduler.on_frame(MAIN_VIEWPORT_KEY, start), Some(TARGET_FRAME_PERIOD));
        assert_eq!(
            scheduler.on_frame(MAIN_VIEWPORT_KEY, start + Duration::from_millis(2)),
            Some(Duration::from_micros(4944))
        );
        scheduler.set_active(MAIN_VIEWPORT_KEY, ActivityReason::Spring, false);
        assert_eq!(scheduler.on_frame(MAIN_VIEWPORT_KEY, start + Duration::from_millis(3)), None);
    }

    #[test]
    fn tiered_cadence_scales_between_ambient_medium_high_and_zero_hz() {
        let start = Instant::now();
        let mut scheduler = FrameScheduler::default();

        // 仅待机壁纸/自转 -> 30 Hz (AMBIENT_FRAME_PERIOD)
        scheduler.set_active(MAIN_VIEWPORT_KEY, ActivityReason::Wallpaper, true);
        assert_eq!(scheduler.cadence_tier(MAIN_VIEWPORT_KEY), FrameCadenceTier::Ambient30Hz);
        assert_eq!(scheduler.target_period(MAIN_VIEWPORT_KEY), Some(AMBIENT_FRAME_PERIOD));
        assert_eq!(scheduler.on_frame(MAIN_VIEWPORT_KEY, start), Some(AMBIENT_FRAME_PERIOD));

        // 叠加 Live2D / SSE -> 自动升档至 60 Hz (MEDIUM_FRAME_PERIOD)
        scheduler.set_active(MAIN_VIEWPORT_KEY, ActivityReason::Live2d, true);
        assert_eq!(scheduler.cadence_tier(MAIN_VIEWPORT_KEY), FrameCadenceTier::Medium60Hz);
        assert_eq!(
            scheduler.on_frame(MAIN_VIEWPORT_KEY, start + Duration::from_millis(5)),
            Some(Duration::from_micros(11_667))
        );

        // 叠加拖拽 -> 瞬时拉满 144 Hz (TARGET_FRAME_PERIOD)
        scheduler.set_active(MAIN_VIEWPORT_KEY, ActivityReason::PointerDrag, true);
        assert_eq!(scheduler.cadence_tier(MAIN_VIEWPORT_KEY), FrameCadenceTier::High144Hz);
        assert_eq!(
            scheduler.on_frame(MAIN_VIEWPORT_KEY, start + Duration::from_millis(7)),
            Some(Duration::from_micros(4944))
        );

        // 全部停用 -> 严格 0 Hz 零唤醒
        scheduler.set_active(MAIN_VIEWPORT_KEY, ActivityReason::PointerDrag, false);
        scheduler.set_active(MAIN_VIEWPORT_KEY, ActivityReason::Live2d, false);
        scheduler.set_active(MAIN_VIEWPORT_KEY, ActivityReason::Wallpaper, false);
        assert_eq!(scheduler.cadence_tier(MAIN_VIEWPORT_KEY), FrameCadenceTier::Idle);
        assert_eq!(scheduler.target_period(MAIN_VIEWPORT_KEY), None);
        assert_eq!(scheduler.on_frame(MAIN_VIEWPORT_KEY, start + Duration::from_millis(10)), None);
    }

    #[test]
    fn finite_deadline_wakes_only_its_own_viewport() {
        let start = Instant::now();
        let mut scheduler = FrameScheduler::default();
        scheduler.set_deadline(FLOATING_VIEWPORT_KEY, Some(start + Duration::from_millis(25)));
        assert_eq!(scheduler.on_frame(MAIN_VIEWPORT_KEY, start), None);
        assert_eq!(
            scheduler.on_frame(FLOATING_VIEWPORT_KEY, start),
            Some(Duration::from_millis(25))
        );
        assert_eq!(
            scheduler.on_frame(FLOATING_VIEWPORT_KEY, start + Duration::from_millis(30)),
            None
        );
    }

    #[test]
    fn idle_10s_zero_wakeups_audit_passes_and_rejects_spurious_static_repaints() {
        let audit = run_idle_10s_zero_wakeups_audit();
        assert!(audit.ok, "10s 0Hz audit must pass: {audit:?}");
        assert!(audit.settled_to_idle);
        assert_eq!(audit.window_secs, 10);
        assert_eq!(audit.idle_wakeup_violations, 0);
        assert!(audit.floating_idle_ok);

        let start = Instant::now();
        let mut scheduler = FrameScheduler::default();
        assert_eq!(scheduler.on_frame(MAIN_VIEWPORT_KEY, start), None);
        assert!(!scheduler.idle_10s_zero_wakeups(
            MAIN_VIEWPORT_KEY,
            start + Duration::from_secs(9)
        ));
        assert!(scheduler.idle_10s_zero_wakeups(
            MAIN_VIEWPORT_KEY,
            start + IDLE_ZERO_WAKEUP_WINDOW
        ));

        // 注入静态无效重绘，必须被 10s 0Hz 门禁拦截
        scheduler.record_idle_static_repaint(MAIN_VIEWPORT_KEY);
        assert_eq!(scheduler.idle_wakeup_violations(MAIN_VIEWPORT_KEY), 1);
        assert!(!scheduler.idle_10s_zero_wakeups(
            MAIN_VIEWPORT_KEY,
            start + IDLE_ZERO_WAKEUP_WINDOW
        ));
    }
}
