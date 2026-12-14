//! 过往回合工具结果折叠（turn-fold + digest），逐语义移植电脑端 2.5.0：
//! - `src/tools/digest-protocol.mjs`：`extractToolDigest`、`renderToolPointer`、`renderSupersededPointer`、
//!   `shouldFoldToolOutput`、`foldToolCallArgs`、`resolveKnownToolDigest`、`detectFoldedArgSentinel`；
//! - `src/agent/context-manager.mjs` 的 `projectTurnFoldFrames`（老帧运行期虚拟折叠那一支）。
//!
//! 手机端的帧都是电脑端所说的「老帧」（没有 `toolPtr` / `turnId`），所以走「虚拟折叠」：
//! - 锚点 user（本回合开头那条）之前的回合 = 过往回合：tool_result 换成「一行摘要 + 门牌 `v4log:<sid>#seq=<n>`」，
//!   只有原文比指针长 32 字符以上才折；同一 supersedeKey（如 `todo_read`）只留最新一次，旧的压成单行；
//!   tool_call 的大入参按字段原地折成 `[FOLDED_ARG: … | ref=v4log:<sid>#seq=<n>:args.<key>]`。
//! - 当前回合：原文照发（超巨型仍走 [`cap_giant_tool_result`]）；工具观察累计过了压力线以后，较早的步做步级遮蔽
//!   （电脑端 v3.0 / v3.3 `step-masker.mjs`，见 [`STEP_MASK_PRESSURE_CHARS`]）。
//!
//! 纯内存投影，绝不改写磁盘上的帧。长度一律按 UTF-16 计（同 JS 的 `.length`）。

use std::collections::HashMap;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Map, Value};

use super::context::{cap_giant_tool_result, content_string};
use super::runtime_tail::{js_trim, utf16_len};
use crate::session::Frame;

/// 单条折叠的余量：原文要比指针长这么多才折（电脑端 `DEFAULT_SINGLE_FOLD_MARGIN`）。
pub const DEFAULT_SINGLE_FOLD_MARGIN: usize = 32;
/// 取回原文的工具名。
pub const TOOL_LOG_READ: &str = "tool_log_read";
/// `tool_log_read` 参数里的门牌字段名（同电脑端 `tool-log-read.mjs` 的 schema）。
pub const TOOL_LOG_READ_PTR_FIELD: &str = "ptr";
/// 注册了 `tool_log_read` 时拼进 ② manual 的回查协议（电脑端 `TOOL_LOG_READ_MANUAL_NOTE`；
/// 手机端只有 v4log 门牌、回查模式由工具自己的说明给出，所以去掉了 `tool:` 门牌与模式清单）。
pub const TOOL_LOG_READ_MANUAL_NOTE: &str = "【折叠工具回查协议】历史上下文中的 `[TOOL_REF v4log:...]`、`[TOOL_SUPERSEDED ...]` 或 `[FOLDED_ARG:... ref=...]` 为确定性折叠指针。需查看原文、检索细节或回看大入参时，调用 `tool_log_read`，把门牌填进 `ptr` 参数；严禁把 `[FOLDED_ARG:...]` 占位符直接当真实参数传给任何写入工具。";

/// 摘要模板（电脑端 `DIGEST_KINDS` 里手机端工具用得到的几类；别的工具一律 `Auto`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DigestKind {
    FileRead,
    FileEdit,
    Search,
    Json,
    Text,
    Auto,
}

/// 折叠策略（手机端只用到 `turn-end` 与 `never`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FoldPolicy {
    TurnEnd,
    Never,
}

/// 一个工具的 digest 声明（电脑端 `resolveKnownToolDigest` 的结果）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DigestSpec {
    pub kind: DigestKind,
    pub target_args: &'static [&'static str],
    pub fold_policy: FoldPolicy,
    /// 同源轮询快照的覆盖键（手机端都是固定字符串）。
    pub supersede_key: Option<String>,
    /// file-read 起始行取哪个入参（电脑端 `offset`；手机端 `read_file_range` 是 `start_line`）。
    pub start_arg: &'static str,
    /// write_file 的 `content` 入参折叠时用 `summarizeWriteFileArg` 写备注。
    pub write_file_note: bool,
}

impl DigestSpec {
    fn new(kind: DigestKind, target_args: &'static [&'static str]) -> Self {
        Self { kind, target_args, fold_policy: FoldPolicy::TurnEnd, supersede_key: None, start_arg: "offset", write_file_note: false }
    }

    fn supersede(mut self, key: &str) -> Self {
        self.supersede_key = Some(key.to_string());
        self
    }
}

const SEARCH_SOUL_TOOLS: &[&str] = &[
    "soul_echo_search",
    "soul_echo_semantic_search",
    "soul_echo_window_search",
    "soul_echo_graph",
    "soul_recall",
    "soul_query",
    "soul_grep",
    "soul_file",
    "soul_sessions",
    "soul_ledger",
    "soul_ledger_trace",
];
const TEXT_SOUL_TOOLS: &[&str] = &["soul_echo_open", "soul_frame"];
const SUPERSEDE_STATUS_TOOLS: &[&str] =
    &["soul_health", "soul_echo_stats", "qq_status", "soul_federation_peers", "dejavu_status", "dejavu_continuity_status", "dualcore_status"];

/// 任意工具名的 digest 声明（电脑端 `resolveKnownToolDigest` + `resolveBuiltinToolDigest`，只留手机端可能出现的）。
pub fn resolve_known_digest(name: &str) -> DigestSpec {
    use DigestKind::*;
    let name = name.trim();
    match name {
        "read_file" => DigestSpec::new(FileRead, &["path", "offset", "limit"]),
        // 手机端独有：按行读，起始行是 start_line
        "read_file_range" => DigestSpec { start_arg: "start_line", ..DigestSpec::new(FileRead, &["path", "start_line", "end_line"]) },
        "write_file" => DigestSpec { write_file_note: true, ..DigestSpec::new(FileEdit, &["path"]) },
        // 电脑端给 edit 类挂的 summarizeEditDeltaArg 没有先调用一次就塞进去了，实际产不出备注；这里同样不写备注
        "edit_file" | "apply_patch" | "multi_edit" | "patch_file" => DigestSpec::new(FileEdit, &["path"]),
        "list_dir" | "glob" | "grep" | "find_files" => DigestSpec::new(Search, &["pattern", "path", "query"]),
        "ask_user" => DigestSpec { fold_policy: FoldPolicy::Never, ..DigestSpec::new(Text, &["question"]) },
        "todo_write" => DigestSpec::new(Json, &[]).supersede("todo"),
        "todo_read" => DigestSpec::new(Json, &[]).supersede("todo_read"),
        TOOL_LOG_READ => DigestSpec::new(Text, &["ptr", "mode", "pattern"]),
        "dejavu_recall" | "dejavu_cards" => DigestSpec::new(Search, &["text", "status", "sessionId"]),
        _ => {
            let status = SUPERSEDE_STATUS_TOOLS.contains(&name);
            let with_status = |s: DigestSpec| if status { s.supersede(name) } else { s };
            if name.starts_with("dejavu_") {
                with_status(DigestSpec::new(Json, &["mode", "sessionId"]))
            } else if SEARCH_SOUL_TOOLS.contains(&name) {
                DigestSpec::new(Search, &["query", "terms", "ptr", "sessionId"])
            } else if TEXT_SOUL_TOOLS.contains(&name) {
                DigestSpec::new(Text, &["ptr", "sessionId", "seq"])
            } else if name.starts_with("qq_") || name.starts_with("soul_federation_") {
                with_status(DigestSpec::new(Json, &["groupId", "peer", "limit"]))
            } else if name.starts_with("soul_") || name.starts_with("dualcore_") {
                with_status(DigestSpec::new(Json, &["action", "name", "path", "peerId"]))
            } else {
                DigestSpec::new(Auto, &[])
            }
        }
    }
}

