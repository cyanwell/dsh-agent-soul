//! 会话与自主的只读自省工具：`soul_sessions`、`soul_autonomy`（对应电脑端 `src/adapters/mcp-tools.mjs` 里的同名工具）。
//!
//! 两个都是只读工具：登记 L1，可以和别的只读调用并发，整体只读时也能用；本文件不写任何文件。
//!
//! `soul_sessions`（电脑端 `mcp-tools.mjs:682` 定义、`:1756` 处理）：列出会话，一行一个，最近活动的在前。
//! 手机端偏离：
//! - `limit` 默认 20、最多 100（电脑端默认 30、最多 200）；
//! - 多一个 `archived`：默认只列活动区 `sessions/`，`true` 列归档区 `sessions-archive/`；
//!   归档区用一个临时的只读 `SessionStore` 读，索引对不上只在内存里重建，不落盘；
//! - 每行多给标题、最后活动（`frames.jsonl` 最后写入的时刻）、「本会话」「当前主导」「已归档」标记；不给 cwd（手机端没有）；
//! - 时间用本地时间、到秒、带时区偏移（与账本 `t` 同格式；电脑端是 UTC 截到秒、不带 Z）；
//! - 帧数取会话索引的行数（含第 0 帧会话头，同 FFI `listSessions`），不整份读帧；
//! - 先报一行总数，列不完时报还剩几个（电脑端只列行）。
//!
//! `soul_autonomy`（电脑端 `mcp-tools.mjs:632` 定义、`:1766` 处理）：回自主循环现在的阶段（disabled / unknown / idle /
//! autonomous）和原因，外加总开关、目标会话、阈值、今日已动次数。判定只调 [`crate::autonomy`] 的公开函数
//! （`load`、`resolve_target`、`decide`、`utc_date`），不写计数文件。
//! - 用户在不在只认运行时上报的活动时间；那张表在 soul-ffi 的内存里，工具侧拿不到 —— 照电脑端 MCP 侧的老规矩当「拿不到」，
//!   所以开关开着、目标也解析得出时，这里如实回 unknown（拿不到真值就不动），永远判不出 autonomous。
//!
//! 手机端偏离：
//! - 不收电脑端已废弃的 `session`、`ignore` 参数；
//! - 设置读 `config/app.json` 的 `autonomy`，与 soul-ffi `p4.rs` 的 `autonomy_settings_of` 同一口径（没有或坏了按默认）。
//!   soul-core 里还没有这个读取函数，暂时在本文件里只读一份（[`read_settings`]），待挪进 `autonomy`；
//! - 执行通道（模型配好没有）工具侧看不到：本回合正在用模型，按可用往下判，输出里写明；
//! - 运行时另有三道闸：整体只读不跑心跳（工具看得到，直接报）；App 在前台不动、目标会话正忙不动（工具看不到，写进提示）；
//! - 多报安静时段（现在在不在时段内）、上次自主、上次投递尝试和连续失败次数（失败原因先脱敏）；
//! - 回 unknown 只因为拿不到活动时间时，多一行「假如他已静默满 N 分钟」的判定，看预算、安静时段、退避会不会拦；
//! - 不报电脑端的「配置快照时刻」和「两个进程」那条提示（手机端只有一个进程）；阶段是 autonomous 时附 prompt 的分支用不上，不带。
//!
//! 主会话要在 `tools/mod.rs` 里加 `pub mod sessions;`，并在 `ToolRegistry::standard()` 里注册：
//! `r.register(Arc::new(sessions::SoulSessions)); r.register(Arc::new(sessions::SoulAutonomy));`

use chrono::{Local, SecondsFormat, Timelike};
use futures_util::future::BoxFuture;
use serde_json::{Value, json};

use super::{Tool, ToolCtx, ToolEnv, ToolOutput};
use crate::autonomy::{self, PhaseKind, Settings, Target};
use crate::capability::Level;
use crate::paths::Paths;
use crate::redact::redact_before_persist;
use crate::session::frame::now_ms;
use crate::session::{SessionMeta, SessionStore};

/// `soul_sessions` 的默认条数。
const SESSIONS_DEFAULT_LIMIT: u64 = 20;
/// `soul_sessions` 一次最多列几个。
const SESSIONS_MAX_LIMIT: u64 = 100;
/// 标题最多显示几个字。
const TITLE_CHARS: usize = 80;
/// 上次投递失败的原因最多显示几个字（电脑端目标解析原因截 160）。
const REASON_CHARS: usize = 160;

