//! 群聊回复策略状态机（纯函数，无副作用）。
//!
//! 100% 移植自 `src/aurabot/src/chat/group-policy.js`：
//! - 突发防刷屏刹车（`burstMax` / `burstWindowSec`，仅主人 `@` / 引用可唤醒）；
//! - 被 `@` / 引用机器人 / 命中唤醒词 → `Must`；
//! - 跨天静默窗口（如 `[23, 7]` 与 `[1, 8]`）；
//! - 追聊窗口 `engageSec`（设为 `0` 时关闭免冷却连续追聊，受控头衔消息自动清掉追聊窗口）；
//! - 话题相关度加权插话（最高 80% 概率，受小时上限、冷却秒数、活跃消息门槛与最低相关度约束）。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GroupPolicy {
    pub wake_words: Vec<String>,
    pub interject_chance: f64,
    pub cooldown_sec: u64,
    pub max_per_hour: u32,
    pub quiet_hours: [u8; 2],
    pub min_recent_messages: usize,
    pub active_window_sec: u64,
    pub interests: Vec<String>,
    pub min_relevance: f64,
    pub burst_max: usize,
    pub burst_window_sec: u64,
    /// 开口后保持参与话题的秒数；设为 `0` 时彻底关闭免冷却连续追聊。
    pub engage_sec: u64,
}

impl Default for GroupPolicy {
    fn default() -> Self {
        Self {
            wake_words: vec!["大肥鱼".to_string(), "肥鱼".to_string()],
            interject_chance: 0.15,
            cooldown_sec: 90,
            max_per_hour: 6,
            quiet_hours: [1, 8],
            min_recent_messages: 3,
            active_window_sec: 300,
            interests: [
                "白米饭", "米饭", "吃饭", "好吃", "饿了", "游戏", "追剧", "番剧", "动漫", "猫",
                "狗", "鲸鱼", "鱼", "睡觉", "熬夜", "困", "天气", "下雨", "表情包", "女仆",
                "可爱", "奶茶", "甜品",
            ]
            .into_iter()
            .map(ToString::to_string)
            .collect(),
            min_relevance: 0.25,
            burst_max: 8,
            burst_window_sec: 120,
            engage_sec: 180,
        }
    }
}

impl GroupPolicy {
    pub fn normalize(&mut self) {
        self.wake_words = self
            .wake_words
            .iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        self.interject_chance = if self.interject_chance.is_finite() {
            self.interject_chance.clamp(0.0, 1.0)
        } else {
            0.15
        };
        self.cooldown_sec = self.cooldown_sec.clamp(0, 86_400);
        self.max_per_hour = self.max_per_hour.clamp(0, 120);
        self.quiet_hours = [self.quiet_hours[0].min(23), self.quiet_hours[1].min(23)];
        self.min_recent_messages = self.min_recent_messages.clamp(0, 100);
        self.active_window_sec = self.active_window_sec.clamp(30, 86_400);
        self.interests = self
            .interests
            .iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        self.min_relevance = if self.min_relevance.is_finite() {
            self.min_relevance.clamp(0.0, 1.0)
        } else {
            0.25
        };
        self.burst_max = self.burst_max.clamp(1, 50);
        self.burst_window_sec = self.burst_window_sec.clamp(10, 3_600);
        self.engage_sec = self.engage_sec.clamp(0, 3_600);
    }
}

/// 计算群聊最近内容的话题相关度（`0.0..=1.0`）。
pub fn topic_relevance(recent_texts: &[String], interests: &[String], memory_score: f64) -> f64 {
    let joined = recent_texts.join(" ");
    let hits = interests
        .iter()
        .filter(|w| !w.is_empty() && joined.contains(w.as_str()))
        .count();
    let mem = if memory_score.is_finite() {
        memory_score.clamp(0.0, 1.0)
    } else {
        0.0
    };
    ((hits as f64) * 0.3 + mem * 0.5).min(1.0)
}

/// 获取指定群的最终策略（单群覆盖优先）。
pub fn policy_for(
    global: &GroupPolicy,
    overrides: &BTreeMap<String, GroupPolicy>,
    group_id: &str,
) -> GroupPolicy {
    overrides.get(group_id).cloned().unwrap_or_else(|| global.clone())
}

