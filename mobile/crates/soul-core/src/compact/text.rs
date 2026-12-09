//! JS 语义的字符串 / 正则工具与检查点用到的纯函数（移植电脑端 2.5.0：
//! `checkpoint-timeline.mjs`、`session-threads.mjs`、`db/echo-graph-hmm.mjs`、`db/echo-graph-builder.mjs`、
//! `organs/compaction.mjs`、`db/echo-windows.mjs`、`llm/context-window.mjs`）。
//!
//! 规格 §0 的陷阱都在这里收口：
//! - 长度、截断、`padEnd` 一律按 **UTF-16 码元**算（[`len16`] / [`slice16`] / [`pad_end16`]）；截在代理对中间时整字丢弃。
//! - JS 正则的 `\b` `\d` 只认 ASCII：写成 `(?-u:\b)`、`[0-9]`；`.` 不匹配 `\n \r \u2028 \u2029`；
//!   `\s` 和 `trim` 含 `\u00a0 \u3000 \ufeff`（Rust 的 `\s` / `trim` 不含 `\ufeff`、却含 `\u0085`），全部用 [`JS_WS`] 显式写出。
//! - `Number(x)`、`String(x)`、真假值照 JS（[`js_number`] / [`js_string`] / [`js_truthy`]）。
//! - `regex` 不支持反向引用：`sanitizeRuleText` 里的 `(.{4,32}?)\1{1,}` 由 [`fold_repeats`] 手写（规格 §15.1 第 6 条）。
//!
//! 已知的细微出入（只在罕见字符上出现）：`(?i)` 按 Unicode 折叠（开尔文符号 K 会匹配 k，JS 非 u 模式不会）；
//! `.{0,12}` 这类计数按字符算，JS 按码元算（只有扩展区汉字 / emoji 落在中间时不同）。

use std::cmp::Ordering;
use std::sync::LazyLock;

use chrono::{Datelike, Timelike};
use regex::Regex;
use serde_json::Value;

use crate::session::Frame;

// —— JS 语义基础 ——

/// JS 正则 `\s` 的字符集（也是 `String.prototype.trim` 去掉的字符）。
pub const JS_WS: &str = r"[\t\n\x0B\x0C\r \x{A0}\x{1680}\x{2000}-\x{200A}\x{2028}\x{2029}\x{202F}\x{205F}\x{3000}\x{FEFF}]";
/// JS 正则 `.`（无 `s` 标志）。
const JS_DOT: &str = r"[^\n\r\x{2028}\x{2029}]";

pub fn is_js_ws(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\u{0B}' | '\u{0C}' | '\r' | ' ' | '\u{A0}' | '\u{1680}' | '\u{2000}'..='\u{200A}' | '\u{2028}' | '\u{2029}' | '\u{202F}' | '\u{205F}' | '\u{3000}' | '\u{FEFF}')
}

/// `s.trim()`
pub fn js_trim(s: &str) -> &str {
    s.trim_matches(is_js_ws)
}

/// `s.trimStart()`
pub fn js_trim_start(s: &str) -> &str {
    s.trim_start_matches(is_js_ws)
}

/// `s.replace(/\s+/g, ' ')`
pub fn collapse_ws(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_ws = false;
    for c in s.chars() {
        if is_js_ws(c) {
            if !in_ws {
                out.push(' ');
            }
            in_ws = true;
        } else {
            out.push(c);
            in_ws = false;
        }
    }
    out
}

/// `s.length`（UTF-16 码元）。
pub fn len16(s: &str) -> usize {
    s.chars().map(char::len_utf16).sum()
}

/// `s.slice(0, n)`（UTF-16 码元）。截在代理对中间时把这半个字整体丢掉（JS 会留下孤立代理）。
pub fn slice16(s: &str, n: usize) -> String {
    let mut used = 0;
    let mut end = 0;
    for (i, c) in s.char_indices() {
        let w = c.len_utf16();
        if used + w > n {
            return s[..i].to_string();
        }
        used += w;
        end = i + c.len_utf8();
    }
    s[..end].to_string()
}

/// `s.padEnd(n)`（UTF-16 码元，补空格）。
pub fn pad_end16(s: &str, n: usize) -> String {
    let l = len16(s);
    if l >= n { s.to_string() } else { format!("{s}{}", " ".repeat(n - l)) }
}

/// JS 的字符串比较（按 UTF-16 码元逐个比）。
pub fn cmp16(a: &str, b: &str) -> Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}

/// `Math.round`（0.5 向 +∞）。
pub fn js_round(x: f64) -> f64 {
    (x + 0.5).floor()
}

pub fn round4(x: f64) -> f64 {
    js_round(x * 1e4) / 1e4
}

pub fn round6(x: f64) -> f64 {
    js_round(x * 1e6) / 1e6
}

