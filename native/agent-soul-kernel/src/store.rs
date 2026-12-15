use memchr::memchr_iter;
use memchr::memmem::Finder;
use parking_lot::Mutex;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::{Instant, UNIX_EPOCH};

const LINE_COUNT_CHUNK_BYTES: usize = 64 * 1024;
const LINE_COUNT_CACHE_MAX_ENTRIES: usize = 16_384;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct LineCountCacheKey {
    path: PathBuf,
    size: u64,
    mtime_ms_bits: u64,
}

fn line_count_cache() -> &'static Mutex<HashMap<LineCountCacheKey, u64>> {
    static CACHE: OnceLock<Mutex<HashMap<LineCountCacheKey, u64>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Counts exact lines in a file by streaming 64 KiB chunks with SIMD `memchr::memchr_iter`.
/// - 0-byte empty file -> 0
/// - File ending with `\n` -> exact number of `\n`
/// - Non-empty file not ending with `\n` -> number of `\n` + 1
pub fn count_exact_lines(path: &Path) -> std::io::Result<u64> {
    let mut f = File::open(path)?;
    let mut buf = [0u8; LINE_COUNT_CHUNK_BYTES];
    let mut lines = 0u64;
    let mut total_bytes = 0u64;
    let mut last_byte = 0u8;

    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        total_bytes += n as u64;
        lines += memchr_iter(b'\n', &buf[..n]).count() as u64;
        last_byte = buf[n - 1];
    }

    if total_bytes == 0 {
        return Ok(0);
    }
    if last_byte != b'\n' {
        lines += 1;
    }
    Ok(lines)
}