// —— JS 语义的小工具 ——

fn slice16(s: &str, from: usize, to: usize) -> String {
    let units: Vec<u16> = s.encode_utf16().collect();
    String::from_utf16_lossy(&units[from.min(units.len())..to.min(units.len())])
}

/// JS 数字的 `String(n)`（整数不带小数点）。
fn js_number(n: &serde_json::Number) -> String {
    if let Some(i) = n.as_i64() {
        i.to_string()
    } else if let Some(u) = n.as_u64() {
        u.to_string()
    } else {
        let f = n.as_f64().unwrap_or(f64::NAN);
        format!("{f}")
    }
}

/// JS 的 `String(v)`。
fn js_str(v: &Value) -> String {
    match v {
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => js_number(n),
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().map(|x| if x.is_null() { String::new() } else { js_str(x) }).collect::<Vec<_>>().join(","),
        Value::Object(_) => "[object Object]".into(),
    }
}

/// JS 的真值判断。
fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|f| f != 0.0 && !f.is_nan()),
        Some(Value::String(s)) => !s.is_empty(),
        Some(_) => true,
    }
}

/// `a || b || …`：第一个真值。
fn first_truthy<'a>(vs: impl IntoIterator<Item = Option<&'a Value>>) -> Option<&'a Value> {
    vs.into_iter().find(|v| truthy(*v)).flatten()
}

/// `a ?? b`：不是 null / undefined 就用它。
fn nullish(v: Option<&Value>) -> Option<&Value> {
    v.filter(|x| !x.is_null())
}

fn field<'a>(obj: Option<&'a Value>, k: &str) -> Option<&'a Value> {
    obj.and_then(|o| o.as_object()).and_then(|m| m.get(k))
}

/// JS 的 `Number(v)`。
fn to_number(v: &Value) -> f64 {
    match v {
        Value::Number(n) => n.as_f64().unwrap_or(f64::NAN),
        Value::Bool(b) => f64::from(u8::from(*b)),
        Value::Null => 0.0,
        Value::String(s) => {
            let t = js_trim(s);
            if t.is_empty() { 0.0 } else { t.parse().unwrap_or(f64::NAN) }
        }
        _ => f64::NAN,
    }
}

fn fmt_num(x: f64) -> String {
    format!("{x}")
}

/// 电脑端 `countLines`。
pub fn count_lines(s: &str) -> usize {
    if s.is_empty() {
        return 0;
    }
    let mut n = 1 + s.bytes().filter(|b| *b == b'\n').count();
    if s.ends_with('\n') {
        n = (n - 1).max(1);
    }
    n
}

/// 电脑端 `formatBytesCompact`。
pub fn format_bytes_compact(bytes: f64) -> String {
    let n = if bytes.is_finite() { bytes.max(0.0) } else { 0.0 };
    if n < 1024.0 {
        format!("{}B", n.round())
    } else if n < 1024.0 * 1024.0 {
        format!("{:.1}KB", n / 1024.0)
    } else {
        format!("{:.2}MB", n / (1024.0 * 1024.0))
    }
}

fn is_js_space(c: char) -> bool {
    c.is_whitespace() || c == '\u{feff}'
}

/// 电脑端 `compactOneLine`：空白压成一个空格、去首尾，超长截到 `max(8, max-3)` 再加 `...`。
pub fn compact_one_line(s: &str, max_len: usize) -> String {
    let mut cleaned = String::with_capacity(s.len());
    let mut in_space = false;
    for c in s.chars() {
        if is_js_space(c) {
            if !in_space {
                cleaned.push(' ');
                in_space = true;
            }
        } else {
            cleaned.push(c);
            in_space = false;
        }
    }
    let cleaned = cleaned.trim_matches(' ').to_string();
    if utf16_len(&cleaned) <= max_len {
        return cleaned;
    }
    format!("{}...", slice16(&cleaned, 0, 8.max(max_len.saturating_sub(3))))
}

fn compact_val(v: Option<&Value>, max_len: usize) -> String {
    match v {
        None | Some(Value::Null) => String::new(),
        Some(x) => compact_one_line(&js_str(x), max_len),
    }
}

fn safe_parse_json(text: &str) -> Option<Value> {
    let t = js_trim(text);
    if !(t.starts_with('{') || t.starts_with('[')) {
        return None;
    }
    serde_json::from_str(t).ok()
}

/// `split(/\r?\n/).map(trim).filter(Boolean)`。
fn nonempty_lines(s: &str) -> Vec<&str> {
    s.split('\n').map(|l| js_trim(l.strip_suffix('\r').unwrap_or(l))).filter(|l| !l.is_empty()).collect()
}

