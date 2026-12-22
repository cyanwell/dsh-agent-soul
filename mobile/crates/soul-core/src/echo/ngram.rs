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
//!
//! - 写入（增量更新、全量重建、删会话时摘索引）按数据根串行：心跳 S2、回合结束、删除会话可能同时来。
//!   检索不拿锁：分片和 meta.json 都是原子替换，读到的总是某个完整版本。
//! - 会话删掉（活动区和归档区都没有）以后，它的来源在下一次更新时摘掉、分片目录删掉；删除会话时也会立即摘
//!   （[`forget_session`]）。检索时再按会话是否还在过滤一遍，两者之间的空档也搜不到已删的会话。

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};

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
    /// 摘掉的已删会话来源和残留分片目录。
    pub pruned: Vec<String>,
}

/// 每个数据根一把写锁（增量更新、全量重建、摘索引互斥）。
static WRITE_LOCKS: LazyLock<Mutex<BTreeMap<PathBuf, Arc<Mutex<()>>>>> = LazyLock::new(|| Mutex::new(BTreeMap::new()));

fn write_lock(paths: &Paths) -> Arc<Mutex<()>> {
    WRITE_LOCKS.lock().unwrap_or_else(|p| p.into_inner()).entry(index_root(paths)).or_default().clone()
}

fn hold(lock: &Mutex<()>) -> MutexGuard<'_, ()> {
    lock.lock().unwrap_or_else(|p| p.into_inner())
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

/// 会话还在不在（活动区或归档区）。
fn session_alive(paths: &Paths, sid: &str) -> bool {
    SessionStore::new(paths.clone()).exists(sid) || SessionStore::archive(paths.clone()).exists(sid)
}

/// 摘掉已删会话的来源（先改 meta 这个提交点，再删分片目录），再删掉 meta 没登记的残留分片目录
/// （删除或提交做到一半被杀留下的；没提交的分片会照游标重放，删了也不丢东西）。
fn prune_gone(paths: &Paths, meta: &mut Meta, report: &mut UpdateReport) -> io::Result<()> {
    let gone: Vec<String> =
        meta.sources.keys().filter(|k| k.strip_prefix("session-").is_some_and(|sid| !session_alive(paths, sid))).cloned().collect();
    if !gone.is_empty() {
        for k in &gone {
            meta.sources.remove(k);
        }
        save_meta(paths, meta)?;
    }
    let ngram_dir = index_root(paths).join("ngram");
    if let Ok(rd) = fs::read_dir(&ngram_dir) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if e.path().is_dir() && !meta.sources.contains_key(&name) {
                fs::remove_dir_all(e.path())?;
                report.pruned.push(name);
            }
        }
    }
    Ok(())
}

/// 删除会话后立即摘掉它的索引（不等下一次更新）。没有这个来源也算成功；返回是否摘掉了东西。
pub fn forget_session(paths: &Paths, sid: &str) -> io::Result<bool> {
    if !crate::session::frame::is_session_id(sid) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("会话 id 不合法：{sid}")));
    }
    let lock = write_lock(paths);
    let _g = hold(&lock);
    let key = format!("session-{sid}");
    let mut meta = load_meta(paths);
    let had = meta.sources.remove(&key).is_some();
    if had {
        save_meta(paths, &meta)?;
    }
    let dir = index_root(paths).join("ngram").join(&key);
    let had_dir = dir.exists();
    if had_dir {
        fs::remove_dir_all(&dir)?;
    }
    Ok(had || had_dir)
}

/// 增量更新全部来源（心跳 S2、回合结束）。幂等：没有新东西就什么都不写。
pub fn update(paths: &Paths, sessions: &SessionStore) -> io::Result<UpdateReport> {
    let lock = write_lock(paths);
    let _g = hold(&lock);
    update_locked(paths, sessions)
}

fn update_locked(paths: &Paths, sessions: &SessionStore) -> io::Result<UpdateReport> {
    let mut report = UpdateReport::default();
    let mut meta = load_meta(paths);
    settle_receipts(paths, &meta, &mut report)?;
    prune_gone(paths, &mut meta, &mut report)?;
    verify_shards(paths, sessions, &meta, &mut report)?;
    let mut sids: Vec<String> = sessions.list()?.into_iter().map(|m| m.id).collect();
    sids.sort();
    loop {
        let mut wrote = false;
        for sid in &sids {
            wrote |= step_session(paths, sessions, sid, &mut meta, &mut report)?;
        }
        wrote |= step_shared(paths, &mut meta, &mut report)?;
        if !wrote {
            break;
        }
    }
    if !index_root(paths).join(META_FILE).exists() {
        save_meta(paths, &meta)?;
    }
    Ok(report)
}

/// 一个会话来源往前推一个分片；有写就返回 true。
fn step_session(paths: &Paths, sessions: &SessionStore, sid: &str, meta: &mut Meta, report: &mut UpdateReport) -> io::Result<bool> {
    let key = format!("session-{sid}");
    let cur = meta.sources.get(&key).cloned().unwrap_or_default();
    let Some(w) = plan_session(paths, sessions, sid, &cur)? else { return Ok(false) };
    report.units_added += w.shard.units.saturating_sub(cur.shards.iter().find(|s| s.name == w.shard.name).map(|s| s.units).unwrap_or(0));
    commit(paths, meta, w)?;
    report.shards_written += 1;
    Ok(true)
}

/// 账本和书房两个来源各往前推一步；有写就返回 true。
fn step_shared(paths: &Paths, meta: &mut Meta, report: &mut UpdateReport) -> io::Result<bool> {
    let mut wrote = false;
    let cur = meta.sources.get(LEDGER_SOURCE).cloned().unwrap_or_default();
    if let Some(w) = plan_ledger(paths, &cur)? {
        commit(paths, meta, w)?;
        report.shards_written += 1;
        wrote = true;
    }
    let cur = meta.sources.get(DOCS_SOURCE).cloned().unwrap_or_default();
    if let Some(w) = plan_docs(paths, &cur) {
        commit(paths, meta, w)?;
        report.shards_written += 1;
        wrote = true;
    }
    Ok(wrote)
}

