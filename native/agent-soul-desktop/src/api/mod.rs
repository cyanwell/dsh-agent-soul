// api/mod.rs — Domain-split HTTP API client (formerly monolithic api.rs)
//! Re-exports all domain API modules so `crate::api::*` stays stable.

use crate::config::validate_target_url;
use crate::models::{
    AnswerQuestionResponse, ArtifactDetailResponse, ArtifactListResponse, ArtifactReviewResponse,
    AurabotActionResponse, AurabotStatusResponse, AutonomyResponse, AvatarsListResponse,
    CheckpointCreateResponse, CheckpointDiff, CleanupResponse, CodingCockpitSnapshot,
    CodingHookTestResponse, CodingHooksResponse, CodingReviewRunsResponse,
    CodingReviewTriggerResponse, CodingRunActionResponse, CodingRunsResponse,
    CodingWorktreesResponse, CodexActionResponse, CodexDeckOverviewResponse, CodexDiffResponse,
    CodexReportResponse, CodexSessionsResponse, CognitiveFeedbackResponse,
    CognitiveOverviewResponse,
    CognitiveQueryResponse, CognitiveTimelineResponse, CommitteeGraphResponse,
    CommitteeOverviewResponse, ComposerEnhanceResponse, ComposerPredictResponse,
    EchoWorkspaceResponse,
    ConfigSaveResponse, ConfigViewResponse, ContextHuanqiResponse,
    ContextVitalsResponse, CoreRestartResponse, DejaVuActionResponse, DejaVuCardsResponse,
    DejaVuContinuityPreviewResponse, DejaVuContinuityStatusResponse, DejaVuEventsResponse,
    DejaVuRecallResponse, DejaVuSeedsResponse, DejaVuStatusResponse, DiagnoseResponse,
    DiaryDocResponse, DiaryListResponse, DshTurboStatusResponse, DualBatchSpawnResponse,
    DualCoreStatusResponse,
    EchoAuthorityViewResponse, EchoDoctorResponse, EchoEmbedderActionResponse,
    EchoEmbedderStatusResponse, EchoGraphResponse, EchoIsotropyStatusResponse, EchoLiveResponse,
    EchoOpenResponse, EchoSearchResponse, EchoSentinelResponse, EchoV31HygienePurifyResponse,
    EchoV31HygieneRestoreResponse, EchoV31HygieneScanResponse, EchoV31OverviewResponse,
    EchoV31ResolveBlindspotResponse, EchoV31SetConditionResponse, EchoV4GovernanceBundle,
    EchoVaultHistoryResponse, EchoVaultRollbackResponse, EchoVaultStatusResponse, EventsResponse,
    FederationDeliverResponse, FederationMessagesResponse, FederationPeersResponse,
    FederationSendRequest, FederationWorkspacesResponse, GenericActionResponse,
    GraphEnrichResponse, GraphTopologyResponse, HarnessAbortResponse, HarnessCompactResponse,
    HarnessPresetsResponse, HarnessStatusResponse, HarnessSteerResponse, HarnessesResponse,
    HealthResponse, HmmActionResponse, HmmCandidateDecideResponse, HmmCandidatesResponse,
    HmmObserveResponse, HmmStateResponse, HuanqiAutoResponse, HuanqiInterveneResponse,
    HuanqiPanelResponse, IndexSyncStatusResponse, IndexSyncTriggerResponse, LedgerAppendRequest,
    LedgerAppendResponse, LedgerListResponse, LedgerStatsResponse, LedgerTraceResponse,
    Live2dPetConfigResponse, LlmModelsResponse, LlmProvidersResponse, McpHubActionResponse,
    McpHubStatusResponse, MicroRigValidateResponse, OrgansResponse, OutboxResponse,
    PairingCodeResponse, PairingRevokeResponse, PairingStatusResponse, PluginSnapshotsResponse,
    PluginsViewResponse, PrefsEnvelope, PresenceStatusResponse, PromptPreviewResponse,
    QqConnectResponse,
    QqProbeResponse, QuestionsResponse, RewindResult, SearchResponse, SelectableModelsResponse,
    SessionCheckpoints, SessionCreateResponse, SessionEngineSnapshot, SessionFramesResponse,
    SessionPresetResponse, SessionsListResponse, SetSessionModelRequest, SetSessionModelResponse,
    SetupCompleteResponse, SetupSaveResponse, SetupStatusResponse, SoulArkResponse,
    SoulTeamSpawnResponse, StatusResponse,
    StorageMaintainResponse, SwarmBoardPostResponse, SwarmBoardResponse,
    SwarmChannelsResponse, SwarmCreateFromTemplateResponse,
    SwarmKnockResponse, SwarmMemberModelSwitchResponse, SwarmMemberSeatResponse,
    SwarmOverviewResponse, SwarmPlanResponse, SwarmStallCheckResponse, SwarmTemplatesResponse,
    TeamActionResponse, TeamInstanceDetailResponse, TeamInstancesResponse, TeamOverviewResponse,
    ThemeActiveSyncRequest, ThemeActiveSyncResponse, ThemeDeleteResponse, ThemeImportResponse,
    ThemeOverridesRemoteDto, ThemePackageResponse, ThemePreparePrResponse, ThemesCatalogResponse,
    TieredStorageHealthResponse, ToolOutputResponse, TurnRequest, TurnStreamEvent,
    UpdateApplyResponse, UpdateCheckResponse, UpdateDownloadStatus, VitalsResponse,
    WakerDecideRequest, WakerDecideResponse, WakerResponse,
};
use bytes::Bytes;
use http::{Method, Request, StatusCode};
use http_body_util::{BodyExt, Full};
use hyper_util::rt::TokioIo;
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};
use tokio::net::TcpStream;
use tokio::runtime::Runtime;
use url::Url;

mod client;
pub use client::*;
mod echo;
mod aurabot;
mod presence;
mod theme;
mod team;
mod onechat;
mod live2d;


