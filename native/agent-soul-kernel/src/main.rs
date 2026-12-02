mod diagnose;
mod store;

use axum::{
    extract::{Path as AxumPath, Query, State},
    http::StatusCode,
    response::IntoResponse,
    routing::{get, post},
    Json, Router,
};
use diagnose::{diagnose_session_file, DiagnoseReport};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};
use store::{
    build_or_refresh_index, read_recent_frames, scan_sessions, search_all, search_session,
    IndexRow, KernelIndex, SessionMeta,
};
use tokio::net::TcpListener;
use tokio::sync::Mutex;

#[derive(Clone)]
struct AppState {
    data_dir: PathBuf,
    soul_root: Option<PathBuf>,
    started_at: Instant,
    index: Arc<RwLock<KernelIndex>>,
    build_lock: Arc<Mutex<()>>,
    diag_cache: Arc<RwLock<HashMap<String, CachedDiagnose>>>,
    diag_inflight: Arc<Mutex<HashMap<String, bool>>>,
    soul_cache: Arc<RwLock<Option<CachedSoul>>>,
    shutdown_tx: tokio::sync::watch::Sender<bool>,
}

#[derive(Clone)]
struct CachedDiagnose {
    at: Instant,
    report: DiagnoseReport,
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

fn current_rss_mb() -> u64 {
    #[cfg(windows)]
    unsafe {
        let mut c = std::mem::zeroed::<ProcessMemoryCounters>();
        c.cb = std::mem::size_of::<ProcessMemoryCounters>() as u32;
        if K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) != 0 {
            return (c.working_set_size as u64) / 1048576;
        }
    }
    0
}

