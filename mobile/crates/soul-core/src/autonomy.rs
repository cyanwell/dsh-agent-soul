//! 自主（心跳 S8，DESIGN.md §2.8；移植仓库 `organs/autonomy.mjs` 的 `decidePhase`、`recordRun`、`recordAttempt`
//! 与 `organs/lead-target.mjs` 的目标解析）。
//!
//! - 默认关闭；静默阈值 15 分钟 + 预热 5 分钟（满 20 分钟才动）；每天最多 8 次；安静时段不设；失败退避 120–900 秒。
//! - **判定顺序固定**：总开关 → 执行通道 → 目标会话 → 用户在不在（拿不到真实数据 = UNKNOWN，不动）→
//!   静默与预热 → 当天预算（**按 UTC 换日**）→ 安静时段（**按本地小时**）。
//! - 目标：设了 `target_session` 就固定用它；没设就取最后一条本机 lead 的 `actor_session`，去匹配会话头的
//!   `actorUuid`，**必须恰好一个**，否则拒绝。
//! - 用户在不在只看运行时上报的「该会话最后活动时间」，不看文件修改时间。
//! - 只有目标会话确实收到这次 followup（回合正常结束）才 `record_run`；失败只 `record_attempt` 并退避，不扣预算。
//! - S8 只在 L1 运行（回合 origin = Autonomy，能力上限 L1，超限直接拒绝）。计数文件 `hub/heartbeat/autonomy.json`。

use std::fs;
use std::io;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::fsx::atomic_write;
use crate::ledger::Ledger;
use crate::paths::Paths;
use crate::session::SessionStore;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub enabled: bool,
    pub idle_threshold_minutes: u32,
    pub warmup_minutes: u32,
    pub max_runs_per_day: u32,
    /// `[起, 止)`，本地小时；`None` 不设。
    pub quiet_hours: Option<(u8, u8)>,
    pub target_session: Option<String>,
    pub retry_backoff_seconds: u64,
    pub retry_backoff_max_seconds: u64,
}

/// 仓库 `DEFAULT_AUTONOMY`（手机端用到的字段）。
impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: false,
            idle_threshold_minutes: 15,
            warmup_minutes: 5,
            max_runs_per_day: 8,
            quiet_hours: None,
            target_session: None,
            retry_backoff_seconds: 120,
            retry_backoff_max_seconds: 900,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Attempt {
    pub at: String,
    pub at_ms: u64,
    /// delivered / failed / interrupted。
    pub outcome: String,
    pub stage: String,
    pub reason: String,
    pub target: Option<String>,
    pub source: Option<String>,
}