/// Exact newline count cached in memory by `(path, size, mtime_ms)`.
pub fn count_exact_lines_cached(path: &Path, size: u64, mtime_ms_val: f64) -> u64 {
    if size == 0 {
        return 0;
    }
    let key = LineCountCacheKey {
        path: path.to_path_buf(),
        size,
        mtime_ms_bits: mtime_ms_val.to_bits(),
    };
    {
        let cache = line_count_cache().lock();
        if let Some(&cached) = cache.get(&key) {
            return cached;
        }
    }

    let exact = count_exact_lines(path).unwrap_or(0);
    let mut cache = line_count_cache().lock();
    if cache.len() >= LINE_COUNT_CACHE_MAX_ENTRIES {
        cache.clear();
    }
    cache.insert(key, exact);
    exact
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SessionMeta {
    pub id: String,
    pub cwd: Option<String>,
    pub persona: Option<String>,
    pub preset: Option<String>,
    #[serde(rename = "createdAt")]
    pub created_at: Option<i64>,
    pub t: Option<i64>,
    #[serde(default)]
    pub lines: u64,
    #[serde(default)]
    pub bytes: u64,
    #[serde(default)]
    pub mtime: f64,
}

#[inline]
fn has_uppercase(text: &str) -> bool {
    if text.is_ascii() {
        text.bytes().any(|b| b.is_ascii_uppercase())
    } else {
        text.chars().any(|c| c.is_uppercase())
    }
}

#[inline]
fn compact_lower_for(text: &str) -> String {
    if has_uppercase(text) {
        text.to_lowercase()
    } else {
        String::new()
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct IndexRow {
    pub seq: i64,
    pub t: i64,
    #[serde(rename = "type")]
    pub kind: String,
    pub text: String,
    /// 仅当 `text` 包含大写字符（ASCII 或 Unicode）时才分配小写副本；
    /// 纯中文、数字、符号与小写英文行保持为空 `String::new()`（capacity=0，零堆拷贝零分配）。
    #[serde(skip_serializing)]
    pub lower: String,
}

impl IndexRow {
    /// 构造索引行：仅在存在大写字符时分配 `lower`，纯中文/小写文本 100% 零堆分配。
    pub fn new(seq: i64, t: i64, kind: String, text: String) -> Self {
        let lower = compact_lower_for(&text);
        Self {
            seq,
            t,
            kind,
            text,
            lower,
        }
    }

    /// 返回用于不区分大小写匹配的小写视图：未分配副本时零拷贝借用 `&self.text`。
    #[inline]
    pub fn lower_str(&self) -> &str {
        if self.lower.is_empty() {
            &self.text
        } else {
            &self.lower
        }
    }

    /// 回收外部直接构造（如实时 push）传入的冗余 `lower` 副本，释放无大写字符行的堆缓冲。
    #[inline]
    pub fn compact_lower(&mut self) {
        if !self.lower.is_empty() && !has_uppercase(&self.text) {
            self.lower = String::new();
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct SearchHit {
    #[serde(rename = "sessionId")]
    pub session_id: String,
    pub seq: i64,
    pub t: i64,
    #[serde(rename = "type")]
    pub kind: String,
    pub text: String,
    pub score: f64,
}

#[derive(Default)]
pub struct KernelIndex {
    pub built: bool,
    pub metas: Vec<SessionMeta>,
    pub rows_by_sid: HashMap<String, Arc<Vec<IndexRow>>>,
    pub fp: HashMap<String, String>,
    pub total_rows: usize,
    pub data_bytes: u64,
    pub cache_bytes: u64,
    pub last_build_ms: u64,
}

/// Lightweight snapshot used during index rebuilds: clones only `Arc` handles,
/// avoiding double-memory deep copies of existing session row vectors.
pub struct PrevIndexSnapshot {
    pub rows_by_sid: HashMap<String, Arc<Vec<IndexRow>>>,
    pub fp: HashMap<String, String>,
}

impl KernelIndex {
    pub fn snapshot_for_refresh(&self) -> Option<PrevIndexSnapshot> {
        if !self.built {
            return None;
        }
        let mut rows_by_sid = HashMap::with_capacity(self.rows_by_sid.len());
        for (sid, rows) in &self.rows_by_sid {
            rows_by_sid.insert(sid.clone(), Arc::clone(rows));
        }
        Some(PrevIndexSnapshot {
            rows_by_sid,
            fp: self.fp.clone(),
        })
    }

    /// Merge a single live row into the index with `seq`-based deduplication.
    /// Returns `true` if inserted, `false` if deduplicated (already present).
    pub fn merge_row(&mut self, sid: &str, mut row: IndexRow) -> bool {
        row.compact_lower();
        if let Some(existing_arc) = self.rows_by_sid.get(sid) {
            if existing_arc.iter().rev().any(|r| r.seq == row.seq) {
                return false;
            }
        }

        let row_t = row.t;
        let row_len = row.text.len() as u64;
        let arc = self
            .rows_by_sid
            .entry(sid.to_string())
            .or_insert_with(|| Arc::new(Vec::new()));
        let vec = Arc::make_mut(arc);
        if vec.last().map(|r| r.seq <= row.seq).unwrap_or(true) {
            vec.push(row);
        } else {
            let pos = vec.partition_point(|r| r.seq < row.seq);
            if vec.get(pos).map(|r| r.seq == row.seq).unwrap_or(false) {
                return false;
            }
            vec.insert(pos, row);
        }
        self.total_rows += 1;

        if let Some(meta) = self.metas.iter_mut().find(|m| m.id == sid) {
            if (row_t as f64) > meta.mtime {
                meta.mtime = row_t as f64;
            }
            meta.lines = meta.lines.saturating_add(1);
        } else {
            self.metas.insert(
                0,
                SessionMeta {
                    id: sid.to_string(),
                    cwd: None,
                    persona: None,
                    preset: None,
                    created_at: if row_t > 0 { Some(row_t) } else { None },
                    t: if row_t > 0 { Some(row_t) } else { None },
                    lines: 1,
                    bytes: row_len,
                    mtime: row_t as f64,
                },
            );
        }
        true
    }

    /// Atomically merge queued live pushes collected during a concurrent index build.
    pub fn merge_pending(&mut self, pending: Vec<(String, IndexRow)>) -> usize {
        let mut inserted = 0usize;
        for (sid, row) in pending {
            if self.merge_row(&sid, row) {
                inserted += 1;
            }
        }
        inserted
    }
}

fn de_i64_lossy<'de, D>(deserializer: D) -> Result<i64, D::Error>
where
    D: Deserializer<'de>,
{
    struct LossyI64;
    impl<'de> serde::de::Visitor<'de> for LossyI64 {
        type Value = i64;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("an optional integer or number")
        }
        fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E> {
            Ok(v)
        }
        fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E> {
            Ok(v as i64)
        }
        fn visit_f64<E>(self, v: f64) -> Result<Self::Value, E> {
            Ok(if v.is_finite() { v as i64 } else { 0 })
        }
        fn visit_unit<E>(self) -> Result<Self::Value, E> {
            Ok(0)
        }
        fn visit_none<E>(self) -> Result<Self::Value, E> {
            Ok(0)
        }
        fn visit_some<D2: Deserializer<'de>>(self, d: D2) -> Result<Self::Value, D2::Error> {
            d.deserialize_any(self)
        }
        fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> {
            Ok(v.parse::<i64>().unwrap_or(0))
        }
        fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
            Ok(0)
        }
        fn visit_seq<A: serde::de::SeqAccess<'de>>(
            self,
            mut seq: A,
        ) -> Result<Self::Value, A::Error> {
            while seq.next_element::<serde::de::IgnoredAny>()?.is_some() {}
            Ok(0)
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            mut map: A,
        ) -> Result<Self::Value, A::Error> {
            while map
                .next_entry::<serde::de::IgnoredAny, serde::de::IgnoredAny>()?
                .is_some()
            {}
            Ok(0)
        }
    }
    deserializer.deserialize_any(LossyI64)
}

fn de_string_lossy<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    struct LossyString;
    impl<'de> serde::de::Visitor<'de> for LossyString {
        type Value = String;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("an optional string")
        }
        fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> {
            Ok(v.to_string())
        }
        fn visit_string<E>(self, v: String) -> Result<Self::Value, E> {
            Ok(v)
        }
        fn visit_unit<E>(self) -> Result<Self::Value, E> {
            Ok(String::new())
        }
        fn visit_none<E>(self) -> Result<Self::Value, E> {
            Ok(String::new())
        }
        fn visit_some<D2: Deserializer<'de>>(self, d: D2) -> Result<Self::Value, D2::Error> {
            d.deserialize_any(self)
        }
        fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E> {
            Ok(v.to_string())
        }
        fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E> {
            Ok(v.to_string())
        }
        fn visit_f64<E>(self, v: f64) -> Result<Self::Value, E> {
            Ok(v.to_string())
        }
        fn visit_bool<E>(self, v: bool) -> Result<Self::Value, E> {
            Ok(v.to_string())
        }
        fn visit_seq<A: serde::de::SeqAccess<'de>>(
            self,
            mut seq: A,
        ) -> Result<Self::Value, A::Error> {
            while seq.next_element::<serde::de::IgnoredAny>()?.is_some() {}
            Ok(String::new())
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            mut map: A,
        ) -> Result<Self::Value, A::Error> {
            while map
                .next_entry::<serde::de::IgnoredAny, serde::de::IgnoredAny>()?
                .is_some()
            {}
            Ok(String::new())
        }
    }
    deserializer.deserialize_any(LossyString)
}

#[derive(Deserialize)]
struct RawIndexRow {
    #[serde(default, deserialize_with = "de_i64_lossy")]
    seq: i64,
    #[serde(default, deserialize_with = "de_i64_lossy")]
    t: i64,
    #[serde(rename = "type", default, deserialize_with = "de_string_lossy")]
    kind: String,
    #[serde(default, deserialize_with = "de_string_lossy")]
    text: String,
}

#[derive(Deserialize)]
struct SessionHeaderLine {
    #[serde(rename = "type")]
    kind: Option<String>,
    id: Option<String>,
    cwd: Option<String>,
    persona: Option<String>,
    preset: Option<String>,
    t: Option<i64>,
    #[serde(rename = "createdAt")]
    created_at: Option<i64>,
}

