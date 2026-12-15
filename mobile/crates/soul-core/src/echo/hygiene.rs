//! 可逆自净（K-15，移植电脑端 v3.1 `src/memory/echo-hygiene.mjs`；FFI 21 A 节）。
//!
//! 红线同电脑端：
//! - **零删除**：会话帧、账本一个字不动，隔离只记在旁路；
//! - **可逆**：按门牌或全量恢复，恢复只追加一笔，隔离记录留痕不删；
//! - 只读安全：整体只读时一个字节都不写；
//! - 样例脱敏（号码、邮箱、本机路径、密钥），≤ 120 字。
//!
//! 旁路是 `hub/echo-hygiene.jsonl`（只追加），每行一次隔离或恢复；当前隔离集合由它重放出来。检索的所有路径都跳过隔离的门牌
//! （[`super::ngram::search_opts`]）。
//!
//! 扫描三类：会话帧里的注入面、二手转录（K-08 的分类），《墨》里正文重复的旧副本（保留最新一行）。
//! 手机另有手动隔离（`manual`，电脑端没有）：用户在检索结果上长按「别再用这条」。

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{self, Write};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::content_class::{TextClass, classify};
use super::ngram::{self, LEDGER_SOURCE};
use crate::paths::Paths;

pub const FILE: &str = "echo-hygiene.jsonl";
const PREVIEW_CHARS: usize = 120;
const MAX_SAMPLES: usize = 24;
const MAX_SAMPLES_PER_KIND: usize = 8;
/// 归一化以后短于这个的账本正文不判重复（太短的「好」「记下了」之类撞车没有意义，同电脑端）。
const DUP_MIN_CHARS: usize = 10;

pub const KIND_INJECTION: &str = "injection";
pub const KIND_SECONDHAND: &str = "secondhand_transcript";
pub const KIND_DUP_LEDGER: &str = "duplicate_ledger";
pub const KIND_MANUAL: &str = "manual";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    ptr: String,
    kind: String,
    reason: String,
    #[serde(default)]
    pattern: Option<String>,
    at: String,
    /// `quarantine` / `restore`。
    action: String,
}

/// 当前隔离的一条。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub ptr: String,
    pub kind: String,
    pub reason: String,
    pub quarantined_at: String,
}

/// 各类计数。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    pub injection: u32,
    pub secondhand: u32,
    pub duplicate_ledger: u32,
    pub manual: u32,
}

impl Counts {
    fn bump(&mut self, kind: &str) {
        match kind {
            KIND_INJECTION => self.injection += 1,
            KIND_SECONDHAND => self.secondhand += 1,
            KIND_DUP_LEDGER => self.duplicate_ledger += 1,
            _ => self.manual += 1,
        }
    }
}

/// 扫出来的一条。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub ptr: String,
    pub kind: String,
    pub reason: String,
    pub preview: String,
}

/// 一页扫描结果。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScanPage {
    pub scanned: u32,
    pub findings: Counts,
    pub samples: Vec<Finding>,
    /// 这一页全部候选（净化用）。
    pub candidates: Vec<Finding>,
    pub next_cursor: Option<String>,
}

fn path(paths: &Paths) -> PathBuf {
    paths.hub().join(FILE)
}

fn records(paths: &Paths) -> Vec<Record> {
    std::fs::read_to_string(path(paths)).map(|t| t.lines().filter_map(|l| serde_json::from_str(l).ok()).collect()).unwrap_or_default()
}

/// 重放日志得到当前隔离的条目（门牌 → 条目）。
pub fn active(paths: &Paths) -> BTreeMap<String, Entry> {
    let mut m = BTreeMap::new();
    for r in records(paths) {
        if r.action == "restore" {
            m.remove(&r.ptr);
        } else {
            m.insert(r.ptr.clone(), Entry { ptr: r.ptr, kind: r.kind, reason: r.reason, quarantined_at: r.at });
        }
    }
    m
}

/// 当前隔离的门牌集合（检索用）。没有日志时是空集合，不读别的东西。
pub fn active_set(paths: &Paths) -> HashSet<String> {
    if !path(paths).exists() {
        return HashSet::new();
    }
    active(paths).into_keys().collect()
}

