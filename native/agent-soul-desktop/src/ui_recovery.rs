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
#[derive(Debug, Clone)]
pub struct CoreRecoveryTracker {
    online: bool,
    ever_online: bool,
    auto_refresh_count: u64,
}

impl CoreRecoveryTracker {
    /// `initial_online` 对应进程启动探测结果（接管已有 Core 为 `true`，后台冷拉起 Core 为 `false`）。
    pub fn new(initial_online: bool) -> Self {
        Self {
            online: initial_online,
            ever_online: initial_online,
            auto_refresh_count: 0,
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

    /// 消费一次 `/api/health` 结果并判定是否需要触发自动重刷。
    pub fn on_health_result(&mut self, healthy: bool) -> HealthTransition {
        let prev = self.online;
        self.online = healthy;
        match (prev, healthy) {
            (false, true) => {
                let cold_start = !self.ever_online;
                self.ever_online = true;
                self.auto_refresh_count += 1;
                HealthTransition::BecameOnline { cold_start }
            }
            (true, false) => HealthTransition::BecameOffline,
            (true, true) => {
                self.ever_online = true;
                HealthTransition::StillOnline
            }
            (false, false) => HealthTransition::StillOffline,
        }
    }

    #[allow(dead_code)]
    pub fn is_online(&self) -> bool {
        self.online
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
    fn attached_online_then_disconnect_and_reconnect_triggers_recovery() {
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
            HealthTransition::BecameOffline
        );
        assert!(!tracker.is_online());
        assert_eq!(tracker.poll_interval(), COLD_START_POLL_INTERVAL);

        assert_eq!(
            tracker.on_health_result(true),
            HealthTransition::BecameOnline { cold_start: false }
        );
        assert!(tracker.is_online());
        assert_eq!(tracker.poll_interval(), STEADY_ONLINE_POLL_INTERVAL);
        assert_eq!(tracker.auto_refresh_count(), 1);
        assert_eq!(
            reconnect_toast_text(false),
            "Core 连接已恢复，已自动刷新当前页面"
        );
    }
}
