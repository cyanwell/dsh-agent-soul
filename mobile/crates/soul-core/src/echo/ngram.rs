//! 2-gram 分片索引（DESIGN.md §7.1 第 3 条、§6.1「索引的两阶段回执」）。
//!
//! - 目录：`hub/index/ngram/<来源>/<分片>.idx`（JSONL，一行一个检索单元），`hub/index/meta.json` 记每个分片的
//!   覆盖范围、单元数、sha256 和每个来源的游标。来源三类：`session-<sid>`（每 512 帧一个分片）、`ledger`（一个账本段
//!   一个分片）、`soul-docs`（书房里的 .md，一个分片）。
//! - 增量更新只重写最后一个分片；每个分片的提交走两阶段回执（`hub/index-receipts.jsonl`，沿革）：
//!   ① 追加 pending → ② 原子写分片 → ③ 原子替换 meta.json（**提交点**）→ ④ 追加 done。
//! - 启动时（以及每次更新前）核对：meta 里登记的分片缺了或 sha 对不上就从权威源重建那一个分片；
//!   悬着的 pending（没 done）要么 meta 已经指向它（补 done），要么没提交（记 aborted，随后照游标重放）。
//! - 分词与打分照仓库 `session/store.mjs`：连续汉字切 2-gram，英文数字按词（≥2 个字符）；整串命中记 1 分，
//!   否则命中词数 / 总词数，低于 0.34 不要；按分数降序、时间升序。
//! - 帧里的图片从不进索引；正文里 200 字以上的 base64 串在分词前剔掉。
//!
//! 索引是衍生物：任何分片、meta.json 删掉都能逐字节重建（`authority::REBUILDERS`）。

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::agent::context::sha256_hex;
use crate::fsx::atomic_write;
use crate::fsx::failpoint::hit;
use crate::paths::Paths;
use crate::session::{FrameLite, SessionStore};

pub const SESSION_SHARD_FRAMES: u64 = 512;
pub const UNIT_TEXT_MAX: usize = 2000;
pub const MIN_SCORE: f64 = 0.34;
pub const META_FILE: &str = "meta.json";
pub const LEDGER_SOURCE: &str = "ledger";
pub const DOCS_SOURCE: &str = "soul-docs";