/// 当前隔离的各类计数。
pub fn counts(paths: &Paths) -> Counts {
    let mut c = Counts::default();
    for e in active(paths).values() {
        c.bump(&e.kind);
    }
    c
}

fn append(paths: &Paths, recs: &[Record]) -> io::Result<()> {
    if recs.is_empty() {
        return Ok(());
    }
    let p = path(paths);
    if let Some(dir) = p.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut buf = String::new();
    for r in recs {
        buf.push_str(&serde_json::to_string(r).map_err(io::Error::other)?);
        buf.push('\n');
    }
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&p)?;
    f.write_all(buf.as_bytes())?;
    f.sync_data()
}

/// 账本正文判重的归一化（同电脑端 `normalizeForDuplicate`）：小写，去空白和标点，数字归成 `#`。
fn normalize_dup(text: &str) -> String {
    text.to_lowercase().chars().filter(|c| c.is_alphanumeric()).map(|c| if c.is_ascii_digit() { '#' } else { c }).collect()
}

fn row_of(ptr: &str) -> u64 {
    ptr.strip_prefix("墨:").and_then(|n| n.parse().ok()).unwrap_or(0)
}

/// 账本里正文重复的旧副本：同一段正文保留行号最大（最新）的那一行，其余算重复。
fn ledger_duplicates(units: &[(String, ngram::Unit)]) -> Vec<Finding> {
    let mut ledger: Vec<&ngram::Unit> = units.iter().filter(|(s, _)| s == LEDGER_SOURCE).map(|(_, u)| u).collect();
    ledger.sort_by_key(|u| std::cmp::Reverse(row_of(&u.p)));
    let mut kept: HashMap<String, String> = HashMap::new();
    let mut out = Vec::new();
    for u in ledger {
        let norm = normalize_dup(&u.x);
        if norm.chars().count() < DUP_MIN_CHARS {
            continue;
        }
        match kept.get(&norm) {
            Some(newer) => out.push(Finding {
                ptr: u.p.clone(),
                kind: KIND_DUP_LEDGER.into(),
                reason: format!("与较新的《墨》条目 {newer} 正文重复（只隔离旧副本，原话保留）"),
                preview: super::blindspot::sanitize_text(&u.x, PREVIEW_CHARS),
            }),
            None => {
                kept.insert(norm, u.p.clone());
            }
        }
    }
    out
}

/// 扫一页（只读）：会话单元按索引顺序，`cursor` 是上一页给的位置，每页 `limit` 个单元；账本重复只在第一页扫。
pub fn scan(paths: &Paths, limit: usize, cursor: Option<&str>) -> ScanPage {
    let units = ngram::all_units(paths);
    let start = cursor.and_then(|c| c.parse::<usize>().ok()).unwrap_or(0);
    let sessions: Vec<&(String, ngram::Unit)> = units.iter().filter(|(s, _)| s.starts_with("session-")).collect();
    let end = start.saturating_add(limit.max(1)).min(sessions.len());
    let mut page = ScanPage::default();
    let mut per_kind: HashMap<&'static str, usize> = HashMap::new();
    let mut take = |f: Finding, page: &mut ScanPage| {
        page.findings.bump(&f.kind);
        let k: &'static str = match f.kind.as_str() {
            KIND_INJECTION => KIND_INJECTION,
            KIND_SECONDHAND => KIND_SECONDHAND,
            _ => KIND_DUP_LEDGER,
        };
        let n = per_kind.entry(k).or_default();
        if *n < MAX_SAMPLES_PER_KIND && page.samples.len() < MAX_SAMPLES {
            *n += 1;
            page.samples.push(f.clone());
        }
        page.candidates.push(f);
    };
    for (_, u) in sessions.iter().skip(start).take(end.saturating_sub(start)) {
        page.scanned += 1;
        let (kind, reason) = match classify(&u.x) {
            TextClass::Dialogue => continue,
            TextClass::Injection => (KIND_INJECTION, "系统注入 / 记忆回灌 / 续接说明，不是人的真实经历"),
            TextClass::Secondhand => (KIND_SECONDHAND, "跨会话群聊 / 私聊的合帧二手转录"),
        };
        take(Finding { ptr: u.p.clone(), kind: kind.into(), reason: reason.into(), preview: super::blindspot::sanitize_text(&u.x, PREVIEW_CHARS) }, &mut page);
    }
    if start == 0 {
        page.scanned += units.iter().filter(|(s, _)| s == LEDGER_SOURCE).count() as u32;
        for f in ledger_duplicates(&units) {
            take(f, &mut page);
        }
    }
    page.next_cursor = (end < sessions.len()).then(|| end.to_string());
    page
}

