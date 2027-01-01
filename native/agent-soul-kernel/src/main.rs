mod aurabot_host;
mod aurabot_turn;
mod diagnose;
mod fs_sweep;
mod peer_probe;
mod store;
mod ternary_index;
mod tool_store;
mod turbo_proxy;

use axum::{
    extract::{DefaultBodyLimit, Path as AxumPath, Query, State},
    http::StatusCode,
    response::IntoResponse,
    routing::{get, post},
    Json, Router,
};
use diagnose::{diagnose_session_file, DiagnoseReport};
use fs_sweep::{sweep_directories, FsSweepRequest};
use parking_lot::{Mutex as SyncMutex, RwLock};
use peer_probe::{PeerProbeRequest, PeerProbeState, MAX_PEERS};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use store::{
    batch_open_frames, build_or_refresh_index, is_valid_session_id, read_frames, scan_sessions,
    search_rows, BatchOpenRequest, IndexRow, KernelIndex, SessionMeta,
};
use tokio::net::TcpListener;
use tokio::sync::Mutex as AsyncMutex;
use turbo_proxy::{
    TurboProxyManager, TurboProxyStartRequest, DEFAULT_SOUL_URL, DEFAULT_UPSTREAM_URL,
};

const DIAG_CACHE_MAX_ENTRIES: usize = 64;
const MAX_HTTP_BODY_BYTES: usize = 16 * 1024 * 1024;
const HTTP_REQUEST_TIMEOUT: Duration = Duration::from_secs(60);

/// Pure resolver for the kernel's bounded CPU thread cap.
/// - Default (unset / invalid env): `clamp(1, min(cores, 8))`
/// - Valid positive `AGENT_SOUL_KERNEL_MAX_THREADS`: `clamp(1, cores)`
pub(crate) fn resolve_max_threads(raw_env: Option<&str>, cores: usize) -> usize {
    let safe_cores = cores.max(1);
    if let Some(raw) = raw_env {
        if let Ok(parsed) = raw.trim().parse::<usize>() {
            if parsed >= 1 {
                return parsed.clamp(1, safe_cores);
            }
        }
    }
    safe_cores.clamp(1, 8)
}

/// Process-wide cached bounded thread cap (`AGENT_SOUL_KERNEL_MAX_THREADS` override supported).
pub(crate) fn kernel_max_threads() -> usize {
    static MAX_THREADS: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *MAX_THREADS.get_or_init(|| {
        let cores = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4);
        let raw = std::env::var("AGENT_SOUL_KERNEL_MAX_THREADS").ok();
        resolve_max_threads(raw.as_deref(), cores)
    })
}

#[derive(Clone)]
struct AppState {
    data_dir: PathBuf,
    soul_root: Option<PathBuf>,
    started_at: Instant,
    index: Arc<RwLock<KernelIndex>>,
    building: Arc<AtomicBool>,
    pending_pushes: Arc<SyncMutex<Vec<(String, IndexRow)>>>,
    build_lock: Arc<AsyncMutex<()>>,
    diag_cache: Arc<RwLock<DiagCache>>,
    diag_inflight: Arc<SyncMutex<HashSet<String>>>,
    soul_cache: Arc<RwLock<Option<CachedSoul>>>,
    soul_scanning: Arc<AtomicBool>,
    peer_probe: PeerProbeState,
    turbo_proxy: TurboProxyManager,
    aurabot: aurabot_host::AurabotRuntimeState,
    ternary: Arc<ternary_index::TernaryIndexManager>,
    shutdown_tx: tokio::sync::watch::Sender<bool>,
}

#[derive(Clone)]
struct CachedDiagnose {
    at: Instant,
    last_access: u64,
    report: DiagnoseReport,
}

struct DiagCache {
    max_entries: usize,
    tick: u64,
    entries: HashMap<String, CachedDiagnose>,
}

impl DiagCache {
    fn new(max_entries: usize) -> Self {
        Self {
            max_entries: max_entries.max(1),
            tick: 0,
            entries: HashMap::new(),
        }
    }

    fn get(&mut self, sid: &str) -> Option<(Instant, DiagnoseReport)> {
        self.tick = self.tick.wrapping_add(1);
        let tick = self.tick;
        let entry = self.entries.get_mut(sid)?;
        entry.last_access = tick;
        Some((entry.at, entry.report.clone()))
    }

    fn insert(&mut self, sid: String, report: DiagnoseReport) {
        self.tick = self.tick.wrapping_add(1);
        let tick = self.tick;
        self.entries.insert(
            sid,
            CachedDiagnose {
                at: Instant::now(),
                last_access: tick,
                report,
            },
        );
        while self.entries.len() > self.max_entries {
            if let Some(evict_key) = self
                .entries
                .iter()
                .min_by_key(|(_, v)| v.last_access)
                .map(|(k, _)| k.clone())
            {
                self.entries.remove(&evict_key);
            } else {
                break;
            }
        }
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.entries.len()
    }

    #[cfg(test)]
    fn contains(&self, sid: &str) -> bool {
        self.entries.contains_key(sid)
    }
}

/// RAII guard ensuring `diag_inflight` entry is always released on exit, timeout, or panic.
struct InflightGuard {
    inflight: Arc<SyncMutex<HashSet<String>>>,
    sid: String,
}

impl InflightGuard {
    fn try_acquire(inflight: Arc<SyncMutex<HashSet<String>>>, sid: String) -> Option<Self> {
        let mut set = inflight.lock();
        if !set.insert(sid.clone()) {
            return None;
        }
        drop(set);
        Some(Self { inflight, sid })
    }
}

impl Drop for InflightGuard {
    fn drop(&mut self) {
        self.inflight.lock().remove(&self.sid);
    }
}

/// RAII guard ensuring `building` atomic flag always resets even on cancellation or panic.
struct BuildingGuard {
    flag: Arc<AtomicBool>,
}

impl Drop for BuildingGuard {
    fn drop(&mut self) {
        self.flag.store(false, Ordering::Release);
    }
}

#[derive(Clone, Serialize)]
struct CachedSoul {
    #[serde(skip)]
    at: Instant,
    root: String,
    files: usize,
    bytes: u64,
    mb: String,
    #[serde(rename = "tookMs")]
    took_ms: u64,
}

#[cfg(windows)]
#[repr(C)]
struct ProcessMemoryCounters {
    cb: u32,
    page_fault_count: u32,
    peak_working_set_size: usize,
    working_set_size: usize,
    quota_peak_paged_pool_usage: usize,
    quota_paged_pool_usage: usize,
    quota_peak_non_paged_pool_usage: usize,
    quota_non_paged_pool_usage: usize,
    pagefile_usage: usize,
    peak_pagefile_usage: usize,
}

#[cfg(windows)]
extern "system" {
    fn GetCurrentProcess() -> *mut core::ffi::c_void;
    fn K32GetProcessMemoryInfo(
        process: *mut core::ffi::c_void,
        ppsmemcounters: *mut ProcessMemoryCounters,
        cb: u32,
    ) -> i32;
}

pub(crate) fn current_rss_mb() -> u64 {
    #[cfg(windows)]
    unsafe {
        let mut c = std::mem::zeroed::<ProcessMemoryCounters>();
        c.cb = std::mem::size_of::<ProcessMemoryCounters>() as u32;
        if K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) != 0 {
            return (c.working_set_size as u64) / 1048576;
        }
    }
    #[cfg(target_os = "linux")]
    {
        if let Ok(raw) = fs::read_to_string("/proc/self/statm") {
            if let Some(pages) = raw
                .split_whitespace()
                .nth(1)
                .and_then(|s| s.parse::<u64>().ok())
            {
                return (pages * 4096) / 1048576;
            }
        }
    }
    0
}

fn scan_soul_dir(root: &Path) -> CachedSoul {
    let t0 = Instant::now();
    let skip_dirs = [
        "node_modules",
        ".git",
        "data",
        "_bak",
        "_backup",
        "_backups",
        ".cache",
        "dist",
        "build",
    ];
    let ok_exts = [
        "md", "markdown", "txt", "json", "jsonl", "mjs", "cjs", "js", "ts", "tsx", "html", "css",
        "yml", "yaml", "ps1", "cmd", "py", "toml", "ini",
    ];
    let max_bytes = 512 * 1024u64;
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    let mut files = 0usize;
    let mut bytes = 0u64;

    while let Some((dir, depth)) = stack.pop() {
        if depth > 8 {
            continue;
        }
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name_s = name.to_string_lossy();
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_dir() {
                if skip_dirs.iter().any(|s| *s == name_s) {
                    continue;
                }
                stack.push((entry.path(), depth + 1));
            } else if ft.is_file() {
                let Some(ext) = entry
                    .path()
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.to_ascii_lowercase())
                else {
                    continue;
                };
                if !ok_exts.iter().any(|x| *x == ext) {
                    continue;
                }
                if let Ok(m) = entry.metadata() {
                    if m.len() <= max_bytes {
                        files += 1;
                        bytes += m.len();
                    }
                }
            }
        }
    }
    CachedSoul {
        at: Instant::now(),
        root: root.to_string_lossy().to_string(),
        files,
        bytes,
        mb: format!("{:.1}", bytes as f64 / 1048576.0),
        took_ms: t0.elapsed().as_millis() as u64,
    }
}

async fn refresh_soul_cache(st: &AppState, root: PathBuf) -> Option<CachedSoul> {
    let scanned = tokio::task::spawn_blocking(move || scan_soul_dir(&root)).await;
    if let Ok(res) = scanned {
        *st.soul_cache.write() = Some(res.clone());
        Some(res)
    } else {
        None
    }
}

fn trigger_soul_cache_bg(st: AppState, root: PathBuf) {
    if st
        .soul_scanning
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }
    tokio::spawn(async move {
        let _guard = BuildingGuard {
            flag: st.soul_scanning.clone(),
        };
        let _ = refresh_soul_cache(&st, root).await;
    });
}

async fn ensure_index(state: &AppState, fresh: bool) {
    let should_build = {
        let idx = state.index.read();
        fresh || !idx.built
    };
    if !should_build {
        return;
    }
    let _guard = state.build_lock.lock().await;
    let prev_snap = {
        let idx = state.index.write();
        if !fresh && idx.built {
            return;
        }
        // Mark `building = true` under the index write lock so any concurrent push_row
        // either landed in `prev_snap` or will be captured in `pending_pushes`.
        state.building.store(true, Ordering::Release);
        idx.snapshot_for_refresh()
    };
    let _building_guard = BuildingGuard {
        flag: state.building.clone(),
    };

    let data_dir = state.data_dir.clone();
    let built = tokio::task::spawn_blocking(move || {
        build_or_refresh_index(&data_dir, prev_snap.as_ref(), fresh)
    })
    .await;

    if let Ok(mut new_idx) = built {
        // Lock ordering invariant: always acquire `index` before `pending_pushes`.
        let mut idx_w = state.index.write();
        let pending = {
            let mut q = state.pending_pushes.lock();
            std::mem::take(&mut *q)
        };
        new_idx.merge_pending(pending);
        *idx_w = new_idx;
        state.building.store(false, Ordering::Release);
    }
}

async fn health(State(st): State<AppState>) -> Json<Value> {
    let building = st.building.load(Ordering::Acquire);
    let (built, total_rows, sessions, data_bytes, cache_bytes, last_build_ms) = {
        let idx = st.index.read();
        (
            idx.built,
            idx.total_rows,
            idx.metas.len(),
            idx.data_bytes,
            idx.cache_bytes,
            idx.last_build_ms,
        )
    };
    Json(json!({
        "ok": true,
        "engine": "rust",
        "version": env!("CARGO_PKG_VERSION"),
        "features": ["index", "search-2gram", "diagnose-stream", "peer-probe", "dsh-turbo-proxy", "fs-sweep", "aurabot-rust-v2.5", "echo-ternary-t0"],
        "pid": std::process::id(),
        "uptimeMs": st.started_at.elapsed().as_millis() as u64,
        "rssMB": current_rss_mb(),
        "indexBuilt": built,
        "indexBuilding": building,
        "indexRows": total_rows,
        "sessions": sessions,
        "dataBytes": data_bytes,
        "cacheBytes": cache_bytes,
        "lastBuildMs": last_build_ms,
        "aurabot": st.aurabot.health_probe(),
    }))
}

#[derive(Deserialize)]
struct OverviewQuery {
    fresh: Option<String>,
}