/// `hub/heartbeat/autonomy.json`（字段同仓库，另加连续失败次数用于退避）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct State {
    pub runs_today: u32,
    pub runs_today_date: Option<String>,
    pub last_autonomous_at: Option<String>,
    pub last_attempt: Option<Attempt>,
    #[serde(default)]
    pub fail_streak: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhaseKind {
    Disabled,
    /// 拿不到真值（没有目标 / 没有活动数据）：不动。
    Unknown,
    /// 人还在、预热中、预算用尽、安静时段、退避中、没有执行通道。
    Idle,
    Autonomous,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Decision {
    pub phase: PhaseKind,
    pub reason: String,
    pub target: Option<String>,
    pub idle_minutes: Option<f64>,
    pub runs_today: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub session_id: Option<String>,
    /// config / lead / none。
    pub source: &'static str,
    pub why: String,
}

fn path(p: &Paths) -> PathBuf {
    p.hub().join("heartbeat").join("autonomy.json")
}

pub fn load(p: &Paths) -> State {
    fs::read(path(p)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

pub fn save(p: &Paths, s: &State) -> io::Result<()> {
    if let Some(d) = path(p).parent() {
        fs::create_dir_all(d)?;
    }
    atomic_write(&path(p), serde_json::to_string_pretty(s).map_err(io::Error::other)?.as_bytes())
}

/// 自主设置读自哪里（给工具和界面说明用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsSource {
    /// `config/app.json` 的 `autonomy`。
    Saved,
    /// 没有 `config/app.json`：还没设置过。
    NoFile,
    /// `config/app.json` 不是合法 JSON。
    Unparsable,
    /// 文件里没有 `autonomy` 这一项（或是 null）。
    Missing,
    /// 有 `autonomy`，但读不成设置（字段类型不对、缺字段）。
    Invalid,
}

impl SettingsSource {
    pub fn describe(&self) -> &'static str {
        match self {
            SettingsSource::Saved => "config/app.json",
            SettingsSource::NoFile => "默认（还没设置过：没有 config/app.json）",
            SettingsSource::Unparsable => "默认（config/app.json 解析不了，运行时同样按默认）",
            SettingsSource::Missing => "默认（config/app.json 里还没有自主设置）",
            SettingsSource::Invalid => "默认（config/app.json 里的自主设置读不了，运行时同样按默认）",
        }
    }
}

/// 读自主设置：`config/app.json` 的 `autonomy`。文件没有、坏了、没这一项、这一项读不了，一律按默认。
/// 和 soul-ffi `p4.rs` 的 `autonomy_settings_of` 同一口径（那边以后改调这里）。只读，不加锁：写由 soul-ffi 的 appcfg 串行做。
pub fn load_settings(p: &Paths) -> Settings {
    load_settings_with_source(p).0
}

/// 同 [`load_settings`]，另回读自哪里。
pub fn load_settings_with_source(p: &Paths) -> (Settings, SettingsSource) {
    let Ok(bytes) = fs::read(p.config().join("app.json")) else {
        return (Settings::default(), SettingsSource::NoFile);
    };
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
        return (Settings::default(), SettingsSource::Unparsable);
    };
    match v.get("autonomy") {
        None | Some(serde_json::Value::Null) => (Settings::default(), SettingsSource::Missing),
        Some(a) => match serde_json::from_value::<Settings>(a.clone()) {
            Ok(s) => (s, SettingsSource::Saved),
            Err(_) => (Settings::default(), SettingsSource::Invalid),
        },
    }
}

pub fn utc_date(now_ms: u64) -> String {
    chrono::DateTime::from_timestamp_millis(now_ms as i64).map(|d| d.format("%Y-%m-%d").to_string()).unwrap_or_default()
}

fn iso(now_ms: u64) -> String {
    chrono::DateTime::from_timestamp_millis(now_ms as i64).map(|d| d.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)).unwrap_or_default()
}

/// 目标会话（`lead-target.mjs`）：固定的优先；否则跟随最后一条本机 lead，必须恰好匹配一个会话头的 `actorUuid`。
pub fn resolve_target(settings: &Settings, sessions: &SessionStore, ledger: &Ledger) -> Target {
    if let Some(sid) = settings.target_session.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        return if sessions.exists(sid) {
            Target { session_id: Some(sid.to_string()), source: "config", why: "设置里固定的目标会话".into() }
        } else {
            Target { session_id: None, source: "config", why: format!("设置里固定的目标会话 {sid} 不存在") }
        };
    }
    let Some(lead) = ledger.entries().iter().rev().find(|e| e.entry_type == "lead" && e.is_local()) else {
        return Target { session_id: None, source: "none", why: "还没有本机 lead，解析不出目标（不下发）".into() };
    };
    let Some(actor) = lead.actor_session.clone() else {
        return Target { session_id: None, source: "lead", why: "最后一条 lead 没有写入者身份".into() };
    };
    let matches: Vec<String> = sessions
        .list()
        .unwrap_or_default()
        .into_iter()
        .filter(|m| m.actor_uuid.eq_ignore_ascii_case(&actor))
        .map(|m| m.id)
        .collect();
    match matches.len() {
        1 => Target { session_id: matches.into_iter().next(), source: "lead", why: format!("跟随当前 lead（第 {} 行）", lead.row_id) },
        0 => Target { session_id: None, source: "lead", why: "当前 lead 的写入者对不上任何会话（拒绝）".into() },
        n => Target { session_id: None, source: "lead", why: format!("当前 lead 的写入者对上了 {n} 个会话，不唯一（拒绝）") },
    }
}

