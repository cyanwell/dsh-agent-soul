use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::Path;
use std::time::{Instant, UNIX_EPOCH};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SessionMeta {
    pub id: String,
    pub cwd: Option<String>,
    pub preset: Option<String>,
    pub t: Option<i64>,
    pub lines: u64,
    pub bytes: u64,
    pub mtime: f64,
}

#[derive(Clone, Debug, Serialize)]
pub struct IndexRow {
    pub seq: i64,
    pub t: i64,
    #[serde(rename = "type")]
    pub kind: String,
    pub text: String,
    #[serde(skip_serializing)]
    pub lower: String,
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
}

#[derive(Default)]
pub struct KernelIndex {
    pub built: bool,
    pub building: bool,
    pub metas: Vec<SessionMeta>,
    pub rows_by_sid: HashMap<String, Vec<IndexRow>>,
    pub fp: HashMap<String, String>,
    pub total_rows: usize,
    pub data_bytes: u64,
    pub cache_bytes: u64,
    pub last_build_ms: u64,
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
    let line = String::from_utf8_lossy(&slice[..end]).trim_end_matches('\r').to_string();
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
    let head: Value = serde_json::from_str(first.trim()).ok()?;
    if head.get("stamp")?.as_str()? != stamp {
        return None;
    }
    let expected_n = head.get("n")?.as_u64()? as usize;
    let mut out = Vec::with_capacity(expected_n);
    for line in reader.lines().map_while(Result::ok) {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        if let Ok(m) = serde_json::from_str::<SessionMeta>(t) {
            out.push(m);
        }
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
                cached.sort_by(|a, b| b.mtime.partial_cmp(&a.mtime).unwrap_or(std::cmp::Ordering::Equal));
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
        let mut header: Option<Value> = None;
        if !line.is_empty() {
            if let Ok(v) = serde_json::from_str::<Value>(&line) {
                if v.get("type").and_then(|x| x.as_str()) == Some("session") {
                    header = Some(v);
                }
            }
        }
        let Some(h) = header else { continue };
        let cwd = h.get("cwd").and_then(|v| v.as_str()).map(|s| s.to_string());
        let preset = h.get("preset").and_then(|v| v.as_str()).map(|s| s.to_string());
        let t = h.get("t").and_then(|v| v.as_i64());
        let lines = (size as f64 / 420.0).ceil().max(1.0) as u64;
        out.push(SessionMeta {
            id: sid,
            cwd,
            preset,
            t,
            lines,
            bytes: size,
            mtime,
        });
    }
    out.sort_by(|a, b| b.mtime.partial_cmp(&a.mtime).unwrap_or(std::cmp::Ordering::Equal));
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
    let reader = BufReader::with_capacity(64 * 1024, f);
    let mut rows = Vec::new();
    for line in reader.lines().map_while(Result::ok) {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(t) else {
            continue;
        };
        let seq = v.get("seq").and_then(|x| x.as_i64()).unwrap_or(0);
        let ts = v.get("t").and_then(|x| x.as_i64()).unwrap_or(0);
        let kind = v.get("type").and_then(|x| x.as_str()).unwrap_or("").to_string();
        let text = v.get("text").and_then(|x| x.as_str()).unwrap_or("").to_string();
        let lower = text.to_lowercase();
        rows.push(IndexRow { seq, t: ts, kind, text, lower });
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
    let Some((s_sz, s_mt)) = saved.split_once(':') else { return false };
    let Some((c_sz, c_mt)) = current.split_once(':') else { return false };
    if s_sz != c_sz {
        return false;
    }
    match (s_mt.parse::<f64>(), c_mt.parse::<f64>()) {
        (Ok(a), Ok(b)) => (a - b).abs() <= 1.0,
        _ => false,
    }
}

pub fn build_or_refresh_index(data_dir: &Path, prev: Option<&KernelIndex>, fresh: bool) -> KernelIndex {
    let t0 = Instant::now();
    let metas = scan_sessions(data_dir, fresh);
    let sessions_root = data_dir.join("sessions");
    let now_fp = current_fp(&sessions_root, &metas);
    let (data_bytes, cache_bytes) = measure_disk_stats(data_dir, &metas);

    let mut rows_by_sid: HashMap<String, Vec<IndexRow>> = HashMap::with_capacity(metas.len());
    let valid_sids: HashSet<&str> = metas.iter().map(|m| m.id.as_str()).collect();

    if let Some(old) = prev {
        if old.built {
            for m in &metas {
                let old_f = old.fp.get(&m.id).map(|s| s.as_str()).unwrap_or("");
                let cur_f = now_fp.get(&m.id).map(|s| s.as_str()).unwrap_or("0:0");
                if old_f == cur_f {
                    if let Some(rows) = old.rows_by_sid.get(&m.id) {
                        rows_by_sid.insert(m.id.clone(), rows.clone());
                        continue;
                    }
                }
                let idx_path = sessions_root.join(&m.id).join("index.jsonl");
                rows_by_sid.insert(m.id.clone(), read_index_jsonl(&idx_path));
            }
            let total_rows = rows_by_sid.values().map(|v| v.len()).sum();
            return KernelIndex {
                built: true,
                building: false,
                metas,
                rows_by_sid,
                fp: now_fp,
                total_rows,
                data_bytes,
                cache_bytes,
                last_build_ms: t0.elapsed().as_millis() as u64,
            };
        }
    }

    // 首次建库：先试读 _index.fp + _index.cache
    let cache_path = data_dir.join("_index.cache");
    let fp_path = data_dir.join("_index.fp");
    let mut loaded_from_cache: HashSet<String> = HashSet::new();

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
            let reader = BufReader::with_capacity(256 * 1024, cache_file);
            for line in reader.lines().map_while(Result::ok) {
                if line.is_empty() {
                    continue;
                }
                let mut parts = line.splitn(5, '\u{0001}');
                let Some(sid) = parts.next() else { continue };
                if !same_set.contains(sid) {
                    continue;
                }
                let seq = parts.next().and_then(|s| s.parse::<i64>().ok()).unwrap_or(0);
                let ts = parts.next().and_then(|s| s.parse::<i64>().ok()).unwrap_or(0);
                let kind = parts.next().unwrap_or("").to_string();
                let text = parts.next().unwrap_or("").to_string();
                let lower = text.to_lowercase();
                loaded_from_cache.insert(sid.to_string());
                rows_by_sid
                    .entry(sid.to_string())
                    .or_default()
                    .push(IndexRow { seq, t: ts, kind, text, lower });
            }
        }
    }

    for m in &metas {
        if loaded_from_cache.contains(&m.id) || rows_by_sid.contains_key(&m.id) {
            continue;
        }
        let idx_path = sessions_root.join(&m.id).join("index.jsonl");
        rows_by_sid.insert(m.id.clone(), read_index_jsonl(&idx_path));
    }

    let total_rows = rows_by_sid.values().map(|v| v.len()).sum();
    KernelIndex {
        built: true,
        building: false,
        metas,
        rows_by_sid,
        fp: now_fp,
        total_rows,
        data_bytes,
        cache_bytes,
        last_build_ms: t0.elapsed().as_millis() as u64,
    }
}