#[cfg(test)]
mod v160_api_tests {
    use super::*;
    #[test]
    fn startup_catalogues_recover_without_retrying_business_errors_or_superseded_reads() {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async {
            let epoch = AtomicU64::new(1);
            let delay = [Duration::ZERO; 2];
            let calls = AtomicUsize::new(0);
            let out = read_catalogue(&epoch, 1, &delay, || async {
                match calls.fetch_add(1, Ordering::Relaxed) {
                    0 => Err("请求超时 (6000ms): /api/models".to_owned()),
                    1 => Err("连接 127.0.0.1:7310 失败: cold core".to_owned()),
                    _ => Ok(73),
                }
            }).await;
            assert_eq!(out, Some(Ok(73)));
            assert_eq!(calls.load(Ordering::Relaxed), 3);
            for error in ["HTTP 401", "HTTP 403", "HTTP 500", "JSON 反序列化失败", "HTTP 400 · 请求超时 ("] {
                calls.store(0, Ordering::Relaxed);
                let reply = read_catalogue(&epoch, 1, &delay, || async {
                    calls.fetch_add(1, Ordering::Relaxed);
                    Err::<(), _>(error.to_owned())
                }).await;
                assert_eq!(reply, Some(Err(error.to_owned())));
                assert_eq!(calls.load(Ordering::Relaxed), 1);
            }
            calls.store(0, Ordering::Relaxed);
            let fail = read_catalogue(&epoch, 1, &delay, || async {
                calls.fetch_add(1, Ordering::Relaxed);
                Err::<(), _>("请求超时 (6000ms): /api/models".to_owned())
            }).await;
            assert!(matches!(fail, Some(Err(_))));
            assert_eq!(calls.load(Ordering::Relaxed), 3);
            let old = read_catalogue(&epoch, 1, &delay, || async {
                epoch.store(2, Ordering::Release);
                Ok("stale")
            }).await;
            assert_eq!(old, None);
            assert_eq!(read_catalogue(&epoch, 1, &delay, || async { panic!("obsolete read") })
                .await, None::<Result<(), String>>);
        });
    }

    use std::io::{Read, Write};
    use std::net::{Shutdown, TcpListener as StdTcpListener, TcpStream as StdTcpStream};

    #[test]
    fn adjacent_text_deltas_merge_without_crossing_control_or_type_barriers() {
        let events = vec![
            ApiExtEvent::TurnStreamSession {
                session_id: "s1".into(),
                event: TurnStreamEvent::Delta { delta_type: "text".into(), delta: "A".into() },
            },
            ApiExtEvent::TurnStreamSession {
                session_id: "s1".into(),
                event: TurnStreamEvent::Delta { delta_type: "text".into(), delta: "B".into() },
            },
            ApiExtEvent::TurnStreamSession {
                session_id: "s1".into(),
                event: TurnStreamEvent::Tool { call_id: None, name: "exec".into(), args: Value::Null, parallel: false },
            },
            ApiExtEvent::TurnStreamSession {
                session_id: "s1".into(),
                event: TurnStreamEvent::Delta { delta_type: "text".into(), delta: "C".into() },
            },
            ApiExtEvent::TurnStreamSession {
                session_id: "s1".into(),
                event: TurnStreamEvent::Delta { delta_type: "reasoning".into(), delta: "R".into() },
            },
            ApiExtEvent::TurnStreamSession {
                session_id: "s2".into(),
                event: TurnStreamEvent::Delta { delta_type: "text".into(), delta: "D".into() },
            },
            ApiExtEvent::TurnStreamSession {
                session_id: "s1".into(),
                event: TurnStreamEvent::End {
                    session_id: Some("s1".into()),
                    steps: None,
                    max_steps: None,
                    max_steps_reached: false,
                    can_continue: false,
                    aborted: false,
                    loop_guard_triggered: false,
                },
            },
        ];
        let merged = coalesce_adjacent_turn_deltas(events);
        assert_eq!(merged.len(), 6);
        assert!(matches!(
            &merged[0],
            ApiExtEvent::TurnStreamSession { event: TurnStreamEvent::Delta { delta, .. }, .. }
                if delta == "AB"
        ));
        assert!(matches!(&merged[1], ApiExtEvent::TurnStreamSession { event: TurnStreamEvent::Tool { .. }, .. }));
        assert!(matches!(
            &merged[2],
            ApiExtEvent::TurnStreamSession { event: TurnStreamEvent::Delta { delta, delta_type }, .. }
                if delta == "C" && delta_type == "text"
        ));
        assert!(matches!(
            &merged[3],
            ApiExtEvent::TurnStreamSession { event: TurnStreamEvent::Delta { delta, delta_type }, .. }
                if delta == "R" && delta_type == "reasoning"
        ));
        assert!(matches!(
            &merged[4],
            ApiExtEvent::TurnStreamSession { session_id, event: TurnStreamEvent::Delta { delta, .. } }
                if session_id == "s2" && delta == "D"
        ));
        assert!(matches!(&merged[5], ApiExtEvent::TurnStreamSession { event: TurnStreamEvent::End { .. }, .. }));
    }

    #[test]
    fn sse_parser_scans_complete_frames_and_compacts_once_per_chunk() {
        let mut parser = SseStreamParser::new();
        assert!(parser.push_bytes(b"data: {\"type\":\"delta\",\"delta\":\"\xE4\xB8").is_empty());
        let events = parser.push_bytes(b"\xAD\"}\r\n\r\ndata: [DONE]\n\n");
        assert_eq!(events.len(), 1);
        assert_eq!(parser.buf.len(), 0);
        assert_eq!(parser.scan_from, 0);
    }

    fn read_http_request_blocking(stream: &mut StdTcpStream) -> String {
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        stream
            .set_write_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut raw = Vec::new();
        let mut tmp = [0u8; 1024];
        let header_end = loop {
            match stream.read(&mut tmp) {
                Ok(0) => break raw.len(),
                Ok(n) => {
                    raw.extend_from_slice(&tmp[..n]);
                    if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                        break pos + 4;
                    }
                }
                Err(_) => break raw.len(),
            }
        };
        let header_str = String::from_utf8_lossy(&raw[..header_end]).to_string();
        let content_len: usize = header_str
            .lines()
            .find_map(|l| {
                let (k, v) = l.split_once(':')?;
                if k.trim().eq_ignore_ascii_case("content-length") {
                    v.trim().parse::<usize>().ok()
                } else {
                    None
                }
            })
            .unwrap_or(0);
        while raw.len() < header_end + content_len {
            match stream.read(&mut tmp) {
                Ok(0) | Err(_) => break,
                Ok(n) => raw.extend_from_slice(&tmp[..n]),
            }
        }
        String::from_utf8_lossy(&raw).to_string()
    }

    #[test]
    fn test_sse_parser_incremental_and_utf8_split_chunks() {
        let mut parser = SseStreamParser::new();

        // 构造包含中文多字节 UTF-8、\r\n\r\n、注释心跳与多事件的原始流
        let raw_stream = concat!(
            ": keep-alive\n\n",
            "data: {\"kind\":\"start\",\"sessionId\":\"s_demo\",\"maxSteps\":60,\"continueTurn\":false}\n\n",
            "data: {\"kind\":\"step\",\"step\":1,\"maxSteps\":60,\"unlimited\":false}\r\n\r\n",
            "data: {\"kind\":\"delta\",\"type\":\"reasoning\",\"delta\":\"先查极光记忆\"}\n\n",
            "data: {\"kind\":\"delta\",\"type\":\"text\",\"delta\":\"你好，星系观测站！\"}\n\n",
            "data: {\"type\":\"echo_proactive_push\",\"sessionId\":\"s_demo\",\"topicShifted\":true,\"pushed\":{\"nodeId\":\"w:7\",\"ptr\":\"log:s_demo#seq=3\",\"snippet\":\"图脉冲命中\",\"ephemeralWeight\":0.91}}\n\n",
            "data: {\"kind\":\"huanqi-break\",\"reason\":\"repeat-tail\",\"chars\":1500}\n\n",
            "data: [DONE]\n\n",
            "data: {\"kind\":\"end\",\"sessionId\":\"s_demo\",\"steps\":1,\"maxSteps\":60,\"canContinue\":false}"
        )
        .as_bytes();

        // 刻意按 5 字节极端切分（强制劈开中文 UTF-8 3 字节序列与 \r\n\r\n 边界）
        let mut events = Vec::new();
        for piece in raw_stream.chunks(5) {
            events.extend(parser.push_bytes(piece));
        }
        events.extend(parser.finish());

        assert_eq!(events.len(), 7);
        assert_eq!(
            events[0],
            TurnStreamEvent::Start {
                session_id: "s_demo".into(),
                max_steps: Some(60),
                continue_turn: false,
            }
        );
        assert_eq!(
            events[2],
            TurnStreamEvent::Delta {
                delta_type: "reasoning".into(),
                delta: "先查极光记忆".into(),
            }
        );
        assert_eq!(
            events[3],
            TurnStreamEvent::Delta {
                delta_type: "text".into(),
                delta: "你好，星系观测站！".into(),
            }
        );
        assert_eq!(
            events[4],
            TurnStreamEvent::HmmPush {
                ptr: "log:s_demo#seq=3".into(),
                snippet: "图脉冲命中".into(),
                weight: 0.91,
                node_id: Some("w:7".into()),
                topic_shifted: true,
            }
        );
        assert_eq!(
            events[5],
            TurnStreamEvent::HuanqiBreak {
                reason: "repeat-tail".into(),
                chars: Some(1500),
            }
        );
        assert!(matches!(
            events[6],
            TurnStreamEvent::End { steps: Some(1), .. }
        ));
    }

    #[test]
    fn missing_receipts_never_report_success(){
        for v in [Value::Null,json!({}),json!({"ok":true}),json!({"ok":false,"snapshot":{"id":"S"}})] {
            assert!(confirmed_snapshot_id(&v).is_none());
            assert!(!confirmed_probe(&v));
        }
        assert_eq!(confirmed_snapshot_id(&json!({"ok":true,"snapshot":{"id":"S"}})),Some("S"));
        assert!(confirmed_probe(&json!({"ok":true,"results":{"peer":{"state":"online"}}})));
        assert!(!confirmed_probe(&json!({"ok":true,"results":{}})));
    }

    #[test]
    fn lost_post_response_is_never_sent_again_on_a_fresh_connection(){
        let listener = StdTcpListener::bind("127.0.0.1:0").unwrap();
        let addr=listener.local_addr().unwrap();
        let server=std::thread::spawn(move||{
            let (mut socket,_)=listener.accept().unwrap();
            assert!(read_http_request_blocking(&mut socket).starts_with("GET /warm "));
            socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: keep-alive\r\n\r\n{}").unwrap();
            assert!(read_http_request_blocking(&mut socket).starts_with("POST /once "));
            drop(socket);
            listener.set_nonblocking(true).unwrap();
            std::thread::sleep(Duration::from_millis(250));
            assert!(listener.accept().is_err(),"a second connection would replay the mutation");
        });
        let rt=tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async{
            let addr=addr.to_string();
            let request=|method,path:&str|http_request_once(addr.clone(),addr.clone(),method,
                path.to_owned(),Bytes::new(),None,Duration::from_secs(4));
            assert!(request(Method::GET,"/warm").await.is_ok());
            let err=request(Method::POST,"/once").await.unwrap_err();
            assert!(err.contains("未自动重发"));
        });
        server.join().unwrap();
    }

    #[test]
    fn test_real_loopback_sse_turn_stream_end_to_end() {
        let listener = StdTcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server_handle = std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let req_str = read_http_request_blocking(&mut sock);
            assert!(
                req_str.starts_with("POST /api/turn HTTP/1.1"),
                "unexpected request line: {req_str}"
            );
            assert!(req_str
                .to_ascii_lowercase()
                .contains("x-soul-token: test-token-123"));
            assert!(req_str.contains("\"sessionId\":\"s_live\""));
            assert!(req_str.contains("\"maxSteps\":40"));

            // 使用 chunked 编码模拟真实逐帧 SSE 推送
            let head = concat!(
                "HTTP/1.1 200 OK\r\n",
                "Content-Type: text/event-stream; charset=utf-8\r\n",
                "Cache-Control: no-cache\r\n",
                "Transfer-Encoding: chunked\r\n",
                "Connection: close\r\n\r\n"
            );
            sock.write_all(head.as_bytes()).unwrap();
            sock.flush().unwrap();

            let frames = [
                "data: {\"kind\":\"start\",\"sessionId\":\"s_live\",\"maxSteps\":40,\"continueTurn\":false}\n\n",
                "data: {\"kind\":\"delta\",\"type\":\"reasoning\",\"delta\":\"思考中\"}\n\n",
                "data: {\"kind\":\"delta\",\"type\":\"text\",\"delta\":\"逐字\"}\n\n",
                "data: {\"kind\":\"delta\",\"type\":\"text\",\"delta\":\"流式到达\"}\n\n",
                "data: {\"kind\":\"tool\",\"callId\":\"c1\",\"name\":\"soul_health\",\"args\":{}}\n\n",
                "data: {\"kind\":\"tool_result\",\"callId\":\"c1\",\"name\":\"soul_health\",\"ok\":true,\"content\":\"ok\"}\n\n",
                "data: {\"kind\":\"end\",\"sessionId\":\"s_live\",\"steps\":1,\"maxSteps\":40,\"canContinue\":false}\n\n",
            ];
            for f in frames {
                let chunk = format!("{:x}\r\n{}\r\n", f.len(), f);
                sock.write_all(chunk.as_bytes()).unwrap();
                sock.flush().unwrap();
                std::thread::sleep(Duration::from_millis(8));
            }
            sock.write_all(b"0\r\n\r\n").unwrap();
            sock.flush().unwrap();
            let _ = sock.shutdown(Shutdown::Both);
        });

        let hub = ApiHub::new(format!("http://{addr}"), Some("test-token-123".into())).unwrap();
        hub.start_turn_stream("s_live".into(), Some("测试流式".into()), Some(40), false);

        let mut received = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if let Some(
                ApiExtEvent::TurnStream(ev) | ApiExtEvent::TurnStreamSession { event: ev, .. },
            ) = hub.try_recv_ext()
            {
                let is_end = matches!(ev, TurnStreamEvent::End { .. });
                received.push(ev);
                if is_end {
                    break;
                }
            } else {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        server_handle.join().unwrap();

        assert_eq!(received.len(), 7);
        assert!(matches!(received[0], TurnStreamEvent::Start { .. }));
        assert_eq!(
            received[2],
            TurnStreamEvent::Delta {
                delta_type: "text".into(),
                delta: "逐字".into(),
            }
        );
        assert_eq!(
            received[3],
            TurnStreamEvent::Delta {
                delta_type: "text".into(),
                delta: "流式到达".into(),
            }
        );
        assert!(matches!(received[6], TurnStreamEvent::End { .. }));
    }

    #[test]
    fn test_real_loopback_turn_stream_http_409_and_aligned_routes() {
        let listener = StdTcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server_handle = std::thread::spawn(move || {
            // 顺序服务 3 个请求：409 /api/turn、POST /api/answer、GET /api/chat/status
            for _ in 0..3 {
                let (mut sock, _) = listener.accept().unwrap();
                let req = read_http_request_blocking(&mut sock);
                let (status_line, body) = if req.starts_with("POST /api/turn ") {
                    (
                        "HTTP/1.1 409 Conflict",
                        r#"{"ok":false,"busy":true,"error":"该会话已有正在运行的回合"}"#,
                    )
                } else if req.starts_with("POST /api/answer ") {
                    assert!(req.contains("\"questionId\":\"q-99\""), "req={req}");
                    assert!(req.contains("\"text\":\"同意\""), "req={req}");
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"questionId":"q-99","sessionId":"s1","recordedAt":"2026-12-03T00:00:00Z"}"#,
                    )
                } else if req.starts_with("GET /api/chat/status ") {
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"enabled":true,"started":true,"auth":"pair","port":7311,"urls":["http://127.0.0.1:7311"],"devices":[]}"#,
                    )
                } else {
                    (
                        "HTTP/1.1 404 Not Found",
                        r#"{"ok":false,"error":"unexpected"}"#,
                    )
                };
                let resp = format!(
                    "{status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                sock.write_all(resp.as_bytes()).unwrap();
                sock.flush().unwrap();
                let _ = sock.shutdown(Shutdown::Both);
            }
        });

        let hub = ApiHub::new(format!("http://{addr}"), None).unwrap();

        // 1. 409 busy 应收到 Error + 兜底 End，不会挂死
        hub.start_turn_stream("s_busy".into(), Some("hi".into()), None, false);
        let mut saw_err = false;
        let mut saw_end = false;
        let deadline = Instant::now() + Duration::from_secs(4);
        while Instant::now() < deadline && !saw_end {
            if let Some(
                ApiExtEvent::TurnStream(ev) | ApiExtEvent::TurnStreamSession { event: ev, .. },
            ) = hub.try_recv_ext()
            {
                match ev {
                    TurnStreamEvent::Error { message } => {
                        assert!(message.contains("409"));
                        saw_err = true;
                    }
                    TurnStreamEvent::End { .. } => saw_end = true,
                    _ => {}
                }
            } else {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        assert!(saw_err && saw_end);

        // 2. POST /api/answer 字段校验
        hub.answer_question("q-99".into(), "同意".into());
        let deadline = Instant::now() + Duration::from_secs(4);
        let mut answered_ok = false;
        while Instant::now() < deadline {
            if let Some(ApiExtEvent::QuestionAnswered { id, result }) = hub.try_recv_ext() {
                assert_eq!(id, "q-99");
                assert!(result.unwrap().ok);
                answered_ok = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(answered_ok);

        // 3. GET /api/chat/status 真实配对路由校验
        hub.fetch_pairing_status();
        let deadline = Instant::now() + Duration::from_secs(4);
        let mut pairing_ok = false;
        while Instant::now() < deadline {
            if let Some(ApiExtEvent::PairingStatus(res)) = hub.try_recv_ext() {
                let st = res.unwrap();
                assert!(st.ok && st.started && st.port == Some(7311));
                pairing_ok = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(pairing_ok);

        server_handle.join().unwrap();
    }

    #[test]
    fn test_v160_qq_compact_and_federation_workspace_routes_end_to_end() {
        let listener = StdTcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server_handle = std::thread::spawn(move || {
            for _ in 0..6 {
                let (mut sock, _) = listener.accept().unwrap();
                let req = read_http_request_blocking(&mut sock);
                let (status_line, body) = if req.starts_with("GET /api/aurabot/qq-probe ") {
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"status":"ready","hint":"已就绪","nextAction":"ready"}"#,
                    )
                } else if req.starts_with("POST /api/aurabot/qq-connect ") {
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"connected":true,"status":"ready","steps":[{"id":"probe_gateway","ok":true,"detail":"ok"}],"nextAction":"connected","hint":"已打通"}"#,
                    )
                } else if req.starts_with("POST /api/harness/compact ") {
                    assert!(req.contains("\"sessionId\":\"s_cmp\""), "req={req}");
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"mode":"native","sessionId":"s_cmp","compacted":true,"compactedFrames":12,"savedTokens":4800}"#,
                    )
                } else if req.starts_with("GET /api/federation/workspaces ") {
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"hostWorkspaces":{"dsh":{"host":"dsh","workspace":"workspace/dsh","autoHeal":true,"online":true}},"routes":[],"recentDeliveries":[]}"#,
                    )
                } else if req.starts_with("POST /api/federation/workspaces ") {
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"host":"dsh","message":"已保存"}"#,
                    )
                } else if req.starts_with("POST /api/federation/deliver ") {
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"delivered":true,"host":"dsh","healed":false,"resolvedSessionId":"session-1"}"#,
                    )
                } else {
                    (
                        "HTTP/1.1 404 Not Found",
                        r#"{"ok":false,"error":"unexpected"}"#,
                    )
                };
                let resp = format!(
                    "{status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                sock.write_all(resp.as_bytes()).unwrap();
                sock.flush().unwrap();
                let _ = sock.shutdown(Shutdown::Both);
            }
        });

        let hub = ApiHub::new(format!("http://{addr}"), None).unwrap();

        hub.probe_qq_gateway();
        let mut got = 0;
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && got == 0 {
            if let Some(ApiExtEvent::QqProbe(res)) = hub.try_recv_ext() {
                assert!(res.unwrap().ok);
                got += 1;
            } else {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        assert_eq!(got, 1);

        hub.connect_qq_one_click(json!({}));
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && got == 1 {
            if let Some(ApiExtEvent::QqConnect(res)) = hub.try_recv_ext() {
                assert!(res.unwrap().connected);
                got += 1;
            } else {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        assert_eq!(got, 2);

        hub.trigger_harness_compact("s_cmp".into());
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && got == 2 {
            if let Some(ApiExtEvent::HarnessCompact(res)) = hub.try_recv_ext() {
                let r = res.unwrap();
                assert!(r.ok && r.compacted && r.saved_tokens == 4800);
                got += 1;
            } else {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        assert_eq!(got, 3);

        hub.fetch_federation_workspaces();
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && got == 3 {
            if let Some(ApiExtEvent::FederationWorkspaces(res)) = hub.try_recv_ext() {
                let w = res.unwrap();
                assert!(w.ok && w.host_workspaces.contains_key("dsh"));
                got += 1;
            } else {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        assert_eq!(got, 4);

        hub.save_federation_workspace(json!({ "host": "dsh", "workspace": "workspace/dsh" }));
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && got == 4 {
            if let Some(ApiExtEvent::FederationWorkspaceSaved(res)) = hub.try_recv_ext() {
                assert!(res.unwrap().ok);
                got += 1;
            } else {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        assert_eq!(got, 5);

        hub.deliver_federation_session(json!({ "host": "dsh", "message": "hello" }));
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && got == 5 {
            if let Some(ApiExtEvent::FederationDeliver(res)) = hub.try_recv_ext() {
                let d = res.unwrap();
                assert!(d.ok && d.delivered);
                got += 1;
            } else {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        assert_eq!(got, 6);

        server_handle.join().unwrap();
    }

    #[test]
    fn test_v200_sse_cache_telemetry_and_turn_request_model_override_end_to_end() {
        let listener = StdTcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server_handle = std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let req_str = read_http_request_blocking(&mut sock);
            assert!(
                req_str.starts_with("POST /api/turn HTTP/1.1"),
                "unexpected request: {req_str}"
            );
            assert!(
                req_str.contains("\"sessionId\":\"s_v20_sse\""),
                "req={req_str}"
            );
            assert!(
                req_str.contains("\"provider\":\"anthropic\""),
                "req={req_str}"
            );
            assert!(
                req_str.contains("\"model\":\"claude-sonnet-4-5\""),
                "req={req_str}"
            );
            assert!(
                req_str.contains("\"reasoningEffort\":\"high\""),
                "req={req_str}"
            );

            let head = concat!(
                "HTTP/1.1 200 OK\r\n",
                "Content-Type: text/event-stream; charset=utf-8\r\n",
                "Cache-Control: no-cache\r\n",
                "Transfer-Encoding: chunked\r\n",
                "Connection: close\r\n\r\n"
            );
            sock.write_all(head.as_bytes()).unwrap();
            sock.flush().unwrap();

            let frames = [
                "data: {\"kind\":\"start\",\"sessionId\":\"s_v20_sse\",\"maxSteps\":80,\"continueTurn\":false}\n\n",
                "data: {\"type\":\"cache_telemetry\",\"kind\":\"cache_telemetry\",\"sessionId\":\"s_v20_sse\",\"step\":2,\"prefixStable\":true,\"prefixMatchTokens\":4950,\"prefixMatchRatio\":0.99,\"currPrefixRatio\":0.98,\"breakReason\":null,\"sixSlotBreakdown\":{\"persona\":1200,\"manual\":400,\"index\":300,\"history\":2800,\"material\":150,\"input\":150},\"usage\":{\"inputTokens\":5000,\"outputTokens\":140,\"cacheReadTokens\":4850,\"cacheWriteTokens\":0,\"cacheMissTokens\":150,\"cacheHitRatio\":0.97},\"cacheReadTokens\":4850,\"cacheWriteTokens\":0,\"cacheMissTokens\":150,\"cacheHitRatio\":0.97}\n\n",
                "data: {\"kind\":\"delta\",\"type\":\"text\",\"delta\":\"缓存命中 97%\"}\n\n",
                "data: {\"kind\":\"end\",\"sessionId\":\"s_v20_sse\",\"steps\":2,\"maxSteps\":80,\"canContinue\":false}\n\n",
            ];
            for f in frames {
                let chunk = format!("{:x}\r\n{}\r\n", f.len(), f);
                sock.write_all(chunk.as_bytes()).unwrap();
                sock.flush().unwrap();
                std::thread::sleep(Duration::from_millis(6));
            }
            sock.write_all(b"0\r\n\r\n").unwrap();
            sock.flush().unwrap();
            let _ = sock.shutdown(Shutdown::Both);
        });

        let client = ApiClient::new(format!("http://{addr}"), Some("tok-v20".into())).unwrap();
        let req = TurnRequest::new(
            "s_v20_sse".into(),
            Some("测试六槽位缓存遥测".into()),
            Some(80),
            false,
        )
        .with_model_override(
            Some("anthropic".into()),
            Some("claude-sonnet-4-5".into()),
            Some("high".into()),
        );
        client.start_turn_stream_with_request(req);

        let mut received = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if let Some(
                ApiExtEvent::TurnStream(ev) | ApiExtEvent::TurnStreamSession { event: ev, .. },
            ) = client.try_recv_ext()
            {
                let is_end = matches!(ev, TurnStreamEvent::End { .. });
                received.push(ev);
                if is_end {
                    break;
                }
            } else {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        server_handle.join().unwrap();

        assert_eq!(received.len(), 4);
        match &received[1] {
            TurnStreamEvent::CacheTelemetry(snap) => {
                assert_eq!(snap.step, 2);
                assert!(snap.prefix_stable);
                assert_eq!(snap.prefix_match_tokens, 4950);
                assert_eq!(snap.cache_read_tokens, 4850);
                assert_eq!(snap.cache_miss_tokens, Some(150));
                assert_eq!(snap.input_tokens, Some(5000));
                assert_eq!(snap.output_tokens, Some(140));
                assert_eq!(snap.cache_hit_ratio, Some(0.97));
                assert_eq!(
                    snap.six_slot_breakdown.as_ref().unwrap().total_tokens(),
                    5000
                );
            }
            other => panic!("expected CacheTelemetry at index 1, got {other:?}"),
        }
    }

    #[test]
    fn test_v200_all_twelve_routes_end_to_end() {
        let listener = StdTcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server_handle = std::thread::spawn(move || {
            for _ in 0..12 {
                let (mut sock, _) = listener.accept().unwrap();
                let req = read_http_request_blocking(&mut sock);
                let (status_line, body) = if req.starts_with("GET /api/models ") {
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"active":{"provider":"deepseek-official","protocol":"openai","model":"deepseek-chat","reasoningEffort":"medium"},"reasoningLevels":["off","low","medium","high","max"],"models":[{"id":"deepseek-official/deepseek-chat","provider":"deepseek-official","providerName":"DeepSeek 官方","protocol":"openai","model":"deepseek-chat","name":"DeepSeek Chat","configured":true,"active":true,"supportsReasoning":true,"reasoningEfforts":["off","low","medium","high","max"],"supportsCache":true,"contextWindow":131072,"maxTokens":8192,"inputModalities":["text"]}]}"#,
                    )
                } else if req.starts_with("POST /api/harness/model ") {
                    assert!(req.contains("\"sessionId\":\"s_m1\""), "req={req}");
                    assert!(req.contains("\"reasoningEffort\":\"max\""), "req={req}");
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"sessionId":"s_m1","modelConfig":{"provider":"anthropic","protocol":"anthropic","model":"claude-sonnet-4-5","reasoningEffort":"max"}}"#,
                    )
                } else if req.starts_with("GET /api/harness/engine?sessionId=s_m1 ") {
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"sessionId":"s_m1","active":false,"modelConfig":{"provider":"anthropic","protocol":"anthropic","model":"claude-sonnet-4-5","reasoningEffort":"max"},"sixSlotBreakdown":{"persona":900,"manual":300,"index":150,"history":1800,"material":100,"input":250},"cache":{"prefixStable":true,"prefixMatchTokens":3200,"prefixMatchRatio":0.99,"currPrefixRatio":0.96,"cacheReadTokens":3100,"cacheWriteTokens":0,"cacheMissTokens":100,"cacheHitRatio":0.968,"inputTokens":3500,"outputTokens":90},"subtasks":[]}"#,
                    )
                } else if req
                    .starts_with("GET /api/echo/graph/topology?limitNodes=180&session=s_m1 ")
                {
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"graphReady":true,"nodes":[{"id":"mo::mo:1","kind":"mo","source":"mo","calls":3,"damping":1.0,"weight":1.4,"label":"星图主链","ptr":"墨:1","activePulse":0.92,"isPrimaryChain":true}],"edges":[],"stats":{"totalNodes":10,"totalEdges":20,"crossPlatformEdges":6,"activePulseNodes":1,"dampedNodes":0,"edgesByKind":{"mo_anchor":{"count":6,"ratio":0.3,"crossPlatform":6}}}}"#,
                    )
                } else if req.starts_with("POST /api/echo/graph/enrich ") {
                    assert!(req.contains("\"dryRun\":true"), "req={req}");
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"dryRun":true,"written":false,"totals":{"nodesUpserted":1,"edgesUpserted":10,"crossPlatformEdges":8}}"#,
                    )
                } else if req.starts_with("GET /api/echo/hmm/candidates ") {
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"count":1,"totalMatched":1,"pendingCount":1,"candidates":[{"id":"cand-9","sessionId":"s_m1","type":"fact","text":"验证四域分层","ref":"session:s_m1","status":"pending","confidence":0.87}]}"#,
                    )
                } else if req.starts_with("POST /api/echo/hmm/candidates/decide ") {
                    assert!(req.contains("\"id\":\"cand-9\""), "req={req}");
                    assert!(req.contains("\"decision\":\"accept\""), "req={req}");
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"decision":"accept","candidate":{"id":"cand-9","status":"accepted","ledgerRowId":12},"ledgerRow":{"rowId":12,"type":"fact","text":"验证四域分层"}}"#,
                    )
                } else if req.starts_with("GET /api/storage/health ") {
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"readonly":true,"tierStatus":"four-domain-optimal","domains":{"hotMeta":{"bytes":10000,"totalBytes":10000},"vectors":{"exists":true,"bytes":5000,"totalBytes":5000,"isolated":true},"graph":{"exists":true,"bytes":2000,"totalBytes":2000,"externalPresent":true},"archives":{"exists":true,"shardCount":1,"totalBytes":3000,"shards":[]},"totalLibraryBytes":20000},"vectorsHealth":{"deprecatedModelsCount":0},"legacyGraphHealth":{"hasLegacyGraphTables":false},"analyzeHealth":{"analyzed":true,"hasStat1Table":true,"stat1Rows":12},"reclaimEstimate":{"estimatedNetDiskSavingsBytes":0}}"#,
                    )
                } else if req.starts_with("POST /api/storage/maintain ") {
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"readonly":false,"skipped":false,"actions":["ANALYZE","PRAGMA optimize"],"stat1Rows":12,"dbBytes":10000}"#,
                    )
                } else if req.starts_with("POST /api/ark/export ") {
                    assert!(req.contains("\"label\":\"release-v20\""), "req={req}");
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"exported":true,"arkId":"soul-ark-release-v20","arkPath":"ark/soul-ark-release-v20","manifest":{"counts":{"ledgerRows":12},"credentialScan":{"passed":true,"findings":0},"manifestSha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}}"#,
                    )
                } else if req.starts_with("GET /api/ark/verify?path=ark%2Fdemo-1 ") {
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"valid":true,"code":"OK","arkId":"demo-1","arkPath":"ark/demo-1","credentialLeakCount":0,"filesChecked":4,"counts":{"verifiedLedgerRows":12},"errors":[]}"#,
                    )
                } else if req.starts_with("POST /api/ark/import ") {
                    assert!(req.contains("\"arkPath\":\"ark/demo-1\""), "req={req}");
                    assert!(req.contains("\"targetDir\":\"restore/demo\""), "req={req}");
                    assert!(req.contains("\"dryRun\":true"), "req={req}");
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"imported":false,"dryRun":true,"arkId":"demo-1","arkPath":"ark/demo-1","targetDir":"restore/demo","counts":{"verifiedLedgerRows":12},"verification":{"valid":true,"credentialLeakCount":0}}"#,
                    )
                } else {
                    (
                        "HTTP/1.1 404 Not Found",
                        r#"{"ok":false,"error":"unexpected route"}"#,
                    )
                };
                let resp = format!(
                    "{status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                sock.write_all(resp.as_bytes()).unwrap();
                sock.flush().unwrap();
                let _ = sock.shutdown(Shutdown::Both);
            }
        });

        let client = ApiClient::new(format!("http://{addr}"), Some("tok-v20".into())).unwrap();

        let wait_ext = || -> ApiExtEvent {
            let deadline = Instant::now() + Duration::from_secs(5);
            while Instant::now() < deadline {
                if let Some(ev) = client.try_recv_ext() {
                    return ev;
                }
                std::thread::sleep(Duration::from_millis(4));
            }
            panic!("timed out waiting for ApiExtEvent");
        };

        // 1. GET /api/models
        client.fetch_models();
        match wait_ext() {
            ApiExtEvent::SelectableModels(Ok(r)) => {
                assert!(r.ok && r.models.len() == 1 && r.providers.len() == 1);
                assert_eq!(r.reasoning_levels.len(), 5);
            }
            other => panic!("unexpected event #1: {other:?}"),
        }

        // 2. POST /api/harness/model
        client.set_session_model(SetSessionModelRequest {
            session_id: "s_m1".into(),
            provider: Some("anthropic".into()),
            model: Some("claude-sonnet-4-5".into()),
            reasoning_effort: Some("max".into()),
        });
        match wait_ext() {
            ApiExtEvent::SessionModelSet { session_id, result } => {
                assert_eq!(session_id, "s_m1");
                let r = result.unwrap();
                assert!(r.ok && r.model_config.unwrap().reasoning_effort == "max");
            }
            other => panic!("unexpected event #2: {other:?}"),
        }

        // 3. GET /api/harness/engine
        client.fetch_harness_engine("s_m1".into());
        match wait_ext() {
            ApiExtEvent::HarnessEngine { session_id, result } => {
                assert_eq!(session_id, "s_m1");
                let snap = result.unwrap();
                assert!(snap.ok);
                assert_eq!(snap.six_slot_breakdown.unwrap().total_tokens(), 3500);
                assert_eq!(snap.cache.unwrap().cache_read_tokens, 3100);
            }
            other => panic!("unexpected event #3: {other:?}"),
        }

        // 4. GET /api/echo/graph/topology
        client.fetch_graph_topology(Some("s_m1".into()), Some(180));
        match wait_ext() {
            ApiExtEvent::GraphTopology(Ok(r)) => {
                assert!(r.ok && r.graph_ready && r.nodes.len() == 1);
                assert_eq!(r.stats.edge_counts.get("mo_anchor"), Some(&6));
            }
            other => panic!("unexpected event #4: {other:?}"),
        }

        // 5. POST /api/echo/graph/enrich
        client.trigger_graph_enrich(true);
        match wait_ext() {
            ApiExtEvent::GraphEnrich(Ok(r)) => {
                assert!(r.ok && r.dry_run && r.totals.unwrap().cross_platform_edges == 8);
            }
            other => panic!("unexpected event #5: {other:?}"),
        }

        // 6. GET /api/echo/hmm/candidates
        client.fetch_hmm_candidates();
        match wait_ext() {
            ApiExtEvent::HmmCandidates(Ok(r)) => {
                assert!(r.ok && r.pending_count == 1 && r.candidates[0].id == "cand-9");
            }
            other => panic!("unexpected event #6: {other:?}"),
        }

        // 7. POST /api/echo/hmm/candidates/decide
        client.decide_hmm_candidate("cand-9".into(), "accept".into());
        match wait_ext() {
            ApiExtEvent::HmmCandidateDecided {
                candidate_id,
                action,
                result,
            } => {
                assert_eq!(candidate_id, "cand-9");
                assert_eq!(action, "accept");
                let r = result.unwrap();
                assert!(r.ok && r.ledger_row.unwrap().row_id == 12);
            }
            other => panic!("unexpected event #7: {other:?}"),
        }

        // 8. GET /api/storage/health
        client.fetch_storage_health();
        match wait_ext() {
            ApiExtEvent::StorageHealth(Ok(r)) => {
                assert!(r.ok && r.domains.unwrap().total_library_bytes == 20_000);
                assert!(r.analyze_health.unwrap().analyzed);
            }
            other => panic!("unexpected event #8: {other:?}"),
        }

        // 9. POST /api/storage/maintain
        client.run_storage_maintain();
        match wait_ext() {
            ApiExtEvent::StorageMaintain(Ok(r)) => {
                assert!(r.ok && r.stat1_rows == 12 && r.actions.len() == 2);
            }
            other => panic!("unexpected event #9: {other:?}"),
        }

        // 10. POST /api/ark/export
        client.export_soul_ark(Some("release-v20".into()));
        match wait_ext() {
            ApiExtEvent::SoulArkExport(Ok(r)) => {
                assert!(r.ok && r.exported && r.credential_leak_count == Some(0));
                assert!(r.manifest_sha256.is_some());
            }
            other => panic!("unexpected event #10: {other:?}"),
        }

        // 11. GET /api/ark/verify
        client.verify_soul_ark("ark/demo-1".into());
        match wait_ext() {
            ApiExtEvent::SoulArkVerify(Ok(r)) => {
                assert!(r.ok && r.valid == Some(true) && r.credential_leak_count == Some(0));
            }
            other => panic!("unexpected event #11: {other:?}"),
        }

        // 12. POST /api/ark/import
        client.import_soul_ark("ark/demo-1".into(), Some("restore/demo".into()), true);
        match wait_ext() {
            ApiExtEvent::SoulArkImport(Ok(r)) => {
                assert!(r.ok && r.dry_run && r.valid == Some(true));
            }
            other => panic!("unexpected event #12: {other:?}"),
        }

        server_handle.join().unwrap();
    }

    #[test]
    fn theme_external_asset_payload_extracts_asset_key_and_guards_download_url() {
        // 1) asset://<key> 伪协议：提取真实 assetKey，绝不发送 downloadUrl（防 400 DISALLOWED_URL）
        let p_custom = build_theme_external_asset_payload("p3r-reload", "asset://hd_wallpapers_4k");
        assert_eq!(p_custom.get("themeId"), Some(&json!("p3r-reload")));
        assert_eq!(p_custom.get("assetKey"), Some(&json!("hd_wallpapers_4k")));
        assert!(p_custom.get("downloadUrl").is_none());

        // 2) https:// 真实白名单外链：允许作为 downloadUrl 发送，默认 assetKey 回退 wallpapers4k
        let https_url =
            "https://github.com/cyanwell/dsh-agent-soul/releases/download/v2.6/pack.zip";
        let p_https = build_theme_external_asset_payload("custom-aurora", https_url);
        assert_eq!(p_https.get("assetKey"), Some(&json!("wallpapers4k")));
        assert_eq!(p_https.get("downloadUrl"), Some(&json!(https_url)));

        // 3) 非 https 协议或空串：不发送 downloadUrl
        let p_http =
            build_theme_external_asset_payload("custom-aurora", "http://example.com/a.zip");
        assert_eq!(p_http.get("assetKey"), Some(&json!("wallpapers4k")));
        assert!(p_http.get("downloadUrl").is_none());

        let p_empty = build_theme_external_asset_payload("p3r-reload", "   ");
        assert_eq!(p_empty.get("assetKey"), Some(&json!("wallpapers4k")));
        assert!(p_empty.get("downloadUrl").is_none());
    }

    #[test]
    fn store_install_payload_forwards_manifest_url() {
        let url = "https://raw.githubusercontent.com/cyanwell/dsh-agent-soul/v4main/themes/aurora/manifest.json";
        let p_camel = build_store_install_payload(
            "aurora",
            Some(json!({ "id": "aurora", "manifestUrl": url })),
        );
        assert_eq!(p_camel.get("id"), Some(&json!("aurora")));
        assert_eq!(p_camel.get("manifestUrl"), Some(&json!(url)));

        let p_snake = build_store_install_payload(
            "aurora",
            Some(json!({ "id": "aurora", "manifest_url": url })),
        );
        assert_eq!(p_snake.get("manifestUrl"), Some(&json!(url)));

        let p_none = build_store_install_payload("aurora", Some(json!({ "id": "aurora" })));
        assert!(p_none.get("manifestUrl").is_none());
    }

    #[test]
    fn test_reranker_four_routes_end_to_end() {
        let listener = StdTcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server_handle = std::thread::spawn(move || {
            for _ in 0..4 {
                let (mut sock, _) = listener.accept().unwrap();
                let req = read_http_request_blocking(&mut sock);
                let (status_line, body) = if req
                    .starts_with("GET /api/echo/reranker/status?refresh=1 ")
                {
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"hardware":{"platform":"win32","arch":"x64","cpuCores":16,"totalRamGb":32,"hasDiscreteGpu":true,"gpuName":"RTX 4060","gpuVramMb":8192,"gpuVendor":"nvidia","probeSource":"nvidia-smi","summary":"16 核 CPU · 32 GB 内存 · 8 GB 独显","detectedAt":"2026-12-10T00:00:00Z"},"recommendation":{"recommendedTier":"v2-m3","tier":"v2-m3","modelId":"BAAI/bge-reranker-v2-m3","executionMode":"gpu-with-cpu-fallback","headline":"推荐安装最强精排档","reason":"配有 8 GB 独显，推荐 v2-m3","summary":"16 核 CPU"},"tiers":[{"tier":"v2-m3","modelId":"BAAI/bge-reranker-v2-m3","displayName":"最强精排 · bge-reranker-v2-m3","shortName":"bge-reranker-v2-m3 (ONNX INT8)","approxSizeMb":550,"latencyHint":"GPU 15-35 ms","recommendedFor":"4 GB+ 独显","strengths":"多语长文本最强","recommended":true,"installed":false,"installedBytes":0,"missingFiles":["model_quantized.onnx"],"installedAt":null},{"tier":"off","modelId":null,"displayName":"暂不安装","shortName":"纯 P0","approxSizeMb":0,"latencyHint":"< 30 ms","recommendedFor":"内存 < 8 GB","strengths":"零下载","recommended":false,"installed":true,"installedBytes":0,"missingFiles":[],"installedAt":null}],"installedTiers":[],"activeInstalledTier":"off","download":{"state":"idle","activeTier":null,"useMirror":true,"currentFile":null,"filesCompleted":0,"filesTotal":0,"bytesDownloaded":0,"bytesTotal":0,"pct":0,"startedAt":null,"finishedAt":null,"error":null},"mirrorDefault":true,"ms":9}"#,
                    )
                } else if req.starts_with("POST /api/echo/reranker/install ") {
                    assert!(req.contains("\"tier\":\"v2-m3\""), "req={req}");
                    assert!(req.contains("\"useMirror\":true"), "req={req}");
                    assert!(
                        !req.contains("\"url\""),
                        "must not send url override: {req}"
                    );
                    (
                        "HTTP/1.1 202 Accepted",
                        r#"{"ok":true,"accepted":true,"tier":"v2-m3","useMirror":true,"download":{"state":"downloading","activeTier":"v2-m3","useMirror":true,"currentFile":"model_quantized.onnx","filesCompleted":0,"filesTotal":3,"bytesDownloaded":1048576,"bytesTotal":576716800,"pct":1,"startedAt":"2026-12-10T00:00:01Z","finishedAt":null,"error":null},"ms":4}"#,
                    )
                } else if req.starts_with("POST /api/echo/reranker/cancel ") {
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"cancelled":true,"tier":"v2-m3","download":{"state":"cancelled","activeTier":"v2-m3","useMirror":true,"currentFile":null,"filesCompleted":0,"filesTotal":3,"bytesDownloaded":1048576,"bytesTotal":576716800,"pct":1,"startedAt":"2026-12-10T00:00:01Z","finishedAt":"2026-12-10T00:00:02Z","error":null},"ms":2}"#,
                    )
                } else if req.starts_with("POST /api/echo/reranker/uninstall ") {
                    assert!(req.contains("\"tier\":\"v2-m3\""), "req={req}");
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"tier":"v2-m3","removed":true,"installedTiers":[],"download":{"state":"idle","activeTier":null,"useMirror":true,"currentFile":null,"filesCompleted":0,"filesTotal":0,"bytesDownloaded":0,"bytesTotal":0,"pct":0,"startedAt":null,"finishedAt":null,"error":null},"ms":3}"#,
                    )
                } else {
                    (
                        "HTTP/1.1 404 Not Found",
                        r#"{"ok":false,"error":"unexpected route"}"#,
                    )
                };
                let resp = format!(
                    "{status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                sock.write_all(resp.as_bytes()).unwrap();
                sock.flush().unwrap();
                let _ = sock.shutdown(Shutdown::Both);
            }
        });

        let client = ApiClient::new(format!("http://{addr}"), Some("tok-rerank".into())).unwrap();
        let wait_ev = || -> ApiEvent {
            let deadline = Instant::now() + Duration::from_secs(5);
            while Instant::now() < deadline {
                if let Some(ev) = client.try_recv() {
                    return ev;
                }
                std::thread::sleep(Duration::from_millis(4));
            }
            panic!("timed out waiting for ApiEvent");
        };

        client.fetch_reranker_status(true);
        match wait_ev() {
            ApiEvent::RerankerStatus {
                force_refresh,
                result: Ok(st),
            } => {
                assert!(force_refresh && st.ok);
                assert_eq!(
                    st.recommendation.as_ref().unwrap().recommended_tier,
                    "v2-m3"
                );
                assert_eq!(st.tiers.len(), 2);
                assert_eq!(st.tiers[1].model_id, None);
                assert_eq!(st.hardware.as_ref().unwrap().gpu_vram_mb, 8192);
            }
            other => panic!("unexpected event #1: {other:?}"),
        }

        client.install_reranker("v2-m3".into(), true);
        match wait_ev() {
            ApiEvent::RerankerInstall {
                tier,
                use_mirror,
                result: Ok(r),
            } => {
                assert_eq!(tier, "v2-m3");
                assert!(use_mirror && r.ok && r.accepted);
                assert_eq!(r.download.as_ref().unwrap().state, "downloading");
            }
            other => panic!("unexpected event #2: {other:?}"),
        }

        client.cancel_reranker();
        match wait_ev() {
            ApiEvent::RerankerCancel(Ok(r)) => {
                assert!(r.ok && r.cancelled);
                assert_eq!(r.download.as_ref().unwrap().state, "cancelled");
            }
            other => panic!("unexpected event #3: {other:?}"),
        }

        client.uninstall_reranker("v2-m3".into());
        match wait_ev() {
            ApiEvent::RerankerUninstall {
                tier,
                result: Ok(r),
            } => {
                assert_eq!(tier, "v2-m3");
                assert!(r.ok && r.removed);
                assert_eq!(r.installed_tiers.unwrap_or_default().len(), 0);
            }
            other => panic!("unexpected event #4: {other:?}"),
        }

        server_handle.join().unwrap();
    }

    #[test]
    fn test_echo_embedder_four_routes_end_to_end() {
        let listener = StdTcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server_handle = std::thread::spawn(move || {
            for _ in 0..4 {
                let (mut sock, _) = listener.accept().unwrap();
                let req = read_http_request_blocking(&mut sock);
                let (status_line, body) = if req.starts_with("GET /api/echo/embedder/status ") {
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"activeTier":"bge-small-zh","effectiveSearchTier":"bge-small-zh","recommendedTier":"qwen3-0.6b","hardware":{"gpuName":"NVIDIA RTX","hasDiscreteGpu":true,"totalRamGb":24.0},"tiers":[{"tier":"bge-small-zh","modelId":"BAAI/bge-small-zh-v1.5","displayName":"出厂轻量 · bge-small-zh (512d)","dimension":512,"approxSizeMb":24,"installed":true,"active":true,"bundled":true,"windowCount":477949,"coveragePct":100},{"tier":"qwen3-0.6b","modelId":"onnx-community/Qwen3-Embedding-0.6B-ONNX","displayName":"高配旗舰 · Qwen3-Embedding-0.6B (1024d)","dimension":1024,"approxSizeMb":596,"installed":false,"active":false,"bundled":false,"windowCount":0,"coveragePct":0}],"download":{"state":"idle","activeTier":null,"pct":0,"bytesDownloaded":0,"bytesTotal":0,"error":null},"buildJob":{"running":false,"tier":null,"processedWords":0,"writtenWindows":0,"lastError":null}}"#,
                    )
                } else if req.starts_with("POST /api/echo/embedder/install ") {
                    assert!(req.contains("\"tier\":\"qwen3-0.6b\""), "req={req}");
                    assert!(req.contains("\"useMirror\":true"), "req={req}");
                    (
                        "HTTP/1.1 202 Accepted",
                        r#"{"ok":true,"tier":"qwen3-0.6b","download":{"state":"downloading","activeTier":"qwen3-0.6b","pct":15,"bytesDownloaded":93000000,"bytesTotal":624000000,"error":null}}"#,
                    )
                } else if req.starts_with("POST /api/echo/embedder/activate ") {
                    assert!(req.contains("\"tier\":\"qwen3-0.6b\""), "req={req}");
                    assert!(req.contains("\"startBuild\":true"), "req={req}");
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"activeTier":"qwen3-0.6b","effectiveSearchTier":"bge-small-zh","buildStarted":true}"#,
                    )
                } else if req.starts_with("POST /api/echo/embedder/build-windows ") {
                    assert!(req.contains("\"tier\":\"qwen3-0.6b\""), "req={req}");
                    assert!(req.contains("\"maxWords\":2000"), "req={req}");
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"started":true,"tier":"qwen3-0.6b","message":"已启动后台增量建窗 (2000 词)"}"#,
                    )
                } else {
                    (
                        "HTTP/1.1 404 Not Found",
                        r#"{"ok":false,"error":"unexpected route"}"#,
                    )
                };
                let resp = format!(
                    "{status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                sock.write_all(resp.as_bytes()).unwrap();
                sock.flush().unwrap();
                let _ = sock.shutdown(Shutdown::Both);
            }
        });

        let client = ApiClient::new(format!("http://{addr}"), Some("tok-emb".into())).unwrap();
        let wait_ev = || -> ApiEvent {
            let deadline = Instant::now() + Duration::from_secs(5);
            while Instant::now() < deadline {
                if let Some(ev) = client.try_recv() {
                    return ev;
                }
                std::thread::sleep(Duration::from_millis(4));
            }
            panic!("timed out waiting for ApiEvent");
        };

        client.fetch_echo_embedder_status();
        match wait_ev() {
            ApiEvent::EchoEmbedderStatus(Ok(st)) => {
                assert!(st.ok);
                assert_eq!(st.recommended_tier, "qwen3-0.6b");
                assert_eq!(st.tiers.len(), 2);
            }
            other => panic!("unexpected event #1: {other:?}"),
        }

        client.echo_embedder_install("qwen3-0.6b".into(), true);
        match wait_ev() {
            ApiEvent::EchoEmbedderInstall {
                tier,
                use_mirror,
                result: Ok(r),
            } => {
                assert_eq!(tier, "qwen3-0.6b");
                assert!(use_mirror && r.ok);
                assert_eq!(r.download.as_ref().unwrap().pct, 15);
            }
            other => panic!("unexpected event #2: {other:?}"),
        }

        client.echo_embedder_activate("qwen3-0.6b".into(), Some(true));
        match wait_ev() {
            ApiEvent::EchoEmbedderActivate {
                tier,
                result: Ok(r),
            } => {
                assert_eq!(tier, "qwen3-0.6b");
                assert!(r.ok && r.build_started);
                assert_eq!(r.effective_search_tier.as_deref(), Some("bge-small-zh"));
            }
            other => panic!("unexpected event #3: {other:?}"),
        }

        client.echo_embedder_build_windows("qwen3-0.6b".into(), Some(2000));
        match wait_ev() {
            ApiEvent::EchoEmbedderBuildWindows {
                tier,
                result: Ok(r),
            } => {
                assert_eq!(tier, "qwen3-0.6b");
                assert!(r.ok && r.started);
            }
            other => panic!("unexpected event #4: {other:?}"),
        }

        server_handle.join().unwrap();
    }
}