fn is_ascii_word(c: Option<char>) -> bool {
    c.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// 电脑端 `ERROR_LINE_RE`：`/(?:^|\b)(?:error|err|fail…|panic|\[失败\])/i`（`\b` 按 ASCII 词边界）。
fn is_error_line(line: &str) -> bool {
    const WORDS: &[&str] = &[
        "err",
        "fail",
        "exception",
        "traceback",
        "assertionerror",
        "typeerror",
        "referenceerror",
        "syntaxerror",
        "enoent",
        "eacces",
        "panic",
        "[失败]",
    ];
    let lower = line.to_ascii_lowercase();
    WORDS.iter().any(|w| {
        let first = w.chars().next();
        lower.match_indices(w).any(|(i, _)| {
            if i == 0 {
                return true;
            }
            let prev = lower[..i].chars().next_back();
            is_ascii_word(prev) != is_ascii_word(first)
        })
    })
}

/// 电脑端 `extractErrorHead`（老帧：rawResult 就是原文字符串，没有 meta.error）。
fn extract_error_head(content: &str) -> String {
    content.split('\n').map(|l| js_trim(l.strip_suffix('\r').unwrap_or(l))).filter(|l| !l.is_empty()).find(|l| is_error_line(l)).map(|l| compact_one_line(l, 160)).unwrap_or_default()
}

fn format_scalar_arg(v: &Value, max_len: usize) -> String {
    match v {
        Value::String(s) => format!("\"{}\"", compact_one_line(s, max_len).replace('"', "'")),
        Value::Number(_) | Value::Bool(_) => js_str(v),
        Value::Array(a) => format!("[{} items]", a.len()),
        Value::Object(m) => format!("{{{}}}", m.keys().take(3).cloned().collect::<Vec<_>>().join(",")),
        Value::Null => "null".into(),
    }
}

/// 电脑端 `formatTargetArgs`。
pub fn format_target_args(args: &Value, target_args: &[&str], kind: DigestKind) -> String {
    let Some(m) = args.as_object() else { return String::new() };
    let mut pairs = Vec::new();
    if !target_args.is_empty() {
        for k in target_args {
            match m.get(*k) {
                None | Some(Value::Null) => continue,
                Some(Value::String(s)) if s.is_empty() => continue,
                Some(v) => pairs.push(format!("{k}={}", format_scalar_arg(v, 64))),
            }
        }
    } else if kind == DigestKind::Auto {
        for (k, v) in m {
            if pairs.len() >= 2 {
                break;
            }
            match v {
                Value::String(s) if !s.is_empty() && utf16_len(s) <= 80 => pairs.push(format!("{k}={}", format_scalar_arg(v, 56))),
                Value::Number(_) | Value::Bool(_) => pairs.push(format!("{k}={}", js_str(v))),
                _ => {}
            }
        }
    }
    pairs.join(", ")
}

// —— 摘要提取器（电脑端 §4.2，手机端用到的几类）——

fn extract_file_read(args: &Value, content: &str, start_arg: &str) -> String {
    let parsed = safe_parse_json(content);
    let obj = parsed.as_ref();
    let file_path = first_truthy([field(obj, "path"), args.get("path")]).map(js_str).unwrap_or_default();
    let file_label = if file_path.is_empty() { "file".to_string() } else { file_path };
    if let Some(m) = obj.and_then(Value::as_object)
        && (m.contains_key("totalLines") || m.contains_key("startLine"))
    {
        let s = nullish(m.get("startLine")).map(js_str).unwrap_or_else(|| "1".into());
        let e = nullish(m.get("endLine")).map(js_str).unwrap_or_else(|| s.clone());
        let total = nullish(m.get("totalLines")).map(js_str).unwrap_or_else(|| {
            let body = nullish(m.get("content")).map(js_str).unwrap_or_else(|| content.to_string());
            count_lines(&body).to_string()
        });
        let trunc = if truthy(m.get("truncated")) {
            let next = if truthy(m.get("nextStartLine")) { format!(", next=L{}", js_str(&m["nextStartLine"])) } else { String::new() };
            format!(" (truncated{next})")
        } else {
            String::new()
        };
        return format!("{file_label} L{s}-{e}/{total}{trunc}");
    }
    let lines = count_lines(content);
    let start = if truthy(args.get(start_arg)) { to_number(&args[start_arg]) } else { 1.0 };
    let end = start + lines.saturating_sub(1) as f64;
    format!("{file_label} L{}-{} ({lines}L, {})", fmt_num(start), fmt_num(end), format_bytes_compact(content.len() as f64))
}

fn extract_file_edit(args: &Value, content: &str, ok: bool) -> String {
    let parsed = safe_parse_json(content);
    let obj = parsed.as_ref();
    let file_path = first_truthy([field(obj, "path"), args.get("path")]).map(js_str).unwrap_or_default();
    if !ok {
        let label = if file_path.is_empty() { "file" } else { file_path.as_str() };
        return format!("{label} 编辑失败: {}", extract_error_head(content));
    }
    if truthy(field(obj, "hunk")) {
        let hunk = field(obj, "hunk");
        let n = |v: Option<&Value>, d: f64| v.map(to_number).filter(|x| *x != 0.0 && !x.is_nan()).unwrap_or(d);
        let add = n(field(hunk, "addedLines"), 0.0);
        let rem = n(field(hunk, "removedLines"), 0.0);
        let rep = n(field(obj, "replaced"), 1.0);
        return format!("{file_path} +{}/-{} lines (replaced {})", fmt_num(add), fmt_num(rem), fmt_num(rep));
    }
    if let Some(Value::Number(r)) = field(obj, "replaced") {
        let at = if truthy(field(obj, "atLine")) { format!(" @L{}", js_str(field(obj, "atLine").unwrap_or(&Value::Null))) } else { String::new() };
        let bytes = if truthy(field(obj, "bytes")) { field(obj, "bytes").map(to_number).unwrap_or(0.0) } else { 0.0 };
        return format!("{file_path} replaced {}{at} ({})", js_number(r), format_bytes_compact(bytes));
    }
    if let Some(Value::String(c)) = args.get("content") {
        return format!("wrote {file_path} ({}L, {})", count_lines(c), format_bytes_compact(c.len() as f64));
    }
    let body = if content.is_empty() { format!("{file_path} updated") } else { content.to_string() };
    compact_one_line(&body, 140)
}

fn extract_search(content: &str) -> String {
    let parsed = safe_parse_json(content);
    if let Some(obj) = parsed.as_ref() {
        if let Some(m) = obj.as_object() {
            if let Some(Value::Array(matches)) = m.get("matches") {
                let mut counts: Vec<(String, usize)> = Vec::new();
                for x in matches {
                    let f = first_truthy([field(Some(x), "file"), field(Some(x), "path")]).map(js_str).unwrap_or_else(|| "?".into());
                    match counts.iter_mut().find(|(k, _)| *k == f) {
                        Some(e) => e.1 += 1,
                        None => counts.push((f, 1)),
                    }
                }
                let files = counts.len();
                // 稳定排序，命中数多的在前（同 JS 的 sort((a, b) => b[1] - a[1])）
                counts.sort_by_key(|c| std::cmp::Reverse(c.1));
                let top: Vec<String> = counts.iter().take(3).map(|(f, c)| format!("{f}({c})")).collect();
                let total = nullish(m.get("totalMatches")).map(js_str).unwrap_or_else(|| matches.len().to_string());
                let trunc = if truthy(m.get("truncated")) { ", truncated" } else { "" };
                let top = if top.is_empty() { String::new() } else { format!(": {}", top.join("、")) };
                return format!("命中 {total} 处（{files} 文件{trunc}）{top}");
            }
            if let Some(Value::Array(files)) = m.get("files") {
                let total = nullish(m.get("count")).map(js_str).unwrap_or_else(|| files.len().to_string());
                let top = files.iter().take(5).map(|x| if x.is_null() { String::new() } else { js_str(x) }).collect::<Vec<_>>().join(", ");
                let trunc = if truthy(m.get("truncated")) { " (truncated)" } else { "" };
                let top = if top.is_empty() { String::new() } else { format!(": {}", compact_one_line(&top, 110)) };
                return format!("匹配 {total} 个文件{trunc}{top}");
            }
            let arr_key = ["hits", "results", "items", "sessions", "entries", "cards", "nodes", "windows", "matches"]
                .into_iter()
                .find(|k| m.get(*k).is_some_and(Value::is_array));
            if let Some(k) = arr_key {
                let arr = m[k].as_array().expect("刚检查过是数组");
                let total = nullish(m.get("total")).or_else(|| nullish(m.get("count"))).map(js_str).unwrap_or_else(|| arr.len().to_string());
                let ids: Vec<String> = arr
                    .iter()
                    .take(3)
                    .map(|it| match it {
                        Value::String(s) => compact_one_line(s, 36),
                        Value::Object(_) => {
                            let ks = ["ptr", "path", "file", "sessionId", "id", "title", "name"];
                            compact_val(first_truthy(ks.iter().map(|k| it.get(*k))), 42)
                        }
                        other => js_str(other),
                    })
                    .filter(|s| !s.is_empty())
                    .collect();
                let label = if k != "hits" { format!(" ({k})") } else { String::new() };
                let ids = if ids.is_empty() { String::new() } else { format!(": {}", ids.join(" | ")) };
                return format!("命中 {total} 条{label}{ids}");
            }
        }
        return extract_json(Some(obj), content);
    }
    let lines = nonempty_lines(content);
    if lines.is_empty() {
        return "0 hits".into();
    }
    static FOOTER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^（共\s*\d+").expect("合法正则"));
    let has_footer = FOOTER.is_match(lines[lines.len() - 1]);
    let items = if has_footer { &lines[..lines.len() - 1] } else { &lines[..] };
    let top = items.iter().take(3).map(|l| compact_one_line(l, 48)).collect::<Vec<_>>().join(" | ");
    format!("{} items{}", items.len(), if top.is_empty() { String::new() } else { format!(": {top}") })
}

fn extract_json(obj: Option<&Value>, content: &str) -> String {
    match obj {
        Some(Value::Array(a)) => {
            let sample: Vec<String> = a
                .iter()
                .take(3)
                .map(|it| match it {
                    Value::Object(m) => {
                        let id = first_truthy(["id", "name", "title", "ptr"].iter().map(|k| m.get(*k)));
                        match id {
                            Some(v) => compact_val(Some(v), 36),
                            None => compact_one_line(&m.keys().take(3).cloned().collect::<Vec<_>>().join(","), 36),
                        }
                    }
                    other => compact_val(Some(other), 36),
                })
                .collect();
            format!("array[{}]{}", a.len(), if sample.is_empty() { String::new() } else { format!(": {}", sample.join(", ")) })
        }
        Some(Value::Object(m)) => {
            let mut parts: Vec<String> = Vec::new();
            if let Some(Value::Bool(b)) = m.get("ok") {
                parts.push(format!("ok={b}"));
            }
            for k in ["status", "phase", "stage"] {
                if let Some(v) = m.get(k).filter(|v| !v.is_null() && !v.is_object() && !v.is_array()) {
                    parts.push(format!("{k}={}", js_str(v)));
                }
            }
            if let Some(v) = m.get("delivered") {
                parts.push(format!("delivered={}", js_str(v)));
            }
            if truthy(m.get("error")) {
                parts.push(format!("err={}", compact_val(m.get("error"), 80)));
            }
            for k in ["count", "total", "totalMatches", "activeCount", "hits"].into_iter().filter(|k| m.get(*k).is_some_and(Value::is_number)).take(2) {
                parts.push(format!("{k}={}", js_str(&m[k])));
            }
            if let Some((k, Value::Array(v))) = m.iter().find(|(_, v)| v.is_array()) {
                let top: Vec<String> = v
                    .iter()
                    .take(3)
                    .map(|it| match it {
                        Value::Object(o) => compact_val(first_truthy(["id", "name", "callId", "ptr", "title", "status"].iter().map(|k| o.get(*k))), 32),
                        other => compact_val(Some(other), 32),
                    })
                    .filter(|s| !s.is_empty())
                    .collect();
                parts.push(format!("{k}[{}]{}", v.len(), if top.is_empty() { String::new() } else { format!("({})", top.join(", ")) }));
            }
            if parts.is_empty() {
                let keys: Vec<&str> = m.keys().map(String::as_str).collect();
                parts.push(format!("keys=[{}{}]", keys.iter().take(8).copied().collect::<Vec<_>>().join(", "), if keys.len() > 8 { ", ..." } else { "" }));
            }
            compact_one_line(&parts.join(" | "), 160)
        }
        _ => extract_text(content, true),
    }
}

fn extract_text(content: &str, ok: bool) -> String {
    let lines = nonempty_lines(content);
    if lines.is_empty() {
        return "(empty)".into();
    }
    let err_line = lines.iter().find(|l| is_error_line(l));
    if !ok && let Some(l) = err_line {
        return compact_one_line(l, 140);
    }
    static HEADING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^#{1,3}\s+").expect("合法正则"));
    let first = lines.iter().find(|l| HEADING.is_match(l)).copied().unwrap_or(lines[0]);
    let last = if lines.len() > 1 { lines[lines.len() - 1] } else { "" };
    if !last.is_empty() && last != first && utf16_len(first) + utf16_len(last) < 120 {
        format!("{} ... {}", compact_one_line(first, 64), compact_one_line(last, 56))
    } else {
        compact_one_line(first, 140)
    }
}

/// 一条工具结果的确定性摘要（电脑端 `extractToolDigest`）：(摘要, 目标入参行)。
pub fn extract_tool_digest(spec: &DigestSpec, args: &Value, content: &str, ok: bool) -> (String, String) {
    let summary = match spec.kind {
        DigestKind::FileRead => extract_file_read(args, content, spec.start_arg),
        DigestKind::FileEdit => extract_file_edit(args, content, ok),
        DigestKind::Search => extract_search(content),
        DigestKind::Json => extract_json(safe_parse_json(content).as_ref(), content),
        DigestKind::Text => extract_text(content, ok),
        DigestKind::Auto => match safe_parse_json(content) {
            Some(p) => extract_json(Some(&p), content),
            None => extract_text(content, ok),
        },
    };
    (compact_one_line(&summary, 180), format_target_args(args, spec.target_args, spec.kind))
}

/// 折叠指针（电脑端 `renderToolPointer`，非紧凑形态，没有耗时与高亮）。
pub fn render_tool_pointer(ptr: &str, tool: &str, ok: bool, orig_bytes: usize, orig_lines: usize, target_line: &str, summary: &str) -> String {
    let mut lines = vec![format!("[TOOL_REF {ptr} | {tool} | {} | {}/{orig_lines}L]", if ok { "ok" } else { "err" }, format_bytes_compact(orig_bytes as f64))];
    if !target_line.is_empty() {
        lines.push(format!("target: {target_line}"));
    }
    if !summary.is_empty() {
        lines.push(format!("digest: {summary}"));
    }
    lines.join("\n")
}

/// 被同源新快照覆盖的旧结果（电脑端 `renderSupersededPointer`；老帧没有 digestSummary，所以没有摘要段）。
pub fn render_superseded_pointer(by_call_id: &str, ptr: &str, tool: &str) -> String {
    format!("[TOOL_SUPERSEDED by={by_call_id} | {ptr} | {tool}]")
}

/// 原文比指针长 32 字符以上才折（电脑端 `shouldFoldToolOutput`，单条）。
pub fn should_fold(raw: &str, pointer: &str, policy: FoldPolicy) -> bool {
    policy != FoldPolicy::Never && utf16_len(raw) > utf16_len(pointer) + DEFAULT_SINGLE_FOLD_MARGIN
}

// —— 入参折叠（电脑端 §5.1）——

/// `Number.prototype.toLocaleString('en-US')`（整数）。
fn group_thousands(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// 电脑端 `summarizeWriteFileArg`。
fn summarize_write_file_arg(key: &str, value: &str) -> String {
    if key != "content" {
        return String::new();
    }
    static EXPORTS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?m)^\s*export\s+(?:async\s+)?(?:function|class|const|let)\s+([A-Za-z_$][A-Za-z0-9_$]*)").expect("合法正则")
    });
    let names: Vec<&str> = EXPORTS.captures_iter(value).take(4).filter_map(|c| c.get(1).map(|m| m.as_str())).collect();
    if names.is_empty() { format!("{} lines", count_lines(value)) } else { format!("exports=[{}]", names.join(", ")) }
}

