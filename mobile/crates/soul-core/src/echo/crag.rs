//! CRAG 三态弃权门控（K-13，移植电脑端 v3.0 → v4.2 `src/db/echo-hybrid-search.mjs` 的 `evaluateCragGate`）。
//!
//! 对一次检索的前几条命中下裁决：
//! - `high`：证据够，直接用；
//! - `ambiguous`：弱相关，给核实提示（建议打开门牌看原文或补精确关键词）；
//! - `abstain`：证据不够，宁缺毋滥，不把噪音推给模型。
//!
//! 手机只有词面（n-gram）、精确符号（K-16）、时间加分（K-12）和账本四样证据，没有向量、精排、废止链，
//! 所以只搬电脑端判据里不依赖它们的那几支，阈值照抄 `DEFAULT_CRAG_THRESHOLDS`：
//! 零召回、OOV 专词硬锁、去泛词词面过低、全泛词问句、有符号却一个都没中、综合置信低于 0.28 → 弃权；
//! 精确符号强命中、多路共振、词面 ≥ 0.65、置信 ≥ 0.62 → 高；其余为待核实。

use std::collections::HashSet;
use std::sync::LazyLock;

use regex::Regex;

use super::ngram::tokenize;
use super::symbols::{self, Symbols};

pub const HIGH_CONFIDENCE: f64 = 0.62;
pub const ABSTAIN_CONFIDENCE: f64 = 0.28;
pub const MIN_LEXICAL_FOR_KEEP: f64 = 0.16;
pub const HIGH_LEXICAL_MIN: f64 = 0.65;

/// 低区分度的中文泛词（电脑端 `GENERIC_ZH_BIGRAMS`）。
const GENERIC_ZH: &[&str] = &[
    "日志", "报错", "错误", "异常", "处理", "解决", "办法", "方法", "配置", "修改", "界面", "页面", "加载", "启动", "运行", "系统", "程序", "功能", "问题",
    "原因", "现象", "步骤", "流程", "说明", "记录", "查看", "检查", "使用", "默认", "设置", "参数", "文件", "目录", "数据", "服务", "工具", "模式", "状态",
    "提示", "内容", "信息", "端口", "接口", "方案", "版本", "规则", "代码", "模块", "组件", "脚本", "策略", "排查", "调试", "测试", "修复", "升级", "更新",
    "调整", "开启", "关闭", "禁止", "不要", "不能", "必须", "需要", "建议", "如何", "怎么", "什么", "哪些",
];

/// 低区分度的英文技术泛词（电脑端 `GENERIC_EN_TECH_TERMS`）。
const GENERIC_EN: &[&str] = &[
    "api", "app", "arg", "args", "bug", "call", "cfg", "check", "cli", "cmd", "code", "conf", "config", "cpu", "data", "db", "debug", "default", "dev", "dir",
    "doc", "docs", "env", "err", "error", "fail", "failed", "file", "fix", "flag", "func", "get", "gpu", "host", "http", "https", "id", "info", "init", "input",
    "item", "job", "json", "key", "limit", "line", "list", "load", "local", "log", "logs", "main", "max", "mem", "min", "mode", "msg", "name", "net", "new",
    "node", "old", "opt", "opts", "out", "output", "page", "path", "pid", "port", "post", "proc", "prod", "query", "ram", "read", "req", "res", "reset",
    "retry", "root", "route", "run", "save", "scan", "search", "server", "service", "set", "setup", "show", "size", "src", "start", "state", "status", "step",
    "stop", "store", "sync", "sys", "system", "task", "temp", "test", "text", "time", "timeout", "tmp", "token", "tool", "tools", "type", "ui", "update",
    "url", "user", "val", "value", "ver", "version", "view", "warn", "web", "work", "write",
];

/// 专词提取时剥掉的否定、时间、账本提示词（电脑端 `ZH_NEGATION_TERMS` 等的常用部分）。
const ZH_NOISE: &[&str] = &[
    "不要", "不能", "不是", "没有", "避免", "别", "最新", "现在", "目前", "当前", "之前", "以前", "原来", "后来", "改成", "改为", "记得", "承诺", "约定", "偏好",
];

