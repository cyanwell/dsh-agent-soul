//! 写前脱敏（移植 v4 `security/audience-policy.mjs` 的 `redactBeforePersist`，DESIGN.md §2.4）。
//!
//! 持久化前屏蔽高敏凭据（私钥块、sk-…、各家令牌、Bearer、`token=` 一类键值、URL 里的用户名密码），
//! 其余技术文本保持原样。规则顺序与仓库一致，逐条依次替换。
//!
//! 与 JS 的两处差别必须显式处理，否则会漏遮：
//! 1. JS 的 `\b` 只按 ASCII 判断单词字符；Rust regex 默认按 Unicode，会把汉字当成单词字符，
//!    于是「密钥sk-…」这种紧挨汉字的密钥就匹配不上。所以这里一律写 ASCII 版 `(?-u:\b)`。
//! 2. 第 5 条规则用了负向前瞻 `(?!Bearer\b|\*{3,}|\[REDACTED)`，Rust regex 不支持；
//!    改为先匹配，再在替换函数里检查值的开头，结果与前瞻一致。
//!
//! 标准答案来自用 node 直接跑仓库原版函数生成的 `tests/fixtures/redact_golden.json`。

use std::sync::LazyLock;

use regex::{Captures, Regex};

static PRIVATE_KEY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----(?s:.*?)-----END [A-Z0-9 ]*PRIVATE KEY-----").unwrap()
});

static SK_KEY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?-u:\b)(?:sk-ant-|sk-|rk-|pk-)[A-Za-z0-9._-]{8,}(?-u:\b)").unwrap());

static VENDOR_TOKEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?-u:\b)(?:gh[pousr]_[A-Za-z0-9]{16,}|github_pat_[A-Za-z0-9_]{20,}|glpat[-_][A-Za-z0-9_-]{16,}",
        r"|xox[abprs]-[A-Za-z0-9-]{10,}|AKIA[0-9A-Z]{16}|AIza[0-9A-Za-z_-]{20,})(?-u:\b)"
    ))
    .unwrap()
});

static BEARER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(?-u:\b)(Bearer\s+)[A-Za-z0-9._~+/=-]{6,}").unwrap());

static KEY_VALUE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)((?-u:\b)(?:api[_-]?key|apikey|access[_-]?token|auth[_-]?token|refresh[_-]?token|client[_-]?secret",
        r#"|secret[_-]?key|token|secret|password|passwd|authorization|cookie)\s*[:=]\s*["']?)"#,
        r#"([^\s"',;}\]]{4,})(["']?)"#
    ))
    .unwrap()
});

static URL_CREDENTIALS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(https?://)[^/\s@:]+:[^/\s@]+@").unwrap());

/// 第 5 条规则的负向前瞻：值以 `Bearer`（后面不接单词字符）、`***` 或 `[REDACTED` 开头时不替换。
fn key_value_excluded(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("bearer") {
        let next_is_word = rest.chars().next().is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
        if !next_is_word {
            return true;
        }
    }
    value.starts_with("***") || lower.starts_with("[redacted")
}

/// 写前脱敏。
pub fn redact_before_persist(text: &str) -> String {
    let out = PRIVATE_KEY.replace_all(text, "[REDACTED_PRIVATE_KEY]");
    let out = SK_KEY.replace_all(&out, "sk-***");
    let out = VENDOR_TOKEN.replace_all(&out, "[REDACTED_TOKEN]");
    let out = BEARER.replace_all(&out, "${1}***");
    let out = KEY_VALUE.replace_all(&out, |c: &Captures| {
        if key_value_excluded(&c[2]) {
            c[0].to_string()
        } else {
            format!("{}***{}", &c[1], &c[3])
        }
    });
    let out = URL_CREDENTIALS.replace_all(&out, "${1}***@");
    out.into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cjk_adjacent_key_is_redacted() {
        assert_eq!(redact_before_persist("密钥sk-abcdefgh12345678在这里"), "密钥sk-***在这里");
    }

    #[test]
    fn plain_text_untouched() {
        let s = "第3代 lead：交接给 s_0123456789abcdef";
        assert_eq!(redact_before_persist(s), s);
    }
}
