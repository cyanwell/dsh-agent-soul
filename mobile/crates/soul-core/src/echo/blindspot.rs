//! 元认知盲区地图（K-14，移植电脑端 v3.1 `src/memory/echo-blindspot.mjs`）。
//!
//! 「知道自己不知道」比硬凑三条似是而非的记忆更有价值：CRAG 弃权（K-13）时登记、累加盲区主题；之后再问到同一主题，
//! 给模型一句克制的提示（此前已弃权几次，坦诚说不知道或先核实，别编）；以后高置信命中（或人工处理）就自动解盲。
//!
//! 存在 `hub/echo-blindspots.json`（原子写），最多 200 个主题，满了先淘汰已解盲的最旧条目。样例只留脱敏后的前 96 个字符。
//! 整体只读时不写（调用方传 `writable = false`）。

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::paths::Paths;

pub const FILE: &str = "echo-blindspots.json";
pub const MAX_TOPICS: usize = 200;
const MAX_SAMPLES: usize = 3;
const MAX_SAMPLE_CHARS: usize = 96;
const MAX_TOPIC_CHARS: usize = 64;
/// 主题相似到这个程度算同一个（同电脑端）。
const SAME_TOPIC: f64 = 0.72;
/// 高置信命中（≥ 这个置信）才解盲（同电脑端 `markResolvedByRecall` 的调用条件）。
pub const RESOLVE_CONFIDENCE: f64 = 0.55;

static QUESTION_STOP: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?:请问|帮我|麻烦|查一下|查下|找一下|找下|看看|告诉我|说一下|讲一下|解释一下|什么是|是什么|为什么|怎么样|怎么办|怎么处理|怎么解决|怎么配置|怎么用|如何处理|如何解决|如何配置|如何|怎么|什么|哪儿|哪里|哪个|哪些|是否|能不能|可不可以|可以吗|有没有|一下|已经|就是|还是|或者|以及|因为|所以|如果|但是|而且|并且|关于|针对|现在|目前|当前|最近|[的了吗呢吧啊哦嘛呀么？?！!。，,；;：:、"'`~()（）\[\]【】{}<>“”‘’])"#).expect("合法正则")
});
const EN_STOP: &[&str] = &[
    "the", "a", "an", "is", "are", "was", "were", "be", "been", "being", "to", "of", "in", "on", "at", "for", "with", "by", "from", "about", "as", "into",
    "how", "what", "which", "who", "when", "where", "why", "this", "that", "these", "those", "it", "its", "and", "or", "if", "then", "can", "could", "would",
    "should", "do", "does", "did", "please", "tell", "me",
];
static WIN_PATH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"[A-Za-z]:\\[^\s"',;)]+"#).expect("合法正则"));
static NIX_HOME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"/(?:Users|home)/[^\s"',;)]+"#).expect("合法正则"));
static EMAIL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}").expect("合法正则"));
static LONG_NUM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?-u:\b)\d{7,15}(?-u:\b)").expect("合法正则"));
static SECRET: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(?:sk-[A-Za-z0-9_-]{10,}|Bearer\s+[A-Za-z0-9._~+/=-]{8,})").expect("合法正则"));

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub topic: String,
    /// `open` / `resolved`。
    pub status: String,
    pub abstain_count: u32,
    #[serde(default)]
    pub last_reason: String,
    #[serde(default)]
    pub last_confidence: f64,
    #[serde(default)]
    pub first_seen_at: String,
    #[serde(default)]
    pub last_abstain_at: String,
    #[serde(default)]
    pub resolved_at: Option<String>,
    #[serde(default)]
    pub resolved_by_ptr: Option<String>,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default)]
    pub samples: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FileShape {
    #[serde(default)]
    schema_version: u32,
    #[serde(default)]
    updated_at: String,
    #[serde(default)]
    items: Vec<Entry>,
}

/// 自检结果。
#[derive(Debug, Clone, PartialEq)]
pub struct Check {
    pub hit: bool,
    pub topic: String,
    pub abstain_count: u32,
    pub advisory: Option<String>,
}

fn sanitize_sample(text: &str) -> String {
    sanitize_text(text, MAX_SAMPLE_CHARS)
}

