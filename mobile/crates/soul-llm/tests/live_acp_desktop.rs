//! 实网联调：手机端的 ACP 客户端（`WsLink` + `AcpConnection`）连**真的**电脑端 ACP 服务端
//! （上游 `src/acp-server/*`，挂在手机通道 `src/chat/mobile.mjs` 的 `/api/acp/ws` 上）。平时不跑，只在本机手动跑，
//! 用来确认和某个电脑端版本的协议还对得上。
//!
//! ```text
//! # 1. 临时目录里单独起电脑端的手机通道（不要用 7310 / 7311 / 8898，不要碰真实数据目录，不配任何真实 Key）：
//! #    $env:AGENT_SOUL_HOME = '<临时目录>'; node src/chat/mobile.mjs --port <端口> --host 127.0.0.1
//! #    控制台会打印 6 位配对码
//! # 2. 本测试：
//! $env:SOUL_TEST_DESKTOP_ADDR = '127.0.0.1:<端口>'   # 测试允许回环
//! $env:SOUL_TEST_DESKTOP_CODE = '123456'
//! cargo test -p soul-llm --test live_acp_desktop -- --ignored --nocapture
//! ```
//!
//! 走完：
//! - 配对（`LanLink`）拿设备凭证；
//! - WS 握手（`Authorization: Bearer`）→ `initialize`（核对扩展声明、defaultCwd、loadSession、list、resume）；
//! - `session/new` → 经手机通道发一条（让这个会话有一帧真实的用户消息）→ `session/list` → `session/load`（全量、带 afterSeq）
//!   → `session/resume`；
//! - `session/prompt`：单独起的电脑端没有回合运行器、也没配模型，只记下它回什么；
//! - 三个只读扩展：只记下结果；
//! - 假凭证、不带凭证：应回 401 `PAIRING_REQUIRED`。
//!
//! 凭证只在内存里，不打印。

use std::time::Duration;

use serde_json::{Map, Value, json};
use soul_llm::acp::types::{InitializeRequest, ListSessionsRequest, LoadSessionRequest, NewSessionRequest, PromptRequest, ResumeSessionRequest};
use soul_llm::acp::{AcpConnection, AcpError, AcpEvent, AcpLink, ClientOptions, ContentBlock, SessionUpdate, TransportError, WsLink, WsPolicy, ext};
use soul_llm::link::{DesktopLink, LanLink, parse_lan_address};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

const LOOPBACK: WsPolicy = WsPolicy { allow_loopback: true, require_pin: false };

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("先设置环境变量 {name}")).trim().to_string()
}

/// 已经到的事件都取出来（连接的读线程在交出响应之前，已经把前面的通知送进了事件通道）。
fn drain(ev: &mut mpsc::Receiver<AcpEvent>) -> Vec<AcpEvent> {
    let mut v = Vec::new();
    while let Ok(e) = ev.try_recv() {
        v.push(e);
    }
    v
}

/// 回放出来的消息片：(种类, messageId, seq, requestId, 文字)
type Chunk = (String, Option<String>, Option<i64>, Option<String>, String);

fn chunks(events: &[AcpEvent]) -> Vec<Chunk> {
    events
        .iter()
        .filter_map(|e| match e {
            AcpEvent::Update(n) => match &n.update {
                SessionUpdate::UserMessageChunk(c) | SessionUpdate::AgentMessageChunk(c) | SessionUpdate::AgentThoughtChunk(c) => {
                    let meta = c.meta.as_ref();
                    Some((
                        n.update.kind().to_string(),
                        c.message_id.clone(),
                        meta.and_then(|m| m.get(ext::meta::SEQ)).and_then(Value::as_i64),
                        meta.and_then(|m| m.get(ext::meta::REQUEST_ID)).and_then(Value::as_str).map(str::to_string),
                        c.content.as_text().unwrap_or("").to_string(),
                    ))
                }
                _ => None,
            },
            _ => None,
        })
        .collect()
}

fn kinds(events: &[AcpEvent]) -> Vec<String> {
    events
        .iter()
        .map(|e| match e {
            AcpEvent::Update(n) => n.update.kind().to_string(),
            AcpEvent::ExtNotification { method, .. } => method.clone(),
            other => format!("{other:?}").chars().take(40).collect(),
        })
        .collect()
}

/// 只读扩展：成功记下结果的键，失败记下错误码和说明。
async fn try_ext(conn: &AcpConnection, method: &str, params: Value, cancel: &CancellationToken) -> String {
    match conn.ext_request(method, params, cancel).await {
        Ok(v) => format!("成功，结果的键 {:?}", v.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>())),
        Err(AcpError::Rpc { error, .. }) => format!("报错 {} {}（data {:?}）", error.code, error.message, error.data),
        Err(e) => format!("出错 {e}"),
    }
}