#[cfg(test)]
mod ion_wire_tests {
    use super::{echo_open_path,echo_search_path,EchoSurface};
    use crate::models::EchoSearchResponse;
    use serde_json::json;

    #[test]
    fn search_routes_and_source_qualified_pointers() {
        assert_eq!(echo_search_path(EchoSurface::Both),"/api/echo/hybrid-search");
        for surface in [EchoSurface::Words,EchoSurface::Summaries] {
            assert_eq!(echo_search_path(surface),"/api/echo/search");
        }
        let path=echo_open_path("v4log:screening#seq=1",Some("events & trips"));
        let parsed=url::Url::parse(&format!("http://localhost{path}")).unwrap();
        let params:std::collections::HashMap<_,_>=parsed.query_pairs().into_owned().collect();
        assert_eq!(params["echoSourceId"],"events & trips");
        assert_eq!(params["ptr"],"v4log:screening#seq=1");
        assert!(!params.contains_key("ack"));
    }

    #[test]
    fn current_core_object_locks_and_numeric_supersession_are_supported(){
        // Extract of an offline Core HTTP response from synthetic screening notes.
        let mut payload = json!({ "ok": true, "engine": "echo-hybrid-p0", "query": "蓝湾放映会", "verdict": "high", "crag": { "verdict": "high", "abstained": false, "locks": { "oovLock": false, "geometryZLock": false, "rerankLock": false, "topZScore": null, "geometryMode": "raw" }, "confidence": 1 }, "evidencePlan": { "route": "adaptive", "role": "proposal", "reason": "lexical-topic-located", "constrained": false, "historical": false }, "counts": { "returned": 1, "fused": 1, "fts": 1, "vector": 0, "ledger": 0, "hopfield": 0, "suppressed": 0 }, "ms": 911, "results": [ { "ptr": "v4log:screening#seq=1", "echoSourceId": "notes", "score": 0.030655, "kind": "echo_word", "channels": [ "fts" ], "directedCoverage": 1, "snippet": "蓝湾放映会的场地已改为海岸邮局。签到 19:20，开场 19:30。", "supersededBy": null, "signedDelta": null } ] });
        let parsed:EchoSearchResponse=serde_json::from_value(payload.clone()).unwrap();
        assert!(parsed.ok);
        assert!(parsed.crag.unwrap().locks.is_object());
        assert_eq!(parsed.results[0].echo_source_id.as_deref(),Some("notes"));
        payload["results"][0]["supersededBy"]=json!(42);
        let migrated:EchoSearchResponse=serde_json::from_value(payload).unwrap();
        assert_eq!(migrated.results[0].superseded_by.as_deref(),Some("42"));
    }

