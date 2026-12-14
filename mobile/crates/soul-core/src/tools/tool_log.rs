//! `tool_log_read`：按 `v4log:` 门牌回查会话帧里的工具原文（照电脑端 AgentSoul 2.5.0 `src/tools/tool-log-read.mjs`）。
//!
//! - 手机端没有电脑端的 tool_store（`tool:<shardId>:…` 分卷门牌），工具原文就在会话帧里：
//!   门牌是 `v4log:<sid>#seq=<n>`（可选 `:args.<key>`），解析规则同电脑端 `V4LOG_PTR_RE`；
//!   另收一个简写 `#seq=<n>[:args.<key>]`，表示当前会话。门牌里的会话不是当前会话也照读（只读）。
//! - 读哪一帧：`tool_result` 读 `content`（没有就读 `text`）；`args` 模式读工具调用参数——
//!   指向 `tool_call` 帧就读它的 `args`，指向 `tool_result` 帧就按 `callId` 往前找对应的 `tool_call`。
//! - 支持三种模式：slice（按行分页，每次最多 200 行 / 16KB）、grep（正则，不合法时退回子串，大小写不敏感，带行号与上下文）、
//!   args（读参数，可按 key 取，每次最多 16K 字符）。
//! - children、search 在手机端没有对应数据，明确报「手机端不支持此模式」（ok=false）：
//!   children 是电脑端 PTC（程序化工具调用）的子调用树，手机端没有 PTC，帧里也不记父子调用关系；
//!   search 是跨 tool_store 分卷倒序检索工具摘要，手机端没有这份分卷与摘要库（检索过往对话请用 `soul_echo_search`）。
//! - 只读、可并发；整体只读时也能用。
//!
//! 与电脑端的偏离（都是往严里收）：
//! - grep 的结果另加 16KB 总量上限（电脑端只限条数，100 条长行能远超 16KB）；
//! - args 模式下单行超过 16K 字符时截断这一行（电脑端第一行不设限）；
//! - args 模式没给 startLine 时按第 1 行算：短参数原样整段返回（电脑端因为 `undefined <= 1` 为假，总是走带行号的分支，这是 JS 的偶然行为）；
//! - 指向的帧既不是工具调用、也找不到对应的 tool_call 时，args 模式报错（电脑端回一个 `{}`）。

use std::sync::LazyLock;

use futures_util::future::BoxFuture;
use regex::Regex;
use serde_json::{Value, json};

use super::patch::split_lines;
use super::{Tool, ToolCtx, ToolOutput, arg_str};
use crate::capability::Level;
use crate::session::{FrameLite, SessionStore};

/// slice 每次最多多少行（电脑端 `MAX_SLICE_LIMIT`）。
pub const MAX_SLICE_LIMIT: usize = 200;
/// slice 每次最多多少字节（电脑端 `MAX_SLICE_BYTES`）；grep 的总量也用这个上限。
pub const MAX_SLICE_BYTES: usize = 16 * 1024;
/// args 每次最多多少字符（电脑端 `MAX_ARGS_CHARS`）。
pub const MAX_ARGS_CHARS: usize = 16 * 1024;
const SLICE_MIN_BYTES: usize = 256;
const GREP_MAX_HITS: usize = 100;
const GREP_MAX_CONTEXT: usize = 10;

static V4LOG_PTR_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^v4log:([A-Za-z0-9._~-]{1,128})#seq=(\d{1,12})(?::args\.([A-Za-z0-9_.-]{1,128}))?$").expect("合法正则"));
/// 简写：当前会话。
static SHORT_PTR_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^#seq=(\d{1,12})(?::args\.([A-Za-z0-9_.-]{1,128}))?$").expect("合法正则"));

#[derive(Debug, Clone, PartialEq, Eq)]
struct V4Ptr {
    sid: String,
    seq: u64,
    arg_key: Option<String>,
}

impl V4Ptr {
    fn base(&self) -> String {
        format!("v4log:{}#seq={}", self.sid, self.seq)
    }
}

