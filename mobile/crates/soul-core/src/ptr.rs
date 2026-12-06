//! 门牌（DESIGN.md §2.5）。
//!
//! - **帧门牌** `<ns>:<sid>#seq=<n>`：规则与 v4 `src/db/ptr.mjs` 严格一致，seq 是 1–15 位规范十进制，
//!   带前导零一律拒绝。命名空间 `log` 留给桌面宿主 DSH 的原文，手机自己的会话用 `v4log`。
//! - **范围门牌** `<ns>:<sid>#seq=<a>-<b>`：只用于折叠块和检查点，**不能当账本 ref**。
//! - **账本 ref**：照搬 v4 `organs/ledger-service.mjs` 的 `parseLedgerRef` / `validateLedgerRef`，
//!   接受 `墨:<行号>`、`log:` / `v4log:<sid>#seq=<n>`、`file:<路径>:<行>[-<行>]`、`session:<id>`、`echo:<id>`；
//!   `idx:` 不合法（要写成 `echo:<id>`）。
//!
//! 注意：JS 的 `\d` 只匹配 ASCII 数字，Rust regex 的 `\d` 默认按 Unicode，所以这里一律写 `[0-9]`。

use std::fmt;
use std::sync::LazyLock;

use regex::Regex;

/// 与 ptr.mjs 的 `MAX_PTR_SEQ` 一致：15 位十进制的上界。
pub const MAX_PTR_SEQ: u64 = 999_999_999_999_999;

static PTR_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^([a-z][a-z0-9_-]{0,31}):([A-Za-z0-9._~-]{1,128})#seq=([0-9]{1,15})$").unwrap());
static RANGE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^([a-z][a-z0-9_-]{0,31}):([A-Za-z0-9._~-]{1,128})#seq=([0-9]{1,15})-([0-9]{1,15})$").unwrap()
});
static MO_REF_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^墨:([1-9][0-9]{0,11})$").unwrap());
static FILE_REF_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^file:([^\r\n]+):([1-9][0-9]{0,9})(?:-([1-9][0-9]{0,9}))?$").unwrap());
static SESSION_REF_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^session:([A-Za-z0-9._~:-]{1,128})$").unwrap());
static ECHO_REF_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^echo:([A-Za-z0-9._~:#/-]{1,160})$").unwrap());

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("PTR_MALFORMED：{0}")]
pub struct PtrError(pub String);

/// 规范十进制：`0` 或不以 0 开头。
fn canonical_decimal(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) && (s == "0" || !s.starts_with('0'))
}

/// 帧门牌 `<ns>:<sid>#seq=<n>`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FramePtr {
    pub namespace: String,
    pub session_id: String,
    pub seq: u64,
}

impl fmt::Display for FramePtr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}#seq={}", self.namespace, self.session_id, self.seq)
    }
}

/// 拼帧门牌（对应 makePtr）。
pub fn make_frame_ptr(namespace: &str, session_id: &str, seq: u64) -> Result<String, PtrError> {
    if namespace.is_empty() {
        return Err(PtrError("门牌需要非空的 namespace".into()));
    }
    if session_id.is_empty() {
        return Err(PtrError("门牌需要非空的 sessionId".into()));
    }
    if seq > MAX_PTR_SEQ {
        return Err(PtrError(format!("seq 超出可表示范围 {MAX_PTR_SEQ}")));
    }
    let ptr = format!("{namespace}:{session_id}#seq={seq}");
    if !PTR_RE.is_match(&ptr) {
        return Err(PtrError(format!("门牌形状不规范：{ptr}")));
    }
    Ok(ptr)
}