    #[test]
    fn sse_stream_parser_handles_empty_malformed_and_cjk_split_chunks() {
        use super::SseStreamParser;
        use crate::models::TurnStreamEvent;

        let mut parser = SseStreamParser::new();
        // Empty chunks, bare delimiters, heartbeat comments, malformed JSON, [DONE]
        assert!(parser.push_bytes(b"").is_empty());
        assert!(parser.push_bytes(b"\n\n\r\n\r\n: keepalive\n\n").is_empty());
        assert!(parser.push_bytes(b"data: {not-valid-json\n\n").is_empty());
        assert!(parser.push_bytes(b"data: \n\n").is_empty());
        assert!(parser.push_bytes(b"data: [DONE]\n\n").is_empty());

        // CJK multi-byte UTF-8 split mid-character across chunks
        let payload = "data: {\"kind\":\"delta\",\"type\":\"text\",\"delta\":\"你好世界\"}\r\n\r\n".as_bytes();
        let mut events = Vec::new();
        for b in payload {
            events.extend(parser.push_bytes(std::slice::from_ref(b)));
        }
        assert_eq!(events.len(), 1);
        match &events[0] {
            TurnStreamEvent::Delta { delta_type, delta } => {
                assert_eq!(delta_type, "text");
                assert_eq!(delta, "你好世界");
            }
            other => panic!("expected Delta, got {other:?}"),
        }

        // Invalid UTF-8 bytes in SSE frame do not panic
        assert!(parser.push_bytes(&[0xff, 0xfe, b'\n', b'\n']).is_empty());
        assert!(parser.finish().is_empty());

        // Oversized pending frame triggers safe truncation error event
        let mut big = SseStreamParser::new();
        let chunk = vec![b'a'; 8 * 1024 * 1024 + 16];
        let big_events = big.push_bytes(&chunk);
        assert_eq!(big_events.len(), 1);
        assert!(matches!(big_events[0], TurnStreamEvent::Error { .. }));

        // Malformed JSON payloads into TurnStreamEvent::parse_sse_json
        assert!(TurnStreamEvent::parse_sse_json(&json!({})).is_none());
        assert!(TurnStreamEvent::parse_sse_json(&json!(null)).is_none());
        assert!(TurnStreamEvent::parse_sse_json(&json!({"type": 123, "delta": []})).is_none());
    }