fn json_len16(v: &Value) -> usize {
    utf16_len(&serde_json::to_string(v).unwrap_or_default())
}

fn arg_placeholder(key: &str, value: &Value, spec: &DigestSpec, base_ptr: &str) -> Option<String> {
    let r = format!("{base_ptr}:args.{key}");
    let note = match value {
        Value::String(s) if spec.write_file_note => compact_one_line(&summarize_write_file_arg(key, s), 72),
        _ => String::new(),
    };
    match value {
        Value::String(s) => {
            let chars = group_thousands(utf16_len(s));
            let lines = count_lines(s);
            if !note.is_empty() {
                return Some(format!("[FOLDED_ARG: {chars} chars / {lines} lines | {note} | ref={r}]"));
            }
            let head = compact_one_line(s, 32).replace('\'', "\"");
            Some(format!("[FOLDED_ARG: {chars} chars / {lines} lines | head: '{head}' | ref={r}]"))
        }
        Value::Array(a) => {
            let bytes = serde_json::to_string(value).unwrap_or_default().len();
            let item_keys = a
                .iter()
                .find_map(Value::as_object)
                .map(|o| format!(" | itemKeys=[{}]", o.keys().take(5).cloned().collect::<Vec<_>>().join(", ")))
                .unwrap_or_default();
            Some(format!("[FOLDED_ARG_ARRAY: {} items / {}{item_keys} | ref={r}]", a.len(), format_bytes_compact(bytes as f64)))
        }
        Value::Object(o) => {
            let bytes = serde_json::to_string(value).unwrap_or_default().len();
            let keys = o.keys().take(6).cloned().collect::<Vec<_>>().join(", ");
            Some(format!("[FOLDED_ARG_OBJECT: keys=[{keys}] / {} | ref={r}]", format_bytes_compact(bytes as f64)))
        }
        _ => None,
    }
}