/// 回合结束时的增量（R-18）：只补这一个会话，加上账本和书房，刚说过的话下一轮就在索引里，
/// 不用等心跳。已删来源的清理和分片核对仍留给心跳 S2 的 [`update`]。
/// 和 [`update`] 共用同一把写锁；幂等，没有新东西就什么都不写。会话已经不在活动区（删了或归档了）就只补账本和书房。
pub fn update_session(paths: &Paths, sessions: &SessionStore, sid: &str) -> io::Result<UpdateReport> {
    let lock = write_lock(paths);
    let _g = hold(&lock);
    let mut report = UpdateReport::default();
    let mut meta = load_meta(paths);
    settle_receipts(paths, &meta, &mut report)?;
    let live = crate::session::frame::is_session_id(sid) && sessions.exists(sid);
    loop {
        let mut wrote = false;
        if live {
            wrote |= step_session(paths, sessions, sid, &mut meta, &mut report)?;
        }
        wrote |= step_shared(paths, &mut meta, &mut report)?;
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
    let lock = write_lock(paths);
    let _g = hold(&lock);
    let root = index_root(paths);
    if root.exists() {
        fs::remove_dir_all(&root)?;
    }
    update_locked(paths, sessions)
}

/// `authority::REBUILDERS` 用：重建 `hub/index/` 下的一个衍生文件。
pub fn rebuild_path(paths: &Paths, rel: &str) -> io::Result<()> {
    let sessions = SessionStore::new(paths.clone());
    if rel == "hub/index/meta.json" {
        rebuild_all(paths, &sessions).map(|_| ())
    } else {
        let lock = write_lock(paths);
        let _g = hold(&lock);
        let mut meta = load_meta(paths);
        let mut r = UpdateReport::default();
        prune_gone(paths, &mut meta, &mut r)?;
        verify_shards(paths, &sessions, &meta, &mut r)
    }
}

/// 检索面：会话帧、账本、书房。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Surface {
    Sessions,
    Ledger,
    Docs,
}

impl Surface {
    /// 来源名属于哪个面（`session-<sid>` / `ledger` / `soul-docs`）。
    pub fn of_source(source: &str) -> Option<Self> {
        if source.starts_with("session-") {
            Some(Self::Sessions)
        } else if source == LEDGER_SOURCE {
            Some(Self::Ledger)
        } else if source == DOCS_SOURCE {
            Some(Self::Docs)
        } else {
            None
        }
    }
}

/// 多个词怎么算命中。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SearchMode {
    /// 仓库原口径：整串命中记 1 分，否则按命中词的比例，低于 0.34 不要。
    #[default]
    Any,
    /// 整串命中，或者每个词都命中（只沾边的不要）。
    All,
}

/// [`search_opts`] 的选项。默认值等于 [`search`]：全部来源、Any、不扫尾帧。
#[derive(Debug, Clone, Default)]
pub struct SearchOpts<'a> {
    pub mode: SearchMode,
    /// 只搜这些面；空表示全部。给了 `session` 时只搜那一个会话。
    pub surfaces: &'a [Surface],
    pub session: Option<&'a str>,
    /// 只要这些帧类型或账本类型（单元的 `k`，如 `user`、`assistant`、`fact`）；`None` 表示全部。
    pub kinds: Option<&'a [&'a str]>,
    /// 毫秒时间戳，闭区间。没有时间的单元（书房）不受时间过滤。
    pub since_ms: Option<u64>,
    pub until_ms: Option<u64>,
    /// 最多返回几条（至少 1）。
    pub limit: usize,
    /// 也扫每个活动会话游标之后、还没进索引的帧，以及账本游标之后的行（只读，不写索引）。
    /// 刚说过的话、刚写的账本也能搜到。
    pub fresh: bool,
    /// 「现在」（毫秒），解析「昨天」「上周」这类时间用；`None` 取当前时刻（测试里固定它）。
    pub now_ms: Option<i64>,
    /// 也要注入面（系统注入块、续接、继续执行、自主唤醒这类文字，K-08）。默认不要。
    pub include_injected: bool,
    /// 也要二手转录（跨会话群聊 / 私聊合帧转录，K-08，同电脑端 `includeTranscripts`）。默认不要。
    pub include_transcripts: bool,
}

/// 按三面分类决定要不要这条命中（K-08）。只对打分命中的单元现算，不拖慢整表扫描。
fn class_wanted(text: &str, opts: &SearchOpts) -> bool {
    use super::content_class::{TextClass, classify};
    match classify(text) {
        TextClass::Dialogue => true,
        TextClass::Injection => opts.include_injected,
        TextClass::Secondhand => opts.include_transcripts,
    }
}

/// `fresh` 时每个会话、以及账本，最多扫多少条游标之后的帧 / 行（取最新的）。
pub const FRESH_TAIL_MAX: usize = 2000;

fn score_unit(u: &Unit, needle: &str, terms: &[String], mode: SearchMode) -> Option<f64> {
    if u.x.to_lowercase().contains(needle) {
        return Some(1.0);
    }
    let hit = terms.iter().filter(|t| u.g.binary_search(t).is_ok()).count();
    let score = hit as f64 / terms.len() as f64;
    match mode {
        SearchMode::Any => (score >= MIN_SCORE).then_some(score),
        SearchMode::All => (hit == terms.len()).then_some(score),
    }
}

/// 符号这一路的分（K-16）：`Any` 要过同一条最低分线；`All` 要每个强符号都中（原样或词根）。
fn symbol_score(low: &str, syms: &super::symbols::Symbols, mode: SearchMode) -> Option<f64> {
    let (cov, _) = super::symbols::strong_coverage(low, syms)?;
    match mode {
        SearchMode::Any => (cov >= MIN_SCORE).then_some(cov),
        SearchMode::All => super::symbols::all_strong_hit(low, syms).then_some(cov),
    }
}

fn unit_wanted(u: &Unit, opts: &SearchOpts) -> bool {
    if opts.kinds.is_some_and(|ks| !ks.contains(&u.k.as_str())) {
        return false;
    }
    if u.t > 0 && (opts.since_ms.is_some_and(|s| u.t < s) || opts.until_ms.is_some_and(|e| u.t > e)) {
        return false;
    }
    true
}

/// 检索：合并全部分片的结果（仓库口径，见模块文档）。已删会话的来源一律跳过。
pub fn search(paths: &Paths, query: &str, limit: usize) -> io::Result<Vec<Hit>> {
    search_opts(paths, query, &SearchOpts { limit, ..Default::default() })
}

