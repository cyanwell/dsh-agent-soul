//! 自省类只读工具：`soul_persona`（人格层全文）、`soul_context`（时间 / 空闲 / 上下文水位）、
//! `soul_echo_stats`（回声索引自检）。三个都登记 L1、可并发、整体只读时也能用，一个字节都不写。
//!
//! 对应电脑端 AgentSoul 2.6.1（`8dd2015`）`src/adapters/mcp-tools.mjs` 的同名工具（完整性-内核 T-33、T-35、T-43）。
//!
//! 主会话要在 `tools/mod.rs` 里加 `pub mod introspect;`，并在 `ToolRegistry::standard()` 里加：
//! `r.register(Arc::new(introspect::SoulPersona)); r.register(Arc::new(introspect::SoulContext)); r.register(Arc::new(introspect::SoulEchoStats));`
//!
//! ## soul_persona（电脑端 `persona/layer.mjs` 的 `PersonaLayer`：按配置装一组文件，分 core / work / context 三档，超 80000B 从最可换的裁）
//! - 手机端的人格层就是自我层：`hub/SELF.md` 由 `SELF.src.md` + `USER.md` + `MEMORY.md` 装配（`echo/self_asm.rs`），
//!   引擎每个回合开头读一次，拼进 system 的 ① persona。这里先回引擎拼进去的原文，再回各层字节数、
//!   SELF.md 和源文件是否一致、预算 12288B。
//! - 原文和引擎是同一个函数算的：`persona::persona_text(paths, &persona::ledger_name(paths))`（soul-ffi 的
//!   `turns::persona` 就是转调它）。SELF.md 为空时是内置默认人格，末尾那句账本展示名提示也在里面。
//! - 没有分档，也不按层裁：超预算整份判 error、不截断，旧的 SELF.md 照用；拼上下文时 persona 也不参与预算裁剪。
//!   所以「裁剪记录」写的是这两件事，不会出现「裁掉了某一层」。
//! - 输出先过一遍写前脱敏（`redact_before_persist`）：工具结果会落进会话帧，自我层里万一有密钥，不跟着落盘，并提示去删。
//!
//! ## soul_context（电脑端 `organs/context.mjs`）
//! - 参数同电脑端：`session`、`persona`、`windowTokens`（默认 1048576）。不给 session 时取调用者自己这个会话
//!   （手机端一定拿得到；电脑端的 MCP 腿拿不到，才退回「最近写过的那条」）。
//! - 水位是手机端自算：从最近的 summary 帧起逐帧估算（`agent/window.rs` 的 `window_usage`，分段估算口径，同「体征」页），
//!   不是电脑端的「宿主 pressureTokens」，手机端没有外部宿主。没乘本进程的校准因子（工具拿不到回合循环）。
//! - 工具拿不到当前模型，窗口只取参数或默认值，输出里写明「取自参数 / 默认」；水位线用默认 45% / 60% / 80%
//!   （同电脑端；换气设置里改过的线这里看不到）。
//! - 比电脑端多两行：用户上次说话是多久以前（最后一条 user 帧）、这次和上一次用户发言相隔多久。
//! - 比电脑端严：session 格式不对、会话不存在、windowTokens 不是正数都直接报错（电脑端照样算一个数出来）；
//!   windowTokens 夹在 1024–16777216，小于 1 当没给（同电脑端 `Number(x) || 默认`）。已归档的会话也能查（只读）。
//!
//! ## soul_echo_stats（电脑端查 SQLite 里的 ECHO v9 表：words / summaries 计数、FTS 对齐、构建审计）
//! - 手机端的 ECHO 是 `echo/ngram.rs` 的 2-gram 分片索引：按来源（会话 / 账本 / 书房）回分片数、单元数、游标、覆盖范围。
//! - `deep` 默认 true（电脑端默认 false）：手机端索引小，逐个分片读文件算 sha256、数单元，再查孤儿分片、
//!   没进索引的尾帧 / 账本行、已删 / 已归档会话留下的来源、悬着的两阶段回执。`deep: false` 只读 meta.json。
//! - 只读核对，不重建（重建由心跳 S2 做）；列会话用只读的 SessionStore，会话索引对不上时也只在内存里算。
//! - 索引不存在回 `available:false` + `ECHO_INDEX_MISSING`（不抛、不冒充「0 条」）；meta.json 坏了回
//!   `ECHO_META_CORRUPT`（`ngram::load_meta` 遇到坏文件会静默当成空索引，所以这里自己读、自己解析）。
//! - 分片路径的拼法同 `ngram` 里私有的 `shard_path`（doctor 的 index 检查也是这样拼的）；meta 里的来源名、分片名
//!   不是简单名字（含路径分隔符或 `..`）的不读，记为 badName。

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::LazyLock;

use chrono::Datelike;
use futures_util::future::BoxFuture;
use regex::Regex;
use serde_json::{Value, json};

use super::{Tool, ToolCtx, ToolOutput, arg_str};
use crate::agent::context::sha256_hex;
use crate::agent::window::{self, Watermarks, usage_ratio, window_usage};
use crate::capability::Level;
use crate::compact::estimate_segmented_tokens;
use crate::echo::ngram;
use crate::echo::self_asm::{self, SELF_BUDGET_BYTES};
use crate::paths::Paths;
use crate::persona;
use crate::redact::redact_before_persist;
use crate::session::SessionStore;
use crate::session::frame::{is_session_id, now_ms};

/// 只读的会话区与归档区：列会话、读帧时索引对不上也只在内存里算，不落盘。
fn ro_stores(paths: &Paths) -> (SessionStore, SessionStore) {
    let live = SessionStore::new(paths.clone());
    live.set_read_only(true);
    let archive = SessionStore::archive(paths.clone());
    archive.set_read_only(true);
    (live, archive)
}

// —— soul_persona ——

/// 自我层的源文件，顺序同 `self_asm::render`。
const SELF_LAYERS: [(&str, &str); 3] = [("SELF.src.md", "自我源"), ("USER.md", "关于他"), ("MEMORY.md", "热记忆")];

/// 与 `self_asm` 去 HTML 注释的规则相同（那边是私有的）；这里只用来判断一层有没有被拼进去。
static HTML_COMMENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<!--.*?-->").expect("合法正则"));