pub fn search_session(idx: &KernelIndex, sid: &str, q: &str, limit: usize) -> Vec<SearchHit> {
    let ql = q.trim().to_lowercase();
    if ql.is_empty() {
        return Vec::new();
    }
    let Some(rows) = idx.rows_by_sid.get(sid) else {
        return Vec::new();
    };
    let mut hits = Vec::new();
    for r in rows.iter().rev() {
        if r.lower.contains(&ql) {
            hits.push(SearchHit {
                session_id: sid.to_string(),
                seq: r.seq,
                t: r.t,
                kind: r.kind.clone(),
                text: r.text.clone(),
            });
            if hits.len() >= limit {
                break;
            }
        }
    }
    hits
}

pub fn search_all(idx: &KernelIndex, q: &str, limit: usize) -> Vec<SearchHit> {
    let ql = q.trim().to_lowercase();
    if ql.is_empty() {
        return Vec::new();
    }
    let mut hits = Vec::new();
    for m in &idx.metas {
        let Some(rows) = idx.rows_by_sid.get(&m.id) else { continue };
        for r in rows.iter().rev() {
            if r.lower.contains(&ql) {
                hits.push(SearchHit {
                    session_id: m.id.clone(),
                    seq: r.seq,
                    t: r.t,
                    kind: r.kind.clone(),
                    text: r.text.clone(),
                });
                if hits.len() >= limit {
                    return hits;
                }
            }
        }
    }
    hits
}

pub fn read_recent_frames(data_dir: &Path, sid: &str, limit: usize) -> Option<(Option<Value>, Vec<Value>)> {
    let fp = data_dir.join("sessions").join(sid).join("frames.jsonl");
    let mut f = File::open(&fp).ok()?;
    let size = f.metadata().ok()?.len();

    let (header_line, _, _) = read_first_line_with_stat(&fp)?;
    let header = serde_json::from_str::<Value>(&header_line).ok();

    if size <= 4 * 1024 * 1024 {
        f.seek(SeekFrom::Start(0)).ok()?;
        let reader = BufReader::new(f);
        let mut all = Vec::new();
        for line in reader.lines().map_while(Result::ok) {
            let t = line.trim();
            if t.is_empty() {
                continue;
            }
            if let Ok(v) = serde_json::from_str::<Value>(t) {
                all.push(v);
            }
        }
        let start = all.len().saturating_sub(limit);
        return Some((header, all.split_off(start)));
    }

    // 大文件从尾部按块读最后 4 MB，避免整份 347MB 塞进内存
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
