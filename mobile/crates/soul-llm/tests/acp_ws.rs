//! ACP 的 WebSocket 传输（`acp::ws::WsLink`）和断线重连（`acp::remote::RemoteClient`），对着测试用的 WS 服务端跑。
//!
//! - 传输：凭证头、cookie 跨连接带回、Acp-Connection-Id、不带 Origin；401 / 404 带 code；心跳判死；连接超时和取消；
//!   wss 证书钉（钉对、钉错、没钉不认自签）。
//! - 重连：断网后退避重连、重新握手、`session/resume` 接回会话（不回放）、断线时还在等的 prompt 报 Closed；
//!   对方不支持 resume；Manual 不自动接；401 / 次数用完就放弃；shutdown。
//!
//! 证书都在内存里现场生成，不落文件；凭证是带 EXAMPLE 字样的假值。

mod ws_server;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rcgen::{CertificateParams, DnType, KeyPair, PublicKeyData};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use serde_json::{Value, json};
use soul_llm::acp::types::{InitializeRequest, LoadSessionRequest, NewSessionRequest, PromptRequest, StopReason};
use soul_llm::acp::ws::{format_pin, pin_of_cert};
use soul_llm::acp::{
    AcpConnection, AcpError, AcpLink, AcpStream, Backoff, ClientOptions, ContentBlock, MemoryLink, Reattach, RemoteClient, RemoteEvent, RemoteOptions, TransportError, WsLink,
    WsOptions, WsPolicy,
};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use ws_server::{ServerOpts, TOKEN};
use zeroize::Zeroizing;

const LOOPBACK: WsPolicy = WsPolicy { allow_loopback: true, require_pin: false };

fn token() -> Option<Zeroizing<String>> {
    Some(Zeroizing::new(TOKEN.to_string()))
}

// —— 脚本 agent ——

/// 一个按脚本回话的最小 agent：记下每条连接收到的请求（第几条连接、方法、参数）。
#[derive(Default)]
struct Script {
    resume: bool,
    conns: AtomicUsize,
    seen: Mutex<Vec<(usize, String, Value)>>,
}

impl Script {
    fn methods(&self, conn: usize) -> Vec<String> {
        self.seen.lock().unwrap().iter().filter(|(c, _, _)| *c == conn).map(|(_, m, _)| m.clone()).collect()
    }
    fn params(&self, conn: usize, method: &str) -> Option<Value> {
        self.seen.lock().unwrap().iter().find(|(c, m, _)| *c == conn && m == method).map(|(_, _, p)| p.clone())
    }
}

fn scripted(script: Arc<Script>) -> Arc<dyn AcpLink> {
    Arc::new(MemoryLink::new(move |agent: AcpStream| {
        tokio::spawn(run_script(script.clone(), agent));
    }))
}

async fn run_script(s: Arc<Script>, mut a: AcpStream) {
    let conn = s.conns.fetch_add(1, Ordering::SeqCst) + 1;
    while let Some(line) = a.rx.recv().await {
        let v: Value = serde_json::from_str(&line).unwrap();
        let (Some(id), Some(method)) = (v.get("id").cloned(), v.get("method").and_then(Value::as_str)) else { continue };
        let params = v.get("params").cloned().unwrap_or(Value::Null);
        s.seen.lock().unwrap().push((conn, method.to_string(), params.clone()));
        let result = match method {
            "initialize" => json!({
                "protocolVersion": 1,
                "agentCapabilities": {"loadSession": true, "sessionCapabilities": if s.resume { json!({"resume": {}}) } else { json!({}) }},
                "authMethods": []
            }),
            "session/new" => json!({"sessionId": "sess_1"}),
            "session/resume" => json!({}),
            "session/load" => {
                // 回放 200 片，再回结果：测屏障
                for i in 0..200 {
                    let up = json!({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": params["sessionId"], "update": {
                        "sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": format!("回放 {i}")}, "messageId": format!("r{i}")}}});
                    let _ = a.tx.send(up.to_string()).await;
                }
                json!({})
            }
            "session/prompt" => {
                let text = params["prompt"][0]["text"].as_str().unwrap_or("").to_string();
                if text == "hang" {
                    continue; // 一直不回：测断线时还在等的请求
                }
                let up = json!({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": params["sessionId"], "update": {
                    "sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": format!("第 {conn} 条连接：{text}")}, "messageId": "m1"}}});
                let _ = a.tx.send(up.to_string()).await;
                json!({"stopReason": "end_turn"})
            }
            _ => {
                let _ = a.tx.send(json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": "Method not found"}}).to_string()).await;
                continue;
            }
        };
        let _ = a.tx.send(json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string()).await;
    }
}