async fn overview(State(st): State<AppState>, Query(q): Query<OverviewQuery>) -> Json<Value> {
    let t0 = Instant::now();
    let fresh = q.fresh.as_deref() == Some("1");
    let data_dir = st.data_dir.clone();

    if fresh {
        ensure_index(&st, true).await;
    } else {
        let built = st.index.read().built;
        if !built {
            let st_bg = st.clone();
            tokio::spawn(async move {
                ensure_index(&st_bg, false).await;
            });
        }
    }

    // Read snapshot from index and immediately release the read lock before any CPU search or disk IO.
    let (built, sessions_cnt_idx, index_rows, data_bytes_idx, cache_bytes_idx, probe_target) = {
        let idx = st.index.read();
        let probe = if idx.built {
            idx.metas.first().and_then(|first| {
                idx.rows_by_sid
                    .get(&first.id)
                    .map(|rows| (first.id.clone(), Arc::clone(rows)))
            })
        } else {
            None
        };
        (
            idx.built,
            idx.metas.len(),
            idx.total_rows,
            idx.data_bytes,
            idx.cache_bytes,
            probe,
        )
    };

    let (sessions_cnt, data_bytes, cache_bytes, search_ms, search_hits) = if built {
        let (sms, shits) = if let Some((sid, rows)) = probe_target {
            let res = tokio::task::spawn_blocking(move || {
                let ts = Instant::now();
                let h = search_rows(&sid, rows.as_slice(), "会话", 5000).len();
                (ts.elapsed().as_millis() as u64, h)
            })
            .await;
            match res {
                Ok((ms, h)) => (Some(ms), h),
                Err(_) => (None, 0),
            }
        } else {
            (None, 0)
        };
        (
            sessions_cnt_idx,
            data_bytes_idx,
            cache_bytes_idx,
            sms,
            shits,
        )
    } else {
        // Never perform disk scanning while holding the index read lock.
        let disk_stats = tokio::task::spawn_blocking(move || {
            let metas = scan_sessions(&data_dir, false);
            let (db, cb) = store::measure_disk_stats(&data_dir, &metas);
            (metas.len(), db, cb)
        })
        .await
        .unwrap_or((0, 0, 0));
        (disk_stats.0, disk_stats.1, disk_stats.2, None, 0usize)
    };

    // Soul directory scan cache (also never holds index lock; refreshes via spawn_blocking).
    let soul_snapshot = if let Some(root) = st.soul_root.clone() {
        let cached = st.soul_cache.read().clone();
        if fresh {
            refresh_soul_cache(&st, root).await.or(cached)
        } else {
            let need_refresh = match &cached {
                Some(hit) => hit.at.elapsed() > Duration::from_secs(30),
                None => true,
            };
            if need_refresh {
                trigger_soul_cache_bg(st.clone(), root);
            }
            cached
        }
    } else {
        st.soul_cache.read().clone()
    };

    let building = st.building.load(Ordering::Acquire);

    Json(json!({
        "ok": true,
        "engine": "rust",
        "sessions": sessions_cnt,
        "indexRows": index_rows,
        "indexBuilt": built,
        "indexBuilding": building,
        "dataBytes": data_bytes,
        "cacheBytes": cache_bytes,
        "dataMB": ((data_bytes as f64 / 1048576.0) * 10.0).round() / 10.0,
        "cacheMB": ((cache_bytes as f64 / 1048576.0) * 10.0).round() / 10.0,
        "searchMs": search_ms,
        "searchHits": search_hits,
        "rssMB": current_rss_mb(),
        "soul": soul_snapshot,
        "tookMs": t0.elapsed().as_millis() as u64,
    }))
}

#[derive(Deserialize)]
struct SearchQuery {
    q: Option<String>,
    session: Option<String>,
    limit: Option<usize>,
}

async fn search_handler(State(st): State<AppState>, Query(q): Query<SearchQuery>) -> Json<Value> {
    let t0 = Instant::now();
    let needle = q.q.unwrap_or_default();
    if needle.trim().is_empty() {
        return Json(json!({ "ok": true, "engine": "rust", "hits": [], "tookMs": 0 }));
    }
    ensure_index(&st, false).await;
    let lim = q.limit.unwrap_or(100).clamp(1, 500);
    let hits = if let Some(sid) = q.session.filter(|s| !s.is_empty()) {
        let rows_opt = st.index.read().rows_by_sid.get(&sid).cloned();
        match rows_opt {
            Some(rows) => tokio::task::spawn_blocking(move || {
                search_rows(&sid, rows.as_slice(), &needle, lim)
            })
            .await
            .unwrap_or_default(),
            None => Vec::new(),
        }
    } else {
        let (snapshot, total_rows) = {
            let idx = st.index.read();
            (idx.search_snapshot(), idx.total_rows)
        };
        tokio::task::spawn_blocking(move || {
            store::search_all_from_snapshot(&snapshot, total_rows, &needle, lim)
        })
        .await
        .unwrap_or_default()
    };
    Json(json!({
        "ok": true,
        "engine": "rust",
        "hits": hits,
        "tookMs": t0.elapsed().as_millis() as u64,
    }))
}

#[derive(Deserialize)]
struct SessionSearchQuery {
    q: Option<String>,
    limit: Option<usize>,
}

async fn session_search_handler(
    State(st): State<AppState>,
    AxumPath(sid): AxumPath<String>,
    Query(q): Query<SessionSearchQuery>,
) -> impl IntoResponse {
    if !is_valid_session_id(&sid) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "invalid session id" })),
        );
    }
    let t0 = Instant::now();
    let needle = q.q.unwrap_or_default();
    if needle.trim().is_empty() {
        return (
            StatusCode::OK,
            Json(json!({ "ok": true, "engine": "rust", "hits": [], "tookMs": 0 })),
        );
    }
    ensure_index(&st, false).await;
    let lim = q.limit.unwrap_or(100).clamp(1, 500);
    let rows_opt = st.index.read().rows_by_sid.get(&sid).cloned();
    let hits = match rows_opt {
        Some(rows) => tokio::task::spawn_blocking(move || {
            search_rows(&sid, rows.as_slice(), &needle, lim)
        })
        .await
        .unwrap_or_default(),
        None => Vec::new(),
    };
    (
        StatusCode::OK,
        Json(json!({
            "ok": true,
            "engine": "rust",
            "hits": hits,
            "tookMs": t0.elapsed().as_millis() as u64,
        })),
    )
}

#[derive(Deserialize)]
struct SessionsQuery {
    fresh: Option<String>,
    limit: Option<usize>,
    offset: Option<usize>,
}

async fn sessions_handler(
    State(st): State<AppState>,
    Query(q): Query<SessionsQuery>,
) -> Json<Value> {
    let t0 = Instant::now();
    let fresh = q.fresh.as_deref() == Some("1");
    let metas: Vec<SessionMeta> = if !fresh {
        let cached_opt = {
            let idx = st.index.read();
            if idx.built {
                Some(idx.metas.clone())
            } else {
                None
            }
        };
        if let Some(m) = cached_opt {
            m
        } else {
            let data_dir = st.data_dir.clone();
            tokio::task::spawn_blocking(move || scan_sessions(&data_dir, false))
                .await
                .unwrap_or_default()
        }
    } else {
        let data_dir = st.data_dir.clone();
        tokio::task::spawn_blocking(move || scan_sessions(&data_dir, true))
            .await
            .unwrap_or_default()
    };

    let total = metas.len();
    let offset = q.offset.unwrap_or(0).min(total);
    let slice: Vec<SessionMeta> = match q.limit {
        Some(lim) => metas.into_iter().skip(offset).take(lim).collect(),
        None => metas.into_iter().skip(offset).collect(),
    };

    Json(json!({
        "ok": true,
        "engine": "rust",
        "total": total,
        "offset": offset,
        "sessions": slice,
        "tookMs": t0.elapsed().as_millis() as u64,
    }))
}

#[derive(Deserialize)]
struct FramesQuery {
    limit: Option<usize>,
    tail: Option<String>,
}

async fn session_frames_handler(
    State(st): State<AppState>,
    AxumPath(sid): AxumPath<String>,
    Query(q): Query<FramesQuery>,
) -> impl IntoResponse {
    if !is_valid_session_id(&sid) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "invalid session id" })),
        );
    }

    let (tail, lim) = match q.tail.as_deref() {
        Some("0") | Some("false") => (false, q.limit.unwrap_or(60).clamp(1, 2000)),
        Some(val) => {
            if let Ok(n) = val.parse::<usize>() {
                let effective = q.limit.unwrap_or(n).clamp(1, 2000);
                (true, effective)
            } else {
                (true, q.limit.unwrap_or(60).clamp(1, 2000))
            }
        }
        None => (true, q.limit.unwrap_or(60).clamp(1, 2000)),
    };

    let data_dir = st.data_dir.clone();
    let sid_clone = sid.clone();
    let res =
        tokio::task::spawn_blocking(move || read_frames(&data_dir, &sid_clone, lim, tail)).await;
    match res {
        Ok(Some((header, frames))) => (
            StatusCode::OK,
            Json(json!({ "ok": true, "engine": "rust", "header": header, "frames": frames })),
        ),
        _ => (
            StatusCode::NOT_FOUND,
            Json(json!({ "ok": false, "error": "会话不存在" })),
        ),
    }
}

#[derive(Deserialize)]
struct PushRowPayload {
    #[serde(rename = "sessionId")]
    session_id: String,
    row: PushRowItem,
}

#[derive(Deserialize)]
struct PushRowItem {
    seq: i64,
    t: Option<i64>,
    #[serde(rename = "type")]
    kind: String,
    text: String,
}

async fn batch_open_handler(
    State(st): State<AppState>,
    Json(payload): Json<BatchOpenRequest>,
) -> impl IntoResponse {
    if payload.items.len() > store::BATCH_OPEN_MAX_ITEMS {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({
                "ok": false,
                "error": "BATCH_TOO_LARGE",
                "maxItems": store::BATCH_OPEN_MAX_ITEMS,
                "requested": payload.items.len(),
            })),
        );
    }
    let data_dir = st.data_dir.clone();
    let items = payload.items;
    let max_bytes = payload.max_bytes;
    match tokio::task::spawn_blocking(move || batch_open_frames(&data_dir, &items, max_bytes)).await
    {
        Ok(Ok(resp)) => (StatusCode::OK, Json(json!(resp))),
        Ok(Err((code, msg))) => (
            StatusCode::BAD_REQUEST,
            Json(json!({
                "ok": false,
                "error": code,
                "detail": msg,
            })),
        ),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({
                "ok": false,
                "error": format!("batch_open join error: {}", e),
            })),
        ),
    }
}

async fn push_row_handler(
    State(st): State<AppState>,
    Json(payload): Json<PushRowPayload>,
) -> impl IntoResponse {
    if !is_valid_session_id(&payload.session_id) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "invalid session id" })),
        );
    }
    let row = IndexRow::new(
        payload.row.seq,
        payload.row.t.unwrap_or(0),
        payload.row.kind,
        payload.row.text,
    );

    // Lock ordering invariant: always acquire `index` before `pending_pushes`.
    let mut idx = st.index.write();
    let is_building = st.building.load(Ordering::Acquire);
    let mut queued = false;
    let mut inserted = false;

    if is_building || !idx.built {
        st.pending_pushes
            .lock()
            .push((payload.session_id.clone(), row.clone()));
        queued = true;
    }
    if idx.built {
        inserted = idx.merge_row(&payload.session_id, row);
    }

    (
        StatusCode::OK,
        Json(json!({
            "ok": true,
            "queued": queued,
            "inserted": inserted,
        })),
    )
}

#[derive(Deserialize)]
struct DiagnoseQuery {
    session: Option<String>,
    kind: Option<String>,
    limit: Option<usize>,
    cached: Option<String>,
}

async fn run_diagnose_request(
    st: AppState,
    want_session: Option<String>,
    want_kind: Option<String>,
    limit: usize,
    want_cached: bool,
) -> Json<Value> {
    let t0 = Instant::now();
    let target_sid = if let Some(want) = want_session.filter(|s| !s.is_empty()) {
        if !is_valid_session_id(&want) {
            return Json(json!({ "ok": false, "error": "invalid session id" }));
        }
        let direct = st
            .data_dir
            .join("sessions")
            .join(&want)
            .join("frames.jsonl");
        if direct.is_file() {
            Some(want)
        } else {
            let data_dir = st.data_dir.clone();
            let metas = tokio::task::spawn_blocking(move || scan_sessions(&data_dir, false))
                .await
                .unwrap_or_default();
            metas
                .iter()
                .find(|m| m.id == want)
                .or_else(|| metas.iter().find(|m| m.id.contains(&want)))
                .map(|m| m.id.clone())
        }
    } else {
        let from_idx = st.index.read().metas.first().map(|m| m.id.clone());
        if from_idx.is_some() {
            from_idx
        } else {
            let data_dir = st.data_dir.clone();
            let metas = tokio::task::spawn_blocking(move || scan_sessions(&data_dir, false))
                .await
                .unwrap_or_default();
            metas.first().map(|m| m.id.clone())
        }
    };

    let Some(sid) = target_sid else {
        return Json(json!({ "ok": false, "error": "没有会话" }));
    };

    let ttl = Duration::from_secs(600);
    if want_cached {
        let hit = st.diag_cache.write().get(&sid);
        if let Some((at, report)) = hit {
            let stale = at.elapsed() > ttl;
            if stale {
                let st_bg = st.clone();
                let sid_bg = sid.clone();
                tokio::spawn(async move {
                    run_diagnose_bg(st_bg, sid_bg).await;
                });
            }
            return format_diagnose_response(
                &sid,
                &report,
                want_kind.as_deref(),
                limit,
                true,
                stale,
                t0.elapsed().as_millis() as u64,
            );
        }

        // Cold cache: spawn background scan and wait up to 250ms so small sessions return immediately
        // while huge sessions never block /api/organs.
        let st_bg = st.clone();
        let sid_bg = sid.clone();
        let handle = tokio::spawn(async move { run_diagnose_bg(st_bg, sid_bg).await });
        match tokio::time::timeout(Duration::from_millis(250), handle).await {
            Ok(Ok(Some(rep))) => {
                return format_diagnose_response(
                    &sid,
                    &rep,
                    want_kind.as_deref(),
                    limit,
                    false,
                    false,
                    t0.elapsed().as_millis() as u64,
                );
            }
            _ => {
                return Json(json!({
                    "ok": true,
                    "engine": "rust",
                    "pending": true,
                    "session": sid,
                    "frames": 0,
                    "total": 0,
                    "byKind": {},
                    "items": [],
                    "note": "Rust 后台诊断扫描中（稍后自动刷新）",
                    "tookMs": t0.elapsed().as_millis() as u64,
                }));
            }
        }
    }

    let frames_path = st.data_dir.join("sessions").join(&sid).join("frames.jsonl");
    let res = tokio::task::spawn_blocking(move || diagnose_session_file(&frames_path)).await;
    match res {
        Ok(Ok(rep)) => {
            st.diag_cache.write().insert(sid.clone(), rep.clone());
            format_diagnose_response(
                &sid,
                &rep,
                want_kind.as_deref(),
                limit,
                false,
                false,
                t0.elapsed().as_millis() as u64,
            )
        }
        Ok(Err(err)) => Json(json!({ "ok": false, "error": err })),
        Err(e) => Json(json!({ "ok": false, "error": e.to_string() })),
    }
}