    #[test]
    fn v462_decode_vm_screen_bytes_safe_and_limits() {
        // 1. Valid 2x2 PNG decodes off-thread cleanly into exact RGBA dimensions
        let mut png_bytes = Vec::new();
        let img = image::RgbaImage::from_fn(2, 2, |x, y| {
            image::Rgba([(x * 100) as u8, (y * 100) as u8, 200, 255])
        });
        let encoder = image::codecs::png::PngEncoder::new(&mut png_bytes);
        image::ImageEncoder::write_image(
            encoder,
            img.as_raw(),
            2,
            2,
            image::ExtendedColorType::Rgba8,
        )
        .unwrap();
        let frame = super::decode_vm_screen_bytes_safe(&png_bytes).unwrap();
        assert_eq!(frame.width, 2);
        assert_eq!(frame.height, 2);
        assert_eq!(frame.rgba.len(), 16);
        assert_eq!(&frame.rgba[0..4], &[0, 0, 200, 255]);

        // 2. Empty and corrupt bytes rejected safely
        assert!(super::decode_vm_screen_bytes_safe(b"").is_err());
        assert!(super::decode_vm_screen_bytes_safe(b"not a png").is_err());

        // 3. Oversized dimensions (> MAX_VM_SCREEN_DIM) rejected before pixel alloc
        let mut bomb_png = png_bytes.clone();
        // PNG IHDR width starts at byte 16, height at byte 20 (big-endian)
        bomb_png[16..20].copy_from_slice(&8192u32.to_be_bytes());
        bomb_png[20..24].copy_from_slice(&8192u32.to_be_bytes());
        assert!(super::decode_vm_screen_bytes_safe(&bomb_png).is_err());
    }

