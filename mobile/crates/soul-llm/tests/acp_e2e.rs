//! ACP 客户端端到端：同一套剧本，经不同的传输跑，结果和夹具逐帧相同。
//!
//! - `replay_fixture`（常规测试）：按 `tests/fixtures/acp/fake-agent-basic.jsonl` 回放。客户端发出的每一帧都要和录像
//!   逐字段相等，CI 上不需要 node。
//! - `replay_fixture_over_ws`（常规测试）：同一份夹具，放在测试用的 WebSocket 服务端后面回放，客户端走 `WsLink`
//!   （Bearer 凭证、升级握手、分帧都是真的）。回放对不上时服务端以 1011 关闭，客户端看得到。
//! - `live_node_agent` / `live_node_agent_ws`（默认忽略，要本机有 node）：拉起 `tools/acp-fake-agent.mjs`（stdio /
//!   `--ws`），边跑边录像，再和夹具比对：两种传输上的每一帧都和夹具相同。
//!   夹具要更新时：`ACP_RECORD=1 cargo test -p soul-llm --test acp_e2e -- --ignored live_node_agent --exact`。
//! - `live_node_agent_ws_reconnect`（默认忽略，要 node）：WS 版假 agent 上的断线重连：「断线」回合被对方掐断、
//!   挂着的审批在断线后由新连接收到（换了新 id）、重连后 resume、load(afterSeq) 补回断线期间的消息。
//!
//! 剧本覆盖：握手和扩展能力、会话列表分页、新建、默认回合（思考 / 消息 / 计划 / 用量）、带工具和审批的回合、
//! 带提问的回合、中途 `session/cancel` 的回合、扩展请求、扩展通知、`session/load` 只回放 afterSeq 之后的历史、关闭。

mod ws_server;

use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Map, Value, json};
use soul_llm::acp::content::{ToolCallContent, ToolCallStatus};
use soul_llm::acp::ext;
use soul_llm::acp::transport::{frames_from_jsonl, frames_to_jsonl, record};
use soul_llm::acp::types::{InitializeRequest, ListSessionsRequest, LoadSessionRequest, NewSessionRequest, PromptRequest, StopReason};
use soul_llm::acp::{
    AcpConnection, AcpError, AcpEvent, AcpLink, Backoff, ClientOptions, ContentBlock, RemoteClient, RemoteEvent, RemoteOptions, ReplayLink, Role, SessionUpdate, StdioLink,
    Transcript, WsLink, WsPolicy,
};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use ws_server::{ServerOpts, TOKEN};
use zeroize::Zeroizing;

const LOOPBACK: WsPolicy = WsPolicy { allow_loopback: true, require_pin: false };

fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn fixture_path() -> PathBuf {
    crate_dir().join("tests").join("fixtures").join("acp").join("fake-agent-basic.jsonl")
}

#[derive(Default)]
struct Seen {
    transcripts: HashMap<String, Transcript>,
    /// session/load 回放出来的片：(会话, 种类, 文本, seq)
    replayed: Vec<(String, String, String, i64)>,
    affects: usize,
    approved: Vec<String>,
    elicitations: usize,
    closed: Option<Option<String>>,
}

struct Outcome {
    ext_methods: Vec<String>,
    page1: Vec<String>,
    next_cursor: Option<String>,
    page2: Vec<String>,
    first: String,
    stops: Vec<StopReason>,
    ledger_stats: Value,
    seen: Seen,
}

fn text(s: &str) -> Vec<ContentBlock> {
    vec![ContentBlock::text(s)]
}

