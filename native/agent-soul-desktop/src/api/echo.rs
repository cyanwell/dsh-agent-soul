// Auto-split domain module from api.rs — echo
#![allow(unused_imports, dead_code)]
use super::*;
use super::client::*;

impl ApiHub {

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
            // Hybrid retrieval includes the ledger. An explicit surface is
            // a strict request for words or summaries on the FTS endpoint.
            let ep = format!("{}?{encoded}",echo_search_path(surface));
            let res = match http_request(&cfg, Method::GET, &ep, None, Duration::from_secs(10))
                .await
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


    pub fn open_echo_ptr(&self, ptr: String, source_id:Option<String>) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let ep = echo_open_path(&ptr, source_id.as_deref());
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
            let _ = tx.send(ApiEvent::EchoOpen { ptr, source_id, result: res });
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


    pub fn ack_hmm_from_user_click(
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
            body_obj.insert("verifiedHumanAction".into(), json!(true));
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
            let payload =
                serde_json::to_vec(&json!({ "sessionId": session_id })).unwrap_or_default();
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


    // ── 4. ECHO 权威视图 / 实时增量 / 索引同步 / 体检 / 哨兵 / 日记 ─────────

    /// 读取 ECHO 权威源只读快照（`GET /api/echo/authority-view`）。
    #[allow(dead_code)]
    pub fn fetch_echo_authority(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<EchoAuthorityViewResponse>(
                &cfg,
                Method::GET,
                "/api/echo/authority-view",
                None,
                Duration::from_secs(8),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::EchoAuthority(res));
        });
    }


    /// 读取 ECHO 实时增量器官状态（`GET /api/echo-live`）。
    #[allow(dead_code)]
    pub fn fetch_echo_live(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res =
                get_json::<EchoLiveResponse>(&cfg, "/api/echo-live", Duration::from_secs(5)).await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::EchoLive(res));
        });
    }


    /// 读取 ECHO 15 项深度体检（真实后端路由 `GET /api/echo`，`force=true` 带 `?force=1`）。
    #[allow(dead_code)]
    pub fn fetch_echo_doctor(&self, force: bool) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = if force {
                "/api/echo?force=1"
            } else {
                "/api/echo"
            };
            let res = request_json_lenient::<EchoDoctorResponse>(
                &cfg,
                Method::GET,
                ep,
                None,
                Duration::from_secs(15),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::EchoDoctor(res));
        });
    }


    /// 读取回声哨兵体检结果（`GET /api/echo-sentinel`，`refresh=true` 触发实时探测）。
    #[allow(dead_code)]
    pub fn fetch_echo_sentinel(&self, refresh: bool) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = if refresh {
                "/api/echo-sentinel?refresh=1"
            } else {
                "/api/echo-sentinel"
            };
            let res = request_json_lenient::<EchoSentinelResponse>(
                &cfg,
                Method::GET,
                ep,
                None,
                Duration::from_secs(12),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::EchoSentinel(res));
        });
    }


    /// 只读采样图记忆 3D 星图拓扑（节点/异构边/跨平台桥边统计/HMM 活跃脉冲，`GET /api/echo/graph/topology`）。
    #[allow(dead_code)]
    pub fn fetch_graph_topology(
        &self,
        active_session_id: Option<String>,
        limit_nodes: Option<usize>,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let ep = {
            let mut ser = url::form_urlencoded::Serializer::new(String::new());
            let mut has_q = false;
            if let Some(lim) = limit_nodes {
                let clamped = lim.clamp(1, 1000);
                ser.append_pair("limitNodes", &clamped.to_string());
                has_q = true;
            }
            if let Some(sid) = active_session_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                ser.append_pair("session", sid);
                has_q = true;
            }
            if has_q {
                format!("/api/echo/graph/topology?{}", ser.finish())
            } else {
                "/api/echo/graph/topology".to_string()
            }
        };
        self.rt.spawn(async move {
            let res = request_json_lenient::<GraphTopologyResponse>(
                &cfg,
                Method::GET,
                &ep,
                None,
                Duration::from_secs(12),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::GraphTopology(res));
        });
    }


    /// 触发跨平台图记忆增量织网（`mo_anchor` / `semantic_bridge` / `co_entity`，`POST /api/echo/graph/enrich`）。
    #[allow(dead_code)]
    pub fn trigger_graph_enrich(&self, dry_run: bool) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&json!({ "dryRun": dry_run }))
                .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<GraphEnrichResponse>(
                &cfg,
                Method::POST,
                "/api/echo/graph/enrich",
                Some(body),
                Duration::from_secs(45),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::GraphEnrich(res));
        });
    }


    /// 只读拉取待审核 HMM 候选《墨》队列（`GET /api/echo/hmm/candidates`）。
    #[allow(dead_code)]
    pub fn fetch_hmm_candidates(&self) {
        self.fetch_hmm_candidates_filtered(None, None, None);
    }


    /// 按状态、会话与条数过滤拉取 HMM 候选《墨》队列（`GET /api/echo/hmm/candidates?...`）。
    #[allow(dead_code)]
    pub fn fetch_hmm_candidates_filtered(
        &self,
        status: Option<String>,
        session_id: Option<String>,
        limit: Option<usize>,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let ep = {
            let mut ser = url::form_urlencoded::Serializer::new(String::new());
            let mut has_q = false;
            if let Some(st) = status.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                ser.append_pair("status", st);
                has_q = true;
            }
            if let Some(sid) = session_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                ser.append_pair("session", sid);
                has_q = true;
            }
            if let Some(lim) = limit {
                ser.append_pair("limit", &lim.clamp(1, 200).to_string());
                has_q = true;
            }
            if has_q {
                format!("/api/echo/hmm/candidates?{}", ser.finish())
            } else {
                "/api/echo/hmm/candidates".to_string()
            }
        };
        self.rt.spawn(async move {
            let res = request_json_lenient::<HmmCandidatesResponse>(
                &cfg,
                Method::GET,
                &ep,
                None,
                Duration::from_secs(8),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::HmmCandidates(res));
        });
    }


    /// 审核决定候选《墨》（`action`: `"accept"` | `"dismiss"`，`POST /api/echo/hmm/candidates/decide`）。
    #[allow(dead_code)]
    pub fn decide_hmm_candidate(&self, candidate_id: String, action: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let cid = candidate_id.clone();
        let act = action.clone();
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&json!({
                "id": candidate_id,
                "decision": action,
            }))
            .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<HmmCandidateDecideResponse>(
                &cfg,
                Method::POST,
                "/api/echo/hmm/candidates/decide",
                Some(body),
                Duration::from_secs(8),
            )
            .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::HmmCandidateDecided {
                    candidate_id: cid,
                    action: act,
                    result: res,
                },
            );
        });
    }


    pub fn test_dejavu_recall(&self, text: String, dry_run: bool) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&json!({
                "text": text,
                "sessionId": "native-desktop-sandbox",
                "dryRun": dry_run,
                "skipCooldown": dry_run,
            }))
            .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<DejaVuRecallResponse>(
                &cfg,
                Method::POST,
                "/api/p/dejavu/recall",
                Some(body),
                Duration::from_secs(8),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::DejaVuRecall(res));
        });
    }


    pub(crate) fn echo_workspace_summary(&self) -> Receiver<Result<EchoWorkspaceResponse, String>> {
        let (tx,rx)=mpsc::channel();
        let cfg=Arc::clone(&self.cfg);
        let repaint=Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move{
            let reply=request_json_lenient::<EchoWorkspaceResponse>(&cfg,Method::GET,"/api/echo/workspace",
                None,Duration::from_secs(6)).await;
            let _=tx.send(reply);
            notify_repaint(&repaint);
        });
        rx
    }


    // ── 16. v3.0 ECHO 统一神经总线观测台与 Darwin 实验室 (/api/echo/kernel/*, /api/echo/darwin/*) ──

    pub fn fetch_echo_v3_observatory(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let st = request_json_lenient::<serde_json::Value>(
                &cfg,
                Method::GET,
                "/api/echo/kernel/status",
                None,
                Duration::from_secs(6),
            )
            .await;
            let tr = request_json_lenient::<serde_json::Value>(
                &cfg,
                Method::GET,
                "/api/echo/kernel/traces?limit=20",
                None,
                Duration::from_secs(6),
            )
            .await;
            let fit = request_json_lenient::<serde_json::Value>(
                &cfg,
                Method::GET,
                "/api/echo/kernel/fitness?limit=30",
                None,
                Duration::from_secs(6),
            )
            .await;
            let dar = request_json_lenient::<serde_json::Value>(
                &cfg,
                Method::GET,
                "/api/echo/darwin/status",
                None,
                Duration::from_secs(6),
            )
            .await;
            let bundle = match (st, tr, fit, dar) {
                (Ok(s), t, f, d) => Ok(json!({
                    "status": s,
                    "traces": t.unwrap_or_else(|_| json!({ "traces": [] })),
                    "fitness": f.unwrap_or_else(|_| json!({ "l0Reflex": [], "l2Dormant": [] })),
                    "darwin": d.unwrap_or_else(|_| json!({ "generation": 0 })),
                })),
                (Err(e), _, _, _) => Err(e),
            };
            let _ = tx.send(ApiEvent::EchoV3ObservatorySnapshot(bundle));
            notify_repaint(&repaint);
        });
    }


    pub fn run_echo_v3_recall(&self, query: String, stage: String, evidence_route:String) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&json!({
                "query": query,
                "stage": stage,
                "evidenceRoute": evidence_route,
                "limit": 5,
            }))
            .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<serde_json::Value>(
                &cfg,
                Method::POST,
                "/api/echo/kernel/recall",
                Some(body),
                Duration::from_secs(if stage=="L2" {60} else {16}),
            )
            .await;
            let _ = tx.send(ApiEvent::EchoV3Recall(res));
            notify_repaint(&repaint);
        });
    }


    pub fn confirm_echo_v3_fitness_action(&self, id: String, action: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&json!({ "id": id, "action": action,"verifiedHumanAction":true }))
                .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<serde_json::Value>(
                &cfg,
                Method::POST,
                "/api/echo/kernel/fitness/action",
                Some(body),
                Duration::from_secs(8),
            )
            .await;
            let _ = tx.send(ApiEvent::EchoV3Action(res));
            notify_repaint(&repaint);
        });
    }


    pub fn echo_v3_darwin_action(&self, endpoint: &'static str, payload: serde_json::Value) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&payload).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<serde_json::Value>(
                &cfg,
                Method::POST,
                endpoint,
                Some(body),
                Duration::from_secs(45),
            )
            .await;
            let _ = tx.send(ApiEvent::EchoV3Action(res));
            notify_repaint(&repaint);
        });
    }


    // ── 16b. v3.1 ECHO 脏库可逆自净、条件级负路由与元认知盲区地图 (/api/echo/v31/*) ──

    pub fn fetch_echo_v31_overview(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<EchoV31OverviewResponse>(
                &cfg,
                Method::GET,
                "/api/echo/v31/overview",
                None,
                Duration::from_secs(8),
            )
            .await;
            let _ = tx.send(ApiEvent::EchoV31Overview(res));
            notify_repaint(&repaint);
        });
    }


    pub fn echo_v31_hygiene_scan(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = b"{}".to_vec();
            let res = request_json_lenient::<EchoV31HygieneScanResponse>(
                &cfg,
                Method::POST,
                "/api/echo/v31/hygiene/scan",
                Some(body),
                Duration::from_secs(20),
            )
            .await;
            let _ = tx.send(ApiEvent::EchoV31HygieneScan(res));
            notify_repaint(&repaint);
        });
    }


    pub fn echo_v31_hygiene_purify(&self, dry_run: bool) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&json!({
                "dryRun": dry_run,
                "limit": 500,
                "verifiedHumanAction": true,
            }))
            .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<EchoV31HygienePurifyResponse>(
                &cfg,
                Method::POST,
                "/api/echo/v31/hygiene/purify",
                Some(body),
                Duration::from_secs(30),
            )
            .await;
            let _ = tx.send(ApiEvent::EchoV31HygienePurify(res));
            notify_repaint(&repaint);
        });
    }


    pub fn echo_v31_hygiene_restore_all(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body =
                serde_json::to_vec(&json!({ "all": true })).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<EchoV31HygieneRestoreResponse>(
                &cfg,
                Method::POST,
                "/api/echo/v31/hygiene/restore",
                Some(body),
                Duration::from_secs(20),
            )
            .await;
            let _ = tx.send(ApiEvent::EchoV31HygieneRestore(res));
            notify_repaint(&repaint);
        });
    }


    pub fn echo_v31_set_condition(
        &self,
        mo_id: i64,
        not_applicable_when: Vec<String>,
        applicable_when: Vec<String>,
        note: String,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&json!({
                "moId": mo_id,
                "notApplicableWhen": not_applicable_when,
                "applicableWhen": applicable_when,
                "note": note,
            }))
            .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<EchoV31SetConditionResponse>(
                &cfg,
                Method::POST,
                "/api/echo/v31/conditions",
                Some(body),
                Duration::from_secs(12),
            )
            .await;
            let _ = tx.send(ApiEvent::EchoV31SetCondition(res));
            notify_repaint(&repaint);
        });
    }


    pub fn echo_v31_resolve_blindspot(&self, topic: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body =
                serde_json::to_vec(&json!({ "topic": topic })).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<EchoV31ResolveBlindspotResponse>(
                &cfg,
                Method::POST,
                "/api/echo/v31/blindspots/resolve",
                Some(body),
                Duration::from_secs(12),
            )
            .await;
            let _ = tx.send(ApiEvent::EchoV31ResolveBlindspot { topic, result: res });
            notify_repaint(&repaint);
        });
    }


    // ── 16c. v3.1.1 高配可选向量底座升级 (/api/echo/embedder/*) ──

    /// 拉取当前向量底座双档状态、覆盖率、下载进度与后台建窗任务（`GET /api/echo/embedder/status`）。
    pub fn fetch_echo_embedder_status(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<EchoEmbedderStatusResponse>(
                &cfg,
                Method::GET,
                "/api/echo/embedder/status",
                None,
                Duration::from_secs(8),
            )
            .await;
            let _ = tx.send(ApiEvent::EchoEmbedderStatus(res));
            notify_repaint(&repaint);
        });
    }


    /// 触发高配向量底座按需下载安装（`POST /api/echo/embedder/install`）。
    pub fn echo_embedder_install(&self, tier: String, use_mirror: bool) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&json!({
                "tier": tier,
                "useMirror": use_mirror,
            }))
            .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<EchoEmbedderActionResponse>(
                &cfg,
                Method::POST,
                "/api/echo/embedder/install",
                Some(body),
                Duration::from_secs(12),
            )
            .await;
            let _ = tx.send(ApiEvent::EchoEmbedderInstall {
                tier,
                use_mirror,
                result: res,
            });
            notify_repaint(&repaint);
        });
    }


    /// 切换活跃向量底座（双 `model_key` 零覆盖共存，`POST /api/echo/embedder/activate`）。
    pub fn echo_embedder_activate(&self, tier: String, start_build: Option<bool>) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let mut obj = serde_json::Map::new();
            obj.insert("tier".to_string(), json!(tier));
            if let Some(sb) = start_build {
                obj.insert("startBuild".to_string(), json!(sb));
            }
            let body = serde_json::to_vec(&Value::Object(obj)).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<EchoEmbedderActionResponse>(
                &cfg,
                Method::POST,
                "/api/echo/embedder/activate",
                Some(body),
                Duration::from_secs(12),
            )
            .await;
            let _ = tx.send(ApiEvent::EchoEmbedderActivate { tier, result: res });
            notify_repaint(&repaint);
        });
    }


    /// 配置硬件自适应 ECHO-Qwen3-Elastic 向量档位与 Matryoshka 维度（`POST /api/echo/embedder/activate`）。
    pub fn echo_embedder_configure_elastic(&self, subtier: String, dimension: u32) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&json!({
                "tier": "echo-qwen3-elastic",
                "elasticSubtier": subtier,
                "dimension": dimension,
                "configureOnly": false,
            }))
            .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<EchoEmbedderActionResponse>(
                &cfg,
                Method::POST,
                "/api/echo/embedder/activate",
                Some(body),
                Duration::from_secs(12),
            )
            .await;
            let _ = tx.send(ApiEvent::EchoEmbedderActivate {
                tier: format!("echo-qwen3-elastic:{subtier}({dimension}d)"),
                result: res,
            });
            notify_repaint(&repaint);
        });
    }


    /// 触发指定向量底座的后台增量建窗（`POST /api/echo/embedder/build-windows`）。
    pub fn echo_embedder_build_windows(&self, tier: String, max_words: Option<u64>) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let mut obj = serde_json::Map::new();
            obj.insert("tier".to_string(), json!(tier));
            if let Some(mw) = max_words {
                obj.insert("maxWords".to_string(), json!(mw));
            }
            let body = serde_json::to_vec(&Value::Object(obj)).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<EchoEmbedderActionResponse>(
                &cfg,
                Method::POST,
                "/api/echo/embedder/build-windows",
                Some(body),
                Duration::from_secs(15),
            )
            .await;
            let _ = tx.send(ApiEvent::EchoEmbedderBuildWindows { tier, result: res });
            notify_repaint(&repaint);
        });
    }


    // ── 16d. v4.2.0-preview ECHO Isotropy 软白化 + GeneVault 离线进化事务仓 ──

    /// 聚合拉取 `/api/echo/isotropy/status`、`/api/echo/vault/status` 与 `/api/echo/vault/history`（并兼容 `/api/echo/vault/versions`）。
    pub fn fetch_echo_v4_governance(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let iso = request_json_lenient::<EchoIsotropyStatusResponse>(
                &cfg,
                Method::GET,
                "/api/echo/isotropy/status",
                None,
                Duration::from_secs(6),
            )
            .await;
            let vst = request_json_lenient::<EchoVaultStatusResponse>(
                &cfg,
                Method::GET,
                "/api/echo/vault/status",
                None,
                Duration::from_secs(6),
            )
            .await;
            let vhist = fetch_echo_vault_history_with_404_fallback(&cfg).await;

            let mut bundle = EchoV4GovernanceBundle::default();
            match iso {
                Ok(v) => bundle.isotropy = Some(v),
                Err(e) => bundle.errors.push(format!("Isotropy: {e}")),
            }
            match vst {
                Ok(v) => bundle.vault_status = Some(v),
                Err(e) => bundle.errors.push(format!("GeneVault 状态: {e}")),
            }
            match vhist {
                Ok(v) => bundle.vault_history = Some(v),
                Err(e) => bundle.errors.push(format!("GeneVault 历史: {e}")),
            }

            let res = if bundle.isotropy.is_none()
                && bundle.vault_status.is_none()
                && bundle.vault_history.is_none()
            {
                Err(bundle.errors.join("; "))
            } else {
                Ok(bundle)
            };
            let _ = tx.send(ApiEvent::EchoV4Governance(res));
            notify_repaint(&repaint);
        });
    }


    /// 拉取 ECHO 4.5 最近真实回合三段回执（`GET /api/echo/last-turn-receipt`）。
    pub fn fetch_echo_last_turn_receipt(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<serde_json::Value>(
                &cfg,
                Method::GET,
                "/api/echo/last-turn-receipt",
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::EchoLastTurnReceipt(res));
        });
    }


    /// 拉取 ECHO 4.5 话题卡只读投影（`GET /api/echo/topic-card`）。
    pub fn fetch_echo_topic_card(&self, topic: Option<String>) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let path = match topic.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                Some(q) => format!("/api/echo/topic-card?topic={}", encode_segment(q)),
                None => "/api/echo/topic-card".to_string(),
            };
            let res = request_json_lenient::<serde_json::Value>(
                &cfg,
                Method::GET,
                &path,
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::EchoTopicCard(res));
        });
    }


    /// 执行 GeneVault 授权回滚（`POST /api/echo/vault/rollback`，携带 CAS `expectedActiveEpoch` 与人工确认标记）。
    pub fn rollback_echo_vault(&self, version_id: String, expected_active_epoch: u64) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&json!({
                "targetVersionId": version_id,
                "expectedActiveEpoch": expected_active_epoch.max(1),
                "confirmed": true,
                "verifiedHumanAction": true,
                "revokeCurrent": true,
                "actor": "desktop-operator",
                "reason": "desktop_observatory_rollback",
            }))
            .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<EchoVaultRollbackResponse>(
                &cfg,
                Method::POST,
                "/api/echo/vault/rollback",
                Some(body),
                Duration::from_secs(12),
            )
            .await;
            let _ = tx.send(ApiEvent::EchoVaultRollback {
                version_id,
                result: res,
            });
            notify_repaint(&repaint);
        });
    }


    // ── 15. P1 硬件感知记忆精排推荐与按需安装 (/api/echo/reranker/*) ──

    /// 拉取本机硬件画像、精排三档推荐、已安装态与下载进度（`GET /api/echo/reranker/status`）。
    pub fn fetch_reranker_status(&self, force_refresh: bool) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let ep = if force_refresh {
            "/api/echo/reranker/status?refresh=1"
        } else {
            "/api/echo/reranker/status"
        };
        self.rt.spawn(async move {
            let res = request_json_lenient::<RerankerStatusResponse>(
                &cfg,
                Method::GET,
                ep,
                None,
                Duration::from_secs(8),
            )
            .await;
            let _ = tx.send(ApiEvent::RerankerStatus {
                force_refresh,
                result: res,
            });
            notify_repaint(&repaint);
        });
    }


    /// 触发受控白名单按需下载指定精排档位（`POST /api/echo/reranker/install`）。
    pub fn install_reranker(&self, tier: String, use_mirror: bool) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&json!({
                "tier": tier,
                "useMirror": use_mirror,
            }))
            .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<RerankerActionResponse>(
                &cfg,
                Method::POST,
                "/api/echo/reranker/install",
                Some(body),
                Duration::from_secs(12),
            )
            .await;
            let _ = tx.send(ApiEvent::RerankerInstall {
                tier,
                use_mirror,
                result: res,
            });
            notify_repaint(&repaint);
        });
    }


    /// 取消进行中的精排模型按需下载并清理临时文件（`POST /api/echo/reranker/cancel`）。
    pub fn cancel_reranker(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<RerankerActionResponse>(
                &cfg,
                Method::POST,
                "/api/echo/reranker/cancel",
                Some(b"{}".to_vec()),
                Duration::from_secs(8),
            )
            .await;
            let _ = tx.send(ApiEvent::RerankerCancel(res));
            notify_repaint(&repaint);
        });
    }


    /// 安全卸载指定档位的本机精排模型目录（`POST /api/echo/reranker/uninstall`）。
    pub fn uninstall_reranker(&self, tier: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body =
                serde_json::to_vec(&json!({ "tier": tier })).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<RerankerActionResponse>(
                &cfg,
                Method::POST,
                "/api/echo/reranker/uninstall",
                Some(body),
                Duration::from_secs(10),
            )
            .await;
            let _ = tx.send(ApiEvent::RerankerUninstall { tier, result: res });
            notify_repaint(&repaint);
        });
    }

    /// `GET /api/echo/workspace?workflow=1`
    pub fn fetch_echo_workspace_workflow(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::GET,
                "/api/echo/workspace?workflow=1",
                None,
                Duration::from_secs(8),
            )
            .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::EchoWorkspaceAction {
                    action: "workflow".to_string(),
                    result: res,
                },
            );
        });
    }

    /// `POST /api/echo/workspace` (`action: "inspect"`)
    pub fn echo_workspace_inspect(&self, mut payload: Value) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        if let Some(obj) = payload.as_object_mut() {
            obj.insert("action".to_string(), json!("inspect"));
        } else {
            payload = json!({ "action": "inspect" });
        }
        let body = serde_json::to_vec(&payload).unwrap_or_else(|_| b"{}".to_vec());
        self.rt.spawn(async move {
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::POST,
                "/api/echo/workspace",
                Some(body),
                Duration::from_secs(10),
            )
            .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::EchoWorkspaceAction {
                    action: "inspect".to_string(),
                    result: res,
                },
            );
        });
    }

    /// `POST /api/echo/workspace` (`action: "study"`)
    pub fn echo_workspace_study(&self, mut payload: Value) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        if let Some(obj) = payload.as_object_mut() {
            obj.insert("action".to_string(), json!("study"));
        } else {
            payload = json!({ "action": "study" });
        }
        let body = serde_json::to_vec(&payload).unwrap_or_else(|_| b"{}".to_vec());
        self.rt.spawn(async move {
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::POST,
                "/api/echo/workspace",
                Some(body),
                Duration::from_secs(12),
            )
            .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::EchoWorkspaceAction {
                    action: "study".to_string(),
                    result: res,
                },
            );
        });
    }

    /// `POST /api/echo/workspace` (`action: "compare"`)
    pub fn echo_workspace_compare(&self, mut payload: Value) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        if let Some(obj) = payload.as_object_mut() {
            obj.insert("action".to_string(), json!("compare"));
        } else {
            payload = json!({ "action": "compare" });
        }
        let body = serde_json::to_vec(&payload).unwrap_or_else(|_| b"{}".to_vec());
        self.rt.spawn(async move {
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::POST,
                "/api/echo/workspace",
                Some(body),
                Duration::from_secs(12),
            )
            .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::EchoWorkspaceAction {
                    action: "compare".to_string(),
                    result: res,
                },
            );
        });
    }

    /// `GET /api/v3/architecture/status`
    pub fn fetch_v3_architecture_status(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::GET,
                "/api/v3/architecture/status",
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::V3ArchitectureStatus(res));
        });
    }
}