/// 一个检索单元。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unit {
    /// 门牌：`v4log:<sid>#seq=<n>`、`墨:<row>`、`file:<path>:<line>`。
    pub p: String,
    /// 毫秒时间戳（书房文件为 0）。
    pub t: u64,
    /// 帧类型或账本类型。
    pub k: String,
    /// 去掉 base64 后的正文（最多 2000 字）。
    pub x: String,
    /// 检索单元（2-gram / 词），排好序。
    pub g: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShardMeta {
    pub name: String,
    pub from: u64,
    pub to: u64,
    pub units: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceMeta {
    pub shards: Vec<ShardMeta>,
    /// 下一个要索引的位置（会话：帧 seq；账本：行号）。
    pub cursor: u64,
    /// 书房：全部文件内容的摘要（变了就重写那个分片）。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub digest: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Meta {
    pub schema: u32,
    pub sources: BTreeMap<String, SourceMeta>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UpdateReport {
    pub shards_written: u32,
    pub units_added: u64,
    pub recovered: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub ptr: String,
    pub t: u64,
    pub kind: String,
    pub text: String,
    pub score: f64,
    pub source: String,
}

fn index_root(paths: &Paths) -> PathBuf {
    paths.hub().join("index")
}

pub fn receipts_path(paths: &Paths) -> PathBuf {
    paths.hub().join("index-receipts.jsonl")
}

fn shard_path(paths: &Paths, source: &str, shard: &str) -> PathBuf {
    index_root(paths).join("ngram").join(source).join(format!("{shard}.idx"))
}

// —— 分词 ——

static RUNS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\u{4e00}-\u{9fa5}]+|[a-z0-9_]+").expect("合法正则"));
static BASE64_RUN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[A-Za-z0-9+/=_-]{200,}").expect("合法正则"));

/// 仓库 `tokenize`：小写后，连续汉字切 2-gram（单字就留单字），英文数字按词（≥2 个字符）。去重、排序。
pub fn tokenize(text: &str) -> Vec<String> {
    let low = text.to_lowercase();
    let mut out = std::collections::BTreeSet::new();
    for m in RUNS.find_iter(&low) {
        let r = m.as_str();
        let chars: Vec<char> = r.chars().collect();
        if chars[0] >= '\u{4e00}' && chars[0] <= '\u{9fa5}' {
            if chars.len() == 1 {
                out.insert(r.to_string());
                continue;
            }
            for w in chars.windows(2) {
                out.insert(w.iter().collect::<String>());
            }
        } else if chars.len() >= 2 {
            out.insert(r.to_string());
        }
    }
    out.into_iter().collect()
}

/// 去掉 base64 串（图片、二进制读出来的东西不进索引）。
pub fn strip_base64(s: &str) -> String {
    BASE64_RUN.replace_all(s, " ").into_owned()
}

fn make_unit(p: String, t: u64, k: &str, raw: &str) -> Option<Unit> {
    let clean = strip_base64(raw);
    let clean = clean.trim();
    if clean.is_empty() {
        return None;
    }
    let g = tokenize(clean);
    if g.is_empty() && clean.chars().count() < 2 {
        return None;
    }
    Some(Unit { p, t, k: k.to_string(), x: clean.chars().take(UNIT_TEXT_MAX).collect(), g })
}

fn encode_units(units: &[Unit]) -> Vec<u8> {
    let mut out = Vec::new();
    for u in units {
        out.extend_from_slice(serde_json::to_string(u).expect("单元一定能序列化").as_bytes());
        out.push(b'\n');
    }
    out
}

fn read_units(path: &Path) -> io::Result<Vec<Unit>> {
    let text = fs::read_to_string(path)?;
    text.lines().filter(|l| !l.trim().is_empty()).map(|l| serde_json::from_str(l).map_err(io::Error::other)).collect()
}

// —— 各来源：从权威源算出单元 ——

fn session_unit(sid: &str, f: &FrameLite) -> Option<Unit> {
    let text = match f.kind.as_str() {
        "user" | "assistant" | "summary" => f.text.clone().unwrap_or_default(),
        "system" if !f.transient.unwrap_or(false) => f.text.clone().unwrap_or_default(),
        "tool_result" => crate::agent::context::content_string(f.content.as_ref()),
        _ => return None,
    };
    make_unit(format!("v4log:{sid}#seq={}", f.seq), f.t, &f.kind, &text)
}

/// 会话里 seq ≥ from 的轻量帧（只读索引里需要的帧，不碰图片）。
fn session_frames_from(sessions: &SessionStore, sid: &str, from: u64) -> io::Result<Vec<FrameLite>> {
    let idx = sessions.index(sid)?;
    idx.iter().filter(|l| l.seq >= from).map(|l| sessions.read_lite_at(sid, l)).collect()
}

fn ledger_segments(paths: &Paths) -> io::Result<Vec<PathBuf>> {
    let dir = paths.ledger_dir();
    if !dir.is_dir() {
        return Ok(vec![]);
    }
    let mut v: Vec<PathBuf> = fs::read_dir(&dir)?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("seg-") && n.ends_with(".jsonl")))
        .collect();
    v.sort();
    Ok(v)
}

fn iso_ms(s: &str) -> u64 {
    chrono::DateTime::parse_from_rfc3339(s).map(|d| d.timestamp_millis().max(0) as u64).unwrap_or(0)
}

/// 一个账本段里的行：(行号, 单元)。只读完整、解析得了的行。
fn ledger_segment_units(path: &Path) -> io::Result<Vec<(u64, Option<Unit>)>> {
    let text = fs::read_to_string(path)?;
    let mut out = Vec::new();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let Ok(raw) = serde_json::from_str::<Value>(line) else { continue };
        // 行格式 `{"crc":…,"prev":"…","e":{…}}`（ledger/store.rs）
        let v = raw.get("e").cloned().unwrap_or(raw);
        let Some(row) = v.get("row_id").and_then(Value::as_u64) else { continue };
        let ty = v.get("type").and_then(Value::as_str).unwrap_or("");
        let body = v.get("text").and_then(Value::as_str).unwrap_or("");
        let t = v.get("t").and_then(Value::as_str).map(iso_ms).unwrap_or(0);
        out.push((row, make_unit(format!("墨:{row}"), t, ty, body)));
    }
    Ok(out)
}

