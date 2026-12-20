//! FFI 19 联邦记忆召回、远端只读门牌回取、静默单向上行同步（以电脑为主）与配对 QR 解析集成测试。

mod common;
#[path = "../../soul-llm/tests/mock/mod.rs"]
mod mock;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

use common::*;
use mock::{Captured, Reply, json_reply};
use serde_json::json;
use soul_ffi::*;

const TOKEN: &str = "FAKE-v430-device-token-9876543210";
const DESK_ID: &str = "11223344556677889900aabbccddeeff";

fn desktop_federated(
    received_row: Arc<AtomicU64>,
    import_calls: Arc<AtomicUsize>,
    epoch_changed: Arc<AtomicBool>,
    slow_recall: Arc<AtomicBool>,
) -> impl Fn(&Captured, usize) -> Reply + Send + Sync + 'static {
    move |c: &Captured, _| {
        let authed = c.header("x-chat-token") == Some(TOKEN) || c.header("authorization") == Some(&format!("Bearer {TOKEN}"));
        let path = c.path.split('?').next().unwrap_or("");
        match (c.method.as_str(), path) {
            ("POST", "/api/pair") => {
                if c.json()["code"] == "654321" {
                    Reply::Status {
                        status: 200,
                        content_type: "application/json",
                        body: json!({"ok": true, "device": {"id": "fold5dev01", "label": c.json()["label"], "createdAt": "2026-12-16T00:00:00Z"}})
                            .to_string()
                            .into_bytes(),
                        extra: vec![("Set-Cookie", format!("as_chat={TOKEN}; Path=/; HttpOnly; SameSite=Strict; Max-Age=31536000"))],
                    }
                } else {
                    json_reply(403, json!({"ok": false, "error": "PAIRING_FAILED"}))
                }
            }
            ("GET", "/api/status") => json_reply(200, json!({"ok": true, "service": "agent-soul mobile chat", "auth": {"mode": "pairing", "paired": authed}})),
            _ if !authed => json_reply(401, json!({"ok": false, "error": "PAIRING_REQUIRED"})),
            ("GET", "/api/memory/pulse") => json_reply(200, json!({"ok":true, "schema":"echo-pulse/4.4","items":[{"id":"demo","shared":true,"rev":1}]})),
            ("POST", "/api/memory/pulse") => {
                let request=c.json();
                assert_eq!(request["action"],"done");
                assert_eq!(request["rev"],1);
                json_reply(200,json!({"ok":true,"schema":"echo-pulse/4.4","items":[{"id":"demo","rev":2,"state":"done","shared":true}]}))
            }
            ("POST", "/api/memory/recall") => {
                if slow_recall.load(Ordering::SeqCst) {
                    // 故意延迟超过 1500ms，验证手机端严格短超时优雅降级不阻塞
                    std::thread::sleep(Duration::from_millis(2100));
                }
                let q = c.json()["query"].as_str().unwrap_or("").to_string();
                if c.json()["delivery"] == "automatic" {
                    return json_reply(200, json!({"ok":true,"items":[
                        {"ptr":"墨:88","snippet":"","hintOnly":true},
                        {"ptr":"墨:89","snippet":"本次可见正文","score":0.93,"answerCaution":"event"}
                    ]}));
                }
                json_reply(
                    200,
                    json!({
                        "ok": true,
                        "authority": "pc",
                        "mode": "hybrid",
                        "ms": 14,
                        "items": [
                            {
                                "ptr": "墨:88",
                                "snippet": format!("电脑主库结论：关于 {q} 的核心架构以 PC 为主库"),
                                "score": 0.94,
                                "source": "ledger",
                                "channels": ["fts", "vector", "ledger"],
                                "t": "2026-12-16T09:00:00+08:00",
                                "attributedTo": "pc"
                            }
                        ]
                    }),
                )
            }
            ("GET", "/api/pointer/open") => {
                if c.path.contains("INVALID") {
                    json_reply(400, json!({"ok": false, "error": "INVALID_POINTER", "hint": "门牌格式不合法"}))
                } else {
                    json_reply(
                        200,
                        json!({
                            "ok": true,
                            "authority": "pc",
                            "ptr": "墨:88",
                            "text": "电脑主库完整原文：手机联网时直查电脑，定时静默上行，离线完全独立。",
                            "meta": {
                                "kind": "ledger",
                                "source": "墨",
                                "t": "2026-12-16T09:00:00+08:00",
                                "truncated": false,
                                "segments": [
                                    {
                                        "ptr": "墨:88",
                                        "label": "fact",
                                        "text": "电脑主库完整原文：手机联网时直查电脑，定时静默上行，离线完全独立。",
                                        "focus": true
                                    }
                                ]
                            }
                        }),
                    )
                }
            }
            ("GET", "/api/memory/status") => json_reply(
                200,
                json!({
                    "ok": true,
                    "format": "agent-soul-memsync/v1",
                    "instanceId": DESK_ID,
                    "label": "书房主PC",
                    "accept": "push",
                    "firstRowHash": "a".repeat(64),
                    "received": { "lastRow": received_row.load(Ordering::SeqCst), "rows": 0 }
                }),
            ),
            ("POST", "/api/memory/import") => {
                import_calls.fetch_add(1, Ordering::SeqCst);
                if epoch_changed.load(Ordering::SeqCst) {
                    return json_reply(
                        409,
                        json!({
                            "ok": false,
                            "error": "MEMSYNC_ORIGIN_CHANGED",
                            "hint": "手机的账本像是被替换过（首行指纹变了）"
                        }),
                    );
                }
                let page = c.json();
                let rows = page["rows"].as_array().map(|a| a.len() as u64).unwrap_or(0);
                let next = page["next"].as_u64().unwrap_or(0);
                received_row.store(next, Ordering::SeqCst);
                json_reply(
                    200,
                    json!({
                        "ok": true,
                        "imported": rows,
                        "skipped": [],
                        "lastRow": next,
                        "replayed": false
                    }),
                )
            }
            _ => json_reply(404, json!({"ok": false, "error": "NOT_FOUND"})),
        }
    }
}