/// 带选项的检索：按面、会话、类型、时间过滤，Any / All 两种模式，可选扫没进索引的尾帧。
/// 排序同 [`search`]：分数降序、时间升序、门牌升序。
pub fn search_opts(paths: &Paths, query: &str, opts: &SearchOpts) -> io::Result<Vec<Hit>> {
    // 时间意图（电脑端 v4.2 echo-temporal，K-12）：时间片段不参与词面打分，命中落在时间窗里的有界加分
    let now = opts.now_ms.unwrap_or_else(|| crate::session::frame::now_ms() as i64);
    let spec = super::temporal::extract(query, now, super::temporal::local_offset_ms());
    // 词面分取两种算法里高的：原文（「今天下雨」本身就是正文时照样整串命中），和去掉时间片段以后的
    let terms = tokenize(query);
    if terms.is_empty() {
        return Ok(vec![]);
    }
    let needle = query.to_lowercase();
    let stripped = (spec.has_temporal && !spec.phrases.is_empty()).then(|| super::temporal::strip_phrases(query, &spec)).filter(|s| s != query);
    let alt = stripped.map(|s| (s.to_lowercase(), tokenize(&s))).filter(|(_, t)| !t.is_empty());
    // 精确符号（K-16）：查询里有错误码、标识符、版本号这类符号时多一路「符号覆盖」，跨命名规范等价；没有符号的查询不受影响
    let syms = super::symbols::extract(query);
    let score_of = |u: &Unit, mode: SearchMode| -> Option<f64> {
        let a = score_unit(u, &needle, &terms, mode);
        let b = alt.as_ref().and_then(|(n, t)| score_unit(u, n, t, mode));
        let lex = match (a, b) {
            (Some(x), Some(y)) => Some(x.max(y)),
            (x, y) => x.or(y),
        };
        if syms.is_empty() {
            return lex;
        }
        let low = u.x.to_lowercase();
        let sym = symbol_score(&low, &syms, mode);
        let base = match (lex, sym) {
            (Some(x), Some(y)) => Some(x.max(y)),
            (x, y) => x.or(y),
        };
        base.map(|s| s + super::symbols::weak_bonus(&low, &syms))
    };
    let meta = load_meta(paths);
    // 可逆自净（K-15）隔离了的门牌，检索的所有路径都跳过
    let quarantined = super::hygiene::active_set(paths);
    let class_wanted = |u: &Unit, opts: &SearchOpts| class_wanted(&u.x, opts) && !quarantined.contains(&u.p);
    let only_source = opts.session.map(|s| format!("session-{s}"));
    let surface_on = |s: Surface| only_source.is_none() && (opts.surfaces.is_empty() || opts.surfaces.contains(&s));
    let mut alive: BTreeMap<String, bool> = BTreeMap::new();
    let mut hits = Vec::new();
    for (source, sm) in &meta.sources {
        let wanted = match &only_source {
            Some(o) => source == o,
            None => Surface::of_source(source).is_some_and(surface_on),
        };
        if !wanted {
            continue;
        }
        if let Some(sid) = source.strip_prefix("session-")
            && !*alive.entry(sid.to_string()).or_insert_with(|| session_alive(paths, sid))
        {
            continue;
        }
        for s in &sm.shards {
            for u in read_units(&shard_path(paths, source, &s.name)).unwrap_or_default() {
                if !unit_wanted(&u, opts) {
                    continue;
                }
                if let Some(score) = score_of(&u, opts.mode).filter(|_| class_wanted(&u, opts)) {
                    hits.push(Hit { ptr: u.p, t: u.t, kind: u.k, text: u.x, score, source: source.clone() });
                }
            }
        }
    }
    if opts.fresh && (only_source.is_some() || surface_on(Surface::Sessions)) {
        // 检索是纯读路径：会话索引和帧对不上（上次写到一半被杀）时只在内存里重建，不写 index.jsonl。
        // 否则整体只读的引擎检索一次就会落盘（FFI 17 W1 报的问题）；可写时的自愈留给会话自己的读写路径
        let sessions = SessionStore::new(paths.clone());
        sessions.set_read_only(true);
        let sids: Vec<String> = match opts.session {
            Some(s) => vec![s.to_string()],
            None => sessions.list()?.into_iter().map(|m| m.id).collect(),
        };
        for sid in sids {
            // 归档区的会话不会再长新帧，索引里已经齐了
            if !sessions.exists(&sid) {
                continue;
            }
            let source = format!("session-{sid}");
            let cursor = meta.sources.get(&source).map(|m| m.cursor).unwrap_or(0);
            let idx = sessions.index(&sid)?;
            let tail: Vec<&crate::session::IndexLine> = idx.iter().filter(|l| l.seq >= cursor).collect();
            for l in &tail[tail.len().saturating_sub(FRESH_TAIL_MAX)..] {
                let Ok(f) = sessions.read_lite_at(&sid, l) else { continue };
                let Some(u) = session_unit(&sid, &f) else { continue };
                if !unit_wanted(&u, opts) {
                    continue;
                }
                if let Some(score) = score_of(&u, opts.mode).filter(|_| class_wanted(&u, opts)) {
                    hits.push(Hit { ptr: u.p, t: u.t, kind: u.k, text: u.x, score, source: source.clone() });
                }
            }
        }
    }
    // 账本游标之后、还没进索引的行（刚写的账本也能搜到）：从最新的段往回读，读到游标所在的段为止
    if opts.fresh && surface_on(Surface::Ledger) {
        let cursor = meta.sources.get(LEDGER_SOURCE).map(|m| m.cursor).unwrap_or(0);
        let mut tail: Vec<Unit> = Vec::new();
        for seg in ledger_segments(paths)?.iter().rev() {
            let rows = ledger_segment_units(seg)?;
            let reached = rows.iter().any(|(r, _)| *r < cursor);
            tail.extend(rows.into_iter().rev().filter(|(r, _)| *r >= cursor).filter_map(|(_, u)| u));
            if reached || tail.len() >= FRESH_TAIL_MAX {
                break;
            }
        }
        tail.truncate(FRESH_TAIL_MAX);
        for u in tail {
            if !unit_wanted(&u, opts) {
                continue;
            }
            if let Some(score) = score_of(&u, opts.mode).filter(|_| class_wanted(&u, opts)) {
                hits.push(Hit { ptr: u.p, t: u.t, kind: u.k, text: u.x, score, source: LEDGER_SOURCE.into() });
            }
        }
    }
    // 工具符号回溯（K-18，同电脑端 lookupToolSymbolFollowupDialogue）：查询有强符号、对话命中却不到 2 条时，
    // 从提到这个符号的工具结果往后看同会话 12 帧，把那段真实对话补进来（最多 6 条）
    if !syms.strong.is_empty() && (only_source.is_some() || surface_on(Surface::Sessions)) {
        let dialogue = hits.iter().filter(|h| h.kind == "user" || h.kind == "assistant").count();
        if dialogue < 2 {
            let extra = tool_symbol_followups(paths, &hits, &syms, opts);
            hits.extend(extra);
        }
    }
    if spec.has_temporal {
        for h in &mut hits {
            h.score += super::temporal::boost(h.t as i64, &spec);
        }
    }
    hits.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal).then(a.t.cmp(&b.t)).then(a.ptr.cmp(&b.ptr)));
    // 会话多样性配额（K-17 的一半，同电脑端 applySessionDiversityQuota）：只搜一个会话时不用
    if only_source.is_none() {
        hits = session_diversity_quota(hits, query, opts.limit.max(1));
    }
    hits.truncate(opts.limit.max(1));
    Ok(hits)
}