static ZH_BOUNDARY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:要求|至少|多少|几个|几帧|怎么|如何|判据|定为|写入|生成|接入|遇到|保留|允许|占用|最大|最小|那个|哪个|哪些|毫秒|[与和及在时后前中内里上下是为把被将对给用按从到由让使之其该此每各两三个种条项步层判的了吗呢吧啊])").expect("合法正则")
});
static ZH_RUN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\u{4e00}-\u{9fa5}]+").expect("合法正则"));
static ASCII_WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[a-z0-9_]+").expect("合法正则"));

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    High,
    Ambiguous,
    Abstain,
}

impl Verdict {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::High => "high",
            Self::Ambiguous => "ambiguous",
            Self::Abstain => "abstain",
        }
    }
}

/// 裁决。`reason`：弃权的原因，或待核实的提示；高置信时为 None。
#[derive(Debug, Clone, PartialEq)]
pub struct Gate {
    pub verdict: Verdict,
    pub confidence: f64,
    pub reason: Option<String>,
}

/// 参与裁决的一条命中（按最终名次排好）。
#[derive(Debug, Clone)]
pub struct Candidate<'a> {
    pub text: &'a str,
    pub score: f64,
    /// 来自账本（《墨》）。
    pub ledger: bool,
    /// 拿到了时间加分。
    pub temporal: bool,
}

fn generic_zh(t: &str) -> bool {
    GENERIC_ZH.contains(&t)
}

fn generic_en(t: &str) -> bool {
    GENERIC_EN.contains(&t)
}

/// 一条命中和查询的重叠。
#[derive(Debug, Clone, Copy, Default)]
struct Overlap {
    lexical: f64,
    weighted: f64,
    only_generic: bool,
    symbol: f64,
}

fn overlap(query: &str, terms: &[String], syms: &Symbols, text: &str) -> Overlap {
    let low = text.to_lowercase();
    let symbol = symbols::strong_coverage(&low, syms).map(|(c, _)| c).unwrap_or(0.0);
    if terms.is_empty() {
        return Overlap { symbol, ..Default::default() };
    }
    if low.contains(&query.trim().to_lowercase()) {
        return Overlap { lexical: 1.0, weighted: 1.0, only_generic: false, symbol };
    }
    let grams: HashSet<String> = tokenize(text).into_iter().collect();
    let weight = |t: &str| {
        let cjk = t.chars().next().is_some_and(|c| ('\u{4e00}'..='\u{9fa5}').contains(&c));
        if cjk {
            if generic_zh(t) { 0.30 } else { 1.0 }
        } else if generic_en(t) {
            0.35
        } else {
            1.6
        }
    };
    let (mut hit, mut wt, mut wh) = (0usize, 0.0, 0.0);
    let mut any_specific = false;
    for t in terms {
        let w = weight(t);
        wt += w;
        if grams.contains(t) {
            hit += 1;
            wh += w;
            if w >= 1.0 {
                any_specific = true;
            }
        }
    }
    Overlap { lexical: hit as f64 / terms.len() as f64, weighted: if wt > 0.0 { wh / wt } else { 0.0 }, only_generic: hit > 0 && !any_specific, symbol }
}

/// 查询里有区分度的专词（电脑端 `extractQueryDomainTerms`）：强符号、非泛英文词（≥3 字符）、剥掉泛词虚词后的中文块（≥2 字）。
fn domain_terms(query: &str, syms: &Symbols) -> Vec<(String, bool)> {
    let mut out: Vec<(String, bool)> = Vec::new();
    let push = |t: &str, is_sym: bool, out: &mut Vec<(String, bool)>| {
        let low = t.trim().to_lowercase();
        if low.is_empty() || low.chars().all(|c| c.is_ascii_digit() || ".-_:".contains(c)) || out.iter().any(|(x, _)| *x == low) {
            return;
        }
        out.push((low, is_sym));
    };
    for s in &syms.strong {
        push(s, true, &mut out);
    }
    let lowq = query.to_lowercase();
    for w in ASCII_WORD.find_iter(&lowq).map(|m| m.as_str()) {
        if w.len() < 3 || generic_en(w) || out.iter().any(|(x, _)| x.contains(w)) {
            continue;
        }
        push(w, false, &mut out);
    }
    for seg in ZH_RUN.find_iter(query).map(|m| m.as_str()) {
        let mut cleaned = seg.to_string();
        for g in GENERIC_ZH.iter().chain(ZH_NOISE) {
            cleaned = cleaned.replace(g, " ");
        }
        let cleaned = ZH_BOUNDARY.replace_all(&cleaned, " ");
        for p in cleaned.split_whitespace().filter(|p| p.chars().count() >= 2) {
            push(p, false, &mut out);
        }
    }
    out
}