/// 毫秒时间戳 → 本地时间（RFC 3339，到秒，带时区偏移），与账本 `t` 同格式。
fn local_iso(ms: u64) -> String {
    chrono::DateTime::from_timestamp_millis(ms as i64)
        .map(|d| d.with_timezone(&Local).to_rfc3339_opts(SecondsFormat::Secs, false))
        .unwrap_or_else(|| "（时间不详）".to_string())
}

/// `limit`：整数、正小数、数字字符串都认；缺省 20，夹在 1..=100。
fn limit_of(args: &Value) -> usize {
    let n = match args.get("limit") {
        Some(Value::Number(n)) => n.as_u64().or_else(|| n.as_f64().filter(|f| f.is_finite() && *f >= 1.0).map(|f| f as u64)),
        Some(Value::String(s)) => s.trim().parse::<u64>().ok(),
        _ => None,
    };
    n.unwrap_or(SESSIONS_DEFAULT_LIMIT).clamp(1, SESSIONS_MAX_LIMIT) as usize
}

/// `archived`：布尔，或字符串 `"true"`；缺省 false（只列活动区）。
fn archived_of(args: &Value) -> bool {
    match args.get("archived") {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => s.trim().eq_ignore_ascii_case("true"),
        _ => false,
    }
}

fn session_line(m: &SessionMeta, archived: bool, me: &str, lead_actor: Option<&str>) -> String {
    let title = match m.title.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        Some(t) => {
            let mut s: String = t.chars().take(TITLE_CHARS).map(|c| if c == '\n' || c == '\r' { ' ' } else { c }).collect();
            if t.chars().count() > TITLE_CHARS {
                s.push('…');
            }
            s
        }
        None => "（无标题）".to_string(),
    };
    let mut marks = String::new();
    if archived {
        marks.push_str("  [已归档]");
    }
    if lead_actor.is_some_and(|a| a.eq_ignore_ascii_case(&m.actor_uuid)) {
        marks.push_str("  [当前主导]");
    }
    if m.id == me {
        marks.push_str("  ← 本会话");
    }
    format!("{}  「{title}」  {} 帧  创建 {}  最后活动 {}{marks}", m.id, m.frames, local_iso(m.created_ms), local_iso(m.updated_ms))
}

pub struct SoulSessions;
impl Tool for SoulSessions {
    fn name(&self) -> &'static str {
        "soul_sessions"
    }
    fn description(&self) -> &'static str {
        "列出会话（只读）：id、标题、帧数、创建时间、最后活动，最近活动的在前，并标出本会话和当前主导所在的会话。limit 默认 20、最多 100；archived=true 列归档区（默认只列活动区）。"
    }
    fn parameters(&self) -> Value {
        json!({"type": "object", "properties": {
            "limit": {"type": "integer", "minimum": 1, "maximum": SESSIONS_MAX_LIMIT, "description": "最多列几个（默认 20，最多 100）"},
            "archived": {"type": "boolean", "description": "true 列归档区；默认 false，只列活动区"}
        }})
    }
    fn level(&self) -> Level {
        Level::L1
    }
    fn parallel_safe(&self, _: &Value) -> bool {
        true
    }
    fn read_only_ok(&self, _: &Value) -> bool {
        true
    }
    fn run<'a>(&'a self, args: &'a Value, ctx: &'a ToolCtx<'a>) -> BoxFuture<'a, ToolOutput> {
        Box::pin(async move {
            let limit = limit_of(args);
            let archived = archived_of(args);
            let listed = if archived {
                // 归档区：只读查看，索引对不上也只在内存里重建，不替运行时落盘
                let store = SessionStore::archive(ctx.env.paths.clone());
                store.set_read_only(true);
                store.list()
            } else {
                ctx.env.sessions.list()
            };
            let all = match listed {
                Ok(v) => v,
                Err(e) => return ToolOutput::fail(format!("读会话列表失败：{e}")),
            };
            if all.is_empty() {
                return ToolOutput::ok(if archived { "归档区里没有会话" } else { "还没有任何会话" });
            }
            let lead_actor = ctx.env.ledger().current_lead().and_then(|e| e.actor_session.clone());
            let area = if archived { "归档区" } else { "活动区" };
            let mut out = vec![format!("{area}共 {} 个会话，最近活动的在前：", all.len())];
            out.extend(all.iter().take(limit).map(|m| session_line(m, archived, ctx.session_id, lead_actor.as_deref())));
            if all.len() > limit {
                out.push(format!("还有 {} 个没列出：放大 limit（最多 {SESSIONS_MAX_LIMIT}）。", all.len() - limit));
            }
            ToolOutput::ok(out.join("\n"))
        })
    }
}