async fn ws_link(srv: &ws_server::WsServer, opts: WsOptions) -> WsLink {
    WsLink::from_url(&srv.url(), None, token(), LOOPBACK).unwrap().with_options(opts)
}

fn fast_ws() -> WsOptions {
    WsOptions { connect_timeout: Duration::from_secs(5), ..Default::default() }
}

// —— 传输 ——

#[tokio::test]
async fn sends_bearer_keeps_cookie_and_reads_connection_id() {
    let script = Arc::new(Script::default());
    let srv = ws_server::start(scripted(script.clone()), ServerOpts { token: Some(TOKEN.into()), set_cookie: Some("affinity=b1; Path=/; HttpOnly".into()), ..Default::default() }).await;
    let link = ws_link(&srv, fast_ws()).await;
    assert_eq!(link.kind(), "lan-ws");
    let cancel = CancellationToken::new();
    for round in 1..=2 {
        let (conn, _ev) = AcpConnection::start(link.connect(&cancel).await.unwrap(), ClientOptions::default());
        let init = conn.initialize(&InitializeRequest::agentsoul("0.0.0-test"), &cancel).await.unwrap();
        assert_eq!(init.protocol_version, 1);
        assert_eq!(link.connection_id().as_deref(), Some(format!("conn-{round}").as_str()));
        conn.close();
    }
    let ups = srv.upgrades();
    assert_eq!(ups.len(), 2);
    for u in &ups {
        assert_eq!(u.path, "/api/acp/ws");
        assert_eq!(u.header("authorization"), Some("Bearer test-token-EXAMPLE"));
        assert_eq!(u.header("origin"), None, "不带 Origin");
        assert_eq!(u.header("x-chat-token"), None);
    }
    assert_eq!(ups[0].header("cookie"), None);
    assert_eq!(ups[1].header("cookie"), Some("affinity=b1"), "第一次连接设的 cookie，重连时带回（会话粘滞）");
}

#[tokio::test]
async fn rejected_upgrades_carry_status_and_code() {
    let srv = ws_server::start(scripted(Arc::default()), ServerOpts { token: Some(TOKEN.into()), ..Default::default() }).await;
    let cancel = CancellationToken::new();
    let wrong = WsLink::from_url(&srv.url(), None, Some(Zeroizing::new("wrong-token-EXAMPLE".into())), LOOPBACK).unwrap();
    assert_eq!(wrong.connect(&cancel).await.err(), Some(TransportError::Http { status: 401, code: Some("PAIRING_REQUIRED".into()) }));
    let none = WsLink::from_url(&srv.url(), None, None, LOOPBACK).unwrap();
    assert!(matches!(none.connect(&cancel).await.err(), Some(TransportError::Http { status: 401, .. })));
    let path = format!("ws://{}/elsewhere", srv.addr);
    let bad_path = WsLink::from_url(&path, None, token(), LOOPBACK).unwrap();
    let e = bad_path.connect(&cancel).await.err().unwrap();
    assert_eq!(e, TransportError::Http { status: 404, code: Some("NOT_FOUND".into()) });
    assert!(e.to_string().contains("404"), "{e}");
}

#[tokio::test]
async fn heartbeat_detects_a_silent_peer() {
    let srv = ws_server::start(scripted(Arc::default()), ServerOpts { mute: true, ..Default::default() }).await;
    let opts = WsOptions { ping_interval: Duration::from_millis(100), ping_timeout: Duration::from_millis(350), ..fast_ws() };
    let link = ws_link(&srv, opts).await;
    let mut s = link.connect(&CancellationToken::new()).await.unwrap();
    let got = tokio::time::timeout(Duration::from_secs(5), s.rx.recv()).await.expect("心跳应该在几百毫秒内判死");
    assert_eq!(got, None);
    assert!(matches!(s.status.get(), Some(TransportError::Io(ref d)) if d.contains("心跳超时")), "{:?}", s.status.get());
}