/// 工具符号回溯往后看几帧、最多补几条（同电脑端 windowFrames = 12、limit = 6）。
pub const TOOL_FOLLOWUP_WINDOW: u64 = 12;
pub const TOOL_FOLLOWUP_LIMIT: usize = 6;
/// 每个工具结果最多补几条（同电脑端 `LIMIT 6`），最多看几个工具结果（同电脑端 `LIMIT 16`）。
const TOOL_FOLLOWUP_PER_TOOL: usize = 6;
const TOOL_FOLLOWUP_TOOLS: usize = 16;

/// 补回来的对话分数：比引出它的工具结果略低（它是间接证据）。
const TOOL_FOLLOWUP_DISCOUNT: f64 = 0.85;

fn seq_of_ptr(ptr: &str) -> Option<u64> {
    ptr.rsplit_once("#seq=").and_then(|(_, n)| n.parse().ok())
}

/// 从提到强符号的工具结果（新的在前）往后找同会话的真实对话（user / assistant，非注入面），按检索选项过滤。
fn tool_symbol_followups(paths: &Paths, hits: &[Hit], syms: &super::symbols::Symbols, opts: &SearchOpts) -> Vec<Hit> {
    let mut tools: Vec<&Hit> = hits
        .iter()
        .filter(|h| h.kind == "tool_result" && h.source.starts_with("session-"))
        .filter(|h| {
            let low = h.text.to_lowercase();
            syms.strong.iter().any(|s| super::symbols::symbol_hit(&low, s) > 0.0)
        })
        .collect();
    tools.sort_by_key(|h| std::cmp::Reverse(seq_of_ptr(&h.ptr).unwrap_or(0)));
    tools.truncate(TOOL_FOLLOWUP_TOOLS);
    if tools.is_empty() {
        return Vec::new();
    }
    let sessions = SessionStore::new(paths.clone());
    sessions.set_read_only(true);
    let mut seen: std::collections::HashSet<String> = hits.iter().map(|h| h.ptr.clone()).collect();
    let mut out = Vec::new();
    for tool in tools {
        let (Some(sid), Some(seq)) = (tool.source.strip_prefix("session-"), seq_of_ptr(&tool.ptr)) else { continue };
        let Ok(idx) = sessions.index(sid) else { continue };
        let mut taken = 0;
        for l in idx.iter().filter(|l| l.seq > seq && l.seq <= seq + TOOL_FOLLOWUP_WINDOW && (l.kind == "user" || l.kind == "assistant")) {
            if taken >= TOOL_FOLLOWUP_PER_TOOL || out.len() >= TOOL_FOLLOWUP_LIMIT {
                break;
            }
            let Ok(f) = sessions.read_lite_at(sid, l) else { continue };
            let Some(u) = session_unit(sid, &f) else { continue };
            if !unit_wanted(&u, opts) || super::content_class::classify(&u.x) != super::content_class::TextClass::Dialogue || !seen.insert(u.p.clone()) {
                continue;
            }
            out.push(Hit { ptr: u.p, t: u.t, kind: u.k, text: u.x, score: tool.score * TOOL_FOLLOWUP_DISCOUNT, source: tool.source.clone() });
            taken += 1;
        }
        if out.len() >= TOOL_FOLLOWUP_LIMIT {
            break;
        }
    }
    out
}

static MULTI_SESSION_AGG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?-u:\b)(?:both|all|how many|total|across|every|list|combine|between|first and last|which sessions|in each session|across sessions)(?-u:\b)|跨会话|所有会话|每次|分别|都提到|总共|列出")
        .expect("合法正则")
});

/// 会话多样性配额（K-17，同电脑端 `applySessionDiversityQuota`）：查询带聚合意图（「都提到」「分别」「列出」「跨会话」…），
/// 或者前面的命中六成以上挤在同一个来源（同一个会话、账本或书房）时，每个来源最多 ⌈limit / 3⌉ 条先排，超出的挪到后面。
/// 不删结果，只换先后；不满足条件时原样返回。
pub fn session_diversity_quota(hits: Vec<Hit>, query: &str, limit: usize) -> Vec<Hit> {
    if hits.is_empty() {
        return hits;
    }
    let window = limit.saturating_mul(2).max(6).min(hits.len());
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for h in &hits[..window] {
        *counts.entry(h.source.as_str()).or_default() += 1;
    }
    let concentrated = counts.values().copied().max().unwrap_or(0) as f64 / window.max(1) as f64 >= 0.6;
    if !MULTI_SESSION_AGG.is_match(query) && !concentrated {
        return hits;
    }
    let cap = limit.div_ceil(3).max(1);
    let mut taken: BTreeMap<String, usize> = BTreeMap::new();
    let (mut selected, mut deferred) = (Vec::new(), Vec::new());
    for h in hits {
        let n = taken.entry(h.source.clone()).or_default();
        if *n < cap {
            *n += 1;
            selected.push(h);
        } else {
            deferred.push(h);
        }
    }
    selected.extend(deferred);
    selected
}

/// 对一组按名次排好的命中下 CRAG 裁决（K-13，见 [`super::crag`]）。只看前 3 条；`now_ms` 要和检索时的一致（判时间加分）。
pub fn gate(query: &str, hits: &[Hit], now_ms: Option<i64>) -> super::crag::Gate {
    let now = now_ms.unwrap_or_else(|| crate::session::frame::now_ms() as i64);
    let spec = super::temporal::extract(query, now, super::temporal::local_offset_ms());
    let cands: Vec<super::crag::Candidate> = hits
        .iter()
        .take(3)
        .map(|h| super::crag::Candidate {
            text: &h.text,
            score: h.score,
            ledger: h.source == LEDGER_SOURCE,
            temporal: spec.has_temporal && super::temporal::boost(h.t as i64, &spec) > 0.0,
        })
        .collect();
    super::crag::evaluate(query, &cands)
}