fn parse_ptr(raw: &str, current_sid: &str) -> Option<V4Ptr> {
    let s = raw.trim();
    if let Some(c) = V4LOG_PTR_RE.captures(s) {
        let sid = c[1].to_string();
        if sid.contains("..") {
            return None;
        }
        return Some(V4Ptr { sid, seq: c[2].parse().ok()?, arg_key: c.get(3).map(|m| m.as_str().to_string()) });
    }
    let c = SHORT_PTR_RE.captures(s)?;
    Some(V4Ptr { sid: current_sid.to_string(), seq: c[1].parse().ok()?, arg_key: c.get(2).map(|m| m.as_str().to_string()) })
}

/// 整数参数：接受数字或数字串（同电脑端 `Number(x)`）。
fn int_arg(args: &Value, key: &str) -> Option<i64> {
    match args.get(key)? {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().filter(|f| f.is_finite()).map(|f| f.floor() as i64)),
        Value::String(s) => s.trim().parse::<f64>().ok().filter(|f| f.is_finite()).map(|f| f.floor() as i64),
        _ => None,
    }
}

/// 电脑端 `Number(x) || 默认`：没给、不是数、或为 0 都用默认。
fn int_or(args: &Value, key: &str, default: i64) -> i64 {
    int_arg(args, key).filter(|n| *n != 0).unwrap_or(default)
}