#[test]
fn ffi19_qr_parse_federated_recall_pointer_open_and_auto_push() {
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let received_row = Arc::new(AtomicU64::new(0));
    let import_calls = Arc::new(AtomicUsize::new(0));
    let epoch_changed = Arc::new(AtomicBool::new(false));
    let slow_recall = Arc::new(AtomicBool::new(false));

    let srv = rt.block_on(mock::start(desktop_federated(
        received_row.clone(),
        import_calls.clone(),
        epoch_changed.clone(),
        slow_recall.clone(),
    )));
    let addr = format!("127.0.0.1:{}", srv.port);

    let dir = tempfile::tempdir().unwrap();
    let (engine, _e) = open(dir.path(), true);
    assert_eq!(engine.info().ffi_api_version, 19);

    // 1. 解析 PC 端生成的 qrPayload（纯 JSON 与 deep-link 两种形态 + 非法拒绝）
    let qr_json = json!({
        "v": 1,
        "code": "654321",
        "urls": [format!("http://{addr}/"), "https://soul.example.com/"],
        "wsPath": "/api/acp/ws",
        "recallPath": "/api/memory/recall",
        "memsyncPath": "/api/memory",
        "syncRole": "pc-primary",
        "expiresAt": "2026-12-16T15:30:00Z"
    })
    .to_string();
    let qr = engine.parse_pairing_qr(qr_json).unwrap();
    assert_eq!(qr.version, 1);
    assert_eq!(qr.code, "654321");
    assert_eq!(qr.lan_address.as_deref(), Some(addr.as_str()));
    assert_eq!(qr.remote_url.as_deref(), Some("https://soul.example.com"));
    assert_eq!(qr.sync_role, "pc-primary");
    assert_eq!(qr.recall_path, "/api/memory/recall");
    assert!(engine.parse_pairing_qr("{not json".into()).is_err());

    // 2. 未配对时：联邦召回与自动上行均安全返回离线态，不抛错、不阻塞
    let offline_rec = rt.block_on(engine.remote_echo_recall("折叠屏".into(), 6)).unwrap();
    assert!(!offline_rec.online);
    assert_eq!(offline_rec.authority, "offline");
    assert!(offline_rec.items.is_empty());

    let not_paired_push = rt.block_on(engine.memory_sync_auto_push(5)).unwrap();
    assert_eq!(not_paired_push.status, "not_paired");

    // 3. 按 QR 配对（局域网）
    let st = rt.block_on(engine.link_pair(LinkTarget::lan(qr.lan_address.unwrap()), qr.code)).unwrap();
    assert!(st.paired);
    assert!(engine.federated_recall_enabled());

    // 4. 在线联邦召回：命中 PC 主库，打上 origin="pc"，且绝不把电脑记忆写进手机账本
    let ledger_before = engine.status().ledger_rows;
    let read=rt.block_on(engine.pulse_review(None)).unwrap();
    assert_eq!(serde_json::from_str::<serde_json::Value>(&read).unwrap()["items"][0]["rev"],1);
    let done=json!({"action":"done","id":"demo","op":"test-01","rev":1});
    let saved=rt.block_on(engine.pulse_review(Some(done.to_string()))).unwrap();
    assert_eq!(serde_json::from_str::<serde_json::Value>(&saved).unwrap()["items"][0]["state"],"done");
    let rec = rt.block_on(engine.remote_echo_recall("星云联邦".into(), 6)).unwrap();
    assert!(rec.online);
    assert_eq!(rec.authority, "pc");
    assert_eq!(rec.items.len(), 1);
    assert_eq!(rec.items[0].ptr, "墨:88");
    let automatic = rt.block_on(soul_llm::link::automatic_memory_recall_until(
        &format!("http://{addr}"), TOKEN, "星云联邦", 6,
        std::time::Instant::now()+Duration::from_millis(1500),
        &tokio_util::sync::CancellationToken::new()
    )).expect("automatic delivery");
    assert_eq!(automatic.items.len(),1);
    assert_eq!(automatic.items[0].ptr,"墨:89");
    assert!(automatic.items[0].needs_review);
    assert_eq!(automatic.items[0].snippet,"本次可见正文");
    assert_eq!(rec.items[0].origin, "pc");
    assert_eq!(engine.status().ledger_rows, ledger_before, "联邦召回只读引用，绝不写入手机本地账本");

    // 5. 远端门牌只读查看
    let opened = rt.block_on(engine.remote_pointer_open("墨:88".into(), 1)).unwrap();
    assert_eq!(opened.ptr, "墨:88");
    assert_eq!(opened.kind, soul_ffi::echo_ffi::EchoOpenKind::Ledger);
    assert!(opened.source.contains("电脑主库"));
    assert!(opened.segments.iter().any(|s| s.focus && s.text.contains("电脑主库完整原文")));
    assert!(rt.block_on(engine.remote_pointer_open("INVALID".into(), 1)).is_err());

    // 6. 慢查询 1500ms 短超时硬保护：自动降级返回 offline，绝不阻塞
    slow_recall.store(true, Ordering::SeqCst);
    let t0 = std::time::Instant::now();
    let timed_out = rt.block_on(engine.remote_echo_recall("超时验证".into(), 6)).unwrap();
    let elapsed = t0.elapsed();
    assert!(!timed_out.online, "超时后应优雅降级为 offline");
    assert!(timed_out.items.is_empty());
    assert!(elapsed < Duration::from_millis(2000), "应在 1.5s 硬超时内返回，实际 {:?}", elapsed);
    slow_recall.store(false, Ordering::SeqCst);

    // 7. 静默单向上行同步（以电脑为主）：
    // 先把首装种子以后的游标对齐或直接推一次，验证新增条目上行 -> 再次上行快速短路 no_changes
    let r_seed = rt.block_on(engine.memory_sync_auto_push(5)).unwrap();
    assert!(matches!(r_seed.status.as_str(), "pushed" | "no_changes"), "{r_seed:?}");

    let calls_before_noop = import_calls.load(Ordering::SeqCst);
    let r_noop = rt.block_on(engine.memory_sync_auto_push(5)).unwrap();
    assert_eq!(r_noop.status, "no_changes");
    assert_eq!(r_noop.pushed, 0);
    assert_eq!(import_calls.load(Ordering::SeqCst), calls_before_noop, "无新增时应快速短路不发 POST /api/memory/import");

    // 手机本地新写一条 fact -> 自动单向上行推给电脑
    engine
        .ledger_append(LedgerDraft {
            entry_type: "fact".into(),
            text: "手机端在地铁上记下的灵感：Z Fold5 双栏布局".into(),
            ledger_ref: None,
            feel: None,
            actor_uuid: "11111111-1111-4111-8111-111111111111".into(),
            audience: None,
            scene: None,
        })
        .unwrap();
    let r_push = rt.block_on(engine.memory_sync_auto_push(5)).unwrap();
    assert_eq!(r_push.status, "pushed");
    assert_eq!(r_push.pushed, 1);

    // 8. 纪元变更安全停手：手机再写一条，模拟电脑端返回 409 MEMSYNC_ORIGIN_CHANGED -> 返回 epoch_changed 绝不强推
    engine
        .ledger_append(LedgerDraft {
            entry_type: "fact".into(),
            text: "另一条待上行记录".into(),
            ledger_ref: None,
            feel: None,
            actor_uuid: "11111111-1111-4111-8111-111111111111".into(),
            audience: None,
            scene: None,
        })
        .unwrap();
    epoch_changed.store(true, Ordering::SeqCst);
    let r_epoch = rt.block_on(engine.memory_sync_auto_push(5)).unwrap();
    assert_eq!(r_epoch.status, "epoch_changed");
    assert_eq!(r_epoch.pushed, 0);
    assert!(r_epoch.detail.is_some());

    // 9. 联邦召回开关持久化切换
    assert_eq!(engine.set_federated_recall_enabled(false).unwrap(), false);
    assert_eq!(engine.federated_recall_enabled(), false);
    assert_eq!(engine.set_federated_recall_enabled(true).unwrap(), true);
}