/// `Number(x)`：缺省（undefined）→ NaN，`null` → 0，`''` → 0，`'12'` → 12。
pub fn js_number(v: Option<&Value>) -> f64 {
    match v {
        None => f64::NAN,
        Some(Value::Null) => 0.0,
        Some(Value::Bool(b)) => f64::from(u8::from(*b)),
        Some(Value::Number(n)) => n.as_f64().unwrap_or(f64::NAN),
        Some(Value::String(s)) => str_to_number(s),
        Some(Value::Array(a)) => match a.as_slice() {
            [] => 0.0,
            [one] => str_to_number(&js_string(one)),
            _ => f64::NAN,
        },
        Some(Value::Object(_)) => f64::NAN,
    }
}

fn str_to_number(s: &str) -> f64 {
    let t = js_trim(s);
    if t.is_empty() {
        return 0.0;
    }
    match t {
        "Infinity" | "+Infinity" => return f64::INFINITY,
        "-Infinity" => return f64::NEG_INFINITY,
        _ => {}
    }
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        return u64::from_str_radix(hex, 16).map(|v| v as f64).unwrap_or(f64::NAN);
    }
    if t.chars().any(|c| c.is_alphabetic() && c != 'e' && c != 'E') {
        return f64::NAN;
    }
    t.parse::<f64>().unwrap_or(f64::NAN)
}

/// JS 真假值。缺省（undefined）为假。
pub fn js_truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|f| f != 0.0 && !f.is_nan()),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(_)) | Some(Value::Object(_)) => true,
    }
}

/// `String(x)`。
pub fn js_string(v: &Value) -> String {
    match v {
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => match (n.as_i64(), n.as_u64()) {
            (Some(i), _) => i.to_string(),
            (_, Some(u)) => u.to_string(),
            _ => fmt_num(n.as_f64().unwrap_or(f64::NAN)),
        },
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().map(|x| if x.is_null() { String::new() } else { js_string(x) }).collect::<Vec<_>>().join(","),
        Value::Object(_) => "[object Object]".into(),
    }
}

/// 数字转字符串（整数不带小数点，同 JS）。
pub fn fmt_num(x: f64) -> String {
    if x.is_nan() {
        "NaN".into()
    } else if x.is_infinite() {
        if x > 0.0 { "Infinity".into() } else { "-Infinity".into() }
    } else if x.fract() == 0.0 && x.abs() < 1e21 {
        format!("{}", x as i64)
    } else {
        format!("{x}")
    }
}

/// `String(x ?? '')`：缺省或 null 时为空串。
pub fn js_string_or_empty(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => String::new(),
        Some(x) => js_string(x),
    }
}

/// `String(x || '')`：假值时为空串。
pub fn js_string_truthy(v: Option<&Value>) -> String {
    if js_truthy(v) { js_string(v.expect("真值一定存在")) } else { String::new() }
}

// —— 时间格式化（checkpoint-timeline.mjs §3）——

/// 东八区（分钟）。手机端固定用它，同电脑端默认值。
pub const TZ_OFFSET_MINUTES: i64 = 480;

pub struct Parts {
    pub ymd: String,
    pub md: String,
    pub hm: String,
    pub hour_key: String,
    pub day_index: i64,
}

/// `shiftedParts`：epochMs 不是正数时按 0 算。
pub fn shifted_parts(epoch_ms: i64, tz: i64) -> Parts {
    let ms = epoch_ms.max(0);
    let shifted = ms + tz * 60_000;
    let dt = chrono::DateTime::from_timestamp_millis(shifted).unwrap_or_default();
    let (y, m, d, hh, mm) = (dt.year(), dt.month(), dt.day(), dt.hour(), dt.minute());
    Parts {
        ymd: format!("{y}-{m:02}-{d:02}"),
        md: format!("{m:02}-{d:02}"),
        hm: format!("{hh:02}:{mm:02}"),
        hour_key: format!("{y}-{m:02}-{d:02} {hh:02}"),
        day_index: shifted.div_euclid(86_400_000),
    }
}

/// `formatAbsFull` → `YYYY-MM-DD HH:MM`
pub fn format_abs_full(ms: i64, tz: i64) -> String {
    let p = shifted_parts(ms, tz);
    format!("{} {}", p.ymd, p.hm)
}

/// `formatAbsSpan`（`tEnd || tStart`）。
pub fn format_abs_span(t_start: i64, t_end: i64, tz: i64) -> String {
    let a = shifted_parts(t_start, tz);
    let b = shifted_parts(if t_end != 0 { t_end } else { t_start }, tz);
    if a.ymd == b.ymd && a.hm == b.hm {
        format!("{} {}", a.md, a.hm)
    } else if a.ymd == b.ymd {
        format!("{} {}–{}", a.md, a.hm, b.hm)
    } else if b.day_index == a.day_index + 1 {
        format!("{} {}–次日 {}", a.md, a.hm, b.hm)
    } else {
        format!("{} {}–{} {}", a.md, a.hm, b.md, b.hm)
    }
}

/// `formatGapLabel`
pub fn format_gap_label(gap_ms: i64) -> String {
    let mins = js_round(gap_ms as f64 / 60_000.0).max(1.0);
    if mins < 90.0 {
        return format!("—— 间隔约 {} 分钟 ——", fmt_num(mins));
    }
    let hours = js_round(mins / 60.0);
    if hours < 36.0 {
        return format!("—— 间隔约 {} 小时 ——", fmt_num(hours));
    }
    format!("—— 间隔约 {} 天 ——", fmt_num(js_round(hours / 24.0)))
}

