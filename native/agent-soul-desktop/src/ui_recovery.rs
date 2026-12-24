//! Core 冷启动/断线自愈状态机与全局刷新协调模块。
//!
//! 职责：
//! - 冷启动/离线阶段切换为 1 秒快速探活，避免无谓傻等 5 秒；
//! - 离线 -> 在线边沿跳变时触发一次自动全页刷新并清空瞬态 `10061` 错误；
//! - 稳态在线后回归 5 秒常规后台轮询，零额外性能开销。

use std::time::Duration;

/// 离线 / Core 冷启动阶段的健康探活间隔（缩短首启等待）。
pub const COLD_START_POLL_INTERVAL: Duration = Duration::from_secs(1);

/// 稳态在线后的常规后台轮询间隔。
pub const STEADY_ONLINE_POLL_INTERVAL: Duration = Duration::from_secs(5);

/// 在线态下判定为真正离线的连续健康探活失败阈值（防单次/两次瞬态抖动闪红）。
pub const OFFLINE_FAILURE_THRESHOLD: u8 = 3;
/// 连续超时且没有任务活动或其他 API 成功时，才将在线状态降为离线。
pub const BUSY_TIMEOUT_OFFLINE_THRESHOLD: u8 = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HealthProbeOutcome {
    Healthy,
    TimeoutBusy,
    Disconnected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoreLinkState {
    Online,
    BusyHighLatency,
    Offline,
}

/// 健康探活回执触发的状态跃迁事件。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HealthTransition {
    /// Core 从离线/启动态跃迁为在线：应立即清理瞬态 `10061` 错误并重刷当前页与会话列表。
    BecameOnline { cold_start: bool },
    /// Core 从在线跃迁为离线：后续轮询切入快速探活。
    BecameOffline,
    /// 保持在线稳态，无需额外全量重刷。
    StillOnline,
    /// 保持离线/启动等待态。
    StillOffline,
}

/// 跟踪 Core 在线状态跃迁，识别冷启动就绪与运行时断线重连边沿。
///
/// 在线态具备 `consecutive_failures` 滞回保护：
/// - 连续失败 `< 3` 次或当前正在接收活跃 SSE 流式对话回复时，绝不翻转 `BecameOffline`；
/// - 任意一次健康探针成功或收到活跃 SSE chunk 时立即归零 `consecutive_failures`。
#[derive(Debug, Clone)]
pub struct CoreRecoveryTracker {
    online: bool,
    ever_online: bool,
    consecutive_failures: u8,
    auto_refresh_count: u64,
    consecutive_timeouts: u8,
    link_state: CoreLinkState,
}

impl CoreRecoveryTracker {
    /// `initial_online` 对应进程启动探测结果（接管已有 Core 为 `true`，后台冷拉起 Core 为 `false`）。
    pub fn new(initial_online: bool) -> Self {
        Self {
            online: initial_online,
            ever_online: initial_online,
            consecutive_failures: 0,
            auto_refresh_count: 0,
            consecutive_timeouts: 0,
            link_state: if initial_online {
                CoreLinkState::Online
            } else {
                CoreLinkState::Offline
            },
        }
    }

    /// 离线/冷启动阶段返回 1 秒快速探活间隔，在线稳态返回 5 秒常规轮询间隔。
    pub fn poll_interval(&self) -> Duration {
        if self.online {
            STEADY_ONLINE_POLL_INTERVAL
        } else {
            COLD_START_POLL_INTERVAL
        }
    }

    /// 收到活跃 SSE 流式对话 chunk 时调用：本机 Core 正在输出数据，立即归零连续失败计数。
    pub fn on_active_stream_activity(&mut self) {
        self.consecutive_failures = 0;
        self.consecutive_timeouts = 0;
        if self.online {
            self.link_state = CoreLinkState::Online;
        }
    }

    /// 任意非 health API 成功即证明 Core 可达，清除累计失败并恢复在线。
    pub fn on_any_api_success(&mut self) -> HealthTransition {
        self.consecutive_failures = 0;
        self.consecutive_timeouts = 0;
        let was_online = self.online;
        self.online = true;
        self.link_state = CoreLinkState::Online;
        if !was_online {
            let cold_start = !self.ever_online;
            self.ever_online = true;
            self.auto_refresh_count += 1;
            HealthTransition::BecameOnline { cold_start }
        } else {
            self.ever_online = true;
            HealthTransition::StillOnline
        }
    }