/// 自主设置：与 soul-ffi `autonomy_settings_of` 同一口径 —— 读 `config/app.json` 的 `autonomy`，没有或坏了按默认。
/// 返回设置和它的来源说明。soul-core 里还没有这个读取函数（见文件头）。
fn read_settings(paths: &Paths) -> (Settings, &'static str) {
    let Ok(bytes) = std::fs::read(paths.config().join("app.json")) else {
        return (Settings::default(), "默认（还没设置过：没有 config/app.json）");
    };
    let Ok(app) = serde_json::from_slice::<Value>(&bytes) else {
        return (Settings::default(), "默认（config/app.json 解析不了，运行时同样按默认）");
    };
    match app.get("autonomy") {
        None | Some(Value::Null) => (Settings::default(), "默认（config/app.json 里还没有自主设置）"),
        Some(v) => match serde_json::from_value::<Settings>(v.clone()) {
            Ok(s) => (s, "config/app.json"),
            Err(_) => (Settings::default(), "默认（config/app.json 里的自主设置读不了，运行时同样按默认）"),
        },
    }
}

fn phase_name(p: PhaseKind) -> &'static str {
    match p {
        PhaseKind::Disabled => "disabled",
        PhaseKind::Unknown => "unknown",
        PhaseKind::Idle => "idle",
        PhaseKind::Autonomous => "autonomous",
    }
}

/// 现在在不在安静时段：与 `autonomy::decide` 第 ⑥ 步同一口径（`[起, 止)`，本地小时，跨午夜也对；起 = 止 表示整天）。
fn in_quiet(start: u8, end: u8, hour: u32) -> bool {
    let (a, b) = (u32::from(start), u32::from(end));
    if a < b { (a..b).contains(&hour) } else { !(b..a).contains(&hour) }
}

fn target_line(t: &Target, me: &str) -> String {
    let mode = if t.source == "config" { "固定（设置里的目标会话）" } else { "跟随当前 lead（动态）" };
    match &t.session_id {
        Some(sid) => format!("目标: {mode} → {sid}（{}）{}", t.why, if sid == me { "  ← 本会话" } else { "" }),
        None => format!("目标: {mode} → 解析不出：{} → 不下发", t.why),
    }
}