    #[test]
    fn echo_vault_history_falls_back_only_on_404() {
        use super::ApiClientConfig;
        use crate::models::EchoVaultHistoryResponse;
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::{Arc, Mutex};

        fn run_case(primary_status: &str, primary_body: &str) -> (Result<EchoVaultHistoryResponse, String>, Vec<String>) {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            let seen_paths: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
            let seen_bg = Arc::clone(&seen_paths);
            let status_owned = primary_status.to_string();
            let body_owned = primary_body.to_string();
            let expect_second = primary_status.starts_with("404");

            let handle = std::thread::spawn(move || {
                let max_reqs = if expect_second { 2 } else { 1 };
                for _ in 0..max_reqs {
                    let (mut stream, _) = listener.accept().unwrap();
                    let mut buf = [0u8; 2048];
                    let n = stream.read(&mut buf).unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]).to_string();
                    let path = req
                        .lines()
                        .next()
                        .and_then(|l| l.split_whitespace().nth(1))
                        .unwrap_or("")
                        .to_string();
                    seen_bg.lock().unwrap().push(path.clone());
                    let (st, resp_body) = if path.starts_with("/api/echo/vault/history") {
                        (status_owned.as_str(), body_owned.as_str())
                    } else {
                        ("200 OK", r#"{"ok":true,"versions":[]}"#)
                    };
                    let resp = format!(
                        "HTTP/1.1 {st}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                        resp_body.len()
                    );
                    stream.write_all(resp.as_bytes()).unwrap();
                }
            });

            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            let cfg = ApiClientConfig::new(format!("http://{addr}"), None, None);
            let res = rt.block_on(super::fetch_echo_vault_history_with_404_fallback(&cfg));
            handle.join().unwrap();
            let paths = seen_paths.lock().unwrap().clone();
            (res, paths)
        }

        // 404 falls back to legacy /api/echo/vault/versions
        let (res_404, paths_404) = run_case("404 Not Found", r#"{"error":"not found"}"#);
        assert!(res_404.is_ok(), "404 should fall back cleanly, got {res_404:?}");
        assert_eq!(paths_404, vec!["/api/echo/vault/history?limit=20", "/api/echo/vault/versions"]);

        // 401 must NOT fall back and must surface HTTP 401
        let (res_401, paths_401) = run_case("401 Unauthorized", "unauthorized");
        assert!(res_401.is_err(), "401 must fail");
        assert!(res_401.unwrap_err().contains("401"));
        assert_eq!(paths_401, vec!["/api/echo/vault/history?limit=20"]);

        // 500 must NOT fall back and must surface HTTP 500
        let (res_500, paths_500) = run_case("500 Internal Server Error", "boom");
        assert!(res_500.is_err(), "500 must fail");
        assert!(res_500.unwrap_err().contains("500"));
        assert_eq!(paths_500, vec!["/api/echo/vault/history?limit=20"]);
    }
}