    pub fn link_state(&self) -> CoreLinkState {
        self.link_state
    }

    pub fn on_health_probe(
        &mut self,
        outcome: HealthProbeOutcome,
        streaming_active: bool,
        api_activity_active: bool,
    ) -> HealthTransition {
        if outcome == HealthProbeOutcome::Healthy {
            return self.on_any_api_success();
        }
        if !self.online {
            self.consecutive_failures = self.consecutive_failures.saturating_add(1);
            self.link_state = CoreLinkState::Offline;
            return HealthTransition::StillOffline;
        }
        match outcome {
            HealthProbeOutcome::Healthy => self.on_any_api_success(),
            HealthProbeOutcome::Disconnected => {
                self.consecutive_timeouts = 0;
                self.consecutive_failures = self.consecutive_failures.saturating_add(1);
                let threshold = if streaming_active || api_activity_active {
                    OFFLINE_FAILURE_THRESHOLD.saturating_mul(2)
                } else {
                    OFFLINE_FAILURE_THRESHOLD
                };
                if self.consecutive_failures >= threshold {
                    self.online = false;
                    self.link_state = CoreLinkState::Offline;
                    HealthTransition::BecameOffline
                } else {
                    self.link_state = if streaming_active || api_activity_active {
                        CoreLinkState::BusyHighLatency
                    } else {
                        CoreLinkState::Online
                    };
                    HealthTransition::StillOnline
                }
            }
            HealthProbeOutcome::TimeoutBusy => {
                self.consecutive_failures = 0;
                self.consecutive_timeouts = self.consecutive_timeouts.saturating_add(1);
                let limit = if streaming_active || api_activity_active {
                    BUSY_TIMEOUT_OFFLINE_THRESHOLD.saturating_mul(2)
                } else {
                    BUSY_TIMEOUT_OFFLINE_THRESHOLD
                };
                if self.consecutive_timeouts < limit {
                    self.link_state = CoreLinkState::BusyHighLatency;
                    HealthTransition::StillOnline
                } else {
                    self.online = false;
                    self.link_state = CoreLinkState::Offline;
                    HealthTransition::BecameOffline
                }
            }
        }
    }

    /// 主动触发平滑重启 Core 时调用：显式切入离线等待态以启用 1 秒快速探活。
    pub fn mark_restarting(&mut self) {
        self.online = false;
        self.consecutive_failures = 0;
        self.consecutive_timeouts = 0;
        self.link_state = CoreLinkState::Offline;
    }

    /// 消费一次 `/api/health` 结果并判定是否需要触发状态跃迁（兼容无流式活动上下文的调用）。
    #[allow(dead_code)]
    pub fn on_health_result(&mut self, healthy: bool) -> HealthTransition {
        self.on_health_result_with_activity(healthy, false)
    }

    /// 消费一次 `/api/health` 结果，并结合当前是否正在接收活跃 SSE 流式回复进行滞回判定。
    pub fn on_health_result_with_activity(
        &mut self,
        healthy: bool,
        streaming_active: bool,
    ) -> HealthTransition {
        if healthy {
            self.consecutive_failures = 0;
            let prev = self.online;
            self.online = true;
            self.consecutive_timeouts = 0;
            self.link_state = CoreLinkState::Online;
            if !prev {
                let cold_start = !self.ever_online;
                self.ever_online = true;
                self.auto_refresh_count += 1;
                HealthTransition::BecameOnline { cold_start }
            } else {
                self.ever_online = true;
                HealthTransition::StillOnline
            }
        } else if !self.online {
            self.consecutive_failures = self.consecutive_failures.saturating_add(1);
            HealthTransition::StillOffline
        } else if streaming_active {
            // 活跃 SSE 流正在接收来自 Core 的实时回复，抑制瞬态探活抖动导致的闪红误报
            HealthTransition::StillOnline
        } else {
            self.consecutive_failures = self.consecutive_failures.saturating_add(1);
            if self.consecutive_failures >= OFFLINE_FAILURE_THRESHOLD {
                self.online = false;
                self.link_state = CoreLinkState::Offline;
                HealthTransition::BecameOffline
            } else {
                self.link_state = CoreLinkState::Online;
                HealthTransition::StillOnline
            }
        }
    }

    pub fn is_online(&self) -> bool {
        self.online
    }

    #[allow(dead_code)]
    pub fn consecutive_failures(&self) -> u8 {
        self.consecutive_failures
    }