/// 专词在一段文字里算不算出现（中文三字以上的复合词按非泛 2-gram 部分匹配，同电脑端 `matchesDomainTerm`）。
fn domain_hit(term: &(String, bool), low: &str) -> bool {
    let (t, is_sym) = term;
    if low.contains(t.as_str()) {
        return true;
    }
    if *is_sym {
        return symbols::symbol_hit(low, t) > 0.0;
    }
    let chars: Vec<char> = t.chars().collect();
    if chars.len() >= 3 && chars.iter().all(|c| ('\u{4e00}'..='\u{9fa5}').contains(c)) {
        let subs: Vec<String> = chars.windows(2).map(|w| w.iter().collect::<String>()).filter(|b| !generic_zh(b)).collect();
        if !subs.is_empty() {
            let hit = subs.iter().filter(|b| low.contains(b.as_str())).count();
            let ratio = hit as f64 / subs.len() as f64;
            return if chars.len() >= 5 { hit >= 2 || ratio >= 0.30 } else { ratio >= 0.45 };
        }
    }
    false
}

fn abstain(confidence: f64, reason: impl Into<String>) -> Gate {
    Gate { verdict: Verdict::Abstain, confidence, reason: Some(reason.into()) }
}

/// 裁决（只看前几条；`cands` 要按最终名次排好）。
pub fn evaluate(query: &str, cands: &[Candidate]) -> Gate {
    let Some(top1) = cands.first() else {
        return abstain(0.0, "检索没有命中任何相关记忆（零召回），不强推");
    };
    let terms = tokenize(query);
    let syms = symbols::extract(query);
    let has_syms = !syms.strong.is_empty();
    let ov = overlap(query, &terms, &syms, top1.text);
    let margin = match cands.get(1) {
        Some(t2) if top1.score > 0.0 => ((top1.score - t2.score) / top1.score).max(0.0),
        _ => 1.0,
    };
    // 独立证据路数：词面恒有一路，加时间、符号
    let channels = 1 + usize::from(top1.temporal) + usize::from(ov.symbol > 0.0);
    let multi_bonus = if channels > 1 { 0.3 } else { 0.0 };
    let top1_norm = top1.score.min(1.5);
    let domain = domain_terms(query, &syms);
    let promoted_ledger = top1.ledger && !ov.only_generic && (ov.lexical >= 0.22 || ov.symbol >= 0.5);

    let lex_part = ov.weighted;
    let mut confidence = if has_syms {
        0.55 * ov.symbol + 0.30 * lex_part + 0.15 * top1_norm.min(1.0)
    } else {
        0.70 * lex_part + 0.20 * top1_norm.min(1.0) + 0.10 * (margin + multi_bonus).min(1.0)
    };
    if promoted_ledger {
        confidence = (confidence + 0.22).max(0.52);
    }
    let confidence = (confidence.clamp(0.0, 1.0) * 10000.0).round() / 10000.0;

    // OOV 专词硬锁：查询有 ≥2 个专词，前 3 条最好的覆盖都不到 35% 而且至少缺 2 个
    let strong_symbol = has_syms && ov.symbol >= 0.99;
    if domain.len() >= 2 && !strong_symbol {
        let mut best = 0.0f64;
        let mut min_missing = domain.len();
        for c in cands.iter().take(3) {
            let low = c.text.to_lowercase();
            let matched = domain.iter().filter(|d| domain_hit(d, &low)).count();
            best = best.max(matched as f64 / domain.len() as f64);
            min_missing = min_missing.min(domain.len() - matched);
        }
        if best < 0.35 && min_missing >= 2 {
            return abstain(
                confidence.min(0.22),
                format!("查询里有 {} 个专词，前 3 条命中最多覆盖 {:.0}%（不到 35%），至少缺 {min_missing} 个，弃权", domain.len(), best * 100.0),
            );
        }
    }

    // 第 2、3 条有没有过硬的支撑（防一条噪音占住第 1 名导致误弃权）
    let top3_support = cands.iter().skip(1).take(2).any(|c| {
        let o = overlap(query, &terms, &syms, c.text);
        if o.only_generic {
            return false;
        }
        (c.ledger && (o.weighted >= 0.26 || o.symbol >= 0.5)) || (has_syms && o.symbol >= 0.5 && o.weighted >= 0.25)
    });
    let soft_multi = channels >= 2
        && (ov.symbol >= 0.5 || !domain.is_empty() || top1.temporal)
        && (ov.lexical >= 0.12 || ov.symbol >= 0.5 || top1.temporal);

    if ov.weighted < MIN_LEXICAL_FOR_KEEP && !promoted_ledger && !top3_support && !soft_multi {
        return abstain(confidence, "第 1 条命中去掉泛词以后和查询的重叠太低，又没有别的证据支撑，弃权（不强推噪音）");
    }
    if ov.only_generic && !promoted_ledger && !top3_support && !soft_multi {
        return abstain(confidence.min(0.24), "查询只碰上了通用泛词，没有专有的词或实体，弃权");
    }
    if has_syms && ov.symbol == 0.0 && !promoted_ledger && !top3_support && ov.weighted < 0.30 {
        let list = syms.strong.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
        return abstain(confidence, format!("查询里有精确符号（{list}），命中里一个都没有，弃权"));
    }
    if confidence < ABSTAIN_CONFIDENCE && !top3_support && !soft_multi {
        return abstain(confidence, format!("综合置信 {confidence} 低于弃权线 {ABSTAIN_CONFIDENCE}，弃权"));
    }

    let strong_exact = has_syms && ov.symbol >= 0.5 && ov.lexical >= 0.35;
    let strong_multi = channels >= 2 && ov.lexical >= 0.45;
    if strong_exact || strong_multi || ov.lexical >= HIGH_LEXICAL_MIN || confidence >= HIGH_CONFIDENCE {
        return Gate { verdict: Verdict::High, confidence, reason: None };
    }
    Gate { verdict: Verdict::Ambiguous, confidence, reason: Some(format!("命中的相关度中等（置信 {confidence}），建议打开门牌核实原文，或者补充更精确的关键词")) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(text: &str, score: f64) -> Candidate<'_> {
        Candidate { text, score, ledger: false, temporal: false }
    }

    #[test]
    fn three_way_verdicts() {
        assert_eq!(evaluate("紫丁香", &[]).verdict, Verdict::Abstain, "零召回");
        let g = evaluate("紫丁香", &[c("我最喜欢的花是紫丁香", 1.0)]);
        assert_eq!(g.verdict, Verdict::High, "{g:?}");
        // 只碰上泛词
        let g = evaluate("日志报错了怎么处理", &[c("昨天的日志里有一条报错", 0.5)]);
        assert_eq!(g.verdict, Verdict::Abstain, "{g:?}");
        // 有符号却没中
        let g = evaluate("ERR_QUOTA_EXCEEDED 怎么办", &[c("今天怎么办呢", 0.4)]);
        assert_eq!(g.verdict, Verdict::Abstain, "{g:?}");
        // 专词硬锁：两个专词都没出现
        let g = evaluate("向日葵和薰衣草的花期", &[c("花期一般在春天", 0.4), c("看花期", 0.34)]);
        assert_eq!(g.verdict, Verdict::Abstain, "{g:?}");
        // 中等：沾边但不够
        let g = evaluate("周末去爬山还是去看海", &[c("周末打算去爬山", 0.55), c("看了场电影", 0.1)]);
        assert_eq!(g.verdict, Verdict::Ambiguous, "{g:?}");
        assert!(g.reason.unwrap().contains("核实"));
    }

    #[test]
    fn ledger_and_second_place_support() {
        let mut l = c("用户偏好：紫丁香和白茶", 0.5);
        l.ledger = true;
        let g = evaluate("紫丁香 白茶 偏好", &[l]);
        assert_ne!(g.verdict, Verdict::Abstain, "账本强命中提升：{g:?}");
        assert!(g.confidence >= 0.52);
    }
}
