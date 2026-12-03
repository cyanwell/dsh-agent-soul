use crate::config::validate_target_url;
use crate::models::{
    DshTurboStatusResponse, DualCoreStatusResponse, EchoGraphResponse, EchoOpenResponse,
    EchoSearchResponse, FederationMessagesResponse, FederationPeersResponse, FederationSendRequest,
    HarnessStatusResponse, HarnessesResponse, HealthResponse, HmmActionResponse,
    HmmObserveResponse, HmmStateResponse, LedgerAppendRequest, LedgerAppendResponse,
    LedgerListResponse, LedgerStatsResponse, LedgerTraceResponse, PluginSnapshotsResponse,
    PluginsViewResponse, SearchResponse, StatusResponse,
};
use bytes::Bytes;
use http::{Method, Request, StatusCode};
use http_body_util::{BodyExt, Full};
use hyper_util::rt::TokioIo;
use serde_json::{json, Value};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::net::TcpStream;
use tokio::runtime::Runtime;
use url::Url;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchMode {
    EchoFts,
    EchoGraph,
    SessionFrames,
    RustKernel,
}

impl SearchMode {
    pub const ALL: [Self; 4] = [
        Self::EchoFts,
        Self::EchoGraph,
        Self::SessionFrames,
        Self::RustKernel,
    ];

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::EchoFts => "ECHO 词/摘要真索引",
            Self::EchoGraph => "ECHO 图记忆联想",
            Self::SessionFrames => "会话帧库 /api/search",
            Self::RustKernel => "Rust 2-gram",
        }
    }

    pub fn tag(self) -> &'static str {
        match self {
            Self::EchoFts => "FTS5",
            Self::EchoGraph => "GRAPH",
            Self::SessionFrames => "FRAME",
            Self::RustKernel => "RUST",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EchoSurface {
    Both,
    Words,
    Summaries,
}

impl EchoSurface {
    pub const ALL: [Self; 3] = [Self::Both, Self::Words, Self::Summaries];

    pub fn as_param(self) -> &'static str {
        match self {
            Self::Both => "both",
            Self::Words => "words",
            Self::Summaries => "summaries",
        }
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Both => "全部表面",
            Self::Words => "原始词句",
            Self::Summaries => "压缩摘要",
        }
    }
}

#[derive(Debug, Clone)]
pub enum ApiEvent {
    Health {
        result: Result<HealthResponse, String>,
        latency_ms: u64,
    },
    Status(Result<StatusResponse, String>),
    Harnesses(Result<HarnessesResponse, String>),
    Search {
        endpoint: String,
        result: Result<SearchResponse, String>,
        client_ms: u64,
    },
    EchoSearch {
        endpoint: String,
        result: Result<EchoSearchResponse, String>,
        client_ms: u64,
    },
    EchoGraph {
        endpoint: String,
        result: Result<EchoGraphResponse, String>,
        client_ms: u64,
    },
    EchoOpen {
        ptr: String,
        result: Result<EchoOpenResponse, String>,
    },
    LedgerStats(Result<LedgerStatsResponse, String>),
    LedgerList(Result<LedgerListResponse, String>),
    LedgerAppend(Result<LedgerAppendResponse, String>),
    LedgerTrace {
        row_id: i64,
        result: Result<LedgerTraceResponse, String>,
    },
    HmmState(Result<HmmStateResponse, String>),
    HmmObserve(Result<HmmObserveResponse, String>),
    HmmAck(Result<HmmActionResponse, String>),
    HmmReset(Result<HmmActionResponse, String>),
    Plugins(Result<PluginsViewResponse, String>),
    PluginSnapshots(Result<PluginSnapshotsResponse, String>),
    PluginAction {
        ok: bool,
        message: String,
    },
    HarnessStatus(Result<HarnessStatusResponse, String>),
    DshTurboStatus(Result<DshTurboStatusResponse, String>),
    DshTurboAction {
        ok: bool,
        message: String,
    },
    DualCoreStatus(Result<DualCoreStatusResponse, String>),
    DualCoreProbe {
        ok: bool,
        latency_ms: u64,
        message: String,
    },
    FederationPeers(Result<FederationPeersResponse, String>),
    FederationInbox {
        peer: String,
        result: Result<FederationMessagesResponse, String>,
    },
    FederationMessages(Result<FederationMessagesResponse, String>),
    FederationSend {
        ok: bool,
        message: String,
    },
    AvatarAsset {
        key: &'static str,
        bytes: Vec<u8>,
    },
}

#[derive(Debug, Clone)]
pub struct ApiClientConfig {
    pub base_url: String,
    pub token: Option<String>,
}

pub struct ApiHub {
    rt: Runtime,
    cfg: Arc<ApiClientConfig>,
    tx: Sender<ApiEvent>,
    rx: Receiver<ApiEvent>,
}

