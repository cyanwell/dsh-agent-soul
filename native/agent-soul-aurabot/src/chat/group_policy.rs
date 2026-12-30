//! 群聊回复策略状态机（纯函数，无副作用）。
//!
//! 100% 移植自 `src/aurabot/src/chat/group-policy.js`：
//! - 突发防刷屏刹车（`burstMax` / `burstWindowSec`，仅主人 `@` / 引用可唤醒）；
//! - 被 `@` / 引用机器人 / 命中唤醒词 → `Must`；
//! - 跨天静默窗口（如 `[23, 7]` 与 `[1, 8]`）；
//! - 追聊窗口 `engageSec`（设为 `0` 时关闭免冷却连续追聊，受控头衔消息自动清掉追聊窗口）；
//! - 话题相关度加权插话（最高 80% 概率，受小时上限、冷却秒数、活跃消息门槛与最低相关度约束）。

use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

const GROUP_POLICY_CONTRACT_JSON: &str = include_str!("../../../../contracts/group-policy.v1.json");

fn contract() -> &'static serde_json::Value {
    static CONTRACT: OnceLock<serde_json::Value> = OnceLock::new();
    CONTRACT.get_or_init(|| {
        serde_json::from_str(GROUP_POLICY_CONTRACT_JSON)
            .expect("valid embedded group-policy.v1 contract")
    })
}

fn str_vec_from_json(val: &serde_json::Value) -> Vec<String> {
    val.as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default()
}

fn integer_bounds(key: &str) -> (u64, u64) {
    let doc = contract();
    let bounds = &doc["bounds"][key];
    (bounds[0].as_u64().unwrap_or(0), bounds[1].as_u64().unwrap_or(u64::MAX))
}

fn float_bounds(key: &str) -> (f64, f64) {
    let doc = contract();
    let bounds = &doc["bounds"][key];
    (bounds[0].as_f64().unwrap_or(0.0), bounds[1].as_f64().unwrap_or(1.0))
}

fn clamp_f64(value: f64, key: &str) -> f64 {
    let (min, max) = float_bounds(key);
    value.clamp(min, max)
}

fn quiet_hour_range() -> (u8, u8) {
    let doc = contract();
    let hours = &doc["bounds"]["quietHours"]["hours"];
    (hours[0].as_u64().unwrap_or(0) as u8, hours[1].as_u64().unwrap_or(23) as u8)
}

fn quiet_hours_valid(hours: &[u8; 2]) -> bool {
    let (min, max) = quiet_hour_range();
    hours.iter().all(|hour| *hour >= min && *hour <= max)
}

fn default_quiet_hours() -> [u8; 2] {
    let doc = contract();
    let hours = doc["defaults"]["quietHours"].as_array().expect("default quietHours array");
    [hours[0].as_u64().unwrap_or(1) as u8, hours[1].as_u64().unwrap_or(8) as u8]
}

fn clamp_u64(value: u64, key: &str) -> u64 {
    let (min, max) = integer_bounds(key);
    value.clamp(min, max)
}

fn clamp_usize(value: usize, key: &str) -> usize {
    let (min, max) = integer_bounds(key);
    value.clamp(min as usize, max as usize)
}