/// 索引里的全部单元（来源名，单元），顺序固定：来源名升序、分片顺序、分片内顺序。已删会话的来源跳过。
/// 给可逆自净（K-15）扫描用：只读，不碰帧文件。
pub fn all_units(paths: &Paths) -> Vec<(String, Unit)> {
    let meta = load_meta(paths);
    let mut out = Vec::new();
    for (source, sm) in &meta.sources {
        if let Some(sid) = source.strip_prefix("session-")
            && !session_alive(paths, sid)
        {
            continue;
        }
        for s in &sm.shards {
            for u in read_units(&shard_path(paths, source, &s.name)).unwrap_or_default() {
                out.push((source.clone(), u));
            }
        }
    }
    out
}

/// 一条命中的白盒归因（FFI 19 §1.19 B，电脑端 v4.2.0 的「白盒归因」抽屉）。手机只有 n-gram 词面加时间加分两路，
/// 照实给，不造向量、精排的数。最终分 = `lexical + temporal_boost`。
#[derive(Debug, Clone, PartialEq)]
pub struct HitExplain {
    /// 整串命中（词面分记 1）。
    pub phrase: bool,
    /// 命中的检索单元（内核切的词），按查询里的顺序。
    pub matched_terms: Vec<String>,
    pub total_terms: u32,
    /// 词面分（含 K-16 符号那一路和端口号的小加分，和检索时同一个算法）。
    pub lexical: f64,
    pub temporal_boost: f64,
    /// `in_window` / `outside_window` / `no_time`；查询没有时间意图时为 None。
    pub temporal_reason: Option<&'static str>,
    /// 命中的精确符号（K-16，词根命中的后面带 `~`）；查询里没有符号时为空。
    pub symbols: Vec<String>,
    /// 词面分是符号那一路给的（比按词命中高）。
    pub by_symbol: bool,
}