#[tokio::test]
async fn connect_times_out_and_can_be_cancelled() {
    // 只接 TCP、不回握手
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let mut held = Vec::new();
        while let Ok((tcp, _)) = listener.accept().await {
            held.push(tcp);
        }
    });
    let url = format!("ws://{addr}/api/acp/ws");
    let link = WsLink::from_url(&url, None, token(), LOOPBACK).unwrap().with_options(WsOptions { connect_timeout: Duration::from_millis(300), ..Default::default() });
    let e = link.connect(&CancellationToken::new()).await.err().unwrap();
    assert!(matches!(e, TransportError::Connect(ref d) if d.contains("没连上")), "{e:?}");
    let cancel = CancellationToken::new();
    let c2 = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(50)).await;
        c2.cancel();
    });
    let link = WsLink::from_url(&url, None, token(), LOOPBACK).unwrap();
    assert_eq!(link.connect(&cancel).await.err(), Some(TransportError::Connect("已取消".into())));
}

// —— wss 证书钉 ——

struct SelfSigned {
    leaf: CertificateDer<'static>,
    key: PrivateKeyDer<'static>,
    spki_sha256: [u8; 32],
}

fn self_signed() -> SelfSigned {
    let key = KeyPair::generate().unwrap();
    let mut params = CertificateParams::new(vec!["127.0.0.1".to_string(), "localhost".to_string()]).unwrap();
    params.distinguished_name.push(DnType::CommonName, "AgentSoul Test Desktop");
    let cert = params.self_signed(&key).unwrap();
    let d = ring::digest::digest(&ring::digest::SHA256, &key.subject_public_key_info());
    let mut spki_sha256 = [0u8; 32];
    spki_sha256.copy_from_slice(d.as_ref());
    SelfSigned { leaf: cert.der().clone(), key: PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der())), spki_sha256 }
}

fn acceptor(c: &SelfSigned) -> tokio_rustls::TlsAcceptor {
    let cfg = rustls::ServerConfig::builder_with_provider(soul_llm::crypto_provider())
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![c.leaf.clone()], c.key.clone_key())
        .unwrap();
    tokio_rustls::TlsAcceptor::from(Arc::new(cfg))
}

#[tokio::test]
async fn wss_pin_accepts_only_the_pinned_key() {
    let cert = self_signed();
    let pin = pin_of_cert(&cert.leaf).unwrap();
    assert_eq!(pin, cert.spki_sha256, "pin_of_cert 和直接对 SPKI 算的 SHA-256 一致");
    let srv = ws_server::start_tls(scripted(Arc::default()), ServerOpts { token: Some(TOKEN.into()), ..Default::default() }, acceptor(&cert)).await;
    let cancel = CancellationToken::new();

    // 钉对：自签证书照样连上、能握手
    let link = WsLink::from_url(&srv.url(), Some(&format_pin(&pin)), token(), WsPolicy { allow_loopback: false, require_pin: true }).unwrap();
    assert_eq!(link.kind(), "tunnel-wss");
    let (conn, _ev) = AcpConnection::start(link.connect(&cancel).await.unwrap(), ClientOptions::default());
    assert_eq!(conn.initialize(&InitializeRequest::agentsoul("0.0.0-test"), &cancel).await.unwrap().protocol_version, 1);
    conn.close();

    // 钉错：拒绝，说清楚是钉不符
    let wrong = WsLink::from_url(&srv.url(), Some(&format_pin(&[7u8; 32])), token(), LOOPBACK).unwrap();
    match wrong.connect(&cancel).await.err() {
        Some(TransportError::Tls(d)) => assert!(d.contains("钉"), "{d}"),
        other => panic!("钉错应该报 Tls：{other:?}"),
    }
    // 没钉：按 webpki-roots 校验，自签证书不认
    let unpinned = WsLink::from_url(&srv.url(), None, token(), LOOPBACK).unwrap();
    assert!(matches!(unpinned.connect(&cancel).await.err(), Some(TransportError::Tls(_))));
    // 三次都只有钉对那次走到了升级
    assert_eq!(srv.upgrades().len(), 1);
}

// —— 断线重连 ——

fn remote_opts(reattach: Reattach) -> RemoteOptions {
    let mut o = RemoteOptions::new(InitializeRequest::agentsoul("0.0.0-test"));
    o.backoff = Backoff { initial: Duration::from_millis(20), max: Duration::from_millis(100) };
    o.client = ClientOptions { request_timeout: Duration::from_secs(5), load_timeout: Duration::from_secs(5), ..Default::default() };
    o.reattach = reattach;
    o
}