/// 现在该处于什么阶段（纯函数）。`activity_minutes` 为 `None` 表示拿不到真实的活动数据。
#[allow(clippy::too_many_arguments)]
pub fn decide(
    now_ms: u64,
    local_hour: u32,
    state: &State,
    s: &Settings,
    channel: Result<(), String>,
    target: &Target,
    activity_minutes: Option<f64>,
) -> Decision {
    let d = |phase, reason: String, target: Option<String>, idle: Option<f64>, runs| Decision { phase, reason, target, idle_minutes: idle, runs_today: runs };
    // ① 总开关
    if !s.enabled {
        return d(PhaseKind::Disabled, "总开关关闭".into(), None, None, 0);
    }
    // ①-b 执行通道（手机端：能不能跑一个回合）
    if let Err(why) = channel {
        return d(PhaseKind::Idle, format!("没有执行通道（{why}）—— 不动"), None, None, 0);
    }
    // ② 目标
    let Some(sid) = target.session_id.clone() else {
        return d(PhaseKind::Unknown, format!("{} —— fail-closed，不下发", target.why), None, None, 0);
    };
    // ③ 真值：拿不到就不动
    let Some(minutes) = activity_minutes.filter(|m| m.is_finite()) else {
        return d(PhaseKind::Unknown, "拿不到该会话上报的活跃时间（UNKNOWN，不动）".into(), Some(sid), None, 0);
    };
    // ④ 人还在吗（预热窗口）
    let need = (s.idle_threshold_minutes + s.warmup_minutes) as f64;
    if minutes < need {
        let reason = if minutes >= s.idle_threshold_minutes as f64 {
            format!(
                "预热中：已静默 {} 分钟，还要再等 {} 分钟（阈值 {} + 预热 {}）",
                minutes.round(),
                (need - minutes).ceil().max(0.0),
                s.idle_threshold_minutes,
                s.warmup_minutes
            )
        } else {
            format!("他 {} 分钟前还在 · 静息中", minutes.round())
        };
        return d(PhaseKind::Idle, reason, Some(sid), Some(minutes), 0);
    }
    // ⑤ 今日预算（UTC 换日）
    let today = utc_date(now_ms);
    let used = if state.runs_today_date.as_deref() == Some(today.as_str()) { state.runs_today } else { 0 };
    if used >= s.max_runs_per_day {
        return d(PhaseKind::Idle, format!("今日已自己动 {used} 次，预算用尽"), Some(sid), Some(minutes), used);
    }
    // ⑥ 安静时段（本地小时）
    if let Some((a, b)) = s.quiet_hours {
        let (a, b, h) = (a as u32, b as u32, local_hour);
        let quiet = if a < b { h >= a && h < b } else { h >= a || h < b };
        if quiet {
            return d(PhaseKind::Idle, format!("安静时段 {a}-{b} 点"), Some(sid), Some(minutes), used);
        }
    }
    // 退避：上次失败后隔一会儿再看（120 秒起，翻倍，最长 900 秒）
    if state.fail_streak > 0
        && let Some(a) = &state.last_attempt
    {
        let wait = (s.retry_backoff_seconds.saturating_mul(1u64 << (state.fail_streak - 1).min(10))).min(s.retry_backoff_max_seconds);
        if now_ms < a.at_ms + wait * 1000 {
            return d(PhaseKind::Idle, format!("上次投递失败，退避 {wait} 秒"), Some(sid), Some(minutes), used);
        }
    }
    d(PhaseKind::Autonomous, format!("他已经 {} 分钟没在该会话说话（阈值 {} 分钟）", minutes.round(), s.idle_threshold_minutes), Some(sid), Some(minutes), used)
}