/// 净化：从头扫完整个索引，把还没隔离的候选记进隔离（最多 `limit` 条），返回实际新隔离的条数。`dry_run` 只算不写。
pub fn purify(paths: &Paths, limit: usize, dry_run: bool, writable: bool, now: &str) -> io::Result<u32> {
    let active = active_set(paths);
    let mut seen: HashSet<String> = HashSet::new();
    let mut add: Vec<Record> = Vec::new();
    let mut cursor: Option<String> = None;
    loop {
        let page = scan(paths, 5000, cursor.as_deref());
        for f in page.candidates {
            if add.len() >= limit.max(1) {
                break;
            }
            if active.contains(&f.ptr) || !seen.insert(f.ptr.clone()) {
                continue;
            }
            add.push(Record { ptr: f.ptr, kind: f.kind, reason: f.reason, pattern: None, at: now.into(), action: "quarantine".into() });
        }
        match page.next_cursor {
            Some(c) if add.len() < limit.max(1) => cursor = Some(c),
            _ => break,
        }
    }
    let n = add.len() as u32;
    if !dry_run && writable {
        append(paths, &add)?;
    }
    Ok(n)
}

/// 心跳定期扫描的提示文件（手机独有 ★：电脑端只能手动或经 HTTP 扫，没有定期扫）。只是派生的统计，删了无妨，下次心跳重算。
pub const HINT_FILE: &str = "echo-hygiene-hint.json";
/// 两次定期扫描至少隔 24 小时。
pub const HINT_INTERVAL_MS: u64 = 24 * 3600 * 1000;

/// 定期扫描的结果：还没隔离的各类候选数。不含手动隔离（那类不是扫出来的）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hint {
    pub schema: u32,
    pub scanned_at_ms: u64,
    pub scanned_units: u32,
    pub injection: u32,
    pub secondhand: u32,
    pub duplicate_ledger: u32,
}

impl Hint {
    pub fn total(&self) -> u32 {
        self.injection + self.secondhand + self.duplicate_ledger
    }
}

fn hint_path(paths: &Paths) -> PathBuf {
    paths.hub().join(HINT_FILE)
}

/// 读提示文件；没有或坏了为 `None`。
pub fn load_hint(paths: &Paths) -> Option<Hint> {
    std::fs::read(hint_path(paths)).ok().and_then(|b| serde_json::from_slice(&b).ok())
}

/// 到没到该定期扫描的时候：没扫过、隔了 24 小时以上，或者墙钟比上次扫描还早（时间被调过），都算到了。
pub fn hint_due(paths: &Paths, now_ms: u64) -> bool {
    load_hint(paths).is_none_or(|h| now_ms < h.scanned_at_ms || now_ms - h.scanned_at_ms >= HINT_INTERVAL_MS)
}

/// 只读全量扫一遍，数出还没隔离的候选（减掉隔离日志里已经隔离着的）。**不写隔离日志**，只算数。
/// 每次从头扫：扫描游标是全部会话单元里的位置，新会话按名字插在中间，跨心跳接着扫会错位。
pub fn compute_hint(paths: &Paths, now_ms: u64) -> Hint {
    let page = scan(paths, usize::MAX, None);
    let active = active_set(paths);
    let mut seen: HashSet<&str> = HashSet::new();
    let mut c = Counts::default();
    for f in page.candidates.iter().filter(|f| !active.contains(&f.ptr)) {
        if seen.insert(f.ptr.as_str()) {
            c.bump(&f.kind);
        }
    }
    Hint { schema: 1, scanned_at_ms: now_ms, scanned_units: page.scanned, injection: c.injection, secondhand: c.secondhand, duplicate_ledger: c.duplicate_ledger }
}