/// 一直读事件，记成简短的描述；Acp 事件只记更新里的文字。
fn collect(mut rx: mpsc::Receiver<RemoteEvent>) -> (Arc<Mutex<Vec<String>>>, tokio::task::JoinHandle<()>) {
    let log = Arc::new(Mutex::new(Vec::new()));
    let l = log.clone();
    let h = tokio::spawn(async move {
        while let Some(e) = rx.recv().await {
            let s = match e {
                RemoteEvent::Connected { generation, .. } => format!("connected {generation}"),
                RemoteEvent::Disconnected { generation, reason } => format!("disconnected {generation} {}", if reason.is_some() { "error" } else { "clean" }),
                RemoteEvent::Reconnecting { attempt, .. } => format!("reconnecting {attempt}"),
                RemoteEvent::ReconnectFailed { attempt, .. } => format!("reconnect-failed {attempt}"),
                RemoteEvent::Resumed { session_id } => format!("resumed {session_id}"),
                RemoteEvent::ResumeFailed { session_id, error } => format!("resume-failed {session_id} {}", error.code()),
                RemoteEvent::GaveUp { error } => format!("gave-up {error}"),
                RemoteEvent::Mark { token } => format!("mark {token}"),
                RemoteEvent::Acp { generation, event } => match event {
                    soul_llm::acp::AcpEvent::Update(n) => match &n.update {
                        soul_llm::acp::SessionUpdate::AgentMessageChunk(c) => format!("update {generation} {}", c.content.as_text().unwrap_or("")),
                        other => format!("update {generation} {}", other.kind()),
                    },
                    other => format!("acp {generation} {other:?}"),
                },
            };
            l.lock().unwrap().push(s);
        }
        l.lock().unwrap().push("end".into());
    });
    (log, h)
}

async fn wait_for(log: &Arc<Mutex<Vec<String>>>, what: &str) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        if log.lock().unwrap().iter().any(|s| s == what) {
            return;
        }
        assert!(tokio::time::Instant::now() < deadline, "10 秒内没等到「{what}」：{:?}", log.lock().unwrap());
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

fn prompt(sid: &str, text: &str) -> PromptRequest {
    PromptRequest { session_id: sid.into(), prompt: vec![ContentBlock::text(text)], meta: None }
}