/// `formatCheckpointTailAge`：包尾用的「最近检查点覆盖到 MM-DD HH:MM，距今约 N 分钟」。不是检查点帧时返回空串。
pub fn format_checkpoint_tail_age(frame: &Frame, now_ms: i64, tz: i64) -> String {
    let ts_end = frame.fields.get("timelineState").and_then(|t| t.get("coveredEndMs"));
    let end = if js_truthy(ts_end) {
        js_number(ts_end)
    } else if js_truthy(frame.fields.get("coveredEndMs")) {
        js_number(frame.fields.get("coveredEndMs"))
    } else {
        frame.t as f64
    };
    if !end.is_finite() || end <= 0.0 {
        return String::new();
    }
    let end = end as i64;
    let mins = js_round((now_ms - end).max(0) as f64 / 60_000.0);
    let ago = if mins < 1.0 {
        "不足 1 分钟".to_string()
    } else if mins < 90.0 {
        format!("约 {} 分钟", fmt_num(mins))
    } else if mins < 2160.0 {
        format!("约 {} 小时", fmt_num(js_round(mins / 60.0)))
    } else {
        format!("约 {} 天", fmt_num(js_round(mins / 1440.0)))
    };
    let p = shifted_parts(end, tz);
    format!("最近检查点覆盖到 {} {}，距今{ago}", p.md, p.hm)
}

// —— 正则（原文照抄，按 §0 改写）——

fn re(p: &str) -> Regex {
    Regex::new(p).unwrap_or_else(|e| panic!("正则写错了：{p}：{e}"))
}

static RE_ADD_META: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)<ADDITIONAL_METADATA>(?s:.)*?</ADDITIONAL_METADATA>"));
static RE_HOST_TAGS: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)</?(?:USER_REQUEST|CONTEXT_SUMMARY|SYSTEM_MESSAGE)>"));
static INJECT_BLOCK: LazyLock<Regex> = LazyLock::new(|| re(r"Current runtime context\.(?s:.)*?Current DeepSeek Harness Web GUI URL:[^\n]*"));
static INJECT_SR: LazyLock<Regex> = LazyLock::new(|| re(r"<system-reminder>(?s:.)*?</system-reminder>"));

static ZH_PARTICLE_SPLIT: LazyLock<Regex> = LazyLock::new(|| re("[的了着过吗呢吧啊呀哦嘛啦么把被给让是在有也都就又很太这那我你他她它们和与及或跟]+"));
static CJK_RUN: LazyLock<Regex> = LazyLock::new(|| re(r"[\x{3400}-\x{4DBF}\x{4E00}-\x{9FFF}]+"));
static ASCII_TOKEN: LazyLock<Regex> = LazyLock::new(|| re(r"[A-Za-z][A-Za-z0-9_-]{1,31}"));

static FILE_OR_PATH: LazyLock<Regex> = LazyLock::new(|| {
    re(r"(?:[A-Za-z0-9_.-]+/)+[A-Za-z0-9_.-]+\.[A-Za-z0-9]{1,8}|(?-u:\b)[A-Za-z0-9_-]{2,48}\.(?:mjs|cjs|js|ts|tsx|jsx|rs|py|sql|sqlite|db|json|toml|yaml|yml|md|sh|ps1|cmd|exe|dll|css|html|wgsl|proto)(?-u:\b)")
});
static CAMEL_CASE: LazyLock<Regex> = LazyLock::new(|| re(r"(?-u:\b)[A-Z][a-z0-9]{1,20}(?:[A-Z][a-z0-9]{1,20})+(?-u:\b)|(?-u:\b)[a-z][a-z0-9]{1,20}(?:[A-Z][a-z0-9]{1,20})+(?-u:\b)"));
static SNAKE_KEBAB: LazyLock<Regex> = LazyLock::new(|| re(r"(?-u:\b)[A-Za-z][A-Za-z0-9]{1,24}(?:[_-][A-Za-z0-9]{2,24})+(?-u:\b)"));
static DOMAIN_TOKEN: LazyLock<Regex> = LazyLock::new(|| re(r"(?-u:\b)[A-Za-z][A-Za-z0-9-]{2,28}(?-u:\b)"));
static DATE_ID: LazyLock<Regex> = LazyLock::new(|| re(r"^[0-9]{4}-[0-9]{2}-[0-9]{2}$"));
static LETTER_NUM_ID: LazyLock<Regex> = LazyLock::new(|| re(r"^[a-z]-[0-9]+$"));
static LEADING_DOT_SLASH: LazyLock<Regex> = LazyLock::new(|| re(r"^\./+"));