fn persona_report(paths: &Paths) -> String {
    let hub = paths.hub();
    let current = fs::read_to_string(hub.join("SELF.md")).ok();
    let rendered = self_asm::render(paths);
    let in_use = current.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let mut out = Vec::new();
    // 引擎这一轮拼进 system 的原文（同一个函数），落进会话帧前先脱敏
    let body = persona::persona_text(paths, &persona::ledger_name(paths));
    let shown = redact_before_persist(&body);
    let redacted = shown != body;
    out.push(shown);
    out.push(String::new());
    out.push("---".into());
    if in_use.is_none() {
        out.push("hub/SELF.md 还没装配或是空的，上面是引擎内置的默认人格（写在程序里，不在数据目录）。".into());
    }
    out.push("分层（hub/SELF.md 由下面几层按顺序装配；HTML 注释去掉，空层不拼）：".into());
    let mut layers = 0;
    for (file, label) in SELF_LAYERS {
        out.push(match fs::read_to_string(hub.join(file)) {
            Err(_) => format!("  · {file}（{label}）：没有这个文件"),
            Ok(raw) if HTML_COMMENT.replace_all(&raw, "").trim().is_empty() => {
                format!("  · {file}（{label}）：{}B，去掉注释后是空的，没拼进去", raw.len())
            }
            Ok(raw) => {
                layers += 1;
                format!("  · {file}（{label}）：{}B", raw.len())
            }
        });
    }
    let used = current.as_deref().map(str::len).unwrap_or(0);
    out.push(format!("已装 {layers} 层，SELF.md {used}B / 预算 {SELF_BUDGET_BYTES}B"));
    let over = rendered.len() > SELF_BUDGET_BYTES;
    if over {
        let which = if in_use.is_some() { "（这一轮用的就是它）" } else { "（还没装好过，所以这一轮用默认人格）" };
        out.push(format!(
            "⚠ 源文件这一版装配后 {}B，超过预算 {SELF_BUDGET_BYTES}B：心跳判 error、不截断，SELF.md 保持上一次装好的样子{which}。",
            rendered.len()
        ));
        out.push("裁剪记录：源文件这一版整份没装进来（超预算），不是裁掉了某一层；把三份源文件精简到预算以内，下次心跳就会换上。".into());
    } else {
        out.push(match current.as_deref() {
            None => format!("SELF.md 还没装配（心跳 S3 会装配，预计 {}B）。", rendered.len()),
            Some(s) if s == rendered.as_str() => "SELF.md 和源文件一致。".to_string(),
            Some(_) => "SELF.md 落后于源文件（源文件改过，下次心跳 S3 重新装配）；这一轮用的是现在这份 SELF.md。".to_string(),
        });
        out.push(
            "裁剪记录：没有被裁掉的层。手机端的自我层不按层裁（超预算整份不换，不会只装进去一半）；拼上下文时人格层也不参与预算裁剪（超了先裁背景素材、本轮时空、最老的整轮历史）。"
                .into(),
        );
    }
    if redacted {
        out.push("⚠ 自我层里有疑似密钥（上面已遮成 ***）：它们会随人格进每一轮的上下文，请从 SELF.src.md / USER.md / MEMORY.md 里删掉。".into());
    }
    out.push("（上面的原文和引擎拼 system 时用的是同一个函数，末尾那句是账本展示名的提示；人格在每个回合开头读一次，回合中途重装配或改账本名要到下一轮才生效。）".into());
    out.join("\n")
}

pub struct SoulPersona;
impl Tool for SoulPersona {
    fn name(&self) -> &'static str {
        "soul_persona"
    }
    fn description(&self) -> &'static str {
        "取当前人格层全文（分层 + 裁剪记录），只读。手机端的人格层就是自我层：hub/SELF.md 由 SELF.src.md（自我源）、USER.md（关于他）、MEMORY.md（热记忆）装配，每个回合开头拼进 system。先回引擎拼进去的原文（没装配时是默认人格，末尾含账本展示名提示），再回各层字节数、和源文件是否一致、12288 字节预算；超预算时整份不换（不按层裁），会写明。"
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
        Box::pin(async move { ToolOutput::ok(persona_report(&ctx.env.paths)) })
    }
}

// —— soul_context ——

pub const DEFAULT_WINDOW_TOKENS: u64 = 1_048_576;
pub const MIN_WINDOW_TOKENS: u64 = 1024;
pub const MAX_WINDOW_TOKENS: u64 = 16_777_216;

/// 窗口取多少、取自哪里。没给、给了小于 1 的数都按默认（同电脑端 `Number(x) || 默认`）；负数、非数字报错。
fn parse_window(args: &Value) -> Result<(u64, String), String> {
    let default = || (DEFAULT_WINDOW_TOKENS, "取自默认：工具拿不到当前模型，要按真实窗口算请传 windowTokens".to_string());
    let raw = match args.get("windowTokens") {
        None | Some(Value::Null) => return Ok(default()),
        Some(v) => v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse::<f64>().ok())).ok_or_else(|| format!("windowTokens 要是正数（收到 {v}）"))?,
    };
    if !raw.is_finite() || raw < 0.0 {
        return Err(format!("windowTokens 要是正数（收到 {raw}）"));
    }
    if raw < 1.0 {
        return Ok(default());
    }
    let floored = raw.floor();
    let w = (floored as u64).clamp(MIN_WINDOW_TOKENS, MAX_WINDOW_TOKENS);
    if (MIN_WINDOW_TOKENS as f64..=MAX_WINDOW_TOKENS as f64).contains(&floored) {
        Ok((w, "取自参数 windowTokens".to_string()))
    } else {
        Ok((w, format!("取自参数 windowTokens：{raw} 超出 {MIN_WINDOW_TOKENS}–{MAX_WINDOW_TOKENS}，已夹到 {w}")))
    }
}

/// 现在的一句话（电脑端 `nowText`）：`2026-12-09 21:30（星期三）`。
fn now_text<Tz: chrono::TimeZone>(t: &chrono::DateTime<Tz>) -> String
where
    Tz::Offset: std::fmt::Display,
{
    const WEEK: [&str; 7] = ["日", "一", "二", "三", "四", "五", "六"];
    format!("{}（星期{}）", t.format("%Y-%m-%d %H:%M"), WEEK[t.weekday().num_days_from_sunday() as usize])
}

/// 一段时长，说人话（电脑端 `idleText` 去掉「前」）。
fn span_text(ms: u64) -> String {
    if ms < 60_000 {
        return "不到 1 分钟".into();
    }
    let min = (ms as f64 / 60_000.0).round() as u64;
    if min < 60 {
        return format!("{min} 分钟");
    }
    let (h, rem) = (min / 60, min % 60);
    if h < 24 {
        return if rem > 0 { format!("{h} 小时 {rem} 分钟") } else { format!("{h} 小时") };
    }
    format!("{} 天", h / 24)
}

/// 距上次多久（电脑端 `idleText`）：不到一分钟是「刚刚」。
fn idle_text(ms: u64) -> String {
    if ms < 60_000 { "刚刚".into() } else { format!("{}前", span_text(ms)) }
}

fn fmt_k(n: u64) -> String {
    if n >= 1024 { format!("{}K", (n as f64 / 1024.0).round() as u64) } else { n.to_string() }
}

/// 三档水位的提示（电脑端 `watermarkOf`）：主位给余量；没到提示线返回 `None`。
fn watermark_text(used: u64, win: u64, wm: &Watermarks) -> Option<String> {
    if used == 0 || win == 0 {
        return None;
    }
    let mark = match wm.level(usage_ratio(used, win)) {
        window::Level::Emergency => " ★★★",
        window::Level::Alert => " ★★",
        window::Level::Warn => " ⚠",
        window::Level::Ok => return None,
    };
    let pct = used as f64 / win as f64 * 100.0;
    Some(format!("【水位】还剩 {}（用了 {pct:.1}%）{mark}", fmt_k(win.saturating_sub(used))))
}