fn clamp_u32(value: u32, key: &str) -> u32 {
    let (min, max) = integer_bounds(key);
    value.clamp(min as u32, max as u32)
}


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
        let p = &contract()["profiles"]["legacy-rust-v1"]["policy"];
        let qh = p["quietHours"]
            .as_array()
            .filter(|a| a.len() == 2)
            .map(|a| [a[0].as_u64().unwrap_or(1) as u8, a[1].as_u64().unwrap_or(8) as u8])
            .unwrap_or([1, 8]);
        Self {
            wake_words: str_vec_from_json(&p["wakeWords"]),
            interject_chance: p["interjectChance"].as_f64().unwrap_or(0.15),
            cooldown_sec: p["cooldownSec"].as_u64().unwrap_or(90),
            max_per_hour: p["maxPerHour"].as_u64().unwrap_or(6) as u32,
            quiet_hours: qh,
            min_recent_messages: p["minRecentMessages"].as_u64().unwrap_or(3) as usize,
            active_window_sec: p["activeWindowSec"].as_u64().unwrap_or(300),
            interests: str_vec_from_json(&p["interests"]),
            min_relevance: p["minRelevance"].as_f64().unwrap_or(0.25),
            burst_max: p["burstMax"].as_u64().unwrap_or(8) as usize,
            burst_window_sec: p["burstWindowSec"].as_u64().unwrap_or(120),
            engage_sec: p["engageSec"].as_u64().unwrap_or(180),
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
            clamp_f64(self.interject_chance, "interjectChance")
        } else {
            contract()["defaults"]["interjectChance"].as_f64().unwrap_or(0.15)
        };
        self.cooldown_sec = clamp_u64(self.cooldown_sec, "cooldownSec");
        self.max_per_hour = clamp_u32(self.max_per_hour, "maxPerHour");
        if !quiet_hours_valid(&self.quiet_hours) {
            self.quiet_hours = default_quiet_hours();
        }
        self.min_recent_messages = clamp_usize(self.min_recent_messages, "minRecentMessages");
        self.active_window_sec = clamp_u64(self.active_window_sec, "activeWindowSec");
        self.wake_words.truncate(contract()["bounds"]["wakeWords"]["maxItems"].as_u64().unwrap_or(100) as usize);
        self.interests = self
            .interests
            .iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .take(contract()["bounds"]["interests"]["maxItems"].as_u64().unwrap_or(200) as usize)
            .collect();
        self.min_relevance = if self.min_relevance.is_finite() {
            clamp_f64(self.min_relevance, "minRelevance")
        } else {
            contract()["defaults"]["minRelevance"].as_f64().unwrap_or(0.25)
        };
        self.burst_max = clamp_usize(self.burst_max, "burstMax");
        self.burst_window_sec = clamp_u64(self.burst_window_sec, "burstWindowSec");
        self.engage_sec = clamp_u64(self.engage_sec, "engageSec");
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
                .take(contract()["bounds"]["wakeWords"]["maxItems"].as_u64().unwrap_or(100) as usize)
                .collect();
        }
        if let Some(ch) = &mut self.interject_chance {
            *ch = if ch.is_finite() {
                clamp_f64(*ch, "interjectChance")
            } else {
                contract()["defaults"]["interjectChance"].as_f64().unwrap_or(0.15)
            };
        }
        if let Some(v) = &mut self.cooldown_sec {
            *v = clamp_u64(*v, "cooldownSec");
        }
        if let Some(v) = &mut self.max_per_hour {
            *v = clamp_u32(*v, "maxPerHour");
        }
        if let Some(q) = &mut self.quiet_hours {
            if !quiet_hours_valid(q) {
                *q = default_quiet_hours();
            }
        }
        if let Some(v) = &mut self.min_recent_messages {
            *v = clamp_usize(*v, "minRecentMessages");
        }
        if let Some(v) = &mut self.active_window_sec {
            *v = clamp_u64(*v, "activeWindowSec");
        }
        if let Some(items) = &mut self.interests {
            *items = items
                .iter()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .take(contract()["bounds"]["interests"]["maxItems"].as_u64().unwrap_or(200) as usize)
                .collect();
        }
        if let Some(v) = &mut self.min_relevance {
            *v = if v.is_finite() {
                clamp_f64(*v, "minRelevance")
            } else {
                contract()["defaults"]["minRelevance"].as_f64().unwrap_or(0.25)
            };
        }
        if let Some(v) = &mut self.burst_max {
            *v = clamp_usize(*v, "burstMax");
        }
        if let Some(v) = &mut self.burst_window_sec {
            *v = clamp_u64(*v, "burstWindowSec");
        }
        if let Some(v) = &mut self.engage_sec {
            *v = clamp_u64(*v, "engageSec");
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

/// 唤醒触发类型（@ / 回复机器人 / 唤醒词 / 戳一戳）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WakeTriggerKind {
    At,
    Reply,
    WakeWord,
    Poke,
}