impl ApiHub {
    pub fn new(base_url: String, token: Option<String>) -> Result<Self, String> {
        let safe_url = validate_target_url(&base_url)?;
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .thread_name("as-desktop-net")
            .build()
            .map_err(|e| format!("初始化 Tokio 运行时失败: {e}"))?;
        let (tx, rx) = mpsc::channel();
        Ok(Self {
            rt,
            cfg: Arc::new(ApiClientConfig {
                base_url: safe_url,
                token,
            }),
            tx,
            rx,
        })
    }

    pub fn try_recv(&self) -> Option<ApiEvent> {
        self.rx.try_recv().ok()
    }

    /// 同步探活一次 `/api/health`（启动阶段决定“无感接管”还是“后台拉起 Core”）。
    pub fn probe_health_blocking(&self, timeout_ms: u64) -> Option<HealthResponse> {
        let cfg = Arc::clone(&self.cfg);
        self.rt.block_on(async move {
            let (status, body) =
                http_request(&cfg, Method::GET, "/api/health", None, Duration::from_millis(timeout_ms))
                    .await
                    .ok()?;
            if !status.is_success() {
                return None;
            }
            let h: HealthResponse = serde_json::from_slice(&body).ok()?;
            if h.ok {
                Some(h)
            } else {
                None
            }
        })
    }

    /// 退出前优雅请求 `POST /api/shutdown`（仅由本端拉起的 Core 才调用）。
    pub fn request_graceful_shutdown_blocking(&self) {
        let cfg = Arc::clone(&self.cfg);
        let _ = self.rt.block_on(async move {
            let _ = http_request(
                &cfg,
                Method::POST,
                "/api/shutdown",
                Some(b"{}".to_vec()),
                Duration::from_millis(900),
            )
            .await;
        });
    }