/// 样例脱敏（盲区、可逆自净共用）：压空白、去密钥、本机路径、邮箱、长数字，截到 `max` 字。
pub(crate) fn sanitize_text(text: &str, max: usize) -> String {
    let s = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let s = SECRET.replace_all(&s, "<REDACTED>");
    let s = WIN_PATH.replace_all(&s, "<path>");
    let s = NIX_HOME.replace_all(&s, "<path>");
    let s = EMAIL.replace_all(&s, "<email>");
    let s = LONG_NUM.replace_all(&s, "<id>");
    let s = s.trim();
    if s.chars().count() > max {
        format!("{}…", s.chars().take(max).collect::<String>())
    } else {
        s.to_string()
    }
}

/// 洗掉疑问词、虚词、标点，得到稳定的主题键（最多 64 字符）。
pub fn normalize_topic(query: &str) -> String {
    let cleaned = QUESTION_STOP.replace_all(query, " ");
    let mut parts: Vec<String> = Vec::new();
    for tok in cleaned.split_whitespace() {
        let low = tok.to_lowercase();
        let ascii = tok.chars().all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c));
        let keep = if ascii { low.len() >= 2 && !EN_STOP.contains(&low.as_str()) } else { tok.chars().count() >= 2 };
        if keep && !parts.contains(&low) {
            parts.push(low);
        }
    }
    let topic = if parts.is_empty() {
        query.chars().filter(|c| c.is_alphanumeric() || c.is_whitespace()).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
    } else {
        parts.join(" ")
    };
    topic.chars().take(MAX_TOPIC_CHARS).collect::<String>().trim().to_string()
}

fn topic_tokens(topic: &str) -> std::collections::HashSet<String> {
    let mut set = std::collections::HashSet::new();
    for part in topic.split_whitespace() {
        let chars: Vec<char> = part.chars().collect();
        if chars.len() >= 2 {
            set.insert(part.to_string());
        }
        if chars.len() >= 3 && chars.iter().any(|c| ('\u{4e00}'..='\u{9fff}').contains(c)) {
            for w in chars.windows(2) {
                set.insert(w.iter().collect());
            }
        }
    }
    set
}

/// 主题相似度（同电脑端 `topicSimilarity`）。
pub fn similarity(a: &str, b: &str) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    if a == b {
        return 1.0;
    }
    if a.contains(b) || b.contains(a) {
        let (la, lb) = (a.chars().count() as f64, b.chars().count() as f64);
        let ratio = la.min(lb) / la.max(lb);
        if ratio >= 0.65 {
            return ratio;
        }
    }
    let (sa, sb) = (topic_tokens(a), topic_tokens(b));
    if sa.is_empty() || sb.is_empty() {
        return 0.0;
    }
    sa.intersection(&sb).count() as f64 / sa.len().min(sb.len()) as f64
}

/// 盲区地图（读进内存，改了就原子写回）。
pub struct Store {
    path: PathBuf,
    writable: bool,
    entries: Vec<Entry>,
}

impl Store {
    pub fn path_of(paths: &Paths) -> PathBuf {
        paths.hub().join(FILE)
    }

    /// 读盘；没有、坏了都从空表开始。
    pub fn open(paths: &Paths, writable: bool) -> Self {
        Self::open_at(&Self::path_of(paths), writable)
    }

    pub fn open_at(path: &Path, writable: bool) -> Self {
        let entries = std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice::<FileShape>(&b).ok())
            .map(|f| f.items.into_iter().filter(|e| !e.topic.trim().is_empty()).collect())
            .unwrap_or_default();
        Self { path: path.to_path_buf(), writable, entries }
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    fn save(&self, now: &str) {
        if !self.writable {
            return;
        }
        let shape = FileShape { schema_version: 1, updated_at: now.to_string(), items: self.entries.clone() };
        if let Ok(mut bytes) = serde_json::to_vec_pretty(&shape) {
            bytes.push(b'\n');
            if let Some(dir) = self.path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            // 尽力而为：写不进去不影响检索
            let _ = crate::fsx::atomic_write(&self.path, &bytes);
        }
    }

    fn find(&self, topic: &str, open_only: bool) -> Option<usize> {
        if let Some(i) = self.entries.iter().position(|e| e.topic == topic && (!open_only || e.status == "open")) {
            return Some(i);
        }
        let mut best: Option<(usize, f64)> = None;
        for (i, e) in self.entries.iter().enumerate() {
            if open_only && e.status != "open" {
                continue;
            }
            let s = similarity(topic, &e.topic);
            if s >= SAME_TOPIC && best.is_none_or(|(_, b)| s > b) {
                best = Some((i, s));
            }
        }
        best.map(|(i, _)| i)
    }