#[derive(Deserialize)]
struct MetaCacheHeader {
    stamp: Option<String>,
    n: Option<u64>,
}

fn normalize_meta(mut m: SessionMeta, frames_path: Option<&Path>) -> SessionMeta {
    let created = m.created_at.or(m.t);
    m.created_at = created;
    m.t = created;

    let persona = m.persona.clone().or_else(|| m.preset.clone());
    let preset = m.preset.clone().or_else(|| persona.clone());
    m.persona = persona;
    m.preset = preset;

    if m.lines == 0 && m.bytes > 0 {
        if let Some(fp) = frames_path {
            m.lines = count_exact_lines_cached(fp, m.bytes, m.mtime);
        }
    }
    m
}

fn is_cjk(c: char) -> bool {
    matches!(c, '\u{4e00}'..='\u{9fff}' | '\u{3400}'..='\u{4dbf}')
}

/// Tokenize a query consistently with JS `src/session/store.mjs`:
/// - Contiguous CJK runs -> overlapping 2-grams (single CJK char falls back to 1-gram)
/// - Contiguous ASCII alphanumeric/underscore runs -> words with len >= 2
/// Deduplicated while preserving first-seen order.
pub fn tokenize(text: &str) -> Vec<String> {
    let lower = text.to_lowercase();
    let mut seen: HashSet<String> = HashSet::new();
    let mut out: Vec<String> = Vec::new();

    let mut push_unique = |tok: String| {
        if !tok.is_empty() && seen.insert(tok.clone()) {
            out.push(tok);
        }
    };

    let mut cjk_run: Vec<char> = Vec::new();
    let mut ascii_run = String::new();

    let flush_cjk = |run: &mut Vec<char>, push: &mut dyn FnMut(String)| {
        if run.is_empty() {
            return;
        }
        if run.len() == 1 {
            push(run[0].to_string());
        } else {
            for w in run.windows(2) {
                let mut bg = String::with_capacity(6);
                bg.push(w[0]);
                bg.push(w[1]);
                push(bg);
            }
        }
        run.clear();
    };

    let flush_ascii = |run: &mut String, push: &mut dyn FnMut(String)| {
        if run.len() >= 2 {
            push(std::mem::take(run));
        } else {
            run.clear();
        }
    };

    for ch in lower.chars() {
        if is_cjk(ch) {
            flush_ascii(&mut ascii_run, &mut push_unique);
            cjk_run.push(ch);
        } else if ch.is_ascii_alphanumeric() || ch == '_' {
            flush_cjk(&mut cjk_run, &mut push_unique);
            ascii_run.push(ch);
        } else {
            flush_cjk(&mut cjk_run, &mut push_unique);
            flush_ascii(&mut ascii_run, &mut push_unique);
        }
    }
    flush_cjk(&mut cjk_run, &mut push_unique);
    flush_ascii(&mut ascii_run, &mut push_unique);

    out
}

fn file_size(p: &Path) -> u64 {
    fs::metadata(p).map(|m| m.len()).unwrap_or(0)
}

fn mtime_ms(m: &fs::Metadata) -> f64 {
    m.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs_f64() * 1000.0)
        .unwrap_or(0.0)
}

fn read_first_line_with_stat(fp: &Path) -> Option<(String, u64, f64)> {
    let mut f = File::open(fp).ok()?;
    let meta = f.metadata().ok()?;
    let size = meta.len();
    let mtime = mtime_ms(&meta);
    let mut buf = [0u8; 4096];
    let n = f.read(&mut buf).ok()?;
    if n == 0 {
        return Some((String::new(), size, mtime));
    }
    let slice = &buf[..n];
    let end = slice.iter().position(|&b| b == b'\n').unwrap_or(n);
    let line = String::from_utf8_lossy(&slice[..end])
        .trim_end_matches('\r')
        .to_string();
    Some((line, size, mtime))
}

fn root_stamp(sessions_root: &Path) -> Option<String> {
    let meta = fs::metadata(sessions_root).ok()?;
    let count = fs::read_dir(sessions_root).ok()?.count();
    Some(format!("{}@{}", count, mtime_ms(&meta).round() as u64))
}

fn load_meta_cache(data_dir: &Path, stamp: &str) -> Option<Vec<SessionMeta>> {
    let cache_path = data_dir.join("_sessions.meta.jsonl");
    let f = File::open(cache_path).ok()?;
    let mut reader = BufReader::with_capacity(64 * 1024, f);
    let mut first = String::new();
    if reader.read_line(&mut first).ok()? == 0 {
        return None;
    }
    let head: MetaCacheHeader = serde_json::from_str(first.trim()).ok()?;
    if head.stamp.as_deref()? != stamp {
        return None;
    }
    let expected_n = head.n? as usize;
    let mut out = Vec::with_capacity(expected_n);
    let mut line = String::new();
    let sessions_root = data_dir.join("sessions");
    while reader.read_line(&mut line).ok()? > 0 {
        let t = line.trim();
        if !t.is_empty() {
            if let Ok(m) = serde_json::from_str::<SessionMeta>(t) {
                let fp = sessions_root.join(&m.id).join("frames.jsonl");
                out.push(normalize_meta(m, Some(&fp)));
            }
        }
        line.clear();
    }
    if out.len() != expected_n {
        return None;
    }
    Some(out)
}