    pub fn fetch_health(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let t0 = Instant::now();
            let res = get_json::<HealthResponse>(&cfg, "/api/health", Duration::from_secs(4)).await;
            let _ = tx.send(ApiEvent::Health {
                result: res,
                latency_ms: t0.elapsed().as_millis() as u64,
            });
        });
    }

    pub fn fetch_status(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let res = get_json::<StatusResponse>(&cfg, "/api/status", Duration::from_secs(6)).await;
            let _ = tx.send(ApiEvent::Status(res));
        });
    }

    pub fn fetch_harnesses(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let res =
                get_json::<HarnessesResponse>(&cfg, "/api/harnesses", Duration::from_secs(5)).await;
            let _ = tx.send(ApiEvent::Harnesses(res));
        });
    }

    /// 统一 4 路检索引擎入口：
    /// - `EchoFts`       -> `GET /api/echo/search?q=...&surface=...&limit=...`
    /// - `EchoGraph`     -> `GET /api/echo/graph?q=...&limit=...&session=...`
    /// - `SessionFrames` -> `GET /api/search?q=...&limit=...`
    /// - `RustKernel`    -> `GET /api/kernel/search` (fallback `/api/sessions/search`)
    pub fn search_unified(
        &self,
        query: String,
        mode: SearchMode,
        surface: EchoSurface,
        limit: usize,
        hmm_session: Option<String>,
    ) {
        match mode {
            SearchMode::EchoFts => self.search_echo_fts(query, surface, limit),
            SearchMode::EchoGraph => self.search_echo_graph(query, limit.min(25), hmm_session),
            SearchMode::SessionFrames | SearchMode::RustKernel => {
                self.search_legacy_frames(query, mode, limit)
            }
        }
    }

    pub fn search_echo_fts(&self, query: String, surface: EchoSurface, limit: usize) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let t0 = Instant::now();
            let encoded = url::form_urlencoded::Serializer::new(String::new())
                .append_pair("q", &query)
                .append_pair("surface", surface.as_param())
                .append_pair("limit", &limit.clamp(1, 50).to_string())
                .finish();
            let ep = format!("/api/echo/search?{encoded}");
            let res = match http_request(&cfg, Method::GET, &ep, None, Duration::from_secs(10)).await
            {
                Ok((status, body)) => match serde_json::from_slice::<EchoSearchResponse>(&body) {
                    Ok(parsed) => {
                        if status.is_success() || parsed.error.is_some() || parsed.hint.is_some() {
                            Ok(parsed)
                        } else {
                            Err(extract_error_text(status, &body))
                        }
                    }
                    Err(e) => {
                        if !status.is_success() {
                            Err(extract_error_text(status, &body))
                        } else {
                            Err(format!("解析 ECHO 真索引响应失败: {e}"))
                        }
                    }
                },
                Err(e) => Err(e),
            };
            let _ = tx.send(ApiEvent::EchoSearch {
                endpoint: ep,
                result: res,
                client_ms: t0.elapsed().as_millis() as u64,
            });
        });
    }

    pub fn search_echo_graph(&self, query: String, limit: usize, hmm_session: Option<String>) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let t0 = Instant::now();
            let ep = {
                let mut ser = url::form_urlencoded::Serializer::new(String::new());
                ser.append_pair("q", &query);
                ser.append_pair("limit", &limit.clamp(1, 50).to_string());
                if let Some(s) = hmm_session.as_deref().filter(|v| !v.trim().is_empty()) {
                    ser.append_pair("session", s.trim());
                }
                format!("/api/echo/graph?{}", ser.finish())
            };
            let res = match http_request(&cfg, Method::GET, &ep, None, Duration::from_secs(8)).await
            {
                Ok((status, body)) => match serde_json::from_slice::<EchoGraphResponse>(&body) {
                    Ok(parsed) => {
                        if status.is_success() || parsed.error.is_some() {
                            Ok(parsed)
                        } else {
                            Err(extract_error_text(status, &body))
                        }
                    }
                    Err(e) => {
                        if !status.is_success() {
                            Err(extract_error_text(status, &body))
                        } else {
                            Err(format!("解析 ECHO 图记忆响应失败: {e}"))
                        }
                    }
                },
                Err(e) => Err(e),
            };
            let _ = tx.send(ApiEvent::EchoGraph {
                endpoint: ep,
                result: res,
                client_ms: t0.elapsed().as_millis() as u64,
            });
        });
    }

    pub fn open_echo_ptr(&self, ptr: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let encoded = url::form_urlencoded::Serializer::new(String::new())
                .append_pair("ptr", &ptr)
                .append_pair("context", "3")
                .finish();
            let ep = format!("/api/echo/open?{encoded}");
            let res = match http_request(&cfg, Method::GET, &ep, None, Duration::from_secs(6)).await
            {
                Ok((status, body)) => match serde_json::from_slice::<EchoOpenResponse>(&body) {
                    Ok(parsed) => {
                        if status.is_success() || parsed.error.is_some() {
                            Ok(parsed)
                        } else {
                            Err(extract_error_text(status, &body))
                        }
                    }
                    Err(e) => {
                        if !status.is_success() {
                            Err(extract_error_text(status, &body))
                        } else {
                            Err(format!("解析一手原文失败: {e}"))
                        }
                    }
                },
                Err(e) => Err(e),
            };
            let _ = tx.send(ApiEvent::EchoOpen { ptr, result: res });
        });
    }

    fn search_legacy_frames(&self, query: String, mode: SearchMode, limit: usize) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let t0 = Instant::now();
            let encoded = url::form_urlencoded::Serializer::new(String::new())
                .append_pair("q", &query)
                .append_pair("limit", &limit.clamp(1, 50).to_string())
                .finish();

            let candidates: Vec<String> = match mode {
                SearchMode::RustKernel => vec![
                    format!("/api/kernel/search?{encoded}"),
                    format!("/api/sessions/search?{encoded}"),
                ],
                _ => vec![format!("/api/search?{encoded}")],
            };

            let mut used_ep = candidates[0].clone();
            let mut last_err = String::from("无可用检索端点");
            let mut final_res: Option<SearchResponse> = None;

            for ep in candidates {
                used_ep = ep.clone();
                match http_request(&cfg, Method::GET, &ep, None, Duration::from_secs(9)).await {
                    Ok((status, body)) if status.is_success() => {
                        match serde_json::from_slice::<SearchResponse>(&body) {
                            Ok(mut parsed) => {
                                if parsed.engine.is_none() {
                                    parsed.engine = Some(
                                        if ep.contains("sessions") || ep.contains("kernel") {
                                            "rust-2gram".to_string()
                                        } else {
                                            "session-frames".to_string()
                                        },
                                    );
                                }
                                final_res = Some(parsed);
                                break;
                            }
                            Err(e) => {
                                last_err = format!("解析检索结果失败: {e}");
                            }
                        }
                    }
                    Ok((status, _)) if status == StatusCode::NOT_FOUND => continue,
                    Ok((status, body)) => {
                        last_err = extract_error_text(status, &body);
                        break;
                    }
                    Err(e) => {
                        last_err = e;
                        break;
                    }
                }
            }

            let _ = tx.send(ApiEvent::Search {
                endpoint: used_ep,
                result: final_res.ok_or(last_err),
                client_ms: t0.elapsed().as_millis() as u64,
            });
        });
    }

    // ── v1.5.0 SQLite《墨》主动记忆账本 (/api/ledger/*) ─────────────────────

    pub fn fetch_ledger_stats(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let res =
                get_json::<LedgerStatsResponse>(&cfg, "/api/ledger/stats", Duration::from_secs(5))
                    .await;
            let _ = tx.send(ApiEvent::LedgerStats(res));
        });
    }

    pub fn fetch_ledger_list(
        &self,
        limit: usize,
        filter_type: Option<String>,
        query: Option<String>,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let ep = {
                let mut ser = url::form_urlencoded::Serializer::new(String::new());
                ser.append_pair("limit", &limit.clamp(1, 200).to_string());
                if let Some(t) = filter_type.as_deref().filter(|s| !s.trim().is_empty()) {
                    ser.append_pair("type", t.trim());
                }
                if let Some(q) = query.as_deref().filter(|s| !s.trim().is_empty()) {
                    ser.append_pair("q", q.trim());
                }
                format!("/api/ledger/list?{}", ser.finish())
            };
            let res = get_json::<LedgerListResponse>(&cfg, &ep, Duration::from_secs(5)).await;
            let _ = tx.send(ApiEvent::LedgerList(res));
        });
    }

    pub fn append_ledger(&self, req: LedgerAppendRequest) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let payload = serde_json::to_vec(&req).unwrap_or_default();
            let res = match http_request(
                &cfg,
                Method::POST,
                "/api/ledger/append",
                Some(payload),
                Duration::from_secs(6),
            )
            .await
            {
                Ok((status, body)) => match serde_json::from_slice::<LedgerAppendResponse>(&body) {
                    Ok(mut parsed) => {
                        if !status.is_success() && parsed.ok {
                            parsed.ok = false;
                        }
                        if !parsed.ok && parsed.error.is_none() {
                            parsed.error = Some(extract_error_text(status, &body));
                        }
                        Ok(parsed)
                    }
                    Err(e) => {
                        if !status.is_success() {
                            Err(extract_error_text(status, &body))
                        } else {
                            Err(format!("解析写入《墨》响应失败: {e}"))
                        }
                    }
                },
                Err(e) => Err(e),
            };
            let _ = tx.send(ApiEvent::LedgerAppend(res));
        });
    }

    pub fn trace_ledger(&self, row_id: i64) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let ep = format!("/api/ledger/trace/{row_id}");
            let res = match http_request(&cfg, Method::GET, &ep, None, Duration::from_secs(6)).await
            {
                Ok((status, body)) => match serde_json::from_slice::<LedgerTraceResponse>(&body) {
                    Ok(parsed) => Ok(parsed),
                    Err(e) => {
                        if !status.is_success() {
                            Err(extract_error_text(status, &body))
                        } else {
                            Err(format!("解析门牌溯源失败: {e}"))
                        }
                    }
                },
                Err(e) => Err(e),
            };
            let _ = tx.send(ApiEvent::LedgerTrace {
                row_id,
                result: res,
            });
        });
    }

    // ── v1.5.0 HMM 图脉冲 · Top-1 主动推送 (/api/echo/hmm/*) ────────────────

    pub fn fetch_hmm_state(&self, session: Option<String>) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let ep = match session.as_deref().filter(|s| !s.trim().is_empty()) {
                Some(sid) => {
                    let qs = url::form_urlencoded::Serializer::new(String::new())
                        .append_pair("session", sid.trim())
                        .finish();
                    format!("/api/echo/hmm/state?{qs}")
                }
                None => "/api/echo/hmm/state".to_string(),
            };
            let res = get_json::<HmmStateResponse>(&cfg, &ep, Duration::from_secs(5)).await;
            let _ = tx.send(ApiEvent::HmmState(res));
        });
    }

    pub fn observe_hmm(&self, session_id: String, text: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let payload = serde_json::to_vec(&json!({
                "sessionId": session_id,
                "text": text,
            }))
            .unwrap_or_default();
            let res = match http_request(
                &cfg,
                Method::POST,
                "/api/echo/hmm/observe",
                Some(payload),
                Duration::from_secs(8),
            )
            .await
            {
                Ok((status, body)) => match serde_json::from_slice::<HmmObserveResponse>(&body) {
                    Ok(parsed) => {
                        if status.is_success() || parsed.error.is_some() {
                            Ok(parsed)
                        } else {
                            Err(extract_error_text(status, &body))
                        }
                    }
                    Err(e) => {
                        if !status.is_success() {
                            Err(extract_error_text(status, &body))
                        } else {
                            Err(format!("解析 HMM 观测响应失败: {e}"))
                        }
                    }
                },
                Err(e) => Err(e),
            };
            let _ = tx.send(ApiEvent::HmmObserve(res));
        });
    }

    pub fn ack_hmm(
        &self,
        session_id: String,
        ptr: Option<String>,
        node_id: Option<String>,
        sid: Option<String>,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let mut body_obj = serde_json::Map::new();
            body_obj.insert("sessionId".into(), json!(session_id));
            if let Some(p) = ptr.filter(|s| !s.trim().is_empty()) {
                body_obj.insert("ptr".into(), json!(p));
            }
            if let Some(n) = node_id.filter(|s| !s.trim().is_empty()) {
                body_obj.insert("nodeId".into(), json!(n));
            }
            if let Some(s) = sid.filter(|s| !s.trim().is_empty()) {
                body_obj.insert("sid".into(), json!(s));
            }
            let payload = serde_json::to_vec(&Value::Object(body_obj)).unwrap_or_default();
            let res = match http_request(
                &cfg,
                Method::POST,
                "/api/echo/hmm/ack",
                Some(payload),
                Duration::from_secs(6),
            )
            .await
            {
                Ok((status, body)) => match serde_json::from_slice::<HmmActionResponse>(&body) {
                    Ok(mut parsed) => {
                        if !status.is_success() && parsed.ok {
                            parsed.ok = false;
                        }
                        if !parsed.ok && parsed.error.is_none() {
                            parsed.error = Some(extract_error_text(status, &body));
                        }
                        Ok(parsed)
                    }
                    Err(e) => {
                        if !status.is_success() {
                            Err(extract_error_text(status, &body))
                        } else {
                            Err(format!("解析 HMM 采纳响应失败: {e}"))
                        }
                    }
                },
                Err(e) => Err(e),
            };
            let _ = tx.send(ApiEvent::HmmAck(res));
        });
    }

    pub fn reset_hmm(&self, session_id: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let payload = serde_json::to_vec(&json!({ "sessionId": session_id })).unwrap_or_default();
            let res = match http_request(
                &cfg,
                Method::POST,
                "/api/echo/hmm/reset",
                Some(payload),
                Duration::from_secs(5),
            )
            .await
            {
                Ok((status, body)) => match serde_json::from_slice::<HmmActionResponse>(&body) {
                    Ok(mut parsed) => {
                        if !status.is_success() && parsed.ok {
                            parsed.ok = false;
                        }
                        if !parsed.ok && parsed.error.is_none() {
                            parsed.error = Some(extract_error_text(status, &body));
                        }
                        Ok(parsed)
                    }
                    Err(e) => {
                        if !status.is_success() {
                            Err(extract_error_text(status, &body))
                        } else {
                            Err(format!("解析 HMM 重置响应失败: {e}"))
                        }
                    }
                },
                Err(e) => Err(e),
            };
            let _ = tx.send(ApiEvent::HmmReset(res));
        });
    }

    pub fn fetch_plugins(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let res =
                get_json::<PluginsViewResponse>(&cfg, "/api/plugins", Duration::from_secs(4)).await;
            let _ = tx.send(ApiEvent::Plugins(res));
        });
    }

    pub fn fetch_plugin_snapshots(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let res = get_json::<PluginSnapshotsResponse>(
                &cfg,
                "/api/plugins/snapshots",
                Duration::from_secs(4),
            )
            .await;
            let _ = tx.send(ApiEvent::PluginSnapshots(res));
        });
    }

    pub fn create_plugin_snapshot(&self, reason: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let payload = serde_json::to_vec(&json!({ "reason": reason })).unwrap_or_default();
            match post_json_value(&cfg, "/api/plugins/snapshots", payload, Duration::from_secs(5))
                .await
            {
                Ok(v) => {
                    let ok = v.get("ok").and_then(|x| x.as_bool()).unwrap_or(true);
                    let id = v
                        .pointer("/snapshot/id")
                        .and_then(|x| x.as_str())
                        .unwrap_or("ok");
                    let _ = tx.send(ApiEvent::PluginAction {
                        ok,
                        message: if ok {
                            format!("已拍摄时光机快照: {id}")
                        } else {
                            v.get("error")
                                .and_then(|x| x.as_str())
                                .unwrap_or("拍摄快照失败")
                                .to_string()
                        },
                    });
                }
                Err(e) => {
                    let _ = tx.send(ApiEvent::PluginAction {
                        ok: false,
                        message: e,
                    });
                }
            }
        });
    }

    pub fn plugin_action(&self, plugin_id: String, action: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let path = format!("/api/plugins/{}/{}", encode_segment(&plugin_id), action);
            let body = if action == "reload" {
                b"{\"rollbackOnError\":true,\"reason\":\"native-desktop\"}".to_vec()
            } else {
                b"{}".to_vec()
            };
            match post_json_value(&cfg, &path, body, Duration::from_secs(6)).await {
                Ok(v) => {
                    let ok = v.get("ok").and_then(|x| x.as_bool()).unwrap_or(false);
                    let new_rev = v
                        .pointer("/plugin/rev")
                        .and_then(|x| x.as_u64())
                        .or_else(|| v.get("rev").and_then(|x| x.as_u64()));
                    let msg = if ok {
                        match (action.as_str(), new_rev) {
                            ("reload", Some(r)) => format!("插件 {plugin_id} 热重载成功 (rev {r})"),
                            ("reload", None) => format!("插件 {plugin_id} 热重载成功"),
                            ("enable", _) => format!("插件 {plugin_id} 已启用"),
                            ("disable", _) => format!("插件 {plugin_id} 已停用"),
                            _ => format!("插件 {plugin_id} {action} 成功"),
                        }
                    } else {
                        v.get("error")
                            .and_then(|x| x.as_str())
                            .unwrap_or("插件操作失败")
                            .to_string()
                    };
                    let _ = tx.send(ApiEvent::PluginAction {
                        ok,
                        message: msg,
                    });
                }
                Err(e) => {
                    let _ = tx.send(ApiEvent::PluginAction {
                        ok: false,
                        message: e,
                    });
                }
            }
        });
    }

    pub fn rollback_plugin_snapshot(&self, snapshot_id: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&json!({ "snapshotId": snapshot_id })).unwrap_or_default();
            match post_json_value(&cfg, "/api/plugins/rollback", body, Duration::from_secs(8)).await
            {
                Ok(v) => {
                    let ok = v.get("ok").and_then(|x| x.as_bool()).unwrap_or(false);
                    let msg = if ok {
                        format!("已回滚至快照 {snapshot_id}")
                    } else {
                        v.get("error")
                            .and_then(|x| x.as_str())
                            .unwrap_or("回滚快照失败")
                            .to_string()
                    };
                    let _ = tx.send(ApiEvent::PluginAction {
                        ok,
                        message: msg,
                    });
                }
                Err(e) => {
                    let _ = tx.send(ApiEvent::PluginAction {
                        ok: false,
                        message: e,
                    });
                }
            }
        });
    }

    pub fn fetch_harness_status(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let res =
                get_json::<HarnessStatusResponse>(&cfg, "/api/harness/status", Duration::from_secs(4))
                    .await;
            let _ = tx.send(ApiEvent::HarnessStatus(res));
        });
    }

    pub fn fetch_dsh_turbo_status(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let res = get_json::<DshTurboStatusResponse>(
                &cfg,
                "/api/dsh-turbo/status",
                Duration::from_secs(4),
            )
            .await;
            let _ = tx.send(ApiEvent::DshTurboStatus(res));
        });
    }

    pub fn dsh_turbo_action(&self, action: &str, listen_port: u16, upstream_port: u16) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let action = action.to_string();
        self.rt.spawn(async move {
            let path = format!("/api/dsh-turbo/{action}");
            let body = if action == "start" {
                serde_json::to_vec(&json!({
                    "listenPort": listen_port,
                    "upstreamPort": upstream_port,
                    "upstreamUrl": format!("http://127.0.0.1:{upstream_port}"),
                }))
                .unwrap_or_else(|_| b"{}".to_vec())
            } else {
                b"{}".to_vec()
            };
            match post_json_value(&cfg, &path, body, Duration::from_secs(6)).await {
                Ok(v) => {
                    let ok = v.get("ok").and_then(|x| x.as_bool()).unwrap_or(false);
                    let msg = if ok {
                        match action.as_str() {
                            "start" => format!("Rust DSH Turbo 反代已启动 (127.0.0.1:{listen_port})"),
                            "stop" => "Rust DSH Turbo 反代已停止".to_string(),
                            "purge" => "DSH Turbo 静态 LRU 缓存已清空".to_string(),
                            _ => format!("DSH Turbo {action} 完成"),
                        }
                    } else {
                        v.get("error")
                            .and_then(|x| x.as_str())
                            .unwrap_or("DSH Turbo 操作失败")
                            .to_string()
                    };
                    let _ = tx.send(ApiEvent::DshTurboAction {
                        ok,
                        message: msg,
                    });
                }
                Err(e) => {
                    let _ = tx.send(ApiEvent::DshTurboAction {
                        ok: false,
                        message: e,
                    });
                }
            }
        });
    }

    pub fn fetch_dualcore_status(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            // 优先 /api/dualcore/status，若 404 自动回退到 peer-watchdog 插件动态路由 /api/p/watchdog/status
            let mut last_err = String::from("双核看护接口不可用");
            let mut parsed: Option<DualCoreStatusResponse> = None;
            for path in ["/api/dualcore/status", "/api/p/watchdog/status"] {
                match http_request(&cfg, Method::GET, path, None, Duration::from_secs(4)).await {
                    Ok((st, body)) if st.is_success() => {
                        match serde_json::from_slice::<DualCoreStatusResponse>(&body) {
                            Ok(v) => {
                                parsed = Some(v);
                                break;
                            }
                            Err(e) => last_err = format!("解析双核状态失败: {e}"),
                        }
                    }
                    Ok((st, _)) if st == StatusCode::NOT_FOUND => continue,
                    Ok((st, body)) => {
                        last_err = extract_error_text(st, &body);
                        break;
                    }
                    Err(e) => {
                        last_err = e;
                        break;
                    }
                }
            }
            let _ = tx.send(ApiEvent::DualCoreStatus(parsed.ok_or(last_err)));
        });
    }

    pub fn probe_dualcore(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let t0 = Instant::now();
            let mut last_err = String::from("双核探测接口不可用");
            let mut outcome: Option<(bool, String)> = None;
            for path in ["/api/dualcore/probe", "/api/p/watchdog/probe"] {
                match http_request(
                    &cfg,
                    Method::POST,
                    path,
                    Some(b"{}".to_vec()),
                    Duration::from_secs(6),
                )
                .await
                {
                    Ok((st, body)) if st.is_success() => {
                        let v: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                        let ok = v.get("ok").and_then(|x| x.as_bool()).unwrap_or(true);
                        let summary = if let Some(dsh) = v.pointer("/results/dsh") {
                            let state = dsh.get("state").and_then(|x| x.as_str()).unwrap_or("unknown");
                            let ms = dsh
                                .get("latencyMs")
                                .and_then(|x| x.as_u64())
                                .map(|m| format!("{m}ms"))
                                .unwrap_or_else(|| "—".into());
                            let err = dsh
                                .get("lastError")
                                .and_then(|x| x.as_str())
                                .map(|s| format!(" · {s}"))
                                .unwrap_or_default();
                            format!("双核探测完成: DSH={state} (延迟 {ms}{err})")
                        } else {
                            format!("双核探测完成 ({path})")
                        };
                        outcome = Some((ok, summary));
                        break;
                    }
                    Ok((st, _)) if st == StatusCode::NOT_FOUND => continue,
                    Ok((st, body)) => {
                        last_err = extract_error_text(st, &body);
                        break;
                    }
                    Err(e) => {
                        last_err = e;
                        break;
                    }
                }
            }
            let latency_ms = t0.elapsed().as_millis() as u64;
            let (ok, message) = outcome.unwrap_or((false, last_err));
            let _ = tx.send(ApiEvent::DualCoreProbe {
                ok,
                latency_ms,
                message,
            });
        });
    }

    pub fn fetch_federation_peers(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let res = get_json::<FederationPeersResponse>(
                &cfg,
                "/api/federation/peers",
                Duration::from_secs(4),
            )
            .await;
            let _ = tx.send(ApiEvent::FederationPeers(res));
        });
    }

    pub fn fetch_federation_inbox(&self, peer: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let qs = url::form_urlencoded::Serializer::new(String::new())
                .append_pair("peer", &peer)
                .append_pair("unreadOnly", "false")
                .append_pair("limit", "30")
                .finish();
            let path = format!("/api/federation/inbox?{qs}");
            let res = get_json::<FederationMessagesResponse>(&cfg, &path, Duration::from_secs(4)).await;
            let _ = tx.send(ApiEvent::FederationInbox { peer, result: res });
        });
    }

    pub fn fetch_federation_messages(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let res = get_json::<FederationMessagesResponse>(
                &cfg,
                "/api/federation/messages?limit=30",
                Duration::from_secs(4),
            )
            .await;
            let _ = tx.send(ApiEvent::FederationMessages(res));
        });
    }

    pub fn fetch_avatar_asset_fallback(&self, key: &'static str, filename: &'static str) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let path = format!("/api/avatars/asset/default/{filename}");
            if let Ok((st, bytes)) =
                http_request(&cfg, Method::GET, &path, None, Duration::from_secs(4)).await
            {
                if st.is_success() && bytes.len() > 256 {
                    let _ = tx.send(ApiEvent::AvatarAsset { key, bytes });
                }
            }
        });
    }

    pub fn send_federation_message(&self, req: FederationSendRequest) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&req).unwrap_or_default();
            match post_json_value(&cfg, "/api/federation/send", body, Duration::from_secs(5)).await {
                Ok(v) => {
                    let ok = v.get("ok").and_then(|x| x.as_bool()).unwrap_or(false);
                    let msg = if ok {
                        let via = v
                            .get("deliveredVia")
                            .and_then(|x| x.as_str())
                            .unwrap_or("inbox");
                        let id = v.get("id").and_then(|x| x.as_str()).unwrap_or("");
                        format!("已发送到 {} (通道: {via} · {id})", req.to_peer)
                    } else {
                        v.get("error")
                            .and_then(|x| x.as_str())
                            .unwrap_or("联邦发送失败")
                            .to_string()
                    };
                    let _ = tx.send(ApiEvent::FederationSend { ok, message: msg });
                }
                Err(e) => {
                    let _ = tx.send(ApiEvent::FederationSend {
                        ok: false,
                        message: e,
                    });
                }
            }
        });
    }
}

