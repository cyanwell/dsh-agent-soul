//! 精确符号增强（K-16，移植电脑端 v3.0 `src/db/echo-hybrid-search.mjs` 的 `classifyQueryIntent` 符号抽取
//! 和 `evaluateTextOverlap` 的符号覆盖）。
//!
//! 手机的 n-gram 分词把 `budgetRatio` 切成 `budgetratio`、`DEFAULT_BUDGET_RATIO` 切成 `default_budget_ratio`，两边对不上。
//! 这里从查询里抽出错误码、HTTP 状态、版本号、文件名、接口路径、命令行开关、驼峰 / 蛇形 / 短横线标识符、HTTP 头这类
//! 「强符号」，按两种口径算覆盖：
//! - 原样出现（不分大小写）记 1；
//! - 拆成词根以后每个词根都出现（跨命名规范等价，比如 `budgetRatio` ↔ `DEFAULT_BUDGET_RATIO`）记 0.78（同电脑端）。
//!
//! 孤立的端口号是「弱符号」：只在已经命中的结果之间区分先后（加一点点分），自己不能让一条结果入选（同电脑端，防止
//! 「端口 9999 怎么配」这种问题靠一个数字捞出不相干的东西）。

use std::sync::LazyLock;

use regex::Regex;

/// 跨命名规范等价命中的分（同电脑端）。
pub const STEM_MATCH_SCORE: f64 = 0.78;
/// 弱符号（端口号）全中时最多加的分，只用来在已命中的结果里排先后。
pub const WEAK_BONUS: f64 = 0.05;

/// `\b` 一律按 ASCII 算：Rust 的 `\b` 认 Unicode，汉字也算词字符，「看budgetRatio」这种紧贴汉字的符号会找不到边界。
fn re(s: &str) -> Regex {
    Regex::new(&s.replace(r"\b", r"(?-u:\b)")).expect("合法正则")
}