pub fn scan_sessions(data_dir: &Path, fresh: bool) -> Vec<SessionMeta> {
    let root = data_dir.join("sessions");
    if !fresh {
        if let Some(stamp) = root_stamp(&root) {
            if let Some(mut cached) = load_meta_cache(data_dir, &stamp) {
                cached.sort_by(|a, b| b.mtime.total_cmp(&a.mtime));
                return cached;
            }
        }
    }

    let Ok(entries) = fs::read_dir(&root) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let sid = entry.file_name().to_string_lossy().to_string();
        let frames_path = entry.path().join("frames.jsonl");
        let Some((line, size, mtime)) = read_first_line_with_stat(&frames_path) else {
            continue;
        };
        if line.is_empty() {
            continue;
        }
        let Ok(h) = serde_json::from_str::<SessionHeaderLine>(&line) else {
            continue;
        };
        if h.kind.as_deref() != Some("session") {
            continue;
        }
        let id = h.id.filter(|s| !s.is_empty()).unwrap_or(sid);
        let created = h.t.or(h.created_at);
        let persona = h.persona.clone().or_else(|| h.preset.clone());
        let preset = h.preset.or_else(|| persona.clone());
        let lines = count_exact_lines_cached(&frames_path, size, mtime);
        out.push(SessionMeta {
            id,
            cwd: h.cwd,
            persona,
            preset,
            created_at: created,
            t: created,
            lines,
            bytes: size,
            mtime,
        });
    }
    out.sort_by(|a, b| b.mtime.total_cmp(&a.mtime));
    out
}

pub fn measure_disk_stats(data_dir: &Path, metas: &[SessionMeta]) -> (u64, u64) {
    let sessions_root = data_dir.join("sessions");
    let mut data_bytes = 0u64;
    for m in metas {
        let dir = sessions_root.join(&m.id);
        data_bytes += file_size(&dir.join("frames.jsonl")) + file_size(&dir.join("index.jsonl"));
    }
    let cache_bytes = file_size(&data_dir.join("_index.cache"))
        + file_size(&data_dir.join("_index.fp"))
        + file_size(&data_dir.join("_sessions.meta.jsonl"));
    (data_bytes, cache_bytes)
}

fn read_index_jsonl(path: &Path) -> Vec<IndexRow> {
    let Ok(f) = File::open(path) else {
        return Vec::new();
    };
    let mut reader = BufReader::with_capacity(64 * 1024, f);
    let mut rows = Vec::new();
    let mut line = String::with_capacity(1024);
    while let Ok(n) = reader.read_line(&mut line) {
        if n == 0 {
            break;
        }
        let t = line.trim();
        if !t.is_empty() {
            if let Ok(r) = serde_json::from_str::<RawIndexRow>(t) {
                rows.push(IndexRow::new(r.seq, r.t, r.kind, r.text));
            }
        }
        line.clear();
    }
    rows
}

fn current_fp(sessions_root: &Path, metas: &[SessionMeta]) -> HashMap<String, String> {
    let mut now = HashMap::with_capacity(metas.len());
    for m in metas {
        let p = sessions_root.join(&m.id).join("index.jsonl");
        let fp = match fs::metadata(&p) {
            Ok(st) => {
                let mtime_num = mtime_ms(&st);
                if (mtime_num - mtime_num.trunc()).abs() < 1e-6 {
                    format!("{}:{}", st.len(), mtime_num as u64)
                } else {
                    format!("{}:{}", st.len(), mtime_num)
                }
            }
            Err(_) => "0:0".to_string(),
        };
        now.insert(m.id.clone(), fp);
    }
    now
}

fn fp_matches(saved: &str, current: &str) -> bool {
    if saved == current {
        return true;
    }
    let Some((s_sz, s_mt)) = saved.split_once(':') else {
        return false;
    };
    let Some((c_sz, c_mt)) = current.split_once(':') else {
        return false;
    };
    if s_sz != c_sz {
        return false;
    }
    match (s_mt.parse::<f64>(), c_mt.parse::<f64>()) {
        (Ok(a), Ok(b)) => (a - b).abs() <= 1.0,
        _ => false,
    }
}

pub fn build_or_refresh_index(
    data_dir: &Path,
    prev: Option<&PrevIndexSnapshot>,
    fresh: bool,
) -> KernelIndex {
    let t0 = Instant::now();
    let metas = scan_sessions(data_dir, fresh);
    let sessions_root = data_dir.join("sessions");
    let now_fp = current_fp(&sessions_root, &metas);
    let (data_bytes, cache_bytes) = measure_disk_stats(data_dir, &metas);

    let mut rows_by_sid: HashMap<String, Arc<Vec<IndexRow>>> = HashMap::with_capacity(metas.len());
    let valid_sids: HashSet<&str> = metas.iter().map(|m| m.id.as_str()).collect();

    if let Some(old) = prev {
        for m in &metas {
            let old_f = old.fp.get(&m.id).map(|s| s.as_str()).unwrap_or("");
            let cur_f = now_fp.get(&m.id).map(|s| s.as_str()).unwrap_or("0:0");
            if fp_matches(old_f, cur_f) {
                if let Some(rows) = old.rows_by_sid.get(&m.id) {
                    rows_by_sid.insert(m.id.clone(), Arc::clone(rows));
                    continue;
                }
            }
            let idx_path = sessions_root.join(&m.id).join("index.jsonl");
            rows_by_sid.insert(m.id.clone(), Arc::new(read_index_jsonl(&idx_path)));
        }
        let total_rows = rows_by_sid.values().map(|v| v.len()).sum();
        return KernelIndex {
            built: true,
            metas,
            rows_by_sid,
            fp: now_fp,
            total_rows,
            data_bytes,
            cache_bytes,
            last_build_ms: t0.elapsed().as_millis() as u64,
        };
    }

    // Cold build: try fast-path _index.fp + _index.cache first
    let cache_path = data_dir.join("_index.cache");
    let fp_path = data_dir.join("_index.fp");
    let mut loaded_from_cache: HashSet<String> = HashSet::new();
    let mut staging: HashMap<String, Vec<IndexRow>> = HashMap::with_capacity(metas.len());

    if let (Ok(fp_raw), Ok(cache_file)) = (fs::read_to_string(&fp_path), File::open(&cache_path)) {
        if let Ok(saved_fp) = serde_json::from_str::<HashMap<String, String>>(&fp_raw) {
            let mut same_set = HashSet::new();
            for m in &metas {
                if let (Some(sv), Some(nw)) = (saved_fp.get(&m.id), now_fp.get(&m.id)) {
                    if fp_matches(sv, nw) && valid_sids.contains(m.id.as_str()) {
                        same_set.insert(m.id.clone());
                    }
                }
            }
            let mut reader = BufReader::with_capacity(256 * 1024, cache_file);
            let mut line = String::with_capacity(1024);
            while let Ok(n) = reader.read_line(&mut line) {
                if n == 0 {
                    break;
                }
                let trimmed = line.trim_end_matches(['\r', '\n']);
                if !trimmed.is_empty() {
                    let mut parts = trimmed.splitn(5, '\u{0001}');
                    if let Some(sid) = parts.next() {
                        if same_set.contains(sid) {
                            let seq = parts
                                .next()
                                .and_then(|s| s.parse::<i64>().ok())
                                .unwrap_or(0);
                            let ts = parts
                                .next()
                                .and_then(|s| s.parse::<i64>().ok())
                                .unwrap_or(0);
                            let kind = parts.next().unwrap_or("").to_string();
                            let text = parts.next().unwrap_or("").to_string();
                            loaded_from_cache.insert(sid.to_string());
                            staging
                                .entry(sid.to_string())
                                .or_default()
                                .push(IndexRow::new(seq, ts, kind, text));
                        }
                    }
                }
                line.clear();
            }
            // Keep empty sessions whose fp matched so they aren't re-read unnecessarily
            for sid in same_set {
                loaded_from_cache.insert(sid.clone());
                staging.entry(sid).or_default();
            }
        }
    }

    for (sid, rows) in staging {
        rows_by_sid.insert(sid, Arc::new(rows));
    }

    for m in &metas {
        if loaded_from_cache.contains(&m.id) || rows_by_sid.contains_key(&m.id) {
            continue;
        }
        let idx_path = sessions_root.join(&m.id).join("index.jsonl");
        rows_by_sid.insert(m.id.clone(), Arc::new(read_index_jsonl(&idx_path)));
    }

    let total_rows = rows_by_sid.values().map(|v| v.len()).sum();
    KernelIndex {
        built: true,
        metas,
        rows_by_sid,
        fp: now_fp,
        total_rows,
        data_bytes,
        cache_bytes,
        last_build_ms: t0.elapsed().as_millis() as u64,
    }
}