#[tokio::test]
async fn reconnects_and_resumes_without_replay() {
    let script = Arc::new(Script { resume: true, ..Default::default() });
    let srv = ws_server::start(scripted(script.clone()), ServerOpts { token: Some(TOKEN.into()), ..Default::default() }).await;
    let link: Arc<dyn AcpLink> = Arc::new(ws_link(&srv, fast_ws()).await);
    let cancel = CancellationToken::new();
    let (client, rx, info) = RemoteClient::connect(link, remote_opts(Reattach::Resume), &cancel).await.unwrap();
    assert_eq!(info.protocol_version, 1);
    let (log, _h) = collect(rx);
    let sid = client.new_session(&NewSessionRequest { cwd: "/soul".into(), mcp_servers: vec![], meta: None }, &cancel).await.unwrap().session_id;
    assert_eq!(client.attached_sessions(), vec!["sess_1".to_string()]);

    // 一个回合挂着没回，这时断网：它报 Closed（结果不明，不重发）
    let hang = tokio::spawn({
        let conn = client.connection().unwrap();
        let (req, cancel) = (prompt(&sid, "hang"), cancel.clone());
        async move { conn.prompt(&req, &cancel).await }
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    srv.kill_connections();
    assert!(matches!(hang.await.unwrap(), Err(AcpError::Closed { .. })));

    wait_for(&log, "resumed sess_1").await;
    let conn = client.wait_connected(Duration::from_secs(5)).await.unwrap();
    assert_eq!(client.generation(), Some(2));
    assert_eq!(conn.prompt(&prompt(&sid, "你好"), &cancel).await.unwrap().stop(), StopReason::EndTurn);
    wait_for(&log, "update 2 第 2 条连接：你好").await;

    let l = log.lock().unwrap().clone();
    assert_eq!(&l[..5], &["connected 1", "disconnected 1 error", "reconnecting 1", "connected 2", "resumed sess_1"], "{l:?}");
    // 第二条连接上：重新握手，然后 resume（带原来的 cwd），没有 load（不回放），之后才是新的回合
    assert_eq!(script.methods(2), vec!["initialize", "session/resume", "session/prompt"]);
    assert_eq!(script.params(2, "session/resume").unwrap(), json!({"sessionId": "sess_1", "cwd": "/soul", "mcpServers": []}));
    assert_eq!(srv.upgrades().len(), 2);
    assert!(srv.upgrades().iter().all(|u| u.header("authorization") == Some("Bearer test-token-EXAMPLE")), "重连也带凭证");

    client.shutdown();
    wait_for(&log, "end").await;
    assert_eq!(log.lock().unwrap().iter().rev().nth(1).map(String::as_str), Some("disconnected 2 clean"));
    assert!(matches!(client.connection(), Err(AcpError::Closed { .. })));
    assert!(client.is_shut_down());
}

#[tokio::test]
async fn mark_comes_after_everything_received_before_it() {
    let script = Arc::new(Script::default());
    // 第二条连接起拒绝 TCP：断网后一直停在退避等待里
    let srv = ws_server::start(scripted(script.clone()), ServerOpts { refuse_from: Some(2), ..Default::default() }).await;
    let link: Arc<dyn AcpLink> = Arc::new(WsLink::from_url(&srv.url(), None, None, LOOPBACK).unwrap());
    let mut opts = remote_opts(Reattach::Manual);
    opts.backoff = Backoff { initial: Duration::from_secs(30), max: Duration::from_secs(30) };
    let cancel = CancellationToken::new();
    let (client, rx, _) = RemoteClient::connect(link, opts, &cancel).await.unwrap();
    let (log, _h) = collect(rx);
    let sid = client.new_session(&NewSessionRequest { cwd: "/soul".into(), mcp_servers: vec![], meta: None }, &cancel).await.unwrap().session_id;
    for round in 1..=3u64 {
        let req = LoadSessionRequest { session_id: sid.clone(), cwd: "/soul".into(), mcp_servers: vec![], meta: None };
        client.load_session(&req, &cancel).await.unwrap();
        client.mark(round);
        let want = format!("mark {round}");
        wait_for(&log, &want).await;
        let l = log.lock().unwrap().clone();
        let pos = l.iter().position(|s| *s == want).unwrap();
        let replayed = l[..pos].iter().filter(|s| s.starts_with("update 1 回放")).count();
        assert_eq!(replayed, 200 * round as usize, "第 {round} 次：load 返回前收到的回放分片都排在 Mark 前面");
    }
    // 重连等待期间（没有连接在转发）也马上发出
    srv.kill_connections();
    wait_for(&log, "reconnecting 1").await;
    client.mark(99);
    tokio::time::timeout(Duration::from_secs(3), wait_for(&log, "mark 99")).await.expect("重连等待期间 Mark 也要马上发出");
    client.shutdown();
    client.mark(100); // 结束以后什么也不做，不 panic
}

#[tokio::test]
async fn resume_unsupported_is_reported_and_manual_does_nothing() {
    for (reattach, expect) in [(Reattach::Resume, Some("resume-failed sess_1 ACP_UNSUPPORTED")), (Reattach::Manual, None)] {
        let script = Arc::new(Script { resume: false, ..Default::default() });
        let srv = ws_server::start(scripted(script.clone()), ServerOpts::default()).await;
        let link: Arc<dyn AcpLink> = Arc::new(WsLink::from_url(&srv.url(), None, None, LOOPBACK).unwrap());
        let cancel = CancellationToken::new();
        let (client, rx, _) = RemoteClient::connect(link, remote_opts(reattach), &cancel).await.unwrap();
        let (log, _h) = collect(rx);
        client.new_session(&NewSessionRequest { cwd: "/soul".into(), mcp_servers: vec![], meta: None }, &cancel).await.unwrap();
        srv.kill_connections();
        wait_for(&log, "connected 2").await;
        if let Some(e) = expect {
            wait_for(&log, e).await;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(script.methods(2), vec!["initialize"], "{reattach:?}：没声明 resume 时不发；Manual 时什么都不发");
        assert_eq!(client.attached_sessions(), vec!["sess_1".to_string()], "{reattach:?}：会话还挂着，上层可以自己 load");
        client.shutdown();
    }
}

#[tokio::test]
async fn gives_up_on_rejection_or_after_max_attempts() {
    // 重连时凭证被拒（401）：不再重试
    let srv = ws_server::start(scripted(Arc::default()), ServerOpts { reject_from: Some(2), ..Default::default() }).await;
    let link: Arc<dyn AcpLink> = Arc::new(WsLink::from_url(&srv.url(), None, None, LOOPBACK).unwrap());
    let cancel = CancellationToken::new();
    let (client, rx, _) = RemoteClient::connect(link, remote_opts(Reattach::Resume), &cancel).await.unwrap();
    let (log, h) = collect(rx);
    srv.kill_connections();
    tokio::time::timeout(Duration::from_secs(10), h).await.expect("放弃后事件通道应该结束").unwrap();
    let l = log.lock().unwrap().clone();
    assert_eq!(&l[..3], &["connected 1", "disconnected 1 error", "reconnecting 1"], "{l:?}");
    assert!(l[3].starts_with("gave-up") && l[3].contains("401"), "{l:?}");
    assert_eq!(l.len(), 5, "放弃后不再有别的事件：{l:?}");
    assert!(matches!(client.connection(), Err(AcpError::Closed { reason: Some(ref r) }) if r.contains("401")));
    assert_eq!(srv.upgrades().len(), 2, "401 之后没再连");

    // 对方连不上（TCP 一连上就关）：每次都算可重试，次数用完放弃
    let srv = ws_server::start(scripted(Arc::default()), ServerOpts { refuse_from: Some(2), ..Default::default() }).await;
    let link: Arc<dyn AcpLink> = Arc::new(WsLink::from_url(&srv.url(), None, None, LOOPBACK).unwrap());
    let mut opts = remote_opts(Reattach::Resume);
    opts.max_attempts = Some(2);
    let (client, rx, _) = RemoteClient::connect(link, opts, &cancel).await.unwrap();
    let (log, h) = collect(rx);
    srv.kill_connections();
    tokio::time::timeout(Duration::from_secs(10), h).await.expect("次数用完应该结束").unwrap();
    let l = log.lock().unwrap().clone();
    assert_eq!(&l[..6], &["connected 1", "disconnected 1 error", "reconnecting 1", "reconnect-failed 1", "reconnecting 2", "reconnect-failed 2"], "{l:?}");
    assert!(l[6].starts_with("gave-up") && l[6].contains("2 次"), "{l:?}");
    assert!(client.wait_connected(Duration::from_secs(1)).await.is_err());
}

#[tokio::test]
async fn first_connect_failure_is_reported_directly() {
    let srv = ws_server::start(scripted(Arc::default()), ServerOpts { token: Some(TOKEN.into()), ..Default::default() }).await;
    let link: Arc<dyn AcpLink> = Arc::new(WsLink::from_url(&srv.url(), None, Some(Zeroizing::new("wrong-token-EXAMPLE".into())), LOOPBACK).unwrap());
    let e = RemoteClient::connect(link, remote_opts(Reattach::Resume), &CancellationToken::new()).await.err().unwrap();
    assert_eq!(e, AcpError::Transport(TransportError::Http { status: 401, code: Some("PAIRING_REQUIRED".into()) }));
    assert_eq!(e.code(), "ACP_CONNECT");
    assert_eq!(srv.upgrades().len(), 1, "第一次失败不进自动重连");
}

#[tokio::test]
async fn dropping_the_last_handle_stops_reconnecting() {
    let script = Arc::new(Script::default());
    let srv = ws_server::start(scripted(script.clone()), ServerOpts::default()).await;
    let link: Arc<dyn AcpLink> = Arc::new(WsLink::from_url(&srv.url(), None, None, LOOPBACK).unwrap());
    let (client, rx, _) = RemoteClient::connect(link, remote_opts(Reattach::Resume), &CancellationToken::new()).await.unwrap();
    let (log, h) = collect(rx);
    let copy = client.clone();
    drop(client);
    assert!(copy.connection().is_ok(), "还有句柄时照常连着");
    drop(copy);
    tokio::time::timeout(Duration::from_secs(5), h).await.expect("最后一个句柄丢掉后应该结束").unwrap();
    assert_eq!(log.lock().unwrap().clone(), vec!["connected 1", "disconnected 1 clean", "end"]);
    srv.kill_connections();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(srv.upgrades().len(), 1, "不再重连");
}