async fn diagnose_handler(
    State(st): State<AppState>,
    Query(q): Query<DiagnoseQuery>,
) -> Json<Value> {
    run_diagnose_request(
        st,
        q.session,
        q.kind,
        q.limit.unwrap_or(30),
        q.cached.as_deref() == Some("1"),
    )
    .await
}

async fn diagnose_by_id_handler(
    State(st): State<AppState>,
    AxumPath(sid): AxumPath<String>,
    Query(q): Query<DiagnoseQuery>,
) -> impl IntoResponse {
    if !is_valid_session_id(&sid) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "invalid session id" })),
        );
    }
    let resp = run_diagnose_request(
        st,
        Some(sid),
        q.kind,
        q.limit.unwrap_or(30),
        q.cached.as_deref() == Some("1"),
    )
    .await;
    (StatusCode::OK, resp)
}

async fn run_diagnose_bg(st: AppState, sid: String) -> Option<DiagnoseReport> {
    let _inflight_guard = InflightGuard::try_acquire(st.diag_inflight.clone(), sid.clone())?;
    let frames_path = st.data_dir.join("sessions").join(&sid).join("frames.jsonl");
    let res = tokio::task::spawn_blocking(move || diagnose_session_file(&frames_path)).await;
    match res {
        Ok(Ok(rep)) => {
            st.diag_cache.write().insert(sid, rep.clone());
            Some(rep)
        }
        _ => None,
    }
}

fn format_diagnose_response(
    sid: &str,
    rep: &DiagnoseReport,
    want_kind: Option<&str>,
    limit: usize,
    cached: bool,
    stale: bool,
    took_ms: u64,
) -> Json<Value> {
    let lim = limit.clamp(1, 200);
    let filtered: Vec<_> = rep
        .candidates
        .iter()
        .filter(|c| {
            want_kind
                .filter(|k| !k.is_empty())
                .map(|k| c.kind == k)
                .unwrap_or(true)
        })
        .collect();
    let total = filtered.len();
    let items: Vec<_> = filtered.into_iter().take(lim).cloned().collect();
    Json(json!({
        "ok": true,
        "engine": "rust",
        "pending": false,
        "cached": cached,
        "stale": stale,
        "session": sid,
        "frames": rep.frames,
        "total": total,
        "byKind": rep.stats.by_kind,
        "note": "这些是「值得看一眼的段落」，不是判决。点门牌会去 memq open 看原文 —— 要删要留由人定。",
        "items": items,
        "tookMs": took_ms,
    }))
}

#[derive(Deserialize)]
struct SoulQuery {
    root: Option<String>,
    ttl: Option<u64>,
}

async fn soul_scan_handler(State(st): State<AppState>, Query(q): Query<SoulQuery>) -> Json<Value> {
    let target = q
        .root
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .or_else(|| st.soul_root.clone());
    let Some(root) = target else {
        return Json(json!({ "ok": false, "error": "soul root unconfigured" }));
    };
    let ttl = Duration::from_millis(q.ttl.unwrap_or(5000));
    {
        let c = st.soul_cache.read();
        if let Some(hit) = c.as_ref() {
            if hit.root == root.to_string_lossy() && hit.at.elapsed() <= ttl {
                return Json(json!({ "ok": true, "engine": "rust", "cached": true, "data": hit }));
            }
        }
    }
    match refresh_soul_cache(&st, root).await {
        Some(res) => Json(json!({ "ok": true, "engine": "rust", "cached": false, "data": res })),
        None => Json(json!({ "ok": false, "error": "soul scan task failed" })),
    }
}

async fn peer_status_handler(State(st): State<AppState>) -> Json<Value> {
    let peers = st.peer_probe.snapshot();
    Json(json!({
        "ok": true,
        "engine": "rust",
        "count": peers.len(),
        "maxPeers": MAX_PEERS,
        "peers": peers,
    }))
}

async fn peer_probe_handler(
    State(st): State<AppState>,
    Json(payload): Json<PeerProbeRequest>,
) -> impl IntoResponse {
    match st
        .peer_probe
        .probe(payload.id, &payload.url, payload.timeout_ms)
        .await
    {
        Ok(peer) => (
            StatusCode::OK,
            Json(json!({
                "ok": true,
                "engine": "rust",
                "peer": peer,
            })),
        ),
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(json!({
                "ok": false,
                "error": err,
            })),
        ),
    }
}

async fn dsh_proxy_start_handler(
    State(st): State<AppState>,
    Json(payload): Json<TurboProxyStartRequest>,
) -> impl IntoResponse {
    let listen_port = payload.listen_port.unwrap_or(0);
    let upstream_url = payload
        .upstream_url
        .as_deref()
        .unwrap_or(DEFAULT_UPSTREAM_URL);
    match st
        .turbo_proxy
        .start(listen_port, upstream_url, payload.soul_url.as_deref())
        .await
    {
        Ok(status) => (
            StatusCode::OK,
            Json(json!({
                "ok": true,
                "engine": "rust",
                "running": status.running,
                "listenPort": status.listen_port,
                "upstreamUrl": status.upstream_url,
                "soulUrl": status.soul_url,
                "upstreamOnline": status.upstream_online,
                "cacheEntries": status.cache_entries,
                "cacheBytes": status.cache_bytes,
                "cacheHits": status.cache_hits,
                "proxiedRequests": status.proxied_requests,
                "coldStartServed": status.cold_start_served,
            })),
        ),
        Err(err) => {
            let code = if err.starts_with("invalid ") {
                StatusCode::BAD_REQUEST
            } else {
                StatusCode::CONFLICT
            };
            (code, Json(json!({ "ok": false, "error": err })))
        }
    }
}

async fn dsh_proxy_stop_handler(State(st): State<AppState>) -> Json<Value> {
    let status = st.turbo_proxy.stop().await;
    Json(json!({
        "ok": true,
        "engine": "rust",
        "running": status.running,
        "listenPort": status.listen_port,
        "upstreamUrl": status.upstream_url,
        "soulUrl": status.soul_url,
        "upstreamOnline": status.upstream_online,
        "cacheEntries": status.cache_entries,
        "cacheBytes": status.cache_bytes,
        "cacheHits": status.cache_hits,
        "proxiedRequests": status.proxied_requests,
        "coldStartServed": status.cold_start_served,
    }))
}

async fn dsh_proxy_status_handler(State(st): State<AppState>) -> Json<Value> {
    let status = st.turbo_proxy.status();
    Json(json!({
        "ok": true,
        "engine": "rust",
        "running": status.running,
        "listenPort": status.listen_port,
        "upstreamUrl": status.upstream_url,
        "soulUrl": status.soul_url,
        "upstreamOnline": status.upstream_online,
        "cacheEntries": status.cache_entries,
        "cacheBytes": status.cache_bytes,
        "cacheHits": status.cache_hits,
        "proxiedRequests": status.proxied_requests,
        "coldStartServed": status.cold_start_served,
    }))
}

async fn dsh_proxy_purge_handler(State(st): State<AppState>) -> Json<Value> {
    let (purged_entries, purged_bytes) = st.turbo_proxy.purge();
    Json(json!({
        "ok": true,
        "engine": "rust",
        "purgedEntries": purged_entries,
        "purgedBytes": purged_bytes,
        "cacheEntries": 0,
        "cacheBytes": 0,
    }))
}

async fn fs_sweep_handler(Json(payload): Json<FsSweepRequest>) -> impl IntoResponse {
    match sweep_directories(payload).await {
        Ok(resp) => (StatusCode::OK, Json(json!(resp))),
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": err })),
        ),
    }
}

async fn aurabot_kernel_status_handler(State(st): State<AppState>) -> Json<Value> {
    Json(st.aurabot.status_summary())
}

async fn aurabot_kernel_draw_handler(
    State(st): State<AppState>,
    Json(payload): Json<aurabot_turn::InternalDrawToolRequest>,
) -> impl IntoResponse {
    match aurabot_turn::execute_internal_draw_tool(&st.aurabot, payload).await {
        Ok(val) => (StatusCode::OK, Json(val)),
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": err })),
        ),
    }
}

async fn shutdown_handler(State(st): State<AppState>) -> Json<Value> {
    let _ = st.shutdown_tx.send(true);
    Json(json!({ "ok": true, "shuttingDown": true }))
}

/// 浏览器发来的跨站写请求一律拒绝（CSRF 兜底）。
///
/// ★ 内核只绑 127.0.0.1、没有 token，`POST /kernel/shutdown`、`/aurabot/api/logs/clear` 这类不带请求体的 POST
///   任何网页都能用简单请求（form / no-cors fetch）打过来。浏览器发跨站 POST 必带 `Origin`，伪造不了；
///   Core（Node fetch）和桌面端的 HTTP 客户端不带 `Origin`，所以：写方法上带了非本机回环的 Origin 就 403。
async fn reject_cross_site_writes(
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    let m = req.method();
    let is_write = !(m == axum::http::Method::GET
        || m == axum::http::Method::HEAD
        || m == axum::http::Method::OPTIONS);
    if is_write {
        if let Some(origin) = req.headers().get(axum::http::header::ORIGIN) {
            if !origin.to_str().map(is_loopback_origin).unwrap_or(false) {
                return (
                    axum::http::StatusCode::FORBIDDEN,
                    Json(json!({ "ok": false, "error": "CROSS_SITE_FORBIDDEN", "hint": "内核的写接口不接受来自网页的跨站请求" })),
                )
                    .into_response();
            }
        }
    }
    next.run(req).await
}

/// `http(s)://127.0.0.1[:port]`、`localhost`、`[::1]` 算本机；`null`（沙箱 iframe、file://）和其他一律不算。
fn is_loopback_origin(origin: &str) -> bool {
    let Some(rest) = origin
        .strip_prefix("http://")
        .or_else(|| origin.strip_prefix("https://"))
    else {
        return false;
    };
    let host = if let Some(v6) = rest.strip_prefix('[') {
        v6.split(']')
            .next()
            .map(|h| format!("[{h}]"))
            .unwrap_or_default()
    } else {
        rest.split([':', '/'])
            .next()
            .unwrap_or("")
            .to_ascii_lowercase()
    };
    matches!(host.as_str(), "127.0.0.1" | "localhost" | "[::1]")
}

async fn aurabot_reload_hook(
    State(aurabot): State<aurabot_host::AurabotRuntimeState>,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    let m = req.method().clone();
    let path = req.uri().path().to_string();
    let is_reload_write = matches!(
        m,
        axum::http::Method::POST | axum::http::Method::PUT | axum::http::Method::PATCH
    ) && matches!(
        path.as_str(),
        "/aurabot/api/config"
            | "/aurabot/api/save"
            | "/aurabot/api/reload"
            | "/aurabot/api/modules/reload"
            | "/aurabot/api/personas"
            | "/aurabot/api/groups/policy"
            | "/aurabot/api/title-filter"
            | "/kernel/aurabot/api/config"
            | "/kernel/aurabot/api/save"
            | "/kernel/aurabot/api/reload"
            | "/kernel/aurabot/api/modules/reload"
            | "/kernel/aurabot/api/personas"
            | "/kernel/aurabot/api/groups/policy"
            | "/kernel/aurabot/api/title-filter"
    );
    let resp = next.run(req).await;
    if is_reload_write && resp.status().is_success() {
        aurabot.notify_config_changed();
    }
    resp
}

