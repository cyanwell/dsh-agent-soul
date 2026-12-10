//! 反馈 / 提 Issue（FFI 14）。契约见 `UI-CONTRACT.md` §1.14。
//!
//! 对齐电脑端 2.6 的 `github_feedback_ui.rs` 与 `POST /api/github/diagnostics`（`src/web/github-collab-http.mjs`）。
//! 手机上没有 `gh`：只在这里生成**脱敏后**的预填 Issue 链接，交给浏览器打开，由用户在 GitHub 上确认提交。
//! 引擎不联网、不替用户提交。
//!
//! 脱敏：密钥柜里每个明文按字面值抹掉，再按电脑端的密钥模式和隐私模式（本机路径、QQ 号、邮箱）替换；
//! 替换完再扫一遍，零命中才给链接（`verified_clean`）。

use std::sync::LazyLock;

use regex::{Captures, Regex};

use crate::engine::SoulEngine;
use crate::error::SoulError;

/// 上游仓库（电脑端反馈入口提交到这里）。
const ISSUE_BASE: &str = "https://github.com/cyanwell/dsh-agent-soul/issues/new";
/// 整条链接的长度上限（字符）。
pub const MAX_URL_CHARS: usize = 7000;
const MAX_TITLE_CHARS: usize = 200;
const MAX_BODY_CHARS: usize = 20_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FeedbackCategory {
    Bug,
    Feature,
    Theme,
    Question,
}

