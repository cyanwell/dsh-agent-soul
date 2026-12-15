use std::collections::HashMap;
use std::time::{Duration, Instant};

pub const TARGET_FRAME_PERIOD: Duration = Duration::from_micros(6944);
pub const MAIN_VIEWPORT_KEY: u64 = 0;
pub const FLOATING_VIEWPORT_KEY: u64 = 1;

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
}

#[derive(Debug, Default, Clone, Copy)]
struct ViewportSchedule {
    active_reasons: u32,
    last_frame: Option<Instant>,
    deadline: Option<Instant>,
}

/// Per-viewport on-demand cadence. An idle viewport has no scheduled wakeup.
#[derive(Debug, Default, Clone)]
pub struct FrameScheduler {
    viewports: HashMap<u64, ViewportSchedule>,
}

impl FrameScheduler {
    pub fn set_active(&mut self, viewport: u64, reason: ActivityReason, active: bool) {
        let state = self.viewports.entry(viewport).or_default();
        if active {
            state.active_reasons |= reason.bit();
        } else {
            state.active_reasons &= !reason.bit();
        }
    }

    pub fn set_deadline(&mut self, viewport: u64, deadline: Option<Instant>) {
        self.viewports.entry(viewport).or_default().deadline = deadline;
    }

    #[allow(dead_code)]
    pub fn activity_bits(&self, viewport: u64) -> u32 {
        self.viewports
            .get(&viewport)
            .map_or(0, |state| state.active_reasons)
    }

    /// Records a rendered frame and returns its next bounded repaint delay.
    pub fn on_frame(&mut self, viewport: u64, now: Instant) -> Option<Duration> {
        let state = self.viewports.entry(viewport).or_default();
        let elapsed = state.last_frame.map(|last| now.saturating_duration_since(last));
        state.last_frame = Some(now);

        let active_delay = (state.active_reasons != 0).then(|| {
            elapsed
                .map(|spent| TARGET_FRAME_PERIOD.saturating_sub(spent))
                .unwrap_or(TARGET_FRAME_PERIOD)
        });
        let deadline_delay = state.deadline.map(|deadline| deadline.saturating_duration_since(now));
        if deadline_delay.is_some_and(|delay| delay.is_zero()) {
            state.deadline = None;
        }
        let deadline_delay = deadline_delay.filter(|delay| !delay.is_zero());
        match (active_delay, deadline_delay) {
            (Some(active), Some(deadline)) => Some(active.min(deadline)),
            (Some(active), None) => Some(active),
            (None, Some(deadline)) => Some(deadline),
            (None, None) => None,
        }
    }

    pub fn has_activity_or_deadline(&self, viewport: u64, now: Instant) -> bool {
        self.viewports.get(&viewport).is_some_and(|state| {
            state.active_reasons != 0 || state.deadline.is_some_and(|deadline| deadline > now)
        })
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
    fn finite_deadline_wakes_only_its_own_viewport() {
        let start = Instant::now();
        let mut scheduler = FrameScheduler::default();
        scheduler.set_deadline(FLOATING_VIEWPORT_KEY, Some(start + Duration::from_millis(25)));
        assert_eq!(scheduler.on_frame(MAIN_VIEWPORT_KEY, start), None);
        assert_eq!(
            scheduler.on_frame(FLOATING_VIEWPORT_KEY, start),
            Some(Duration::from_millis(25))
        );
        assert_eq!(scheduler.on_frame(FLOATING_VIEWPORT_KEY, start + Duration::from_millis(30)), None);
    }
}
