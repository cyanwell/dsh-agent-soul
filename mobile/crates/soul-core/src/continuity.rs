//! 既视感续接 `ContinuityService`（DESIGN.md §2.10；移植仓库 `plugins/dejavu/lib/continuity.mjs` 的装填与消费）。
//!
//! - 装填写 `hub/continuity/arm.json`（原子写，权威），审计写 `continuity.log.jsonl`（沿革）。
//! - 参数照仓库：轮数 1–8（默认 4），总字数 800–4500（默认 2400），用户行 260 字、助手行 360 字，最少 30 字，
//!   有效期 5–720 分钟（0 表示不过期，默认 30）。
//! - 注入时机：回合开始、进入步循环之前；最近 40 帧既没有助手回复、也没有续接帧，才去消费。
//!   落成一帧 `{type:'system', kind:'dejavu-continuity', text, armedAt}`，渲染时拼到前面那条用户消息开头。
//! - **崩溃顺序（偏离仓库）：先写帧并刷盘，再清除装填。** 启动时 [`reconcile`] 拿 `armedAt` 对账：
//!   装填还在、但已经有带同一个 `armedAt` 的续接帧，说明是在两步之间被杀的，补清装填，不会注入两次。

use std::fs;
use std::io::{self, Write};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::fsx::atomic_write;
use crate::fsx::failpoint::hit;
use crate::paths::Paths;
use crate::session::{Frame, FrameType, SessionStore};