fn doc_files(paths: &Paths) -> Vec<(String, PathBuf)> {
    fn walk(base: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) {
        let Ok(rd) = fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let Ok(ft) = e.file_type() else { continue };
            let p = e.path();
            if ft.is_dir() {
                walk(base, &p, out);
            } else if ft.is_file() && p.extension().and_then(|x| x.to_str()) == Some("md") {
                let rel = p.strip_prefix(base).unwrap_or(&p).to_string_lossy().replace('\\', "/");
                out.push((rel, p));
            }
        }
    }
    let mut out = Vec::new();
    walk(paths.root(), &paths.soul(), &mut out);
    out.sort();
    out
}

fn docs_digest(files: &[(String, PathBuf)]) -> String {
    let mut acc = String::new();
    for (rel, p) in files {
        let bytes = fs::read(p).unwrap_or_default();
        acc.push_str(rel);
        acc.push('\0');
        acc.push_str(&sha256_hex(&String::from_utf8_lossy(&bytes)));
        acc.push('\n');
    }
    sha256_hex(&acc)
}

fn docs_units(files: &[(String, PathBuf)]) -> Vec<Unit> {
    let mut out = Vec::new();
    for (rel, p) in files {
        let text = fs::read_to_string(p).unwrap_or_default();
        for (i, line) in text.lines().enumerate() {
            if let Some(u) = make_unit(format!("file:{rel}:{}", i + 1), 0, "doc", line) {
                out.push(u);
            }
        }
    }
    out
}

// —— 计划：每个来源下一步要写哪个分片 ——

/// 一次分片写入。
struct Write1 {
    source: String,
    shard: ShardMeta,
    bytes: Vec<u8>,
    next: SourceMeta,
}

fn shard_meta(name: String, from: u64, to: u64, units: &[Unit], bytes: &[u8]) -> ShardMeta {
    ShardMeta { name, from, to, units: units.len() as u64, sha256: sha256_hex(&String::from_utf8_lossy(bytes)) }
}

fn session_shard_name(k: u64) -> String {
    format!("{k:06}")
}

/// 会话来源的下一次写入：从游标起，落在「游标所在分片」里的新帧并进那个分片重写。
fn plan_session(paths: &Paths, sessions: &SessionStore, sid: &str, cur: &SourceMeta) -> io::Result<Option<Write1>> {
    let source = format!("session-{sid}");
    let frames = session_frames_from(sessions, sid, cur.cursor)?;
    let Some(first) = frames.first() else { return Ok(None) };
    let k = first.seq / SESSION_SHARD_FRAMES;
    let (lo, hi) = (k * SESSION_SHARD_FRAMES, (k + 1) * SESSION_SHARD_FRAMES - 1);
    let name = session_shard_name(k);
    // 这个分片原有的单元（如果它已经登记过）
    let mut units = match cur.shards.iter().find(|s| s.name == name) {
        Some(_) => read_units(&shard_path(paths, &source, &name)).unwrap_or_default(),
        None => Vec::new(),
    };
    let in_shard: Vec<&FrameLite> = frames.iter().filter(|f| f.seq <= hi).collect();
    units.extend(in_shard.iter().filter_map(|f| session_unit(sid, f)));
    let last_seq = in_shard.last().map(|f| f.seq).unwrap_or(first.seq);
    let bytes = encode_units(&units);
    let meta = shard_meta(name.clone(), lo, last_seq, &units, &bytes);
    let mut next = cur.clone();
    next.shards.retain(|s| s.name != name);
    next.shards.push(meta.clone());
    next.shards.sort_by(|a, b| a.name.cmp(&b.name));
    next.cursor = last_seq + 1;
    Ok(Some(Write1 { source, shard: meta, bytes, next }))
}