struct QueryMatcher<'a> {
    exact: Finder<'a>,
    terms: Vec<Finder<'a>>,
}

impl<'a> QueryMatcher<'a> {
    fn new(needle_lower: &'a str, terms: &'a [String]) -> Self {
        let exact = Finder::new(needle_lower.as_bytes());
        let term_finders = terms.iter().map(|t| Finder::new(t.as_bytes())).collect();
        Self {
            exact,
            terms: term_finders,
        }
    }

    #[inline]
    fn score(&self, lower_text: &str) -> Option<f64> {
        let hay = lower_text.as_bytes();
        if self.exact.find(hay).is_some() {
            return Some(1.0);
        }
        if self.terms.is_empty() {
            return None;
        }
        let mut hit = 0usize;
        for f in &self.terms {
            if f.find(hay).is_some() {
                hit += 1;
            }
        }
        if hit == 0 {
            return None;
        }
        let coverage = hit as f64 / self.terms.len() as f64;
        if coverage >= 0.34 {
            // Strictly below 1.0 so exact phrase matches always rank above partial/scattered token matches
            Some((coverage * 0.95).min(0.95))
        } else {
            None
        }
    }
}

fn sort_and_truncate_hits(hits: &mut Vec<SearchHit>, limit: usize) {
    hits.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| b.t.cmp(&a.t))
            .then_with(|| b.seq.cmp(&a.seq))
            .then_with(|| a.session_id.cmp(&b.session_id))
    });
    if hits.len() > limit {
        hits.truncate(limit);
    }
}

pub fn search_rows(sid: &str, rows: &[IndexRow], q: &str, limit: usize) -> Vec<SearchHit> {
    let ql = q.trim().to_lowercase();
    if ql.is_empty() || limit == 0 {
        return Vec::new();
    }
    let terms = tokenize(&ql);
    if terms.is_empty() {
        return Vec::new();
    }
    let matcher = QueryMatcher::new(&ql, &terms);
    let mut hits = Vec::new();
    for r in rows {
        if let Some(score) = matcher.score(r.lower_str()) {
            hits.push(SearchHit {
                session_id: sid.to_string(),
                seq: r.seq,
                t: r.t,
                kind: r.kind.clone(),
                text: r.text.clone(),
                score,
            });
        }
    }
    sort_and_truncate_hits(&mut hits, limit);
    hits
}

pub fn search_session(idx: &KernelIndex, sid: &str, q: &str, limit: usize) -> Vec<SearchHit> {
    let Some(rows) = idx.rows_by_sid.get(sid) else {
        return Vec::new();
    };
    search_rows(sid, rows.as_slice(), q, limit)
}

pub fn search_all(idx: &KernelIndex, q: &str, limit: usize) -> Vec<SearchHit> {
    let ql = q.trim().to_lowercase();
    if ql.is_empty() || limit == 0 {
        return Vec::new();
    }
    let terms = tokenize(&ql);
    if terms.is_empty() {
        return Vec::new();
    }
    let matcher = QueryMatcher::new(&ql, &terms);
    let mut hits = Vec::new();

    for (sid, rows) in &idx.rows_by_sid {
        for r in rows.iter() {
            if let Some(score) = matcher.score(r.lower_str()) {
                hits.push(SearchHit {
                    session_id: sid.clone(),
                    seq: r.seq,
                    t: r.t,
                    kind: r.kind.clone(),
                    text: r.text.clone(),
                    score,
                });
            }
        }
    }
    sort_and_truncate_hits(&mut hits, limit);
    hits
}