static MODEL_INVENTED_TIME: LazyLock<Regex> = LazyLock::new(|| {
    re(&format!(
        r"(?:(?-u:\b)20[0-9]{{2}}[-/年][0-9]{{1,2}}(?:[-/月][0-9]{{1,2}})?|[0-9]{{1,2}}月[0-9]{{1,2}}[日号]|(?-u:\b)(?:[01]?[0-9]|2[0-3]):[0-5][0-9](?-u:\b)|(?:凌晨|早上|上午|中午|下午|傍晚|晚上|深夜){JS_WS}*[0-9]{{1,2}}{JS_WS}*[点时])"
    ))
});
static BARE_RELATIVE_TIME: LazyLock<Regex> =
    LazyLock::new(|| re("(?:刚才|刚刚才?|此前|之前|以前|昨天|前天|昨晚|今早|今天|明天|上次|上回|稍早|前不久|不久前|一会儿前|几分钟前|几小时前|刚刚)"));
static RULE_PREFIX: LazyLock<Regex> = LazyLock::new(|| re("^(?:好的[，,。！!]?|明白[，,。！!]?|收到[，,。！!]?|请问[，, ]?|帮我)"));

static RE_FLIP: LazyLock<Regex> = LazyLock::new(|| {
    re(&format!("(?:改[为成]采用|改[为成]只|推翻|否决|放弃原|取消原|回滚至|原计划{JS_DOT}{{0,12}}改|改弦更张|撤回方案|改为先|不走{JS_DOT}{{0,8}}方案)"))
});
static RE_DECIDE: LazyLock<Regex> = LazyLock::new(|| re("(?:决定|拍板|定下来|就这么定|按这个|确认(?:采用|方案|使用)|选[择定]|定在|就用)"));
static RE_DONE: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)(?:已完成|做完了|修好了|已修复|已落地|已提交|全部通过|跑通|已定稿|已创建|已归档|搞定了|pass(?-u:\b)|已解决)"));
static RE_AGREE: LazyLock<Regex> = LazyLock::new(|| re("(?:约定|记得|以后|下次|答应|别忘了|按规范|务必|严禁|不能|铁律|红线)"));
static RE_FIND: LazyLock<Regex> = LazyLock::new(|| re("(?:发现|核实|查明|根因|定位|排查|原因[是在]|实测|测出|确认是|不兼容|报错|结论)"));
static RE_RELATIONAL: LazyLock<Regex> =
    LazyLock::new(|| re("(?:好累|有点累|太累|烦心|开心|高兴|难过|郁闷|谢谢|感谢|辛苦|分享|聊聊|陪我|心情|压力大|睡不着|早点休息|哈哈|抱抱|委屈|兴奋|想你)"));
pub(crate) static RE_PROBLEM: LazyLock<Regex> = LazyLock::new(|| re("(?i)(?:[？?]|报错|失败|卡住|问题|bug|error|异常|怎么|为何|为什么|崩溃|超时)"));
pub(crate) static RE_PENDING: LazyLock<Regex> = LazyLock::new(|| re("请|需要|帮|计划|待|下一步"));
static TITLE_TMP_FILE: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)^(?:output|input|temp|tmp|index|main)\.[a-z0-9]+$"));
static ENTITY_PREFIX: LazyLock<Regex> = LazyLock::new(|| re("^(?:file|sym|tech|id|pkg|mod|dom):"));

static OPENAI_OVERFLOW: LazyLock<Regex> = LazyLock::new(|| {
    re(r"(?i)(?:context_length_exceeded|maximum\s+context\s+length|too\s+many\s+tokens|reduce\s+the\s+length\s+of\s+the\s+messages|prompt\s+is\s+too\s+long|input\s+(?:length|tokens?)\s+exceeds?|token\s+limit\s+exceeded|exceeds?\s+(?:the\s+)?(?:model'?s?\s+)?(?:maximum\s+)?context)".replace(r"\s", JS_WS).as_str())
});
static ANTHROPIC_OVERFLOW: LazyLock<Regex> = LazyLock::new(|| {
    re(r"(?i)(?:prompt\s+is\s+too\s+long|input\s+(?:is\s+)?too\s+long|exceed(?:s|ed)?\s+(?:the\s+)?maximum\s+(?:allowed\s+)?(?:number\s+of\s+)?tokens|max_tokensDOT*context|context\s+window\s+exceeded)".replace(r"\s", JS_WS).replace("DOT", JS_DOT).as_str())
});
static GEMINI_OVERFLOW: LazyLock<Regex> = LazyLock::new(|| {
    re(r"(?i)(?:exceeds?\s+the\s+maximum\s+number\s+of\s+tokens|input\s+token\s+countDOT*exceeds?|token\s+count\s+exceeds|request\s+payload\s+size\s+exceeds|context\s+length\s+exceeded)".replace(r"\s", JS_WS).replace("DOT", JS_DOT).as_str())
});
static GENERIC_OVERFLOW: LazyLock<Regex> = LazyLock::new(|| {
    re(r"(?i)(?:context_length_exceeded|prompt\s+is\s+too\s+long|maximum\s+context\s+length|exceeds?\s+the\s+maximum\s+number\s+of\s+tokens)".replace(r"\s", JS_WS).as_str())
});

// —— 文本清洗（§6.1）——

/// `stripInject`（organs/compaction.mjs）。
pub fn strip_inject(s: &str) -> String {
    let s = INJECT_BLOCK.replace_all(s, "\n");
    INJECT_SR.replace_all(&s, "\n").into_owned()
}

