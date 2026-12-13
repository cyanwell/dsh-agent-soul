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
                "白米饭",
                "米饭",
                "吃饭",
                "好吃",
                "饿了",
                "游戏",
                "追剧",
                "番剧",
                "动漫",
                "猫",
                "狗",
                "鲸鱼",
                "鱼",
                "睡觉",
                "熬夜",
                "困",
                "天气",
                "下雨",
                "表情包",
                "女仆",
                "可爱",
                "奶茶",
                "甜品",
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

/// 单群部分覆盖策略（仅覆盖显式设置的字段，未设置字段继承全局 `GroupPolicy`）。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct GroupPolicyOverride {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wake_words: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interject_chance: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cooldown_sec: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_per_hour: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quiet_hours: Option<[u8; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_recent_messages: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_window_sec: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interests: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_relevance: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub burst_max: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub burst_window_sec: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub engage_sec: Option<u64>,
}

impl GroupPolicyOverride {
    pub fn normalize(&mut self) {
        if let Some(words) = &mut self.wake_words {
            *words = words
                .iter()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
        }
        if let Some(ch) = &mut self.interject_chance {
            *ch = if ch.is_finite() {
                ch.clamp(0.0, 1.0)
            } else {
                0.15
            };
        }
        if let Some(v) = &mut self.cooldown_sec {
            *v = (*v).clamp(0, 86_400);
        }
        if let Some(v) = &mut self.max_per_hour {
            *v = (*v).clamp(0, 120);
        }
        if let Some(q) = &mut self.quiet_hours {
            *q = [q[0].min(23), q[1].min(23)];
        }
        if let Some(v) = &mut self.min_recent_messages {
            *v = (*v).clamp(0, 100);
        }
        if let Some(v) = &mut self.active_window_sec {
            *v = (*v).clamp(30, 86_400);
        }
        if let Some(items) = &mut self.interests {
            *items = items
                .iter()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
        }
        if let Some(v) = &mut self.min_relevance {
            *v = if v.is_finite() {
                v.clamp(0.0, 1.0)
            } else {
                0.25
            };
        }
        if let Some(v) = &mut self.burst_max {
            *v = (*v).clamp(1, 50);
        }
        if let Some(v) = &mut self.burst_window_sec {
            *v = (*v).clamp(10, 3_600);
        }
        if let Some(v) = &mut self.engage_sec {
            *v = (*v).clamp(0, 3_600);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.wake_words.is_none()
            && self.interject_chance.is_none()
            && self.cooldown_sec.is_none()
            && self.max_per_hour.is_none()
            && self.quiet_hours.is_none()
            && self.min_recent_messages.is_none()
            && self.active_window_sec.is_none()
            && self.interests.is_none()
            && self.min_relevance.is_none()
            && self.burst_max.is_none()
            && self.burst_window_sec.is_none()
            && self.engage_sec.is_none()
    }

    /// 将当前部分覆盖叠加到全局 `GroupPolicy` 之上并归一化。
    pub fn apply_to(&self, base: &GroupPolicy) -> GroupPolicy {
        let mut out = base.clone();
        if let Some(ref v) = self.wake_words {
            out.wake_words = v.clone();
        }
        if let Some(v) = self.interject_chance {
            out.interject_chance = v;
        }
        if let Some(v) = self.cooldown_sec {
            out.cooldown_sec = v;
        }
        if let Some(v) = self.max_per_hour {
            out.max_per_hour = v;
        }
        if let Some(v) = self.quiet_hours {
            out.quiet_hours = v;
        }
        if let Some(v) = self.min_recent_messages {
            out.min_recent_messages = v;
        }
        if let Some(v) = self.active_window_sec {
            out.active_window_sec = v;
        }
        if let Some(ref v) = self.interests {
            out.interests = v.clone();
        }
        if let Some(v) = self.min_relevance {
            out.min_relevance = v;
        }
        if let Some(v) = self.burst_max {
            out.burst_max = v;
        }
        if let Some(v) = self.burst_window_sec {
            out.burst_window_sec = v;
        }
        if let Some(v) = self.engage_sec {
            out.engage_sec = v;
        }
        out.normalize();
        out
    }
}

impl From<GroupPolicy> for GroupPolicyOverride {
    fn from(p: GroupPolicy) -> Self {
        Self {
            wake_words: Some(p.wake_words),
            interject_chance: Some(p.interject_chance),
            cooldown_sec: Some(p.cooldown_sec),
            max_per_hour: Some(p.max_per_hour),
            quiet_hours: Some(p.quiet_hours),
            min_recent_messages: Some(p.min_recent_messages),
            active_window_sec: Some(p.active_window_sec),
            interests: Some(p.interests),
            min_relevance: Some(p.min_relevance),
            burst_max: Some(p.burst_max),
            burst_window_sec: Some(p.burst_window_sec),
            engage_sec: Some(p.engage_sec),
        }
    }
}

/// 获取指定群的最终策略（单群部分覆盖叠在全局策略之上）。
pub fn policy_for(
    global: &GroupPolicy,
    overrides: &BTreeMap<String, GroupPolicyOverride>,
    group_id: &str,
) -> GroupPolicy {
    match overrides.get(group_id) {
        Some(ov) => ov.apply_to(global),
        None => {
            let mut g = global.clone();
            g.normalize();
            g
        }
    }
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