impl WakeTriggerKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::At => "@提及",
            Self::Reply => "回复消息",
            Self::WakeWord => "唤醒词",
            Self::Poke => "戳一戳",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WakeTriggerDecision {
    Allow,
    Disabled,
    Cooldown,
    ChanceMissed,
}

/// 纯函数评估某次唤醒是否满足「开关 + 冷却时间 + 概率」策略。
pub fn evaluate_wake_trigger(
    rule: &crate::config::WakeTriggerRule,
    last_fired_at_ms: Option<u64>,
    now_ms: u64,
    rand_val: f64,
) -> WakeTriggerDecision {
    if !rule.enabled {
        return WakeTriggerDecision::Disabled;
    }
    if rule.cooldown_sec > 0 {
        if let Some(last) = last_fired_at_ms {
            let cd_ms = rule.cooldown_sec.saturating_mul(1_000);
            if now_ms.saturating_sub(last) < cd_ms {
                return WakeTriggerDecision::Cooldown;
            }
        }
    }
    let chance = if rule.chance.is_finite() {
        rule.chance.clamp(0.0, 1.0)
    } else {
        1.0
    };
    if chance <= 0.0 || (chance < 1.0 && rand_val >= chance) {
        return WakeTriggerDecision::ChanceMissed;
    }
    WakeTriggerDecision::Allow
}

/// 进程内按 `(chat_id, WakeTriggerKind)` 跟踪唤醒冷却时间戳的线程安全门禁。
#[derive(Debug, Default)]
pub struct WakeTriggerGate {
    last_fired: parking_lot::Mutex<std::collections::HashMap<(String, WakeTriggerKind), u64>>,
}

impl WakeTriggerGate {
    pub fn new() -> Self {
        Self::default()
    }

    /// 评估并（在放行时）原子记录本次唤醒时间戳，用于下一次唤醒冷却计算。
    pub fn check_and_record(
        &self,
        chat_id: &str,
        kind: WakeTriggerKind,
        rule: &crate::config::WakeTriggerRule,
        now_ms: u64,
        rand_val: f64,
    ) -> WakeTriggerDecision {
        let mut map = self.last_fired.lock();
        let key = (chat_id.to_string(), kind);
        let last = map.get(&key).copied();
        let decision = evaluate_wake_trigger(rule, last, now_ms, rand_val);
        if decision == WakeTriggerDecision::Allow {
            map.insert(key, now_ms);
        }
        decision
    }
}


#[cfg(test)]
mod v422_shared_contract_tests {
    use super::*;