const INJECTED_PREFIXES: [&str; 6] = ["<system-reminder>", "Current runtime context.", "Instructions from:", "Image-gen workbench canvas:", "[MNEMON", "⛬ 压缩索引"];

/// `isInjectedText`（db/echo-windows.mjs）。
pub fn is_injected_text(s: &str) -> bool {
    let t = js_trim_start(s);
    INJECTED_PREFIXES.iter().any(|p| t.starts_with(p))
}

/// 帧上的字段。
pub fn field<'a>(f: &'a Frame, k: &str) -> Option<&'a Value> {
    f.fields.get(k)
}

/// `cleanDialogFrameText`：user / assistant 帧去掉宿主包裹和注入块；既视感续接帧取原文；其余为空。
pub fn clean_dialog_frame_text(f: &Frame) -> String {
    match f.kind.as_str() {
        "user" | "assistant" => {
            let v = field(f, "text").filter(|v| !v.is_null()).or_else(|| field(f, "content").filter(|v| !v.is_null()));
            let raw = v.map(js_string).unwrap_or_default();
            let raw = RE_ADD_META.replace_all(&raw, "");
            let raw = RE_HOST_TAGS.replace_all(&raw, "");
            let cleaned = strip_inject(js_trim(&raw));
            let cleaned = js_trim(&cleaned);
            if !cleaned.is_empty() {
                return if is_injected_text(cleaned) { String::new() } else { cleaned.to_string() };
            }
            match field(f, "images").and_then(Value::as_array) {
                Some(imgs) if f.kind == "user" && !imgs.is_empty() => format!("[附带 {} 张图片]", imgs.len()),
                _ => String::new(),
            }
        }
        "system" | "summary" if f.sub_kind() == Some("dejavu-continuity") => js_trim(&js_string_truthy(field(f, "text"))).to_string(),
        _ => String::new(),
    }
}

/// `isDialogueLikeFrame`
pub fn is_dialogue_like(f: &Frame) -> bool {
    matches!(f.kind.as_str(), "user" | "assistant") || (matches!(f.kind.as_str(), "system" | "summary") && f.sub_kind() == Some("dejavu-continuity"))
}

// —— 主题词（db/echo-graph-hmm.mjs §6.2-6.3）——

const ZH_STOPWORDS: &[&str] = &[
    "我们", "你们", "他们", "她们", "它们", "这个", "那个", "这些", "那些", "什么", "怎么", "怎样", "为何", "为啥", "可以", "不能", "能够", "应该", "已经", "正在", "一下", "一些",
    "一个", "一样", "一直", "一起", "一般", "因为", "所以", "但是", "不过", "如果", "然后", "接着", "现在", "目前", "今天", "明天", "昨天", "刚才", "这里", "那里", "哪里",
    "需要", "想要", "知道", "觉得", "认为", "看看", "看下", "帮我", "请问", "麻烦", "问题", "时候", "地方", "东西", "事情", "就是", "还是", "或者", "不是", "没有", "非常",
    "比较", "稍微", "继续", "开始", "进行", "关于", "通过", "使用", "还有", "好的", "谢谢", "你好", "您好", "话题", "换个", "聊聊", "说说", "讲讲", "顺便", "顺带", "问下",
    "问一", "如何", "是否", "能否", "有没有", "为什么", "怎么样",
];
const EN_STOPWORDS: &[&str] = &[
    "the", "and", "for", "that", "this", "with", "from", "have", "not", "are", "was", "were", "will", "can", "could", "should", "would", "about", "into", "then", "than",
    "what", "when", "where", "which", "how", "why", "please", "help", "make", "need", "want", "just", "also", "some", "more", "only", "very", "here", "there", "they",
    "them", "your", "our", "their", "been", "being", "does", "did", "has", "had", "but", "all", "any", "out", "off", "over", "under", "again", "let", "lets", "talk",
    "topic", "switch",
];

/// `extractTopicTerms(text, {maxTerms})`
pub fn extract_topic_terms(text: &str, max_terms: usize) -> Vec<String> {
    let raw_full = slice16(text, 2000);
    let raw = js_trim(&raw_full);
    if raw.is_empty() {
        return Vec::new();
    }
    let max_terms = if max_terms == 0 { 64 } else { max_terms };
    let mut primary: Vec<String> = Vec::new();
    let mut secondary: Vec<String> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut push = |target: &mut Vec<String>, term: String| {
        if !term.is_empty() && seen.insert(term.clone()) {
            target.push(term);
        }
    };
    for m in ASCII_TOKEN.find_iter(raw) {
        let tok = m.as_str().to_lowercase();
        let tok = tok.trim_matches(|c| c == '-' || c == '_').to_string();
        if len16(&tok) < 2 || EN_STOPWORDS.contains(&tok.as_str()) || tok.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        push(&mut primary, tok);
    }
    for run in CJK_RUN.find_iter(raw) {
        for clause in ZH_PARTICLE_SPLIT.split(run.as_str()) {
            if len16(clause) < 2 {
                continue;
            }
            let chars: Vec<char> = clause.chars().collect();
            let n = chars.len();
            if n < 2 {
                continue;
            }
            let bg = |i: usize| -> String { [chars[i], chars[i + 1]].iter().collect() };
            let mut i = 0;
            while i + 1 < n {
                let b = bg(i);
                if !ZH_STOPWORDS.contains(&b.as_str()) {
                    push(&mut primary, b);
                }
                i += 2;
            }
            if n % 2 == 1 && n >= 3 {
                let b = bg(n - 2);
                if !ZH_STOPWORDS.contains(&b.as_str()) {
                    push(&mut primary, b);
                }
            }
            let mut i = 1;
            while i + 1 < n {
                let b = bg(i);
                if !ZH_STOPWORDS.contains(&b.as_str()) {
                    push(&mut secondary, b);
                }
                i += 2;
            }
        }
    }
    primary.into_iter().chain(secondary).take(max_terms).collect()
}