/// 处理 agent 发来的事件：审批选「允许一次」、提问答「小墨」、看到「我想想……」就通知主流程去取消。
async fn handle_events(mut ev: mpsc::Receiver<AcpEvent>, seen: Arc<Mutex<Seen>>, slow: mpsc::Sender<String>) {
    while let Some(e) = ev.recv().await {
        match e {
            AcpEvent::Update(n) => {
                {
                    let mut s = seen.lock().unwrap();
                    if let SessionUpdate::UserMessageChunk(c) | SessionUpdate::AgentMessageChunk(c) = &n.update
                        && let Some(seq) = c.meta.as_ref().and_then(|m| m.get(ext::meta::SEQ)).and_then(Value::as_i64)
                    {
                        s.replayed.push((n.session_id.clone(), n.update.kind().to_string(), c.content.as_text().unwrap_or("").to_string(), seq));
                    }
                    s.transcripts.entry(n.session_id.clone()).or_default().apply(&n.update);
                }
                let slow_now = matches!(&n.update, SessionUpdate::AgentMessageChunk(c) if c.content.as_text() == Some("我想想……"));
                if slow_now {
                    let _ = slow.send(n.session_id).await;
                }
            }
            AcpEvent::Permission(p) => {
                seen.lock().unwrap().approved.push(p.request.tool_call.tool_call_id.clone());
                assert_eq!(p.level(), Some("L1"));
                assert!(p.select("allow"));
            }
            AcpEvent::Elicitation(q) => {
                seen.lock().unwrap().elicitations += 1;
                let mut c = Map::new();
                c.insert("name".into(), json!("小墨"));
                assert!(q.accept(c));
            }
            AcpEvent::ExtNotification { method, .. } => {
                assert_eq!(method, ext::notify::AFFECT);
                seen.lock().unwrap().affects += 1;
            }
            AcpEvent::Closed { reason } => {
                seen.lock().unwrap().closed = Some(reason);
                return;
            }
            other => panic!("剧本里不该出现的事件：{other:?}"),
        }
    }
}

async fn run_scenario(link: &dyn AcpLink, record_to: Option<&mut Option<soul_llm::acp::Recording>>) -> Outcome {
    let cancel = CancellationToken::new();
    let stream = link.connect(&cancel).await.expect("连上");
    let stream = match record_to {
        Some(slot) => {
            let (s, rec) = record(stream);
            *slot = Some(rec);
            s
        }
        None => stream,
    };
    let opts = ClientOptions { request_timeout: Duration::from_secs(10), load_timeout: Duration::from_secs(10), prompt_timeout: Some(Duration::from_secs(10)), ..Default::default() };
    let (conn, ev) = AcpConnection::start(stream, opts);
    let seen = Arc::new(Mutex::new(Seen::default()));
    let (slow_tx, mut slow_rx) = mpsc::channel(1);
    let events = tokio::spawn(handle_events(ev, seen.clone(), slow_tx));

    let init = conn.initialize(&InitializeRequest::agentsoul("0.0.0-test"), &cancel).await.expect("握手");
    let ext_methods = ext::capability(&init.agent_capabilities).map(|c| c.methods).unwrap_or_default();

    let first = conn.new_session(&NewSessionRequest { cwd: "/soul".into(), mcp_servers: vec![], meta: None }, &cancel).await.unwrap().session_id;
    conn.new_session(&NewSessionRequest { cwd: "/soul".into(), mcp_servers: vec![], meta: None }, &cancel).await.unwrap();
    let p1 = conn.list_sessions(&ListSessionsRequest::default(), &cancel).await.unwrap();
    let page1: Vec<String> = p1.sessions.iter().map(|s| s.session_id.clone()).collect();
    let p2 = conn.list_sessions(&ListSessionsRequest { cursor: p1.next_cursor.clone(), ..Default::default() }, &cancel).await.unwrap();
    let page2: Vec<String> = p2.sessions.iter().map(|s| s.session_id.clone()).collect();

    let mut stops = Vec::new();
    for t in ["你好", "用工具读一下", "问我名字"] {
        let r = conn.prompt(&PromptRequest { session_id: first.clone(), prompt: text(t), meta: None }, &cancel).await.expect(t);
        stops.push(r.stop());
    }
    // 慢回合：看到「我想想……」就 session/cancel，照旧等它以 cancelled 结束
    let slow = tokio::spawn({
        let conn = conn.clone();
        let req = PromptRequest { session_id: first.clone(), prompt: text("慢慢想"), meta: None };
        let cancel = cancel.clone();
        async move { conn.prompt(&req, &cancel).await }
    });
    let sid = tokio::time::timeout(Duration::from_secs(10), slow_rx.recv()).await.expect("等「我想想」").unwrap();
    conn.cancel_turn(&sid).await.unwrap();
    stops.push(slow.await.unwrap().expect("慢回合").stop());

    let ledger_stats = conn.ext_request(ext::method::LEDGER_STATS, json!({}), &cancel).await.unwrap();

    let mut meta = Map::new();
    meta.insert(ext::meta::AFTER_SEQ.into(), json!(2));
    conn.load_session(&LoadSessionRequest { session_id: "sess_seed".into(), cwd: "/soul".into(), mcp_servers: vec![], meta: Some(meta) }, &cancel).await.unwrap();

    conn.close();
    tokio::time::timeout(Duration::from_secs(10), events).await.expect("等连接关闭").unwrap();
    let seen = Arc::try_unwrap(seen).ok().expect("事件任务已结束").into_inner().unwrap();
    Outcome { ext_methods, page1, next_cursor: p1.next_cursor, page2, first, stops, ledger_stats, seen }
}