fn plan_ledger(paths: &Paths, cur: &SourceMeta) -> io::Result<Option<Write1>> {
    for seg in ledger_segments(paths)? {
        let rows = ledger_segment_units(&seg)?;
        let Some(max_row) = rows.iter().map(|(r, _)| *r).max() else { continue };
        if max_row < cur.cursor {
            continue;
        }
        let name = seg.file_stem().and_then(|s| s.to_str()).unwrap_or("seg").to_string();
        let min_row = rows.iter().map(|(r, _)| *r).min().unwrap_or(0);
        let units: Vec<Unit> = rows.into_iter().filter_map(|(_, u)| u).collect();
        let bytes = encode_units(&units);
        let meta = shard_meta(name.clone(), min_row, max_row, &units, &bytes);
        let mut next = cur.clone();
        next.shards.retain(|s| s.name != name);
        next.shards.push(meta.clone());
        next.shards.sort_by(|a, b| a.name.cmp(&b.name));
        next.cursor = max_row + 1;
        return Ok(Some(Write1 { source: LEDGER_SOURCE.into(), shard: meta, bytes, next }));
    }
    Ok(None)
}

fn plan_docs(paths: &Paths, cur: &SourceMeta) -> Option<Write1> {
    let files = doc_files(paths);
    let digest = docs_digest(&files);
    if digest == cur.digest {
        return None;
    }
    let units = docs_units(&files);
    let bytes = encode_units(&units);
    let meta = shard_meta("docs".into(), 0, files.len() as u64, &units, &bytes);
    let next = SourceMeta { shards: vec![meta.clone()], cursor: 0, digest };
    Some(Write1 { source: DOCS_SOURCE.into(), shard: meta, bytes, next })
}

// —— 读写 meta 与回执 ——

pub fn load_meta(paths: &Paths) -> Meta {
    fs::read(index_root(paths).join(META_FILE)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Meta { schema: 1, sources: BTreeMap::new() })
}

fn save_meta(paths: &Paths, meta: &Meta) -> io::Result<()> {
    let mut bytes = serde_json::to_vec_pretty(meta).map_err(io::Error::other)?;
    bytes.push(b'\n');
    atomic_write(&index_root(paths).join(META_FILE), &bytes)
}

fn append_receipt(paths: &Paths, v: Value) -> io::Result<()> {
    let p = receipts_path(paths);
    if let Some(d) = p.parent() {
        fs::create_dir_all(d)?;
    }
    let mut f = fs::OpenOptions::new().create(true).append(true).open(&p)?;
    f.write_all(format!("{v}\n").as_bytes())?;
    f.sync_data()
}

fn commit(paths: &Paths, meta: &mut Meta, w: Write1) -> io::Result<()> {
    let base = json!({"source": w.source, "shard": w.shard.name, "sha256": w.shard.sha256, "cursor": w.next.cursor});
    let mut pending = base.clone();
    pending["state"] = json!("pending");
    pending["t"] = json!(crate::session::frame::now_ms());
    append_receipt(paths, pending)?;
    hit("ngram.after_pending")?;
    let p = shard_path(paths, &w.source, &w.shard.name);
    if let Some(d) = p.parent() {
        fs::create_dir_all(d)?;
    }
    atomic_write(&p, &w.bytes)?;
    hit("ngram.after_shard")?;
    meta.sources.insert(w.source.clone(), w.next);
    save_meta(paths, meta)?; // 提交点
    hit("ngram.after_meta")?;
    let mut done = base;
    done["state"] = json!("done");
    done["t"] = json!(crate::session::frame::now_ms());
    append_receipt(paths, done)
}