pub struct SoulContext;
impl Tool for SoulContext {
    fn name(&self) -> &'static str {
        "soul_context"
    }
    fn description(&self) -> &'static str {
        "上下文器官（只读）：现在几点、距上次说话多久、这个会话的上下文用了多少（带三档水位）。★ 水位是安全网，不是考核 —— 过线只该触发一个动作：落盘（要紧的事写进账本）。不给 session 就算你自己这个会话。工具拿不到当前模型：窗口取 windowTokens，不给按 1048576 算，输出里会写明取自哪里。"
    }
    fn parameters(&self) -> Value {
        json!({"type": "object", "properties": {
            "session": {"type": "string", "description": "算哪个会话的上下文（s_ 加 16 位十六进制；不给就算调用者自己这个会话）"},
            "persona": {"type": "string", "description": "人格文本（按长度粗算 token 一起加进去；不给就不算它）"},
            "windowTokens": {"type": "number", "description": "窗口大小（默认 1048576；夹在 1024–16777216）"}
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
            let (win, win_from) = match parse_window(args) {
                Ok(x) => x,
                Err(e) => return ToolOutput::fail(e),
            };
            let persona = arg_str(args, "persona").unwrap_or("");
            let (live, archive) = ro_stores(&ctx.env.paths);
            let mut lines = vec![format!("现在：{}", now_text(&chrono::Local::now()))];
            // 取的是谁必须说清；显式给了 session 的不用解释（同电脑端）
            let sid = match arg_str(args, "session").map(str::trim).filter(|s| !s.is_empty()) {
                Some(raw) => {
                    let s = raw.strip_prefix("session-").unwrap_or(raw);
                    if !is_session_id(s) {
                        return ToolOutput::fail(format!("session 不合法：{raw}（要 s_ 加 16 位十六进制）"));
                    }
                    if !live.exists(s) && !archive.exists(s) {
                        return ToolOutput::fail(format!("没有这个会话：{s}"));
                    }
                    Some(s.to_string())
                }
                None if live.exists(ctx.session_id) => {
                    lines.push(format!("（没指定会话，取调用者：{}）", ctx.session_id));
                    Some(ctx.session_id.to_string())
                }
                None => match live.list().ok().and_then(|l| l.into_iter().next()) {
                    Some(m) => {
                        lines.push(format!("（没指定会话，调用者这个会话不在会话区，取最近写过的那条：{} —— 这可能不是你）", m.id));
                        Some(m.id)
                    }
                    None => {
                        lines.push("（没指定会话，本地一条会话都没有 —— 只报时间）".into());
                        None
                    }
                },
            };
            let Some(sid) = sid else { return ToolOutput::ok(lines.join("\n")) };
            let archived = !live.exists(&sid);
            let store = if archived { &archive } else { &live };
            let frames = match store.load(&sid) {
                Ok(f) => f,
                Err(e) => return ToolOutput::fail(format!("读不了会话 {sid}：{e}")),
            };
            if archived {
                lines.push(format!("（{sid} 是已归档的会话，只读）"));
            }
            let now = now_ms();
            let ago = |t: u64| match now.checked_sub(t) {
                Some(ms) => idle_text(ms),
                None => "在现在之后（系统时间可能被往回调过）".to_string(),
            };
            if let Some(last) = frames.last() {
                lines.push(format!("该会话最后一次写入：{}", ago(last.t)));
            }
            let users: Vec<_> = frames.iter().filter(|f| f.kind == "user").collect();
            if let Some(u) = users.last() {
                lines.push(format!("用户上次说话：{}（v4log:{sid}#seq={}）", ago(u.t), u.seq));
                if let [.., prev, last] = users.as_slice() {
                    lines.push(format!("这次和上一次用户发言相隔：{}", span_text(last.t.saturating_sub(prev.t))));
                }
            } else {
                lines.push("用户在这个会话里还没说过话".into());
            }
            let usage = window_usage(&frames);
            let persona_tokens = if persona.is_empty() { 0 } else { estimate_segmented_tokens(persona) };
            let used = usage.estimated_tokens + persona_tokens;
            let wm = Watermarks::default();
            lines.push(format!(
                "上下文：{used} tokens / {win}（{:.1}%）  ← 手机端自算：从最近的压缩检查点起逐帧估算，不是供应商回报的真实用量",
                used as f64 / win as f64 * 100.0
            ));
            if persona_tokens > 0 {
                lines.push(format!("（含参数 persona 的人格文本约 {persona_tokens} tokens）"));
            }
            lines.push(format!("窗口：{win}（{win_from}）"));
            lines.push(watermark_text(used, win, &wm).unwrap_or_else(|| format!("（未到 {:.0}% 提示线，不打扰）", wm.warn * 100.0)));
            let checkpoint = match usage.last_checkpoint_seq {
                Some(s) => format!("最近的压缩检查点 v4log:{sid}#seq={s}"),
                None => "还没压缩过".to_string(),
            };
            lines.push(format!("参与估算 {} 帧；{checkpoint}", usage.frame_count));
            lines.push(
                "★ 这是粗估：没乘校准因子，也不含系统提示、工具表和本轮包尾；界面「体征」页按当前模型算的更准。水位只是安全网，过线该做的是落盘。"
                    .into(),
            );
            ToolOutput::ok(lines.join("\n"))
        })
    }
}

// —— soul_echo_stats ——

/// 问题清单每类最多列几条（计数照全量）。
const LIST_MAX: usize = 50;
/// `sources` 最多列几个来源（统计照全量）。
const SOURCES_LIST_MAX: usize = 100;
const META_REL: &str = "hub/index/meta.json";

fn index_dir(paths: &Paths) -> PathBuf {
    paths.hub().join("index")
}

/// 同 `ngram` 里私有的 `shard_path`。
fn shard_file(paths: &Paths, source: &str, shard: &str) -> PathBuf {
    index_dir(paths).join("ngram").join(source).join(format!("{shard}.idx"))
}

/// 来源名、分片名只能是简单名字：不读 meta 里指到别处的路径。
fn simple_name(s: &str) -> bool {
    !s.is_empty() && !s.contains("..") && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

fn surface_of(source: &str) -> &'static str {
    if source.starts_with("session-") {
        "sessions"
    } else if source == ngram::LEDGER_SOURCE {
        "ledger"
    } else if source == ngram::DOCS_SOURCE {
        "docs"
    } else {
        "other"
    }
}

fn capped(items: Vec<String>) -> Value {
    let count = items.len();
    let items: Vec<String> = items.into_iter().take(LIST_MAX).collect();
    json!({"count": count, "items": items})
}