/// P0-18：重新配对绝不把新设备凭据发往旧端点 A（包括旧 remote 与旧 tunnelUrl），
/// 设备从桌面 A 重配对到桌面 B（B 随后不可达）→ 旧端点 A 收到 0 次请求、零凭据泄露！
#[test]
fn p018_repair_to_desktop_b_never_leaks_credentials_to_old_desktop_a() {
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let hits_on_a_after_repair = Arc::new(AtomicUsize::new(0));
    let counting_a = Arc::new(AtomicBool::new(false));
    let token_a = "FAKE-desktop-A-token-aaaaaaaaaaaa";
    let token_b = "FAKE-desktop-B-token-bbbbbbbbbbbb";

    let hits_a_cb = hits_on_a_after_repair.clone();
    let counting_a_cb = counting_a.clone();
    let srv_a = rt.block_on(mock::start(move |c: &Captured, _| {
        if counting_a_cb.load(Ordering::SeqCst) {
            hits_a_cb.fetch_add(1, Ordering::SeqCst);
        }
        let path = c.path.split('?').next().unwrap_or("");
        if c.method == "POST" && path == "/api/pair" {
            return Reply::Status {
                status: 200,
                content_type: "application/json",
                body: json!({"ok": true, "device": {"id": "devA", "label": "Phone", "createdAt": "2026-12-16T00:00:00Z"}})
                    .to_string()
                    .into_bytes(),
                extra: vec![("Set-Cookie", format!("as_chat={token_a}; Path=/; HttpOnly; SameSite=Strict"))],
            };
        }
        json_reply(200, json!({"ok": true, "authority": "pc", "mode": "hybrid", "ms": 1, "items": []}))
    }));

    let srv_b = rt.block_on(mock::start(move |c: &Captured, _| {
        let path = c.path.split('?').next().unwrap_or("");
        if c.method == "POST" && path == "/api/pair" {
            return Reply::Status {
                status: 200,
                content_type: "application/json",
                body: json!({"ok": true, "device": {"id": "devB", "label": "Phone", "createdAt": "2026-12-16T00:00:00Z"}})
                    .to_string()
                    .into_bytes(),
                extra: vec![("Set-Cookie", format!("as_chat={token_b}; Path=/; HttpOnly; SameSite=Strict"))],
            };
        }
        json_reply(503, json!({"ok": false, "error": "UNAVAILABLE"}))
    }));

    let addr_a = format!("127.0.0.1:{}", srv_a.port);
    let addr_b = format!("127.0.0.1:{}", srv_b.port);
    let dir = tempfile::tempdir().unwrap();
    let (engine, _e) = open(dir.path(), true);

    // 1. 先配对桌面 A，并带有指向 A 的 tunnel url 与历史 remote 记录
    let target_a = LinkTarget {
        kind: LinkKind::Lan,
        address: addr_a.clone(),
        url: Some(format!("http://{addr_a}")),
        pin: None,
    };
    let st_a = rt.block_on(engine.link_pair(target_a, "111111".into())).unwrap();
    assert!(st_a.paired);
    // 人工往 link.json 注入历史 ACP remote 指向桌面 A，模拟用户曾连过桌面 A 的远程灵魂
    let link_path = data_root(dir.path()).join("config/link.json");
    let mut link_val: serde_json::Value = serde_json::from_slice(&std::fs::read(&link_path).unwrap()).unwrap();
    link_val["remote"] = json!({
        "url": format!("ws://{addr_a}/api/acp/ws"),
        "header": "authorization",
        "prefix": "Bearer ",
        "source": "device-token"
    });
    std::fs::write(&link_path, serde_json::to_vec_pretty(&link_val).unwrap()).unwrap();

    // 2. 重新配对到桌面 B（不传 url），随后停掉/不可达桌面 B
    let st_b = rt.block_on(engine.link_pair(LinkTarget::lan(addr_b.clone()), "222222".into())).unwrap();
    assert!(st_b.paired);
    assert_eq!(st_b.device_id.as_deref(), Some("devB"));
    drop(srv_b);

    // 确认 link.json 中已彻底清除旧 remote 与旧 tunnelUrl
    let after_json: serde_json::Value = serde_json::from_slice(&std::fs::read(&link_path).unwrap()).unwrap();
    assert!(after_json.get("remote").is_none(), "重配后必须清除旧 remote: {after_json}");
    assert!(after_json.get("tunnelUrl").is_none(), "重配后绝不能继承旧 tunnelUrl: {after_json}");

    // 3. 开始计数：此时桌面 B 已不可达，调用联邦回忆与门牌打开，旧桌面 A 必须收到 0 次请求、零 token_b 泄露！
    counting_a.store(true, Ordering::SeqCst);
    let rec = rt.block_on(engine.remote_echo_recall("机密测试".into(), 6)).unwrap();
    assert!(!rec.online);
    let _ = rt.block_on(engine.remote_pointer_open("墨:1".into(), 0));
    assert_eq!(
        hits_on_a_after_repair.load(Ordering::SeqCst),
        0,
        "重配到桌面 B 后旧端点 A 必须收到 0 次请求，绝不把新凭据发往旧端点！"
    );
    let expected_bearer = format!("Bearer {token_b}");
    for cap in srv_a.captured() {
        assert_ne!(cap.header("x-chat-token"), Some(token_b), "旧端点 A 绝不能收到 B 的 X-Chat-Token");
        assert_ne!(cap.header("authorization"), Some(expected_bearer.as_str()), "旧端点 A 绝不能收到 B 的 Bearer");
    }
}