    /// 自检：这个查询落在没解盲的盲区里，就给一句提示。
    pub fn self_check(&self, query: &str) -> Check {
        let topic = normalize_topic(query);
        let miss = |topic: String| Check { hit: false, topic, abstain_count: 0, advisory: None };
        if topic.chars().count() < 2 {
            return miss(topic);
        }
        let Some(i) = self.find(&topic, true) else { return miss(topic) };
        let e = &self.entries[i];
        Check {
            hit: true,
            topic: e.topic.clone(),
            abstain_count: e.abstain_count,
            advisory: Some(format!("关于「{}」此前已记录 {} 次记忆弃权（暂无确凿记忆证据），请坦诚说明未知或先核实，切勿编造。", e.topic, e.abstain_count)),
        }
    }

    /// 登记一次弃权；返回登记后的条目。
    pub fn record_abstain(&mut self, query: &str, reason: &str, confidence: f64, now: &str) -> Option<Entry> {
        let topic = normalize_topic(query);
        if topic.chars().count() < 2 {
            return None;
        }
        let sample = sanitize_sample(query);
        let reason: String = reason.chars().take(160).collect();
        let idx = match self.find(&topic, false) {
            Some(i) => {
                let e = &mut self.entries[i];
                e.abstain_count += 1;
                e.status = "open".into();
                e.last_reason = reason;
                e.last_confidence = confidence;
                e.last_abstain_at = now.into();
                e.updated_at = now.into();
                e.resolved_at = None;
                e.resolved_by_ptr = None;
                if !sample.is_empty() {
                    e.samples.retain(|s| *s != sample);
                    e.samples.insert(0, sample);
                    e.samples.truncate(MAX_SAMPLES);
                }
                i
            }
            None => {
                self.entries.push(Entry {
                    topic,
                    status: "open".into(),
                    abstain_count: 1,
                    last_reason: reason,
                    last_confidence: confidence,
                    first_seen_at: now.into(),
                    last_abstain_at: now.into(),
                    resolved_at: None,
                    resolved_by_ptr: None,
                    updated_at: now.into(),
                    samples: if sample.is_empty() { vec![] } else { vec![sample] },
                });
                self.evict();
                self.entries.len() - 1
            }
        };
        let out = self.entries.get(idx).cloned();
        self.save(now);
        out
    }

    /// 高置信命中以后解盲（置信不到 [`RESOLVE_CONFIDENCE`] 不动）。返回有没有解开一个。
    pub fn mark_resolved(&mut self, query: &str, top_ptr: Option<&str>, confidence: f64, now: &str) -> bool {
        if confidence < RESOLVE_CONFIDENCE {
            return false;
        }
        let topic = normalize_topic(query);
        if topic.chars().count() < 2 {
            return false;
        }
        let Some(i) = self.find(&topic, true) else { return false };
        let e = &mut self.entries[i];
        e.status = "resolved".into();
        e.resolved_at = Some(now.into());
        e.resolved_by_ptr = top_ptr.map(str::to_string);
        e.last_confidence = confidence;
        e.updated_at = now.into();
        self.save(now);
        true
    }

    /// 总览（同电脑端 `getBlindspotOverview`）：没解盲的在前，次数多的在前，再按最近。返回（未解盲数，已解盲数，前 `limit` 条）。
    pub fn overview(&self, limit: usize) -> (usize, usize, Vec<Entry>) {
        let open = self.entries.iter().filter(|e| e.status == "open").count();
        let mut all = self.entries.clone();
        all.sort_by(|a, b| {
            (b.status == "open").cmp(&(a.status == "open")).then(b.abstain_count.cmp(&a.abstain_count)).then(b.updated_at.cmp(&a.updated_at))
        });
        all.truncate(limit.max(1));
        (open, self.entries.len() - open, all)
    }

    /// 人工解盲（同电脑端 `resolveBlindspot`）：`topic` 可以是原样主题，也可以是一句话（先归一再找相似，已解盲的也算）。
    /// `ptr` 是补上这条记忆的门牌。找不到返回 None。
    pub fn resolve(&mut self, topic: &str, ptr: Option<&str>, now: &str) -> Option<Entry> {
        let raw = topic.trim();
        if raw.is_empty() {
            return None;
        }
        let norm = normalize_topic(raw);
        let i = self.entries.iter().position(|e| e.topic == raw || e.topic == norm).or_else(|| self.find(&norm, false))?;
        let e = &mut self.entries[i];
        e.status = "resolved".into();
        e.resolved_at = Some(now.into());
        if let Some(p) = ptr.map(str::trim).filter(|p| !p.is_empty()) {
            e.resolved_by_ptr = Some(p.to_string());
        }
        e.updated_at = now.into();
        let out = e.clone();
        self.save(now);
        Some(out)
    }