/// 判定码（FFI 17 `autonomyStatus.decision`）：从 [`decide`] 的结果和同一份设置推出来，不另做判定。
///
/// | 码 | `decide` 停在哪一步 |
/// |---|---|
/// | `DISABLED` | ① 总开关关闭 |
/// | `NO_CHANNEL` | ①-b 没有执行通道（供应商没配好） |
/// | `NO_TARGET` | ② 解析不出目标会话 |
/// | `NO_ACTIVITY` | ③ 拿不到该会话上报的活动时间（UNKNOWN） |
/// | `USER_PRESENT` | ④ 人还在（静默不到阈值） |
/// | `WARMUP` | ④ 过了阈值、还在预热 |
/// | `BUDGET_EXHAUSTED` | ⑤ 今日预算用尽 |
/// | `QUIET_HOURS` | ⑥ 安静时段 |
/// | `BACKOFF` | 上次投递失败，退避中 |
/// | `READY` | 全部满足，下一次 S8 会动 |
pub fn decision_code(d: &Decision, s: &Settings, local_hour: u32) -> &'static str {
    match d.phase {
        PhaseKind::Disabled => "DISABLED",
        PhaseKind::Autonomous => "READY",
        PhaseKind::Unknown if d.target.is_none() => "NO_TARGET",
        PhaseKind::Unknown => "NO_ACTIVITY",
        PhaseKind::Idle => {
            // 只有「没有执行通道」这一种 Idle 不带静默分钟数
            let Some(minutes) = d.idle_minutes else { return "NO_CHANNEL" };
            if minutes < s.idle_threshold_minutes as f64 {
                "USER_PRESENT"
            } else if minutes < (s.idle_threshold_minutes + s.warmup_minutes) as f64 {
                "WARMUP"
            } else if d.runs_today >= s.max_runs_per_day {
                "BUDGET_EXHAUSTED"
            } else if in_quiet_hours(s.quiet_hours, local_hour) {
                "QUIET_HOURS"
            } else {
                "BACKOFF"
            }
        }
    }
}

/// 和 [`decide`] ⑥ 同一个判法：`[起, 止)`，起 ≥ 止表示跨午夜。
fn in_quiet_hours(q: Option<(u8, u8)>, h: u32) -> bool {
    q.is_some_and(|(a, b)| {
        let (a, b) = (a as u32, b as u32);
        if a < b { h >= a && h < b } else { h >= a || h < b }
    })
}

/// 进入自主时间时给目标会话的那段话（仓库 `autonomousPrompt` 原文）。
pub fn prompt(idle_minutes: f64, threshold: u32) -> String {
    let m = idle_minutes.round();
    [
        format!("【自主】静默 {m} 分钟，阈值 {threshold} 分钟。"),
        String::new(),
        format!("他在 {m} 分钟前说过话，之后没有动作。这是你自己进入的自主时间。"),
        String::new(),
        "不必汇报「我在自主」，直接做事。做完把结论落盘，别停在半路。".to_string(),
    ]
    .join("\n")
}

/// 记一次「我动了」：只有投递成功才许调。
pub fn record_run(state: &mut State, now_ms: u64) {
    let today = utc_date(now_ms);
    if state.runs_today_date.as_deref() != Some(today.as_str()) {
        state.runs_today_date = Some(today);
        state.runs_today = 0;
    }
    state.runs_today += 1;
    state.last_autonomous_at = Some(iso(now_ms));
    state.fail_streak = 0;
}