async fn echo_ternary_search_handler(
    State(st): State<AppState>,
    body: axum::body::Bytes,
) -> (StatusCode, Json<Value>) {
    let (meta, query) = match ternary_index::decode_search_frame(&body) {
        Ok(v) => v,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "ok": false, "error": e })),
            );
        }
    };
    if let Err(e) = ternary_index::validate_sqlite_file_path(&meta.db_path) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": e })),
        );
    }
    if let Some(vp) = meta.vec_db_path.as_deref().filter(|s| !s.trim().is_empty()) {
        if let Err(e) = ternary_index::validate_sqlite_file_path(vp) {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "ok": false, "error": e })),
            );
        }
    }
    if let Some(ld) = meta.library_dir.as_deref().filter(|s| !s.trim().is_empty()) {
        if let Err(e) = ternary_index::validate_library_dir(ld) {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "ok": false, "error": e })),
            );
        }
    }
    let mgr = st.ternary.clone();
    match tokio::task::spawn_blocking(move || mgr.search(&meta, &query)).await {
        Ok(Ok(ternary_index::SearchOutcome::Ready(out))) => {
            let mut val = serde_json::to_value(out).unwrap_or_else(|_| json!({}));
            if let Some(obj) = val.as_object_mut() {
                obj.insert("ok".into(), Value::Bool(true));
                obj.insert("ready".into(), Value::Bool(true));
            }
            (StatusCode::OK, Json(val))
        }
        Ok(Ok(ternary_index::SearchOutcome::Warming { reason })) => (
            StatusCode::OK,
            Json(json!({
                "ok": true,
                "ready": false,
                "warming": true,
                "reason": reason,
            })),
        ),
        Ok(Err(e)) => (
            StatusCode::OK,
            Json(json!({
                "ok": false,
                "ready": false,
                "error": e,
            })),
        ),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({
                "ok": false,
                "error": format!("ternary search task join error: {}", e),
            })),
        ),
    }
}

async fn echo_ternary_sync_handler(
    State(st): State<AppState>,
    Json(req): Json<ternary_index::TernarySyncRequest>,
) -> (StatusCode, Json<Value>) {
    if let Err(e) = ternary_index::validate_sqlite_file_path(&req.db_path) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "ready": false, "error": e })),
        );
    }
    if let Some(vp) = req.vec_db_path.as_deref().filter(|s| !s.trim().is_empty()) {
        if let Err(e) = ternary_index::validate_sqlite_file_path(vp) {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "ok": false, "ready": false, "error": e })),
            );
        }
    }
    if let Some(ld) = req.library_dir.as_deref().filter(|s| !s.trim().is_empty()) {
        if let Err(e) = ternary_index::validate_library_dir(ld) {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "ok": false, "ready": false, "error": e })),
            );
        }
    }
    let mgr = st.ternary.clone();
    match tokio::task::spawn_blocking(move || mgr.sync_shard(&req)).await {
        Ok(Ok(val)) => (StatusCode::OK, Json(val)),
        Ok(Err(e)) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "ready": false, "error": e })),
        ),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": format!("ternary sync join error: {}", e) })),
        ),
    }
}

async fn echo_ternary_status_handler(State(st): State<AppState>) -> Json<Value> {
    let mgr = st.ternary.clone();
    match tokio::task::spawn_blocking(move || mgr.status()).await {
        Ok(val) => Json(val),
        Err(e) => Json(json!({
            "ok": false,
            "error": format!("ternary status join error: {}", e),
        })),
    }
}

async fn echo_ternary_invalidate_handler(
    State(st): State<AppState>,
    Json(req): Json<ternary_index::TernaryInvalidateRequest>,
) -> Json<Value> {
    let mgr = st.ternary.clone();
    match tokio::task::spawn_blocking(move || mgr.invalidate(&req)).await {
        Ok(invalidated) => Json(json!({
            "ok": true,
            "invalidated": invalidated,
        })),
        Err(e) => Json(json!({
            "ok": false,
            "error": format!("ternary invalidate join error: {}", e),
        })),
    }
}

async fn request_timeout_guard(
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    match tokio::time::timeout(HTTP_REQUEST_TIMEOUT, next.run(req)).await {
        Ok(resp) => resp,
        Err(_) => (
            StatusCode::GATEWAY_TIMEOUT,
            Json(json!({
                "ok": false,
                "error": "REQUEST_TIMEOUT",
                "timeoutSecs": HTTP_REQUEST_TIMEOUT.as_secs(),
            })),
        )
            .into_response(),
    }
}

fn build_app(state: AppState) -> Router {
    let aurabot_api = state.aurabot.api_state.clone();
    let aurabot_rt = state.aurabot.clone();
    Router::new()
        .route("/kernel/health", get(health))
        .route("/kernel/overview", get(overview))
        .route("/kernel/search", get(search_handler))
        .route("/kernel/sessions", get(sessions_handler))
        .route("/kernel/sessions/{id}/search", get(session_search_handler))
        .route("/kernel/sessions/{id}/frames", get(session_frames_handler))
        .route("/kernel/sessions/{id}/recent", get(session_frames_handler))
        .route("/kernel/batch_open", post(batch_open_handler))
        .route("/kernel/push", post(push_row_handler))
        .route("/kernel/diagnose", get(diagnose_handler))
        .route("/kernel/diagnose/{id}", get(diagnose_by_id_handler))
        .route("/kernel/soul-scan", get(soul_scan_handler))
        .route("/kernel/peer/status", get(peer_status_handler))
        .route("/kernel/peer/probe", post(peer_probe_handler))
        .route("/kernel/dsh-proxy/start", post(dsh_proxy_start_handler))
        .route("/kernel/dsh-proxy/stop", post(dsh_proxy_stop_handler))
        .route("/kernel/dsh-proxy/status", get(dsh_proxy_status_handler))
        .route("/kernel/dsh-proxy/purge", post(dsh_proxy_purge_handler))
        .route("/kernel/fs/sweep-stats", post(fs_sweep_handler))
        .route("/kernel/aurabot/status", get(aurabot_kernel_status_handler))
        .route("/kernel/aurabot/draw", post(aurabot_kernel_draw_handler))
        .route(
            "/kernel/echo/ternary/search",
            post(echo_ternary_search_handler),
        )
        .route("/kernel/echo/ternary/sync", post(echo_ternary_sync_handler))
        .route(
            "/kernel/echo/ternary/status",
            get(echo_ternary_status_handler),
        )
        .route(
            "/kernel/echo/ternary/invalidate",
            post(echo_ternary_invalidate_handler),
        )
        .route("/kernel/shutdown", post(shutdown_handler))
        .with_state(state)
        // 同时暴露 `/aurabot/api/*` 与 `/kernel/aurabot/api/*` 兼容路由，方便 Core 与桌面端无缝切换
        .merge(agent_soul_aurabot::http_api::router(aurabot_api.clone()))
        .nest(
            "/kernel/aurabot/api",
            agent_soul_aurabot::http_api::api_subrouter(aurabot_api),
        )
        .layer(DefaultBodyLimit::max(MAX_HTTP_BODY_BYTES))
        .layer(axum::middleware::from_fn(request_timeout_guard))
        .layer(axum::middleware::from_fn_with_state(
            aurabot_rt,
            aurabot_reload_hook,
        ))
        .layer(axum::middleware::from_fn(reject_cross_site_writes))
}

struct CliArgs {
    data_dir: PathBuf,
    port: u16,
    soul_root: Option<PathBuf>,
    watch_stdin: bool,
    dsh_proxy_port: Option<u16>,
    dsh_upstream: Option<String>,
    soul_url: Option<String>,
}

fn validate_cli_args(args: &[String]) -> Result<(), String> {
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--help" | "-h" | "--version" | "-V" | "--watch-stdin" => i += 1,
            "--data-dir" | "--port" | "--soul-root" | "--dsh-proxy-port" | "--dsh-upstream"
            | "--soul-url" => {
                if i + 1 >= args.len() || args[i + 1].starts_with('-') {
                    return Err(format!("missing value for {}", args[i]));
                }
                i += 2;
            }
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    Ok(())
}

fn print_usage() {
    println!("agent-soul-kernel {}\nUsage: agent-soul-kernel [OPTIONS]\n\nOptions:\n  --echo-decision         Read one shadow decision from stdin, then exit (standalone)\n  --data-dir <PATH>       Data directory (default: data)\n  --port <PORT>           HTTP port (default: 0)\n  --soul-root <PATH>      Soul root directory\n  --watch-stdin           Watch stdin for shutdown\n  --dsh-proxy-port <PORT> Start DSH proxy\n  --dsh-upstream <URL>    DSH upstream URL\n  --soul-url <URL>        Core URL\n  -h, --help              Print help\n  -V, --version           Print version", env!("CARGO_PKG_VERSION"));
}

fn parse_args_from<I>(iter: I) -> CliArgs
where
    I: IntoIterator<Item = String>,
{
    let mut args = iter.into_iter();
    let mut data_dir = PathBuf::from("data");
    let mut port: u16 = 0;
    let mut soul_root: Option<PathBuf> = None;
    let mut watch_stdin = false;
    let mut dsh_proxy_port: Option<u16> = None;
    let mut dsh_upstream: Option<String> = None;
    let mut soul_url: Option<String> = None;

    while let Some(a) = args.next() {
        match a.as_str() {
            "--data-dir" => {
                if let Some(v) = args.next() {
                    data_dir = PathBuf::from(v);
                }
            }
            "--port" => {
                if let Some(v) = args.next() {
                    port = v.parse().unwrap_or(0);
                }
            }
            "--soul-root" => {
                if let Some(v) = args.next() {
                    if !v.trim().is_empty() {
                        soul_root = Some(PathBuf::from(v));
                    }
                }
            }
            "--watch-stdin" => {
                watch_stdin = true;
            }
            "--dsh-proxy-port" => {
                if let Some(v) = args.next() {
                    if let Ok(p) = v.parse::<u16>() {
                        dsh_proxy_port = Some(p);
                    }
                }
            }
            "--dsh-upstream" => {
                if let Some(v) = args.next() {
                    if !v.trim().is_empty() {
                        dsh_upstream = Some(v);
                    }
                }
            }
            "--soul-url" => {
                if let Some(v) = args.next() {
                    if !v.trim().is_empty() {
                        soul_url = Some(v);
                    }
                }
            }
            _ => {}
        }
    }
    CliArgs {
        data_dir,
        port,
        soul_root,
        watch_stdin,
        dsh_proxy_port,
        dsh_upstream,
        soul_url,
    }
}