/// 字段级原地折叠（电脑端 `foldToolCallArgs`）：只折「原 JSON 比占位符 JSON 长」的顶层字段。没折任何字段返回 None。
pub fn fold_tool_call_args(args: &Map<String, Value>, spec: &DigestSpec, base_ptr: &str) -> Option<Map<String, Value>> {
    let mut out = Map::new();
    let mut did = false;
    for (k, v) in args {
        if matches!(v, Value::Null | Value::Number(_) | Value::Bool(_)) {
            out.insert(k.clone(), v.clone());
            continue;
        }
        match arg_placeholder(k, v, spec, base_ptr) {
            Some(p) if json_len16(v) > json_len16(&Value::String(p.clone())) => {
                out.insert(k.clone(), Value::String(p));
                did = true;
            }
            _ => {
                out.insert(k.clone(), v.clone());
            }
        }
    }
    did.then_some(out)
}

static SENTINEL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*\[FOLDED_ARG(?:_ARRAY|_OBJECT)?:").expect("合法正则"));

/// 参数树里有没有被模型照抄进来的折叠占位符（电脑端 `detectFoldedArgSentinel`）：返回命中路径。
pub fn detect_folded_arg_sentinel(v: &Value) -> Option<String> {
    fn walk(v: &Value, path: String, depth: usize) -> Option<String> {
        if depth > 24 {
            return None;
        }
        match v {
            Value::String(s) => SENTINEL.is_match(s).then_some(path),
            Value::Array(a) => a.iter().enumerate().find_map(|(i, x)| walk(x, format!("{path}[{i}]"), depth + 1)),
            Value::Object(m) => m.iter().find_map(|(k, x)| walk(x, format!("{path}.{k}"), depth + 1)),
            _ => None,
        }
    }
    walk(v, "args".into(), 0)
}

/// 执行前的占位符守卫（电脑端 `createFoldedArgSentinelGuard`）：`tool_log_read` 放行，其余命中就拒绝。
pub fn folded_arg_guard(tool: &str, args: &Value) -> Option<String> {
    if tool == TOOL_LOG_READ {
        return None;
    }
    detect_folded_arg_sentinel(args)
        .map(|p| format!("检测到历史入参折叠占位符（{p}），禁止直接作为真实参数写入；请传入完整内容或先用 tool_log_read 按 ref 读回原文"))
}

// —— 投影 ——

fn tool_failed(f: &Frame, body: &str) -> bool {
    f.fields.get("ok") == Some(&Value::Bool(false)) || body.starts_with("[失败]")
}

fn already_placeholder(raw: &str) -> bool {
    raw.starts_with("[TOOL_REF ")
        || raw.starts_with("[TOOL_SUPERSEDED ")
        || raw.contains("[... 历史工具输出已折卷")
        || raw.contains("[... 超巨型工具输出已做确定性门牌截断")
}

// —— 本回合内的步级遮蔽（电脑端 v3.0 Stage 1 / v3.3 `src/memory/huanqi/step-masker.mjs`，对齐 v4.2.4 差距 K-02）——
// 本回合工具观察累计没过压力线时一个字节都不动（保护前缀缓存）；过线以后，最近 3 步保留原文，更早的大段只读输出
// 折成无损指针（门牌 `v4log:<sid>#seq=<n>`，`tool_log_read` 能取回原文）。遮蔽边界按 3 步一批跳，免得每一步都改写前缀。
// 永不遮蔽：失败的、写入 / 变更类工具（按名字）或 `fold_policy = never` 的、短于 1200 字的、已经是指针的。

/// 本回合工具观察累计超过这么多字（UTF-16）才开始遮蔽（约 4.3 万 token）。
pub const STEP_MASK_PRESSURE_CHARS: usize = 96_000;
/// 最近几步保留原文。
pub const STEP_MASK_KEEP_STEPS: usize = 3;
/// 短于这么多字的不遮蔽。
pub const STEP_MASK_MIN_CHARS: usize = 1_200;
/// 遮蔽边界的步幅。
pub const STEP_MASK_BATCH_STRIDE: usize = 3;

/// 分批遮蔽的截止波次（电脑端 `computeStepMaskBatchCutoff`）：`[0, cutoff)` 的波次允许遮蔽，cutoff 按步幅阶梯跳（2 → 5 → 8 …）。
pub fn step_mask_batch_cutoff(total_waves: usize, keep: usize, stride: usize) -> usize {
    let keep = keep.max(1);
    let stride = stride.max(1);
    let eligible = total_waves.saturating_sub(keep);
    if eligible == 0 {
        return 0;
    }
    if stride == 1 {
        return eligible;
    }
    let anchor = stride - 1;
    if eligible < anchor {
        return 0;
    }
    anchor + (eligible - anchor) / stride * stride
}

/// 写入 / 变更类工具（电脑端 `isProtectedMutationTool`）：输出短、承载状态契约，本回合内不遮蔽。
pub fn is_protected_mutation_tool(name: &str) -> bool {
    static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(?:write|edit|patch|delete|remove|create|mkdir|rename|move|commit|push|apply|save|set_|update_|put_|post_)").expect("正则写错了"));
    !name.trim().is_empty() && RE.is_match(name)
}

/// 本回合（`seq >= anchor`）的工具结果按「步」编号：连续的一串 tool_result 是同一步，中间隔了调用、回答或用户消息就是下一步。
/// 返回（帧下标 → 步号，总步数）。
fn current_turn_waves(frames: &[Frame], anchor: u64) -> (HashMap<usize, usize>, usize) {
    let mut waves = HashMap::new();
    let mut wave: Option<usize> = None;
    let mut in_run = false;
    for (i, f) in frames.iter().enumerate() {
        if f.seq < anchor {
            continue;
        }
        match f.kind.as_str() {
            "tool_result" => {
                if !in_run {
                    wave = Some(wave.map_or(0, |w| w + 1));
                    in_run = true;
                }
                waves.insert(i, wave.unwrap_or(0));
            }
            "tool_call" | "assistant" | "user" => in_run = false,
            _ => {}
        }
    }
    (waves, wave.map_or(0, |w| w + 1))
}

/// 发给模型前的帧投影（电脑端 `projectTurnFoldFrames` 的老帧分支）。
///
/// `anchor_seq` 是本回合开头那条 user 帧；seq 比它小的工具帧属于过往回合。`enabled = false` 或没有锚点时
/// 只做超巨型截断（同关掉 turn-fold 的电脑端 sticky 模式）。本回合内过了压力线做步级遮蔽（见上）。返回新帧，输入不动。
pub fn project_turn_fold(frames: &[Frame], session_id: &str, anchor_seq: Option<u64>, enabled: bool) -> Vec<Frame> {
    project_turn_fold_stats(frames, session_id, anchor_seq, enabled).0
}

/// 步级遮蔽的统计（这一次投影的），给上下文统计用。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StepMaskStats {
    pub masked: u32,
    /// 省下的 token（UTF-16 长度 / 2.2，同电脑端 `savedTokens`）。
    pub saved_tokens: u64,
}