/// 保持首次出现顺序的去重。
pub fn dedupe(items: &[String]) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    items.iter().filter(|x| seen.insert(x.as_str())).cloned().collect()
}

/// `computeTopicSimilarity(cur, bagKeys)` → (similarity, sharedTerms)
pub fn compute_topic_similarity(cur: &[String], bag: &[String]) -> (f64, Vec<String>) {
    let cur = dedupe(cur);
    let bag_set: std::collections::HashSet<&str> = bag.iter().map(String::as_str).collect();
    if cur.is_empty() || bag_set.is_empty() {
        return (0.0, Vec::new());
    }
    let shared: Vec<String> = cur.iter().filter(|t| bag_set.contains(t.as_str())).cloned().collect();
    let inter = shared.len() as f64;
    if shared.is_empty() {
        return (0.0, shared);
    }
    let union = cur.len() as f64 + bag_set.len() as f64 - inter;
    let min_size = cur.len().min(bag_set.len()) as f64;
    let jaccard = if union > 0.0 { inter / union } else { 0.0 };
    let overlap = if min_size > 0.0 { inter / min_size } else { 0.0 };
    (round6(0.4 * jaccard + 0.6 * overlap), shared)
}

// —— 强实体（db/echo-graph-builder.mjs §6.4）——

const ENTITY_STOPWORDS: &[&str] = &[
    "http", "https", "json", "utf8", "utf-8", "null", "true", "false", "undefined", "error", "errors", "index", "config", "default", "string", "number", "object", "array",
    "boolean", "return", "import", "export", "const", "function", "class", "async", "await", "promise", "result", "results", "status", "value", "values", "items", "item",
    "data", "file", "files", "path", "text", "name", "type", "kind", "node", "nodes", "edge", "edges", "true_value", "false_value", "todo", "note", "warn", "info", "debug",
    "localhost", "index.html", "index.js", "index.mjs", "package.json", "system-reminder", "current-runtime", "runtime-context", "user-info", "tool-call", "tool-result",
    "assistant-message", "user-message", "utf16le", "base64", "sha256", "readme.md", "content-type", "cache-control",
];
const KNOWN_DOMAIN_ENTITIES: &[&str] = &[
    "agentsoul", "antigravity", "aurabot", "workbuddy", "snowluma", "onebot", "webgpu", "wgpu", "egui", "sqlite", "fts5", "onnx", "bge-m3", "gsas-ii", "fullprof", "rietveld",
    "webview2", "comfyui", "ffmpeg", "nvenc", "webcodecs", "packspec", "unitarylab", "deepseek", "anthropic", "mcp", "hmm", "lru", "dsh", "agy", "wal", "ipc", "sse", "dpapi",
    "napi", "cors", "csrf",
];

fn is_entity_stop(s: &str) -> bool {
    ENTITY_STOPWORDS.contains(&s)
}