/// 记一次投递尝试（成功失败都记）；失败累加退避。
pub fn record_attempt(state: &mut State, now_ms: u64, outcome: &str, stage: &str, reason: &str, target: Option<&str>, source: Option<&str>) {
    state.last_attempt = Some(Attempt {
        at: iso(now_ms),
        at_ms: now_ms,
        outcome: outcome.into(),
        stage: stage.chars().take(60).collect(),
        reason: reason.chars().take(300).collect(),
        target: target.map(str::to_string),
        source: source.map(str::to_string),
    });
    if outcome == "delivered" {
        state.fail_streak = 0;
    } else {
        state.fail_streak = state.fail_streak.saturating_add(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(sid: &str) -> Target {
        Target { session_id: Some(sid.into()), source: "config", why: String::new() }
    }

    const NOW: u64 = 1_765_000_000_000; // 2025-12-06T05:46:40Z

    /// 读设置：文件没有、坏了、没这一项、这一项读不了，都按默认，并说清读自哪里；读到的原样用。
    #[test]
    fn load_settings_falls_back_like_runtime() {
        let d = tempfile::tempdir().unwrap();
        let p = Paths::new(d.path().join("data"), d.path().join("cache")).unwrap();
        assert_eq!(load_settings_with_source(&p), (Settings::default(), SettingsSource::NoFile));
        fs::create_dir_all(p.config()).unwrap();
        let app = p.config().join("app.json");
        for (body, want) in [
            ("{ not json".to_string(), SettingsSource::Unparsable),
            (r#"{"ledgerName":"墨"}"#.to_string(), SettingsSource::Missing),
            (r#"{"autonomy":null}"#.to_string(), SettingsSource::Missing),
            (r#"{"autonomy":{"enabled":"yes"}}"#.to_string(), SettingsSource::Invalid),
        ] {
            fs::write(&app, body).unwrap();
            assert_eq!(load_settings_with_source(&p), (Settings::default(), want));
        }
        let saved = Settings { enabled: true, quiet_hours: Some((22, 7)), target_session: Some("s_00000000000000aa".into()), ..Default::default() };
        fs::write(&app, serde_json::json!({"autonomy": saved, "ledgerName": "墨"}).to_string()).unwrap();
        assert_eq!(load_settings_with_source(&p), (saved.clone(), SettingsSource::Saved));
        assert_eq!(load_settings(&p), saved);
        assert_eq!(SettingsSource::Saved.describe(), "config/app.json");
        assert!(SettingsSource::Invalid.describe().starts_with("默认（"));
    }

    /// 默认值照仓库；判定顺序固定：同时不满足几条时，报的是顺序上最早的那一条。
    #[test]
    fn defaults_and_order_match_repo() {
        let d = Settings::default();
        assert_eq!(
            (d.enabled, d.idle_threshold_minutes, d.warmup_minutes, d.max_runs_per_day, d.quiet_hours, d.retry_backoff_seconds, d.retry_backoff_max_seconds),
            (false, 15, 5, 8, None, 120, 900)
        );
        let none = Target { session_id: None, source: "none", why: "没有 lead".into() };
        let st = State::default();
        let on = Settings { enabled: true, quiet_hours: Some((0, 24)), ..Default::default() };
        let full = State { runs_today: 8, runs_today_date: Some(utc_date(NOW)), ..Default::default() };
        // 全都不满足：总开关最先
        assert_eq!(decide(NOW, 3, &full, &d, Err("没配模型".into()), &none, None).phase, PhaseKind::Disabled);
        // 开着、没通道
        let r = decide(NOW, 3, &full, &on, Err("没配模型".into()), &none, None);
        assert!(r.phase == PhaseKind::Idle && r.reason.contains("执行通道"));
        // 有通道、没目标
        assert_eq!(decide(NOW, 3, &full, &on, Ok(()), &none, None).phase, PhaseKind::Unknown);
        // 有目标、没真值
        assert_eq!(decide(NOW, 3, &full, &on, Ok(()), &t("s"), None).phase, PhaseKind::Unknown);
        // 人还在 / 预热中
        assert!(decide(NOW, 3, &full, &on, Ok(()), &t("s"), Some(10.0)).reason.contains("静息中"));
        assert!(decide(NOW, 3, &full, &on, Ok(()), &t("s"), Some(17.0)).reason.contains("预热中"));
        // 静默够了、预算用尽
        assert!(decide(NOW, 3, &full, &on, Ok(()), &t("s"), Some(25.0)).reason.contains("预算用尽"));
        // 预算够、安静时段
        assert!(decide(NOW, 3, &st, &on, Ok(()), &t("s"), Some(25.0)).reason.contains("安静时段"));
        // 全满足
        let free = Settings { quiet_hours: None, ..on.clone() };
        let r = decide(NOW, 3, &st, &free, Ok(()), &t("s"), Some(25.0));
        assert_eq!((r.phase, r.target.as_deref()), (PhaseKind::Autonomous, Some("s")));
        assert_eq!(
            prompt(25.0, 15),
            "【自主】静默 25 分钟，阈值 15 分钟。\n\n他在 25 分钟前说过话，之后没有动作。这是你自己进入的自主时间。\n\n不必汇报「我在自主」，直接做事。做完把结论落盘，别停在半路。"
        );
    }

    /// 拿不到真实的活动数据（UNKNOWN）就不动，哪怕其它条件都满足。
    #[test]
    fn idle_unknown_does_not_act() {
        let on = Settings { enabled: true, ..Default::default() };
        let r = decide(NOW, 3, &State::default(), &on, Ok(()), &t("s"), None);
        assert_eq!(r.phase, PhaseKind::Unknown);
        assert!(r.reason.contains("UNKNOWN"));
        assert_eq!(decide(NOW, 3, &State::default(), &on, Ok(()), &t("s"), Some(f64::NAN)).phase, PhaseKind::Unknown);
    }

    /// 预算按 UTC 换日；安静时段按本地小时（跨午夜也对）。
    #[test]
    fn utc_day_rollover_local_quiet_hours() {
        let on = Settings { enabled: true, max_runs_per_day: 2, quiet_hours: Some((22, 7)), ..Default::default() };
        // UTC 2025-12-06 23:30（北京时间 12-07 07:30）用掉 2 次
        let late = chrono::DateTime::parse_from_rfc3339("2025-12-06T23:30:00Z").unwrap().timestamp_millis() as u64;
        let mut st = State::default();
        record_run(&mut st, late);
        record_run(&mut st, late);
        assert_eq!((st.runs_today, st.runs_today_date.as_deref()), (2, Some("2025-12-06")));
        // 本地已经是第二天 07:30，但 UTC 还是 12-06：预算仍然用尽
        assert!(decide(late + 60_000, 7, &st, &on, Ok(()), &t("s"), Some(30.0)).reason.contains("预算用尽"));
        // UTC 换日之后预算重置
        let next = chrono::DateTime::parse_from_rfc3339("2025-12-07T00:10:00Z").unwrap().timestamp_millis() as u64;
        assert_eq!(decide(next, 8, &st, &on, Ok(()), &t("s"), Some(30.0)).phase, PhaseKind::Autonomous);
        record_run(&mut st, next);
        assert_eq!((st.runs_today, st.runs_today_date.as_deref()), (1, Some("2025-12-07")));
        // 安静时段 22–7 点（本地小时），跨午夜
        let st0 = State::default();
        for (h, quiet) in [(21, false), (22, true), (23, true), (0, true), (6, true), (7, false), (12, false)] {
            let r = decide(next, h, &st0, &on, Ok(()), &t("s"), Some(30.0));
            assert_eq!(r.reason.contains("安静时段"), quiet, "{h} 点");
        }
    }

    /// 失败只记尝试、不扣预算，并按 120 秒起翻倍退避（最长 900 秒）。
    #[test]
    fn failures_back_off_without_spending_budget() {
        let on = Settings { enabled: true, ..Default::default() };
        let mut st = State::default();
        record_attempt(&mut st, NOW, "failed", "turn", "网络断了", Some("s"), Some("config"));
        assert_eq!((st.runs_today, st.fail_streak), (0, 1));
        assert!(decide(NOW + 60_000, 3, &st, &on, Ok(()), &t("s"), Some(30.0)).reason.contains("退避 120 秒"));
        assert_eq!(decide(NOW + 121_000, 3, &st, &on, Ok(()), &t("s"), Some(30.0)).phase, PhaseKind::Autonomous);
        for _ in 0..5 {
            record_attempt(&mut st, NOW, "failed", "turn", "x", None, None);
        }
        assert!(decide(NOW + 800_000, 3, &st, &on, Ok(()), &t("s"), Some(30.0)).reason.contains("退避 900 秒"));
        record_attempt(&mut st, NOW, "delivered", "turn", "", None, None);
        assert_eq!(st.fail_streak, 0);
    }

    /// 判定码和 decide 停下的那一步一一对应。
    #[test]
    fn decision_codes_follow_decide() {
        let on = Settings { enabled: true, ..Default::default() };
        let none = Target { session_id: None, source: "none", why: "没有 lead".into() };
        let st = State::default();
        let code = |now: u64, h: u32, st: &State, s: &Settings, ch: Result<(), String>, tg: &Target, act: Option<f64>| {
            decision_code(&decide(now, h, st, s, ch, tg, act), s, h)
        };
        assert_eq!(code(NOW, 3, &st, &Settings::default(), Ok(()), &t("s"), Some(30.0)), "DISABLED");
        assert_eq!(code(NOW, 3, &st, &on, Err("没配模型".into()), &t("s"), Some(30.0)), "NO_CHANNEL");
        assert_eq!(code(NOW, 3, &st, &on, Ok(()), &none, Some(30.0)), "NO_TARGET");
        assert_eq!(code(NOW, 3, &st, &on, Ok(()), &t("s"), None), "NO_ACTIVITY");
        assert_eq!(code(NOW, 3, &st, &on, Ok(()), &t("s"), Some(14.9)), "USER_PRESENT");
        assert_eq!(code(NOW, 3, &st, &on, Ok(()), &t("s"), Some(15.0)), "WARMUP");
        assert_eq!(code(NOW, 3, &st, &on, Ok(()), &t("s"), Some(19.9)), "WARMUP");
        let full = State { runs_today: 8, runs_today_date: Some(utc_date(NOW)), ..Default::default() };
        assert_eq!(code(NOW, 3, &full, &on, Ok(()), &t("s"), Some(20.0)), "BUDGET_EXHAUSTED");
        let stale_day = State { runs_today: 8, runs_today_date: Some("2000-01-01".into()), ..Default::default() };
        assert_eq!(code(NOW, 3, &stale_day, &on, Ok(()), &t("s"), Some(20.0)), "READY", "换日后预算重置");
        let quiet = Settings { quiet_hours: Some((22, 7)), ..on.clone() };
        assert_eq!(code(NOW, 23, &st, &quiet, Ok(()), &t("s"), Some(30.0)), "QUIET_HOURS");
        assert_eq!(code(NOW, 12, &st, &quiet, Ok(()), &t("s"), Some(30.0)), "READY");
        let mut failed = State::default();
        record_attempt(&mut failed, NOW, "failed", "turn", "网络断了", Some("s"), Some("config"));
        assert_eq!(code(NOW + 60_000, 3, &failed, &on, Ok(()), &t("s"), Some(30.0)), "BACKOFF");
        assert_eq!(code(NOW + 121_000, 3, &failed, &on, Ok(()), &t("s"), Some(30.0)), "READY");
        // 预算为 0（手改了配置）：decide 判预算用尽，码也一样
        let zero = Settings { max_runs_per_day: 0, ..on.clone() };
        assert_eq!(code(NOW, 3, &st, &zero, Ok(()), &t("s"), Some(30.0)), "BUDGET_EXHAUSTED");
    }

    /// 目标：固定的优先；跟随 lead 时必须恰好匹配一个会话，否则拒绝。
    #[test]
    fn lead_target_exactly_one_match_else_refuse() {
        use crate::ledger::AppendRequest;
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path().join("data"), dir.path().join("cache")).unwrap();
        let sessions = SessionStore::new(paths.clone());
        let mut ledger = Ledger::open(&paths.ledger_dir(), &paths.import_batches()).unwrap();
        let s = Settings::default();
        assert_eq!(resolve_target(&s, &sessions, &ledger).session_id, None, "没有 lead");
        let a = sessions.create(Some("主会话")).unwrap();
        let lead = |actor: &str| AppendRequest {
            entry_type: "lead".into(),
            text: "第 2 代主导".into(),
            session_id: Some(actor.into()),
            reference: Some("墨:1".into()),
            ..Default::default()
        };
        // lead 的写入者对不上任何会话
        ledger.append(AppendRequest { entry_type: "fact".into(), text: "垫一行".into(), session_id: Some("22222222-2222-4222-8222-222222222222".into()), ..Default::default() }).unwrap();
        ledger.append(lead("33333333-3333-4333-8333-333333333333")).unwrap();
        let r = resolve_target(&s, &sessions, &ledger);
        assert!(r.session_id.is_none() && r.why.contains("对不上"), "{r:?}");
        // 恰好一个
        ledger.append(lead(&a.actor_uuid)).unwrap();
        let r = resolve_target(&s, &sessions, &ledger);
        assert_eq!((r.session_id.as_deref(), r.source), (Some(a.id.as_str()), "lead"));
        // 两个会话头写着同一个写入者（例如从桌面拷过来的副本）：不唯一，拒绝
        let dup = "s_00000000000000aa";
        let d = sessions.dir(dup).unwrap();
        std::fs::create_dir_all(&d).unwrap();
        let mut f = std::fs::File::create(d.join("frames.jsonl")).unwrap();
        writeln!(f, "{}", serde_json::json!({"seq": 0, "t": 1, "type": "session", "v": 1, "id": dup, "actorUuid": a.actor_uuid})).unwrap();
        let r = resolve_target(&s, &sessions, &ledger);
        assert!(r.session_id.is_none() && r.why.contains("不唯一"), "{r:?}");
        // 固定目标优先
        let fixed = Settings { target_session: Some(a.id.clone()), ..Default::default() };
        assert_eq!(resolve_target(&fixed, &sessions, &ledger).source, "config");
    }
}