/// P0-22 + P1-20 + P1-21：
/// 1) 远端联邦片段（origin == "pc"）只进入当轮临时模型上下文，绝不写入手机本地会话文件（frames.jsonl / index.jsonl）与本地账本；
/// 2) PC 返回 RRF rawScore (~0.016) + normalizedScore ([0,1]) 时，移动端主动召回按统一量纲命中；
/// 3) 多端点慢超时受单次 1500ms 绝对截止时间硬控，绝不叠加到 3s。
#[test]
fn p022_ephemeral_remote_snippets_never_persisted_and_p120_p121_calibration() {
    use futures_util::future::BoxFuture;
    use soul_core::agent::backend::{LlmBackend, LlmDelta, LlmFailure, LlmReply, LlmRequest, ToolCallReq};
    use soul_core::agent::io::NullIo;
    use soul_core::agent::recall::{FederatedHit, Recaller, RemoteRecallConfig, RemoteRecallProvider};
    use soul_core::agent::run::{AgentLoop, LoopConfig, RecallConfig, SystemPrompt, TurnInput};
    use soul_core::capability::TicketGate;
    use soul_core::ledger::Ledger;
    use soul_core::paths::Paths;
    use soul_core::session::SessionStore;
    use soul_core::tools::{ToolEnv, ToolRegistry};
    use std::sync::Mutex;
    use tokio_util::sync::CancellationToken;

    const REMOTE_SECRET_SNIPPET: &str = "REMOTE_PC_ONLY_EPHEMERAL_SNIPPET_994821_MUST_NOT_TOUCH_DISK";

    struct FakeRemoteProvider;
    impl RemoteRecallProvider for FakeRemoteProvider {
        fn is_enabled(&self) -> bool {
            true
        }
        fn recall<'a>(&'a self, _query: &'a str, _limit: usize, _cancel: &'a CancellationToken) -> BoxFuture<'a, Vec<FederatedHit>> {
            Box::pin(async move {
                vec![FederatedHit {
                    ptr: "墨:512".into(),
                    snippet: REMOTE_SECRET_SNIPPET.into(),
                    needs_review: false,
                    score: 0.0164, // 刻意放低量纲 score，验证 effective_score 优先取 normalized_score
                    raw_score: Some(0.0164),
                    normalized_score: Some(0.88),
                    source: "ledger".into(),
                    channels: vec!["fts".into(), "vector".into()],
                    t: Some("2026-12-16T09:00:00+08:00".into()),
                    origin: "pc".into(),
                }]
            })
        }
    }

    struct CaptureLlm {
        seen_requests: Arc<Mutex<Vec<LlmRequest>>>,
        step: AtomicUsize,
    }
    impl LlmBackend for CaptureLlm {
        fn chat<'a>(
            &'a self,
            req: &'a LlmRequest,
            _on_delta: &'a mut (dyn FnMut(LlmDelta) + Send),
            _cancel: &'a CancellationToken,
        ) -> BoxFuture<'a, Result<LlmReply, LlmFailure>> {
            self.seen_requests.lock().unwrap().push(req.clone());
            let idx = self.step.fetch_add(1, Ordering::SeqCst);
            Box::pin(async move {
                if idx == 0 {
                    Ok(LlmReply {
                        text: String::new(),
                        reasoning: String::new(),
                        thinking: None,
                        tool_calls: vec![ToolCallReq {
                            id: "call_echo_1".into(),
                            name: "soul_echo_search".into(),
                            args: json!({"query": "星云联邦"}),
                        }],
                        usage: None,
                    })
                } else {
                    Ok(LlmReply {
                        text: "已参考电脑主库完成回复。".into(),
                        reasoning: String::new(),
                        thinking: None,
                        tool_calls: vec![],
                        usage: None,
                    })
                }
            })
        }
    }

    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::new(dir.path().join("data"), dir.path().join("cache")).unwrap();
    let ledger = Ledger::open(&paths.ledger_dir(), &paths.import_batches()).unwrap();
    let ledger_before = ledger.len();
    let sessions = Arc::new(SessionStore::new(paths.clone()));
    let sid = sessions.create(Some("联邦临时上下文隔离测试")).unwrap().id;
    let env = Arc::new(ToolEnv {
        paths: paths.clone(),
        sessions: sessions.clone(),
        ledger: Arc::new(Mutex::new(ledger)),
        whole_read_only: false,
        charter_judge: None,
        post_turn: Default::default(),
        remote_recall: Some(Arc::new(FakeRemoteProvider)),
    });

    // 1) P1-21：验证 Recaller::observe_federated 按 normalizedScore (0.88) 统一量纲比较，使 RRF 0.0164 命中顺利进入主动召回
    let recaller = Recaller::new();
    let rcfg = RecallConfig {
        enabled: true,
        min_score: 0.60,
        dwell_turns: 1,
        cooldown_turns: 4,
        remote: RemoteRecallConfig::default(),
    };
    let cancel = CancellationToken::new();
    let pick = rt
        .block_on(recaller.observe_federated(&rcfg, &env, &sid, "星云联邦架构", 999, &cancel))
        .expect("normalizedScore=0.88 必须通过 min_score=0.60 进入主动召回");
    assert_eq!(pick.ptr, "墨:512");
    assert_eq!(pick.origin.as_deref(), Some("pc"));
    assert!(pick.score >= 0.85, "统一量纲后 score 应为 normalizedScore: {}", pick.score);

    // 2) P0-22：执行完整 AgentLoop 回合（调用 soul_echo_search 拿到远端 PC 片段 → 喂给第二步 LLM → 落盘检查）
    let seen_reqs = Arc::new(Mutex::new(Vec::new()));
    let llm = Arc::new(CaptureLlm { seen_requests: seen_reqs.clone(), step: AtomicUsize::new(0) });
    let mut lcfg = LoopConfig::default();
    lcfg.recall.enabled = false; // 聚焦测试工具结果落盘隔离
    let lp = AgentLoop::new(
        sessions.clone(),
        llm,
        Arc::new(ToolRegistry::standard()),
        env.clone(),
        vec![],
        Arc::new(Mutex::new(TicketGate::new())),
        SystemPrompt::default(),
        lcfg,
    );
    let res = rt.block_on(lp.run(TurnInput::user(&sid, "帮我查星云联邦"), &NullIo, &cancel));
    assert!(matches!(res.outcome, soul_core::agent::Outcome::Completed), "{:?}", res.outcome);

    // 2a) 第二步发给 LLM 的纯内存消息必须包含远端 snippet（当轮可见）
    let reqs = seen_reqs.lock().unwrap();
    assert_eq!(reqs.len(), 2);
    let step2_json = serde_json::to_string(&reqs[1].messages).unwrap();
    assert!(step2_json.contains(REMOTE_SECRET_SNIPPET), "当轮模型上下文必须能看到远端片段");

    // 2b) 手机本地账本行数不变
    assert_eq!(env.ledger().len(), ledger_before, "远端片段绝不写入手机本地账本");

    // 2c) 扫描手机本地会话文件（frames.jsonl & index.jsonl）：零包含远端原文 snippet，且保留 ptr 与 origin="pc"
    let sdir = sessions.dir(&sid).unwrap();
    let frames_txt = std::fs::read_to_string(sdir.join("frames.jsonl")).unwrap();
    let index_txt = std::fs::read_to_string(sdir.join("index.jsonl")).unwrap();
    assert!(!frames_txt.contains(REMOTE_SECRET_SNIPPET), "frames.jsonl 严禁包含远端原文 snippet！");
    assert!(!index_txt.contains(REMOTE_SECRET_SNIPPET), "index.jsonl 严禁包含远端原文 snippet！");
    assert!(frames_txt.contains("墨:512") && frames_txt.contains("\\\"origin\\\": \\\"pc\\\""), "落盘 tool_result 应保留来源门牌与 origin 标记");

    // 3) P1-20：双端点同时慢超时 → 总耗时受单次 1500ms 绝对截止时间硬控（绝不叠加到 3s）
    let slow_srv1 = rt.block_on(mock::start(|c: &Captured, _| {
        let path = c.path.split('?').next().unwrap_or("");
        if c.method == "POST" && path == "/api/pair" {
            return Reply::Status {
                status: 200,
                content_type: "application/json",
                body: json!({"ok": true, "device": {"id": "d1", "label": "P", "createdAt": "2026-12-16T00:00:00Z"}})
                    .to_string()
                    .into_bytes(),
                extra: vec![("Set-Cookie", format!("as_chat={TOKEN}; Path=/; HttpOnly; SameSite=Strict"))],
            };
        }
        std::thread::sleep(Duration::from_millis(1200));
        json_reply(503, json!({"ok": false}))
    }));
    let slow_srv2 = rt.block_on(mock::start(|_c: &Captured, _| {
        std::thread::sleep(Duration::from_millis(1200));
        json_reply(503, json!({"ok": false}))
    }));
    let dir2 = tempfile::tempdir().unwrap();
    let (eng2, _e2) = open(dir2.path(), true);
    let dual_target = LinkTarget {
        kind: LinkKind::Lan,
        address: format!("127.0.0.1:{}", slow_srv1.port),
        url: Some(format!("http://127.0.0.1:{}", slow_srv2.port)),
        pin: None,
    };
    rt.block_on(eng2.link_pair(dual_target, "123456".into())).unwrap();
    let t0 = std::time::Instant::now();
    let dual_rec = rt.block_on(eng2.remote_echo_recall("双端点超时".into(), 4)).unwrap();
    let dual_elapsed = t0.elapsed();
    assert!(!dual_rec.online);
    assert!(
        dual_elapsed < Duration::from_millis(2100),
        "双端点必须共享单次 1500ms 绝对截止时间，不得叠加到 ~2.4s-3s，实际 {:?}",
        dual_elapsed
    );
}