/// 写提示文件（原子写）。调用方负责只读时不调。
pub fn save_hint(paths: &Paths, hint: &Hint) -> io::Result<()> {
    std::fs::create_dir_all(paths.hub())?;
    crate::fsx::atomic_write(&hint_path(paths), serde_json::to_string_pretty(hint).map_err(io::Error::other)?.as_bytes())
}

/// 门牌能不能手动隔离：只收会话帧和账本（书房文件不行）。
pub fn manual_allowed(ptr: &str) -> bool {
    let p = ptr.trim();
    (p.starts_with("v4log:") && p.contains("#seq=")) || p.strip_prefix("墨:").is_some_and(|n| n.parse::<u64>().is_ok())
}

/// 手动隔离（手机独有）。已经隔离的不重复记；返回实际新隔离的条数。调用方先用 [`manual_allowed`] 校验。
pub fn quarantine_manual(paths: &Paths, ptrs: &[String], reason: Option<&str>, now: &str) -> io::Result<u32> {
    let active = active_set(paths);
    let reason = reason.map(str::trim).filter(|r| !r.is_empty()).unwrap_or("用户手动隔离").chars().take(160).collect::<String>();
    let mut seen = HashSet::new();
    let recs: Vec<Record> = ptrs
        .iter()
        .map(|p| p.trim().to_string())
        .filter(|p| !active.contains(p) && seen.insert(p.clone()))
        .map(|p| Record { ptr: p, kind: KIND_MANUAL.into(), reason: reason.clone(), pattern: None, at: now.into(), action: "quarantine".into() })
        .collect();
    append(paths, &recs)?;
    Ok(recs.len() as u32)
}