/// 拼出 `soul_autonomy` 的回执（`now` 毫秒、`hour` 本地小时由调用方给，测试可以固定）。只读。
fn report(env: &ToolEnv, me: &str, now: u64, hour: u32) -> String {
    let (settings, source) = read_settings(&env.paths);
    let state = autonomy::load(&env.paths);
    let target = {
        let ledger = env.ledger();
        autonomy::resolve_target(&settings, &env.sessions, &ledger)
    };
    // 执行通道工具侧看不到：本回合正在用模型，按可用往下判。活动时间拿不到（None），所以判不出 autonomous。
    let d = autonomy::decide(now, hour, &state, &settings, Ok(()), &target, None);
    let should = if env.whole_read_only {
        "不动 —— 整体只读，运行时不跑心跳".to_string()
    } else {
        match d.phase {
            PhaseKind::Disabled => "不动 —— 总开关关闭".to_string(),
            PhaseKind::Unknown => "不动 —— 拿不到真值就不动".to_string(),
            PhaseKind::Idle => format!("不动 —— {}", d.reason),
            PhaseKind::Autonomous => format!("该动 —— {}", d.reason),
        }
    };
    let need = settings.idle_threshold_minutes.saturating_add(settings.warmup_minutes);
    let mut lines = vec![
        format!("阶段: {}", phase_name(d.phase)),
        format!("原因: {}", d.reason),
        format!("该不该自己动: {should}"),
        format!("总开关: {}", if settings.enabled { "开" } else { "关" }),
        target_line(&target, me),
        "宿主上报: 拿不到（UNKNOWN，不动）：用户最后活动时间只在运行时内存里，工具侧看不到".to_string(),
    ];
    // 只因为拿不到活动时间才回 unknown 时：假如人已经离开够久，后面的闸门（预算、安静时段、退避）会不会拦
    if d.phase == PhaseKind::Unknown && d.target.is_some() {
        let h = autonomy::decide(now, hour, &state, &settings, Ok(()), &target, Some(f64::from(need)));
        let verdict = if h.phase == PhaseKind::Autonomous {
            "autonomous（预算、安静时段、退避都放行）".to_string()
        } else {
            format!("{}（{}）", phase_name(h.phase), h.reason)
        };
        lines.push(format!("假如他已静默满 {need} 分钟: {verdict}"));
    }
    lines.push(format!("阈值: {} 分钟（另加预热 {} 分钟，静默满 {need} 分钟才动）", settings.idle_threshold_minutes, settings.warmup_minutes));
    let today = autonomy::utc_date(now);
    let file_date = state.runs_today_date.as_deref();
    let used = if file_date == Some(today.as_str()) { state.runs_today } else { 0 };
    let stale = match file_date {
        Some(day) if day != today => format!("（文件里最后一次写的是 {day} 的 {} 次）", state.runs_today),
        _ => String::new(),
    };
    lines.push(format!("今日已动: {used} / {}（按 UTC 换日）{stale}", settings.max_runs_per_day));
    lines.push(match settings.quiet_hours {
        None => "安静时段: 不设".to_string(),
        Some((a, b)) => {
            let now_in = if in_quiet(a, b, hour) { "在时段内，不动" } else { "不在时段内" };
            format!("安静时段: {a}-{b} 点（本地小时；现在 {hour} 点，{now_in}）")
        }
    });
    lines.push(format!("上次自主: {}", state.last_autonomous_at.as_deref().unwrap_or("还没有")));
    if let Some(a) = &state.last_attempt {
        let reason: String = redact_before_persist(&a.reason).chars().take(REASON_CHARS).collect();
        let detail = if reason.trim().is_empty() { a.stage.clone() } else { format!("{}：{reason}", a.stage) };
        lines.push(format!("上次投递尝试: {} {}（{detail}），连续失败 {} 次", a.at, a.outcome, state.fail_streak));
    }
    lines.push(format!("设置来源: {source}"));
    lines.push("执行通道: 工具侧看不到；本回合正在用模型，按可用往下判".to_string());
    lines.push(format!("判定时刻: {}", local_iso(now)));
    if env.whole_read_only {
        lines.push("整体只读: 是（运行时不跑心跳，自主不会动）".to_string());
    }
    lines.push("★ 运行时另有两道闸工具侧看不到：App 在前台（人在场）不动；目标会话正有回合在跑或正在换气不动。".to_string());
    lines.join("\n")
}