/// `extractStrongEntities(text, {maxEntities})`。区间用字节偏移（只比较相对位置，和 JS 的码元偏移等价）。
pub fn extract_strong_entities(text: &str, max_entities: usize) -> Vec<String> {
    let raw = slice16(text, 4000);
    if js_trim(&raw).is_empty() {
        return Vec::new();
    }
    let max = if max_entities == 0 { 24 } else { max_entities };
    let mut out: Vec<String> = Vec::new();
    let mut claimed: Vec<(usize, usize)> = Vec::new();
    let overlaps = |claimed: &[(usize, usize)], s: usize, e: usize| claimed.iter().any(|&(a, b)| s < b && e > a);
    let add = |out: &mut Vec<String>, claimed: &mut Vec<(usize, usize)>, norm: String, s: usize, e: usize| {
        if len16(&norm) < 3 || out.contains(&norm) || is_entity_stop(&norm) {
            return;
        }
        out.push(norm);
        if e > s {
            claimed.push((s, e));
        }
    };
    for m in FILE_OR_PATH.find_iter(&raw) {
        let (s, e) = (m.start(), m.end());
        if overlaps(&claimed, s, e) {
            continue;
        }
        let cleaned = LEADING_DOT_SLASH.replace(m.as_str(), "").to_lowercase();
        let parts: Vec<&str> = cleaned.split('/').filter(|p| !p.is_empty()).collect();
        let Some(last) = parts.last() else { continue };
        let norm = if parts.len() >= 2 { parts[parts.len() - 2..].join("/") } else { parts[0].to_string() };
        if norm.is_empty() || is_entity_stop(&norm) || is_entity_stop(last) {
            continue;
        }
        add(&mut out, &mut claimed, format!("file:{norm}"), s, e);
        if out.len() >= max {
            return out;
        }
    }
    for m in CAMEL_CASE.find_iter(&raw) {
        let (s, e) = (m.start(), m.end());
        if overlaps(&claimed, s, e) || len16(m.as_str()) < 6 {
            continue;
        }
        let norm = m.as_str().to_lowercase();
        if is_entity_stop(&norm) {
            continue;
        }
        add(&mut out, &mut claimed, format!("sym:{norm}"), s, e);
        if out.len() >= max {
            return out;
        }
    }
    for m in SNAKE_KEBAB.find_iter(&raw) {
        let (s, e) = (m.start(), m.end());
        if overlaps(&claimed, s, e) {
            continue;
        }
        let tok = m.as_str().to_lowercase();
        if len16(&tok) < 5 || DATE_ID.is_match(&tok) || LETTER_NUM_ID.is_match(&tok) || is_entity_stop(&tok) {
            continue;
        }
        add(&mut out, &mut claimed, format!("id:{tok}"), s, e);
        if out.len() >= max {
            return out;
        }
    }
    for m in DOMAIN_TOKEN.find_iter(&raw) {
        let (s, e) = (m.start(), m.end());
        if overlaps(&claimed, s, e) {
            continue;
        }
        let tok = m.as_str().to_lowercase();
        if !KNOWN_DOMAIN_ENTITIES.contains(&tok.as_str()) {
            continue;
        }
        add(&mut out, &mut claimed, format!("dom:{tok}"), s, e);
        if out.len() >= max {
            return out;
        }
    }
    out
}

// —— 规则标题（session-threads.mjs §6.5）——

const TITLE_NOISE_TOKENS: &[&str] = &[
    "is", "to", "in", "of", "on", "at", "by", "or", "as", "an", "be", "do", "no", "ok", "id", "file", "files", "txt", "json", "jsonl", "mjs", "js", "ts", "rs", "md", "http",
    "https", "user", "request", "assistant", "system", "output", "error", "true", "false", "null",
];
const TITLE_MAX: usize = 14;

/// `buildRuleThreadTitle(topicBag, entities, fallback)`；topicBag 是保持插入序的 (词, 计数)。
pub fn build_rule_thread_title(bag: &[(String, u64)], entities: &[String], fallback: &str) -> String {
    let mut ranked: Vec<&(String, u64)> = bag.iter().filter(|(k, _)| len16(k) >= 2 && !TITLE_NOISE_TOKENS.contains(&k.to_lowercase().as_str())).collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| len16(&b.0).cmp(&len16(&a.0))));

    let mut pieces: Vec<String> = Vec::new();
    let mut len = 0usize;
    for ent in entities {
        let stripped = ENTITY_PREFIX.replace(ent, "");
        let clean = stripped.split('/').next_back().unwrap_or("").to_string();
        if clean.is_empty() || len16(&clean) > TITLE_MAX || TITLE_TMP_FILE.is_match(&clean) {
            continue;
        }
        let lower = clean.to_lowercase();
        if TITLE_NOISE_TOKENS.contains(&lower.as_str()) || pieces.iter().any(|p| p.to_lowercase() == lower) {
            continue;
        }
        if len + len16(&clean) + usize::from(!pieces.is_empty()) <= TITLE_MAX {
            pieces.push(clean.clone());
            len += len16(&clean) + usize::from(pieces.len() > 1);
            break;
        }
    }
    for (term, _) in ranked {
        let tl = term.to_lowercase();
        if pieces.iter().any(|p| {
            let pl = p.to_lowercase();
            pl.contains(&tl) || tl.contains(&pl)
        }) {
            continue;
        }
        let add = len16(term) + usize::from(!pieces.is_empty());
        if len + add > TITLE_MAX {
            continue;
        }
        pieces.push(term.clone());
        len += add;
        if pieces.len() >= 3 || len >= 10 {
            break;
        }
    }
    if !pieces.is_empty() {
        return slice16(&pieces.join("·"), TITLE_MAX);
    }
    let fb = collapse_ws(fallback);
    let fb = js_trim(&fb);
    if fb.is_empty() { "对话主题".into() } else { slice16(fb, TITLE_MAX) }
}

// —— 规则版正文（checkpoint-timeline.mjs §7.10-7.12）——