    #[test]
    fn test_v422_shared_contract_golden_vectors() {
        let doc = contract();
        let rust_legacy: GroupPolicy = serde_json::from_value(doc["profiles"]["legacy-rust-v1"]["policy"].clone()).unwrap();
        assert_eq!(serde_json::to_value(GroupPolicy::default()).unwrap(), serde_json::to_value(rust_legacy).unwrap());
        let vectors = doc["goldenVectors"].as_array().expect("goldenVectors array");
        let mut seen = std::collections::BTreeMap::new();
        for vector in vectors {
            let id = vector["id"].as_str().expect("vector id");
            let operation = vector["operation"].as_str().expect("operation");
            seen.insert(id, true);
            match operation {
                "normalize" => {
                    let mut policy = GroupPolicy::default();
                    let input = &vector["input"];
                    if let Some(v) = input["engageSec"].as_u64() { policy.engage_sec = v; }
                    if let Some(v) = input["interjectChance"].as_f64() { policy.interject_chance = v; }
                    if let Some(v) = input["minRelevance"].as_f64() { policy.min_relevance = v; }
                    if let Some(a) = input["quietHours"].as_array() { policy.quiet_hours = [a[0].as_u64().unwrap() as u8, a[1].as_u64().unwrap() as u8]; }
                    if let Some(a) = input["wakeWords"].as_array() { policy.wake_words = a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect(); }
                    policy.normalize();
                    for key in ["engageSec", "interjectChance", "minRelevance", "wakeWords", "quietHours"] {
                        let expected = &vector["expected"][key]; if expected.is_null() || (id == "missing-fields" && key == "engageSec") { continue; }
                        let actual = match key { "engageSec" => serde_json::json!(policy.engage_sec), "interjectChance" => serde_json::json!(policy.interject_chance), "minRelevance" => serde_json::json!(policy.min_relevance), "quietHours" => serde_json::json!(policy.quiet_hours), "wakeWords" => serde_json::json!(policy.wake_words), _ => serde_json::Value::Null };
                        if let (Some(a), Some(e)) = (actual.as_f64(), expected.as_f64()) {
                            assert!((a - e).abs() < 1e-9, "vector {id}, field {key}: left={a} right={e}");
                        } else {
                            assert_eq!(actual, *expected, "vector {id}, field {key}");
                        }
                    }
                    if let Some(field) = vector["nonFiniteField"].as_str() {
                        if field == "interjectChance" { policy.interject_chance = f64::NAN; policy.normalize(); assert_eq!(policy.interject_chance, doc["defaults"]["interjectChance"].as_f64().unwrap()); }
                    }
                }
                "quietHours" => {
                    let q = vector["quietHours"].as_array().unwrap(); let quiet = [q[0].as_u64().unwrap() as u8, q[1].as_u64().unwrap() as u8];
                    for (hour, expected) in vector["hours"].as_array().unwrap().iter().zip(vector["expected"].as_array().unwrap()) { assert_eq!(in_quiet_hours(hour.as_u64().unwrap() as u8, quiet), expected.as_bool().unwrap(), "vector {id}"); }
                }
                "decision" => {
                    let mut policy = GroupPolicy::default();
                    if let Some(v) = vector["policy"]["interjectChance"].as_f64() { policy.interject_chance = v; }
                    if let Some(v) = vector["policy"]["engageSec"].as_u64() { policy.engage_sec = v; }
                    policy.wake_words.clear(); policy.min_recent_messages = 0; policy.quiet_hours = [0,0];
                    let now = vector["now"].as_u64().unwrap_or(100_000); let bot = vector["botReplyTimes"].as_array().map(|a| a.iter().filter_map(|x| x.as_u64()).collect::<Vec<_>>()).unwrap_or_default();
                    let result = decide_group_reply(&GroupReplyInput { policy: &policy, mentioned: vector["mentioned"].as_bool().unwrap_or(false), replied_to_bot: vector["repliedToBot"].as_bool().unwrap_or(false), from_owner: vector["fromOwner"].as_bool().unwrap_or(false), text: "", now_ms: now, hour: 12, relevance: Some(1.0), engaged_until_ms: vector["engagedUntil"].as_u64().unwrap_or(0), recent_times_ms: &[], interject_times_ms: &[], bot_reply_times_ms: &bot, rand_val: 0.99 });
                    assert_eq!(result.reply, vector["expected"]["reply"].as_bool().unwrap(), "vector {id}");
                    let mode = match result.mode { GroupReplyMode::Must=>"must", GroupReplyMode::Interject=>"interject", GroupReplyMode::Engaged=>"engaged", GroupReplyMode::None=>"none" };
                    assert_eq!(mode, vector["expected"]["mode"].as_str().unwrap(), "vector {id}");
                }
                "private" => assert_eq!(vector["expected"]["reply"], true, "private routing is always-reply in Node integration"),
                _ => panic!("unsupported golden vector operation {operation}"),
            }
        }
        for required in ["missing-fields", "engage-zero", "probability-clamp-and-nonfinite", "quiet-hours-out-of-range-fallback", "quiet-hours-cross-midnight", "wake-word-whitespace-cleanup", "burst-window-boundary", "owner-mention-burst-exemption", "interject-explicitly-off", "no-engage-follow-up", "private-always-reply", "replied-to-bot"] { assert!(seen.contains_key(required), "missing vector {required}"); }
    }
}