pub struct SoulAutonomy;
impl Tool for SoulAutonomy {
    fn name(&self) -> &'static str {
        "soul_autonomy"
    }
    fn description(&self) -> &'static str {
        "自主循环状态（只读）：现在该不该自己动、为什么。回阶段（disabled / unknown / idle / autonomous）和原因，外加总开关、目标会话、安静时段、今日已动次数。★ 用户在不在要看运行时上报的活动时间，工具侧拿不到 —— 开关开着、目标也解析得出时这里如实回 unknown（拿不到真值就不动）。"
    }
    fn parameters(&self) -> Value {
        json!({"type": "object", "properties": {}})
    }
    fn level(&self) -> Level {
        Level::L1
    }
    fn parallel_safe(&self, _: &Value) -> bool {
        true
    }
    fn read_only_ok(&self, _: &Value) -> bool {
        true
    }
    fn run<'a>(&'a self, _args: &'a Value, ctx: &'a ToolCtx<'a>) -> BoxFuture<'a, ToolOutput> {
        Box::pin(async move { ToolOutput::ok(report(ctx.env, ctx.session_id, now_ms(), Local::now().hour())) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::io::NullIo;
    use crate::agent::tail::NoteSink;
    use crate::ledger::AppendRequest;
    use crate::session::FrameType;
    use crate::tools::files::tests::env;
    use serde_json::Map;
    use std::fs;
    use tokio_util::sync::CancellationToken;

    const ME: &str = "s_0123456789abcdef";
    const NOW: u64 = 1_765_000_000_000; // 2025-12-06T05:46:40Z

    async fn call(tool: &dyn Tool, env: &ToolEnv, me: &str, args: Value) -> ToolOutput {
        let (io, notes, cancel) = (NullIo, NoteSink::default(), CancellationToken::new());
        let ctx = ToolCtx { session_id: me, call_id: "c", env, io: &io, notes: &notes, cancel: &cancel, approved: false };
        tool.run(&args, &ctx).await
    }

    fn say(env: &ToolEnv, sid: &str, text: &str) {
        let mut m = Map::new();
        m.insert("text".into(), json!(text));
        env.sessions.append(sid, FrameType::User, m).unwrap();
    }

    fn write_settings(env: &ToolEnv, s: &Settings) {
        fs::create_dir_all(env.paths.config()).unwrap();
        fs::write(env.paths.config().join("app.json"), json!({"autonomy": s}).to_string()).unwrap();
    }

    /// 两个工具都是只读：L1、可并发、整体只读时可用。
    #[test]
    fn both_tools_are_read_only_l1() {
        for t in [&SoulSessions as &dyn Tool, &SoulAutonomy] {
            let args = json!({});
            assert_eq!(t.level(), Level::L1, "{}", t.name());
            assert_eq!(t.call_level(&args), Level::L1, "{}", t.name());
            assert!(t.parallel_safe(&args) && t.read_only_ok(&args), "{}", t.name());
        }
    }

    /// 会话列表：空、正常（标题、帧数、时间、本会话与当前主导标记）、limit 边界、归档区分开列且只读查看。
    #[tokio::test]
    async fn sessions_list_limit_marks_and_archive() {
        let (_d, env) = env();
        let r = call(&SoulSessions, &env, ME, json!({})).await;
        assert!(r.ok && r.content == "还没有任何会话", "{r:?}");
        let r = call(&SoulSessions, &env, ME, json!({"archived": true})).await;
        assert!(r.ok && r.content == "归档区里没有会话", "{r:?}");

        let a = env.sessions.create(Some("架构讨论")).unwrap();
        let b = env.sessions.create(None).unwrap();
        let c = env.sessions.create(Some("第三个")).unwrap();
        say(&env, &a.id, "你好");
        say(&env, &a.id, "再说一句");
        // b 所在的会话是当前主导
        let row = |ty: &str, text: &str, reference: Option<&str>| AppendRequest {
            entry_type: ty.into(),
            text: text.into(),
            session_id: Some(b.actor_uuid.clone()),
            reference: reference.map(str::to_string),
            ..Default::default()
        };
        env.ledger().append(row("fact", "垫一行", None)).unwrap();
        env.ledger().append(row("lead", "第 2 代主导", Some("墨:1"))).unwrap();

        let r = call(&SoulSessions, &env, &c.id, json!({})).await;
        assert!(r.ok, "{r:?}");
        let lines: Vec<&str> = r.content.lines().collect();
        assert!(lines[0].starts_with("活动区共 3 个会话"), "{}", r.content);
        assert_eq!(lines.len(), 4, "{}", r.content);
        let find = |id: &str| lines.iter().find(|l| l.starts_with(id)).copied().unwrap_or_else(|| panic!("没列出 {id}：{}", r.content));
        let la = find(a.id.as_str());
        assert!(la.contains("「架构讨论」") && la.contains("  3 帧  ") && la.contains("创建 ") && la.contains("最后活动 "), "{la}");
        assert!(!la.contains("[当前主导]") && !la.contains("本会话"), "{la}");
        let lb = find(b.id.as_str());
        assert!(lb.contains("「（无标题）」") && lb.contains("[当前主导]"), "{lb}");
        let lc = find(c.id.as_str());
        assert!(lc.contains("← 本会话"), "{lc}");
        assert!(!r.content.contains("[已归档]"));

        // limit 边界：1；0 当 1；超上限按上限；数字字符串也认
        for (limit, shown) in [(json!(1), 1), (json!(0), 1), (json!(1000), 3), (json!("2"), 2), (json!(-3), 3), (json!(2.0), 2)] {
            let r = call(&SoulSessions, &env, ME, json!({"limit": limit})).await;
            let rows = r.content.lines().filter(|l| l.starts_with("s_")).count();
            assert_eq!(rows, shown, "limit={limit}：{}", r.content);
            assert_eq!(r.content.contains(&format!("还有 {} 个没列出", 3 - shown)), shown < 3, "limit={limit}：{}", r.content);
        }

        // 归档区：分开列、带标记；索引对不上也不替它落盘
        let archive = SessionStore::archive(env.paths.clone());
        let old = archive.create(Some("旧会话")).unwrap();
        let idx = archive.dir(&old.id).unwrap().join("index.jsonl");
        fs::remove_file(&idx).unwrap();
        let r = call(&SoulSessions, &env, ME, json!({"archived": true})).await;
        assert!(r.ok && r.content.starts_with("归档区共 1 个会话"), "{r:?}");
        let line = r.content.lines().find(|l| l.starts_with(&old.id)).unwrap();
        assert!(line.contains("「旧会话」") && line.contains("  1 帧  ") && line.contains("[已归档]"), "{line}");
        assert!(!idx.exists(), "只读查看不重写归档区的索引");
        assert!(!call(&SoulSessions, &env, ME, json!({})).await.content.contains(&old.id), "活动区不列归档的会话");
    }

    /// 什么都没设：按默认（总开关关）回 disabled；不写计数文件、不建设置文件。
    #[tokio::test]
    async fn autonomy_defaults_disabled_and_writes_nothing() {
        let (_d, env) = env();
        let r = call(&SoulAutonomy, &env, ME, json!({})).await;
        assert!(r.ok, "{r:?}");
        let c = &r.content;
        assert!(c.starts_with("阶段: disabled\n原因: 总开关关闭\n该不该自己动: 不动 —— 总开关关闭"), "{c}");
        assert!(c.contains("总开关: 关") && c.contains("设置来源: 默认（还没设置过"), "{c}");
        assert!(c.contains("安静时段: 不设") && c.contains("今日已动: 0 / 8") && c.contains("上次自主: 还没有"), "{c}");
        assert!(c.contains("目标: 跟随当前 lead（动态） → 解析不出：还没有本机 lead"), "{c}");
        assert!(!c.contains("假如") && !c.contains("上次投递尝试"), "{c}");
        assert!(!env.paths.hub().join("heartbeat").join("autonomy.json").exists());
        assert!(!env.paths.config().join("app.json").exists());
    }

    /// 开着、目标在：拿不到活动时间，如实回 unknown；「假如」那行看预算、安静时段、退避；失败原因先脱敏。
    #[test]
    fn autonomy_unknown_without_activity_and_what_if() {
        let (_d, env) = env();
        let sid = env.sessions.create(Some("主会话")).unwrap().id;
        write_settings(&env, &Settings { enabled: true, target_session: Some(sid.clone()), quiet_hours: Some((22, 7)), ..Default::default() });
        let c = report(&env, &sid, NOW, 12);
        assert!(c.starts_with("阶段: unknown\n原因: 拿不到该会话上报的活跃时间（UNKNOWN，不动）\n该不该自己动: 不动 —— 拿不到真值就不动"), "{c}");
        assert!(c.contains("总开关: 开") && c.contains("设置来源: config/app.json"), "{c}");
        assert!(c.contains(&format!("目标: 固定（设置里的目标会话） → {sid}（设置里固定的目标会话）  ← 本会话")), "{c}");
        assert!(c.contains("安静时段: 22-7 点（本地小时；现在 12 点，不在时段内）"), "{c}");
        assert!(c.contains("假如他已静默满 20 分钟: autonomous（预算、安静时段、退避都放行）"), "{c}");
        // 安静时段里
        let c = report(&env, &sid, NOW, 23);
        assert!(c.contains("现在 23 点，在时段内，不动") && c.contains("假如他已静默满 20 分钟: idle（安静时段 22-7 点）"), "{c}");
        // 今天的预算用完了
        let full = autonomy::State { runs_today: 8, runs_today_date: Some(autonomy::utc_date(NOW)), ..Default::default() };
        autonomy::save(&env.paths, &full).unwrap();
        let c = report(&env, &sid, NOW, 12);
        assert!(c.contains("今日已动: 8 / 8（按 UTC 换日）\n") && c.contains("预算用尽"), "{c}");
        // 文件里是前一天的计数：今天按 0 算，并注明
        let stale = autonomy::State { runs_today: 5, runs_today_date: Some("2025-12-05".into()), ..Default::default() };
        autonomy::save(&env.paths, &stale).unwrap();
        let c = report(&env, &sid, NOW, 12);
        assert!(c.contains("今日已动: 0 / 8（按 UTC 换日）（文件里最后一次写的是 2025-12-05 的 5 次）"), "{c}");
        // 刚失败过一次：退避；失败原因里的密钥遮掉
        let mut st = autonomy::State::default();
        autonomy::record_attempt(&mut st, NOW - 30_000, "failed", "turn", "网络断了 sk-FAKEtestkey0123456789", Some(sid.as_str()), Some("config"));
        autonomy::save(&env.paths, &st).unwrap();
        let c = report(&env, &sid, NOW, 12);
        assert!(c.contains("上次投递尝试: ") && c.contains("failed（turn：网络断了 sk-***），连续失败 1 次"), "{c}");
        assert!(c.contains("假如他已静默满 20 分钟: idle（上次投递失败，退避 120 秒）"), "{c}");
        assert!(!c.contains("FAKEtestkey0123456789"), "{c}");
    }

    /// 设置坏了按默认（同运行时口径）；固定目标不存在、跟随 lead 解析不出：unknown，不下发，不报「假如」。
    #[test]
    fn autonomy_bad_settings_and_unresolved_target() {
        let (_d, env) = env();
        fs::create_dir_all(env.paths.config()).unwrap();
        fs::write(env.paths.config().join("app.json"), b"{ not json").unwrap();
        let c = report(&env, ME, NOW, 12);
        assert!(c.starts_with("阶段: disabled") && c.contains("设置来源: 默认（config/app.json 解析不了"), "{c}");
        fs::write(env.paths.config().join("app.json"), json!({"autonomy": {"enabled": "yes"}}).to_string()).unwrap();
        let c = report(&env, ME, NOW, 12);
        assert!(c.starts_with("阶段: disabled") && c.contains("自主设置读不了"), "{c}");
        fs::write(env.paths.config().join("app.json"), json!({"ledgerName": "墨"}).to_string()).unwrap();
        assert!(report(&env, ME, NOW, 12).contains("设置来源: 默认（config/app.json 里还没有自主设置）"));

        write_settings(&env, &Settings { enabled: true, target_session: Some("s_00000000000000ff".into()), ..Default::default() });
        let c = report(&env, ME, NOW, 12);
        assert!(c.starts_with("阶段: unknown") && c.contains("固定的目标会话 s_00000000000000ff 不存在") && c.contains("不下发"), "{c}");
        assert!(!c.contains("假如"), "{c}");

        write_settings(&env, &Settings { enabled: true, ..Default::default() });
        let c = report(&env, ME, NOW, 12);
        assert!(c.starts_with("阶段: unknown") && c.contains("跟随当前 lead（动态） → 解析不出：还没有本机 lead"), "{c}");
        assert!(!c.contains("假如"), "{c}");
    }

    /// 整体只读：运行时不跑心跳，直接说不动。
    #[tokio::test]
    async fn autonomy_whole_read_only_says_no() {
        let (_d, mut env) = env();
        env.whole_read_only = true;
        let r = call(&SoulAutonomy, &env, ME, json!({})).await;
        assert!(r.ok && r.content.contains("该不该自己动: 不动 —— 整体只读") && r.content.contains("整体只读: 是"), "{r:?}");
    }

    /// 安静时段的判定与 `autonomy::decide` 同一口径（含跨午夜、起 = 止）。
    #[test]
    fn quiet_hours_same_rule_as_decide() {
        let t = Target { session_id: Some("s".into()), source: "config", why: String::new() };
        for (a, b) in [(22u8, 7u8), (9, 17), (0, 0), (5, 5), (23, 0)] {
            let s = Settings { enabled: true, quiet_hours: Some((a, b)), ..Default::default() };
            for h in 0..24 {
                let d = autonomy::decide(NOW, h, &autonomy::State::default(), &s, Ok(()), &t, Some(30.0));
                assert_eq!(in_quiet(a, b, h), d.reason.contains("安静时段"), "{a}-{b}，{h} 点");
            }
        }
    }
}