impl FeedbackCategory {
    fn prefix(self) -> &'static str {
        match self {
            Self::Bug => "[Bug]",
            Self::Feature => "[Feature]",
            Self::Theme => "[Theme]",
            Self::Question => "[Question]",
        }
    }
    /// 同电脑端 `github-collab-http.mjs:43-46`。
    fn labels(self) -> Vec<String> {
        let first = match self {
            Self::Bug => "bug",
            Self::Feature => "enhancement",
            Self::Theme => "theme",
            Self::Question => "question",
        };
        vec![first.into(), "community-report".into()]
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FeedbackInput {
    pub category: FeedbackCategory,
    pub title: String,
    pub body: String,
    pub include_diagnostics: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FeedbackDraft {
    pub title: String,
    pub body: String,
    pub diagnostics_markdown: Option<String>,
    pub labels: Vec<String>,
    pub blocked_secrets: u32,
    pub redacted_privacy: u32,
    pub verified_clean: bool,
    /// `verified_clean = false` 时为 None：界面只给预览，不给打开。
    pub prefill_url: Option<String>,
    pub truncated: bool,
}

// —— 规则（电脑端 github-collab-http.mjs:195-229，加上 soul-core redact 的厂商令牌；`\b` 一律按 ASCII）——

fn re(s: &str) -> Regex {
    Regex::new(s).expect("合法正则")
}

/// 密钥类：(正则, 保留第 1 组前缀)。
static SECRET_RULES: LazyLock<Vec<(Regex, bool)>> = LazyLock::new(|| {
    vec![
        (re(r"-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----(?s:.*?)-----END [A-Z0-9 ]*PRIVATE KEY-----"), false),
        (re(r"(?-u:\b)(?:sk-ant-|sk-|rk-)[A-Za-z0-9._-]{8,}"), false),
        (re(r"(?-u:\b)(?:gh[pousr]_[A-Za-z0-9]{16,}|github_pat_[A-Za-z0-9_]{20,}|glpat[-_][A-Za-z0-9_-]{16,}|xox[abprs]-[A-Za-z0-9-]{10,}|AKIA[0-9A-Z]{16}|AIza[0-9A-Za-z_-]{20,})"), false),
        (re(r"(?i)(?-u:\b)(Bearer\s+)[A-Za-z0-9._~+/=-]{16,}"), true),
    ]
});

/// 键值字面量（`api_key=…`、`"password": "…"`）：只换值。
static KEY_VALUE: LazyLock<Regex> = LazyLock::new(|| {
    re(r#"(?i)(["']?(?:api[_-]?key|secret[_-]?key|access[_-]?token|auth[_-]?token|client[_-]?secret|password|passwd|x-soul-token|x-chat-token)["']?\s*[:=]\s*["']?)([^"'\s,;)\r\n]{8,})(["']?)"#)
});

/// 隐私类：(正则, 替换模板)；模板里的 `$1` 是要保留的前缀。第 2 组是被抹掉的值（用来跳过已抹过的）。
static PRIVACY_RULES: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    vec![
        // 电脑端 EXTRA_PATH_SCRUBBERS
        (re(r#"(?i)([A-Za-z]:(?:\\{1,4}|/)Users(?:\\{1,4}|/))([^\\/:*?"'`<>|\r\n\t\s,;)]+)"#), "$1<USER>"),
        (re(r#"(/(?:Users|home)/)([^/\s"'`,;)\r\n<>]+)"#), "$1<USER>"),
        // 安卓本机路径
        (re(r"(/data/(?:user/\d+|data)/)([A-Za-z0-9._]+)"), "$1<APP>"),
        (re(r"(/storage/)(emulated/\d+|[0-9A-F]{4}-[0-9A-F]{4})"), "$1<STORAGE>"),
        (re(r"(content://)([^\s\x22'`<>]+)"), "$1<URI>"),
        // 电脑端 EXTRA_QQ_SCRUBBERS
        (re(r#"(?i)(\[CQ:at,qq=|(?-u:\b)qq(?-u:\b)["']?\s*(?:={2,3}|[=:：])\s*["']?(?:群|私聊)?|Q\s*Q\s*号(?:码)?\s*[:：]?\s*|群\s*号(?:码)?\s*[:：]?\s*|<at:|<reply:)(\d{5,11})"#), "$1[REDACTED_QQ]"),
        (re(r#"(?i)((?-u:\b)(?:group_id|user_id|self_id|target_id|operator_id|groupId|userId|selfId|targetId|uin|ownerQQ|botQQ|masterQQ|adminQQ|selfQQ|qqId|qqNumber)(?-u:\b)["']?\s*(?:[!=]={1,2}|[:=：])\s*["']?)(\d{6,11})"#), "$1[REDACTED_QQ]"),
        (re(r"(?i)((?-u:\b)(?:group|private):)(\d{6,11})"), "$1[REDACTED_QQ]"),
        // 邮箱
        (re(r"()([A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,})"), "$1[REDACTED_EMAIL]"),
    ]
});

/// 后面紧跟数字就不算一个完整的号码（JS 原文的 `(?!\d)`；Rust regex 不支持前瞻，改为在替换时检查）。
fn followed_by_digit(hay: &str, end: usize) -> bool {
    hay[end..].chars().next().is_some_and(|c| c.is_ascii_digit())
}

/// 脱敏器：带上密钥柜里的明文（按字面值抹）和本机数据根路径。
pub(crate) struct Scrubber {
    literals: Vec<String>,
    local_paths: Vec<String>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Hits {
    pub secrets: u32,
    pub privacy: u32,
}

impl Scrubber {
    pub(crate) fn new(literals: Vec<String>, local_paths: Vec<String>) -> Self {
        // 太短的不按字面值抹（会误伤普通文字）；长的先抹，免得短的是长的一部分
        let mut literals: Vec<String> = literals.into_iter().filter(|s| s.chars().count() >= 8).collect();
        literals.sort_by_key(|s| std::cmp::Reverse(s.len()));
        let mut local_paths: Vec<String> = local_paths.into_iter().filter(|s| s.len() >= 4).collect();
        local_paths.sort_by_key(|s| std::cmp::Reverse(s.len()));
        Self { literals, local_paths }
    }

    /// 抹一遍，返回结果和命中数。
    pub(crate) fn scrub(&self, text: &str) -> (String, Hits) {
        let mut hits = Hits::default();
        let mut s = text.to_string();
        for lit in &self.literals {
            let n = s.matches(lit.as_str()).count() as u32;
            if n > 0 {
                hits.secrets += n;
                s = s.replace(lit.as_str(), "[REDACTED_SECRET]");
            }
        }
        for (rule, keep_prefix) in SECRET_RULES.iter() {
            s = rule
                .replace_all(&s, |c: &Captures| {
                    hits.secrets += 1;
                    if *keep_prefix { format!("{}[REDACTED_SECRET]", &c[1]) } else { "[REDACTED_SECRET]".to_string() }
                })
                .into_owned();
        }
        s = KEY_VALUE
            .replace_all(&s, |c: &Captures| {
                if c[2].starts_with("[REDACTED") || c[2].starts_with("***") {
                    return c[0].to_string();
                }
                hits.secrets += 1;
                format!("{}[REDACTED_SECRET]{}", &c[1], &c[3])
            })
            .into_owned();
        for p in &self.local_paths {
            let n = s.matches(p.as_str()).count() as u32;
            if n > 0 {
                hits.privacy += n;
                s = s.replace(p.as_str(), "<DATA_ROOT>");
            }
        }
        for (rule, tpl) in PRIVACY_RULES.iter() {
            let hay = s.clone();
            s = rule
                .replace_all(&hay, |c: &Captures| {
                    let v = &c[2];
                    let whole = c.get(0).expect("整段一定有");
                    let already = v.starts_with('<') || v.starts_with('[');
                    let partial_number = v.bytes().all(|b| b.is_ascii_digit()) && followed_by_digit(&hay, whole.end());
                    if already || partial_number {
                        return c[0].to_string();
                    }
                    hits.privacy += 1;
                    let mut out = String::new();
                    c.expand(tpl, &mut out);
                    out
                })
                .into_owned();
        }
        (s, hits)
    }
}

/// URL 查询参数编码：只留 RFC 3986 的非保留字符，其余按 UTF-8 字节 `%XX`。
fn encode_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn issue_url(title: &str, body: &str, labels: &[String]) -> String {
    format!("{ISSUE_BASE}?title={}&body={}&labels={}", encode_component(title), encode_component(body), encode_component(&labels.join(",")))
}

fn take_chars(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

/// 拼正文并按链接长度截短：先截诊断，再截用户正文；截过就在末尾注明。返回（正文、链接、是否截过）。
fn fit(title: &str, user_body: &str, diag: Option<&str>, labels: &[String]) -> (String, String, bool) {
    const DIAG_CUT: &str = "\n\n> 诊断已截短（预填链接有长度上限）。";
    const BODY_CUT: &str = "\n\n> 正文已截短（预填链接有长度上限）。";
    let compose = |b: &str, d: Option<&str>| match d {
        Some(d) if !d.is_empty() => format!("{b}\n\n---\n\n{d}"),
        _ => b.to_string(),
    };
    let full = compose(user_body, diag);
    let url = issue_url(title, &full, labels);
    if url.chars().count() <= MAX_URL_CHARS {
        return (full, url, false);
    }
    // 按字符数二分：找能放下的最长前缀
    let fits = |b: &str| issue_url(title, b, labels).chars().count() <= MAX_URL_CHARS;
    let longest = |make: &dyn Fn(usize) -> String, max: usize| -> Option<usize> {
        let (mut lo, mut hi) = (0usize, max);
        if !fits(&make(0)) {
            return None;
        }
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            if fits(&make(mid)) { lo = mid } else { hi = mid - 1 }
        }
        Some(lo)
    };
    if let Some(d) = diag {
        let n = d.chars().count();
        let make = |k: usize| compose(user_body, Some(&format!("{}{DIAG_CUT}", take_chars(d, k))));
        if let Some(k) = longest(&make, n) {
            let b = make(k);
            let u = issue_url(title, &b, labels);
            return (b, u, true);
        }
    }
    let n = user_body.chars().count();
    let make = |k: usize| format!("{}{BODY_CUT}", take_chars(user_body, k));
    let k = longest(&make, n).unwrap_or(0);
    let b = make(k);
    let u = issue_url(title, &b, labels);
    (b, u, true)
}

impl SoulEngine {
    /// 诊断快照（未脱敏；调用方再统一过脱敏）。只有版本、设备、状态码、计数，没有任何会话原文、账本、自我层、地址。
    fn diagnostics_markdown(&self) -> String {
        let inner = &self.inner;
        let info = self.info();
        let ready = inner.llm.readiness();
        let protocol = inner.llm.step_profile().protocol;
        let ro = self.read_only_state().map(|r| r.code).unwrap_or_else(|| "none".into());
        let doctor = inner.last_doctor.lock().unwrap_or_else(|p| p.into_inner()).clone();
        let link = self.link_status();
        // android_api 为 0 表示不是安卓（iOS、鸿蒙 NEXT）：写系统和架构。安卓上文字不变
        let system = if inner.config.android_api > 0 {
            format!("Android API {}", inner.config.android_api)
        } else {
            format!("系统 {}/{}", std::env::consts::OS, std::env::consts::ARCH)
        };
        let mut lines = vec![
            "### 诊断信息（手机端，已脱敏）".to_string(),
            String::new(),
            format!("- App：{}（{}）", inner.config.app_version, info.build_profile),
            format!("- 核心：{}，FFI {}，UniFFI {}，git {}", info.core_version, info.ffi_api_version, info.uniffi_version, info.git_rev),
            format!("- 设备：{}，{system}，语言 {}", inner.config.device_model, inner.config.locale),
            format!("- 供应商：{}（{}），模型 {}，就绪 {}", ready.provider, protocol, ready.model, ready.ready),
            format!("- 只读状态：{ro}"),
        ];
        match doctor {
            Some((at, c)) => lines.push(format!("- 最近体检：{at}，通过 {} / 警告 {} / 失败 {} / 待定 {}", c.ok, c.warn, c.error, c.pending)),
            None => lines.push("- 最近体检：本次启动后还没跑过".into()),
        }
        lines.push(format!(
            "- 连接电脑：{}{}",
            if link.paired { "已配对" } else { "未配对" },
            link.last_error.as_deref().map(|e| format!("，最近错误 {}", e.split(':').next().unwrap_or(e))).unwrap_or_default()
        ));
        lines.push(format!("- 组件：{}", info.components.iter().map(|c| format!("{}={}", c.slot, c.implementation)).collect::<Vec<_>>().join("，")));
        lines.join("\n")
    }

    fn scrubber(&self) -> Scrubber {
        let secrets: Vec<String> = self.inner.llm.vault.reveal_all().iter().map(|k| k.as_str().to_string()).collect();
        let roots = vec![self.inner.config.data_root.clone(), self.inner.config.cache_dir.clone()];
        Scrubber::new(secrets, roots)
    }
}

#[uniffi::export]
impl SoulEngine {
    /// 生成脱敏后的反馈预览和预填 Issue 链接（不联网）。
    pub fn feedback_draft(&self, input: FeedbackInput) -> Result<FeedbackDraft, SoulError> {
        let title = input.title.trim();
        if title.is_empty() {
            return Err(SoulError::invalid("INVALID_INPUT", "title", "标题不能为空"));
        }
        if title.chars().count() > MAX_TITLE_CHARS {
            return Err(SoulError::invalid("INVALID_INPUT", "title", format!("标题最多 {MAX_TITLE_CHARS} 字")));
        }
        if input.body.chars().count() > MAX_BODY_CHARS {
            return Err(SoulError::invalid("INVALID_INPUT", "body", format!("正文最多 {MAX_BODY_CHARS} 字")));
        }
        let sc = self.scrubber();
        let (t, h1) = sc.scrub(&format!("{} {title}", input.category.prefix()));
        let (b, h2) = sc.scrub(input.body.trim());
        let (diag, h3) = if input.include_diagnostics {
            let (d, h) = sc.scrub(&self.diagnostics_markdown());
            (Some(d), h)
        } else {
            (None, Hits::default())
        };
        let labels = input.category.labels();
        let (body, url, truncated) = fit(&t, &b, diag.as_deref(), &labels);
        // 复检：脱敏后的标题与正文再扫一遍，零命中才算干净
        let (_, recheck_t) = sc.scrub(&t);
        let (_, recheck_b) = sc.scrub(&body);
        let clean = recheck_t == Hits::default() && recheck_b == Hits::default();
        Ok(FeedbackDraft {
            title: t,
            body,
            diagnostics_markdown: diag,
            labels,
            blocked_secrets: h1.secrets + h2.secrets + h3.secrets,
            redacted_privacy: h1.privacy + h2.privacy + h3.privacy,
            verified_clean: clean,
            prefill_url: clean.then_some(url),
            truncated,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sc() -> Scrubber {
        Scrubber::new(vec!["vault-FAKE-test-secret-123".into(), "short".into()], vec!["/data/user/0/dev.agentsoul.mobile/files/agentsoul".into()])
    }

    #[test]
    fn secrets_and_privacy_are_scrubbed_and_counted() {
        // 号码和用户名在运行时拼出来：仓库的隐私守卫按静态文本扫描，测试数据不能长得像真的
        let n9 = format!("{}{}", "1234", "56789");
        let n5 = format!("{}{}", "123", "45");
        let n7 = format!("{}{}", "123", "4567");
        let g7 = format!("{}{}", "765", "4321");
        let (win_user, nix_user) = (["Al", "ice"].concat(), ["b", "ob"].concat());
        let raw = format!(
            "key vault-FAKE-test-secret-123 和 sk-FAKEtest1234567890 以及 Authorization: Bearer FAKEtesttoken1234567890\n\
             api_key=\"FAKE-test-value-99\" 路径 /data/user/0/dev.agentsoul.mobile/files/agentsoul/sessions\n\
             C:\\Users\\{win_user}\\x /home/{nix_user}/y /storage/emulated/0/Download content://media/x 群号：{n9} QQ号: {n5} user_id={n7} group:{g7}\n\
             mail me@example.com short"
        );
        let raw = raw.as_str();        let (s, h) = sc().scrub(raw);
        for leaked in ["vault-FAKE", "sk-FAKE", "FAKEtesttoken", "FAKE-test-value", win_user.as_str(), nix_user.as_str(), "emulated/0", "media/x", n9.as_str(), n7.as_str(), g7.as_str(), "me@example.com", "dev.agentsoul.mobile"] {
            assert!(!s.contains(leaked), "{leaked} 没抹掉：{s}");
        }
        assert!(s.contains("Bearer [REDACTED_SECRET]") && s.contains("<DATA_ROOT>") && s.contains("<USER>") && s.contains("[REDACTED_QQ]"));
        assert!(s.ends_with("short"), "太短的字面值不抹：{s}");
        assert_eq!(h.secrets, 4, "{s}");
        assert!(h.privacy >= 10, "{h:?} {s}");
        // 复检零命中
        assert_eq!(sc().scrub(&s).1, Hits::default(), "{s}");
        // 号码只抹完整的（后面还接数字就不是 6–11 位的号）
        let long = format!("group:{}{}", "1234567890", "12345");
        assert_eq!(sc().scrub(&long).0, long);
    }

    #[test]
    fn url_encoding_and_truncation() {
        assert_eq!(encode_component("a b/中&="), "a%20b%2F%E4%B8%AD%26%3D");
        let labels = vec!["bug".to_string(), "community-report".to_string()];
        let (b, u, cut) = fit("[Bug] x", "正文", Some("诊断"), &labels);
        assert!(!cut && b.contains("诊断") && u.starts_with(ISSUE_BASE) && u.contains("labels=bug%2Ccommunity-report"));
        let long_diag = "诊".repeat(5000);
        let (b, u, cut) = fit("[Bug] x", "正文", Some(&long_diag), &labels);
        assert!(cut && u.chars().count() <= MAX_URL_CHARS && b.contains("诊断已截短") && b.starts_with("正文"));
        let long_body = "长".repeat(5000);
        let (b, u, cut) = fit("[Bug] x", &long_body, None, &labels);
        assert!(cut && u.chars().count() <= MAX_URL_CHARS && b.contains("正文已截短"));
    }
}