/// 解析帧门牌（对应 parsePtr）。
pub fn parse_frame_ptr(ptr: &str) -> Result<FramePtr, PtrError> {
    let c = PTR_RE
        .captures(ptr)
        .ok_or_else(|| PtrError("门牌必须形如 <namespace>:<sessionId>#seq=<n>".into()))?;
    let seq_text = &c[3];
    if !canonical_decimal(seq_text) {
        return Err(PtrError(format!("seq 必须是不带前导零的规范十进制：{ptr}")));
    }
    let seq: u64 = seq_text.parse().map_err(|_| PtrError("seq 超出范围".into()))?;
    if seq > MAX_PTR_SEQ {
        return Err(PtrError("seq 超出可表示范围".into()));
    }
    Ok(FramePtr { namespace: c[1].to_string(), session_id: c[2].to_string(), seq })
}

pub fn is_frame_ptr(value: &str) -> bool {
    parse_frame_ptr(value).is_ok()
}

/// 范围门牌（折叠块、检查点专用）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameRange {
    pub namespace: String,
    pub session_id: String,
    pub from: u64,
    pub to: u64,
}

pub fn parse_frame_range(ptr: &str) -> Result<FrameRange, PtrError> {
    let c = RANGE_RE
        .captures(ptr)
        .ok_or_else(|| PtrError("范围门牌必须形如 <namespace>:<sessionId>#seq=<a>-<b>".into()))?;
    if !canonical_decimal(&c[3]) || !canonical_decimal(&c[4]) {
        return Err(PtrError(format!("seq 必须是不带前导零的规范十进制：{ptr}")));
    }
    let from: u64 = c[3].parse().map_err(|_| PtrError("seq 超出范围".into()))?;
    let to: u64 = c[4].parse().map_err(|_| PtrError("seq 超出范围".into()))?;
    if from > to || to > MAX_PTR_SEQ {
        return Err(PtrError(format!("范围不合法：{from}-{to}")));
    }
    Ok(FrameRange { namespace: c[1].to_string(), session_id: c[2].to_string(), from, to })
}

/// 解析过的账本 ref。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LedgerRef {
    Mo { row: u64 },
    Frame(FramePtr),
    File { path: String, line: u32, end: Option<u32> },
    Session(String),
    Echo(String),
}

impl LedgerRef {
    pub fn kind(&self) -> &'static str {
        match self {
            LedgerRef::Mo { .. } => "mo",
            LedgerRef::Frame(p) if p.namespace == "log" => "log",
            LedgerRef::Frame(_) => "v4log",
            LedgerRef::File { .. } => "file",
            LedgerRef::Session(_) => "session",
            LedgerRef::Echo(_) => "echo",
        }
    }
}

const REF_HELP: &str =
    "允许的门牌前缀：墨:<行号> | log:<sid>#seq=<n> | v4log:<sid>#seq=<n> | file:<路径>:<行号> | session:<id> | echo:<id>";

/// 对应 parseLedgerRef：合法返回解析结果，否则 None。
pub fn parse_ledger_ref(r: &str) -> Option<LedgerRef> {
    if r.is_empty() || r != r.trim() || r.contains(['\r', '\n', '\t', '\0']) {
        return None;
    }
    if let Some(c) = MO_REF_RE.captures(r) {
        let row: u64 = c[1].parse().ok()?;
        return (row >= 1).then_some(LedgerRef::Mo { row });
    }
    if r.starts_with("log:") || r.starts_with("v4log:") {
        let p = parse_frame_ptr(r).ok()?;
        return (p.namespace == "log" || p.namespace == "v4log").then_some(LedgerRef::Frame(p));
    }
    if let Some(c) = FILE_REF_RE.captures(r) {
        let path = c[1].to_string();
        if path.is_empty() || path != path.trim() || path.starts_with(':') {
            return None;
        }
        let line: u32 = c[2].parse().ok()?;
        let end: Option<u32> = match c.get(3) {
            Some(m) => Some(m.as_str().parse().ok()?),
            None => None,
        };
        if line < 1 || end.is_some_and(|e| e < line) {
            return None;
        }
        return Some(LedgerRef::File { path, line, end });
    }
    if let Some(c) = SESSION_REF_RE.captures(r) {
        let id = &c[1];
        return id.chars().any(|ch| ch.is_ascii_alphanumeric()).then(|| LedgerRef::Session(id.to_string()));
    }
    if let Some(c) = ECHO_REF_RE.captures(r) {
        let id = &c[1];
        return id.chars().any(|ch| ch.is_ascii_alphanumeric()).then(|| LedgerRef::Echo(id.to_string()));
    }
    None
}