/// 悬着的 pending：meta 已经指向它就补 done，否则记 aborted（随后的更新会照游标重放）。
fn settle_receipts(paths: &Paths, meta: &Meta, report: &mut UpdateReport) -> io::Result<()> {
    let Ok(text) = fs::read_to_string(receipts_path(paths)) else { return Ok(()) };
    let mut open: BTreeMap<(String, String, String), Value> = BTreeMap::new();
    for line in text.lines() {
        let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
        let key = (
            v["source"].as_str().unwrap_or("").to_string(),
            v["shard"].as_str().unwrap_or("").to_string(),
            v["sha256"].as_str().unwrap_or("").to_string(),
        );
        match v["state"].as_str() {
            Some("pending") => {
                open.insert(key, v);
            }
            _ => {
                open.remove(&key);
            }
        }
    }
    for ((source, shard, sha), v) in open {
        let committed = meta.sources.get(&source).is_some_and(|s| s.shards.iter().any(|x| x.name == shard && x.sha256 == sha));
        let mut r = v.clone();
        r["state"] = json!(if committed { "done" } else { "aborted" });
        r["t"] = json!(crate::session::frame::now_ms());
        r["recovered"] = json!(true);
        append_receipt(paths, r)?;
        report.recovered.push(format!("{source}/{shard}：{}", if committed { "已提交，补记 done" } else { "未提交，照游标重放" }));
    }
    Ok(())
}

/// meta 登记的分片缺了或 sha 对不上：从权威源重建那一个分片。
fn verify_shards(paths: &Paths, sessions: &SessionStore, meta: &Meta, report: &mut UpdateReport) -> io::Result<()> {
    for (source, sm) in &meta.sources {
        for s in &sm.shards {
            let p = shard_path(paths, source, &s.name);
            let ok = fs::read(&p).map(|b| sha256_hex(&String::from_utf8_lossy(&b)) == s.sha256).unwrap_or(false);
            if !ok {
                rebuild_shard(paths, sessions, source, s)?;
                report.recovered.push(format!("{source}/{}：分片缺失或损坏，已重建", s.name));
            }
        }
    }
    Ok(())
}

/// 从权威源重建一个已登记的分片（内容与覆盖范围照 meta）。
fn rebuild_shard(paths: &Paths, sessions: &SessionStore, source: &str, s: &ShardMeta) -> io::Result<()> {
    let units: Vec<Unit> = if let Some(sid) = source.strip_prefix("session-") {
        session_frames_from(sessions, sid, s.from)?.iter().filter(|f| f.seq <= s.to).filter_map(|f| session_unit(sid, f)).collect()
    } else if source == LEDGER_SOURCE {
        let seg = paths.ledger_dir().join(format!("{}.jsonl", s.name));
        ledger_segment_units(&seg)?.into_iter().filter(|(r, _)| *r >= s.from && *r <= s.to).filter_map(|(_, u)| u).collect()
    } else {
        docs_units(&doc_files(paths))
    };
    let p = shard_path(paths, source, &s.name);
    if let Some(d) = p.parent() {
        fs::create_dir_all(d)?;
    }
    atomic_write(&p, &encode_units(&units))
}

/// 增量更新全部来源（心跳 S2、回合结束）。幂等：没有新东西就什么都不写。
pub fn update(paths: &Paths, sessions: &SessionStore) -> io::Result<UpdateReport> {
    let mut report = UpdateReport::default();
    let mut meta = load_meta(paths);
    settle_receipts(paths, &meta, &mut report)?;
    verify_shards(paths, sessions, &meta, &mut report)?;
    let mut sids: Vec<String> = sessions.list()?.into_iter().map(|m| m.id).collect();
    sids.sort();
    loop {
        let mut wrote = false;
        for sid in &sids {
            let key = format!("session-{sid}");
            let cur = meta.sources.get(&key).cloned().unwrap_or_default();
            if let Some(w) = plan_session(paths, sessions, sid, &cur)? {
                report.units_added += w.shard.units.saturating_sub(cur.shards.iter().find(|s| s.name == w.shard.name).map(|s| s.units).unwrap_or(0));
                commit(paths, &mut meta, w)?;
                report.shards_written += 1;
                wrote = true;
            }
        }
        let cur = meta.sources.get(LEDGER_SOURCE).cloned().unwrap_or_default();
        if let Some(w) = plan_ledger(paths, &cur)? {
            commit(paths, &mut meta, w)?;
            report.shards_written += 1;
            wrote = true;
        }
        let cur = meta.sources.get(DOCS_SOURCE).cloned().unwrap_or_default();
        if let Some(w) = plan_docs(paths, &cur) {
            commit(paths, &mut meta, w)?;
            report.shards_written += 1;
            wrote = true;
        }
        if !wrote {
            break;
        }
    }
    if !index_root(paths).join(META_FILE).exists() {
        save_meta(paths, &meta)?;
    }
    Ok(report)
}