    fn evict(&mut self) {
        if self.entries.len() <= MAX_TOPICS {
            return;
        }
        // 先淘汰已解盲的、再按最旧
        self.entries.sort_by(|a, b| (a.status == "open").cmp(&(b.status == "open")).then(a.updated_at.cmp(&b.updated_at)));
        let extra = self.entries.len() - MAX_TOPICS;
        self.entries.drain(..extra);
    }
}

/// 一次检索有了裁决以后走一遍盲区闭环（同电脑端 echo-kernel）：弃权就登记，之前就是盲区或这次已经第 2 次了给提示；
/// 高置信命中就解盲。返回要给模型的提示（没有就是 None）。
pub fn observe(paths: &Paths, writable: bool, query: &str, gate: &super::crag::Gate, top_ptr: Option<&str>) -> Option<String> {
    use super::crag::Verdict;
    let now = crate::clock::now_local_iso();
    let mut store = Store::open(paths, writable);
    if gate.verdict == Verdict::Abstain {
        let before = store.self_check(query);
        store.record_abstain(query, gate.reason.as_deref().unwrap_or("abstain"), gate.confidence, &now);
        let after = store.self_check(query);
        if before.hit || after.abstain_count >= 2 {
            return after.advisory;
        }
        return None;
    }
    if top_ptr.is_some() && gate.confidence >= RESOLVE_CONFIDENCE {
        store.mark_resolved(query, top_ptr, gate.confidence, &now);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::echo::crag::{Gate, Verdict};

    #[test]
    fn topics_normalize_and_match() {
        assert_eq!(normalize_topic("请问向日葵的花期是什么时候？"), "向日葵 花期 时候");
        assert_eq!(normalize_topic("What is the quota for ERR_QUOTA?"), "quota err_quota");
        assert!(similarity("向日葵 花期 时候", "向日葵 花期 季节") >= SAME_TOPIC);
        assert!(similarity("向日葵 花期", "番茄 炒蛋") < SAME_TOPIC);
    }

    #[test]
    fn abstain_twice_then_advise_then_resolve() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path().join("data"), dir.path().join("cache")).unwrap();
        let abstain = Gate { verdict: Verdict::Abstain, confidence: 0.1, reason: Some("零召回".into()) };
        assert_eq!(observe(&paths, true, "向日葵的花期是什么时候", &abstain, None), None, "第一次只登记");
        let tip = observe(&paths, true, "向日葵花期是什么时候呢", &abstain, None).unwrap();
        assert!(tip.contains("2 次记忆弃权") && tip.contains("切勿编造"), "{tip}");
        let s = Store::open(&paths, false);
        assert_eq!((s.entries().len(), s.entries()[0].abstain_count), (1, 2), "相似主题合并");
        // 高置信命中解盲
        let high = Gate { verdict: Verdict::High, confidence: 0.8, reason: None };
        observe(&paths, true, "向日葵的花期是什么时候", &high, Some("墨:3"));
        let s = Store::open(&paths, false);
        assert_eq!((s.entries()[0].status.as_str(), s.entries()[0].resolved_by_ptr.as_deref()), ("resolved", Some("墨:3")));
        assert!(!s.self_check("向日葵的花期").hit);
        // 只读时一个字节都不写
        let ro = tempfile::tempdir().unwrap();
        let p2 = Paths::new(ro.path().join("data"), ro.path().join("cache")).unwrap();
        observe(&p2, false, "向日葵的花期", &abstain, None);
        assert!(!Store::path_of(&p2).exists());
    }

    #[test]
    fn samples_are_sanitized() {
        let num = format!("{}{}", "1380013", "8000");
        let mail = format!("test{}@{}", "user", "example.com");
        let s = sanitize_sample(&format!("我的号码是 {num}，邮箱 {mail}，key sk-{}", "EXAMPLEfakekey0123"));
        assert!(!s.contains(&mail));
        assert!(!s.contains(&num) && s.contains("<id>") && s.contains("<email>") && s.contains("<REDACTED>"), "{s}");
    }
}