fn check(o: &Outcome) {
    assert_eq!(o.ext_methods, [ext::method::LEDGER_STATS, ext::method::LEDGER_LIST, ext::method::ECHO_SEARCH, ext::method::POINTER_OPEN].map(String::from).to_vec());
    assert_eq!(o.page1, vec!["sess_seed", "sess_1"]);
    assert_eq!(o.next_cursor.as_deref(), Some("page:2"));
    assert_eq!(o.page2, vec!["sess_2"]);
    assert_eq!(o.first, "sess_1");
    assert_eq!(o.stops, vec![StopReason::EndTurn, StopReason::EndTurn, StopReason::EndTurn, StopReason::Cancelled]);
    assert_eq!(o.ledger_stats, json!({"rows": 3}));
    assert_eq!(o.seen.affects, 4, "每个回合开头一条情绪扩展通知");
    assert_eq!(o.seen.approved, vec!["call_2"]);
    assert_eq!(o.seen.elicitations, 1);
    assert_eq!(o.seen.closed, Some(None), "正常关闭，没有传输错误（回放时就是逐帧都对上了）");

    let t = &o.seen.transcripts["sess_1"];
    let msgs: Vec<(Role, &str)> = t.messages().map(|m| (m.role, m.text.as_str())).collect();
    assert_eq!(
        msgs,
        vec![
            (Role::Thought, "想一想"),
            (Role::Agent, "收到：你好"),
            (Role::Thought, "想一想"),
            (Role::Agent, "收到：用工具读一下"),
            (Role::Agent, "好的，小墨。"),
            (Role::Agent, "我想想……"),
        ]
    );
    let call = t.tool("call_2").expect("工具调用");
    assert_eq!((call.title.as_str(), &call.status), ("读账本", &ToolCallStatus::Completed));
    assert!(matches!(&call.content[..], [ToolCallContent::Content { content, .. }] if content.as_text() == Some("三条记录")));
    assert_eq!(call.raw_output, Some(json!({"rows": 3})));
    assert_eq!(t.usage.as_ref().map(|u| (u.used, u.size)), Some((200, 1000)));
    assert_eq!(t.plan.as_ref().map(|p| p.entries.len()), Some(1));

    assert_eq!(
        o.seen.replayed,
        vec![
            ("sess_seed".to_string(), "user_message_chunk".to_string(), "今天记了什么".to_string(), 3),
            ("sess_seed".to_string(), "agent_message_chunk".to_string(), "记了两条。".to_string(), 4),
        ],
        "只回放 afterSeq 之后的"
    );
}

#[tokio::test]
async fn replay_fixture() {
    let text = std::fs::read_to_string(fixture_path()).expect("读夹具");
    let link = ReplayLink::from_jsonl(&text).expect("夹具格式");
    let o = run_scenario(&link, None).await;
    check(&o);
}

#[tokio::test]
async fn replay_fixture_over_ws() {
    let text = std::fs::read_to_string(fixture_path()).expect("读夹具");
    let replay: Arc<dyn AcpLink> = Arc::new(ReplayLink::from_jsonl(&text).expect("夹具格式"));
    let srv = ws_server::start(replay, ServerOpts { token: Some(TOKEN.into()), ..Default::default() }).await;
    let link = WsLink::from_url(&srv.url(), None, Some(Zeroizing::new(TOKEN.into())), LOOPBACK).unwrap();
    let o = run_scenario(&link, None).await;
    check(&o);
    assert_eq!(srv.upgrades().len(), 1);
}

fn fake_agent() -> PathBuf {
    crate_dir().join("..").join("..").join("tools").join("acp-fake-agent.mjs")
}