fn encode_segment(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

fn extract_error_text(status: StatusCode, body: &[u8]) -> String {
    if let Ok(v) = serde_json::from_slice::<Value>(body) {
        let code_prefix = v
            .get("code")
            .and_then(|x| x.as_str())
            .filter(|s| !s.is_empty())
            .map(|c| format!("[{c}] "))
            .unwrap_or_default();
        if let Some(err) = v
            .get("error")
            .or_else(|| v.get("message"))
            .and_then(|x| x.as_str())
        {
            let hint = v
                .get("hint")
                .and_then(|x| x.as_str())
                .map(|h| format!(" ({h})"))
                .unwrap_or_default();
            return format!("HTTP {} · {code_prefix}{err}{hint}", status.as_u16());
        }
    }
    format!("HTTP {}", status.as_u16())
}

async fn get_json<T: serde::de::DeserializeOwned>(
    cfg: &ApiClientConfig,
    path_and_query: &str,
    timeout: Duration,
) -> Result<T, String> {
    let (status, body) = http_request(cfg, Method::GET, path_and_query, None, timeout).await?;
    if !status.is_success() {
        return Err(extract_error_text(status, &body));
    }
    serde_json::from_slice::<T>(&body).map_err(|e| format!("JSON 反序列化失败 ({path_and_query}): {e}"))
}

async fn post_json_value(
    cfg: &ApiClientConfig,
    path_and_query: &str,
    body: Vec<u8>,
    timeout: Duration,
) -> Result<Value, String> {
    let (status, resp_body) =
        http_request(cfg, Method::POST, path_and_query, Some(body), timeout).await?;
    if let Ok(v) = serde_json::from_slice::<Value>(&resp_body) {
        if status.is_success() || v.get("error").is_some() {
            return Ok(v);
        }
    }
    if !status.is_success() {
        return Err(extract_error_text(status, &resp_body));
    }
    Ok(json!({ "ok": true }))
}

/// 纯本机 HTTP/1.1 请求执行器（基于 tokio + hyper + hyper-util，零 OpenSSL 依赖）
pub async fn http_request(
    cfg: &ApiClientConfig,
    method: Method,
    path_and_query: &str,
    body: Option<Vec<u8>>,
    timeout: Duration,
) -> Result<(StatusCode, Vec<u8>), String> {
    let safe_base = validate_target_url(&cfg.base_url)?;
    let parsed = Url::parse(&safe_base).map_err(|e| format!("基础地址非法: {e}"))?;
    let host = parsed.host_str().unwrap_or("127.0.0.1");
    let port = parsed.port_or_known_default().unwrap_or(7310);
    let connect_addr = format!("{host}:{port}");
    let host_header = format!("{host}:{port}");

    let fut = async move {
        let stream = TcpStream::connect(&connect_addr)
            .await
            .map_err(|e| format!("连接 {connect_addr} 失败: {e}"))?;
        let io = TokioIo::new(stream);
        let (mut sender, conn) = hyper::client::conn::http1::handshake(io)
            .await
            .map_err(|e| format!("HTTP 握手失败: {e}"))?;

        tokio::spawn(async move {
            let _ = conn.await;
        });

        let payload = body.unwrap_or_default();
        let mut builder = Request::builder()
            .method(method)
            .uri(path_and_query)
            .header("Host", host_header)
            .header("Accept", "application/json")
            .header("Connection", "close");

        if !payload.is_empty() {
            builder = builder.header("Content-Type", "application/json; charset=utf-8");
        }
        if let Some(tok) = &cfg.token {
            if !tok.is_empty() {
                builder = builder.header("X-Soul-Token", tok.as_str());
            }
        }

        let req = builder
            .body(Full::new(Bytes::from(payload)))
            .map_err(|e| format!("构造请求失败: {e}"))?;

        let resp = sender
            .send_request(req)
            .await
            .map_err(|e| format!("请求发送失败: {e}"))?;
        let status = resp.status();
        let collected = resp
            .into_body()
            .collect()
            .await
            .map_err(|e| format!("读取响应体失败: {e}"))?;
        Ok::<(StatusCode, Vec<u8>), String>((status, collected.to_bytes().to_vec()))
    };

    tokio::time::timeout(timeout, fut)
        .await
        .map_err(|_| format!("请求超时 ({}ms): {path_and_query}", timeout.as_millis()))?
}