#[tokio::main]
async fn main() {
    let raw_args: Vec<String> = std::env::args().skip(1).collect();
    // Opt-in offline, one-shot analysis. No DB, routes, proxy or user settings.
    if raw_args.len() == 1 && raw_args[0] == "--echo-decision" {
        if echo_decision::review_stream(std::io::stdin().lock(), std::io::stdout().lock()).is_err() {
            std::process::exit(2);
        }
        return;
    }
    if let Err(error) = validate_cli_args(&raw_args) {
        eprintln!("error: {error}\nTry '--help' for usage.");
        std::process::exit(2);
    }
    if raw_args.iter().any(|a| a == "--help" || a == "-h") {
        print_usage();
        return;
    }
    if raw_args.iter().any(|a| a == "--version" || a == "-V") {
        println!("{}", env!("CARGO_PKG_VERSION"));
        return;
    }
    let cli = parse_args_from(raw_args);
    let (shutdown_tx, mut shutdown_rx) = tokio::sync::watch::channel(false);

    let aurabot = match aurabot_host::AurabotRuntimeState::try_init_with_core_url(
        &cli.data_dir,
        cli.soul_url.as_deref(),
    ) {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("aurabot init failed: {e}");
            std::process::exit(1);
        }
    };

    let ternary_cache_root = cli.data_dir.join("ternary-cache");
    let state = AppState {
        data_dir: cli.data_dir,
        soul_root: cli.soul_root.clone(),
        started_at: Instant::now(),
        index: Arc::new(RwLock::new(KernelIndex::default())),
        building: Arc::new(AtomicBool::new(false)),
        pending_pushes: Arc::new(SyncMutex::new(Vec::new())),
        build_lock: Arc::new(AsyncMutex::new(())),
        diag_cache: Arc::new(RwLock::new(DiagCache::new(DIAG_CACHE_MAX_ENTRIES))),
        diag_inflight: Arc::new(SyncMutex::new(HashSet::new())),
        soul_cache: Arc::new(RwLock::new(None)),
        soul_scanning: Arc::new(AtomicBool::new(false)),
        peer_probe: PeerProbeState::new(),
        turbo_proxy: TurboProxyManager::new(),
        aurabot,
        ternary: ternary_index::TernaryIndexManager::new(ternary_cache_root),
        shutdown_tx,
    };

    // Pure-Rust AuraBot 常驻监督与回合循环：enabled==true 默认自动直连 WS，支持配置热重载无缝重连
    let _ = state
        .aurabot
        .spawn_ws_worker_if_enabled(shutdown_rx.clone());

    // Optional CLI startup of DSH Turbo Reverse Proxy (--dsh-proxy-port)
    let mut started_dsh_proxy_port: Option<u16> = None;
    if let Some(proxy_port) = cli.dsh_proxy_port {
        let upstream = cli.dsh_upstream.as_deref().unwrap_or(DEFAULT_UPSTREAM_URL);
        let soul = cli.soul_url.as_deref().unwrap_or(DEFAULT_SOUL_URL);
        match state
            .turbo_proxy
            .start(proxy_port, upstream, Some(soul))
            .await
        {
            Ok(st) => {
                started_dsh_proxy_port = Some(st.listen_port);
            }
            Err(e) => {
                eprintln!("dsh turbo proxy startup failed: {}", e);
            }
        }
    }

    // Background warmup: build index, pre-scan soul root (if configured), and warm newest session diagnose.
    let st_warm = state.clone();
    tokio::spawn(async move {
        if let Some(root) = st_warm.soul_root.clone() {
            trigger_soul_cache_bg(st_warm.clone(), root);
        }
        ensure_index(&st_warm, false).await;
        let top_sid = st_warm.index.read().metas.first().map(|m| m.id.clone());
        if let Some(sid) = top_sid {
            run_diagnose_bg(st_warm, sid).await;
        }
    });

    // Only exit on stdin EOF when explicitly requested with `--watch-stdin`.
    if cli.watch_stdin {
        let tx_stdin = state.shutdown_tx.clone();
        std::thread::spawn(move || {
            use std::io::Read;
            let mut buf = [0u8; 64];
            loop {
                match std::io::stdin().read(&mut buf) {
                    Ok(0) | Err(_) => {
                        let _ = tx_stdin.send(true);
                        break;
                    }
                    Ok(_) => {}
                }
            }
        });
    }

    // Handle Ctrl+C gracefully in both standalone and managed modes.
    let tx_sig = state.shutdown_tx.clone();
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            let _ = tx_sig.send(true);
        }
    });

    let turbo_proxy_shutdown = state.turbo_proxy.clone();

    let tool_logs_dir = state.data_dir.join("tool-logs");
    let tool_logs_store = match tool_store::rolling::RollingPackToolStore::open(tool_logs_dir) {
        Ok(s) => Arc::new(s),
        Err(e) => {
            eprintln!("tool-logs store init failed: {}", e);
            std::process::exit(1);
        }
    };

    let app = build_app(state).merge(
        tool_store::http::router(tool_logs_store)
            .layer(DefaultBodyLimit::max(MAX_HTTP_BODY_BYTES))
            .layer(axum::middleware::from_fn(request_timeout_guard)),
    );

    let listener = match TcpListener::bind(("127.0.0.1", cli.port)).await {
        Ok(l) => l,
        Err(e) => {
            eprintln!("bind loopback failed: {}", e);
            std::process::exit(1);
        }
    };
    let actual_port = match listener.local_addr() {
        Ok(addr) => addr.port(),
        Err(e) => {
            eprintln!("local_addr failed: {}", e);
            std::process::exit(1);
        }
    };
    let ready_msg = if let Some(dp) = started_dsh_proxy_port {
        json!({ "ready": true, "port": actual_port, "pid": std::process::id(), "dshProxyPort": dp })
    } else {
        json!({ "ready": true, "port": actual_port, "pid": std::process::id() })
    };
    println!("{}", ready_msg);

    if let Err(e) = axum::serve(listener, app)
        .with_graceful_shutdown(async move {
            let _ = shutdown_rx.wait_for(|v| *v).await;
            let _ = turbo_proxy_shutdown.stop().await;
        })
        .await
    {
        eprintln!("axum serve failed: {}", e);
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::search_all;

    #[test]
    fn loopback_origin_rules() {
        for ok in [
            "http://127.0.0.1:7310",
            "http://localhost:7310",
            "http://LOCALHOST",
            "https://127.0.0.1",
            "http://[::1]:7310",
        ] {
            assert!(is_loopback_origin(ok), "{ok}");
        }
        for bad in [
            "null",
            "https://evil.example",
            "http://127.0.0.1.evil.example",
            "http://localhost.evil.example:80",
            "file://",
            "",
            "http://192.168.1.2:7310",
        ] {
            assert!(!is_loopback_origin(bad), "{bad}");
        }
    }

    #[tokio::test]
    async fn cross_site_write_is_rejected_but_native_clients_pass() {
        use tower::ServiceExt;
        let app = Router::new()
            .route("/w", post(|| async { "ok" }).get(|| async { "ok" }))
            .layer(axum::middleware::from_fn(reject_cross_site_writes));
        let req = |m: &str, origin: Option<&str>| {
            let mut b = axum::http::Request::builder().method(m).uri("/w");
            if let Some(o) = origin {
                b = b.header("origin", o);
            }
            b.body(axum::body::Body::empty()).unwrap()
        };
        let st = |r: axum::response::Response| r.status().as_u16();
        assert_eq!(
            st(app
                .clone()
                .oneshot(req("POST", Some("https://evil.example")))
                .await
                .unwrap()),
            403
        );
        assert_eq!(
            st(app
                .clone()
                .oneshot(req("POST", Some("null")))
                .await
                .unwrap()),
            403
        );
        assert_eq!(
            st(app.clone().oneshot(req("POST", None)).await.unwrap()),
            200,
            "Core / 桌面端不带 Origin"
        );
        assert_eq!(
            st(app
                .clone()
                .oneshot(req("POST", Some("http://127.0.0.1:7310")))
                .await
                .unwrap()),
            200
        );
        assert_eq!(
            st(app
                .clone()
                .oneshot(req("GET", Some("https://evil.example")))
                .await
                .unwrap()),
            200,
            "只读请求不拦"
        );
    }
    use diagnose::DiagnoseStats;

    fn dummy_report(sid: &str) -> DiagnoseReport {
        DiagnoseReport {
            session_id: sid.to_string(),
            frames: 1,
            candidates: Vec::new(),
            stats: DiagnoseStats {
                total: 0,
                by_kind: HashMap::new(),
                scanned: 1,
            },
        }
    }

    #[test]
    fn test_diag_cache_lru_eviction_limit() {
        let mut cache = DiagCache::new(64);
        for i in 0..64 {
            cache.insert(format!("s_{}", i), dummy_report(&format!("s_{}", i)));
        }
        assert_eq!(cache.len(), 64);
        // Touch s_0 so it becomes most-recently-used; s_1 should now be evicted first.
        assert!(cache.get("s_0").is_some());
        cache.insert("s_64".to_string(), dummy_report("s_64"));
        assert_eq!(cache.len(), 64);
        assert!(cache.contains("s_0"));
        assert!(cache.contains("s_64"));
        assert!(!cache.contains("s_1"));

        // Insert many more and verify strict upper bound of 64.
        for i in 65..120 {
            cache.insert(format!("s_{}", i), dummy_report(&format!("s_{}", i)));
        }
        assert_eq!(cache.len(), 64);
    }

    #[test]
    fn test_inflight_guard_releases_on_drop() {
        let set = Arc::new(SyncMutex::new(HashSet::new()));
        {
            let g1 = InflightGuard::try_acquire(set.clone(), "s_a".to_string());
            assert!(g1.is_some());
            // Concurrent acquire on same sid is rejected
            let g2 = InflightGuard::try_acquire(set.clone(), "s_a".to_string());
            assert!(g2.is_none());
        }
        // After drop, acquiring succeeds again
        let g3 = InflightGuard::try_acquire(set.clone(), "s_a".to_string());
        assert!(g3.is_some());
    }

    #[test]
    fn test_parse_args_watch_stdin_flag() {
        let a1 = parse_args_from(vec![
            "--data-dir".into(),
            "d".into(),
            "--port".into(),
            "8080".into(),
        ]);
        assert!(!a1.watch_stdin);
        assert_eq!(a1.port, 8080);

        let a2 = parse_args_from(vec![
            "--watch-stdin".into(),
            "--soul-root".into(),
            "sr".into(),
        ]);
        assert!(a2.watch_stdin);
        assert_eq!(a2.soul_root, Some(PathBuf::from("sr")));
        assert_eq!(a2.dsh_proxy_port, None);

        let a3 = parse_args_from(vec![
            "--dsh-proxy-port".into(),
            "43080".into(),
            "--dsh-upstream".into(),
            "http://127.0.0.1:3080".into(),
            "--soul-url".into(),
            "http://127.0.0.1:7310".into(),
        ]);
        assert_eq!(a3.dsh_proxy_port, Some(43080));
        assert_eq!(a3.dsh_upstream.as_deref(), Some("http://127.0.0.1:3080"));
        assert_eq!(a3.soul_url.as_deref(), Some("http://127.0.0.1:7310"));
    }

    #[tokio::test]
    async fn test_concurrent_push_during_build_does_not_lose_frames() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "as-kernel-main-push-test-{}-{}",
            std::process::id(),
            nanos
        ));
        let sdir = dir.join("sessions").join("s_live");
        fs::create_dir_all(&sdir).expect("mkdir");
        fs::write(
            sdir.join("frames.jsonl"),
            "{\"seq\":0,\"t\":1000,\"type\":\"session\",\"id\":\"s_live\",\"cwd\":\".\",\"persona\":\"p\"}\n",
        )
        .expect("write frames");
        fs::write(
            sdir.join("index.jsonl"),
            "{\"seq\":1,\"t\":1001,\"type\":\"user\",\"text\":\"磁盘已有帧\"}\n",
        )
        .expect("write index");

        let (shutdown_tx, _) = tokio::sync::watch::channel(false);
        let st = AppState {
            data_dir: dir.clone(),
            soul_root: None,
            started_at: Instant::now(),
            index: Arc::new(RwLock::new(KernelIndex::default())),
            building: Arc::new(AtomicBool::new(true)),
            pending_pushes: Arc::new(SyncMutex::new(Vec::new())),
            build_lock: Arc::new(AsyncMutex::new(())),
            diag_cache: Arc::new(RwLock::new(DiagCache::new(64))),
            diag_inflight: Arc::new(SyncMutex::new(HashSet::new())),
            soul_cache: Arc::new(RwLock::new(None)),
            soul_scanning: Arc::new(AtomicBool::new(false)),
            peer_probe: PeerProbeState::new(),
            turbo_proxy: TurboProxyManager::new(),
            aurabot: aurabot_host::AurabotRuntimeState::init(&dir),
            ternary: ternary_index::TernaryIndexManager::new(dir.join("ternary-cache")),
            shutdown_tx,
        };

        // Simulate pushes arriving while building=true and index not yet built (including duplicate seq=1)
        let _ = push_row_handler(
            State(st.clone()),
            Json(PushRowPayload {
                session_id: "s_live".into(),
                row: PushRowItem {
                    seq: 1,
                    t: Some(1001),
                    kind: "user".into(),
                    text: "磁盘已有帧".into(),
                },
            }),
        )
        .await;
        let _ = push_row_handler(
            State(st.clone()),
            Json(PushRowPayload {
                session_id: "s_live".into(),
                row: PushRowItem {
                    seq: 2,
                    t: Some(2000),
                    kind: "user".into(),
                    text: "构建期并发实时帧 AlphaLive".into(),
                },
            }),
        )
        .await;

        // Finish build -> pending pushes must merge atomically and deduplicate seq=1
        ensure_index(&st, false).await;
        assert!(!st.building.load(Ordering::Acquire));

        let idx = st.index.read();
        assert!(idx.built);
        assert_eq!(idx.total_rows, 2);
        let hits = search_all(&idx, "AlphaLive", 10);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].seq, 2);

        let _ = fs::remove_dir_all(&dir);
    }

    fn make_test_state(dir: &Path) -> AppState {
        let (shutdown_tx, _) = tokio::sync::watch::channel(false);
        AppState {
            data_dir: dir.to_path_buf(),
            soul_root: None,
            started_at: Instant::now(),
            index: Arc::new(RwLock::new(KernelIndex::default())),
            building: Arc::new(AtomicBool::new(false)),
            pending_pushes: Arc::new(SyncMutex::new(Vec::new())),
            build_lock: Arc::new(AsyncMutex::new(())),
            diag_cache: Arc::new(RwLock::new(DiagCache::new(64))),
            diag_inflight: Arc::new(SyncMutex::new(HashSet::new())),
            soul_cache: Arc::new(RwLock::new(None)),
            soul_scanning: Arc::new(AtomicBool::new(false)),
            peer_probe: PeerProbeState::new(),
            turbo_proxy: TurboProxyManager::new(),
            aurabot: aurabot_host::AurabotRuntimeState::init(dir),
            ternary: ternary_index::TernaryIndexManager::new(dir.join("ternary-cache")),
            shutdown_tx,
        }
    }

    async fn oneshot_json(
        app: &Router,
        method: http::Method,
        uri: &str,
        body: Option<Value>,
    ) -> (StatusCode, String, Value) {
        use http_body_util::BodyExt as _;
        use tower::ServiceExt as _;

        let req_body = match body {
            Some(v) => axum::body::Body::from(v.to_string()),
            None => axum::body::Body::empty(),
        };
        let req = http::Request::builder()
            .method(method)
            .uri(uri)
            .header("content-type", "application/json")
            .body(req_body)
            .expect("build request");
        let resp = app.clone().oneshot(req).await.expect("oneshot");
        let status = resp.status();
        let bytes = resp
            .into_body()
            .collect()
            .await
            .expect("collect")
            .to_bytes();
        let raw = String::from_utf8_lossy(&bytes).to_string();
        let parsed: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
        (status, raw, parsed)
    }

    #[tokio::test]
    async fn test_kernel_aurabot_routes_status_config_simulate_zero_secret_leak() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "as-kernel-aurabot-api-{}-{}",
            std::process::id(),
            nanos
        ));
        let ab_dir = dir.join("aurabot");
        fs::create_dir_all(&ab_dir).expect("mkdir aurabot");

        let secrets = [
            "KERN_OB_SECRET_TOKEN_001".to_string(),
            "KERN_SL_HTTP_TOKEN_002".to_string(),
            "KERN_SL_WS_TOKEN_003".to_string(),
            format!("{}-{}", "sk", "kernel-imagegen-fixture-004"),
            "KERN_BRIDGE_TOKEN_005".to_string(),
        ];
        let seed_cfg = json!({
            "enabled": true,
            "dryRun": true,
            "botQq": "1000000001",
            "ownerQq": "1000000002",
            "allow": { "groups": ["800000001"] },
            "onebot": { "httpUrl": "http://127.0.0.1:3002", "accessToken": secrets[0] },
            "snowluma": { "httpToken": secrets[1], "wsToken": secrets[2] },
            "imageGen": { "apiKey": secrets[3] },
            "bridge": { "token": secrets[4] }
        });
        fs::write(
            ab_dir.join("config.json"),
            serde_json::to_string_pretty(&seed_cfg).unwrap(),
        )
        .expect("write seed config.json");

        let app = build_app(make_test_state(&dir));

        // 1) GET 路由：/kernel/health, /kernel/aurabot/status, /aurabot/api/*, /kernel/aurabot/api/*
        for uri in [
            "/kernel/health",
            "/kernel/aurabot/status",
            "/aurabot/api/status",
            "/kernel/aurabot/api/status",
            "/aurabot/api/config",
            "/kernel/aurabot/api/config",
        ] {
            let (st, raw, parsed) = oneshot_json(&app, http::Method::GET, uri, None).await;
            assert_eq!(st, StatusCode::OK, "GET {uri} must return 200");
            assert_eq!(parsed.get("ok").and_then(Value::as_bool), Some(true));
            for sec in &secrets {
                assert!(
                    !raw.contains(sec.as_str()),
                    "route {uri} leaked secret {sec}"
                );
            }
        }

        // 校验 /kernel/aurabot/status 报告 engine="rust" 及全套 Desktop + Web UI 顶层字段
        let (_, _, ks) =
            oneshot_json(&app, http::Method::GET, "/kernel/aurabot/status", None).await;
        assert_eq!(ks.get("ok").and_then(Value::as_bool), Some(true));
        assert_eq!(ks.get("available").and_then(Value::as_bool), Some(true));
        assert_eq!(ks.get("engine").and_then(Value::as_str), Some("rust"));
        assert!(ks.get("version").and_then(Value::as_str).is_some());
        assert_eq!(ks.get("enabled").and_then(Value::as_bool), Some(true));
        assert_eq!(ks.get("dryRun").and_then(Value::as_bool), Some(true));
        assert_eq!(ks.get("botQq").and_then(Value::as_str), Some("1000000001"));
        assert_eq!(
            ks.get("ownerQq").and_then(Value::as_str),
            Some("1000000002")
        );
        assert!(ks.get("ownerName").and_then(Value::as_str).is_some());
        assert!(ks.get("persona").and_then(Value::as_str).is_some());
        assert_eq!(
            ks.get("allowedGroupsCount").and_then(Value::as_u64),
            Some(1)
        );
        assert_eq!(ks.get("activeSessions").and_then(Value::as_u64), Some(0));
        assert_eq!(ks.get("outboxDepth").and_then(Value::as_u64), Some(0));
        assert_eq!(ks.get("wsState").and_then(Value::as_str), Some("standby"));
        assert_eq!(ks.get("mode").and_then(Value::as_str), Some("standby"));
        assert_eq!(ks.get("online").and_then(Value::as_bool), Some(false));
        assert_eq!(
            ks.pointer("/login/loggedIn").and_then(Value::as_bool),
            Some(false)
        );
        assert!(ks
            .pointer("/snowluma/webuiPort")
            .and_then(Value::as_u64)
            .is_some());
        assert!(ks.get("snowlumaRunning").and_then(Value::as_bool).is_some());
        assert!(ks
            .get("snowlumaAttached")
            .and_then(Value::as_bool)
            .is_some());
        assert!(ks.get("titleFilterStats").is_some());
        assert!(ks.get("recentErrorCount").is_some());
        assert!(ks.get("configPath").and_then(Value::as_str).is_some());
        assert!(ks.get("dataDir").and_then(Value::as_str).is_some());
        assert_eq!(
            ks.pointer("/config/onebot/accessTokenSet")
                .and_then(Value::as_bool),
            Some(true)
        );

        // 2) POST /aurabot/api/simulate 与 /kernel/aurabot/api/simulate 均 200 OK 且完成清洗
        for uri in ["/aurabot/api/simulate", "/kernel/aurabot/api/simulate"] {
            let (st, raw, sim) = oneshot_json(
                &app,
                http::Method::POST,
                uri,
                Some(json!({
                    "groupId": "800000001",
                    "text": "小鲸在吗",
                    "mentioned": true,
                    "sampleReply": "</p>\n在呀<system-reminder>hide</system-reminder>"
                })),
            )
            .await;
            assert_eq!(st, StatusCode::OK, "POST {uri} must return 200");
            assert_eq!(sim.get("reply").and_then(Value::as_bool), Some(true));
            assert_eq!(
                sim.get("cleanedReplyPreview").and_then(Value::as_str),
                Some("在呀")
            );
            for sec in &secrets {
                assert!(!raw.contains(sec.as_str()));
            }
        }

        // 3) POST /aurabot/api/config 空串保存保留原密钥、响应零泄露并落盘
        let (st_upd, raw_upd, upd) = oneshot_json(
            &app,
            http::Method::POST,
            "/aurabot/api/config",
            Some(json!({
                "dryRun": false,
                "onebot": { "accessToken": "" }
            })),
        )
        .await;
        assert_eq!(st_upd, StatusCode::OK);
        assert_eq!(
            upd.pointer("/config/dryRun").and_then(Value::as_bool),
            Some(false)
        );
        assert_eq!(
            upd.pointer("/config/onebot/accessTokenSet")
                .and_then(Value::as_bool),
            Some(true)
        );
        for sec in &secrets {
            assert!(
                !raw_upd.contains(sec.as_str()),
                "POST /aurabot/api/config leaked {sec}"
            );
        }
        let reloaded =
            agent_soul_aurabot::config::AurabotConfig::load_from_path(&ab_dir.join("config.json"))
                .expect("reload saved config");
        assert!(!reloaded.dry_run);
        assert_eq!(reloaded.onebot.access_token, secrets[0]);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_kernel_aurabot_safe_standby_and_no_connect_guard() {
        use agent_soul_aurabot::config::AurabotConfig;
        use aurabot_host::AurabotRuntimeState;

        // 1) enabled=true 且存在有效 wsUrl → Pure-Rust AuraBot 默认自动直连（无需 rustDirectWs）
        let cfg_default = AurabotConfig::from_json_str(
            &json!({
                "enabled": true,
                "onebot": { "wsUrl": "ws://127.0.0.1:3003/" }
            })
            .to_string(),
        )
        .unwrap();
        assert!(AurabotRuntimeState::should_auto_connect_ws(
            &cfg_default,
            None,
            None
        ));

        // 2) 显式设置 rustDirectWs=false → 禁止直连
        let cfg_opt_out = AurabotConfig::from_json_str(
            &json!({
                "enabled": true,
                "rustDirectWs": false,
                "onebot": { "wsUrl": "ws://127.0.0.1:3003/" }
            })
            .to_string(),
        )
        .unwrap();
        assert!(!AurabotRuntimeState::should_auto_connect_ws(
            &cfg_opt_out,
            None,
            None
        ));

        // 3) 环境变量 AURABOT_RUST_DIRECT_WS=0 → 禁止直连
        assert!(!AurabotRuntimeState::should_auto_connect_ws(
            &cfg_default,
            None,
            Some("0")
        ));

        // 4) enabled=false → 待命不连
        let cfg_disabled = AurabotConfig::from_json_str(
            &json!({
                "enabled": false,
                "onebot": { "wsUrl": "ws://127.0.0.1:3003/" }
            })
            .to_string(),
        )
        .unwrap();
        assert!(!AurabotRuntimeState::should_auto_connect_ws(
            &cfg_disabled,
            None,
            None
        ));

        // 5) 设置了 AURABOT_NO_CONNECT=1 → 严格禁止连接
        assert!(!AurabotRuntimeState::should_auto_connect_ws(
            &cfg_default,
            Some("1"),
            Some("1")
        ));
    }

    #[tokio::test]
    async fn test_kernel_aurabot_hot_reload_refreshes_onebot_client() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "as-kernel-ab-hotreload-{}-{}",
            std::process::id(),
            nanos
        ));
        fs::create_dir_all(&dir).expect("mkdir tmp");

        let st = make_test_state(&dir);
        let aurabot_rt = st.aurabot.clone();
        let app = build_app(st);

        let (status, _, _) = oneshot_json(
            &app,
            http::Method::POST,
            "/kernel/aurabot/api/config",
            Some(json!({
                "enabled": true,
                "gateway": "onebot",
                "onebot": {
                    "httpUrl": "http://127.0.0.1:19991",
                    "wsUrl": "ws://127.0.0.1:19992/"
                }
            })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            aurabot_rt.onebot.current().http_url(),
            "http://127.0.0.1:19991"
        );
        assert_eq!(
            aurabot_rt.onebot.current().ws_url(),
            "ws://127.0.0.1:19992/"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_kernel_aurabot_e2e_ws_inbound_to_core_turn_and_onebot_send() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir =
            std::env::temp_dir().join(format!("as-kernel-ab-e2e-{}-{}", std::process::id(), nanos));
        let ab_dir = dir.join("aurabot");
        fs::create_dir_all(&ab_dir).expect("mkdir aurabot");
        let expected_soul_token = "TEST_SOUL_TOKEN_E2E_987654";
        fs::write(dir.join("token.txt"), expected_soul_token).expect("write token.txt");

        // 1) 启动 Mock OneBot HTTP Server，捕获所有发出的消息
        let ob_sent: Arc<SyncMutex<Vec<(String, Value)>>> = Arc::new(SyncMutex::new(Vec::new()));
        let ob_sent_srv = ob_sent.clone();
        let ob_app = Router::new()
            .route(
                "/get_login_info",
                post(|| async {
                    Json(json!({
                        "status": "ok",
                        "retcode": 0,
                        "data": { "user_id": 1000000001u64, "nickname": "小鲸测试" }
                    }))
                }),
            )
            .route(
                "/get_group_member_info",
                post(|| async {
                    Json(json!({
                        "status": "ok",
                        "retcode": 0,
                        "data": { "group_id": 800000001u64, "user_id": 2000000001u64, "nickname": "群友甲", "card": "阿甲", "title": "", "role": "member" }
                    }))
                }),
            )
            .route(
                "/get_group_member_list",
                post(|| async {
                    Json(json!({
                        "status": "ok",
                        "retcode": 0,
                        "data": [
                            { "group_id": 800000001u64, "user_id": 2000000001u64, "nickname": "群友甲", "card": "阿甲", "title": "", "role": "member" }
                        ]
                    }))
                }),
            )
            .route(
                "/send_group_msg",
                post({
                    let sent = ob_sent_srv.clone();
                    move |Json(body): Json<Value>| {
                        let sent = sent.clone();
                        async move {
                            sent.lock().push(("send_group_msg".to_string(), body));
                            Json(json!({ "status": "ok", "retcode": 0, "data": { "message_id": 9001 } }))
                        }
                    }
                }),
            )
            .route(
                "/send_private_msg",
                post({
                    let sent = ob_sent_srv.clone();
                    move |Json(body): Json<Value>| {
                        let sent = sent.clone();
                        async move {
                            sent.lock().push(("send_private_msg".to_string(), body));
                            Json(json!({ "status": "ok", "retcode": 0, "data": { "message_id": 9002 } }))
                        }
                    }
                }),
            );
        let ob_listener = TcpListener::bind(("127.0.0.1", 0))
            .await
            .expect("bind mock onebot");
        let ob_port = ob_listener.local_addr().unwrap().port();
        let ob_handle = tokio::spawn(async move {
            let _ = axum::serve(ob_listener, ob_app).await;
        });

        // 2) 启动 Mock Core Server（POST /api/internal/aurabot/turn）
        let core_reqs: Arc<SyncMutex<Vec<(Option<String>, Value)>>> =
            Arc::new(SyncMutex::new(Vec::new()));
        let core_reqs_srv = core_reqs.clone();
        let core_app = Router::new().route(
            "/api/internal/aurabot/turn",
            post(
                move |headers: axum::http::HeaderMap, Json(body): Json<Value>| {
                    let reqs = core_reqs_srv.clone();
                    async move {
                        let tok = headers
                            .get("x-soul-token")
                            .and_then(|v| v.to_str().ok())
                            .map(ToString::to_string);
                        reqs.lock().push((tok, body));
                        Json(json!({
                            "ok": true,
                            "reply": "<thinking>internal-chain</thinking>你好呀，收到群里召唤啦！",
                            "model": "mock-e2e-model",
                            "usage": {
                                "promptTokens": 42,
                                "completionTokens": 18,
                                "cachedTokens": 5,
                                "totalTokens": 60,
                                "costUsd": 0.0012
                            },
                            "ms": 12
                        }))
                    }
                },
            ),
        );
        let core_listener = TcpListener::bind(("127.0.0.1", 0))
            .await
            .expect("bind mock core");
        let core_port = core_listener.local_addr().unwrap().port();
        let core_handle = tokio::spawn(async move {
            let _ = axum::serve(core_listener, core_app).await;
        });

        // 3) 写入 AuraBot 配置并初始化 AurabotRuntimeState
        let seed_cfg = json!({
            "enabled": true,
            "dryRun": false,
            "gateway": "onebot",
            "botQq": "1000000001",
            "ownerQq": "1000000002",
            "ownerName": "测试主人",
            "allow": { "groups": ["800000001"], "private": [] },
            "merge": { "enabled": false },
            "onebot": {
                "httpUrl": format!("http://127.0.0.1:{ob_port}"),
                "wsUrl": ""
            },
            "titleFilter": {
                "enabled": true,
                "title": "大肥鱼",
                "allAllowedGroups": true,
                "allowAt": false
            }
        });
        fs::write(
            ab_dir.join("config.json"),
            serde_json::to_string_pretty(&seed_cfg).unwrap(),
        )
        .expect("write e2e config.json");

        let core_url = format!("http://127.0.0.1:{core_port}");
        let rt = aurabot_host::AurabotRuntimeState::init_with_core_url(&dir, Some(&core_url));
        let (sd_tx, sd_rx) = tokio::sync::watch::channel(false);
        let _ = rt.spawn_ws_worker_if_enabled(sd_rx);

        // 4) 场景 A：受控头衔成员发言 → 被 TitleFilter 拦截（不触发 Core 推理）
        let filtered_ev = json!({
            "post_type": "message",
            "message_type": "group",
            "self_id": 1000000001u64,
            "group_id": 800000001u64,
            "user_id": 3000000001u64,
            "message_id": 5001,
            "sender": { "user_id": 3000000001u64, "nickname": "别家鱼", "title": "大肥鱼" },
            "message": [
                { "type": "text", "data": { "text": "嘿嘿" } }
            ]
        });
        rt.handle_ws_text_frame(&filtered_ev.to_string()).await;
        assert_eq!(rt.api_state.title_filter.stats().blocked, 1);

        // 5) 场景 B：主人私聊斜杠命令 `/ping` → 立即通过 OneBot HTTP 回复
        let ping_ev = json!({
            "post_type": "message",
            "message_type": "private",
            "self_id": 1000000001u64,
            "user_id": 1000000002u64,
            "message_id": 5002,
            "sender": { "user_id": 1000000002u64, "nickname": "测试主人" },
            "message": [
                { "type": "text", "data": { "text": "/ping" } }
            ]
        });
        rt.handle_ws_text_frame(&ping_ev.to_string()).await;
        // 相同 message_id 重复投递一次，必须被 60s 去重器丢弃
        rt.handle_ws_text_frame(&ping_ev.to_string()).await;
        {
            let sent = ob_sent.lock();
            let private_sends: Vec<_> = sent
                .iter()
                .filter(|(act, _)| act == "send_private_msg")
                .collect();
            assert_eq!(
                private_sends.len(),
                1,
                "60s dedup must prevent duplicate /ping replies"
            );
            let txt = private_sends[0].1.to_string();
            assert!(txt.contains("pong"), "expected pong reply, got {txt}");
        }

        // 6) 场景 C：白名单群普通成员 @bot → 完整管线入 hub → 400ms flush → Mock Core → reply_parser → Mock OneBot send_group_msg
        let group_ev = json!({
            "post_type": "message",
            "message_type": "group",
            "self_id": 1000000001u64,
            "group_id": 800000001u64,
            "user_id": 2000000001u64,
            "message_id": 5003,
            "sender": { "user_id": 2000000001u64, "nickname": "群友甲", "card": "阿甲", "title": "" },
            "message": [
                { "type": "at", "data": { "qq": "1000000001" } },
                { "type": "text", "data": { "text": " 你好呀！" } }
            ]
        });
        rt.handle_ws_text_frame(&group_ev.to_string()).await;

        // 等待后台 400ms Turn Flush 完成 Core 调用与 OneBot 出站（最长 4s）
        let mut got_group_send = false;
        for _ in 0..40 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            if ob_sent
                .lock()
                .iter()
                .any(|(act, _)| act == "send_group_msg")
            {
                got_group_send = true;
                break;
            }
        }
        assert!(
            got_group_send,
            "expected send_group_msg within 4s after turn flush"
        );

        // 验证 Core 收到的请求与 x-soul-token
        {
            let reqs = core_reqs.lock();
            assert_eq!(reqs.len(), 1);
            assert_eq!(reqs[0].0.as_deref(), Some(expected_soul_token));
            assert_eq!(
                reqs[0].1.get("chatKey").and_then(Value::as_str),
                Some("group:800000001")
            );
            assert_eq!(
                reqs[0].1.get("isGroup").and_then(Value::as_bool),
                Some(true)
            );
            assert!(reqs[0]
                .1
                .get("systemPrompt")
                .and_then(Value::as_str)
                .map(|s| !s.is_empty())
                .unwrap_or(false));
        }

        // 验证 OneBot 收到的群回复经过 reply_parser 清洗（不含 <thinking> 泄露）
        {
            let sent = ob_sent.lock();
            let grp = sent
                .iter()
                .find(|(act, _)| act == "send_group_msg")
                .expect("group send");
            let raw = grp.1.to_string();
            assert!(
                raw.contains("你好呀，收到群里召唤啦！"),
                "unexpected outbound: {raw}"
            );
            assert!(
                !raw.contains("thinking"),
                "thinking leak not stripped: {raw}"
            );
            assert!(
                !raw.contains("internal-chain"),
                "thinking body not stripped: {raw}"
            );
        }

        // 验证 SQLite 用量与聊天流水均已持久化，且 0 错误
        let usage = rt.api_state.storage.summarize_usage(0).unwrap();
        assert_eq!(usage.total_calls, 1);
        assert_eq!(usage.prompt_tokens, 42);
        assert_eq!(usage.completion_tokens, 18);

        let logs = rt
            .api_state
            .storage
            .list_chat_logs(Some("group:800000001"), 10)
            .unwrap();
        assert!(logs.iter().any(|l| l.role == "user"));
        assert!(logs.iter().any(|l| l.role == "assistant"));

        let st_summary = rt.status_summary();
        assert_eq!(
            st_summary.get("engine").and_then(Value::as_str),
            Some("rust")
        );
        assert_eq!(
            st_summary.get("recentErrorCount").and_then(Value::as_u64),
            Some(0)
        );
        assert!(
            st_summary
                .get("activeSessions")
                .and_then(Value::as_u64)
                .unwrap_or(0)
                >= 1
        );

        let _ = sd_tx.send(true);
        ob_handle.abort();
        core_handle.abort();
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_kernel_aurabot_restart_zero_rollback_full_lifecycle() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "as-kernel-ab-restart-{}-{}",
            std::process::id(),
            nanos
        ));
        fs::create_dir_all(&dir).expect("mkdir tmp");
        let abs_dir_str = dir.display().to_string();
        let expected_logical_cfg_path = "aurabot/config.json";

        // 1) 首次启动内核 AurabotRuntimeState，执行四类写盘接口
        {
            let app = build_app(make_test_state(&dir));

            let (st1, _, v1) = oneshot_json(
                &app,
                http::Method::POST,
                "/kernel/aurabot/api/config",
                Some(json!({
                    "enabled": true,
                    "dryRun": false,
                    "botQQ": "10000001",
                    "ownerQQ": "10000002",
                    "gateway": "onebot",
                    "onebot": {
                        "httpUrl": "http://127.0.0.1:3002",
                        "wsUrl": "ws://127.0.0.1:3003/"
                    }
                })),
            )
            .await;
            assert_eq!(st1, StatusCode::OK);
            assert_eq!(v1.get("savedToDisk").and_then(Value::as_bool), Some(true));
            assert_eq!(
                v1.get("configPath").and_then(Value::as_str),
                Some(expected_logical_cfg_path)
            );
            assert!(
                !v1.to_string().contains(&abs_dir_str),
                "POST /kernel/aurabot/api/config must not leak absolute path"
            );

            let (st2, _, v2) = oneshot_json(
                &app,
                http::Method::POST,
                "/kernel/aurabot/api/personas",
                Some(json!({
                    "id": "kernel-restarted-persona",
                    "name": "重启测试人设",
                    "tags": ["持久化"],
                    "body": "重启后依然激活。",
                    "activate": true
                })),
            )
            .await;
            assert_eq!(st2, StatusCode::OK);
            assert_eq!(v2.get("savedToDisk").and_then(Value::as_bool), Some(true));
            assert_eq!(
                v2.get("current").and_then(Value::as_str),
                Some("kernel-restarted-persona")
            );

            let (st3, _, v3) = oneshot_json(
                &app,
                http::Method::POST,
                "/kernel/aurabot/api/groups/policy",
                Some(json!({
                    "policy": { "mode": "mention", "cooldownSec": 66 }
                })),
            )
            .await;
            assert_eq!(st3, StatusCode::OK);
            assert_eq!(v3.get("savedToDisk").and_then(Value::as_bool), Some(true));

            let (st4, _, v4) = oneshot_json(
                &app,
                http::Method::POST,
                "/kernel/aurabot/api/title-filter",
                Some(json!({
                    "enabled": true,
                    "title": "重启不丢头衔",
                    "atCooldownSec": 510,
                    "groupAtCooldownSec": 260
                })),
            )
            .await;
            assert_eq!(st4, StatusCode::OK);
            assert_eq!(v4.get("savedToDisk").and_then(Value::as_bool), Some(true));
        } // 彻底销毁第一个 AppState / AurabotRuntimeState

        // 2) 重新 init 整个内核状态（模拟重启），验证 100% 零回档且 configPath 完全一致
        {
            let app2 = build_app(make_test_state(&dir));

            let (st_st, raw_st, v_st) =
                oneshot_json(&app2, http::Method::GET, "/kernel/aurabot/status", None).await;
            assert_eq!(st_st, StatusCode::OK);
            assert_eq!(
                v_st.get("configPath").and_then(Value::as_str),
                Some(expected_logical_cfg_path)
            );
            assert_eq!(
                v_st.get("configPresent").and_then(Value::as_bool),
                Some(true)
            );
            assert!(
                !raw_st.contains(&abs_dir_str),
                "GET /kernel/aurabot/status must not leak absolute path"
            );
            assert_eq!(
                v_st.pointer("/config/enabled").and_then(Value::as_bool),
                Some(true)
            );
            assert_eq!(
                v_st.pointer("/config/dryRun").and_then(Value::as_bool),
                Some(false)
            );
            assert_eq!(
                v_st.pointer("/config/persona/current")
                    .and_then(Value::as_str),
                Some("kernel-restarted-persona")
            );
            assert_eq!(
                v_st.pointer("/config/group/cooldownSec")
                    .and_then(Value::as_u64),
                Some(66)
            );
            assert_eq!(
                v_st.pointer("/config/titleFilter/title")
                    .and_then(Value::as_str),
                Some("重启不丢头衔")
            );
            assert_eq!(
                v_st.pointer("/config/titleFilter/atCooldownSec")
                    .and_then(Value::as_u64),
                Some(510)
            );

            // 验证 /kernel/aurabot/api/reload 路由可用且返回逻辑相对 configPath（零绝对路径）
            let (st_rel, raw_rel, v_rel) = oneshot_json(
                &app2,
                http::Method::POST,
                "/kernel/aurabot/api/reload",
                None,
            )
            .await;
            assert_eq!(st_rel, StatusCode::OK);
            assert_eq!(v_rel.get("reloaded").and_then(Value::as_bool), Some(true));
            assert_eq!(
                v_rel.get("configPath").and_then(Value::as_str),
                Some(expected_logical_cfg_path)
            );
            assert!(
                !raw_rel.contains(&abs_dir_str),
                "POST /kernel/aurabot/api/reload must not leak absolute path"
            );
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_kernel_echo_ternary_routes_end_to_end() {
        use http_body_util::BodyExt as _;
        use tower::ServiceExt as _;

        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "as-kernel-ternary-e2e-{}-{}",
            std::process::id(),
            nanos
        ));
        fs::create_dir_all(&dir).expect("mkdir");
        let db_path = dir.join("meta.sqlite");
        let dim = 512usize;
        let model_key = "a".repeat(64);
        let source_id = "src-route-test";

        // 写入 64 条归一化 512d 向量到测试 SQLite
        {
            let conn = rusqlite::Connection::open(&db_path).expect("open db");
            conn.execute_batch(
                "CREATE TABLE echo_index_sources (echo_source_id TEXT PRIMARY KEY, generation INTEGER NOT NULL, state TEXT NOT NULL);
                 CREATE TABLE echo_vector_models (model_key TEXT PRIMARY KEY, dimension INTEGER NOT NULL);
                 CREATE TABLE echo_window_state (echo_source_id TEXT NOT NULL, model_key TEXT NOT NULL, revision INTEGER NOT NULL, rebuild_revision INTEGER NOT NULL, rebuilding INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(echo_source_id, model_key));
                 CREATE TABLE echo_word_windows (echo_source_id TEXT NOT NULL, word_ord INTEGER NOT NULL, window_ord INTEGER NOT NULL, model_key TEXT NOT NULL, char_start INTEGER NOT NULL, char_end INTEGER NOT NULL, vector_dimension INTEGER NOT NULL, vector_blob BLOB NOT NULL, PRIMARY KEY(echo_source_id, word_ord, window_ord, model_key));",
            )
            .expect("schema");
            conn.execute(
                "INSERT INTO echo_index_sources VALUES (?1, 1, 'committed')",
                rusqlite::params![source_id],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO echo_vector_models VALUES (?1, ?2)",
                rusqlite::params![&model_key, dim as i64],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO echo_window_state VALUES (?1, ?2, 5, 0, 0)",
                rusqlite::params![source_id, &model_key],
            )
            .unwrap();
            let mut ins = conn
                .prepare("INSERT INTO echo_word_windows VALUES (?1, ?2, 0, ?3, 0, 64, ?4, ?5)")
                .unwrap();
            for row_i in 0..64i32 {
                let mut v = vec![0.0f32; dim];
                v[(row_i as usize) % dim] = 1.0;
                let mut blob = Vec::with_capacity(dim * 4);
                for &x in &v {
                    blob.extend_from_slice(&x.to_le_bytes());
                }
                ins.execute(rusqlite::params![
                    source_id, row_i, &model_key, dim as i64, blob
                ])
                .unwrap();
            }
        }

        let app = build_app(make_test_state(&dir));

        // 1) 未同步时直接发二进制帧 /search -> < 1ms 返回 200 { ok: true, ready: false, warming: true }
        let mut q = vec![0.0f32; dim];
        q[23] = 1.0;
        let search_meta = json!({
            "dbPath": db_path.to_string_lossy().to_string(),
            "libraryDir": dir.to_string_lossy().to_string(),
            "echoSourceId": source_id,
            "modelKey": &model_key,
            "dim": dim,
            "limit": 5,
            "sourceGeneration": 1,
            "revision": 5,
            "rebuildRevision": 0
        });
        let frame = ternary_index::encode_search_frame(search_meta.to_string().as_bytes(), &q);

        // 先用独立未触发过预热的 source 验 warming 响应，或者直接测 /sync 后 /search
        let (st_sync, _, v_sync) = oneshot_json(
            &app,
            http::Method::POST,
            "/kernel/echo/ternary/sync",
            Some(json!({
                "dbPath": db_path.to_string_lossy().to_string(),
                "libraryDir": dir.to_string_lossy().to_string(),
                "echoSourceId": source_id,
                "modelKey": &model_key,
                "dim": dim,
                "wait": true
            })),
        )
        .await;
        assert_eq!(st_sync, StatusCode::OK);
        assert_eq!(v_sync["ok"], true);
        assert_eq!(v_sync["ready"], true);
        assert_eq!(v_sync["rows"], 64);

        // 2) 发送 application/octet-stream 二进制帧到 POST /kernel/echo/ternary/search
        let req = http::Request::builder()
            .method(http::Method::POST)
            .uri("/kernel/echo/ternary/search")
            .header("content-type", "application/octet-stream")
            .body(axum::body::Body::from(frame.clone()))
            .unwrap();
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let parsed: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(parsed["ok"], true);
        assert_eq!(parsed["ready"], true);
        assert_eq!(parsed["results"][0]["wordOrd"], 23);

        // 3) GET /kernel/echo/ternary/status
        let (st_st, _, v_st) =
            oneshot_json(&app, http::Method::GET, "/kernel/echo/ternary/status", None).await;
        assert_eq!(st_st, StatusCode::OK);
        assert_eq!(v_st["ok"], true);
        assert_eq!(v_st["shards"].as_array().map(|a| a.len()), Some(1));

        // 4) POST /kernel/echo/ternary/invalidate -> 清空分片
        let (st_inv, _, v_inv) = oneshot_json(
            &app,
            http::Method::POST,
            "/kernel/echo/ternary/invalidate",
            Some(json!({
                "dbPath": db_path.to_string_lossy().to_string(),
                "echoSourceId": source_id,
                "modelKey": &model_key
            })),
        )
        .await;
        assert_eq!(st_inv, StatusCode::OK);
        assert_eq!(v_inv["invalidated"], 1);

        // 5) 失效后再次 /search -> 立即返回 ready=false, warming=true
        let req2 = http::Request::builder()
            .method(http::Method::POST)
            .uri("/kernel/echo/ternary/search")
            .header("content-type", "application/octet-stream")
            .body(axum::body::Body::from(frame))
            .unwrap();
        let resp2 = app.clone().oneshot(req2).await.unwrap();
        assert_eq!(resp2.status(), StatusCode::OK);
        let bytes2 = resp2.into_body().collect().await.unwrap().to_bytes();
        let parsed2: Value = serde_json::from_slice(&bytes2).unwrap();
        assert_eq!(parsed2["ok"], true);
        assert_eq!(parsed2["ready"], false);
        assert_eq!(parsed2["warming"], true);

        // 等待后台预热线程退出以免 Windows 文件句柄争用删 temp dir
        tokio::time::sleep(Duration::from_millis(120)).await;
        drop(app);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn cli_validation_rejects_unknown_and_missing_values() {
        assert_eq!(
            validate_cli_args(&vec!["--mystery".into()]),
            Err("unknown argument: --mystery".into())
        );
        assert_eq!(
            validate_cli_args(&vec!["--data-dir".into()]),
            Err("missing value for --data-dir".into())
        );
        assert!(validate_cli_args(&vec!["--help".into()]).is_ok());
        assert!(validate_cli_args(&vec!["-V".into()]).is_ok());
    }

    #[tokio::test]
    async fn http_batch_open_malformed_json_and_concurrent_read_write_resilience() {
        use http_body_util::BodyExt;
        use tower::ServiceExt;

        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "agent-soul-kernel-http-batch-{}-{}",
            std::process::id(),
            nanos
        ));
        let sdir = dir.join("sessions").join("s_live");
        fs::create_dir_all(&sdir).unwrap();
        fs::write(
            sdir.join("frames.jsonl"),
            "{\"type\":\"session\",\"id\":\"s_live\",\"t\":1}\n{\"seq\":10,\"type\":\"u\",\"text\":\"你好\"}\n{\"seq\":11,\"type\":\"a\",\"text\":\"world\"}\n",
        )
        .unwrap();
        fs::write(
            sdir.join("index.jsonl"),
            "{\"seq\":10,\"t\":1000,\"type\":\"u\",\"text\":\"你好\"}\n",
        )
        .unwrap();

        let state = make_test_state(&dir);
        let app = build_app(state);

        // 1) Malformed JSON -> 400 (never 500 or panic)
        for uri in ["/kernel/batch_open", "/kernel/push"] {
            let req = http::Request::builder()
                .method(http::Method::POST)
                .uri(uri)
                .header("content-type", "application/json")
                .body(axum::body::Body::from("{broken json"))
                .unwrap();
            let resp = app.clone().oneshot(req).await.unwrap();
            assert_eq!(resp.status(), StatusCode::BAD_REQUEST, "uri={uri}");
        }

        // 2) Truncated binary ternary frame -> 400 (never panic)
        let req_bad_bin = http::Request::builder()
            .method(http::Method::POST)
            .uri("/kernel/echo/ternary/search")
            .header("content-type", "application/octet-stream")
            .body(axum::body::Body::from(vec![0xffu8, 0xff, 0xff, 0xff, 1, 2, 3, 4]))
            .unwrap();
        let resp_bad_bin = app.clone().oneshot(req_bad_bin).await.unwrap();
        assert_eq!(resp_bad_bin.status(), StatusCode::BAD_REQUEST);

        // 3) Invalid session id in /kernel/push -> 400
        let (st_bad_push, _, bad_push) = oneshot_json(
            &app,
            http::Method::POST,
            "/kernel/push",
            Some(json!({
                "sessionId": "../evil",
                "row": { "seq": 1, "t": 1, "type": "u", "text": "x" }
            })),
        )
        .await;
        assert_eq!(st_bad_push, StatusCode::BAD_REQUEST);
        assert_eq!(bad_push["ok"], false);

        // 4) Valid POST /kernel/batch_open returns frames in 1 RTT
        let (st_ok, _, body_ok) = oneshot_json(
            &app,
            http::Method::POST,
            "/kernel/batch_open",
            Some(json!({
                "items": [
                    { "session_id": "s_live", "seq": 10 },
                    { "sessionId": "s_live", "seq": 11 },
                    { "ptr": "s_live#999" }
                ]
            })),
        )
        .await;
        assert_eq!(st_ok, StatusCode::OK);
        assert_eq!(body_ok["ok"], true);
        assert_eq!(body_ok["found"], 2);
        assert_eq!(body_ok["missing"], 1);
        assert_eq!(body_ok["results"][0]["frame"]["text"], "你好");
        assert_eq!(body_ok["results"][2]["error"], "FRAME_NOT_FOUND");

        // 5) Oversized batch rejected with 400 BATCH_TOO_LARGE
        let too_many: Vec<Value> = (0..=store::BATCH_OPEN_MAX_ITEMS)
            .map(|i| json!({ "session_id": "s_live", "seq": i }))
            .collect();
        let (st_big, _, body_big) = oneshot_json(
            &app,
            http::Method::POST,
            "/kernel/batch_open",
            Some(json!({ "items": too_many })),
        )
        .await;
        assert_eq!(st_big, StatusCode::BAD_REQUEST);
        assert_eq!(body_big["error"], "BATCH_TOO_LARGE");

        // 6) Concurrent /kernel/push + /kernel/search + /kernel/batch_open never deadlock or panic
        let mut tasks = Vec::new();
        for i in 0..8 {
            let a = app.clone();
            tasks.push(tokio::spawn(async move {
                let (st, _, _) = oneshot_json(
                    &a,
                    http::Method::POST,
                    "/kernel/push",
                    Some(json!({
                        "sessionId": "s_live",
                        "row": { "seq": 100 + i, "t": 2000 + i, "type": "u", "text": format!("并发测试 {i}") }
                    })),
                )
                .await;
                assert_eq!(st, StatusCode::OK);
            }));
            let a2 = app.clone();
            tasks.push(tokio::spawn(async move {
                let (st, _, _) = oneshot_json(
                    &a2,
                    http::Method::POST,
                    "/kernel/batch_open",
                    Some(json!({
                        "items": [{ "session_id": "s_live", "seq": 10 }]
                    })),
                )
                .await;
                assert_eq!(st, StatusCode::OK);
            }));
            let a3 = app.clone();
            tasks.push(tokio::spawn(async move {
                let req = http::Request::builder()
                    .method(http::Method::GET)
                    .uri("/kernel/search?q=你好")
                    .body(axum::body::Body::empty())
                    .unwrap();
                let resp = a3.oneshot(req).await.unwrap();
                assert_eq!(resp.status(), StatusCode::OK);
                let _ = resp.into_body().collect().await.unwrap();
            }));
        }
        for t in tasks {
            t.await.expect("concurrent task succeeded");
        }

        drop(app);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parking_lot_mutex_rwlock_survive_worker_panic_without_poison() {
        // Verify AppState synchronization primitives remain fully usable even after a thread panics.
        let mtx = Arc::new(SyncMutex::new(vec![1usize]));
        let rw = Arc::new(RwLock::new(42usize));
        let mtx_c = mtx.clone();
        let rw_c = rw.clone();
        let h = std::thread::spawn(move || {
            let mut m = mtx_c.lock();
            m.push(2);
            let mut w = rw_c.write();
            *w = 99;
            panic!("simulated panic while holding parking_lot locks");
        });
        assert!(h.join().is_err());
        // Locks must remain accessible without poisoning errors or deadlocks
        assert_eq!(*mtx.lock(), vec![1, 2]);
        assert_eq!(*rw.read(), 99);
    }

    #[test]
    fn test_resolve_max_threads_policy() {
        // Default: clamp(1, min(cores, 8))
        assert_eq!(resolve_max_threads(None, 0), 1);
        assert_eq!(resolve_max_threads(None, 1), 1);
        assert_eq!(resolve_max_threads(None, 4), 4);
        assert_eq!(resolve_max_threads(None, 8), 8);
        assert_eq!(resolve_max_threads(None, 12), 8);
        assert_eq!(resolve_max_threads(None, 64), 8);

        // Invalid / empty / zero env falls back to default
        assert_eq!(resolve_max_threads(Some(""), 12), 8);
        assert_eq!(resolve_max_threads(Some("abc"), 12), 8);
        assert_eq!(resolve_max_threads(Some("0"), 12), 8);
        assert_eq!(resolve_max_threads(Some("-2"), 12), 8);

        // Valid positive override clamps to [1, cores]
        assert_eq!(resolve_max_threads(Some("1"), 12), 1);
        assert_eq!(resolve_max_threads(Some("3"), 12), 3);
        assert_eq!(resolve_max_threads(Some("10"), 12), 10);
        assert_eq!(resolve_max_threads(Some("99"), 12), 12);
        assert_eq!(resolve_max_threads(Some("4"), 2), 2);
        assert_eq!(resolve_max_threads(Some(" 6 "), 12), 6);

        let actual = kernel_max_threads();
        assert!(actual >= 1);
    }
}