    #[allow(dead_code)]
    pub fn auto_refresh_count(&self) -> u64 {
        self.auto_refresh_count
    }
}

/// 生成 Core 冷启动就绪或断线恢复时展示给用户的简洁提示文案。
pub fn reconnect_toast_text(cold_start: bool) -> &'static str {
    if cold_start {
        "Core 冷启动就绪，已自动刷新当前页面"
    } else {
        "Core 连接已恢复，已自动刷新当前页面"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cold_start_offline_to_online_triggers_auto_refresh_once() {
        let mut tracker = CoreRecoveryTracker::new(false);
        assert!(!tracker.is_online());
        assert_eq!(tracker.poll_interval(), COLD_START_POLL_INTERVAL);

        assert_eq!(
            tracker.on_health_result(false),
            HealthTransition::StillOffline
        );
        assert_eq!(tracker.poll_interval(), COLD_START_POLL_INTERVAL);
        assert_eq!(tracker.auto_refresh_count(), 0);

        assert_eq!(
            tracker.on_health_result(true),
            HealthTransition::BecameOnline { cold_start: true }
        );
        assert!(tracker.is_online());
        assert_eq!(tracker.consecutive_failures(), 0);
        assert_eq!(tracker.poll_interval(), STEADY_ONLINE_POLL_INTERVAL);
        assert_eq!(tracker.auto_refresh_count(), 1);
        assert_eq!(
            reconnect_toast_text(true),
            "Core 冷启动就绪，已自动刷新当前页面"
        );

        assert_eq!(
            tracker.on_health_result(true),
            HealthTransition::StillOnline
        );
        assert_eq!(tracker.auto_refresh_count(), 1);
    }

    #[test]
    fn single_and_double_jitter_do_not_drop_offline_and_success_resets_counter() {
        let mut tracker = CoreRecoveryTracker::new(true);
        assert!(tracker.is_online());

        // 第 1 次失败：不掉线、不切快速轮询
        assert_eq!(
            tracker.on_health_result(false),
            HealthTransition::StillOnline
        );
        assert!(tracker.is_online());
        assert_eq!(tracker.consecutive_failures(), 1);
        assert_eq!(tracker.poll_interval(), STEADY_ONLINE_POLL_INTERVAL);

        // 第 2 次连续失败：仍不掉线
        assert_eq!(
            tracker.on_health_result(false),
            HealthTransition::StillOnline
        );
        assert!(tracker.is_online());
        assert_eq!(tracker.consecutive_failures(), 2);
        assert_eq!(tracker.poll_interval(), STEADY_ONLINE_POLL_INTERVAL);

        // 随后一次探针成功：归零失败计数，且不触发虚假的 BecameOnline 全量页面重刷
        assert_eq!(
            tracker.on_health_result(true),
            HealthTransition::StillOnline
        );
        assert!(tracker.is_online());
        assert_eq!(tracker.consecutive_failures(), 0);
        assert_eq!(tracker.auto_refresh_count(), 0);
    }

    #[test]
    fn attached_online_requires_three_consecutive_failures_to_go_offline_and_recover() {
        let mut tracker = CoreRecoveryTracker::new(true);
        assert!(tracker.is_online());
        assert_eq!(tracker.poll_interval(), STEADY_ONLINE_POLL_INTERVAL);

        assert_eq!(
            tracker.on_health_result(true),
            HealthTransition::StillOnline
        );
        assert_eq!(tracker.auto_refresh_count(), 0);

        assert_eq!(
            tracker.on_health_result(false),
            HealthTransition::StillOnline
        );
        assert_eq!(
            tracker.on_health_result(false),
            HealthTransition::StillOnline
        );
        assert!(tracker.is_online());

        // 连续第 3 次失败才判定真正离线
        assert_eq!(
            tracker.on_health_result(false),
            HealthTransition::BecameOffline
        );
        assert!(!tracker.is_online());
        assert_eq!(tracker.consecutive_failures(), 3);
        assert_eq!(tracker.poll_interval(), COLD_START_POLL_INTERVAL);

        assert_eq!(
            tracker.on_health_result(true),
            HealthTransition::BecameOnline { cold_start: false }
        );
        assert!(tracker.is_online());
        assert_eq!(tracker.consecutive_failures(), 0);
        assert_eq!(tracker.poll_interval(), STEADY_ONLINE_POLL_INTERVAL);
        assert_eq!(tracker.auto_refresh_count(), 1);
        assert_eq!(
            reconnect_toast_text(false),
            "Core 连接已恢复，已自动刷新当前页面"
        );
    }

    #[test]
    fn active_sse_streaming_suppresses_false_offline_and_resets_failures() {
        let mut tracker = CoreRecoveryTracker::new(true);

        // 先发生两次普通失败
        assert_eq!(
            tracker.on_health_result_with_activity(false, false),
            HealthTransition::StillOnline
        );
        assert_eq!(
            tracker.on_health_result_with_activity(false, false),
            HealthTransition::StillOnline
        );
        assert_eq!(tracker.consecutive_failures(), 2);

        // 收到活跃 SSE chunk：失败计数归零
        tracker.on_active_stream_activity();
        assert_eq!(tracker.consecutive_failures(), 0);

        // 流式活跃期间连续多次探活超时，均抑制掉线误报
        for _ in 0..5 {
            assert_eq!(
                tracker.on_health_result_with_activity(false, true),
                HealthTransition::StillOnline
            );
            assert!(tracker.is_online());
            assert_eq!(tracker.consecutive_failures(), 0);
        }

        // 流结束后若真正断连，仍需满 3 次连续失败才掉线
        assert_eq!(
            tracker.on_health_result_with_activity(false, false),
            HealthTransition::StillOnline
        );
        assert_eq!(
            tracker.on_health_result_with_activity(false, false),
            HealthTransition::StillOnline
        );
        assert_eq!(
            tracker.on_health_result_with_activity(false, false),
            HealthTransition::BecameOffline
        );
        assert!(!tracker.is_online());
    }

    #[test]
    fn v423_timeout_is_busy_until_six_inactive_probes() {
        let mut tracker = CoreRecoveryTracker::new(true);
        for _ in 0..5 {
            assert_eq!(
                tracker.on_health_probe(HealthProbeOutcome::TimeoutBusy, false, false),
                HealthTransition::StillOnline
            );
            assert_eq!(tracker.link_state(), CoreLinkState::BusyHighLatency);
            assert!(tracker.is_online());
        }
        assert_eq!(
            tracker.on_health_probe(HealthProbeOutcome::TimeoutBusy, false, false),
            HealthTransition::BecameOffline
        );
        assert_eq!(tracker.link_state(), CoreLinkState::Offline);
    }

    #[test]
    fn v423_disconnected_requires_three_and_success_restores_online() {
        let mut tracker = CoreRecoveryTracker::new(true);
        assert_eq!(
            tracker.on_health_probe(HealthProbeOutcome::Disconnected, false, false),
            HealthTransition::StillOnline
        );
        assert_eq!(
            tracker.on_health_probe(HealthProbeOutcome::Disconnected, false, false),
            HealthTransition::StillOnline
        );
        assert_eq!(
            tracker.on_health_probe(HealthProbeOutcome::Disconnected, false, false),
            HealthTransition::BecameOffline
        );
        assert_eq!(
            tracker.on_any_api_success(),
            HealthTransition::BecameOnline { cold_start: false }
        );
        assert_eq!(tracker.link_state(), CoreLinkState::Online);
        assert_eq!(tracker.consecutive_failures(), 0);
    }

    #[test]
    fn v423_timeout_with_active_task_has_bounded_grace_before_offline() {
        let mut tracker = CoreRecoveryTracker::new(true);
        for _ in 0..11 {
            assert_eq!(
                tracker.on_health_probe(HealthProbeOutcome::TimeoutBusy, false, true),
                HealthTransition::StillOnline
            );
        }
        assert!(tracker.is_online());
        assert_eq!(tracker.link_state(), CoreLinkState::BusyHighLatency);
        // 超过有界宽限上限（12 次）后仍必须诚实转 Offline，防卡死活动标志永久掩盖断联
        assert_eq!(
            tracker.on_health_probe(HealthProbeOutcome::TimeoutBusy, false, true),
            HealthTransition::BecameOffline
        );
        assert_eq!(tracker.link_state(), CoreLinkState::Offline);

        // 真连接拒绝（Disconnected）即便带活跃标志也应在有界宽限（6 次）内诚实转 Offline
        let mut t2 = CoreRecoveryTracker::new(true);
        for _ in 0..5 {
            assert_eq!(
                t2.on_health_probe(HealthProbeOutcome::Disconnected, true, true),
                HealthTransition::StillOnline
            );
        }
        assert_eq!(
            t2.on_health_probe(HealthProbeOutcome::Disconnected, true, true),
            HealthTransition::BecameOffline
        );
    }
}