/// 悬着的回执：有 pending、没有后续的 done / aborted（判定同 `ngram` 的 `settle_receipts`，只读，不补记）。
fn open_receipts(paths: &Paths) -> Vec<String> {
    let Ok(text) = fs::read_to_string(ngram::receipts_path(paths)) else { return vec![] };
    let mut open: BTreeSet<(String, String, String)> = BTreeSet::new();
    for line in text.lines() {
        let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
        let key = (
            v["source"].as_str().unwrap_or("").to_string(),
            v["shard"].as_str().unwrap_or("").to_string(),
            v["sha256"].as_str().unwrap_or("").to_string(),
        );
        if v["state"].as_str() == Some("pending") {
            open.insert(key);
        } else {
            open.remove(&key);
        }
    }
    open.into_iter().map(|(source, shard, sha)| format!("{source}/{shard}（sha256 {}…）", sha.chars().take(12).collect::<String>())).collect()
}

pub struct SoulEchoStats;
impl Tool for SoulEchoStats {
    fn name(&self) -> &'static str {
        "soul_echo_stats"
    }
    fn description(&self) -> &'static str {
        "ECHO 回声索引（2-gram 分片）的自检，只读：每个来源（会话 / 账本 / 书房）的分片数、单元数、游标；默认全量核对分片文件在不在、sha256 对不对得上，以及没进索引的尾帧、已删会话留下的分片、孤儿分片。只核对，不重建（重建由心跳做）。deep: false 只回 meta.json 里登记的数。★ 索引不存在时回 available:false + ECHO_INDEX_MISSING（不抛、不冒充「0 条」）。"
    }
    fn parameters(&self) -> Value {
        json!({"type": "object", "properties": {
            "deep": {"type": "boolean", "description": "可选：默认 true，逐个分片读文件核对 sha256 并查滞后与残留（手机端索引小，很快）；false 只读 meta.json"}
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
            let deep = match args.get("deep") {
                None | Some(Value::Null) => true,
                Some(Value::Bool(b)) => *b,
                Some(Value::String(s)) if s.trim().eq_ignore_ascii_case("true") => true,
                Some(Value::String(s)) if s.trim().eq_ignore_ascii_case("false") => false,
                Some(v) => return ToolOutput::fail(format!("deep 要是 true 或 false（收到 {v}）")),
            };
            let paths = &ctx.env.paths;
            let pretty = |v: Value| ToolOutput::ok(serde_json::to_string_pretty(&v).unwrap_or_default());
            let bytes = match fs::read(index_dir(paths).join(ngram::META_FILE)) {
                Ok(b) => b,
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    return pretty(json!({
                        "ok": false, "readonly": true, "available": false, "code": "ECHO_INDEX_MISSING", "index": META_REL,
                        "why": "索引还没建（是「没有索引」，不是「索引是空的」）",
                        "howToFix": "心跳 S2 会增量建索引（刚装好、刚导入、还没跑过心跳时会这样）；体检页「立即心跳」可以马上建。"
                    }));
                }
                Err(e) => {
                    return pretty(json!({
                        "ok": false, "readonly": true, "available": false, "code": "ECHO_META_UNREADABLE", "index": META_REL,
                        "why": format!("meta.json 读不了：{e}")
                    }));
                }
            };
            let meta: ngram::Meta = match serde_json::from_slice(&bytes) {
                Ok(m) => m,
                Err(e) => {
                    return pretty(json!({
                        "ok": false, "readonly": true, "available": true, "code": "ECHO_META_CORRUPT", "index": META_REL,
                        "why": format!("meta.json 解析不了（{e}）：检索会把它当成空索引，什么都搜不到"),
                        "howToFix": "下次心跳 S2 会从权威源（会话帧、账本、书房）从头重建；这个工具只读，不动它。"
                    }));
                }
            };

            // —— meta 里登记的数 ——
            let (mut n_sources, mut n_shards, mut n_units) = (0u64, 0u64, 0u64);
            let mut surfaces: BTreeMap<&'static str, (u64, u64, u64)> = BTreeMap::new();
            let mut rows = Vec::new();
            for (source, sm) in &meta.sources {
                let surface = surface_of(source);
                let shards = sm.shards.len() as u64;
                let units: u64 = sm.shards.iter().map(|s| s.units).sum();
                let e = surfaces.entry(surface).or_default();
                e.0 += 1;
                e.1 += shards;
                e.2 += units;
                n_sources += 1;
                n_shards += shards;
                n_units += units;
                let mut row = json!({"source": source, "surface": surface, "shards": shards, "units": units, "cursor": sm.cursor});
                if let Some(sid) = source.strip_prefix("session-") {
                    row["sessionId"] = json!(sid);
                }
                if surface == "docs" {
                    row["files"] = json!(sm.shards.first().map(|s| s.to).unwrap_or(0));
                    row["digest"] = json!(sm.digest.chars().take(12).collect::<String>());
                } else if let (Some(a), Some(b)) = (sm.shards.first(), sm.shards.last()) {
                    row["covers"] = json!(format!("{}..{}", a.from, b.to));
                }
                rows.push(row);
            }
            // 账本、书房排在前面，会话在后（太多时截掉的是会话）
            rows.sort_by_key(|r| r["surface"] == "sessions");
            let omitted = rows.len().saturating_sub(SOURCES_LIST_MAX);
            rows.truncate(SOURCES_LIST_MAX);
            let surfaces: serde_json::Map<String, Value> =
                surfaces.into_iter().map(|(k, (a, b, c))| (k.to_string(), json!({"sources": a, "shards": b, "units": c}))).collect();
            let mut out = json!({
                "ok": true, "readonly": true, "available": true, "mode": if deep { "deep" } else { "fast" },
                "index": META_REL, "schema": meta.schema,
                "totals": {"sources": n_sources, "shards": n_shards, "units": n_units},
                "surfaces": surfaces,
                "sources": rows,
            });
            if omitted > 0 {
                out["sourcesOmitted"] = json!(omitted);
            }
            if !deep {
                out["note"] = json!("快速模式：只读了 meta.json 里登记的数，没读分片文件、没核对 sha256。要核对就不传 deep（默认全量）或传 deep: true。");
                return pretty(out);
            }

            // —— 全量：逐个分片核对（只读，不重建）——
            let (mut checked, mut ok_shards) = (0u64, 0u64);
            let mut problems: Vec<Value> = Vec::new();
            let mut registered: BTreeSet<(String, String)> = BTreeSet::new();
            for (source, sm) in &meta.sources {
                for s in &sm.shards {
                    registered.insert((source.clone(), s.name.clone()));
                    let file = format!("hub/index/ngram/{source}/{}.idx", s.name);
                    if !simple_name(source) || !simple_name(&s.name) {
                        problems.push(json!({"kind": "badName", "file": file, "detail": "来源名或分片名不是简单名字，没有读"}));
                        continue;
                    }
                    checked += 1;
                    match fs::read(shard_file(paths, source, &s.name)) {
                        Err(e) => problems.push(json!({"kind": "missing", "file": file, "detail": e.to_string()})),
                        Ok(b) => {
                            let text = String::from_utf8_lossy(&b);
                            let lines = text.lines().filter(|l| !l.trim().is_empty()).count() as u64;
                            if sha256_hex(&text) != s.sha256 {
                                let want: String = s.sha256.chars().take(12).collect();
                                problems.push(json!({"kind": "sha256", "file": file, "detail": format!("meta 记的是 {want}…，文件算出来对不上")}));
                            } else if lines != s.units {
                                problems.push(json!({"kind": "units", "file": file, "detail": format!("meta 记 {} 个单元，文件里 {lines} 行", s.units)}));
                            } else {
                                ok_shards += 1;
                            }
                        }
                    }
                }
            }
            // 没登记的分片文件（检索只读登记过的，所以不影响结果）
            let mut orphans = Vec::new();
            if let Ok(rd) = fs::read_dir(index_dir(paths).join("ngram")) {
                for d in rd.flatten() {
                    if !d.file_type().is_ok_and(|t| t.is_dir()) {
                        continue;
                    }
                    let src = d.file_name().to_string_lossy().into_owned();
                    let Ok(files) = fs::read_dir(d.path()) else { continue };
                    for f in files.flatten() {
                        let name = f.file_name().to_string_lossy().into_owned();
                        if let Some(stem) = name.strip_suffix(".idx")
                            && !registered.contains(&(src.clone(), stem.to_string()))
                        {
                            orphans.push(format!("hub/index/ngram/{src}/{name}"));
                        }
                    }
                }
            }
            orphans.sort();

            // 滞后：还没进索引的会话帧、账本行；已归档 / 已删除会话留下的来源
            let (live, archive) = ro_stores(paths);
            let (mut not_indexed, mut behind, mut pending_frames) = (Vec::new(), Vec::new(), 0u64);
            for m in live.list().unwrap_or_default() {
                match meta.sources.get(&format!("session-{}", m.id)) {
                    None => not_indexed.push(m.id),
                    Some(sm) => {
                        let n = m.frames.saturating_sub(sm.cursor);
                        if n > 0 {
                            pending_frames += n;
                            behind.push(json!({"sessionId": m.id, "pendingFrames": n}));
                        }
                    }
                }
            }
            let (mut archived_src, mut gone) = (Vec::new(), Vec::new());
            for source in meta.sources.keys() {
                if let Some(sid) = source.strip_prefix("session-")
                    && !live.exists(sid)
                {
                    if archive.exists(sid) { archived_src.push(sid.to_string()) } else { gone.push(sid.to_string()) }
                }
            }
            let last_row = ctx.env.ledger().len();
            let ledger_from = meta.sources.get(ngram::LEDGER_SOURCE).map(|s| s.cursor).unwrap_or(0).max(1);
            let ledger_pending = (last_row + 1).saturating_sub(ledger_from);
            let open = open_receipts(paths);

            let problem_count = problems.len();
            let mut notes = Vec::new();
            if n_sources == 0 {
                notes.push("索引是空的（还没有任何对话、账本或书房内容进索引）。".to_string());
            }
            if problem_count == 0 {
                notes.push(format!("{checked} 个分片都对得上 sha256 和单元数。"));
            } else {
                notes.push(format!(
                    "{problem_count} 个分片缺失或对不上：检索会漏掉这些分片里的结果。下次心跳 S2 会按两阶段回执从权威源重建（体检页「立即心跳」可以马上跑）。"
                ));
            }
            if pending_frames > 0 || !not_indexed.is_empty() || ledger_pending > 0 {
                notes.push("有还没进索引的尾帧或账本行（见 lag）：索引由心跳增量更新，最新几句搜不到是正常的。".into());
            }
            if !gone.is_empty() {
                notes.push("有会话已经删了，索引里还留着它的分片（lag.staleSources.gone）：检索仍可能搜到已删会话的片段。".into());
            }
            if !orphans.is_empty() {
                notes.push("有没登记的分片文件（verify.orphanFiles）：检索不读它们，不影响结果，只占空间。".into());
            }
            if !open.is_empty() {
                notes.push("有悬着的回执（上次更新中途被打断）：下次更新时会补记 done 或照游标重放。".into());
            }
            notes.push("这个工具只读核对，不重建。".into());

            let problems: Vec<Value> = problems.into_iter().take(LIST_MAX).collect();
            let behind: Vec<Value> = behind.into_iter().take(LIST_MAX).collect();
            out["ok"] = json!(problem_count == 0);
            out["verify"] = json!({
                "checkedShards": checked, "okShards": ok_shards,
                "problemCount": problem_count, "problems": problems,
                "orphanFiles": capped(orphans),
            });
            out["lag"] = json!({
                "pendingFrames": pending_frames,
                "sessionsBehind": behind,
                "sessionsNotIndexed": capped(not_indexed),
                "ledgerPendingRows": ledger_pending,
                "staleSources": {"archived": capped(archived_src), "gone": capped(gone)},
            });
            out["receipts"] = json!({"openPending": capped(open)});
            out["note"] = json!(notes.join(""));
            pretty(out)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::io::NullIo;
    use crate::agent::tail::NoteSink;
    use crate::ledger::AppendRequest;
    use crate::session::FrameType;
    use crate::tools::ToolEnv;
    use crate::tools::files::tests::env;
    use chrono::TimeZone;
    use serde_json::Map;
    use tokio_util::sync::CancellationToken;

    async fn call_as(env: &ToolEnv, tool: &dyn Tool, sid: &str, args: Value) -> ToolOutput {
        let (io, notes, cancel) = (NullIo, NoteSink::default(), CancellationToken::new());
        let ctx = ToolCtx { session_id: sid, call_id: "c", env, io: &io, notes: &notes, cancel: &cancel, approved: false };
        tool.run(&args, &ctx).await
    }

    async fn call(env: &ToolEnv, tool: &dyn Tool, args: Value) -> ToolOutput {
        call_as(env, tool, "s_0123456789abcdef", args).await
    }

    fn say(env: &ToolEnv, sid: &str, kind: FrameType, text: &str) {
        let mut m = Map::new();
        m.insert("text".into(), json!(text));
        env.sessions.append(sid, kind, m).unwrap();
    }

    fn parse(r: &ToolOutput) -> Value {
        assert!(r.ok, "{r:?}");
        serde_json::from_str(&r.content).unwrap()
    }

    fn hub(env: &ToolEnv) -> PathBuf {
        let h = env.paths.hub();
        fs::create_dir_all(&h).unwrap();
        h
    }

    /// 「上下文：N tokens / …」里的 N。
    fn used_tokens(c: &str) -> u64 {
        c.lines().find_map(|l| l.strip_prefix("上下文：")).and_then(|r| r.split(' ').next()).and_then(|n| n.parse().ok()).expect(c)
    }

    #[test]
    fn registered_read_only_parallel_l1() {
        let tools: [&dyn Tool; 3] = [&SoulPersona, &SoulContext, &SoulEchoStats];
        let names: Vec<&str> = tools.iter().map(|t| t.name()).collect();
        assert_eq!(names, ["soul_persona", "soul_context", "soul_echo_stats"]);
        for t in tools {
            assert_eq!(t.level(), Level::L1, "{}", t.name());
            assert!(t.parallel_safe(&json!({})) && t.read_only_ok(&json!({})), "{}", t.name());
            assert_eq!(t.parameters()["type"], "object");
        }
    }

    // —— soul_persona ——

    #[tokio::test]
    async fn persona_empty_data_uses_default_and_lists_layers() {
        let (_d, env) = env();
        let r = call(&env, &SoulPersona, json!({})).await;
        assert!(r.ok, "{r:?}");
        let c = &r.content;
        // 没装配时回的就是引擎用的默认人格原文，末尾带默认账本名
        assert!(c.starts_with(persona::DEFAULT_PERSONA), "{c}");
        assert!(c.contains(&format!("界面上叫「{}」", persona::DEFAULT_LEDGER_NAME)), "{c}");
        assert!(c.contains("引擎内置的默认人格"), "{c}");
        assert_eq!(c.matches("没有这个文件").count(), 3, "{c}");
        assert!(c.contains("已装 0 层，SELF.md 0B / 预算 12288B"), "{c}");
        assert!(c.contains("SELF.md 还没装配"), "{c}");
        assert!(c.contains("裁剪记录：没有被裁掉的层"), "{c}");
        assert!(!env.paths.hub().join("SELF.md").exists(), "只读：不替心跳装配");
    }

    #[tokio::test]
    async fn persona_full_text_layers_staleness_and_over_budget() {
        let (_d, env) = env();
        let h = hub(&env);
        fs::write(h.join("SELF.src.md"), "# 我\n<!-- 说明：填你的名字 -->\n我叫小墨。\n").unwrap();
        fs::write(h.join("USER.md"), "他喜欢喝茶。").unwrap();
        fs::write(h.join("MEMORY.md"), "<!-- 模板说明 -->\n").unwrap();
        self_asm::assemble(&env.paths).unwrap();
        let c = call(&env, &SoulPersona, json!({})).await.content;
        assert!(c.starts_with("===== 自我层（SELF） =====\n# 我\n\n我叫小墨。\n\n## 关于他（USER.md）\n他喜欢喝茶。\n\n（你的账本在界面上叫「"), "{c}");
        assert!(c.contains("固定写法。）\n\n---\n"), "{c}");
        assert!(!c.contains("引擎内置的默认人格"), "{c}");
        assert!(c.contains("已装 2 层"), "{c}");
        assert!(c.contains("MEMORY.md（热记忆）：") && c.contains("去掉注释后是空的"), "{c}");
        assert!(c.contains("SELF.md 和源文件一致"), "{c}");

        // 源文件改了、心跳还没重装配：报落后，正文还是这一轮用的旧版
        fs::write(h.join("USER.md"), "他改喝咖啡了。").unwrap();
        let c = call(&env, &SoulPersona, json!({})).await.content;
        assert!(c.contains("落后于源文件") && c.contains("他喜欢喝茶") && !c.contains("咖啡"), "{c}");

        // 超预算：整份不换，旧的照用；裁剪记录说清楚不是裁掉某一层
        let before = fs::read(h.join("SELF.md")).unwrap();
        fs::write(h.join("SELF.src.md"), "很长的自我。".repeat(800)).unwrap();
        assert!(self_asm::assemble(&env.paths).is_err());
        let c = call(&env, &SoulPersona, json!({})).await.content;
        assert!(c.contains("超过预算") && c.contains("这一轮用的就是它") && c.contains("我叫小墨"), "{c}");
        assert!(c.contains("整份没装进来"), "{c}");
        assert_eq!(fs::read(h.join("SELF.md")).unwrap(), before, "只读：SELF.md 一个字节都没动");
    }

    #[tokio::test]
    async fn persona_text_matches_engine_with_ledger_name() {
        let (_d, env) = env();
        fs::create_dir_all(env.paths.config()).unwrap();
        fs::write(env.paths.config().join("app.json"), r#"{"ledgerName":"小本子"}"#).unwrap();
        // 没装配：默认人格 + 用户起的账本名
        let c = call(&env, &SoulPersona, json!({})).await.content;
        let engine = persona::persona_text(&env.paths, &persona::ledger_name(&env.paths));
        assert!(c.starts_with(&format!("{engine}\n\n---\n")), "和引擎拼进 system 的原文一字不差：{c}");
        assert!(engine.contains("「小本子」"));
        // 装配之后：换成 SELF.md，仍然和引擎同一份
        let h = hub(&env);
        fs::write(h.join("SELF.src.md"), "我叫小墨。").unwrap();
        self_asm::assemble(&env.paths).unwrap();
        let c = call(&env, &SoulPersona, json!({})).await.content;
        let engine = persona::persona_text(&env.paths, "小本子");
        assert!(c.starts_with(&format!("{engine}\n\n---\n")), "{c}");
        assert!(!c.starts_with(persona::DEFAULT_PERSONA), "{c}");
    }

    #[tokio::test]
    async fn persona_masks_secrets() {
        let (_d, env) = env();
        let h = hub(&env);
        fs::write(h.join("SELF.src.md"), "我叫小墨。").unwrap();
        fs::write(h.join("USER.md"), "他的测试 key：sk-FAKEFAKE12345678 别外传").unwrap();
        self_asm::assemble(&env.paths).unwrap();
        let c = call(&env, &SoulPersona, json!({})).await.content;
        assert!(!c.contains("sk-FAKEFAKE12345678") && c.contains("sk-***"), "{c}");
        assert!(c.contains("疑似密钥"), "{c}");
        // 没有密钥时不提示
        fs::write(h.join("USER.md"), "他喜欢喝茶。").unwrap();
        self_asm::assemble(&env.paths).unwrap();
        assert!(!call(&env, &SoulPersona, json!({})).await.content.contains("疑似密钥"));
    }

    // —— soul_context ——

    #[test]
    fn idle_and_span_text_match_desktop() {
        assert_eq!(idle_text(0), "刚刚");
        assert_eq!(idle_text(59_999), "刚刚");
        assert_eq!(idle_text(60_000), "1 分钟前");
        assert_eq!(idle_text(90_000), "2 分钟前", "同 Math.round(1.5) = 2");
        assert_eq!(idle_text(3_600_000), "1 小时前");
        assert_eq!(idle_text(65 * 60_000), "1 小时 5 分钟前");
        assert_eq!(idle_text(3 * 86_400_000), "3 天前");
        assert_eq!(span_text(30_000), "不到 1 分钟");
        assert_eq!(span_text(26 * 3_600_000), "1 天");
    }

    #[test]
    fn watermark_and_now_text() {
        let wm = Watermarks::default();
        assert_eq!(watermark_text(0, 1000, &wm), None);
        assert_eq!(watermark_text(440, 1000, &wm), None);
        assert_eq!(watermark_text(500, 1000, &wm).as_deref(), Some("【水位】还剩 500（用了 50.0%） ⚠"));
        assert!(watermark_text(700, 1000, &wm).unwrap().ends_with(" ★★"));
        assert!(watermark_text(2000, 1000, &wm).unwrap().ends_with(" ★★★"), "超过窗口也是最高档");
        assert_eq!(watermark_text(524_288, 1_048_576, &wm).as_deref(), Some("【水位】还剩 512K（用了 50.0%） ⚠"));
        let t = chrono::FixedOffset::east_opt(8 * 3600).unwrap().with_ymd_and_hms(2026, 12, 9, 21, 30, 5).single().unwrap();
        assert_eq!(now_text(&t), "2026-12-09 21:30（星期三）");
    }

    #[test]
    fn window_param_bounds() {
        assert_eq!(parse_window(&json!({})).unwrap().0, DEFAULT_WINDOW_TOKENS);
        assert!(parse_window(&json!({})).unwrap().1.starts_with("取自默认"));
        assert_eq!(parse_window(&json!({"windowTokens": null})).unwrap().0, DEFAULT_WINDOW_TOKENS);
        assert_eq!(parse_window(&json!({"windowTokens": 0})).unwrap().0, DEFAULT_WINDOW_TOKENS, "同电脑端 Number(x) || 默认");
        assert_eq!(parse_window(&json!({"windowTokens": 200000})).unwrap(), (200_000, "取自参数 windowTokens".to_string()));
        assert_eq!(parse_window(&json!({"windowTokens": "131072"})).unwrap().0, 131_072);
        let (w, from) = parse_window(&json!({"windowTokens": 10})).unwrap();
        assert!(w == MIN_WINDOW_TOKENS && from.contains("已夹到 1024"), "{from}");
        assert_eq!(parse_window(&json!({"windowTokens": 1e12})).unwrap().0, MAX_WINDOW_TOKENS);
        assert!(parse_window(&json!({"windowTokens": -5})).is_err());
        assert!(parse_window(&json!({"windowTokens": "很大"})).is_err());
        assert!(parse_window(&json!({"windowTokens": [1]})).is_err());
    }

    #[tokio::test]
    async fn context_without_sessions_reports_time_only() {
        let (_d, env) = env();
        let r = call(&env, &SoulContext, json!({})).await;
        assert!(r.ok, "{r:?}");
        assert!(r.content.starts_with("现在："), "{}", r.content);
        assert!(r.content.contains("一条会话都没有") && !r.content.contains("上下文："), "{}", r.content);
    }

    #[tokio::test]
    async fn context_session_usage_watermark_and_params() {
        let (_d, env) = env();
        let sid = env.sessions.create(Some("水位")).unwrap().id;
        say(&env, &sid, FrameType::User, "你好");
        say(&env, &sid, FrameType::Assistant, "在呢");
        say(&env, &sid, FrameType::User, &"长".repeat(3000));

        // 不给 session：取调用者自己
        let r = call_as(&env, &SoulContext, &sid, json!({})).await;
        assert!(r.ok, "{r:?}");
        let c = &r.content;
        assert!(c.contains(&format!("（没指定会话，取调用者：{sid}）")), "{c}");
        assert!(c.contains("该会话最后一次写入：刚刚"), "{c}");
        assert!(c.contains("用户上次说话：刚刚") && c.contains(&format!("v4log:{sid}#seq=3")), "{c}");
        assert!(c.contains("这次和上一次用户发言相隔：不到 1 分钟"), "{c}");
        assert!(c.contains("窗口：1048576（取自默认"), "{c}");
        assert!(c.contains("（未到 45% 提示线，不打扰）"), "{c}");
        assert!(c.contains("参与估算 3 帧；还没压缩过"), "{c}");
        let base = used_tokens(c);
        assert_eq!(base, window_usage(&env.sessions.load(&sid).unwrap()).estimated_tokens, "口径同体征页的 window_usage");

        // 显式给 session、小窗口：过线出水位，不解释取的是谁
        let c = call(&env, &SoulContext, json!({"session": sid, "windowTokens": 2048})).await.content;
        assert!(c.contains("窗口：2048（取自参数 windowTokens）") && c.contains("【水位】") && c.contains("★★★"), "{c}");
        assert!(!c.contains("没指定会话"), "{c}");
        // 带 session- 前缀也认
        assert!(call(&env, &SoulContext, json!({"session": format!("session-{sid}")})).await.ok);

        // persona：按分段估算口径加进去
        let persona = "我是小墨，住在手机里。".repeat(50);
        let c = call(&env, &SoulContext, json!({"session": sid, "persona": persona})).await.content;
        assert_eq!(used_tokens(&c), base + estimate_segmented_tokens(&persona), "{c}");
        assert!(c.contains("含参数 persona"), "{c}");

        // 参数不合法直接报错
        assert!(!call(&env, &SoulContext, json!({"session": "../x"})).await.ok);
        assert!(!call(&env, &SoulContext, json!({"session": "s_ffffffffffffffff"})).await.ok, "会话不存在");
        assert!(!call(&env, &SoulContext, json!({"session": sid, "windowTokens": -1})).await.ok);
        assert!(!call(&env, &SoulContext, json!({"session": sid, "windowTokens": "大"})).await.ok);

        // 调用者不在会话区：退回最近写过的那条，并说明可能不是你
        let c = call(&env, &SoulContext, json!({})).await.content;
        assert!(c.contains(&format!("取最近写过的那条：{sid} —— 这可能不是你")), "{c}");

        // 已归档的会话也能查（只读）
        let arch = SessionStore::archive(env.paths.clone());
        crate::session::store::move_session(&env.sessions, &arch, &sid).unwrap();
        let r = call(&env, &SoulContext, json!({"session": sid})).await;
        assert!(r.ok && r.content.contains("已归档") && r.content.contains("上下文："), "{r:?}");
    }

    #[tokio::test]
    async fn context_session_without_user_frames() {
        let (_d, env) = env();
        let sid = env.sessions.create(None).unwrap().id;
        let c = call_as(&env, &SoulContext, &sid, json!({})).await.content;
        assert!(c.contains("用户在这个会话里还没说过话"), "{c}");
        assert!(c.contains("上下文：0 tokens") && c.contains("参与估算 0 帧"), "{c}");
        assert!(c.contains("未到 45% 提示线"), "{c}");
    }

    // —— soul_echo_stats ——

    #[tokio::test]
    async fn echo_stats_missing_or_corrupt_index_is_not_an_error() {
        let (_d, env) = env();
        let v = parse(&call(&env, &SoulEchoStats, json!({})).await);
        assert_eq!((v["ok"].as_bool(), v["available"].as_bool(), v["code"].as_str()), (Some(false), Some(false), Some("ECHO_INDEX_MISSING")), "{v}");
        assert_eq!(v["readonly"], true);
        assert!(!env.paths.hub().join("index").exists(), "只读：不替心跳建索引");
        // 坏的 meta.json：不冒充空索引
        let dir = env.paths.hub().join("index");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(ngram::META_FILE), "{坏").unwrap();
        let v = parse(&call(&env, &SoulEchoStats, json!({"deep": false})).await);
        assert_eq!((v["ok"].as_bool(), v["code"].as_str()), (Some(false), Some("ECHO_META_CORRUPT")), "{v}");
        assert_eq!(fs::read_to_string(dir.join(ngram::META_FILE)).unwrap(), "{坏", "只读：不动 meta.json");
        // deep 参数不合法
        assert!(!call(&env, &SoulEchoStats, json!({"deep": "maybe"})).await.ok);
        assert!(!call(&env, &SoulEchoStats, json!({"deep": 1})).await.ok);
    }

    #[tokio::test]
    async fn echo_stats_counts_verifies_and_never_rebuilds() {
        let (_d, env) = env();
        let a = env.sessions.create(Some("甲")).unwrap().id;
        say(&env, &a, FrameType::User, "传输层拆分这件事还没定");
        say(&env, &a, FrameType::Assistant, "好，先记下");
        let req = AppendRequest {
            entry_type: "fact".into(),
            text: "决定：传输层拆分按两步走".into(),
            session_id: Some("11111111-1111-4111-8111-111111111111".into()),
            ..Default::default()
        };
        env.ledger().append(req).unwrap();
        ngram::update(&env.paths, &env.sessions).unwrap();

        let v = parse(&call(&env, &SoulEchoStats, json!({})).await);
        assert_eq!((v["ok"].as_bool(), v["available"].as_bool(), v["mode"].as_str()), (Some(true), Some(true), Some("deep")), "{v}");
        let meta = ngram::load_meta(&env.paths);
        let units: u64 = meta.sources.values().flat_map(|s| s.shards.iter()).map(|s| s.units).sum();
        assert_eq!(v["totals"]["units"].as_u64(), Some(units), "{v}");
        assert_eq!(v["totals"]["sources"].as_u64(), Some(meta.sources.len() as u64), "{v}");
        let src = v["sources"].as_array().unwrap();
        let sa = src.iter().find(|r| r["sessionId"] == a.as_str()).unwrap();
        // 帧 0 是会话头（不进索引），1、2 两帧进了；游标指向下一帧
        assert_eq!((sa["surface"].as_str(), sa["cursor"].as_u64(), sa["units"].as_u64(), sa["covers"].as_str()), (Some("sessions"), Some(3), Some(2), Some("0..2")), "{v}");
        assert!(src.iter().any(|r| r["surface"] == "ledger" && r["units"] == 1), "{v}");
        assert!(src.iter().any(|r| r["surface"] == "docs"), "{v}");
        assert_eq!(src[0]["surface"], "ledger", "账本、书房排在会话前面");
        assert_eq!(v["surfaces"]["sessions"]["sources"], 1);
        assert_eq!(v["verify"]["problemCount"], 0, "{v}");
        assert_eq!(v["verify"]["checkedShards"], v["verify"]["okShards"]);
        assert_eq!((v["lag"]["pendingFrames"].as_u64(), v["lag"]["ledgerPendingRows"].as_u64()), (Some(0), Some(0)), "{v}");
        assert_eq!(v["receipts"]["openPending"]["count"], 0);

        // 新帧、新会话、新账本行还没进索引：lag 里看得到
        say(&env, &a, FrameType::User, "又一句");
        let b = env.sessions.create(None).unwrap().id;
        let req = AppendRequest { entry_type: "fact".into(), text: "第二条".into(), session_id: Some("11111111-1111-4111-8111-111111111111".into()), ..Default::default() };
        env.ledger().append(req).unwrap();
        let v = parse(&call(&env, &SoulEchoStats, json!({"deep": "true"})).await);
        assert_eq!(v["lag"]["pendingFrames"], 1, "{v}");
        assert_eq!(v["lag"]["sessionsBehind"][0]["sessionId"], a.as_str());
        assert_eq!(v["lag"]["sessionsNotIndexed"]["items"], json!([b]));
        assert_eq!(v["lag"]["ledgerPendingRows"], 1, "{v}");
        assert!(v["note"].as_str().unwrap().contains("还没进索引"), "{v}");

        // 分片坏了：报出来，但不重建
        let shard = env.paths.hub().join("index").join("ngram").join(format!("session-{a}")).join("000000.idx");
        let mut bytes = fs::read(&shard).unwrap();
        bytes.extend_from_slice(b"\n");
        fs::write(&shard, &bytes).unwrap();
        let v = parse(&call(&env, &SoulEchoStats, json!({})).await);
        assert_eq!(v["ok"], false, "{v}");
        assert_eq!((v["verify"]["problemCount"].as_u64(), v["verify"]["problems"][0]["kind"].as_str()), (Some(1), Some("sha256")), "{v}");
        assert_eq!(fs::read(&shard).unwrap(), bytes, "只读：不重建");

        // 快速模式只读 meta：不核对分片
        let f = parse(&call(&env, &SoulEchoStats, json!({"deep": false})).await);
        assert_eq!((f["ok"].as_bool(), f["mode"].as_str()), (Some(true), Some("fast")), "{f}");
        assert!(f.get("verify").is_none() && f.get("lag").is_none(), "{f}");
        assert_eq!(f["totals"], v["totals"]);

        // 分片丢了、多出没登记的分片
        fs::remove_file(&shard).unwrap();
        fs::write(shard.with_file_name("000009.idx"), "").unwrap();
        let v = parse(&call(&env, &SoulEchoStats, json!({})).await);
        assert_eq!(v["verify"]["problems"][0]["kind"], "missing", "{v}");
        assert_eq!(v["verify"]["orphanFiles"]["count"], 1, "{v}");
        assert!(!shard.exists(), "只读：不重建");
    }

    #[tokio::test]
    async fn echo_stats_flags_sources_of_archived_and_deleted_sessions() {
        let (_d, env) = env();
        let a = env.sessions.create(None).unwrap().id;
        let b = env.sessions.create(None).unwrap().id;
        say(&env, &a, FrameType::User, "要归档的会话");
        say(&env, &b, FrameType::User, "要删掉的会话");
        ngram::update(&env.paths, &env.sessions).unwrap();
        let arch = SessionStore::archive(env.paths.clone());
        crate::session::store::move_session(&env.sessions, &arch, &a).unwrap();
        // 直接删目录（不走 delete_session）：模拟「会话没了、索引里还留着」，不依赖删除时清不清索引
        fs::remove_dir_all(env.sessions.dir(&b).unwrap()).unwrap();
        let v = parse(&call(&env, &SoulEchoStats, json!({})).await);
        assert_eq!(v["lag"]["staleSources"]["archived"]["items"], json!([a]), "{v}");
        assert_eq!(v["lag"]["staleSources"]["gone"]["items"], json!([b]), "{v}");
        assert!(v["note"].as_str().unwrap().contains("已经删了"), "{v}");
        assert_eq!(v["ok"], true, "残留不算分片损坏");
    }
}