/// P1-23：传输层同时识别 409 MEMSYNC_ORIGIN_CHANGED 与 409 MEMSYNC_DESKTOP_EPOCH，统一映射为 epoch_changed。
#[test]
fn p123_auto_push_handles_both_origin_changed_and_desktop_epoch_409() {
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let err_code = Arc::new(std::sync::Mutex::new("MEMSYNC_ORIGIN_CHANGED".to_string()));
    let err_cb = err_code.clone();
    let srv = rt.block_on(mock::start(move |c: &Captured, _| {
        let path = c.path.split('?').next().unwrap_or("");
        match (c.method.as_str(), path) {
            ("POST", "/api/pair") => Reply::Status {
                status: 200,
                content_type: "application/json",
                body: json!({"ok": true, "device": {"id": "d_ep", "label": "P", "createdAt": "2026-12-16T00:00:00Z"}})
                    .to_string()
                    .into_bytes(),
                extra: vec![("Set-Cookie", format!("as_chat={TOKEN}; Path=/; HttpOnly; SameSite=Strict"))],
            },
            ("GET", "/api/memory/status") => json_reply(
                200,
                json!({
                    "ok": true,
                    "format": "agent-soul-memsync/v1",
                    "instanceId": DESK_ID,
                    "label": "PC",
                    "accept": "push",
                    "firstRowHash": "a".repeat(64),
                    "received": { "lastRow": 0, "rows": 0 }
                }),
            ),
            ("POST", "/api/memory/import") => {
                let code = err_cb.lock().unwrap().clone();
                json_reply(409, json!({"ok": false, "error": code, "hint": "纪元已变化"}))
            }
            _ => json_reply(404, json!({"ok": false})),
        }
    }));
    let dir = tempfile::tempdir().unwrap();
    let (engine, _e) = open(dir.path(), true);
    rt.block_on(engine.link_pair(LinkTarget::lan(format!("127.0.0.1:{}", srv.port)), "654321".into())).unwrap();
    engine
        .ledger_append(LedgerDraft {
            entry_type: "fact".into(),
            text: "触发双 409 纪元码测试记录".into(),
            ledger_ref: None,
            feel: None,
            actor_uuid: "11111111-1111-4111-8111-111111111111".into(),
            audience: None,
            scene: None,
        })
        .unwrap();

    // 1) 409 MEMSYNC_ORIGIN_CHANGED -> epoch_changed
    let r1 = rt.block_on(engine.memory_sync_auto_push(5)).unwrap();
    assert_eq!(r1.status, "epoch_changed");

    // 2) 409 MEMSYNC_DESKTOP_EPOCH -> 同样映射为 epoch_changed（绝不误判为 offline）
    *err_code.lock().unwrap() = "MEMSYNC_DESKTOP_EPOCH".to_string();
    let r2 = rt.block_on(engine.memory_sync_auto_push(5)).unwrap();
    assert_eq!(r2.status, "epoch_changed");
}