/// 判断给定小时（0..=23）是否落入静默窗口 `[start, end)`，支持跨天如 `[23, 7]`。
pub fn in_quiet_hours(hour: u8, quiet: [u8; 2]) -> bool {
    let [a, b] = quiet;
    if a == b {
        return false;
    }
    if a < b {
        hour >= a && hour < b
    } else {
        hour >= a || hour < b
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GroupReplyMode {
    Must,
    Interject,
    Engaged,
    None,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroupReplyDecision {
    pub reply: bool,
    pub mode: GroupReplyMode,
    pub reason: String,
}

#[derive(Debug, Clone)]
pub struct GroupReplyInput<'a> {
    pub policy: &'a GroupPolicy,
    pub mentioned: bool,
    pub replied_to_bot: bool,
    pub from_owner: bool,
    pub text: &'a str,
    pub now_ms: u64,
    pub hour: u8,
    pub relevance: Option<f64>,
    pub engaged_until_ms: u64,
    pub recent_times_ms: &'a [u64],
    pub interject_times_ms: &'a [u64],
    pub bot_reply_times_ms: &'a [u64],
    /// 随机值 `[0.0, 1.0)`，调用方可注入确定性值用于测试。
    pub rand_val: f64,
}

/// 群聊发言核心决策函数。
pub fn decide_group_reply(p: &GroupReplyInput<'_>) -> GroupReplyDecision {
    let pol = p.policy;

    // 1. 突发防刷屏刹车：仅主人显式 @ 或引用可突破
    let burst_window_ms = pol.burst_window_sec * 1000;
    let burst_count = p
        .bot_reply_times_ms
        .iter()
        .filter(|&&t| p.now_ms.saturating_sub(t) < burst_window_ms)
        .count();
    if burst_count >= pol.burst_max && !(p.from_owner && (p.mentioned || p.replied_to_bot)) {
        return GroupReplyDecision {
            reply: false,
            mode: GroupReplyMode::None,
            reason: format!("刚说了太多（{burst_count} 次），歇一会儿"),
        };
    }

    // 2. 必回路径：被 @ / 引用机器人 / 唤醒词
    if p.mentioned {
        return GroupReplyDecision {
            reply: true,
            mode: GroupReplyMode::Must,
            reason: "被 @".to_string(),
        };
    }
    if p.replied_to_bot {
        return GroupReplyDecision {
            reply: true,
            mode: GroupReplyMode::Must,
            reason: "引用了她的消息".to_string(),
        };
    }
    if let Some(hit) = pol
        .wake_words
        .iter()
        .find(|w| !w.is_empty() && p.text.contains(w.as_str()))
    {
        return GroupReplyDecision {
            reply: true,
            mode: GroupReplyMode::Must,
            reason: format!("叫到了「{hit}」"),
        };
    }

    let rel = p.relevance.unwrap_or(1.0);

    // 3. 插话总开关与静默时段
    if pol.interject_chance <= 0.0 {
        return GroupReplyDecision {
            reply: false,
            mode: GroupReplyMode::None,
            reason: "插话关着".to_string(),
        };
    }
    if in_quiet_hours(p.hour, pol.quiet_hours) {
        return GroupReplyDecision {
            reply: false,
            mode: GroupReplyMode::None,
            reason: "静默时段".to_string(),
        };
    }

    let min_rel = pol.min_relevance.max(0.0);

    // 4. 话题追聊窗口：engageSec == 0 时彻底关闭免冷却连续追聊
    if pol.engage_sec > 0
        && p.engaged_until_ms > 0
        && p.now_ms < p.engaged_until_ms
        && rel >= min_rel
    {
        return GroupReplyDecision {
            reply: true,
            mode: GroupReplyMode::Engaged,
            reason: format!("正聊得起劲，接着说（相关度 {rel:.2}）"),
        };
    }

    // 5. 小时插话上限与插话冷却
    let last_hour = p
        .interject_times_ms
        .iter()
        .filter(|&&t| p.now_ms.saturating_sub(t) < 3_600_000)
        .count();
    if last_hour >= pol.max_per_hour as usize {
        return GroupReplyDecision {
            reply: false,
            mode: GroupReplyMode::None,
            reason: "这小时插话够多了".to_string(),
        };
    }
    if let Some(&last_t) = p.interject_times_ms.iter().max() {
        if p.now_ms.saturating_sub(last_t) < pol.cooldown_sec * 1000 {
            return GroupReplyDecision {
                reply: false,
                mode: GroupReplyMode::None,
                reason: "插话冷却中".to_string(),
            };
        }
    }

    // 6. 活跃消息门槛与相关度门槛
    let active_window_ms = pol.active_window_sec * 1000;
    let recent_count = p
        .recent_times_ms
        .iter()
        .filter(|&&t| p.now_ms.saturating_sub(t) < active_window_ms)
        .count();
    if recent_count < pol.min_recent_messages {
        return GroupReplyDecision {
            reply: false,
            mode: GroupReplyMode::None,
            reason: "群里没在聊".to_string(),
        };
    }

    if min_rel > 0.0 && rel < min_rel {
        return GroupReplyDecision {
            reply: false,
            mode: GroupReplyMode::None,
            reason: format!("话题和她关系不大（相关度 {rel:.2}）"),
        };
    }

    let chance = if min_rel > 0.0 {
        (pol.interject_chance * (1.0 + 4.0 * rel)).min(0.8)
    } else {
        pol.interject_chance
    };

    if p.rand_val < chance {
        GroupReplyDecision {
            reply: true,
            mode: GroupReplyMode::Interject,
            reason: format!("话题相关，插一句（相关度 {rel:.2}）"),
        }
    } else {
        GroupReplyDecision {
            reply: false,
            mode: GroupReplyMode::None,
            reason: "这次不插话".to_string(),
        }
    }
}
