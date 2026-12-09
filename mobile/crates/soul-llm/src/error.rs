//! soul-llm 的错误（DESIGN.md §2.11）。
//!
//! - 重试口径照仓库 `client.mjs` 的 `chatRetry`：4xx 里只重试 429；中止和未配置不重试。
//! - 发出前、发出后两种网络失败分开（照 `outbox.mjs` 的 `isAmbiguousTransportError`）：
//!   发出前就确定失败的可以退避重试；**发出后结果不明的记为 unconfirmed，永不自动重试**。
//!   这一条比仓库的 `chatRetry` 更严：仓库会把超时、连接重置也拿去重试，手机端按设计不重试。

use std::fmt;
use std::sync::LazyLock;

use regex::Regex;

/// 网络失败发生在请求发出之前还是之后。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendPhase {
    /// 连接被拒、DNS 解析失败、地址不合法、TLS 握手失败、连接超时：请求一个字节都没发出去，可以重试。
    BeforeSend,
    /// 等响应超时、连接被重置、响应读到一半断了：服务商可能已经收到并处理了，结果不明。
    AfterSend,
}

impl fmt::Display for SendPhase {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            SendPhase::BeforeSend => "请求没发出去",
            SendPhase::AfterSend => "请求发出后结果不明",
        })
    }
}

#[derive(Debug, thiserror::Error)]
pub enum LlmError {
    /// 发出前就注定失败的配置错误（仓库 `PREFLIGHT_CONFIG_ERROR_RE` 的「LLM 未配置」）。
    #[error("LLM 未配置：{0}")]
    NotConfigured(String),
    #[error("未知协议：{0}（只支持 openai / anthropic / gemini）")]
    UnknownProtocol(String),
    #[error("{0} 协议在手机端还没实现（排在 P6 之前补齐），目前只能用 openai 兼容协议")]
    ProtocolNotImplemented(String),
    /// Keystore 里的密钥解不开（换机、恢复出厂、密钥被清空）：需要重新输入。
    #[error("密钥需要重新输入：{0}")]
    KeyUnavailable(String),
    #[error("LLM HTTP {status}: {excerpt}")]
    Http { status: u16, excerpt: String },
    #[error("{phase}：{detail}")]
    Network { phase: SendPhase, detail: String },
    #[error("已取消")]
    Cancelled,
    #[error("响应解析失败：{0}")]
    Decode(String),
    #[error("TLS 配置失败：{0}")]
    Tls(String),
    #[error("随机数源不可用")]
    Random,
}

impl LlmError {
    /// 能不能退避后自动重试。
    pub fn retryable(&self) -> bool {
        match self {
            LlmError::Http { status, .. } => *status == 429 || *status >= 500,
            LlmError::Network { phase, .. } => *phase == SendPhase::BeforeSend,
            _ => false,
        }
    }

    /// 发出后结果不明（unconfirmed）。
    pub fn unconfirmed(&self) -> bool {
        matches!(self, LlmError::Network { phase: SendPhase::AfterSend, .. })
    }

    /// 稳定的错误码，给界面和日志用。
    pub fn code(&self) -> &'static str {
        match self {
            LlmError::NotConfigured(_) => "PROVIDER_UNCONFIGURED",
            LlmError::UnknownProtocol(_) => "UNKNOWN_PROTOCOL",
            LlmError::ProtocolNotImplemented(_) => "PROTOCOL_NOT_IMPLEMENTED",
            LlmError::KeyUnavailable(_) => "KEY_REENTRY_REQUIRED",
            LlmError::Http { .. } => "LLM_HTTP",
            LlmError::Network { phase: SendPhase::BeforeSend, .. } => "NETWORK_BEFORE_SEND",
            LlmError::Network { phase: SendPhase::AfterSend, .. } => "NETWORK_UNCONFIRMED",
            LlmError::Cancelled => "CANCELLED",
            LlmError::Decode(_) => "LLM_DECODE",
            LlmError::Tls(_) => "TLS_CONFIG",
            LlmError::Random => "RANDOM",
        }
    }
}

/// 错误文本脱敏（仓库 `client.mjs` 的 `safeErrorText`）：去掉 Bearer、各家 key、`key=…`、地址里的用户名密码，最长 300 字。
pub fn safe_error_text(s: &str) -> String {
    static RULES: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
        [
            (r"(?i)bearer\s+[A-Za-z0-9._\-]{6,}", "Bearer ***"),
            (r"(?-u:\b)(?:sk|rk|pk)-[A-Za-z0-9._\-]{6,}", "key-***"),
            (r"(?-u:\b)AIza[0-9A-Za-z\-_]{12,}", "key-***"),
            (r#"(?i)(?-u:\b)(api[_-]?key|token|secret|password|passwd|key)\s*[=:]\s*[^\s,;'"}]+"#, "$1=***"),
            (r"https?://[^/\s@]+@", "http://***@"),
        ]
        .into_iter()
        .map(|(re, rep)| (Regex::new(re).expect("脱敏规则是合法正则"), rep))
        .collect()
    });
    let mut out = s.to_string();
    for (re, rep) in RULES.iter() {
        out = re.replace_all(&out, *rep).into_owned();
    }
    truncate_utf16(&out, 300)
}