fn scan_soul_dir(root: &Path) -> CachedSoul {
    let t0 = Instant::now();
    let skip_dirs = [
        "node_modules", ".git", "data", "_bak", "_backup", "_backups", ".cache", "dist", "build",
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
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_dir() {
                if skip_dirs.iter().any(|s| *s == name_s) {
                    continue;
                }
                stack.push((entry.path(), depth + 1));
            } else if ft.is_file() {
                let Some(ext) = entry.path().extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()) else {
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

async fn ensure_index(state: &AppState, fresh: bool) {
    let should_build = {
        let idx = state.index.read().unwrap();
        fresh || !idx.built
    };
    if !should_build {
        return;
    }
    let _guard = state.build_lock.lock().await;
    let still_needed = {
        let idx = state.index.read().unwrap();
        fresh || !idx.built
    };
    if !still_needed {
        return;
    }
    let data_dir = state.data_dir.clone();
    let prev_opt = {
        let idx = state.index.read().unwrap();
        if idx.built {
            Some(KernelIndex {
                built: idx.built,
                building: false,
                metas: idx.metas.clone(),
                rows_by_sid: idx.rows_by_sid.clone(),
                fp: idx.fp.clone(),
                total_rows: idx.total_rows,
                data_bytes: idx.data_bytes,
                cache_bytes: idx.cache_bytes,
                last_build_ms: idx.last_build_ms,
            })
        } else {
            None
        }
    };
    let built = tokio::task::spawn_blocking(move || {
        build_or_refresh_index(&data_dir, prev_opt.as_ref(), fresh)
    })
    .await;
    if let Ok(new_idx) = built {
        let mut w = state.index.write().unwrap();
        *w = new_idx;
    }
}

async fn health(State(st): State<AppState>) -> Json<Value> {
    let idx = st.index.read().unwrap();
    Json(json!({
        "ok": true,
        "engine": "rust",
        "pid": std::process::id(),
        "uptimeMs": st.started_at.elapsed().as_millis() as u64,
        "rssMB": current_rss_mb(),
        "indexBuilt": idx.built,
        "indexBuilding": idx.building,
        "indexRows": idx.total_rows,
        "sessions": idx.metas.len(),
        "dataBytes": idx.data_bytes,
        "cacheBytes": idx.cache_bytes,
        "lastBuildMs": idx.last_build_ms,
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
        let built = st.index.read().unwrap().built;
        if !built {
            let st_bg = st.clone();
            tokio::spawn(async move {
                ensure_index(&st_bg, false).await;
            });
        }
    }

    let (sessions_cnt, index_rows, built, data_bytes, cache_bytes, search_ms, search_hits) = {
        let idx = st.index.read().unwrap();
        if idx.built {
            let (sms, shits) = if let Some(first) = idx.metas.first() {
                let ts = Instant::now();
                let h = search_session(&idx, &first.id, "会话", 5000).len();
                (Some(ts.elapsed().as_millis() as u64), h)
            } else {
                (None, 0)
            };
            (
                idx.metas.len(),
                idx.total_rows,
                true,
                idx.data_bytes,
                idx.cache_bytes,
                sms,
                shits,
            )
        } else {
            let metas = scan_sessions(&data_dir, false);
            let (db, cb) = store::measure_disk_stats(&data_dir, &metas);
            (metas.len(), 0usize, false, db, cb, None, 0usize)
        }
    };

    Json(json!({
        "ok": true,
        "engine": "rust",
        "sessions": sessions_cnt,
        "indexRows": index_rows,
        "indexBuilt": built,
        "dataBytes": data_bytes,
        "cacheBytes": cache_bytes,
        "dataMB": ((data_bytes as f64 / 1048576.0) * 10.0).round() / 10.0,
        "cacheMB": ((cache_bytes as f64 / 1048576.0) * 10.0).round() / 10.0,
        "searchMs": search_ms,
        "searchHits": search_hits,
        "rssMB": current_rss_mb(),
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
        return Json(json!({ "ok": true, "hits": [], "tookMs": 0 }));
    }
    ensure_index(&st, false).await;
    let lim = q.limit.unwrap_or(100).clamp(1, 500);
    let idx = st.index.read().unwrap();
    let hits = if let Some(sid) = q.session.as_deref().filter(|s| !s.is_empty()) {
        search_session(&idx, sid, &needle, lim)
    } else {
        search_all(&idx, &needle, lim)
    };
    Json(json!({
        "ok": true,
        "engine": "rust",
        "hits": hits,
        "tookMs": t0.elapsed().as_millis() as u64,
    }))
}

#[derive(Deserialize)]
struct SessionsQuery {
    fresh: Option<String>,
}

async fn sessions_handler(State(st): State<AppState>, Query(q): Query<SessionsQuery>) -> Json<Value> {
    let t0 = Instant::now();
    let fresh = q.fresh.as_deref() == Some("1");
    let data_dir = st.data_dir.clone();
    let metas: Vec<SessionMeta> = tokio::task::spawn_blocking(move || scan_sessions(&data_dir, fresh))
        .await
        .unwrap_or_default();
    Json(json!({
        "ok": true,
        "engine": "rust",
        "sessions": metas,
        "tookMs": t0.elapsed().as_millis() as u64,
    }))
}

#[derive(Deserialize)]
struct RecentQuery {
    limit: Option<usize>,
}

async fn session_recent_handler(
    State(st): State<AppState>,
    AxumPath(sid): AxumPath<String>,
    Query(q): Query<RecentQuery>,
) -> impl IntoResponse {
    if sid.contains("..") || sid.contains('/') || sid.contains('\\') {
        return (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": "invalid session id" })));
    }
    let lim = q.limit.unwrap_or(60).clamp(1, 2000);
    let data_dir = st.data_dir.clone();
    let sid_clone = sid.clone();
    let res = tokio::task::spawn_blocking(move || read_recent_frames(&data_dir, &sid_clone, lim)).await;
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

async fn push_row_handler(
    State(st): State<AppState>,
    Json(payload): Json<PushRowPayload>,
) -> Json<Value> {
    let mut idx = st.index.write().unwrap();
    if idx.built {
        let lower = payload.row.text.to_lowercase();
        let entry = idx.rows_by_sid.entry(payload.session_id).or_default();
        entry.push(IndexRow {
            seq: payload.row.seq,
            t: payload.row.t.unwrap_or(0),
            kind: payload.row.kind,
            text: payload.row.text,
            lower,
        });
        idx.total_rows += 1;
    }
    Json(json!({ "ok": true }))
}

#[derive(Deserialize)]
struct DiagnoseQuery {
    session: Option<String>,
    kind: Option<String>,
    limit: Option<usize>,
    cached: Option<String>,
}

async fn diagnose_handler(State(st): State<AppState>, Query(q): Query<DiagnoseQuery>) -> Json<Value> {
    let t0 = Instant::now();
    let want_cached = q.cached.as_deref() == Some("1");
    let data_dir = st.data_dir.clone();
    let metas = tokio::task::spawn_blocking(move || scan_sessions(&data_dir, false))
        .await
        .unwrap_or_default();

    let target = if let Some(ref want) = q.session.as_deref().filter(|s| !s.is_empty()) {
        metas
            .iter()
            .find(|m| m.id == *want)
            .or_else(|| metas.iter().find(|m| m.id.contains(*want)))
            .cloned()
    } else {
        metas.first().cloned()
    };

    let Some(tmeta) = target else {
        return Json(json!({ "ok": false, "error": "没有会话" }));
    };

    let ttl = Duration::from_secs(600);
    if want_cached {
        let hit = {
            let map = st.diag_cache.read().unwrap();
            map.get(&tmeta.id).cloned()
        };
        if let Some(c) = hit {
            let stale = c.at.elapsed() > ttl;
            if stale {
                let st_bg = st.clone();
                let sid_bg = tmeta.id.clone();
                tokio::spawn(async move {
                    run_diagnose_bg(st_bg, sid_bg).await;
                });
            }
            return format_diagnose_response(&tmeta.id, &c.report, q.kind.as_deref(), q.limit.unwrap_or(30), true, stale, t0.elapsed().as_millis() as u64);
        }
        // 冷启动时在后台跑，同时最多等 250ms —— 小会话当场出数，大会话绝不拖垮 /api/organs
        let st_bg = st.clone();
        let sid_bg = tmeta.id.clone();
        let handle = tokio::spawn(async move { run_diagnose_bg(st_bg, sid_bg).await });
        match tokio::time::timeout(Duration::from_millis(250), handle).await {
            Ok(Ok(Some(rep))) => {
                return format_diagnose_response(&tmeta.id, &rep, q.kind.as_deref(), q.limit.unwrap_or(30), false, false, t0.elapsed().as_millis() as u64);
            }
            _ => {
                return Json(json!({
                    "ok": true,
                    "engine": "rust",
                    "pending": true,
                    "session": tmeta.id,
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

    let frames_path = st.data_dir.join("sessions").join(&tmeta.id).join("frames.jsonl");
    let res = tokio::task::spawn_blocking(move || diagnose_session_file(&frames_path)).await;
    match res {
        Ok(Ok(rep)) => {
            st.diag_cache.write().unwrap().insert(
                tmeta.id.clone(),
                CachedDiagnose {
                    at: Instant::now(),
                    report: rep.clone(),
                },
            );
            format_diagnose_response(&tmeta.id, &rep, q.kind.as_deref(), q.limit.unwrap_or(30), false, false, t0.elapsed().as_millis() as u64)
        }
        Ok(Err(err)) => Json(json!({ "ok": false, "error": err })),
        Err(e) => Json(json!({ "ok": false, "error": e.to_string() })),
    }
}

async fn run_diagnose_bg(st: AppState, sid: String) -> Option<DiagnoseReport> {
    {
        let mut inflight = st.diag_inflight.lock().await;
        if inflight.contains_key(&sid) {
            return None;
        }
        inflight.insert(sid.clone(), true);
    }
    let frames_path = st.data_dir.join("sessions").join(&sid).join("frames.jsonl");
    let res = tokio::task::spawn_blocking(move || diagnose_session_file(&frames_path)).await;
    let out = match res {
        Ok(Ok(rep)) => {
            st.diag_cache.write().unwrap().insert(
                sid.clone(),
                CachedDiagnose {
                    at: Instant::now(),
                    report: rep.clone(),
                },
            );
            Some(rep)
        }
        _ => None,
    };
    st.diag_inflight.lock().await.remove(&sid);
    out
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
        .filter(|c| want_kind.filter(|k| !k.is_empty()).map(|k| c.kind == k).unwrap_or(true))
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
        let c = st.soul_cache.read().unwrap();
        if let Some(hit) = c.as_ref() {
            if hit.root == root.to_string_lossy() && hit.at.elapsed() <= ttl {
                return Json(json!({ "ok": true, "engine": "rust", "cached": true, "data": hit }));
            }
        }
    }
    let root_bg = root.clone();
    let scanned = tokio::task::spawn_blocking(move || scan_soul_dir(&root_bg)).await;
    match scanned {
        Ok(res) => {
            *st.soul_cache.write().unwrap() = Some(res.clone());
            Json(json!({ "ok": true, "engine": "rust", "cached": false, "data": res }))
        }
        Err(e) => Json(json!({ "ok": false, "error": e.to_string() })),
    }
}

async fn shutdown_handler(State(st): State<AppState>) -> Json<Value> {
    let _ = st.shutdown_tx.send(true);
    Json(json!({ "ok": true, "shuttingDown": true }))
}

fn parse_args() -> (PathBuf, u16, Option<PathBuf>) {
    let mut args = std::env::args().skip(1);
    let mut data_dir = PathBuf::from("data");
    let mut port: u16 = 0;
    let mut soul_root: Option<PathBuf> = None;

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
            _ => {}
        }
    }
    (data_dir, port, soul_root)
}

#[tokio::main]
async fn main() {
    let (data_dir, port, soul_root) = parse_args();
    let (shutdown_tx, mut shutdown_rx) = tokio::sync::watch::channel(false);

    let state = AppState {
        data_dir,
        soul_root,
        started_at: Instant::now(),
        index: Arc::new(RwLock::new(KernelIndex::default())),
        build_lock: Arc::new(Mutex::new(())),
        diag_cache: Arc::new(RwLock::new(HashMap::new())),
        diag_inflight: Arc::new(Mutex::new(HashMap::new())),
        soul_cache: Arc::new(RwLock::new(None)),
        shutdown_tx,
    };

    // 启动即异步构建索引 + 预热最新会话诊断（绝不卡绑定端口）
    let st_warm = state.clone();
    tokio::spawn(async move {
        ensure_index(&st_warm, false).await;
        let top_sid = st_warm.index.read().unwrap().metas.first().map(|m| m.id.clone());
        if let Some(sid) = top_sid {
            run_diagnose_bg(st_warm, sid).await;
        }
    });

    // 若从标准输入关闭（父进程退出），跟随优雅退出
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

    let app = Router::new()
        .route("/kernel/health", get(health))
        .route("/kernel/overview", get(overview))
        .route("/kernel/search", get(search_handler))
        .route("/kernel/sessions", get(sessions_handler))
        .route("/kernel/sessions/{id}/recent", get(session_recent_handler))
        .route("/kernel/push", post(push_row_handler))
        .route("/kernel/diagnose", get(diagnose_handler))
        .route("/kernel/soul-scan", get(soul_scan_handler))
        .route("/kernel/shutdown", post(shutdown_handler))
        .with_state(state);

    let listener = TcpListener::bind(("127.0.0.1", port))
        .await
        .expect("bind loopback failed");
    let actual_port = listener.local_addr().unwrap().port();
    println!(
        "{}",
        json!({ "ready": true, "port": actual_port, "pid": std::process::id() })
    );

    axum::serve(listener, app)
        .with_graceful_shutdown(async move {
            let _ = shutdown_rx.wait_for(|v| *v).await;
        })
        .await
        .expect("axum serve failed");
}
