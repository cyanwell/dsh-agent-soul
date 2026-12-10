//! ACP 客户端端到端：同一套剧本跑两遍。
//!
//! - `replay_fixture`（常规测试）：按 `tests/fixtures/acp/fake-agent-basic.jsonl` 回放。客户端发出的每一帧都要和录像
//!   逐字段相等，CI 上不需要 node。
//! - `live_node_agent`（默认忽略，要本机有 node）：拉起 `tools/acp-fake-agent.mjs`，边跑边录像，再和夹具比对。
//!   夹具要更新时：`ACP_RECORD=1 cargo test -p soul-llm --test acp_e2e -- --ignored live_node_agent`。
//!
//! 剧本覆盖：握手和扩展能力、会话列表分页、新建、默认回合（思考 / 消息 / 计划 / 用量）、带工具和审批的回合、
//! 带提问的回合、中途 `session/cancel` 的回合、扩展请求、扩展通知、`session/load` 只回放 afterSeq 之后的历史、关闭。

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Map, Value, json};
use soul_llm::acp::content::{ToolCallContent, ToolCallStatus};
use soul_llm::acp::ext;
use soul_llm::acp::transport::{frames_from_jsonl, frames_to_jsonl, record};
use soul_llm::acp::types::{InitializeRequest, ListSessionsRequest, LoadSessionRequest, NewSessionRequest, PromptRequest, StopReason};
use soul_llm::acp::{AcpConnection, AcpEvent, AcpLink, ClientOptions, ContentBlock, ReplayLink, Role, SessionUpdate, StdioLink, Transcript};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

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
        stops.push(r.stop_reason);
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
    stops.push(slow.await.unwrap().expect("慢回合").stop_reason);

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
    assert_eq!(o.ext_methods, vec![ext::method::LEDGER_STATS.to_string()]);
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
#[ignore = "要本机有 node：cargo test -p soul-llm --test acp_e2e -- --ignored live_node_agent"]
async fn live_node_agent() {
    let agent = crate_dir().join("..").join("..").join("tools").join("acp-fake-agent.mjs");
    let link = StdioLink::new("node", [agent.to_string_lossy().into_owned()]);
    let mut rec = None;
    let o = run_scenario(&link, Some(&mut rec)).await;
    check(&o);
    let got = rec.expect("录像").frames();
    if std::env::var("ACP_RECORD").as_deref() == Ok("1") {
        std::fs::create_dir_all(fixture_path().parent().unwrap()).unwrap();
        std::fs::write(fixture_path(), frames_to_jsonl(&got)).unwrap();
        eprintln!("已写夹具：{} 帧", got.len());
        return;
    }
    let want = frames_from_jsonl(&std::fs::read_to_string(fixture_path()).expect("读夹具（第一次请用 ACP_RECORD=1 生成）")).unwrap();
    assert_eq!(got.len(), want.len(), "帧数不同：夹具过期了？用 ACP_RECORD=1 重录");
    for (i, (g, w)) in got.iter().zip(&want).enumerate() {
        assert_eq!(g, w, "第 {} 帧不同", i + 1);
    }
}