/// 删掉整个索引，从头建（结果与增量逐字节一致）。
pub fn rebuild_all(paths: &Paths, sessions: &SessionStore) -> io::Result<UpdateReport> {
    let root = index_root(paths);
    if root.exists() {
        fs::remove_dir_all(&root)?;
    }
    update(paths, sessions)
}

/// `authority::REBUILDERS` 用：重建 `hub/index/` 下的一个衍生文件。
pub fn rebuild_path(paths: &Paths, rel: &str) -> io::Result<()> {
    let sessions = SessionStore::new(paths.clone());
    if rel == "hub/index/meta.json" {
        rebuild_all(paths, &sessions).map(|_| ())
    } else {
        let meta = load_meta(paths);
        let mut r = UpdateReport::default();
        verify_shards(paths, &sessions, &meta, &mut r)
    }
}

/// 检索：合并全部分片的结果。
pub fn search(paths: &Paths, query: &str, limit: usize) -> io::Result<Vec<Hit>> {
    let terms = tokenize(query);
    if terms.is_empty() {
        return Ok(vec![]);
    }
    let needle = query.to_lowercase();
    let meta = load_meta(paths);
    let mut hits = Vec::new();
    for (source, sm) in &meta.sources {
        for s in &sm.shards {
            for u in read_units(&shard_path(paths, source, &s.name)).unwrap_or_default() {
                let score = if u.x.to_lowercase().contains(&needle) {
                    1.0
                } else {
                    terms.iter().filter(|t| u.g.binary_search(t).is_ok()).count() as f64 / terms.len() as f64
                };
                if score >= MIN_SCORE {
                    hits.push(Hit { ptr: u.p, t: u.t, kind: u.k, text: u.x, score, source: source.clone() });
                }
            }
        }
    }
    hits.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal).then(a.t.cmp(&b.t)).then(a.ptr.cmp(&b.ptr)));
    hits.truncate(limit.max(1));
    Ok(hits)
}