pub const KIND: &str = "dejavu-continuity";
pub const USER_LINE_MAX: usize = 260;
pub const ASSISTANT_LINE_MAX: usize = 360;
pub const MIN_PAYLOAD_CHARS: usize = 30;
pub const LOOKBACK_FRAMES: usize = 40;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mode {
    /// 最近主会话的尾部。
    RecentTail,
    /// 指定会话。
    Session(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArmSpec {
    pub mode: Mode,
    pub rounds: u32,
    pub max_chars: u32,
    /// 0 表示不过期。
    pub ttl_minutes: u32,
    pub custom_text: Option<String>,
}

/// 装填（`arm.json` 的内容）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Arm {
    pub mode: String,
    #[serde(default)]
    pub session_id: String,
    pub turns: u32,
    pub max_chars: u32,
    pub ttl_minutes: u32,
    pub target_host: String,
    pub source_summary: String,
    pub payload_text: String,
    pub armed_at: String,
    pub expires_at: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum ContinuityError {
    #[error("{0}")]
    Invalid(String),
    #[error("续接读写失败：{0}")]
    Io(#[from] io::Error),
}

/// 照仓库夹参数：`Number(x) || 默认值` 再夹到范围里。
pub fn clamp_spec(rounds: u32, max_chars: u32, ttl: u32) -> (u32, u32, u32) {
    let r = if rounds == 0 { 4 } else { rounds.clamp(1, 8) };
    let m = if max_chars == 0 { 2400 } else { max_chars.clamp(800, 4500) };
    let t = if ttl == 0 { 0 } else { ttl.clamp(5, 720) };
    (r, m, t)
}

fn dir(p: &Paths) -> PathBuf {
    p.hub().join("continuity")
}
fn arm_path(p: &Paths) -> PathBuf {
    dir(p).join("arm.json")
}
fn log_path(p: &Paths) -> PathBuf {
    dir(p).join("continuity.log.jsonl")
}

fn log(p: &Paths, v: Value) -> io::Result<()> {
    fs::create_dir_all(dir(p))?;
    let mut f = fs::OpenOptions::new().create(true).append(true).open(log_path(p))?;
    f.write_all(format!("{v}\n").as_bytes())?;
    f.sync_data()
}

fn clip(s: &str, max: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= max { s.to_string() } else { s.chars().take(max.saturating_sub(1)).collect::<String>() + "…" }
}

fn short_time(ms: u64) -> String {
    use chrono::TimeZone;
    chrono::Local.timestamp_millis_opt(ms as i64).single().map(|d| d.format("%m-%d %H:%M").to_string()).unwrap_or_default()
}

struct Turn {
    t: u64,
    user_seq: u64,
    user: String,
    assistant_seq: Option<u64>,
    assistant: String,
}

/// 干净的人类对话轮（仓库 `buildCleanTurns`）：普通用户消息起一轮，后面的助手文字回复算这一轮的回答。
fn clean_turns(frames: &[Frame]) -> Vec<Turn> {
    let mut turns: Vec<Turn> = Vec::new();
    for f in frames {
        let squash = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
        if f.is(FrameType::User) && f.fields.get("steer") != Some(&json!(true)) && !f.text().trim().is_empty() {
            turns.push(Turn { t: f.t, user_seq: f.seq, user: squash(f.text()), assistant_seq: None, assistant: String::new() });
        } else if f.is(FrameType::Assistant) && !f.text().trim().is_empty()
            && let Some(cur) = turns.last_mut()
        {
            cur.assistant_seq = Some(f.seq);
            cur.assistant = squash(f.text());
        }
    }
    turns
}

/// 生成装填正文（仓库 `preview` 的 latest_tail / session 分支）。
pub fn preview(p: &Paths, sessions: &SessionStore, spec: &ArmSpec, exclude: Option<&str>) -> Result<(String, String, String), ContinuityError> {
    let (rounds, max_chars, _) = clamp_spec(spec.rounds, spec.max_chars, spec.ttl_minutes);
    let _ = p;
    let candidates: Vec<String> = match &spec.mode {
        Mode::Session(sid) => vec![sid.clone()],
        Mode::RecentTail => sessions.list()?.into_iter().map(|m| m.id).filter(|id| Some(id.as_str()) != exclude).collect(),
    };
    for sid in candidates {
        let Ok(frames) = sessions.load(&sid) else { continue };
        let turns = clean_turns(&frames);
        if turns.is_empty() {
            if matches!(spec.mode, Mode::Session(_)) {
                return Err(ContinuityError::Invalid(format!("会话 {sid} 无可提取的干净人类对话")));
            }
            continue;
        }
        let total = turns.len();
        let want = &turns[total.saturating_sub(rounds as usize)..];
        let body_budget = (max_chars as usize).saturating_sub(220).max(500);
        let mut formatted: Vec<String> = Vec::new();
        let mut acc = 0usize;
        for tr in want.iter().rev() {
            let u = format!("[{} #{}] 用户：{}", short_time(tr.t), tr.user_seq, clip(&tr.user, USER_LINE_MAX));
            let pair = match tr.assistant_seq {
                Some(seq) => format!("{u}\n[{} #{}] 助手：{}", short_time(tr.t), seq, clip(&tr.assistant, ASSISTANT_LINE_MAX)),
                None => u,
            };
            if !formatted.is_empty() && acc + pair.chars().count() > body_budget {
                break;
            }
            acc += pair.chars().count() + 1;
            formatted.insert(0, pair);
        }
        let mode_label = if matches!(spec.mode, Mode::RecentTail) { "最近主会话热尾" } else { "指定历史主会话" };
        let summary = format!("{mode_label}：手机 {}（最近 {}/{} 轮）", sid.chars().take(22).collect::<String>(), formatted.len(), total);
        let header = format!(
            "【会话接续 · 既视感 3.0 真实记忆初始化】\n> 模式：{mode_label}｜来源：{summary}\n> 以下为此前真实对话原文与认识，用于衔接上下文；请自然延续，以用户本轮最新发言为准。"
        );
        let text = format!("{header}\n\n### 最近连贯对话原文\n{}", formatted.join("\n"));
        return Ok((text, summary, sid));
    }
    Err(ContinuityError::Invalid("未找到可用的历史主会话".into()))
}

/// 装填会续上什么（[`arm`] 和装填前预览共用：同一套取材和校验，本身不写盘）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Planned {
    /// `latest_tail` / `session`，同 `arm.json` 的 `mode`。
    pub mode: String,
    /// 指定会话模式就是那个会话；热尾模式是取材的会话；热尾加自定义文本时没有。
    pub session_id: Option<String>,
    pub text: String,
    pub source_summary: String,
}

/// 算出装填正文：有自定义文本就用它，否则按模式取材；太短（不到 [`MIN_PAYLOAD_CHARS`] 字）拒绝。
pub fn plan(p: &Paths, sessions: &SessionStore, spec: &ArmSpec) -> Result<Planned, ContinuityError> {
    let (payload, summary, sid) = match spec.custom_text.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(t) => (t.to_string(), "自定义文本".to_string(), String::new()),
        None => preview(p, sessions, spec, None)?,
    };
    if payload.chars().count() < MIN_PAYLOAD_CHARS {
        return Err(ContinuityError::Invalid("初始化文本过短，拒绝装填".into()));
    }
    let (mode, session_id) = match &spec.mode {
        Mode::RecentTail => ("latest_tail", sid),
        Mode::Session(s) => ("session", s.clone()),
    };
    Ok(Planned {
        mode: mode.into(),
        session_id: (!session_id.is_empty()).then_some(session_id),
        text: payload,
        source_summary: summary,
    })
}

/// 装填（覆盖旧的）。
pub fn arm(p: &Paths, sessions: &SessionStore, spec: &ArmSpec, now: chrono::DateTime<chrono::Local>) -> Result<Arm, ContinuityError> {
    let (rounds, max_chars, ttl) = clamp_spec(spec.rounds, spec.max_chars, spec.ttl_minutes);
    let planned = plan(p, sessions, spec)?;
    let a = Arm {
        mode: planned.mode,
        session_id: planned.session_id.unwrap_or_default(),
        turns: rounds,
        max_chars,
        ttl_minutes: ttl,
        target_host: "soul".into(),
        source_summary: planned.source_summary,
        payload_text: planned.text,
        armed_at: now.to_rfc3339_opts(chrono::SecondsFormat::Millis, false),
        expires_at: (ttl > 0).then(|| (now + chrono::Duration::minutes(ttl as i64)).to_rfc3339_opts(chrono::SecondsFormat::Millis, false)),
    };
    fs::create_dir_all(dir(p))?;
    atomic_write(&arm_path(p), serde_json::to_string_pretty(&a).map_err(io::Error::other)?.as_bytes())?;
    log(p, json!({"t": a.armed_at, "event": "arm", "mode": a.mode, "chars": a.payload_text.chars().count(), "ttlMinutes": ttl}))?;
    Ok(a)
}

/// 当前装填；过期的顺手清掉（同仓库 `status`）。
pub fn status(p: &Paths, now: chrono::DateTime<chrono::Local>) -> io::Result<Option<Arm>> {
    let Ok(bytes) = fs::read(arm_path(p)) else { return Ok(None) };
    let Ok(a) = serde_json::from_slice::<Arm>(&bytes) else { return Ok(None) };
    if let Some(exp) = a.expires_at.as_deref().and_then(|e| chrono::DateTime::parse_from_rfc3339(e).ok())
        && exp <= now
    {
        fs::remove_file(arm_path(p))?;
        log(p, json!({"t": now.to_rfc3339(), "event": "expired", "armedAt": a.armed_at}))?;
        return Ok(None);
    }
    Ok(Some(a))
}

pub fn disarm(p: &Paths) -> io::Result<bool> {
    match fs::remove_file(arm_path(p)) {
        Ok(()) => {
            log(p, json!({"t": crate::clock::now_local_iso(), "event": "disarm"}))?;
            Ok(true)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

/// 回合开始时调用：该注入就注入（先写帧并刷盘，再清装填）。返回注入的帧。
pub fn consume(p: &Paths, sessions: &SessionStore, sid: &str, now: chrono::DateTime<chrono::Local>) -> io::Result<Option<Frame>> {
    let recent = sessions.recent(sid, LOOKBACK_FRAMES)?;
    if recent.iter().any(|f| f.is(FrameType::Assistant) || f.sub_kind() == Some(KIND)) {
        return Ok(None);
    }
    let Some(a) = status(p, now)? else { return Ok(None) };
    if a.target_host != "soul" && a.target_host != "any" {
        return Ok(None);
    }
    hit("continuity.before_frame")?;
    let mut fields = Map::new();
    fields.insert("kind".into(), json!(KIND));
    fields.insert("text".into(), json!(a.payload_text));
    fields.insert("armedAt".into(), json!(a.armed_at));
    let frame = sessions.append(sid, FrameType::System, fields)?; // 写完即提交（sync_data）
    hit("continuity.after_frame")?;
    fs::remove_file(arm_path(p))?;
    log(p, json!({"t": now.to_rfc3339(), "event": "consume", "sessionId": sid, "armedAt": a.armed_at, "chars": a.payload_text.chars().count()}))?;
    Ok(Some(frame))
}

/// 启动时对账：装填还在、但已经有带同一个 `armedAt` 的续接帧 → 是在「写帧」和「清装填」之间被杀的，补清装填。
pub fn reconcile(p: &Paths, sessions: &SessionStore) -> io::Result<bool> {
    let Ok(bytes) = fs::read(arm_path(p)) else { return Ok(false) };
    let Ok(a) = serde_json::from_slice::<Arm>(&bytes) else { return Ok(false) };
    for m in sessions.list()? {
        let Ok(recent) = sessions.recent(&m.id, LOOKBACK_FRAMES) else { continue };
        if recent.iter().any(|f| f.sub_kind() == Some(KIND) && f.str_field("armedAt") == Some(a.armed_at.as_str())) {
            fs::remove_file(arm_path(p))?;
            log(p, json!({"t": crate::clock::now_local_iso(), "event": "reconcile", "sessionId": m.id, "armedAt": a.armed_at}))?;
            return Ok(true);
        }
    }
    Ok(false)
}

/// 续接沿革里的一条（FFI 17 `continuityHistory`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogRecord {
    pub at: String,
    /// `armed` / `consumed` / `disarmed` / `expired`。
    pub action: &'static str,
    pub mode: Option<String>,
    pub session_id: Option<String>,
    pub chars: u32,
}

/// 读 `continuity.log.jsonl`，新的在前，最多 `limit` 条；没有日志就是空表，坏行跳过。
///
/// - 事件名照仓库写的是 arm / consume / disarm / expired，另有启动对账补记的 reconcile。映射：arm → `armed`；
///   consume、reconcile → `consumed`（reconcile 是「帧写了、装填没来得及清」的那次消费）；disarm → `disarmed`；
///   expired → `expired`。
/// - 日志里只有装填那一行记了模式和字数：消费、过期按 `armedAt` 对回那次装填补上；撤销不带 `armedAt`，取它之前还挂着的那次装填。
/// - 会话：消费记的是注入进去的那个会话；装填那一行没记会话，为空。
pub fn history(p: &Paths, limit: usize) -> io::Result<Vec<LogRecord>> {
    let text = match fs::read_to_string(log_path(p)) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e),
    };
    // armedAt → (模式, 字数)
    let mut arms: std::collections::HashMap<String, (Option<String>, u32)> = std::collections::HashMap::new();
    // 还挂着的那次装填：(armedAt, 模式, 字数)
    let mut live: Option<(String, Option<String>, u32)> = None;
    let mut out = Vec::new();
    for line in text.lines() {
        let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
        let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
        let at = s("t").unwrap_or_default();
        let chars = v.get("chars").and_then(Value::as_u64).map(|n| u32::try_from(n).unwrap_or(u32::MAX));
        let rec = match v.get("event").and_then(Value::as_str).unwrap_or("") {
            "arm" => {
                let (mode, c) = (s("mode"), chars.unwrap_or(0));
                arms.insert(at.clone(), (mode.clone(), c));
                live = Some((at.clone(), mode.clone(), c));
                LogRecord { at, action: "armed", mode, session_id: None, chars: c }
            }
            ev @ ("consume" | "reconcile" | "expired") => {
                let armed_at = s("armedAt");
                let (mode, c) = armed_at.as_ref().and_then(|a| arms.get(a).cloned()).unwrap_or((None, 0));
                if live.as_ref().is_some_and(|l| Some(&l.0) == armed_at.as_ref()) {
                    live = None;
                }
                let action = if ev == "expired" { "expired" } else { "consumed" };
                LogRecord { at, action, mode, session_id: s("sessionId"), chars: chars.unwrap_or(c) }
            }
            "disarm" => {
                let (mode, c) = live.take().map(|l| (l.1, l.2)).unwrap_or((None, 0));
                LogRecord { at, action: "disarmed", mode, session_id: None, chars: c }
            }
            _ => continue,
        };
        out.push(rec);
    }
    out.reverse();
    out.truncate(limit);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn world() -> (tempfile::TempDir, Paths, SessionStore) {
        let d = tempfile::tempdir().unwrap();
        let p = Paths::new(d.path().join("data"), d.path().join("cache")).unwrap();
        let s = SessionStore::new(p.clone());
        (d, p, s)
    }

    fn say(s: &SessionStore, sid: &str, k: FrameType, t: &str) {
        let mut m = Map::new();
        m.insert("text".into(), json!(t));
        s.append(sid, k, m).unwrap();
    }

    fn spec() -> ArmSpec {
        ArmSpec { mode: Mode::RecentTail, rounds: 4, max_chars: 2400, ttl_minutes: 30, custom_text: None }
    }

    /// 参数照仓库夹到范围里；正文格式、单行上限照仓库；注入后拼到用户消息开头，不变成 system。
    #[test]
    fn limits_and_render_into_user_message() {
        assert_eq!(clamp_spec(0, 0, 0), (4, 2400, 0), "0 走默认，有效期 0 表示不过期");
        assert_eq!(clamp_spec(9, 100, 3), (8, 800, 5));
        assert_eq!(clamp_spec(2, 9999, 1000), (2, 4500, 720));
        let (_d, p, s) = world();
        let old = s.create(Some("昨天")).unwrap().id;
        for i in 0..6 {
            say(&s, &old, FrameType::User, &format!("第 {i} 轮的问题{}", "长".repeat(400)));
            say(&s, &old, FrameType::Assistant, &format!("第 {i} 轮的回答{}", "答".repeat(500)));
        }
        let now = chrono::Local::now();
        assert!(matches!(arm(&p, &s, &ArmSpec { custom_text: Some("太短".into()), ..spec() }, now), Err(ContinuityError::Invalid(_))));
        let a = arm(&p, &s, &spec(), now).unwrap();
        assert!(a.payload_text.starts_with("【会话接续 · 既视感 3.0 真实记忆初始化】\n> 模式：最近主会话热尾"));
        assert!(a.payload_text.contains("用户：第 5 轮的问题") && a.payload_text.contains("助手：第 5 轮的回答"));
        assert!(!a.payload_text.contains("第 1 轮"), "只取最近 4 轮");
        for l in a.payload_text.lines().filter(|l| l.contains("] 用户：")) {
            assert!(l.split("用户：").nth(1).unwrap().chars().count() <= USER_LINE_MAX);
        }
        for l in a.payload_text.lines().filter(|l| l.contains("] 助手：")) {
            assert!(l.split("助手：").nth(1).unwrap().chars().count() <= ASSISTANT_LINE_MAX);
        }
        // 新会话：用户先说话，再消费
        let new = s.create(Some("今天")).unwrap().id;
        say(&s, &new, FrameType::User, "接着昨天的说");
        let f = consume(&p, &s, &new, now).unwrap().expect("应注入");
        assert_eq!((f.kind.as_str(), f.sub_kind(), f.str_field("armedAt")), ("system", Some(KIND), Some(a.armed_at.as_str())));
        assert!(status(&p, now).unwrap().is_none(), "消费后清掉装填");
        assert!(consume(&p, &s, &new, now).unwrap().is_none(), "只注入一次");
        let frames = s.load(&new).unwrap();
        let (msgs, _) = crate::agent::context::frames_to_dialog(&frames[1..], None);
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0]["role"], "user", "续接永远不变成 system");
        let c = msgs[0]["content"].as_str().unwrap();
        assert!(c.starts_with("【会话接续") && c.ends_with("\n\n接着昨天的说"));
        // 已有助手回复的会话不注入；过期的装填作废
        arm(&p, &s, &spec(), now).unwrap();
        assert!(consume(&p, &s, &old, now).unwrap().is_none());
        let later = now + chrono::Duration::minutes(31);
        assert!(status(&p, later).unwrap().is_none(), "过期了");
        let fresh = s.create(None).unwrap().id;
        say(&s, &fresh, FrameType::User, "你好");
        assert!(consume(&p, &s, &fresh, later).unwrap().is_none());
    }

    /// 预览和装填同一套取材与校验，预览一个字节都不写；沿革按动作映射，消费 / 过期 / 撤销补上那次装填的模式和字数。
    #[test]
    fn plan_matches_arm_and_history_maps_actions() {
        let (_d, p, s) = world();
        let old = s.create(Some("昨天")).unwrap().id;
        say(&s, &old, FrameType::User, "昨天聊到哪里了，足够长足够长足够长足够长");
        say(&s, &old, FrameType::Assistant, "聊到周末去爬山，足够长足够长足够长足够长");
        assert!(history(&p, 10).unwrap().is_empty(), "还没有日志");
        let planned = plan(&p, &s, &spec()).unwrap();
        assert_eq!((planned.mode.as_str(), planned.session_id.as_deref()), ("latest_tail", Some(old.as_str())));
        assert!(!dir(&p).exists(), "预览不写盘");
        let pinned = plan(&p, &s, &ArmSpec { mode: Mode::Session(old.clone()), ..spec() }).unwrap();
        assert_eq!((pinned.mode.as_str(), pinned.session_id.as_deref()), ("session", Some(old.as_str())));
        let custom = plan(&p, &s, &ArmSpec { custom_text: Some("自定义的续接正文，".repeat(4)), ..spec() }).unwrap();
        assert_eq!((custom.session_id, custom.source_summary.as_str()), (None, "自定义文本"));
        assert!(matches!(plan(&p, &s, &ArmSpec { custom_text: Some("太短".into()), ..spec() }), Err(ContinuityError::Invalid(_))));
        assert!(matches!(plan(&p, &s, &ArmSpec { mode: Mode::Session("s_00000000000000ff".into()), ..spec() }), Err(ContinuityError::Invalid(_))));

        let now = chrono::Local::now();
        // ① 装填 → 消费
        let a1 = arm(&p, &s, &spec(), now).unwrap();
        assert_eq!(a1.payload_text, planned.text, "装填的正文就是预览的正文");
        let new = s.create(None).unwrap().id;
        say(&s, &new, FrameType::User, "接着说");
        consume(&p, &s, &new, now).unwrap().expect("应注入");
        // ② 装填（指定会话）→ 过期
        let a2 = arm(&p, &s, &ArmSpec { mode: Mode::Session(old.clone()), ..spec() }, now + chrono::Duration::seconds(1)).unwrap();
        assert!(status(&p, now + chrono::Duration::minutes(40)).unwrap().is_none());
        // ③ 装填 → 撤销
        arm(&p, &s, &spec(), now + chrono::Duration::seconds(2)).unwrap();
        assert!(disarm(&p).unwrap());
        // 启动对账补记的那种（只有 armedAt 和会话）
        log(&p, json!({"t": "x", "event": "reconcile", "sessionId": new, "armedAt": a1.armed_at})).unwrap();
        // 坏行跳过
        fs::OpenOptions::new().append(true).open(log_path(&p)).unwrap().write_all(b"not json\n").unwrap();

        let h = history(&p, 100).unwrap();
        let brief: Vec<(&str, Option<&str>, Option<&str>)> = h.iter().map(|r| (r.action, r.mode.as_deref(), r.session_id.as_deref())).collect();
        assert_eq!(
            brief,
            vec![
                ("consumed", Some("latest_tail"), Some(new.as_str())),
                ("disarmed", Some("latest_tail"), None),
                ("armed", Some("latest_tail"), None),
                ("expired", Some("session"), None),
                ("armed", Some("session"), None),
                ("consumed", Some("latest_tail"), Some(new.as_str())),
                ("armed", Some("latest_tail"), None),
            ]
        );
        let n1 = a1.payload_text.chars().count() as u32;
        assert!(h[0].chars == n1 && h[5].chars == n1 && h[6].chars == n1, "消费和对账补上装填的字数");
        assert_eq!(h[3].chars, a2.payload_text.chars().count() as u32, "过期补上那次装填的字数");
        assert_eq!(h[6].at, a1.armed_at, "装填那一行的时间就是 armedAt");
        assert_eq!(history(&p, 2).unwrap(), h[..2].to_vec(), "新的在前，取前 limit 条");
    }

    /// 续接时被杀：写帧之前被杀，装填还在、下次照样注入；写帧之后、清装填之前被杀，启动对账补清，不会注入两次。
    #[cfg(feature = "failpoints")]
    #[test]
    fn frame_before_disarm_survives_kill() {
        use crate::fsx::failpoint;
        let (_d, p, s) = world();
        let old = s.create(None).unwrap().id;
        say(&s, &old, FrameType::User, "昨天的问题，足够长足够长足够长足够长足够长");
        say(&s, &old, FrameType::Assistant, "昨天的回答，足够长足够长足够长足够长足够长");
        let now = chrono::Local::now();
        // ① 写帧之前被杀
        let a = arm(&p, &s, &spec(), now).unwrap();
        let n1 = s.create(None).unwrap().id;
        say(&s, &n1, FrameType::User, "一");
        failpoint::arm("continuity.before_frame");
        assert!(failpoint::is_simulated_crash(&consume(&p, &s, &n1, now).unwrap_err()));
        failpoint::disarm();
        assert!(!reconcile(&p, &s).unwrap(), "没有帧，不对账");
        assert_eq!(status(&p, now).unwrap().map(|x| x.armed_at), Some(a.armed_at.clone()), "装填没有白白丢掉");
        assert!(consume(&p, &s, &n1, now).unwrap().is_some(), "下次照样注入");
        // ② 写帧之后、清装填之前被杀
        let a2 = arm(&p, &s, &spec(), now + chrono::Duration::seconds(1)).unwrap();
        let n2 = s.create(None).unwrap().id;
        say(&s, &n2, FrameType::User, "二");
        failpoint::arm("continuity.after_frame");
        assert!(failpoint::is_simulated_crash(&consume(&p, &s, &n2, now).unwrap_err()));
        failpoint::disarm();
        assert!(status(&p, now).unwrap().is_some(), "被杀时装填还在");
        assert!(reconcile(&p, &s).unwrap(), "启动对账：已经有带同一 armedAt 的帧");
        assert!(status(&p, now).unwrap().is_none());
        let n3 = s.create(None).unwrap().id;
        say(&s, &n3, FrameType::User, "三");
        assert!(consume(&p, &s, &n3, now).unwrap().is_none(), "不会注入第二次");
        let injected: usize = [n1, n2, n3]
            .iter()
            .map(|id| s.load(id).unwrap().iter().filter(|f| f.str_field("armedAt") == Some(a2.armed_at.as_str())).count())
            .sum();
        assert_eq!(injected, 1);
    }
}