/// 对应 validateLedgerRef：不合法时返回说明文字（错误码由调用方定为 INVALID_REF）。
pub fn validate_ledger_ref(r: &str) -> Result<LedgerRef, String> {
    if r.trim().is_empty() {
        return Err(format!("ref 不能为空白字符串；{REF_HELP}"));
    }
    if r != r.trim() || r.contains(['\r', '\n', '\t', '\0']) {
        return Err(format!("ref 不能包含首尾空白或控制字符；{REF_HELP}"));
    }
    parse_ledger_ref(r).ok_or_else(|| {
        let head: String = r.chars().take(80).collect();
        format!("非法 ref 门牌格式「{head}」；{REF_HELP}")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_reject_leading_zero() {
        let p = make_frame_ptr("v4log", "s_0123456789abcdef", 12).unwrap();
        assert_eq!(p, "v4log:s_0123456789abcdef#seq=12");
        assert_eq!(parse_frame_ptr(&p).unwrap().to_string(), p);
        assert!(parse_frame_ptr("v4log:s_1#seq=0").is_ok());
        assert!(parse_frame_ptr("v4log:s_1#seq=01").is_err(), "前导零必须拒绝");
        assert!(parse_frame_ptr("V4log:s_1#seq=1").is_err(), "namespace 必须小写开头");
        assert!(parse_frame_ptr("v4log:s 1#seq=1").is_err());
        assert!(parse_frame_ptr("v4log:s_1#seq=1000000000000000").is_err(), "16 位超出");
        assert!(parse_frame_ptr("v4log:s_1#seq=١٢").is_err(), "非 ASCII 数字");
        assert!(make_frame_ptr("v4log", "s_1", MAX_PTR_SEQ + 1).is_err());
    }

    #[test]
    fn ledger_ref_formats_match_repo() {
        let ok = [
            ("墨:1", "mo"),
            ("墨:123456789012", "mo"),
            ("log:session-abc#seq=3", "log"),
            ("v4log:s_0123456789abcdef#seq=0", "v4log"),
            ("file:docs/a.md:10", "file"),
            ("file:C:/x/y.md:3-9", "file"),
            ("session:s_0123456789abcdef", "session"),
            ("echo:cmp_42#3", "echo"),
        ];
        for (r, kind) in ok {
            assert_eq!(validate_ledger_ref(r).map(|p| p.kind()), Ok(kind), "{r}");
        }
        let bad = [
            "墨:0",
            "墨:01",
            "墨:1234567890123",
            " 墨:1",
            "墨:1\n",
            "file:a.md:0",
            "file:a.md:5-3",
            "file::1",
            "session:---",
            "echo:__",
            "idx:cmp_1",
            "v4log:s_1#seq=1-3",
            "",
            "   ",
        ];
        for r in bad {
            assert!(validate_ledger_ref(r).is_err(), "应拒绝：{r:?}");
        }
    }

    #[test]
    fn ledger_ref_rejects_range_and_idx() {
        assert!(validate_ledger_ref("v4log:s_1#seq=3-9").is_err());
        assert!(validate_ledger_ref("idx:cmp_1").is_err());
        assert!(parse_frame_range("v4log:s_1#seq=3-9").is_ok());
        assert!(parse_frame_range("v4log:s_1#seq=9-3").is_err());
        assert!(parse_frame_range("v4log:s_1#seq=03-9").is_err());
    }
}