static STRONG: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    [
        r"(?:log|v4log|idx|墨):[^\s,，。；;!?！？()（）]+",
        r"/api/[A-Za-z0-9/_-]+",
        r"(?i)\b[A-Za-z0-9._-]+\.(?:mjs|cjs|js|ts|tsx|jsx|json|sqlite|sql|md|rs|py|toml|yaml|yml|html|css|sh|ps1|kt|swift)\b",
        r"(?i)\bv\d+(?:\.\d+){1,3}(?:-[A-Za-z0-9._-]+)?\b",
        r"\b[A-Z][A-Z0-9]+(?:_[A-Z0-9]+)+\b",
        r"\bE(?:CONNREFUSED|TIMEDOUT|NOENT|ADDRINUSE|PIPE|RESET|ACCESS|ACCES|PERM|BUSY|EXIST|AGAIN|NOTFOUND|HOSTUNREACH|CONNRESET|AI_AGAIN|[A-Z]{4,})\b",
        r"(?i)\bHTTP\s+[1-5]\d{2}\b",
        r"\b[a-z][a-z0-9]*(?:_[a-z0-9]+)+\b",
        r"\b(?:[a-z]+[A-Z][A-Za-z0-9]*|[A-Z][a-z]+[A-Z][A-Za-z0-9]*)\b",
        r"\b[A-Za-z][A-Za-z0-9]*(?:-[A-Za-z0-9]+){2,}\b",
        r"\b[A-Z][a-z0-9]+-[A-Z][A-Za-z0-9]+\b",
        r"\b0x[0-9a-fA-F]{2,}\b",
    ]
    .iter()
    .map(|s| re(s))
    .collect()
});
static CLI_FLAG: LazyLock<Regex> = LazyLock::new(|| re(r#"(?:^|[\s(「"'`])(--[a-zA-Z][a-zA-Z0-9-]{1,})\b"#));
static PORT: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)(?:端口|port|ECONNREFUSED|ETIMEDOUT|localhost:|127\.0\.0\.1:)\s*(\d{3,5})\b"));
static CAMEL_SPLIT_1: LazyLock<Regex> = LazyLock::new(|| re(r"([a-z0-9])([A-Z])"));
static CAMEL_SPLIT_2: LazyLock<Regex> = LazyLock::new(|| re(r"([A-Z]+)([A-Z][a-z])"));
static NON_ALNUM: LazyLock<Regex> = LazyLock::new(|| re(r"[^A-Za-z0-9]+"));

/// 拆词根时丢掉的英文虚词（电脑端 `EN_STOP_WORDS` 里和标识符相关的那几个）。
const STOP: &[&str] = &["the", "and", "for", "with", "from", "into", "of", "to", "in", "on", "at", "by", "is", "an", "or"];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Symbols {
    pub strong: Vec<String>,
    pub weak: Vec<String>,
}

impl Symbols {
    pub fn is_empty(&self) -> bool {
        self.strong.is_empty() && self.weak.is_empty()
    }
}

/// 从查询里抽符号。被更长的符号整个包住的短符号去掉（`echo-windows.mjs` 已经含了 `echo-windows`）。
pub fn extract(query: &str) -> Symbols {
    let mut set: Vec<String> = Vec::new();
    let mut add = |s: &str| {
        let s = s.trim();
        if !s.is_empty() && !set.iter().any(|x| x == s) {
            set.push(s.to_string());
        }
    };
    for r in STRONG.iter() {
        for m in r.find_iter(query) {
            add(m.as_str());
        }
    }
    for c in CLI_FLAG.captures_iter(query) {
        if let Some(m) = c.get(1) {
            add(m.as_str());
        }
    }
    let strong: Vec<String> = set
        .iter()
        .filter(|s| {
            let low = s.to_lowercase();
            !set.iter().any(|o| o.len() > s.len() && o.to_lowercase().contains(&low))
        })
        .cloned()
        .collect();
    let mut weak: Vec<String> = Vec::new();
    for c in PORT.captures_iter(query) {
        if let Some(m) = c.get(1) {
            let p = m.as_str().to_string();
            if !weak.contains(&p) && !strong.iter().any(|s| s.to_lowercase().contains(&p)) {
                weak.push(p);
            }
        }
    }
    Symbols { strong, weak }
}

/// 标识符拆词根（驼峰、帕斯卡、蛇形、短横线、空格），小写，丢掉不到 2 个字符的和虚词。
pub fn split_stems(sym: &str) -> Vec<String> {
    let s = CAMEL_SPLIT_1.replace_all(sym.trim(), "$1 $2");
    let s = CAMEL_SPLIT_2.replace_all(&s, "$1 $2");
    let s = NON_ALNUM.replace_all(&s, " ").to_lowercase();
    s.split_whitespace().filter(|w| w.len() >= 2 && !STOP.contains(w)).map(str::to_string).collect()
}

/// 一个强符号在文字里的命中分：原样 1，词根全中 0.78，否则 0。`low` 是已经小写的文字。
pub fn symbol_hit(low: &str, sym: &str) -> f64 {
    if low.contains(&sym.to_lowercase()) {
        return 1.0;
    }
    let stems = split_stems(sym);
    if stems.len() >= 2 && stems.iter().all(|st| low.contains(st.as_str())) {
        return STEM_MATCH_SCORE;
    }
    0.0
}

/// 符号这一路的分：强符号的平均命中分（没有强符号或一个都没中是 None），以及命中的符号（词根命中的后面带 `~`，同电脑端）。
pub fn strong_coverage(low: &str, syms: &Symbols) -> Option<(f64, Vec<String>)> {
    if syms.strong.is_empty() {
        return None;
    }
    let mut sum = 0.0;
    let mut matched = Vec::new();
    for s in &syms.strong {
        let h = symbol_hit(low, s);
        if h >= 1.0 {
            matched.push(s.clone());
        } else if h > 0.0 {
            matched.push(format!("{s}~"));
        }
        sum += h;
    }
    (!matched.is_empty()).then(|| ((sum / syms.strong.len() as f64).min(1.0), matched))
}

/// 每个强符号都中了（`All` 模式用）。
pub fn all_strong_hit(low: &str, syms: &Symbols) -> bool {
    !syms.strong.is_empty() && syms.strong.iter().all(|s| symbol_hit(low, s) > 0.0)
}

/// 弱符号（端口号）的加分：命中比例 × [`WEAK_BONUS`]。
pub fn weak_bonus(low: &str, syms: &Symbols) -> f64 {
    if syms.weak.is_empty() {
        return 0.0;
    }
    let hit = syms.weak.iter().filter(|w| low.contains(w.as_str())).count();
    WEAK_BONUS * hit as f64 / syms.weak.len() as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_symbols_like_desktop() {
        let s = extract("budgetRatio 和 DEFAULT_BUDGET_RATIO 在 v4.2.1 里，ECONNREFUSED 端口 7891，HTTP 429，看 echo-windows.mjs 和 X-Api-Key，加 --no-cache");
        for want in ["budgetRatio", "DEFAULT_BUDGET_RATIO", "v4.2.1", "ECONNREFUSED", "HTTP 429", "echo-windows.mjs", "X-Api-Key", "--no-cache"] {
            assert!(s.strong.iter().any(|x| x == want), "缺 {want}：{s:?}");
        }
        assert!(!s.strong.iter().any(|x| x == "echo-windows"), "被更长的符号包住的去掉：{s:?}");
        assert_eq!(s.weak, ["7891"]);
        assert!(extract("今天天气怎么样").is_empty());
        assert_eq!(extract("看budgetRatio怎么配").strong, ["budgetRatio"], "紧贴汉字也认");
    }

    #[test]
    fn stems_bridge_naming_styles() {
        assert_eq!(split_stems("budgetRatio"), ["budget", "ratio"]);
        assert_eq!(split_stems("DEFAULT_BUDGET_RATIO"), ["default", "budget", "ratio"]);
        assert_eq!(split_stems("HTTPServerError"), ["http", "server", "error"]);
        let low = "const default_budget_ratio = 0.8;".to_lowercase();
        assert_eq!(symbol_hit(&low, "budgetRatio"), STEM_MATCH_SCORE);
        assert_eq!(symbol_hit(&low, "default_budget_ratio"), 1.0);
        assert_eq!(symbol_hit(&low, "maxTokens"), 0.0);
        let syms = extract("budgetRatio maxTokens");
        let (cov, matched) = strong_coverage(&low, &syms).unwrap();
        assert!((cov - STEM_MATCH_SCORE / 2.0).abs() < 1e-9 && matched == ["budgetRatio~"], "{cov} {matched:?}");
        assert!(!all_strong_hit(&low, &syms));
    }
}