#[tokio::test]
#[ignore = "实网测试：需要本机起一个电脑端手机通道（带 /api/acp/ws），见文件头"]
async fn live_acp_desktop_roundtrip() {
    let addr = parse_lan_address(&env("SOUL_TEST_DESKTOP_ADDR"), true).expect("地址要是局域网 IP:端口");
    let code = env("SOUL_TEST_DESKTOP_CODE");
    let cancel = CancellationToken::new();
    let url = format!("ws://{addr}/api/acp/ws");

    // 0. 配对，拿设备凭证
    let lan = LanLink::new(addr).unwrap();
    let paired = lan.pair(&code, "AgentSoul 手机 · ACP 联调", &cancel).await.expect("配对成功");
    let token: Zeroizing<String> = paired.token;
    println!("[0] 配对成功（凭证 {} 字节，不打印）", token.len());

    // 1. WS 握手 + initialize
    let link = WsLink::from_url(&url, None, Some(token.clone()), LOOPBACK).unwrap();
    let stream = link.connect(&cancel).await.expect("WS 升级（Authorization: Bearer）");
    println!("[1] WS 升级成功，Acp-Connection-Id：{}", link.connection_id().map(|s| if s.is_empty() { "（空）".into() } else { "有".to_string() }).unwrap_or("没给".into()));
    let opts = ClientOptions { request_timeout: Duration::from_secs(15), load_timeout: Duration::from_secs(15), prompt_timeout: Some(Duration::from_secs(20)), ..Default::default() };
    let (conn, mut ev) = AcpConnection::start(stream, opts);
    let init = conn.initialize(&InitializeRequest::agentsoul("0.4.0-live"), &cancel).await.expect("initialize");
    let caps = &init.agent_capabilities;
    let ext_cap = ext::capability(caps).expect("要声明 _meta[\"dev.agentsoul/ext\"]");
    let default_cwd = ext_cap.default_cwd.clone().expect("扩展声明里要有 defaultCwd");
    println!(
        "[1] initialize：protocolVersion={} loadSession={} list={} resume={} ext.version={} methods={:?} notifications={:?} defaultCwd 非空={} agentInfo.name={:?}",
        init.protocol_version,
        caps.load_session,
        caps.session_capabilities.list.is_some(),
        caps.session_capabilities.resume.is_some(),
        ext_cap.version,
        ext_cap.methods,
        ext_cap.notifications,
        !default_cwd.trim().is_empty(),
        init.agent_info.as_ref().map(|i| i.name.clone()),
    );
    assert_eq!(init.protocol_version, 1);
    assert!(caps.load_session && caps.session_capabilities.list.is_some() && caps.session_capabilities.resume.is_some());
    assert_eq!(ext_cap.version, 1);
    assert!(!default_cwd.trim().is_empty());
    for m in [ext::method::LEDGER_LIST, ext::method::ECHO_SEARCH, ext::method::POINTER_OPEN] {
        assert!(ext_cap.methods.iter().any(|x| x == m), "扩展声明里没有 {m}");
    }
    assert!(ext_cap.notifications.iter().any(|x| x == ext::notify::MEMORY_RECALL));
    drain(&mut ev);

    // 2. session/new（cwd 用 defaultCwd）
    let created = conn.new_session(&NewSessionRequest { cwd: default_cwd.clone(), mcp_servers: vec![], meta: None }, &cancel).await.expect("session/new");
    let sid = created.session_id.clone();
    let cfg = conn.session_config(&sid).unwrap_or_default();
    println!(
        "[2] session/new：sessionId 非空={} configOptions={:?} modes={:?}",
        !sid.is_empty(),
        cfg.options.iter().map(|o| (o.id.clone(), o.category.as_ref().map(|c| format!("{c:?}")))).collect::<Vec<_>>(),
        cfg.modes.as_ref().map(|m| (m.current_mode_id.clone(), m.available_modes.len())),
    );
    assert!(!sid.is_empty());

    // 3. 经手机通道发一条：新会话是最近的那个，手机通道会写进它，这样 load 有一帧真实的用户消息
    let text = format!("ACP 联调 {}", std::process::id());
    let sent = lan.send(&token, &text, &cancel).await.expect("经手机通道发一条");
    let sent_sid = sent.get("session").and_then(Value::as_str).unwrap_or("").to_string();
    let user_seq = sent.get("seq").and_then(Value::as_i64).expect("发送结果里有 seq");
    println!("[3] 手机通道 /api/send：写进了刚建的会话={} seq={user_seq} turned={:?}", sent_sid == sid, sent.get("turned"));
    assert_eq!(sent_sid, sid, "手机通道应该写进最近的会话，也就是刚建的那个");

    // 4. session/list：能看到这个会话
    let page = conn.list_sessions(&ListSessionsRequest::default(), &cancel).await.expect("session/list");
    let ours = page.sessions.iter().find(|s| s.session_id == sid);
    println!(
        "[4] session/list：{} 个会话，nextCursor={:?}，刚建的会话在列表里={}，它的 cwd 是 defaultCwd={}，updatedAt 有值={}",
        page.sessions.len(),
        page.next_cursor,
        ours.is_some(),
        ours.is_some_and(|s| s.cwd == default_cwd),
        ours.is_some_and(|s| s.updated_at.is_some()),
    );
    assert!(ours.is_some(), "session/list 里要有刚建的会话");

    // 5. session/load：全量回放，再带 afterSeq 增量
    let load = |after: Option<i64>| {
        let meta = after.map(|k| {
            let mut m = Map::new();
            m.insert(ext::meta::AFTER_SEQ.into(), json!(k));
            m
        });
        LoadSessionRequest { session_id: sid.clone(), cwd: default_cwd.clone(), mcp_servers: vec![], meta }
    };
    conn.load_session(&load(None), &cancel).await.expect("session/load（全量）");
    let full = chunks(&drain(&mut ev));
    println!("[5] session/load 全量回放 {} 片：{:?}", full.len(), full.iter().map(|(k, id, seq, rid, t)| (k.as_str(), id.is_some(), *seq, rid.clone(), t.chars().take(20).collect::<String>())).collect::<Vec<_>>());
    let user = full.iter().find(|(k, _, _, _, t)| k == "user_message_chunk" && *t == text).expect("回放里要有刚发的那条用户消息");
    assert_eq!(user.2, Some(user_seq), "用户消息的 dev.agentsoul/seq 要等于手机通道给的 seq");
    assert!(user.1.is_some(), "回放的消息片要带 messageId");
    assert!(full.iter().all(|c| c.2.is_some()), "回放的每一片都要带 dev.agentsoul/seq");

    conn.load_session(&load(Some(user_seq)), &cancel).await.expect("session/load（afterSeq）");
    let incr = chunks(&drain(&mut ev));
    println!("[5] session/load afterSeq={user_seq} 回放 {} 片：{:?}", incr.len(), incr.iter().map(|(k, _, seq, _, _)| (k.as_str(), *seq)).collect::<Vec<_>>());
    assert!(incr.iter().all(|c| c.2.is_some_and(|s| s > user_seq)), "afterSeq 只回放之后的");

    // 6. session/resume：不回放
    conn.resume_session(&ResumeSessionRequest { session_id: sid.clone(), cwd: default_cwd.clone(), mcp_servers: vec![], meta: None }, &cancel).await.expect("session/resume");
    let after_resume = drain(&mut ev);
    println!("[6] session/resume 成功，期间收到的事件：{:?}", kinds(&after_resume));
    assert!(chunks(&after_resume).is_empty(), "resume 不回放");

    // 7. session/prompt：单独起的电脑端没有回合运行器，只记下它回什么（带 requestId）
    let mut meta = Map::new();
    meta.insert(ext::meta::REQUEST_ID.into(), json!(format!("live-{}", std::process::id())));
    let r = conn.prompt(&PromptRequest { session_id: sid.clone(), prompt: vec![ContentBlock::text("联调：这一轮不该真的调模型")], meta: Some(meta) }, &cancel).await;
    match &r {
        Ok(p) => println!("[7] session/prompt 回了 stopReason={:?}", p.stop()),
        Err(AcpError::Rpc { error, .. }) => println!("[7] session/prompt 报错 code={} message={:?} data={:?}", error.code, error.message, error.data),
        Err(e) => println!("[7] session/prompt 出错：{e}"),
    }
    println!("[7] 期间收到的事件：{:?}", kinds(&drain(&mut ev)));

    // 8. 三个只读扩展：只记结果
    println!("[8] ledger/list：{}", try_ext(&conn, ext::method::LEDGER_LIST, json!({"limit": 5}), &cancel).await);
    println!("[8] echo/search：{}", try_ext(&conn, ext::method::ECHO_SEARCH, json!({"query": "联调"}), &cancel).await);
    let ptr = format!("v4log:{sid}#seq={user_seq}");
    println!("[8] pointer/open：{}", try_ext(&conn, ext::method::POINTER_OPEN, json!({"ptr": ptr}), &cancel).await);
    println!("[8] 不认识的扩展：{}", try_ext(&conn, "_dev.agentsoul/not_a_method", json!({}), &cancel).await);
    conn.close();

    // 9. 假凭证、不带凭证：401 PAIRING_REQUIRED
    for (label, tok) in [("假凭证", Some(Zeroizing::new("test-FAKE-EXAMPLE-token".to_string()))), ("不带凭证", None)] {
        let bad = WsLink::from_url(&url, None, tok, LOOPBACK).unwrap();
        let e = bad.connect(&cancel).await.err();
        println!("[9] {label}：{e:?}");
        assert_eq!(e, Some(TransportError::Http { status: 401, code: Some("PAIRING_REQUIRED".into()) }), "{label}");
    }
    // 路径不对
    let wrong = WsLink::from_url(&format!("ws://{addr}/api/acp/nope"), None, Some(token.clone()), LOOPBACK).unwrap();
    println!("[9] 路径不对：{:?}", wrong.connect(&cancel).await.err());
}