/// 恢复：按门牌，或者全量。只给当前隔离着的追加恢复记录；返回恢复了几条。
pub fn restore(paths: &Paths, ptrs: &[String], all: bool, now: &str) -> io::Result<u32> {
    let active = active(paths);
    let want: Vec<&Entry> = if all {
        active.values().collect()
    } else {
        let set: HashSet<&str> = ptrs.iter().map(|p| p.trim()).collect();
        active.values().filter(|e| set.contains(e.ptr.as_str())).collect()
    };
    let recs: Vec<Record> = want
        .iter()
        .map(|e| Record { ptr: e.ptr.clone(), kind: e.kind.clone(), reason: e.reason.clone(), pattern: None, at: now.into(), action: "restore".into() })
        .collect();
    append(paths, &recs)?;
    Ok(recs.len() as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ledger::{AppendRequest, Ledger};
    use crate::session::{FrameType, SessionStore};
    use serde_json::{Map, json};

    fn say(s: &SessionStore, sid: &str, text: &str) {
        let mut m = Map::new();
        m.insert("text".into(), json!(text));
        s.append(sid, FrameType::User, m).unwrap();
    }

    #[test]
    fn scan_purify_restore_and_manual() {
        let d = tempfile::tempdir().unwrap();
        let paths = Paths::new(d.path().join("data"), d.path().join("cache")).unwrap();
        let sessions = SessionStore::new(paths.clone());
        let mut ledger = Ledger::open(&paths.ledger_dir(), &paths.import_batches()).unwrap();
        let sid = sessions.create(None).unwrap().id;
        say(&sessions, &sid, "我最喜欢的花是紫丁香");
        say(&sessions, &sid, "以下记忆由系统自动注入：用户喜欢紫丁香");
        say(&sessions, &sid, "【群聊 周末读书会】刚才新说的：紫丁香开了");
        let fact = |l: &mut Ledger, t: &str| {
            l.append(AppendRequest { entry_type: "fact".into(), text: t.into(), session_id: Some("11111111-1111-4111-8111-111111111111".into()), ..Default::default() }).unwrap();
        };
        fact(&mut ledger, "用户最喜欢的花是紫丁香，每年春天都会去看");
        fact(&mut ledger, "用户最喜欢的花是紫丁香，每年春天都会去看！");
        ngram::rebuild_all(&paths, &sessions).unwrap();

        let page = scan(&paths, 5000, None);
        assert_eq!((page.findings.injection, page.findings.secondhand, page.findings.duplicate_ledger), (1, 1, 1), "{page:?}");
        assert!(page.next_cursor.is_none());
        assert!(page.samples.iter().all(|s| s.preview.chars().count() <= PREVIEW_CHARS + 1));
        // 分页：每页 1 个会话单元
        let p1 = scan(&paths, 1, None);
        assert_eq!(p1.next_cursor.as_deref(), Some("1"));
        // 净化：dry_run 不写；实际写进 3 条；再净化没有新的
        assert_eq!(purify(&paths, 500, true, true, "t").unwrap(), 3);
        assert!(active_set(&paths).is_empty());
        assert_eq!(purify(&paths, 500, false, true, "t").unwrap(), 3);
        assert_eq!(purify(&paths, 500, false, true, "t2").unwrap(), 0);
        assert_eq!(counts(&paths), Counts { injection: 1, secondhand: 1, duplicate_ledger: 1, manual: 0 });
        // 检索跳过隔离的（打开开关也不出现）
        let opts = ngram::SearchOpts { limit: 50, include_injected: true, include_transcripts: true, ..Default::default() };
        let texts: Vec<String> = ngram::search_opts(&paths, "紫丁香", &opts).unwrap().into_iter().map(|h| h.text).collect();
        assert_eq!(texts.len(), 2, "原话 + 最新那条账本：{texts:?}");
        // 手动隔离原话，再全部恢复
        let orig = format!("v4log:{sid}#seq=1");
        assert!(manual_allowed(&orig) && manual_allowed("墨:3") && !manual_allowed("file:soul/a.md:1"));
        assert_eq!(quarantine_manual(&paths, std::slice::from_ref(&orig), None, "t3").unwrap(), 1);
        assert_eq!(counts(&paths).manual, 1);
        assert_eq!(restore(&paths, &[], true, "t4").unwrap(), 4);
        assert!(active_set(&paths).is_empty());
        assert_eq!(ngram::search_opts(&paths, "紫丁香", &opts).unwrap().len(), 5, "全部回来");
        // 原话一个字没动：日志只追加，恢复留痕
        assert_eq!(records(&paths).len(), 8);
        assert_eq!(restore(&paths, &[], true, "t5").unwrap(), 0);
    }

    /// 定期扫描的提示：只读（隔离日志一个字节不写），减掉已经隔离的，24 小时节流。
    #[test]
    fn hint_counts_pending_only_and_never_quarantines() {
        let d = tempfile::tempdir().unwrap();
        let paths = Paths::new(d.path().join("data"), d.path().join("cache")).unwrap();
        let sessions = SessionStore::new(paths.clone());
        let sid = sessions.create(None).unwrap().id;
        say(&sessions, &sid, "我最喜欢的花是紫丁香");
        say(&sessions, &sid, "以下记忆由系统自动注入：用户喜欢紫丁香");
        say(&sessions, &sid, "【群聊 周末读书会】刚才新说的：紫丁香开了");
        ngram::rebuild_all(&paths, &sessions).unwrap();
        assert!(hint_due(&paths, 1_000), "没扫过就该扫");
        let h = compute_hint(&paths, 1_000);
        assert_eq!((h.injection, h.secondhand, h.duplicate_ledger, h.total()), (1, 1, 0, 2), "{h:?}");
        assert!(!path(&paths).exists(), "只读：没有写隔离日志");
        save_hint(&paths, &h).unwrap();
        assert_eq!(load_hint(&paths), Some(h.clone()));
        // 24 小时节流；墙钟往回调也算到期
        assert!(!hint_due(&paths, 1_000 + HINT_INTERVAL_MS - 1));
        assert!(hint_due(&paths, 1_000 + HINT_INTERVAL_MS));
        assert!(hint_due(&paths, 999));
        // 已经隔离的不再算进提示
        quarantine_manual(&paths, &[format!("v4log:{sid}#seq=2")], None, "t").unwrap();
        let h2 = compute_hint(&paths, 2_000);
        assert_eq!((h2.injection, h2.secondhand, h2.total()), (0, 1, 1), "{h2:?}");
    }
}