/// 录像和夹具逐帧比对；`ACP_RECORD=1` 且 `may_record` 时改成写夹具。
fn compare_with_fixture(got: &[soul_llm::acp::RecordedFrame], may_record: bool) {
    if may_record && std::env::var("ACP_RECORD").as_deref() == Ok("1") {
        std::fs::create_dir_all(fixture_path().parent().unwrap()).unwrap();
        std::fs::write(fixture_path(), frames_to_jsonl(got)).unwrap();
        eprintln!("已写夹具：{} 帧", got.len());
        return;
    }
    let want = frames_from_jsonl(&std::fs::read_to_string(fixture_path()).expect("读夹具（第一次请用 ACP_RECORD=1 生成）")).unwrap();
    assert_eq!(got.len(), want.len(), "帧数不同：夹具过期了？用 ACP_RECORD=1 重录");
    for (i, (g, w)) in got.iter().zip(&want).enumerate() {
        assert_eq!(g, w, "第 {} 帧不同", i + 1);
    }
}

#[tokio::test]
#[ignore = "要本机有 node：cargo test -p soul-llm --test acp_e2e -- --ignored live_node_agent --exact"]
async fn live_node_agent() {
    let link = StdioLink::new("node", [fake_agent().to_string_lossy().into_owned()]);
    let mut rec = None;
    let o = run_scenario(&link, Some(&mut rec)).await;
    check(&o);
    compare_with_fixture(&rec.expect("录像").frames(), true);
}