/// `(.{4,32}?)\1{1,}` 全局替换为 `$1`：紧邻重复的片段只留一份（按 UTF-16 码元，规格 §15.1 第 6 条）。
/// 调用前已折叠空白，不含行终止符，所以 `.` 等于任意码元。
pub fn fold_repeats(s: &str) -> String {
    let u: Vec<u16> = s.encode_utf16().collect();
    let n = u.len();
    let mut out: Vec<u16> = Vec::with_capacity(n);
    let mut i = 0;
    while i < n {
        let mut matched = None;
        for l in 4..=32 {
            if i + 2 * l > n {
                break;
            }
            if u[i..i + l] == u[i + l..i + 2 * l] {
                let mut k = 1;
                while i + l * (k + 2) <= n && u[i..i + l] == u[i + l * (k + 1)..i + l * (k + 2)] {
                    k += 1;
                }
                matched = Some((l, k));
                break;
            }
        }
        match matched {
            Some((l, k)) => {
                out.extend_from_slice(&u[i..i + l]);
                i += l * (k + 1);
            }
            None => {
                out.push(u[i]);
                i += 1;
            }
        }
    }
    String::from_utf16_lossy(&out)
}

/// `sanitizeRuleText(text, maxChars)`
pub fn sanitize_rule_text(text: &str, max_chars: usize) -> String {
    let s = collapse_ws(text);
    let s = fold_repeats(js_trim(&s));
    let s = RULE_PREFIX.replace(&s, "");
    let s = js_trim(&s);
    let s = BARE_RELATIVE_TIME.replace_all(s, "某次").into_owned();
    if len16(&s) > max_chars { format!("{}…", slice16(&s, max_chars.saturating_sub(1).max(1))) } else { s }
}

/// `detectForbiddenTimeInModelText` → (reason, match)
pub fn detect_forbidden_time(text: &str) -> Option<(&'static str, String)> {
    let s = js_trim(text);
    if s.is_empty() {
        return None;
    }
    if let Some(m) = MODEL_INVENTED_TIME.find(s) {
        return Some(("invented-time", m.as_str().to_string()));
    }
    BARE_RELATIVE_TIME.find(s).map(|m| ("bare-relative-time", m.as_str().to_string()))
}

/// 给规则分类用的对话帧。
#[derive(Debug, Clone, PartialEq)]
pub struct DialogFrame {
    pub seq: i64,
    pub t: i64,
    /// `user` / `assistant`
    pub role: &'static str,
    pub is_continuity: bool,
    pub clean_text: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RuleClass {
    pub kind: &'static str,
    pub decider: Option<&'static str>,
    pub fact: String,
    pub relation: String,
}

/// `classifyEpisodeByRules(epFrames, medoidText, toolNames)`
pub fn classify_episode_by_rules(frames: &[DialogFrame], medoid_text: &str, tool_names: &[String]) -> RuleClass {
    let combined = frames.iter().map(|f| f.clean_text.as_str()).collect::<Vec<_>>().join(" ");
    let user_text = frames.iter().filter(|f| f.role == "user").map(|f| f.clean_text.as_str()).collect::<Vec<_>>().join(" ");
    let mut decider = None;
    let kind = if RE_FLIP.is_match(&combined) {
        "否决/翻转"
    } else if RE_DECIDE.is_match(&combined) {
        decider = Some(if RE_DECIDE.is_match(&user_text) { "用户" } else { "助手" });
        "决定"
    } else if RE_DONE.is_match(&combined) {
        "完成"
    } else if RE_AGREE.is_match(&combined) {
        "约定"
    } else if RE_RELATIONAL.is_match(&user_text) && tool_names.is_empty() && !RE_FIND.is_match(&combined) {
        "互动/情绪"
    } else if RE_FIND.is_match(&combined) {
        "发现"
    } else if RE_PROBLEM.is_match(&combined) {
        "问题"
    } else if RE_RELATIONAL.is_match(&combined) {
        "互动/情绪"
    } else {
        "发现"
    };
    let mut relation = String::new();
    if RE_RELATIONAL.is_match(&user_text)
        && let Some(rf) = frames.iter().find(|f| f.role == "user" && RE_RELATIONAL.is_match(&f.clean_text))
    {
        relation = sanitize_rule_text(&rf.clean_text, 30);
    }
    let src = if !medoid_text.is_empty() {
        medoid_text
    } else {
        frames.first().map(|f| f.clean_text.as_str()).filter(|t| !t.is_empty()).unwrap_or("对话推进")
    };
    RuleClass { kind, decider, fact: sanitize_rule_text(src, 40), relation }
}

// —— 上下文超长判定（llm/context-window.mjs §12.2）——

/// `isContextLengthOverflowError`：`status` 为上游 HTTP 状态（没有就 `None` / 0），`text` 是错误码和错误消息拼起来的原文
/// （电脑端是 `code + ' ' + message`），`protocol` 是 `openai` / `anthropic` / `gemini` 等。
pub fn is_context_overflow(status: Option<u16>, text: &str, protocol: &str) -> bool {
    if let Some(s) = status
        && s != 0
        && s != 400
        && s != 413
        && s != 422
    {
        return false;
    }
    if js_trim(text).is_empty() {
        return false;
    }
    let proto = js_trim(protocol).to_lowercase();
    let generic = || GENERIC_OVERFLOW.is_match(text);
    match proto.as_str() {
        "anthropic" => ANTHROPIC_OVERFLOW.is_match(text) || generic(),
        "gemini" => GEMINI_OVERFLOW.is_match(text) || generic(),
        _ => OPENAI_OVERFLOW.is_match(text) || generic(),
    }
}