/// 同 [`project_turn_fold`]，外加步级遮蔽的统计。
pub fn project_turn_fold_stats(frames: &[Frame], session_id: &str, anchor_seq: Option<u64>, enabled: bool) -> (Vec<Frame>, StepMaskStats) {
    let sid = session_id.trim();
    let anchor = match anchor_seq {
        Some(a) if enabled && !sid.is_empty() => a,
        _ => return (frames.iter().map(|f| cap_giant_tool_result(f, session_id)).collect(), StepMaskStats::default()),
    };
    let mut stats = StepMaskStats::default();
    let past = |f: &Frame| f.seq < anchor;

    // 第一遍：调用入参配对 + 每个 supersedeKey 在过往回合里最新的一次
    let mut call_args: HashMap<&str, &Value> = HashMap::new();
    let mut latest: HashMap<String, (usize, String)> = HashMap::new();
    for (i, f) in frames.iter().enumerate() {
        if f.kind == "tool_call"
            && let (Some(id), Some(a)) = (f.str_field("callId"), f.fields.get("args").filter(|a| a.is_object()))
        {
            call_args.insert(id, a);
        }
        if f.kind == "tool_result"
            && past(f)
            && let Some(key) = resolve_known_digest(f.str_field("name").unwrap_or("")).supersede_key
        {
            let by = f.str_field("callId").filter(|s| !s.is_empty()).map(str::to_string).unwrap_or_else(|| format!("seq_{}", f.seq));
            latest.insert(key, (i, by));
        }
    }

    // 本回合的步级遮蔽：先算压力，没过线就不动
    let (waves, total_waves) = current_turn_waves(frames, anchor);
    let pressure: usize = waves.keys().map(|&i| utf16_len(&content_string(frames[i].fields.get("content")))).sum();
    let cutoff = if pressure > STEP_MASK_PRESSURE_CHARS { step_mask_batch_cutoff(total_waves, STEP_MASK_KEEP_STEPS, STEP_MASK_BATCH_STRIDE) } else { 0 };

    let empty = Value::Object(Map::new());
    let out: Vec<Frame> = frames
        .iter()
        .enumerate()
        .map(|(idx, f)| {
            let name = f.str_field("name").filter(|s| !s.is_empty()).unwrap_or("tool");
            let ptr = format!("v4log:{sid}#seq={}", f.seq);
            match f.kind.as_str() {
                "tool_result" if !past(f) && waves.get(&idx).is_some_and(|&w| w < cutoff) => {
                    let spec = resolve_known_digest(name);
                    let raw = content_string(f.fields.get("content"));
                    let protected = spec.fold_policy == FoldPolicy::Never
                        || is_protected_mutation_tool(name)
                        || tool_failed(f, &raw)
                        || utf16_len(&raw) < STEP_MASK_MIN_CHARS
                        || already_placeholder(&raw)
                        || raw.starts_with("[STEP_MASK ");
                    if protected {
                        return cap_giant_tool_result(f, session_id);
                    }
                    let args = f.str_field("callId").and_then(|id| call_args.get(id).copied()).unwrap_or(&empty);
                    let (summary, target) = extract_tool_digest(&spec, args, &raw, true);
                    let lines = if raw.is_empty() { 0 } else { raw.split('\n').count() };
                    let pointer = render_tool_pointer(&ptr, name, true, raw.len(), lines, &target, &summary);
                    // 至少净省 35% 才遮蔽
                    if utf16_len(&pointer) * 100 >= utf16_len(&raw) * 65 {
                        return cap_giant_tool_result(f, session_id);
                    }
                    stats.masked += 1;
                    stats.saved_tokens += (utf16_len(&raw).saturating_sub(utf16_len(&pointer)) as f64 / 2.2).ceil() as u64;
                    let mut g = f.clone();
                    g.fields.insert("content".into(), Value::String(pointer));
                    g
                }
                "tool_call" if past(f) => {
                    let spec = resolve_known_digest(name);
                    if spec.fold_policy != FoldPolicy::Never
                        && let Some(args) = f.fields.get("args").and_then(Value::as_object)
                        && let Some(folded) = fold_tool_call_args(args, &spec, &ptr)
                    {
                        let mut g = f.clone();
                        g.fields.insert("args".into(), Value::Object(folded));
                        return g;
                    }
                    f.clone()
                }
                "tool_result" if past(f) => {
                    let spec = resolve_known_digest(name);
                    let with_content = |text: String| {
                        let mut g = f.clone();
                        g.fields.insert("content".into(), Value::String(text));
                        g
                    };
                    // 被同源的新快照覆盖：压成单行
                    if let Some(key) = &spec.supersede_key
                        && let Some((li, by)) = latest.get(key)
                        && *li > idx
                    {
                        return with_content(render_superseded_pointer(by, &ptr, name));
                    }
                    let raw = content_string(f.fields.get("content"));
                    if spec.fold_policy == FoldPolicy::Never || already_placeholder(&raw) {
                        return cap_giant_tool_result(f, session_id);
                    }
                    let args = f.str_field("callId").and_then(|id| call_args.get(id).copied()).unwrap_or(&empty);
                    let ok = !tool_failed(f, &raw);
                    let (summary, target) = extract_tool_digest(&spec, args, &raw, ok);
                    let lines = if raw.is_empty() { 0 } else { raw.split('\n').count() };
                    let pointer = render_tool_pointer(&ptr, name, ok, raw.len(), lines, &target, &summary);
                    if should_fold(&raw, &pointer, spec.fold_policy) { with_content(pointer) } else { f.clone() }
                }
                _ => cap_giant_tool_result(f, session_id),
            }
        })
        .collect();
    (out, stats)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fr(seq: u64, kind: &str, fields: Value) -> Frame {
        Frame { seq, t: 0, kind: kind.into(), fields: fields.as_object().cloned().unwrap_or_default() }
    }

    fn content(f: &Frame) -> &str {
        f.str_field("content").unwrap_or("")
    }

    const SID: &str = "s_0123456789abcdef";

    fn long_file() -> String {
        (1..=60).map(|i| format!("第 {i} 行：这里是文件正文，内容足够长，折叠才划算。")).collect::<Vec<_>>().join("\n")
    }

    /// 过往回合的工具结果折成「摘要 + 门牌」；当前回合给原文；输入帧不变。
    #[test]
    fn past_turn_folded_current_kept() {
        let body = long_file();
        let frames = vec![
            fr(1, "user", json!({"text": "读 a.md"})),
            fr(2, "tool_call", json!({"callId": "c1", "name": "read_file", "args": {"path": "a.md"}})),
            fr(3, "tool_result", json!({"callId": "c1", "name": "read_file", "content": body})),
            fr(4, "assistant", json!({"text": "读完了"})),
            fr(5, "user", json!({"text": "再读一次"})),
            fr(6, "tool_call", json!({"callId": "c2", "name": "read_file", "args": {"path": "a.md"}})),
            fr(7, "tool_result", json!({"callId": "c2", "name": "read_file", "content": body})),
        ];
        let before = frames.clone();
        let out = project_turn_fold(&frames, SID, Some(5), true);
        assert_eq!(frames, before, "输入帧不动");
        let folded = content(&out[2]);
        let bytes = format_bytes_compact(body.len() as f64);
        assert_eq!(
            folded,
            format!("[TOOL_REF v4log:{SID}#seq=3 | read_file | ok | {bytes}/60L]\ntarget: path=\"a.md\"\ndigest: a.md L1-60 (60L, {bytes})")
        );
        assert_eq!(content(&out[6]), body, "当前回合原文");
        assert_eq!(out[1], frames[1], "短入参不折");
    }

    /// 短结果（原文不比指针长 32 字符以上）不折；ask_user（never）不折；开关关掉不折。
    #[test]
    fn short_never_and_disabled_not_folded() {
        let frames = vec![
            fr(1, "user", json!({"text": "一"})),
            fr(2, "tool_call", json!({"callId": "c1", "name": "list_dir", "args": {}})),
            fr(3, "tool_result", json!({"callId": "c1", "name": "list_dir", "content": "a.md\nb/"})),
            fr(4, "tool_call", json!({"callId": "q", "name": "ask_user", "args": {"question": "?"}})),
            fr(5, "tool_result", json!({"callId": "q", "name": "ask_user", "content": "用户回答了：".repeat(40)})),
            fr(6, "tool_call", json!({"callId": "r", "name": "read_file", "args": {"path": "x"}})),
            fr(7, "tool_result", json!({"callId": "r", "name": "read_file", "content": long_file()})),
            fr(8, "user", json!({"text": "二"})),
        ];
        let out = project_turn_fold(&frames, SID, Some(8), true);
        assert_eq!(content(&out[2]), "a.md\nb/");
        assert_eq!(content(&out[4]), content(&frames[4]));
        assert!(content(&out[6]).starts_with("[TOOL_REF "));
        let off = project_turn_fold(&frames, SID, Some(8), false);
        assert_eq!(off, frames, "关掉就原样（只有超巨型截断）");
        assert_eq!(project_turn_fold(&frames, SID, None, true), frames, "没有锚点就不折");
    }

    /// 分批遮蔽的截止线：按 3 步一批阶梯跳（电脑端 computeStepMaskBatchCutoff 的数值）。
    #[test]
    fn step_mask_cutoff_steps_in_batches() {
        let got: Vec<usize> = (0..=14).map(|n| step_mask_batch_cutoff(n, 3, 3)).collect();
        assert_eq!(got, [0, 0, 0, 0, 0, 2, 2, 2, 5, 5, 5, 8, 8, 8, 11]);
        assert_eq!(step_mask_batch_cutoff(10, 3, 1), 7, "步幅 1 就是逐格滑");
        assert!(is_protected_mutation_tool("write_file") && !is_protected_mutation_tool("soul_ledger_append") && is_protected_mutation_tool("todo_write"));
        assert!(!is_protected_mutation_tool("grep") && !is_protected_mutation_tool(""));
    }

    /// 本回合内：没过压力线一个字节都不动；过线后较早的大段只读输出折成指针，最近 3 步、写入类、失败的、短的不动。
    #[test]
    fn step_mask_only_under_pressure() {
        let big = |tag: &str| format!("{tag}\n") + &"src/a.rs:1: fn some_function_name() {}\n".repeat(500);
        // 本回合 8 步：每步一个 grep，第 2 步是写文件，第 3 步失败
        let mut frames = vec![fr(1, "user", json!({"text": "查"}))];
        let mut seq = 2;
        for step in 0..8 {
            let (name, content) = match step {
                1 => ("write_file", big("写")),
                2 => ("grep", format!("[失败] {}", big("错"))),
                _ => ("grep", big(&format!("第{step}步"))),
            };
            frames.push(fr(seq, "tool_call", json!({"callId": format!("c{step}"), "name": name, "args": {"pattern": "fn"}})));
            frames.push(fr(seq + 1, "tool_result", json!({"callId": format!("c{step}"), "name": name, "content": content})));
            seq += 2;
        }
        let total: usize = frames.iter().filter(|f| f.kind == "tool_result").map(|f| utf16_len(content(f))).sum();
        assert!(total > STEP_MASK_PRESSURE_CHARS, "造的数据要过压力线：{total}");
        let (out, stats) = project_turn_fold_stats(&frames, SID, Some(1), true);
        assert_eq!(stats.masked, 3, "第 0、3、4 步");
        assert!(stats.saved_tokens > 10_000, "{stats:?}");
        let res: Vec<String> = out.iter().filter(|f| f.kind == "tool_result").map(|f| content(f).to_string()).collect();
        // 8 步、保留 3 步、步幅 3：截止线 5，第 0..4 步可以遮
        assert!(res[0].starts_with(&format!("[TOOL_REF v4log:{SID}#seq=3 | grep | ok |")), "{}", res[0].chars().take(60).collect::<String>());
        assert!(res[1].starts_with("写"), "写入类不遮");
        assert!(res[2].starts_with("[失败]"), "失败的不遮");
        assert!(res[3].starts_with("[TOOL_REF ") && res[4].starts_with("[TOOL_REF "));
        for r in &res[5..] {
            assert!(r.starts_with("第"), "最近 3 步保留原文");
        }
        // 没过压力线：同样 8 步，每步只有一小段，全部原样
        let small: Vec<Frame> = frames
            .iter()
            .map(|f| {
                let mut g = f.clone();
                if g.kind == "tool_result" {
                    g.fields.insert("content".into(), json!("src/a.rs:1: fn x() {}\n".repeat(80)));
                }
                g
            })
            .collect();
        assert_eq!(project_turn_fold(&small, SID, Some(1), true), small, "没过压力线一个字节都不动");
    }

    /// 同一 supersedeKey 的旧结果压成单行，最新一次照常折。
    #[test]
    fn supersede_old_snapshots() {
        let todo = "- [x] 第一件事情已经完成了\n- [ ] 第二件事情还在进行当中\n- [ ] 第三件事情还没有开始做呢".repeat(5);
        let frames = vec![
            fr(1, "user", json!({"text": "一"})),
            fr(2, "tool_call", json!({"callId": "t1", "name": "todo_read", "args": {}})),
            fr(3, "tool_result", json!({"callId": "t1", "name": "todo_read", "content": todo})),
            fr(4, "tool_call", json!({"callId": "t2", "name": "todo_read", "args": {}})),
            fr(5, "tool_result", json!({"callId": "t2", "name": "todo_read", "content": todo})),
            fr(6, "user", json!({"text": "二"})),
            fr(7, "tool_call", json!({"callId": "t3", "name": "todo_read", "args": {}})),
            fr(8, "tool_result", json!({"callId": "t3", "name": "todo_read", "content": todo})),
        ];
        let out = project_turn_fold(&frames, SID, Some(6), true);
        assert_eq!(content(&out[2]), format!("[TOOL_SUPERSEDED by=t2 | v4log:{SID}#seq=3 | todo_read]"));
        assert!(content(&out[4]).starts_with(&format!("[TOOL_REF v4log:{SID}#seq=5 | todo_read | ok |")), "{}", content(&out[4]));
        assert_eq!(content(&out[7]), todo, "当前回合不参与覆盖");
    }

    /// 过往回合的大入参按字段折成占位符；占位符守卫拦得住照抄。
    #[test]
    fn past_args_folded_and_sentinel_guarded() {
        let big = "export function hello() {}\n".to_string() + &"const x = 1;\n".repeat(40);
        let frames = vec![
            fr(1, "user", json!({"text": "写"})),
            fr(2, "tool_call", json!({"callId": "w", "name": "write_file", "args": {"path": "a.js", "content": big}})),
            fr(3, "tool_result", json!({"callId": "w", "name": "write_file", "content": "已写入 a.js（533 字节）"})),
            fr(4, "user", json!({"text": "好"})),
        ];
        let out = project_turn_fold(&frames, SID, Some(4), true);
        let args = out[1].fields["args"].clone();
        assert_eq!(args["path"], "a.js");
        let ph = args["content"].as_str().unwrap();
        assert_eq!(ph, format!("[FOLDED_ARG: {} chars / 41 lines | exports=[hello] | ref=v4log:{SID}#seq=2:args.content]", utf16_len(&big)));
        assert!(folded_arg_guard("write_file", &json!({"path": "a.js", "content": ph})).unwrap().contains("args.content"));
        assert_eq!(folded_arg_guard(TOOL_LOG_READ, &json!({"ptr": ph})), None);
        assert_eq!(folded_arg_guard("write_file", &json!({"content": "普通"})), None);
    }

    #[test]
    fn digest_templates() {
        let s = |name: &str, args: Value, c: &str, ok: bool| extract_tool_digest(&resolve_known_digest(name), &args, c, ok);
        assert_eq!(s("grep", json!({"pattern": "fn"}), "a.rs:1: fn a\nb.rs:2: fn b\n（共 2 处）", true), ("2 items: a.rs:1: fn a | b.rs:2: fn b".into(), "pattern=\"fn\"".into()));
        assert_eq!(s("edit_file", json!({"path": "a"}), "[失败] 没找到 old_text", false).0, "a 编辑失败: [失败] 没找到 old_text");
        assert_eq!(s("write_file", json!({"path": "a", "content": "x\ny"}), "已写入", true).0, "wrote a (2L, 3B)");
        assert_eq!(s("read_file_range", json!({"path": "a", "start_line": 10}), "一\n二\n三", true).0, "a L10-12 (3L, 11B)");
        assert_eq!(s("soul_health", json!({}), "{\"ok\":true,\"checks\":[{\"name\":\"ledger\"}]}", true).0, "ok=true | checks[1](ledger)");
        assert_eq!(s("some_mcp", json!({"q": "猫"}), "# 标题\n正文\n结尾", true), ("# 标题 ... 结尾".into(), "q=\"猫\"".into()));
        assert!(is_error_line("TypeError: x") && is_error_line("中文error") && !is_error_line("terror") && is_error_line("[失败] x"));
        // 同 JS：`\b\[` 要求前面是词字符，所以句中「空格 + [失败]」不算
        assert!(!is_error_line("x [失败]"));
        assert_eq!(compact_one_line("  a \n\t b  ", 140), "a b");
        assert_eq!(compact_one_line(&"字".repeat(20), 10), format!("{}...", "字".repeat(8)));
        assert_eq!(group_thousands(1234567), "1,234,567");
        assert_eq!(count_lines("a\nb\n"), 2);
    }
}