/// 按 UTF-8 字节截断，不切坏字符。
fn truncate_bytes(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

fn truncate_chars(s: &str, max: usize) -> &str {
    match s.char_indices().nth(max) {
        Some((i, _)) => &s[..i],
        None => s,
    }
}

fn text_lines(raw: &str) -> Vec<&str> {
    if raw.is_empty() { Vec::new() } else { split_lines(raw) }
}

/// 电脑端 `sliceTextUtf8ByLines`：行号从 1 起，每行前缀 `行号: `，行数与字节双上限。
fn slice_by_lines(raw: &str, start: i64, limit: i64, max_bytes: i64) -> Value {
    let lines = text_lines(raw);
    let total = lines.len();
    let st = start.max(1) as usize;
    let lim = limit.clamp(1, MAX_SLICE_LIMIT as i64) as usize;
    let cap = max_bytes.clamp(SLICE_MIN_BYTES as i64, MAX_SLICE_BYTES as i64) as usize;
    let mut out: Vec<String> = Vec::new();
    let mut bytes = 0usize;
    let mut truncated = false;
    let mut ln = st;
    while ln <= total && out.len() < lim {
        let row = format!("{ln}: {}", lines[ln - 1]);
        let row_bytes = row.len() + usize::from(!out.is_empty());
        if bytes + row_bytes > cap {
            if out.is_empty() {
                out.push(truncate_bytes(&row, cap).to_string());
            }
            truncated = true;
            break;
        }
        out.push(row);
        bytes += row_bytes;
        ln += 1;
    }
    let end_line = st + out.len() - 1;
    if end_line < total {
        truncated = true;
    }
    json!({"text": out.join("\n"), "startLine": st, "endLine": end_line, "totalLines": total, "totalBytes": raw.len(), "truncated": truncated})
}

/// 电脑端 `grepTextByLines`：大小写不敏感的正则，不合法就退回子串；每条命中带前后文。另加 16KB 总量上限。
fn grep_lines(raw: &str, pattern: &str, context: i64, max_hits: i64) -> Value {
    let lines = text_lines(raw);
    let ctx = context.clamp(0, GREP_MAX_CONTEXT as i64) as usize;
    let lim = max_hits.clamp(1, GREP_MAX_HITS as i64) as usize;
    let re = regex::RegexBuilder::new(pattern).case_insensitive(true).size_limit(1 << 20).build().ok();
    let needle = pattern.to_lowercase();
    let is_match = |l: &str| match &re {
        Some(r) => r.is_match(l),
        None => l.to_lowercase().contains(&needle),
    };
    let mut matches = Vec::new();
    let mut bytes = 0usize;
    let mut total_hits = 0usize;
    let mut bytes_capped = false;
    for (i, line) in lines.iter().enumerate() {
        if !is_match(line) {
            continue;
        }
        total_hits += 1;
        if matches.len() >= lim || bytes_capped {
            continue;
        }
        let b = i.saturating_sub(ctx);
        let a = lines.len().min(i + 1 + ctx);
        let m = json!({
            "line": i + 1,
            "text": truncate_bytes(line, 512),
            "before": (b..i).map(|j| format!("{}: {}", j + 1, truncate_bytes(lines[j], 256))).collect::<Vec<_>>(),
            "after": (i + 1..a).map(|j| format!("{}: {}", j + 1, truncate_bytes(lines[j], 256))).collect::<Vec<_>>(),
        });
        let size = m.to_string().len();
        if bytes + size > MAX_SLICE_BYTES {
            bytes_capped = true;
            continue;
        }
        bytes += size;
        matches.push(m);
    }
    json!({"totalHits": total_hits, "truncated": total_hits > matches.len(), "bytesCapped": bytes_capped, "matches": matches})
}

/// 电脑端 `sliceLargeString`：短的原样整段返回；长的按行分页（行数 ≤ 200、字符 ≤ 16K）。
fn slice_large(s: &str, start: i64, limit: i64) -> Value {
    let total_chars = s.chars().count();
    if total_chars <= MAX_ARGS_CHARS && start <= 1 {
        return json!({"text": s, "truncated": false, "totalChars": total_chars});
    }
    let lines = split_lines(s);
    let st = start.max(1) as usize;
    let lim = limit.clamp(1, MAX_SLICE_LIMIT as i64) as usize;
    let mut out: Vec<String> = Vec::new();
    let mut chars = 0usize;
    let mut truncated = false;
    let mut ln = st;
    while ln <= lines.len() && out.len() < lim {
        let row = format!("{ln}: {}", lines[ln - 1]);
        let n = row.chars().count();
        if !out.is_empty() && chars + n + 1 > MAX_ARGS_CHARS {
            truncated = true;
            break;
        }
        if n > MAX_ARGS_CHARS {
            // 偏离：单行超长也截断（电脑端第一行不设限）
            out.push(truncate_chars(&row, MAX_ARGS_CHARS).to_string());
            truncated = true;
            break;
        }
        out.push(row);
        chars += n + 1;
        ln += 1;
    }
    let end_line = st + out.len() - 1;
    if end_line < lines.len() {
        truncated = true;
    }
    json!({"text": out.join("\n"), "startLine": st, "endLine": end_line, "totalLines": lines.len(), "totalChars": total_chars, "truncated": truncated})
}

fn fail(code: &str, msg: impl AsRef<str>) -> ToolOutput {
    ToolOutput::fail(format!("{code}：{}", msg.as_ref()))
}

fn unsupported(mode: &str) -> ToolOutput {
    let why = if mode == "children" {
        "children 是电脑端 PTC 子调用树，手机端没有 PTC，帧里也不记父子调用关系"
    } else {
        "search 要跨 tool_store 分卷检索工具摘要，手机端没有这份数据；检索过往对话请用 soul_echo_search"
    };
    fail("MODE_UNSUPPORTED_ON_MOBILE", format!("手机端不支持此模式 mode=\"{mode}\"（{why}）。可用：slice、grep、args"))
}

/// 和帧里的 `json!` 合并：把 `extra` 的字段并进 `base`。
fn merge(mut base: Value, extra: Value) -> Value {
    if let (Some(b), Value::Object(e)) = (base.as_object_mut(), extra) {
        b.extend(e);
    }
    base
}

fn ok_json(v: Value) -> ToolOutput {
    ToolOutput::ok(serde_json::to_string_pretty(&v).unwrap_or_default())
}

/// 往前找 `callId` 对应的 tool_call 帧（只读索引标记为 tool_call 的那几帧）。
fn find_call(sessions: &SessionStore, sid: &str, idx: &[crate::session::IndexLine], before_seq: u64, call_id: &str) -> Option<FrameLite> {
    idx.iter()
        .rev()
        .filter(|l| l.seq <= before_seq && l.kind == "tool_call")
        .filter_map(|l| sessions.read_lite_at(sid, l).ok())
        .find(|f| f.call_id.as_deref() == Some(call_id))
}

pub struct ToolLogRead;
impl Tool for ToolLogRead {
    fn name(&self) -> &'static str {
        "tool_log_read"
    }
    fn description(&self) -> &'static str {
        "按 v4log: 门牌回查会话帧里的工具原文（只读）：slice 按行分页（每次最多 200 行 / 16KB），grep 按正则找行（带行号），args 读工具调用的参数（可按 key 取）。门牌 v4log:<会话id>#seq=<n>[:args.<key>]，#seq=<n> 表示当前会话。手机端不支持 children、search。"
    }
    fn parameters(&self) -> Value {
        json!({"type": "object", "properties": {
            "ptr": {"type": "string", "description": "帧门牌 v4log:<sessionId>#seq=<seq>[:args.<key>]；#seq=<seq> 表示当前会话"},
            "mode": {"type": "string", "enum": ["slice", "grep", "args", "children", "search"], "description": "回查模式：slice（默认，行号分页，上限 200 行/16KB）| grep | args；children、search 手机端不支持"},
            "startLine": {"type": "integer", "description": "slice/args 起始行号（1 起，默认 1）"},
            "limit": {"type": "integer", "description": "slice 最多几行（默认 100，上限 200）；grep 最多几条命中（默认 50，上限 100）；args 分页时最多几行"},
            "maxBytes": {"type": "integer", "description": "slice 字节上限（默认 16384，上限 16384，下限 256）"},
            "pattern": {"type": "string", "description": "grep 的正则（大小写不敏感；不合法时按子串匹配）"},
            "contextLines": {"type": "integer", "description": "grep 上下文行数（默认 2，上限 10）"},
            "argKey": {"type": "string", "description": "mode=\"args\" 时只读这一个参数键"}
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
            let raw_mode = arg_str(args, "mode").map(|m| m.trim().to_lowercase()).unwrap_or_default();
            if raw_mode == "search" || raw_mode == "children" {
                return unsupported(&raw_mode);
            }
            let ptr_raw = arg_str(args, "ptr").map(str::trim).unwrap_or("");
            let mode_shown = if raw_mode.is_empty() { "slice" } else { raw_mode.as_str() };
            if ptr_raw.is_empty() {
                return fail("INVALID_TOOL_PTR", format!("mode=\"{mode_shown}\" 需要传入有效的 ptr 门牌（v4log:<会话id>#seq=<n>）"));
            }
            let Some(ptr) = parse_ptr(ptr_raw, ctx.session_id) else {
                if ptr_raw.starts_with("tool:") {
                    return fail("INVALID_TOOL_PTR", format!("手机端没有 tool: 分卷门牌，工具原文在会话帧里，请用 v4log:<会话id>#seq=<n>：{ptr_raw}"));
                }
                return fail("INVALID_TOOL_PTR", format!("非法门牌格式（应为 v4log:<会话id>#seq=<n>[:args.<key>]）：{ptr_raw}"));
            };
            let mode = if !raw_mode.is_empty() {
                raw_mode.clone()
            } else if ptr.arg_key.is_some() {
                "args".to_string()
            } else {
                "slice".to_string()
            };
            if !["slice", "grep", "args"].contains(&mode.as_str()) {
                return fail("INVALID_MODE", format!("不支持的 mode=\"{mode}\"；可用：slice、grep、args"));
            }

            let sessions = &ctx.env.sessions;
            if sessions.dir(&ptr.sid).is_err() {
                return fail("NOT_FOUND", format!("会话 id 不合法：{}", ptr.sid));
            }
            if !sessions.exists(&ptr.sid) {
                return fail("NOT_FOUND", format!("未找到会话 {} 的帧日志（会话不存在或已删除）", ptr.sid));
            }
            let idx = match sessions.index(&ptr.sid) {
                Ok(i) => i,
                Err(e) => return fail("NOT_FOUND", format!("读不了会话 {} 的帧索引：{e}", ptr.sid)),
            };
            let Some(line) = idx.iter().find(|l| l.seq == ptr.seq) else {
                return fail("NOT_FOUND", format!("会话 {} 中不存在 seq={} 的帧", ptr.sid, ptr.seq));
            };
            let target = match sessions.read_lite_at(&ptr.sid, line) {
                Ok(f) => f,
                Err(e) => return fail("NOT_FOUND", format!("读不了 {}：{e}", ptr.base())),
            };
            let head = json!({"ok": true, "ptr": ptr.base(), "source": "v4log", "sessionId": ptr.sid, "seq": ptr.seq});

            if mode == "args" {
                let call = if target.kind == "tool_call" {
                    Some(target.clone())
                } else {
                    target.call_id.as_deref().and_then(|cid| find_call(sessions, &ptr.sid, &idx, ptr.seq, cid))
                };
                let raw_args = call.as_ref().and_then(|c| c.args.clone()).or_else(|| target.args.clone());
                let Some(raw_args) = raw_args else {
                    return fail("NOT_TOOL_CALL", format!("{} 是 {} 帧，没有工具调用参数，也找不到对应的 tool_call 帧", ptr.base(), target.kind));
                };
                let tool_name = call.as_ref().and_then(|c| c.name.clone()).or_else(|| target.name.clone()).unwrap_or_else(|| "tool".into());
                let start = int_or(args, "startLine", 1);
                let limit = int_or(args, "limit", MAX_SLICE_LIMIT as i64);
                let key = arg_str(args, "argKey").map(str::trim).filter(|k| !k.is_empty()).map(str::to_string).or(ptr.arg_key.clone());
                if let (Some(key), Some(obj)) = (key, raw_args.as_object()) {
                    let Some(val) = obj.get(&key) else {
                        let keys: Vec<&str> = obj.keys().map(String::as_str).collect();
                        return fail("ARG_KEY_NOT_FOUND", format!("{} 的参数里没有键 {key}；可用的键：{}", ptr.base(), keys.join("、")));
                    };
                    let text = match val {
                        Value::String(s) => s.clone(),
                        v => serde_json::to_string_pretty(v).unwrap_or_default(),
                    };
                    return ok_json(merge(merge(head, json!({"toolName": tool_name, "argKey": key})), slice_large(&text, start, limit)));
                }
                let text = match &raw_args {
                    Value::String(s) => s.clone(),
                    v => serde_json::to_string_pretty(v).unwrap_or_default(),
                };
                return ok_json(merge(merge(head, json!({"toolName": tool_name})), slice_large(&text, start, limit)));
            }

            let body = match target.content.as_ref() {
                Some(c) if !c.is_null() => crate::agent::context::content_string(Some(c)),
                _ => target.text.clone().unwrap_or_default(),
            };
            let tool_name = target.name.clone().unwrap_or_else(|| target.kind.clone());
            let head = merge(head, json!({"toolName": tool_name}));
            if mode == "slice" {
                let sliced = slice_by_lines(&body, int_or(args, "startLine", 1), int_or(args, "limit", 100), int_or(args, "maxBytes", MAX_SLICE_BYTES as i64));
                return ok_json(merge(head, sliced));
            }
            // grep
            let pattern = arg_str(args, "pattern").map(str::trim).unwrap_or("");
            if pattern.is_empty() {
                return fail("INVALID_ARGS", "mode=\"grep\" 需要非空 pattern");
            }
            let context = int_arg(args, "contextLines").unwrap_or(2);
            ok_json(merge(head, grep_lines(&body, pattern, context, int_or(args, "limit", 50))))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::io::NullIo;
    use crate::agent::tail::NoteSink;
    use crate::session::FrameType;
    use crate::tools::files::tests::env;
    use crate::tools::{ToolEnv, ToolRegistry};
    use serde_json::Map;
    use tokio_util::sync::CancellationToken;

    async fn call(env: &ToolEnv, sid: &str, args: Value) -> ToolOutput {
        let reg = ToolRegistry::standard();
        let (io, notes, cancel) = (NullIo, NoteSink::default(), CancellationToken::new());
        let ctx = ToolCtx { session_id: sid, call_id: "c", env, io: &io, notes: &notes, cancel: &cancel, approved: false };
        reg.get("tool_log_read").unwrap().run(&args, &ctx).await
    }

    fn obj(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    /// 建一个会话：seq 1 用户话，seq 2 tool_call，seq 3 tool_result（content 是给定正文）。返回 sid。
    fn seed(env: &ToolEnv, content: &str) -> String {
        let s = &env.sessions;
        let sid = s.create(Some("回查")).unwrap().id;
        s.append(&sid, FrameType::User, obj(json!({"text": "帮我看看日志"}))).unwrap();
        let args = json!({"path": "logs/app.log", "content": "第一行\n第二行", "n": 3});
        s.append(&sid, FrameType::ToolCall, obj(json!({"name": "write_file", "callId": "call_1", "args": args}))).unwrap();
        s.append(&sid, FrameType::ToolResult, obj(json!({"name": "write_file", "callId": "call_1", "content": content}))).unwrap();
        sid
    }

    fn parse(r: &ToolOutput) -> Value {
        assert!(r.ok, "{r:?}");
        serde_json::from_str(&r.content).unwrap()
    }

    #[tokio::test]
    async fn slice_pages_and_bounds() {
        let (_d, env) = env();
        let body: String = (1..=500).map(|i| format!("第 {i} 行")).collect::<Vec<_>>().join("\n");
        let sid = seed(&env, &body);
        let p = format!("v4log:{sid}#seq=3");
        // 默认：前 100 行
        let v = parse(&call(&env, &sid, json!({"ptr": p})).await);
        assert_eq!((v["startLine"].as_u64(), v["endLine"].as_u64(), v["totalLines"].as_u64()), (Some(1), Some(100), Some(500)));
        assert_eq!(v["truncated"], true);
        assert!(v["text"].as_str().unwrap().starts_with("1: 第 1 行\n2: 第 2 行"));
        assert_eq!(v["ptr"], p);
        assert_eq!(v["toolName"], "write_file");
        // limit 上限 200
        let v = parse(&call(&env, &sid, json!({"ptr": p, "limit": 1000})).await);
        assert_eq!(v["endLine"], 200);
        // 最后一页：正好到末行，不算截断
        let v = parse(&call(&env, &sid, json!({"ptr": p, "mode": "slice", "startLine": 401, "limit": 200})).await);
        assert_eq!((v["startLine"].as_u64(), v["endLine"].as_u64()), (Some(401), Some(500)));
        assert_eq!(v["truncated"], false);
        assert!(v["text"].as_str().unwrap().ends_with("500: 第 500 行"));
        // 越过末行：空页
        let v = parse(&call(&env, &sid, json!({"ptr": p, "startLine": 501})).await);
        assert_eq!((v["text"].as_str(), v["endLine"].as_u64(), v["truncated"].as_bool()), (Some(""), Some(500), Some(false)));
        // 简写 #seq= 读当前会话
        let v = parse(&call(&env, &sid, json!({"ptr": "#seq=3", "limit": 1})).await);
        assert_eq!((v["text"].as_str(), v["sessionId"].as_str()), (Some("1: 第 1 行"), Some(sid.as_str())));
        // 门牌里的会话不是当前会话也能读
        let v = parse(&call(&env, "s_0123456789abcdef", json!({"ptr": p, "limit": 2})).await);
        assert_eq!(v["endLine"], 2);
        // 用户帧读 text
        let v = parse(&call(&env, &sid, json!({"ptr": format!("v4log:{sid}#seq=1")})).await);
        assert_eq!(v["text"], "1: 帮我看看日志");
    }

    #[tokio::test]
    async fn slice_capped_at_16kb() {
        let (_d, env) = env();
        let line = "汉".repeat(100); // 每行 300 字节
        let body: String = vec![line.as_str(); 200].join("\n");
        let sid = seed(&env, &body);
        let p = format!("v4log:{sid}#seq=3");
        let v = parse(&call(&env, &sid, json!({"ptr": p, "limit": 200})).await);
        let text = v["text"].as_str().unwrap();
        assert!(text.len() <= MAX_SLICE_BYTES, "{}", text.len());
        assert!(text.len() > MAX_SLICE_BYTES - 400);
        assert_eq!(v["truncated"], true);
        assert!(v["endLine"].as_u64().unwrap() < 200);
        // maxBytes 不能低于 256、不能高于 16KB
        let v = parse(&call(&env, &sid, json!({"ptr": p, "maxBytes": 10})).await);
        assert!(v["text"].as_str().unwrap().len() <= 256 && v["text"].as_str().unwrap().len() > 200, "{v}");
        assert_eq!(v["endLine"], 1);
        let v = parse(&call(&env, &sid, json!({"ptr": p, "maxBytes": 1_000_000})).await);
        assert!(v["text"].as_str().unwrap().len() <= MAX_SLICE_BYTES);
        // 单行 50KB：第一行截到上限，不切坏字
        let sid2 = seed(&env, &"字".repeat(50_000));
        let v = parse(&call(&env, &sid2, json!({"ptr": "#seq=3"})).await);
        let text = v["text"].as_str().unwrap();
        assert!(text.len() <= MAX_SLICE_BYTES && text.len() > MAX_SLICE_BYTES - 4 && text.starts_with("1: 字"));
        assert_eq!(v["truncated"], true);
    }

    #[tokio::test]
    async fn grep_regex_substring_and_caps() {
        let (_d, env) = env();
        let body = "启动\nERROR 连接失败\n重试\nwarn 慢\nerror 超时\n结束";
        let sid = seed(&env, body);
        let v = parse(&call(&env, &sid, json!({"ptr": "#seq=3", "mode": "grep", "pattern": "error|WARN", "contextLines": 1})).await);
        assert_eq!(v["totalHits"], 3);
        assert_eq!(v["truncated"], false);
        let m = &v["matches"];
        assert_eq!((m[0]["line"].as_u64(), m[0]["text"].as_str()), (Some(2), Some("ERROR 连接失败")));
        assert_eq!(m[0]["before"], json!(["1: 启动"]));
        assert_eq!(m[0]["after"], json!(["3: 重试"]));
        assert_eq!(m[2]["line"], 5);
        // 正则不合法：退回子串
        let v = parse(&call(&env, &sid, json!({"ptr": "#seq=3", "mode": "grep", "pattern": "失败("})).await);
        assert_eq!(v["totalHits"], 0);
        let v = parse(&call(&env, &sid, json!({"ptr": "#seq=3", "mode": "grep", "pattern": "(连接"})).await);
        assert_eq!(v["totalHits"], 0, "子串 \"(连接\" 不在正文里");
        let sid_b = seed(&env, "a(b\nc");
        let v = parse(&call(&env, &sid_b, json!({"ptr": "#seq=3", "mode": "grep", "pattern": "A(B"})).await);
        assert_eq!((v["totalHits"].as_u64(), v["matches"][0]["line"].as_u64()), (Some(1), Some(1)));
        // limit 截条数
        let v = parse(&call(&env, &sid, json!({"ptr": "#seq=3", "mode": "grep", "pattern": "e", "limit": 1})).await);
        assert_eq!((v["matches"].as_array().unwrap().len(), v["truncated"].as_bool()), (1, Some(true)));
        // 空 pattern
        let r = call(&env, &sid, json!({"ptr": "#seq=3", "mode": "grep", "pattern": "  "})).await;
        assert!(!r.ok && r.content.starts_with("INVALID_ARGS"));
        // 总量 16KB
        let long: String = (0..300).map(|i| format!("hit {i} {}", "x".repeat(400))).collect::<Vec<_>>().join("\n");
        let sid_c = seed(&env, &long);
        let r = call(&env, &sid_c, json!({"ptr": "#seq=3", "mode": "grep", "pattern": "hit", "limit": 100, "contextLines": 10})).await;
        let v = parse(&r);
        assert!(r.content.len() < MAX_SLICE_BYTES * 2);
        assert_eq!((v["totalHits"].as_u64(), v["bytesCapped"].as_bool(), v["truncated"].as_bool()), (Some(300), Some(true), Some(true)));
        assert!(serde_json::to_string(&v["matches"]).unwrap().len() <= MAX_SLICE_BYTES + 200);
    }

    #[tokio::test]
    async fn args_mode_reads_call_args() {
        let (_d, env) = env();
        let sid = seed(&env, "已写入");
        // 指向 tool_call 帧：整段参数
        let v = parse(&call(&env, &sid, json!({"ptr": "#seq=2", "mode": "args"})).await);
        assert_eq!(v["toolName"], "write_file");
        let back: Value = serde_json::from_str(v["text"].as_str().unwrap()).unwrap();
        assert_eq!(back["path"], "logs/app.log");
        assert_eq!(v["truncated"], false);
        // 门牌带 :args.<key>：默认 args 模式，字符串原样
        let v = parse(&call(&env, &sid, json!({"ptr": format!("v4log:{sid}#seq=2:args.content")})).await);
        assert_eq!((v["argKey"].as_str(), v["text"].as_str()), (Some("content"), Some("第一行\n第二行")));
        // 指向 tool_result 帧：按 callId 找到对应的 tool_call；非字符串值转 JSON
        let v = parse(&call(&env, &sid, json!({"ptr": "#seq=3", "mode": "args", "argKey": "n"})).await);
        assert_eq!(v["text"], "3");
        // 分页：从第 2 行起带行号
        let v = parse(&call(&env, &sid, json!({"ptr": "#seq=2:args.content", "startLine": 2})).await);
        assert_eq!(v["text"], "2: 第二行");
        // 键不存在
        let r = call(&env, &sid, json!({"ptr": "#seq=2", "mode": "args", "argKey": "nope"})).await;
        assert!(!r.ok && r.content.starts_with("ARG_KEY_NOT_FOUND"), "{r:?}");
        assert!(["content", "n", "path"].iter().all(|k| r.content.contains(k)), "{r:?}");
        // 用户帧没有参数
        let r = call(&env, &sid, json!({"ptr": "#seq=1", "mode": "args"})).await;
        assert!(!r.ok && r.content.starts_with("NOT_TOOL_CALL"), "{r:?}");
        // 超长参数：分页、每次不超过 16K 字符
        let s = &env.sessions;
        let big: String = (0..2000).map(|i| format!("row {i} {}", "y".repeat(50))).collect::<Vec<_>>().join("\n");
        s.append(&sid, FrameType::ToolCall, obj(json!({"name": "write_file", "callId": "call_2", "args": {"content": big}}))).unwrap();
        let v = parse(&call(&env, &sid, json!({"ptr": "#seq=4:args.content"})).await);
        assert_eq!(v["truncated"], true);
        assert!(v["text"].as_str().unwrap().chars().count() <= MAX_ARGS_CHARS);
        assert_eq!(v["startLine"], 1);
    }

    #[tokio::test]
    async fn bad_ptrs_and_missing_sessions() {
        let (_d, env) = env();
        let sid = seed(&env, "x");
        for bad in ["abc", "v4log:", "v4log:../../etc#seq=1", "v4log:s_a#seq=x", "v4log:s_a#seq=1:args.", "#seq=-1", "v4log:a b#seq=1"] {
            let r = call(&env, &sid, json!({"ptr": bad})).await;
            assert!(!r.ok && r.content.starts_with("INVALID_TOOL_PTR"), "{bad}: {r:?}");
        }
        let r = call(&env, &sid, json!({})).await;
        assert!(!r.ok && r.content.starts_with("INVALID_TOOL_PTR"));
        let r = call(&env, &sid, json!({"ptr": "tool:shard1:s_x#call=c1"})).await;
        assert!(!r.ok && r.content.contains("手机端没有 tool: 分卷门牌"), "{r:?}");
        // 格式对、但会话 id 不合法（防穿越）
        let r = call(&env, &sid, json!({"ptr": "v4log:..x#seq=1"})).await;
        assert!(!r.ok, "{r:?}");
        let r = call(&env, &sid, json!({"ptr": "v4log:sessions#seq=1"})).await;
        assert!(!r.ok && r.content.contains("会话 id 不合法"), "{r:?}");
        // 会话不存在
        let r = call(&env, &sid, json!({"ptr": "v4log:s_ffffffffffffffff#seq=1"})).await;
        assert!(!r.ok && r.content.contains("未找到会话 s_ffffffffffffffff"), "{r:?}");
        // 帧不存在
        let r = call(&env, &sid, json!({"ptr": "#seq=99"})).await;
        assert!(!r.ok && r.content.contains("不存在 seq=99"), "{r:?}");
    }

    #[tokio::test]
    async fn unsupported_modes_and_registration() {
        let (_d, env) = env();
        let sid = seed(&env, "x");
        for mode in ["children", "search", "SEARCH"] {
            let r = call(&env, &sid, json!({"ptr": "#seq=3", "mode": mode, "pattern": "x"})).await;
            assert!(!r.ok && r.content.contains("手机端不支持此模式"), "{mode}: {r:?}");
        }
        let r = call(&env, &sid, json!({"ptr": "#seq=3", "mode": "tail"})).await;
        assert!(!r.ok && r.content.starts_with("INVALID_MODE"));
        let reg = ToolRegistry::standard();
        let t = reg.get("tool_log_read").unwrap();
        assert_eq!(reg.required_level("tool_log_read", &json!({"ptr": "#seq=1"})), Level::L1);
        assert!(t.read_only_ok(&json!({})) && t.parallel_safe(&json!({})));
        // 整体只读也能读
        let (_d2, mut env2) = crate::tools::files::tests::env();
        let sid2 = seed(&env2, "只读也能看");
        env2.whole_read_only = true;
        assert_eq!(parse(&call(&env2, &sid2, json!({"ptr": "#seq=3"})).await)["text"], "1: 只读也能看");
    }
}