pub fn read_frames(
    data_dir: &Path,
    sid: &str,
    limit: usize,
    tail: bool,
) -> Option<(Option<Value>, Vec<Value>)> {
    let fp = data_dir.join("sessions").join(sid).join("frames.jsonl");
    let mut f = File::open(&fp).ok()?;
    let size = f.metadata().ok()?.len();

    let (header_line, _, _) = read_first_line_with_stat(&fp)?;
    let header = serde_json::from_str::<Value>(&header_line).ok();

    if !tail {
        f.seek(SeekFrom::Start(0)).ok()?;
        let mut reader = BufReader::with_capacity(64 * 1024, f);
        let mut frames = Vec::with_capacity(limit.min(512));
        let mut line = String::with_capacity(1024);
        let mut read_bytes = 0u64;
        const MAX_HEAD_BYTES: u64 = 4 * 1024 * 1024;
        while frames.len() < limit && read_bytes < MAX_HEAD_BYTES {
            let Ok(n) = reader.read_line(&mut line) else {
                break;
            };
            if n == 0 {
                break;
            }
            read_bytes += n as u64;
            let t = line.trim();
            if !t.is_empty() {
                if let Ok(v) = serde_json::from_str::<Value>(t) {
                    frames.push(v);
                }
            }
            line.clear();
        }
        return Some((header, frames));
    }

    if size <= 4 * 1024 * 1024 {
        f.seek(SeekFrom::Start(0)).ok()?;
        let mut reader = BufReader::with_capacity(64 * 1024, f);
        let mut all = Vec::new();
        let mut line = String::with_capacity(1024);
        while let Ok(n) = reader.read_line(&mut line) {
            if n == 0 {
                break;
            }
            let t = line.trim();
            if !t.is_empty() {
                if let Ok(v) = serde_json::from_str::<Value>(t) {
                    all.push(v);
                }
            }
            line.clear();
        }
        let start = all.len().saturating_sub(limit);
        return Some((header, all.split_off(start)));
    }

    // Large files: read only the last 4 MB window to avoid loading 300MB+ into memory
    let tail_window = 4 * 1024 * 1024u64;
    let start_pos = size.saturating_sub(tail_window);
    f.seek(SeekFrom::Start(start_pos)).ok()?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).ok()?;
    let mut text = String::from_utf8_lossy(&buf).into_owned();
    if start_pos > 0 {
        if let Some(pos) = text.find('\n') {
            text = text[pos + 1..].to_string();
        }
    }
    let mut frames = Vec::new();
    for line in text.lines() {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        if let Ok(v) = serde_json::from_str::<Value>(t) {
            frames.push(v);
        }
    }
    let start = frames.len().saturating_sub(limit);
    Some((header, frames.split_off(start)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_temp_dir(tag: &str) -> std::path::PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "as-kernel-store-test-{}-{}-{}",
            tag,
            std::process::id(),
            nanos
        ));
        let _ = fs::create_dir_all(&dir);
        dir
    }

    fn make_row(seq: i64, t: i64, text: &str) -> IndexRow {
        IndexRow::new(seq, t, "user".to_string(), text.to_string())
    }

    #[test]
    fn test_index_row_lower_str_zero_alloc_for_cjk_and_handles_uppercase() {
        // 1. 纯中文、数字、标点与小写英文：100% 零拷贝零堆分配
        let cjk = IndexRow::new(
            1,
            1000,
            "user".to_string(),
            "微内核索引优化 2026_v4-ok".to_string(),
        );
        assert!(cjk.lower.is_empty());
        assert_eq!(cjk.lower.capacity(), 0, "pure CJK/lowercase must not allocate heap for lower");
        assert_eq!(cjk.lower_str(), "微内核索引优化 2026_v4-ok");
        assert!(
            std::ptr::eq(cjk.lower_str().as_ptr(), cjk.text.as_ptr()),
            "lower_str must borrow &self.text directly when lower is empty"
        );

        // 2. 空字符串边界：零分配且返回空串
        let empty = IndexRow::new(2, 1001, "user".to_string(), String::new());
        assert_eq!(empty.lower.capacity(), 0);
        assert_eq!(empty.lower_str(), "");

        // 3. ASCII 大写字符：分配小写副本且搜索不区分大小写命中
        let ascii_up = IndexRow::new(
            3,
            1002,
            "assistant".to_string(),
            "AgentSoul Rust V4 内核优化".to_string(),
        );
        assert!(!ascii_up.lower.is_empty());
        assert_eq!(ascii_up.lower_str(), "agentsoul rust v4 内核优化");

        // 4. 非 ASCII Unicode 大写（希腊/西里尔字母）：正确识别并转小写
        let unicode_up = IndexRow::new(
            4,
            1003,
            "user".to_string(),
            "Δέλτα Привет 世界".to_string(),
        );
        assert!(!unicode_up.lower.is_empty());
        assert_eq!(unicode_up.lower_str(), "δέλτα привет 世界");

        // 5. 外部带冗余 lower 构造后经 merge_row 自动回收纯中文行堆拷贝，并保持全量搜索正确
        let mut idx = KernelIndex {
            built: true,
            ..KernelIndex::default()
        };
        let redundant_cjk = IndexRow {
            seq: 10,
            t: 2000,
            kind: "user".to_string(),
            text: "这是一段纯中文记忆检索文本".to_string(),
            lower: "这是一段纯中文记忆检索文本".to_lowercase(),
        };
        assert!(redundant_cjk.lower.capacity() > 0);
        assert!(idx.merge_row("s_mem", redundant_cjk));
        assert!(idx.merge_row("s_mem", ascii_up));
        assert!(idx.merge_row("s_mem", unicode_up));

        let rows = idx.rows_by_sid.get("s_mem").expect("s_mem rows");
        let stored_cjk = rows.iter().find(|r| r.seq == 10).expect("seq 10");
        assert_eq!(
            stored_cjk.lower.capacity(),
            0,
            "merge_row must compact redundant lower buffer for uppercase-free rows"
        );

        let hits_cjk = search_all(&idx, "纯中文记忆", 5);
        assert_eq!(hits_cjk.len(), 1);
        assert_eq!(hits_cjk[0].seq, 10);

        let hits_ascii = search_all(&idx, "agentsoul rust", 5);
        assert_eq!(hits_ascii.len(), 1);
        assert_eq!(hits_ascii[0].seq, 3);

        let hits_unicode = search_all(&idx, "Δέλτα Привет 世界", 5);
        assert_eq!(hits_unicode.len(), 1);
        assert_eq!(hits_unicode[0].seq, 4);
        assert_eq!(hits_unicode[0].score, 1.0);
    }

    #[test]
    fn test_tokenize_cjk_2gram_single_char_and_ascii() {
        assert_eq!(tokenize("传输层拆分"), vec!["传输", "输层", "层拆", "拆分"]);
        assert_eq!(tokenize("魂"), vec!["魂"]);
        assert_eq!(
            tokenize("Rust 内核 a v4_kernel"),
            vec!["rust", "内核", "v4_kernel"]
        );
        // Single ASCII letter filtered out just like JS store.mjs
        assert!(tokenize("a").is_empty());
        // Deduplication preserves order
        assert_eq!(tokenize("测试测试"), vec!["测试", "试测"]);
    }

    #[test]
    fn test_search_scoring_exact_coverage_and_recency_tiebreak() {
        let mut idx = KernelIndex {
            built: true,
            ..KernelIndex::default()
        };
        // Row 1: exact match, older
        idx.merge_row("s1", make_row(1, 1000, "这里讨论传输层拆分方案"));
        // Row 2: exact match, newer -> should rank above Row 1 via recency tie-break
        idx.merge_row("s2", make_row(1, 2000, "最新记录：传输层拆分已完成"));
        // Row 3: partial 2-gram match (3/4 = 0.75 coverage)
        idx.merge_row("s1", make_row(2, 5000, "传输和输层还有拆分都在这里"));
        // Row 4: lower coverage (2/4 = 0.50 coverage)
        idx.merge_row("s1", make_row(3, 6000, "关于传输以及拆分的记录"));
        // Row 5: below 0.34 threshold (1/4 = 0.25) -> should NOT match
        idx.merge_row("s1", make_row(4, 9000, "这里只有传输两个字"));

        let hits = search_all(&idx, "传输层拆分", 10);
        assert_eq!(hits.len(), 4);
        // Exact matches first, newer before older
        assert_eq!(hits[0].session_id, "s2");
        assert_eq!(hits[0].score, 1.0);
        assert_eq!(hits[1].session_id, "s1");
        assert_eq!(hits[1].seq, 1);
        assert_eq!(hits[1].score, 1.0);
        // Higher coverage next
        assert_eq!(hits[2].seq, 2);
        assert!(hits[2].score > hits[3].score);
        assert!(hits[2].score < 1.0);
        // Lower coverage last
        assert_eq!(hits[3].seq, 3);

        // Single-session search obeys the same scoring
        let s1_hits = search_session(&idx, "s1", "传输层拆分", 10);
        assert_eq!(s1_hits.len(), 3);
        assert_eq!(s1_hits[0].seq, 1);
        assert_eq!(s1_hits[1].seq, 2);
        assert_eq!(s1_hits[2].seq, 3);
    }

    #[test]
    fn test_merge_pending_deduplicates_by_seq_and_preserves_order() {
        let mut idx = KernelIndex {
            built: true,
            ..KernelIndex::default()
        };
        assert!(idx.merge_row("s1", make_row(1, 100, "第一条")));
        assert!(idx.merge_row("s1", make_row(3, 300, "第三条")));

        let pending = vec![
            ("s1".to_string(), make_row(1, 100, "第一条重复")),
            ("s1".to_string(), make_row(2, 200, "第二条插队")),
            ("s1".to_string(), make_row(4, 400, "第四条")),
            ("s1".to_string(), make_row(4, 400, "第四条重复")),
            ("s_new".to_string(), make_row(1, 500, "全新会话帧")),
        ];
        let added = idx.merge_pending(pending);
        assert_eq!(added, 3);
        assert_eq!(idx.total_rows, 5);

        let s1_rows = idx.rows_by_sid.get("s1").expect("s1 rows");
        let seqs: Vec<i64> = s1_rows.iter().map(|r| r.seq).collect();
        assert_eq!(seqs, vec![1, 2, 3, 4]);
        assert_eq!(idx.metas.len(), 2);

        // Newly pushed session is searchable via search_all
        let hits = search_all(&idx, "全新会话", 5);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].session_id, "s_new");
    }

    #[test]
    fn test_session_meta_fields_and_arc_refresh_reuse() {
        let dir = make_temp_dir("meta");
        let s1_dir = dir.join("sessions").join("s_persona");
        let s2_dir = dir.join("sessions").join("s_preset");
        fs::create_dir_all(&s1_dir).expect("mkdir s1");
        fs::create_dir_all(&s2_dir).expect("mkdir s2");

        let mut f1 = File::create(s1_dir.join("frames.jsonl")).expect("create f1");
        writeln!(
            f1,
            "{{\"seq\":0,\"t\":1700000001000,\"type\":\"session\",\"v\":1,\"id\":\"s_persona\",\"cwd\":\"/ws/a\",\"persona\":\"architect\"}}"
        )
        .expect("write f1");
        let mut i1 = File::create(s1_dir.join("index.jsonl")).expect("create i1");
        writeln!(
            i1,
            "{{\"seq\":1,\"t\":1700000002000,\"type\":\"user\",\"text\":\"架构设计文档\"}}"
        )
        .expect("write i1");

        let mut f2 = File::create(s2_dir.join("frames.jsonl")).expect("create f2");
        writeln!(
            f2,
            "{{\"seq\":0,\"createdAt\":1700000003000,\"type\":\"session\",\"id\":\"s_preset\",\"cwd\":\"/ws/b\",\"preset\":\"legacy-preset\"}}"
        )
        .expect("write f2");

        let metas = scan_sessions(&dir, true);
        assert_eq!(metas.len(), 2);
        let m1 = metas.iter().find(|m| m.id == "s_persona").expect("m1");
        assert_eq!(m1.persona.as_deref(), Some("architect"));
        assert_eq!(m1.preset.as_deref(), Some("architect"));
        assert_eq!(m1.created_at, Some(1700000001000));
        assert_eq!(m1.t, Some(1700000001000));

        let m2 = metas.iter().find(|m| m.id == "s_preset").expect("m2");
        assert_eq!(m2.persona.as_deref(), Some("legacy-preset"));
        assert_eq!(m2.preset.as_deref(), Some("legacy-preset"));
        assert_eq!(m2.created_at, Some(1700000003000));
        assert_eq!(m2.t, Some(1700000003000));

        // Verify zero-copy Arc reuse on refresh
        let idx1 = build_or_refresh_index(&dir, None, true);
        let ptr_before = Arc::as_ptr(idx1.rows_by_sid.get("s_persona").expect("rows"));
        let snap = idx1.snapshot_for_refresh().expect("snap");
        let idx2 = build_or_refresh_index(&dir, Some(&snap), true);
        let ptr_after = Arc::as_ptr(idx2.rows_by_sid.get("s_persona").expect("rows2"));
        assert_eq!(ptr_before, ptr_after, "unchanged session should reuse Arc");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_exact_line_count_empty_single_five_and_uneven_137_lines() {
        let dir = make_temp_dir("exact-lines");
        let sessions = dir.join("sessions");

        // 0-byte empty file -> exact 0 lines
        let empty_path = dir.join("empty.jsonl");
        File::create(&empty_path).expect("create empty");
        assert_eq!(count_exact_lines(&empty_path).expect("empty count"), 0);
        assert_eq!(count_exact_lines_cached(&empty_path, 0, 0.0), 0);

        // Non-empty single line WITHOUT trailing newline -> exact 1 line
        let no_nl_dir = sessions.join("s_1_no_nl");
        fs::create_dir_all(&no_nl_dir).expect("mkdir s_1_no_nl");
        let no_nl_path = no_nl_dir.join("frames.jsonl");
        fs::write(
            &no_nl_path,
            r#"{"seq":0,"t":1700000100000,"type":"session","id":"s_1_no_nl","cwd":"/ws","persona":"p"}"#,
        )
        .expect("write s_1_no_nl");
        assert_eq!(count_exact_lines(&no_nl_path).expect("1 line no nl"), 1);

        // 5 lines with trailing newline -> exact 5 lines (even though bytes are small)
        let s5_dir = sessions.join("s_5_lines");
        fs::create_dir_all(&s5_dir).expect("mkdir s_5_lines");
        let mut s5_content = String::from(
            "{\"seq\":0,\"t\":1700000200000,\"type\":\"session\",\"id\":\"s_5_lines\"}\n",
        );
        for i in 1..5 {
            s5_content.push_str(&format!(
                "{{\"seq\":{},\"t\":1,\"type\":\"u\",\"text\":\"x\"}}\n",
                i
            ));
        }
        fs::write(s5_dir.join("frames.jsonl"), &s5_content).expect("write s_5_lines");

        // 137 lines with wildly uneven lengths (short lines + >64KiB super-long lines crossing chunk boundary)
        // Byte-based estimation would be wildly wrong (~350+ lines), exact must be 137!
        let s137_dir = sessions.join("s_137_uneven");
        fs::create_dir_all(&s137_dir).expect("mkdir s_137_uneven");
        let mut s137_content = String::from(
            "{\"seq\":0,\"t\":1700000300000,\"type\":\"session\",\"id\":\"s_137_uneven\"}\n",
        );
        let huge_payload = "A".repeat(70_000);
        for i in 1..137 {
            if i == 10 || i == 90 {
                s137_content.push_str(&format!(
                    "{{\"seq\":{},\"t\":1,\"type\":\"assistant\",\"text\":\"{}\"}}\n",
                    i, huge_payload
                ));
            } else if i == 136 {
                // Final line deliberately omits trailing '\n'
                s137_content.push_str(&format!(
                    "{{\"seq\":{},\"type\":\"u\",\"text\":\"end\"}}",
                    i
                ));
            } else {
                s137_content.push_str(&format!(
                    "{{\"seq\":{},\"type\":\"u\",\"text\":\"{}\"}}\n",
                    i, i
                ));
            }
        }
        let s137_path = s137_dir.join("frames.jsonl");
        fs::write(&s137_path, &s137_content).expect("write s_137_uneven");

        let metas = scan_sessions(&dir, true);
        assert_eq!(metas.len(), 3);

        let m1 = metas.iter().find(|m| m.id == "s_1_no_nl").expect("m1");
        assert_eq!(m1.lines, 1);

        let m5 = metas.iter().find(|m| m.id == "s_5_lines").expect("m5");
        assert_eq!(m5.lines, 5);

        let m137 = metas.iter().find(|m| m.id == "s_137_uneven").expect("m137");
        assert_eq!(m137.lines, 137);
        assert!(
            m137.bytes > 140_000,
            "file should be large enough to expose naive byte estimation"
        );

        // Second scan hits cache and returns identical exact counts
        let metas_cached = scan_sessions(&dir, true);
        let m137_cached = metas_cached
            .iter()
            .find(|m| m.id == "s_137_uneven")
            .expect("m137 cached");
        assert_eq!(m137_cached.lines, 137);

        // Appending a new line changes size -> cache key invalidates and count increments to 138
        let mut f_app = fs::OpenOptions::new()
            .append(true)
            .open(&s137_path)
            .expect("open append");
        write!(
            f_app,
            "\n{{\"seq\":137,\"type\":\"u\",\"text\":\"extra\"}}\n"
        )
        .expect("append");
        drop(f_app);

        let metas_after = scan_sessions(&dir, true);
        let m137_after = metas_after
            .iter()
            .find(|m| m.id == "s_137_uneven")
            .expect("m137 after");
        assert_eq!(m137_after.lines, 138);

        let _ = fs::remove_dir_all(&dir);
    }
}