/// 给一组命中算归因（在 [`search_opts`] 之后调；`now_ms` 要和检索时的一致）。按词面的两种算法（原文、去掉时间片段）取高的那种。
pub fn explain_hits(query: &str, hits: &[Hit], now_ms: Option<i64>) -> Vec<HitExplain> {
    let now = now_ms.unwrap_or_else(|| crate::session::frame::now_ms() as i64);
    let spec = super::temporal::extract(query, now, super::temporal::local_offset_ms());
    let syms = super::symbols::extract(query);
    let mut variants = vec![query.to_string()];
    if spec.has_temporal && !spec.phrases.is_empty() {
        let s = super::temporal::strip_phrases(query, &spec);
        if s != query {
            variants.push(s);
        }
    }
    hits.iter()
        .map(|h| {
            let text = h.text.to_lowercase();
            let grams: std::collections::HashSet<String> = tokenize(&h.text).into_iter().collect();
            let mut best: Option<(f64, bool, Vec<String>, u32)> = None;
            for v in &variants {
                let terms = tokenize(v);
                if terms.is_empty() {
                    continue;
                }
                let phrase = text.contains(&v.to_lowercase());
                let matched: Vec<String> = terms.iter().filter(|t| grams.contains(*t)).cloned().collect();
                let lex = if phrase { 1.0 } else { matched.len() as f64 / terms.len() as f64 };
                if best.as_ref().is_none_or(|b| lex > b.0) {
                    best = Some((lex, phrase, matched, terms.len() as u32));
                }
            }
            let (mut lexical, phrase, matched_terms, total_terms) = best.unwrap_or((0.0, false, Vec::new(), 0));
            // 符号那一路（K-16）：和检索同一个算法（Any 口径）
            let mut symbols = Vec::new();
            let mut by_symbol = false;
            if !syms.is_empty() {
                if let Some((cov, matched)) = super::symbols::strong_coverage(&text, &syms) {
                    symbols = matched;
                    if cov >= MIN_SCORE && cov > lexical {
                        lexical = cov;
                        by_symbol = true;
                    }
                }
                lexical += super::symbols::weak_bonus(&text, &syms);
            }
            let boost = if spec.has_temporal { super::temporal::boost(h.t as i64, &spec) } else { 0.0 };
            let temporal_reason = spec.has_temporal.then_some(if h.t == 0 {
                "no_time"
            } else if boost > 0.0 {
                "in_window"
            } else {
                "outside_window"
            });
            HitExplain { phrase, matched_terms, total_terms, lexical, temporal_boost: boost, temporal_reason, symbols, by_symbol }
        })
        .collect()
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

    fn say(w: &W, sid: &str, kind: FrameType, text: &str) -> u64 {
        let mut m = Map::new();
        m.insert("text".into(), json!(text));
        w.sessions.append(sid, kind, m).unwrap().seq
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
        assert!(search(&w.paths, "说点别的", 5).unwrap()[0].score == 1.0, "整串命中记 1 分");
        // 带时间字眼的整串命中：词面照样是整串的 1 分，再加上落在「今天」窗口里的 0.12
        assert!((search(&w.paths, "今天下雨", 5).unwrap()[0].score - 1.12).abs() < 1e-9, "整串命中 + 时间窗加分");
    }

    /// 删除会话以后，它的正文在索引里一个字都不留：检索搜不到，来源从 meta 摘掉，分片目录删掉。
    /// 没经 delete_session 就没了的会话（删到一半被杀），检索也会跳过，下一次更新时摘掉；没登记的残留分片目录也删掉。
    #[test]
    fn deleted_sessions_leave_nothing_in_the_index() {
        let w = w();
        let keep = w.sessions.create(None).unwrap().id;
        let gone = w.sessions.create(None).unwrap().id;
        say(&w, &keep, FrameType::User, "留下来的话：向日葵");
        say(&w, &gone, FrameType::User, "要删掉的秘密：紫罗兰");
        update(&w.paths, &w.sessions).unwrap();
        assert_eq!(search(&w.paths, "紫罗兰", 5).unwrap().len(), 1);

        crate::session::store::delete_session(&w.sessions, &gone).unwrap();
        assert!(search(&w.paths, "紫罗兰", 5).unwrap().is_empty(), "删掉的会话还能搜到");
        assert!(!load_meta(&w.paths).sources.contains_key(&format!("session-{gone}")));
        assert!(!index_root(&w.paths).join("ngram").join(format!("session-{gone}")).exists());
        assert_eq!(search(&w.paths, "向日葵", 5).unwrap().len(), 1, "别的会话不受影响");
        let files = crate::authority::list_files(&index_root(&w.paths)).unwrap();
        for f in &files {
            let text = fs::read_to_string(index_root(&w.paths).join(f)).unwrap_or_default();
            assert!(!text.contains("紫罗兰"), "{f} 里还有删掉的正文");
        }

        // 绕过 delete_session 直接没了的会话：检索先过滤掉，更新时再摘
        let crash = w.sessions.create(None).unwrap().id;
        say(&w, &crash, FrameType::User, "断电那次的话：郁金香");
        update(&w.paths, &w.sessions).unwrap();
        fs::remove_dir_all(w.sessions.dir(&crash).unwrap()).unwrap();
        assert!(search(&w.paths, "郁金香", 5).unwrap().is_empty());
        let stray = index_root(&w.paths).join("ngram").join("session-s_00000000000000ab");
        fs::create_dir_all(&stray).unwrap();
        fs::write(stray.join("000000.idx"), "残留").unwrap();
        let r = update(&w.paths, &w.sessions).unwrap();
        assert!(!load_meta(&w.paths).sources.contains_key(&format!("session-{crash}")));
        assert!(r.pruned.contains(&format!("session-{crash}")) && r.pruned.iter().any(|p| p == "session-s_00000000000000ab"), "{r:?}");
        assert!(!stray.exists());
        // 摘过以后和全量重建一致
        let after = snapshot(&w.paths);
        rebuild_all(&w.paths, &w.sessions).unwrap();
        assert_eq!(snapshot(&w.paths), after);
        assert!(forget_session(&w.paths, "../x").is_err(), "会话 id 要校验");
    }

    /// 检索是纯读路径：会话索引坏了或丢了，fresh 扫尾帧照样搜得到，但不在盘上重建 index.jsonl（整体只读时不能落盘）。
    #[test]
    fn fresh_search_never_writes_session_index() {
        let w = w();
        let sid = w.sessions.create(None).unwrap().id;
        say(&w, &sid, FrameType::User, "没进索引的话：山茶花");
        let idx = w.sessions.dir(&sid).unwrap().join(crate::session::store::INDEX_FILE);
        fs::remove_file(&idx).unwrap();
        let hits = search_opts(&w.paths, "山茶花", &SearchOpts { limit: 5, fresh: true, ..Default::default() }).unwrap();
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert!(!idx.exists(), "检索不该在盘上重建会话索引");
    }

    /// K-18 工具符号回溯：查一个只在工具输出里出现过的错误码时，把那次工具结果之后 12 帧内的真实对话补进来（分数略低于工具结果）；
    /// 超过 12 帧的不算；对话命中已经够 2 条时不补。
    #[test]
    fn tool_symbol_followup_brings_the_discussion() {
        let w = w();
        let sid = w.sessions.create(None).unwrap().id;
        say(&w, &sid, FrameType::User, "帮我看看为什么构建失败");
        let mut tr = Map::new();
        tr.insert("callId".into(), json!("c1"));
        tr.insert("content".into(), json!("error: ERR_QUOTA_EXCEEDED while uploading"));
        w.sessions.append(&sid, FrameType::ToolResult, tr).unwrap();
        let near = say(&w, &sid, FrameType::User, "原来是额度用完了，明天再试");
        say(&w, &sid, FrameType::Assistant, "好的，明天早上我提醒你");
        for i in 0..12 {
            say(&w, &sid, FrameType::User, &format!("闲聊第 {i} 句"));
        }
        say(&w, &sid, FrameType::Assistant, "隔得很远的一句：额度");
        rebuild_all(&w.paths, &w.sessions).unwrap();
        let hits = search_opts(&w.paths, "ERR_QUOTA_EXCEEDED", &SearchOpts { limit: 10, ..Default::default() }).unwrap();
        let tool = hits.iter().find(|h| h.kind == "tool_result").expect("工具结果本身命中");
        let follow: Vec<&Hit> = hits.iter().filter(|h| h.kind != "tool_result").collect();
        // 窗口里的对话按先后补，最多 6 条（同电脑端），12 帧以外的不算
        assert_eq!(follow.len(), TOOL_FOLLOWUP_LIMIT, "{hits:?}");
        assert_eq!(follow[0].ptr, format!("v4log:{sid}#seq={near}"));
        assert!(follow[1].text.contains("明天早上我提醒你"));
        assert!(follow.iter().all(|h| h.score < tool.score && !h.text.contains("隔得很远")));
        // 没有符号的查询不回溯
        assert!(search_opts(&w.paths, "构建失败", &SearchOpts { limit: 10, ..Default::default() }).unwrap().iter().all(|h| h.kind != "assistant"));
    }

    /// K-17 会话多样性配额：扎堆在一个会话、或者查询带聚合意图时，每个来源先排 ⌈limit/3⌉ 条，超出的挪后；不扎堆也没聚合意图时原样。
    #[test]
    fn session_diversity_quota_reorders_only_when_needed() {
        let h = |src: &str, i: u32| Hit { ptr: format!("{src}#{i}"), t: 0, kind: "user".into(), text: String::new(), score: 1.0 - f64::from(i) * 0.01, source: src.into() };
        let crowd: Vec<Hit> = (0..8).map(|i| h("session-a", i)).chain([h("session-b", 8), h("ledger", 9)]).collect();
        let out = session_diversity_quota(crowd.clone(), "紫罗兰", 6);
        let srcs: Vec<&str> = out.iter().take(4).map(|x| x.source.as_str()).collect();
        assert_eq!(srcs, ["session-a", "session-a", "session-b", "ledger"], "a 先排 2 条，b、账本往前提");
        assert_eq!(out.len(), crowd.len(), "不删结果");
        let spread: Vec<Hit> = (0..6).map(|i| h(&format!("session-{i}"), i)).collect();
        assert_eq!(session_diversity_quota(spread.clone(), "紫罗兰", 6), spread, "不扎堆、没聚合意图：原样");
        let two: Vec<Hit> = vec![h("session-a", 0), h("session-a", 1), h("session-a", 2), h("session-b", 3), h("session-c", 4), h("session-d", 5), h("session-e", 6)];
        let out = session_diversity_quota(two, "这几次分别聊了什么", 3);
        assert_eq!(out.iter().take(2).map(|x| x.source.as_str()).collect::<Vec<_>>(), ["session-a", "session-b"], "聚合意图：每个会话 1 条");
    }

    /// K-16 精确符号：`budgetRatio` 能搜到写成 `DEFAULT_BUDGET_RATIO` 的原话（跨命名规范，记 0.78），原样出现的排在前面；
    /// 同一个错误码下，端口号对得上的排前面，但端口号自己捞不出不相干的东西；归因里标出符号那一路。
    #[test]
    fn exact_symbols_bridge_naming_styles() {
        let w = w();
        let sid = w.sessions.create(None).unwrap().id;
        say(&w, &sid, FrameType::User, "预算比例在常量 DEFAULT_BUDGET_RATIO 里定义");
        say(&w, &sid, FrameType::User, "budgetRatio 是设置项的名字");
        say(&w, &sid, FrameType::User, "连不上：ECONNREFUSED 127.0.0.1:8080");
        say(&w, &sid, FrameType::User, "连不上：ECONNREFUSED 127.0.0.1:7891");
        say(&w, &sid, FrameType::User, "端口 7891 上跑着别的东西");
        rebuild_all(&w.paths, &w.sessions).unwrap();
        let o = SearchOpts { limit: 10, ..Default::default() };
        let hits = search_opts(&w.paths, "budgetRatio", &o).unwrap();
        let texts: Vec<&str> = hits.iter().map(|h| h.text.as_str()).collect();
        assert_eq!(texts, ["budgetRatio 是设置项的名字", "预算比例在常量 DEFAULT_BUDGET_RATIO 里定义"], "跨命名规范也能搜到，原样的在前");
        assert!((hits[1].score - super::super::symbols::STEM_MATCH_SCORE).abs() < 1e-9, "{hits:?}");
        let ex = explain_hits("budgetRatio", &hits, None);
        assert!(ex[1].by_symbol && ex[1].symbols == ["budgetRatio~"], "{:?}", ex[1]);
        // 端口号只排先后
        let hits = search_opts(&w.paths, "ECONNREFUSED 端口 7891", &o).unwrap();
        assert_eq!(hits[0].text, "连不上：ECONNREFUSED 127.0.0.1:7891", "{hits:?}");
        assert!(hits.iter().any(|h| h.text.ends_with(":8080")));
        // 没有符号的查询照旧
        assert!(search_opts(&w.paths, "随便聊聊", &o).unwrap().is_empty());
    }

    /// K-08 三面分类：注入面（续接、继续执行、自主唤醒、系统注入块）和二手转录默认不进检索，原话照旧；
    /// 打开开关就全回来（可逆，不删数据）；已进索引的分片和没进索引的尾帧同一个口径。
    #[test]
    fn injected_and_secondhand_text_hidden_by_default() {
        let w = w();
        let sid = w.sessions.create(None).unwrap().id;
        say(&w, &sid, FrameType::User, "我最喜欢的花是紫丁香");
        say(&w, &sid, FrameType::User, "【自主】静默 25 分钟，阈值 15 分钟。紫丁香开了吗");
        say(&w, &sid, FrameType::User, "以下记忆由系统自动注入：用户喜欢紫丁香");
        say(&w, &sid, FrameType::User, "【群聊 周末读书会】刚才新说的：紫丁香很好看");
        rebuild_all(&w.paths, &w.sessions).unwrap();
        say(&w, &sid, FrameType::User, "【会话接续 · 既视感 3.0 真实记忆初始化】紫丁香");
        let kinds = |o: &SearchOpts| search_opts(&w.paths, "紫丁香", o).unwrap().into_iter().map(|h| h.text).collect::<Vec<_>>();
        let base = SearchOpts { limit: 50, fresh: true, ..Default::default() };
        assert_eq!(kinds(&base), ["我最喜欢的花是紫丁香"], "默认只剩原话");
        let with_inj = kinds(&SearchOpts { include_injected: true, ..base.clone() });
        assert_eq!(with_inj.len(), 4, "注入面回来（含没进索引的尾帧）：{with_inj:?}");
        assert!(!with_inj.iter().any(|t| t.contains("群聊")));
        let with_tr = kinds(&SearchOpts { include_transcripts: true, ..base.clone() });
        assert_eq!(with_tr.len(), 2, "{with_tr:?}");
        assert_eq!(kinds(&SearchOpts { include_injected: true, include_transcripts: true, ..base }).len(), 5);
    }

    /// R-18：回合结束只补这一个会话（加账本、书房）；别的会话留给心跳；幂等；之后的全量更新结果和一次性全量一样。
    #[test]
    fn update_session_indexes_only_that_session() {
        let mut w = w();
        let a = w.sessions.create(None).unwrap().id;
        let b = w.sessions.create(None).unwrap().id;
        say(&w, &a, FrameType::User, "回合里刚说的：琥珀色的灯");
        say(&w, &b, FrameType::User, "另一个会话：琥珀色的窗");
        fact(&mut w, "账本也记了琥珀");
        let r = update_session(&w.paths, &w.sessions, &a).unwrap();
        assert!(r.shards_written >= 2, "{r:?}");
        let ptrs = search(&w.paths, "琥珀", 50).unwrap().into_iter().map(|h| h.ptr).collect::<Vec<_>>();
        assert!(ptrs.contains(&format!("v4log:{a}#seq=1")) && ptrs.iter().any(|p| p.starts_with("墨:")), "{ptrs:?}");
        assert!(!ptrs.iter().any(|p| p.contains(&b)), "别的会话不在这次增量里：{ptrs:?}");
        assert_eq!(update_session(&w.paths, &w.sessions, &a).unwrap().shards_written, 0, "幂等");
        // 会话不在了：只补账本和书房，不报错
        assert_eq!(update_session(&w.paths, &w.sessions, "s_0123456789abcdef").unwrap().shards_written, 0);
        // 再跑全量：补上 b，结果和从头重建一样
        update(&w.paths, &w.sessions).unwrap();
        let inc = fs::read(index_root(&w.paths).join(META_FILE)).unwrap();
        rebuild_all(&w.paths, &w.sessions).unwrap();
        assert_eq!(inc, fs::read(index_root(&w.paths).join(META_FILE)).unwrap());
    }

    #[test]
    fn temporal_queries_boost_hits_in_window() {
        let w = w();
        let a = w.sessions.create(None).unwrap().id;
        say(&w, &a, FrameType::User, "传输层拆分按两步走");
        update(&w.paths, &w.sessions).unwrap();
        let score = |q: &str| search_opts(&w.paths, q, &SearchOpts { limit: 5, ..Default::default() }).unwrap().first().map(|h| h.score);
        let plain = score("传输层拆分").expect("词面能搜到");
        // 「今天」不参与词面打分，刚说的这条落在今天的窗口里，加 0.12
        let today = score("今天 传输层拆分").expect("带时间也能搜到");
        assert!((today - plain - 0.12).abs() < 1e-9, "today {today} vs plain {plain}");
        // 「去年」不在窗口里：不加分，也不因为多了时间字眼丢分
        assert_eq!(score("去年 传输层拆分"), Some(plain));
        // 白盒归因：最终分 = 词面 + 时间加分
        let hits = search_opts(&w.paths, "今天 传输层拆分", &SearchOpts { limit: 5, ..Default::default() }).unwrap();
        let ex = explain_hits("今天 传输层拆分", &hits, None);
        assert!((ex[0].lexical + ex[0].temporal_boost - hits[0].score).abs() < 1e-9, "{:?}", ex[0]);
        assert_eq!((ex[0].phrase, ex[0].temporal_reason), (true, Some("in_window")), "去掉「今天」以后整串命中");
        assert_eq!(ex[0].total_terms as usize, ex[0].matched_terms.len());
        let plain_ex = explain_hits("传输层 方案", &search(&w.paths, "传输层 方案", 5).unwrap(), None);
        assert!(!plain_ex[0].phrase && plain_ex[0].temporal_reason.is_none() && plain_ex[0].matched_terms.len() < plain_ex[0].total_terms as usize);
        // 固定「现在」到很久以后：今天说的那条就不在「昨天」里了
        let later = search_opts(&w.paths, "昨天 传输层拆分", &SearchOpts { limit: 5, now_ms: Some(i64::MAX / 4), ..Default::default() }).unwrap();
        assert_eq!(later.first().map(|h| h.score), Some(plain));
    }

    #[test]
    fn search_opts_filters_modes_and_fresh_tail() {
        let mut w = w();
        let a = w.sessions.create(None).unwrap().id;
        let b = w.sessions.create(None).unwrap().id;
        say(&w, &a, FrameType::User, "传输层的事");
        say(&w, &a, FrameType::Assistant, "传输层拆分按两步走");
        say(&w, &b, FrameType::User, "缓存拆分");
        fact(&mut w, "传输层拆分定了");
        update(&w.paths, &w.sessions).unwrap();
        let ptrs = |hits: Vec<Hit>| hits.into_iter().map(|h| h.ptr).collect::<Vec<_>>();

        // Any 会带上只沾边的；All 只要每个词都中的
        let any = search_opts(&w.paths, "传输层 拆分", &SearchOpts { limit: 50, ..Default::default() }).unwrap();
        let all = search_opts(&w.paths, "传输层 拆分", &SearchOpts { mode: SearchMode::All, limit: 50, ..Default::default() }).unwrap();
        assert!(any.len() > all.len(), "{any:?} / {all:?}");
        assert!(all.iter().all(|h| h.text.contains("传输") && h.text.contains("拆分")), "{all:?}");
        // 面、会话、类型
        let ledger_only = search_opts(&w.paths, "传输层", &SearchOpts { surfaces: &[Surface::Ledger], limit: 50, ..Default::default() }).unwrap();
        assert!(!ledger_only.is_empty() && ledger_only.iter().all(|h| h.source == LEDGER_SOURCE));
        let in_b = ptrs(search_opts(&w.paths, "拆分", &SearchOpts { session: Some(&b), limit: 50, ..Default::default() }).unwrap());
        assert_eq!(in_b, [format!("v4log:{b}#seq=1")]);
        let assistant = search_opts(&w.paths, "传输层", &SearchOpts { kinds: Some(&["assistant"]), limit: 50, ..Default::default() }).unwrap();
        assert!(!assistant.is_empty() && assistant.iter().all(|h| h.kind == "assistant"));
        // 时间：都在「以后」之前，什么都没有；书房不受时间过滤
        let future = search_opts(&w.paths, "传输层", &SearchOpts { since_ms: Some(u64::MAX), limit: 50, ..Default::default() }).unwrap();
        assert!(future.iter().all(|h| h.source == DOCS_SOURCE), "{future:?}");

        // 还没进索引的尾帧：fresh 才看得到
        let new_seq = say(&w, &a, FrameType::User, "刚刚说的话：雏菊");
        assert!(search_opts(&w.paths, "雏菊", &SearchOpts { limit: 5, ..Default::default() }).unwrap().is_empty());
        let fresh = ptrs(search_opts(&w.paths, "雏菊", &SearchOpts { limit: 5, fresh: true, ..Default::default() }).unwrap());
        assert_eq!(fresh, [format!("v4log:{a}#seq={new_seq}")]);
        let fresh_b = search_opts(&w.paths, "雏菊", &SearchOpts { session: Some(&b), limit: 5, fresh: true, ..Default::default() }).unwrap();
        assert!(fresh_b.is_empty(), "只扫指定的会话");
        // 进了索引以后不重复
        update(&w.paths, &w.sessions).unwrap();
        assert_eq!(search_opts(&w.paths, "雏菊", &SearchOpts { limit: 5, fresh: true, ..Default::default() }).unwrap().len(), 1);

        // 刚写的账本：fresh 也看得到；只搜会话面时不扫账本尾；进了索引以后不重复
        fact(&mut w, "测试暗号 青瓷灯塔");
        let row = w.ledger.len();
        assert!(search_opts(&w.paths, "青瓷灯塔", &SearchOpts { limit: 5, ..Default::default() }).unwrap().is_empty());
        let fresh_l = search_opts(&w.paths, "青瓷灯塔", &SearchOpts { limit: 5, fresh: true, ..Default::default() }).unwrap();
        assert_eq!(fresh_l.iter().map(|h| (h.ptr.as_str(), h.source.as_str())).collect::<Vec<_>>(), [(format!("墨:{row}").as_str(), LEDGER_SOURCE)]);
        let sessions_only = SearchOpts { surfaces: &[Surface::Sessions], limit: 5, fresh: true, ..Default::default() };
        assert!(search_opts(&w.paths, "青瓷灯塔", &sessions_only).unwrap().is_empty());
        update(&w.paths, &w.sessions).unwrap();
        assert_eq!(search_opts(&w.paths, "青瓷灯塔", &SearchOpts { limit: 5, fresh: true, ..Default::default() }).unwrap().len(), 1);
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