/// 门牌能不能回取（`search_returns_ptrs_resolvable`、doctor 的 anchor 项用）。
pub fn resolve(paths: &Paths, sessions: &SessionStore, ledger: &crate::ledger::Ledger, ptr: &str) -> Option<String> {
    if let Some(rest) = ptr.strip_prefix("v4log:") {
        let (sid, seq) = rest.split_once("#seq=")?;
        let seq: u64 = seq.parse().ok()?;
        let idx = sessions.index(sid).ok()?;
        let line = idx.iter().find(|l| l.seq == seq)?;
        let f = sessions.read_lite_at(sid, line).ok()?;
        return Some(f.text.unwrap_or_else(|| crate::agent::context::content_string(f.content.as_ref())));
    }
    if let Some(n) = ptr.strip_prefix("墨:") {
        return ledger.get(n.parse().ok()?).map(|e| e.text.clone());
    }
    if let Some(rest) = ptr.strip_prefix("file:") {
        let (path, line) = rest.rsplit_once(':')?;
        let line: usize = line.parse().ok()?;
        let p = crate::paths::resolve_inside(paths.root(), path).ok()?;
        return fs::read_to_string(p).ok()?.lines().nth(line.checked_sub(1)?).map(str::to_string);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ledger::{AppendRequest, Ledger};
    use crate::session::FrameType;
    use serde_json::Map;

    struct W {
        _d: tempfile::TempDir,
        paths: Paths,
        sessions: SessionStore,
        ledger: Ledger,
    }

    fn w() -> W {
        let d = tempfile::tempdir().unwrap();
        let paths = Paths::new(d.path().join("data"), d.path().join("cache")).unwrap();
        let ledger = Ledger::open(&paths.ledger_dir(), &paths.import_batches()).unwrap();
        fs::create_dir_all(paths.soul().join("10-宪章")).unwrap();
        fs::write(paths.soul().join("10-宪章/01-我是谁.md"), "# 我是谁\n我住在手机里，记性靠《墨》。\n传输层拆分是上个月定下的。\n").unwrap();
        W { sessions: SessionStore::new(paths.clone()), paths, ledger, _d: d }
    }

    fn say(w: &W, sid: &str, kind: FrameType, text: &str) {
        let mut m = Map::new();
        m.insert("text".into(), json!(text));
        w.sessions.append(sid, kind, m).unwrap();
    }

    fn fact(w: &mut W, text: &str) {
        let req = AppendRequest { entry_type: "fact".into(), text: text.into(), session_id: Some("11111111-1111-4111-8111-111111111111".into()), ..Default::default() };
        w.ledger.append(req).unwrap();
    }

    fn snapshot(paths: &Paths) -> Vec<(String, Vec<u8>)> {
        let root = index_root(paths);
        crate::authority::list_files(&root).unwrap().into_iter().map(|r| (r.clone(), fs::read(root.join(&r)).unwrap())).collect()
    }

    #[test]
    fn tokenize_matches_repo() {
        assert_eq!(tokenize("传输层拆分"), ["传输", "层拆", "拆分", "输层"]);
        assert_eq!(tokenize("A 我 is Token_x"), ["is", "token_x", "我"]);
    }

    /// 分几次增量建出来的索引，和最后从头全量重建的逐字节一致；跨 512 帧的分片边界也一样。
    #[test]
    fn incremental_equals_full_rebuild() {
        let mut w = w();
        let sid = w.sessions.create(Some("索引")).unwrap().id;
        for i in 0..300 {
            say(&w, &sid, FrameType::User, &format!("第 {i} 句：传输层拆分的事"));
        }
        update(&w.paths, &w.sessions).unwrap();
        for i in 300..700 {
            say(&w, &sid, if i % 2 == 0 { FrameType::User } else { FrameType::Assistant }, &format!("第 {i} 句：缓存命中率"));
        }
        fact(&mut w, "今天把传输层拆分定下来了");
        let r = update(&w.paths, &w.sessions).unwrap();
        assert!(r.shards_written >= 2, "{r:?}");
        fact(&mut w, "第二条事实");
        update(&w.paths, &w.sessions).unwrap();
        assert_eq!(update(&w.paths, &w.sessions).unwrap().shards_written, 0, "没有新东西就不写");
        let incremental = snapshot(&w.paths);
        let meta = load_meta(&w.paths);
        assert_eq!(meta.sources[&format!("session-{sid}")].shards.len(), 2, "701 帧分成两个分片");
        rebuild_all(&w.paths, &w.sessions).unwrap();
        assert_eq!(snapshot(&w.paths), incremental);
    }

    /// 任何一个分片删掉都能单独重建，逐字节一致。
    #[test]
    fn shard_delete_rebuild_identical() {
        let mut w = w();
        let sid = w.sessions.create(None).unwrap().id;
        for i in 0..20 {
            say(&w, &sid, FrameType::User, &format!("消息 {i}"));
        }
        fact(&mut w, "账本里的一条");
        update(&w.paths, &w.sessions).unwrap();
        let before = snapshot(&w.paths);
        for (rel, _) in before.iter().filter(|(r, _)| r.ends_with(".idx")) {
            fs::remove_file(index_root(&w.paths).join(rel)).unwrap();
            let r = update(&w.paths, &w.sessions).unwrap();
            assert!(!r.recovered.is_empty(), "{rel}");
            assert_eq!(snapshot(&w.paths), before, "{rel} 重建后不一致");
        }
        // 走 authority 的重建器（逐个衍生物删掉重建）
        for (rel, _) in &before {
            let full = format!("hub/index/{rel}");
            fs::remove_file(w.paths.root().join(&full)).unwrap();
            rebuild_path(&w.paths, &full).unwrap();
            assert_eq!(snapshot(&w.paths), before, "{full}");
        }
    }

    /// 帧里的图片从不进索引；正文里的长 base64 串剔掉。
    #[test]
    fn base64_frames_not_indexed() {
        let w = w();
        let sid = w.sessions.create(None).unwrap().id;
        let b64 = "QUJD".repeat(300);
        let mut m = Map::new();
        m.insert("text".into(), json!("看这张图"));
        m.insert("images".into(), json!([{"mediaType": "image/png", "data": b64}]));
        w.sessions.append(&sid, FrameType::User, m).unwrap();
        let mut r = Map::new();
        r.insert("callId".into(), json!("c"));
        r.insert("content".into(), json!(format!("文件内容：{b64} 结束")));
        w.sessions.append(&sid, FrameType::ToolResult, r).unwrap();
        update(&w.paths, &w.sessions).unwrap();
        let all: String = snapshot(&w.paths).into_iter().map(|(_, b)| String::from_utf8(b).unwrap()).collect();
        assert!(!all.contains("QUJDQUJD"), "base64 进了索引");
        assert!(all.contains("看这张图") && all.contains("文件内容"));
    }

    /// 每个命中都带门牌，而且都能回取到原文。
    #[test]
    fn search_returns_ptrs_resolvable() {
        let mut w = w();
        let sid = w.sessions.create(None).unwrap().id;
        say(&w, &sid, FrameType::User, "传输层拆分这件事还没定");
        say(&w, &sid, FrameType::Assistant, "好，先记下传输层的方案");
        say(&w, &sid, FrameType::User, "说点别的：今天下雨");
        fact(&mut w, "决定：传输层拆分按两步走");
        update(&w.paths, &w.sessions).unwrap();
        let hits = search(&w.paths, "传输层那件事", 10).unwrap();
        assert!(hits.len() >= 3, "{hits:?}");
        let sources: std::collections::BTreeSet<&str> = hits.iter().map(|h| h.source.as_str()).collect();
        assert!(sources.contains("ledger") && sources.contains("soul-docs") && sources.iter().any(|s| s.starts_with("session-")), "{sources:?}");
        for h in &hits {
            let back = resolve(&w.paths, &w.sessions, &w.ledger, &h.ptr).unwrap_or_else(|| panic!("{} 回取不到", h.ptr));
            assert!(back.contains("传输") || back.contains("拆分"), "{}：{back}", h.ptr);
        }
        assert!(search(&w.paths, "今天下雨", 5).unwrap()[0].score == 1.0, "整串命中记 1 分");
    }

    /// 两阶段回执：在每一步被杀，重启后都恢复到和没被杀一样的结果（§6.1）。
    #[cfg(feature = "failpoints")]
    #[test]
    fn kill_during_update_recovers() {
        use crate::fsx::failpoint;
        for step in ["ngram.after_pending", "ngram.after_shard", "ngram.after_meta"] {
            let mut w = w();
            let sid = w.sessions.create(None).unwrap().id;
            for i in 0..10 {
                say(&w, &sid, FrameType::User, &format!("第 {i} 句"));
            }
            update(&w.paths, &w.sessions).unwrap();
            for i in 10..30 {
                say(&w, &sid, FrameType::User, &format!("又一句 {i}"));
            }
            fact(&mut w, "被杀前的一条");
            failpoint::arm(step);
            let err = update(&w.paths, &w.sessions).unwrap_err();
            failpoint::disarm();
            assert!(failpoint::is_simulated_crash(&err), "{step}: {err}");
            // 「重启」：再更新一次
            let r = update(&w.paths, &w.sessions).unwrap();
            assert!(!r.recovered.is_empty(), "{step}: 应该有恢复记录");
            let recovered = snapshot(&w.paths);
            rebuild_all(&w.paths, &w.sessions).unwrap();
            assert_eq!(snapshot(&w.paths), recovered, "{step}: 恢复后与全量重建不一致");
            let receipts = fs::read_to_string(receipts_path(&w.paths)).unwrap();
            assert!(receipts.contains("\"recovered\":true"), "{step}");
        }
    }
}