/// 假 agent 按 requestId 去重（接口方案 §3.5）：同一个 requestId 不开第二轮。
/// 原回合跑完了，重复请求直接回原来的 stopReason；原回合还在跑，重复请求等它跑完、回同样的结果。
#[tokio::test]
#[ignore = "要本机有 node：cargo test -p soul-llm --test acp_e2e -- --ignored live_node_agent_dedupes_request_id --exact"]
async fn live_node_agent_dedupes_request_id() {
    let link = StdioLink::new("node", [fake_agent().to_string_lossy().into_owned()]);
    let cancel = CancellationToken::new();
    let opts = ClientOptions { request_timeout: Duration::from_secs(10), load_timeout: Duration::from_secs(10), prompt_timeout: Some(Duration::from_secs(10)), ..Default::default() };
    let (conn, mut ev) = AcpConnection::start(link.connect(&cancel).await.expect("拉起假 agent"), opts);
    // 记下：每轮开头的 affect（数回合）、agent 说的话、回放出来的用户消息和它带的 requestId
    let log = Arc::new(Mutex::new(Vec::<String>::new()));
    let l = log.clone();
    tokio::spawn(async move {
        while let Some(e) = ev.recv().await {
            let s = match e {
                AcpEvent::ExtNotification { method, .. } if method == ext::notify::AFFECT => "affect".to_string(),
                AcpEvent::Update(n) => match &n.update {
                    SessionUpdate::UserMessageChunk(c) => {
                        let rid = c.meta.as_ref().and_then(|m| m.get(ext::meta::REQUEST_ID)).and_then(Value::as_str).unwrap_or("-");
                        format!("user {} {rid}", c.content.as_text().unwrap_or(""))
                    }
                    SessionUpdate::AgentMessageChunk(c) => format!("say {}", c.content.as_text().unwrap_or("")),
                    _ => continue,
                },
                AcpEvent::Closed { .. } => break,
                _ => continue,
            };
            l.lock().unwrap().push(s);
        }
    });
    let count = |what: &str| log.lock().unwrap().iter().filter(|s| *s == what).count();

    conn.initialize(&InitializeRequest::agentsoul("0.0.0-test"), &cancel).await.unwrap();
    let sid = conn.new_session(&NewSessionRequest { cwd: "/soul".into(), mcp_servers: vec![], meta: None }, &cancel).await.unwrap().session_id;
    let ask = |t: &str, rid: &str| {
        let mut meta = Map::new();
        meta.insert(ext::meta::REQUEST_ID.into(), json!(rid));
        PromptRequest { session_id: sid.clone(), prompt: text(t), meta: Some(meta) }
    };

    // 1. 已经跑完：重复请求直接回原来的 stopReason，不开第二轮
    assert_eq!(conn.prompt(&ask("你好", "r-1"), &cancel).await.unwrap().stop(), StopReason::EndTurn);
    assert_eq!(conn.prompt(&ask("你好", "r-1"), &cancel).await.unwrap().stop(), StopReason::EndTurn);
    assert_eq!(count("affect"), 1, "只跑了一轮");

    // 2. 还在跑：重复请求等原回合跑完，回同样的结果
    let first = tokio::spawn({
        let (conn, req, cancel) = (conn.clone(), ask("慢慢想", "r-2"), cancel.clone());
        async move { conn.prompt(&req, &cancel).await }
    });
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while count("say 我想想……") == 0 {
        assert!(tokio::time::Instant::now() < deadline, "慢回合没开始：{:?}", log.lock().unwrap());
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let dup = tokio::spawn({
        let (conn, req, cancel) = (conn.clone(), ask("慢慢想", "r-2"), cancel.clone());
        async move { conn.prompt(&req, &cancel).await }
    });
    // 等重复请求发出去（一条连接上的帧按顺序到），再取消原回合
    while conn.pending_requests() < 2 {
        assert!(tokio::time::Instant::now() < deadline, "重复请求没发出去");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    conn.cancel_turn(&sid).await.unwrap();
    assert_eq!(first.await.unwrap().unwrap().stop(), StopReason::Cancelled);
    assert_eq!(dup.await.unwrap().expect("重复请求等到了原回合的结果").stop(), StopReason::Cancelled);
    // 跑完以后再来一次：直接回原来的结果
    assert_eq!(conn.prompt(&ask("慢慢想", "r-2"), &cancel).await.unwrap().stop(), StopReason::Cancelled);
    assert_eq!(count("affect"), 2, "三次 r-2 只跑了一轮");
    assert_eq!(count("say 我想想……"), 1);

    // 3. 历史里每个 requestId 只有一条用户消息，回放时带回
    conn.load_session(&LoadSessionRequest { session_id: sid.clone(), cwd: "/soul".into(), mcp_servers: vec![], meta: None }, &cancel).await.unwrap();
    let users: Vec<String> = log.lock().unwrap().iter().filter(|s| s.starts_with("user ")).cloned().collect();
    assert_eq!(users, vec!["user 你好 r-1", "user 慢慢想 r-2"]);
    conn.close();
}

/// WS 版假 agent 进程：丢掉时杀掉。
struct NodeWs(Child);

impl Drop for NodeWs {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// 拉起 `--ws 127.0.0.1:0`，读第一行拿到地址。
fn spawn_node_ws() -> (NodeWs, String) {
    let mut child = Command::new("node")
        .arg(fake_agent())
        .args(["--ws", "127.0.0.1:0", "--token", TOKEN])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("拉起 node");
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).expect("读 listening 行");
    let url = line.trim().strip_prefix("listening ").unwrap_or_else(|| panic!("第一行不对：{line}")).to_string();
    assert!(url.ends_with("/api/acp/ws"), "{url}");
    (NodeWs(child), url)
}

#[tokio::test]
#[ignore = "要本机有 node：cargo test -p soul-llm --test acp_e2e -- --ignored live_node_agent_ws --exact"]
async fn live_node_agent_ws() {
    let (_agent, url) = spawn_node_ws();
    let link = WsLink::from_url(&url, None, Some(Zeroizing::new(TOKEN.into())), LOOPBACK).unwrap();
    let mut rec = None;
    let o = run_scenario(&link, Some(&mut rec)).await;
    check(&o);
    compare_with_fixture(&rec.expect("录像").frames(), false);
}

#[tokio::test]
#[ignore = "要本机有 node：cargo test -p soul-llm --test acp_e2e -- --ignored live_node_agent_ws_reconnect --exact"]
async fn live_node_agent_ws_reconnect() {
    let (_agent, url) = spawn_node_ws();
    let link: Arc<dyn AcpLink> = Arc::new(WsLink::from_url(&url, None, Some(Zeroizing::new(TOKEN.into())), LOOPBACK).unwrap());
    let mut opts = RemoteOptions::new(InitializeRequest::agentsoul("0.0.0-test"));
    opts.backoff = Backoff { initial: Duration::from_millis(50), max: Duration::from_millis(200) };
    opts.client = ClientOptions { request_timeout: Duration::from_secs(10), load_timeout: Duration::from_secs(10), ..Default::default() };
    let cancel = CancellationToken::new();
    let (client, mut rx, info) = RemoteClient::connect(link, opts, &cancel).await.expect("连上 WS 版假 agent");
    let ext_cap = ext::capability(&info.agent_capabilities).expect("声明了扩展");
    assert_eq!(ext_cap.default_cwd.as_deref(), Some("/soul"));
    let sid = client.new_session(&NewSessionRequest { cwd: "/soul".into(), mcp_servers: vec![], meta: None }, &cancel).await.unwrap().session_id;

    // 事件：审批第一次来时先不答（等断线），第二次（新连接、新 id）选允许；其余记下来
    let log = Arc::new(Mutex::new(Vec::<String>::new()));
    let (perm_tx, mut perm_rx) = mpsc::channel(4);
    let l = log.clone();
    tokio::spawn(async move {
        while let Some(e) = rx.recv().await {
            let s = match e {
                RemoteEvent::Acp { generation, event: AcpEvent::Permission(p) } => {
                    let s = format!("permission {generation} {}", p.id());
                    let _ = perm_tx.send((generation, p)).await;
                    s
                }
                RemoteEvent::Acp { generation, event: AcpEvent::Update(n) } => match &n.update {
                    SessionUpdate::AgentMessageChunk(c) => {
                        let seq = c.meta.as_ref().and_then(|m| m.get(ext::meta::SEQ)).and_then(Value::as_i64);
                        format!("say {generation} {} {seq:?}", c.content.as_text().unwrap_or(""))
                    }
                    SessionUpdate::ToolCallUpdate(u) => format!("tool {generation} {:?}", u.status),
                    other => format!("update {generation} {}", other.kind()),
                },
                RemoteEvent::Connected { generation, .. } => format!("connected {generation}"),
                RemoteEvent::Disconnected { generation, reason } => format!("disconnected {generation} {}", reason.is_some()),
                RemoteEvent::Resumed { session_id } => format!("resumed {session_id}"),
                other => format!("{other:?}"),
            };
            l.lock().unwrap().push(s);
        }
    });
    let wait = |what: String| {
        let log = log.clone();
        async move {
            let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
            while !log.lock().unwrap().contains(&what) {
                assert!(tokio::time::Instant::now() < deadline, "没等到「{what}」：{:?}", log.lock().unwrap());
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }
    };

    // 1. 「断线」：agent 发完半句就掐断连接；这个 prompt 结果不明（Closed），回合在 agent 里照常跑完
    let r = client.connection().unwrap().prompt(&PromptRequest { session_id: sid.clone(), prompt: vec![ContentBlock::text("断线测试")], meta: None }, &cancel).await;
    assert!(matches!(r, Err(AcpError::Closed { .. })), "{r:?}");
    wait("resumed sess_1".into()).await;
    assert_eq!(client.generation(), Some(2));
    // load(afterSeq=0) 补回：用户一句、agent 完整的一句（带 seq）
    let mut meta = Map::new();
    meta.insert(ext::meta::AFTER_SEQ.into(), json!(0));
    client.load_session(&LoadSessionRequest { session_id: sid.clone(), cwd: "/soul".into(), mcp_servers: vec![], meta: Some(meta) }, &cancel).await.unwrap();
    wait("say 2 收到：断线测试 Some(2)".into()).await;

    // 2. 审批挂着时断线：新连接 resume 以后，审批换新 id 重发，答了以后工具在新连接上跑完
    let turn = tokio::spawn({
        let conn = client.wait_connected(Duration::from_secs(5)).await.unwrap();
        let (req, cancel) = (PromptRequest { session_id: sid.clone(), prompt: vec![ContentBlock::text("用工具读一下")], meta: None }, cancel.clone());
        async move { conn.prompt(&req, &cancel).await }
    });
    let (g1, first) = tokio::time::timeout(Duration::from_secs(10), perm_rx.recv()).await.unwrap().unwrap();
    assert_eq!(g1, 2);
    let first_id = first.id().clone();
    // 手机这边断开（审批还没答）：之后自动重连成第 3 代
    client.connection().unwrap().close();
    drop(first); // 连接已关，默认答复发不出去
    assert!(matches!(turn.await.unwrap(), Err(AcpError::Closed { .. })));
    let (g2, again) = tokio::time::timeout(Duration::from_secs(10), perm_rx.recv()).await.unwrap().unwrap();
    assert_eq!(g2, 3, "新连接上重发");
    assert_ne!(again.id(), &first_id, "重发换了新 id");
    assert!(again.select("allow"));
    wait("tool 3 Some(Completed)".into()).await;
    let l = log.lock().unwrap().clone();
    assert!(l.contains(&"disconnected 1 true".to_string()), "被对方掐断算异常断开：{l:?}");
    assert!(l.contains(&"disconnected 2 false".to_string()), "自己关的算正常关闭：{l:?}");
    client.shutdown();
}