/// 服务商报错正文的摘录（仓库 `providerErrorExcerpt`）：回显出来的包尾折叠掉，最长 500 字。
pub fn provider_error_excerpt(t: &str) -> String {
    static TAIL_ECHO: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i)(?:<|\\u003c|&lt;)runtime_tail(?:>|\\u003e|&gt;)(?s:.)*?(?:(?:<|\\u003c|&lt;)/runtime_tail(?:>|\\u003e|&gt;)|$)",
        )
        .expect("合法正则")
    });
    truncate_utf16(&TAIL_ECHO.replace_all(t, "〔回显的包尾已省略〕"), 500)
}

/// 上游报错是不是「上下文超长 / token 超限」（电脑端 `context-window.mjs` 的 `isContextLengthOverflowError`）。
/// 这类 400 不做降级重发，原样交给上层压缩自愈。`protocol` 是 `openai` / `anthropic` / `gemini`。
pub fn is_context_overflow(status: u16, text: &str, protocol: &str) -> bool {
    static OPENAI: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)(?:context_length_exceeded|maximum\s+context\s+length|too\s+many\s+tokens|reduce\s+the\s+length\s+of\s+the\s+messages|prompt\s+is\s+too\s+long|input\s+(?:length|tokens?)\s+exceeds?|token\s+limit\s+exceeded|exceeds?\s+(?:the\s+)?(?:model'?s?\s+)?(?:maximum\s+)?context)").expect("合法正则")
    });
    static ANTHROPIC: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)(?:prompt\s+is\s+too\s+long|input\s+(?:is\s+)?too\s+long|exceed(?:s|ed)?\s+(?:the\s+)?maximum\s+(?:allowed\s+)?(?:number\s+of\s+)?tokens|max_tokens.*context|context\s+window\s+exceeded)").expect("合法正则")
    });
    static GEMINI: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)(?:exceeds?\s+the\s+maximum\s+number\s+of\s+tokens|input\s+token\s+count.*exceeds?|token\s+count\s+exceeds|request\s+payload\s+size\s+exceeds|context\s+length\s+exceeded)").expect("合法正则")
    });
    static GENERIC: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)(?:context_length_exceeded|prompt\s+is\s+too\s+long|maximum\s+context\s+length|exceeds?\s+the\s+maximum\s+number\s+of\s+tokens)").expect("合法正则")
    });
    if status != 0 && status != 400 && status != 413 && status != 422 {
        return false;
    }
    if text.trim().is_empty() {
        return false;
    }
    let specific = match protocol {
        "anthropic" => &*ANTHROPIC,
        "gemini" => &*GEMINI,
        _ => &*OPENAI,
    };
    specific.is_match(text) || GENERIC.is_match(text)
}

/// 按 UTF-16 码元截断（与 JS 的 `slice(0, n)` 一致），不会切开一个字符。
pub fn truncate_utf16(s: &str, max: usize) -> String {
    let mut units = 0;
    for (i, ch) in s.char_indices() {
        units += ch.len_utf16();
        if units > max {
            return s[..i].to_string();
        }
    }
    s.to_string()
}

/// UTF-16 长度（JS 的 `.length`）。
pub fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retry_policy_matches_design() {
        let http = |status| LlmError::Http { status, excerpt: String::new() };
        assert!(http(429).retryable());
        assert!(http(500).retryable() && http(503).retryable());
        assert!(!http(400).retryable() && !http(401).retryable() && !http(404).retryable());
        let net = |phase| LlmError::Network { phase, detail: String::new() };
        assert!(net(SendPhase::BeforeSend).retryable());
        assert!(!net(SendPhase::AfterSend).retryable(), "发出后结果不明的永不自动重试");
        assert!(net(SendPhase::AfterSend).unconfirmed());
        assert!(!LlmError::Cancelled.retryable());
        assert!(!LlmError::NotConfigured("x".into()).retryable());
    }

    #[test]
    fn error_text_is_redacted() {
        let s = safe_error_text("401 Bearer sk-abcdefgh123 api_key=xyz12345 https://u:p@h.example/x AIzaSyA1234567890abcd");
        assert!(!s.contains("sk-abcdefgh123") && !s.contains("xyz12345") && !s.contains("u:p@") && !s.contains("AIzaSyA1234567890abcd"), "{s}");
        assert!(s.contains("Bearer ***"));
        assert_eq!(utf16_len(&safe_error_text(&"字".repeat(400))), 300);
    }

    #[test]
    fn echoed_tail_is_folded() {
        let t = r#"{"error":{"message":"invalid message: \u003cruntime_tail\u003e现在：10:00\u003c/runtime_tail\u003e"}}"#;
        let e = provider_error_excerpt(t);
        assert!(!e.contains("现在：10:00") && e.contains("〔回显的包尾已省略〕"), "{e}");
        let open_only = provider_error_excerpt("x <runtime_tail>没闭合到结尾");
        assert_eq!(open_only, "x 〔回显的包尾已省略〕");
    }
}
