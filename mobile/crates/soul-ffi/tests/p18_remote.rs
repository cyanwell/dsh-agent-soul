//! FFI 18 远程灵魂（ACP）的合同测试。契约见 `UI-CONTRACT.md` §1.18。
//!
//! 对面是进程内的假 agent（[`fake`]，行为照 `tools/acp-fake-agent.mjs` 的子集），经 `MemoryLink` 连上，
//! 所以 CI 上不需要 node。WebSocket 传输接上以后，另有 WS 端到端测试。
//! 不连 7310 / 7311 / 8898，不启动电脑端；凭证是带 FAKE/test 字样的假值。

mod common;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::*;
use soul_ffi::remote::testing;
use soul_ffi::*;
use soul_llm::acp::transport::{AcpLink, MemoryLink};

/// 进程内的假 ACP agent。会话表放在 `Arc<Mutex<_>>` 里，跨连接共享（测断线后补拉）。
mod fake {
    use std::sync::{Arc, Mutex};

    use serde_json::{Value, json};
    use soul_llm::acp::transport::AcpStream;

    pub struct Hist {
        pub seq: u64,
        pub user: bool,
        pub mid: String,
        pub text: String,
        pub rid: Option<String>,
    }

    pub struct Sess {
        pub id: String,
        pub cwd: String,
        pub title: Option<String>,
        pub hist: Vec<Hist>,
        pub turns: u32,
        pub model: String,
        pub effort: String,
    }

    #[derive(Default)]
    pub struct Data {
        pub sessions: Vec<Sess>,
        pub created: u32,
        pub requests: u32,
        /// 收到过的 `session/cancel` 次数。
        pub cancels: u32,
        /// 收到过的审批答复（optionId 或 cancelled）。
        pub answers: Vec<String>,
        /// 模拟电脑端 messageId 规则不一致（卡点 B-01）：回合存进历史时换成按帧号的 id，回放和实时对不上。
        pub replay_ids_differ: bool,
        /// 收到过的 `session/load` 次数。
        pub loads: u32,
    }

    impl Data {
        pub fn seeded() -> Arc<Mutex<Data>> {
            let mut d = Data::default();
            let hist = [(true, "m_seed_u1", "你好"), (false, "m_seed_a1", "你好，我在。"), (true, "m_seed_u2", "今天记了什么"), (false, "m_seed_a2", "记了两条。")]
                .iter()
                .enumerate()
                .map(|(i, (u, m, t))| Hist { seq: i as u64 + 1, user: *u, mid: m.to_string(), text: t.to_string(), rid: None })
                .collect();
            d.sessions.push(Sess { id: "sess_seed".into(), cwd: "/soul".into(), title: Some("种子会话".into()), hist, turns: 0, model: "m1".into(), effort: "low".into() });
            Arc::new(Mutex::new(d))
        }
    }

    fn config(s: &Sess) -> Value {
        json!([
            {"id": "model", "name": "模型", "category": "model", "type": "select", "currentValue": s.model,
             "options": [{"value": "m1", "name": "模型一"}, {"value": "m2", "name": "模型二"}]},
            {"id": "effort", "name": "思考", "category": "thought_level", "type": "select", "currentValue": s.effort,
             "options": [{"value": "low", "name": "低"}, {"value": "high", "name": "高"}]}
        ])
    }

    enum Wait {
        Permission { req: String, tool: String },
        Elicit { req: String },
        Slow,
    }

    struct Turn {
        prompt_id: Value,
        sid: String,
        n: u32,
        said: Vec<String>,
        wait: Wait,
    }

    struct Agent {
        s: AcpStream,
        data: Arc<Mutex<Data>>,
        turn: Option<Turn>,
    }

    impl Agent {
        async fn send(&self, v: Value) {
            let _ = self.s.tx.send(v.to_string()).await;
        }
        async fn result(&self, id: &Value, r: Value) {
            self.send(json!({"jsonrpc": "2.0", "id": id, "result": r})).await;
        }
        async fn error(&self, id: &Value, code: i64, msg: &str) {
            self.send(json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": msg}})).await;
        }
        async fn update(&self, sid: &str, u: Value) {
            self.send(json!({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": sid, "update": u}})).await;
        }
        async fn say(&mut self, text: &str) {
            let (sid, mid) = {
                let t = self.turn.as_mut().unwrap();
                t.said.push(text.to_string());
                (t.sid.clone(), format!("m_{}_{}_a", t.sid, t.n))
            };
            self.update(&sid, json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}, "messageId": mid})).await;
        }
        async fn request(&self, method: &str, params: Value) -> String {
            let id = {
                let mut d = self.data.lock().unwrap();
                d.requests += 1;
                format!("agent-{}", d.requests)
            };
            self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})).await;
            id
        }
        async fn finish(&mut self, stop: &str) {
            let Some(t) = self.turn.take() else { return };
            {
                let mut d = self.data.lock().unwrap();
                let differ = d.replay_ids_differ;
                let s = d.sessions.iter_mut().find(|s| s.id == t.sid).unwrap();
                let text = t.said.join("");
                if !text.is_empty() {
                    let seq = s.hist.len() as u64 + 1;
                    let mid = if differ { format!("m_{}_seq{seq}_a", t.sid) } else { format!("m_{}_{}_a", t.sid, t.n) };
                    s.hist.push(Hist { seq, user: false, mid, text, rid: None });
                }
            }
            self.result(&t.prompt_id, json!({"stopReason": stop})).await;
        }

        async fn on_request(&mut self, id: Value, method: &str, p: Value) {
            match method {
                "initialize" => {
                    self.result(&id, json!({
                        "protocolVersion": 1,
                        "agentCapabilities": {
                            "loadSession": true,
                            "promptCapabilities": {"image": false},
                            "sessionCapabilities": {"list": {}},
                            "_meta": {"dev.agentsoul/ext": {"version": 1, "methods": [], "notifications": ["_dev.agentsoul/affect"], "defaultCwd": "/soul"}}
                        },
                        "authMethods": [],
                        "agentInfo": {"name": "fake-rs", "title": "测试用假 agent", "version": "0.0.1"}
                    }))
                    .await
                }
                "session/list" => {
                    let items: Vec<Value> = self.data.lock().unwrap().sessions.iter().map(|s| json!({"sessionId": s.id, "cwd": s.cwd, "title": s.title, "updatedAt": "2026-12-10T00:00:00Z"})).collect();
                    self.result(&id, json!({"sessions": items})).await
                }
                "session/new" => {
                    let r = {
                        let mut d = self.data.lock().unwrap();
                        d.created += 1;
                        let s = Sess { id: format!("sess_{}", d.created), cwd: p["cwd"].as_str().unwrap_or("/").into(), title: None, hist: vec![], turns: 0, model: "m1".into(), effort: "low".into() };
                        let r = json!({"sessionId": s.id, "configOptions": config(&s)});
                        d.sessions.push(s);
                        r
                    };
                    self.result(&id, r).await
                }
                "session/set_config_option" => {
                    let r = {
                        let mut d = self.data.lock().unwrap();
                        let s = d.sessions.iter_mut().find(|s| s.id == p["sessionId"]).unwrap();
                        let v = p["value"].as_str().unwrap_or_default().to_string();
                        if p["configId"] == "model" { s.model = v } else { s.effort = v }
                        json!({"configOptions": config(s)})
                    };
                    self.result(&id, r).await
                }
                "session/load" => {
                    let after = p["_meta"]["dev.agentsoul/afterSeq"].as_u64();
                    let found = {
                        let mut d = self.data.lock().unwrap();
                        d.loads += 1;
                        d.sessions.iter().find(|s| s.id == p["sessionId"]).map(|s| {
                            let ups: Vec<Value> = s
                                .hist
                                .iter()
                                .filter(|h| after.is_none_or(|a| h.seq > a))
                                .map(|h| {
                                    let mut meta = json!({"dev.agentsoul/seq": h.seq});
                                    if let Some(r) = &h.rid {
                                        meta["dev.agentsoul/requestId"] = json!(r);
                                    }
                                    json!({"sessionUpdate": if h.user { "user_message_chunk" } else { "agent_message_chunk" },
                                           "content": {"type": "text", "text": h.text}, "messageId": h.mid, "_meta": meta})
                                })
                                .collect();
                            (s.id.clone(), ups, config(s))
                        })
                    };
                    match found {
                        Some((sid, ups, cfg)) => {
                            for u in ups {
                                self.update(&sid, u).await;
                            }
                            self.result(&id, json!({"configOptions": cfg})).await
                        }
                        None => self.error(&id, -32002, "Resource not found").await,
                    }
                }
                "session/prompt" => self.on_prompt(id, p).await,
                _ => self.error(&id, -32601, "Method not found").await,
            }
        }

        async fn on_prompt(&mut self, id: Value, p: Value) {
            let sid = p["sessionId"].as_str().unwrap_or_default().to_string();
            let text: String = p["prompt"].as_array().map(|a| a.iter().filter_map(|b| b["text"].as_str()).collect()).unwrap_or_default();
            let rid = p["_meta"]["dev.agentsoul/requestId"].as_str().map(str::to_string);
            let n = {
                let mut d = self.data.lock().unwrap();
                d.sessions.iter_mut().find(|s| s.id == sid).map(|s| {
                    s.turns += 1;
                    let seq = s.hist.len() as u64 + 1;
                    s.hist.push(Hist { seq, user: true, mid: format!("m_{sid}_{}_u", s.turns), text: text.clone(), rid });
                    s.turns
                })
            };
            let Some(n) = n else { return self.error(&id, -32002, "Resource not found").await };
            self.turn = Some(Turn { prompt_id: id, sid: sid.clone(), n, said: vec![], wait: Wait::Slow });
            self.send(json!({"jsonrpc": "2.0", "method": "_dev.agentsoul/affect", "params": {"sessionId": sid, "mood": "calm"}})).await;
            let think = json!({"sessionUpdate": "agent_thought_chunk", "content": {"type": "text", "text": "想一想"}, "messageId": format!("m_{sid}_{n}_t")});
            if text.contains('慢') {
                self.say("我想想……").await;
            } else if text.contains("工具") || text.contains("强拒") {
                self.update(&sid, think).await;
                self.say("收到：").await;
                let tool = format!("call_{n}");
                self.update(&sid, json!({"sessionUpdate": "tool_call", "toolCallId": tool, "title": "读账本", "kind": "read", "status": "pending"})).await;
                let options = if text.contains("强拒") {
                    json!([{"optionId": "allow", "name": "允许一次", "kind": "allow_once"}, {"optionId": "always", "name": "总是允许", "kind": "allow_always"},
                           {"optionId": "never", "name": "总是拒绝", "kind": "reject_always"}])
                } else {
                    json!([{"optionId": "allow", "name": "允许一次", "kind": "allow_once"}, {"optionId": "reject", "name": "拒绝", "kind": "reject_once"}])
                };
                let req = self
                    .request("session/request_permission", json!({"sessionId": sid, "toolCall": {"toolCallId": tool, "title": "读账本", "kind": "read", "status": "pending"},
                        "options": options, "_meta": {"dev.agentsoul/level": "L2"}}))
                    .await;
                self.turn.as_mut().unwrap().wait = Wait::Permission { req, tool };
            } else if text.contains("问我") {
                let req = self
                    .request("elicitation/create", json!({"sessionId": sid, "mode": "form", "message": "想叫你什么？",
                        "requestedSchema": {"type": "object", "properties": {"name": {"type": "string", "title": "称呼"}}, "required": ["name"]}}))
                    .await;
                self.turn.as_mut().unwrap().wait = Wait::Elicit { req };
            } else {
                self.update(&sid, think).await;
                self.say("收到：").await;
                self.say(&text).await;
                self.update(&sid, json!({"sessionUpdate": "plan", "entries": [{"content": "回答", "priority": "high", "status": "completed"}]})).await;
                self.update(&sid, json!({"sessionUpdate": "usage_update", "used": 100 * n, "size": 1000})).await;
                self.finish("end_turn").await;
            }
        }

        async fn on_response(&mut self, id: &Value, v: &Value) {
            let Some(t) = self.turn.as_ref() else { return };
            let sid = t.sid.clone();
            match &t.wait {
                Wait::Permission { req, tool } if id == req => {
                    let tool = tool.clone();
                    let outcome = &v["result"]["outcome"];
                    let choice = if outcome["outcome"] == "selected" { outcome["optionId"].as_str().unwrap_or("?").to_string() } else { "cancelled".into() };
                    self.data.lock().unwrap().answers.push(choice.clone());
                    match choice.as_str() {
                        "allow" => {
                            self.update(&sid, json!({"sessionUpdate": "tool_call_update", "toolCallId": tool, "status": "completed",
                                "content": [{"type": "content", "content": {"type": "text", "text": "三条记录"}}]})).await;
                            self.say("读完了。").await;
                            self.finish("end_turn").await
                        }
                        "reject" => {
                            self.update(&sid, json!({"sessionUpdate": "tool_call_update", "toolCallId": tool, "status": "failed"})).await;
                            self.say("好的，不读了。").await;
                            self.finish("end_turn").await
                        }
                        _ => {
                            self.update(&sid, json!({"sessionUpdate": "tool_call_update", "toolCallId": tool, "status": "failed"})).await;
                            self.finish("cancelled").await
                        }
                    }
                }
                Wait::Elicit { req } if id == req => {
                    let r = &v["result"];
                    match (r["action"].as_str(), r["content"]["name"].as_str()) {
                        (Some("accept"), Some(name)) => self.say(&format!("好的，{name}。")).await,
                        _ => self.say("那就不问了。").await,
                    }
                    self.finish("end_turn").await
                }
                _ => {}
            }
        }

        async fn on_cancel(&mut self, p: &Value) {
            self.data.lock().unwrap().cancels += 1;
            if self.turn.as_ref().is_some_and(|t| t.sid == p["sessionId"].as_str().unwrap_or_default()) {
                if let Some(Turn { wait: Wait::Permission { tool, .. }, sid, .. }) = self.turn.as_ref() {
                    let (tool, sid) = (tool.clone(), sid.clone());
                    self.update(&sid, json!({"sessionUpdate": "tool_call_update", "toolCallId": tool, "status": "failed"})).await;
                }
                self.finish("cancelled").await;
            }
        }
    }

    /// 在一条连好的流上跑假 agent，直到对端关闭。
    pub async fn serve(s: AcpStream, data: Arc<Mutex<Data>>) {
        let mut a = Agent { s, data, turn: None };
        while let Some(line) = a.s.rx.recv().await {
            let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
            match (v.get("method").and_then(Value::as_str), v.get("id")) {
                (Some(m), Some(id)) => {
                    let m = m.to_string();
                    a.on_request(id.clone(), &m, v["params"].clone()).await
                }
                (Some("session/cancel"), None) => a.on_cancel(&v["params"]).await,
                (Some(_), None) => {}
                (None, Some(id)) => a.on_response(&id.clone(), &v).await,
                (None, None) => {}
            }
        }
    }
}

// —— 界面那一侧：拉取队列，按 key upsert ——

struct Ui {
    q: Arc<RemoteEventQueue>,
    /// 收到的全部事件（不含合并掉的中间态）。
    log: Vec<RemoteEvent>,
    /// 已经收到、还没被 `until` 消费掉的事件。
    pending: std::collections::VecDeque<RemoteEvent>,
    /// 会话 → (key 的出现顺序, key → 项)。
    timelines: HashMap<String, (Vec<String>, HashMap<String, RemoteItem>)>,
}

impl Ui {
    fn new() -> Self {
        Self { q: RemoteEventQueue::new(), log: Vec::new(), pending: Default::default(), timelines: HashMap::new() }
    }

    /// 取一批：更新时间线模型、记日志、放进待消费。返回取到几条。
    fn fetch(&mut self, rt: &tokio::runtime::Runtime, wait_ms: u64) -> usize {
        let batch = rt.block_on(self.q.next_batch(256, wait_ms));
        let n = batch.len();
        for e in batch {
            self.apply(&e);
            self.log.push(e.clone());
            self.pending.push_back(e);
        }
        n
    }

    fn observer(&self) -> Arc<dyn RemoteObserver> {
        self.q.clone().observer()
    }

    fn apply(&mut self, e: &RemoteEvent) {
        match e {
            RemoteEvent::Reset { session_id } => {
                self.timelines.remove(session_id);
            }
            RemoteEvent::Item { session_id, item, .. } => {
                let (order, map) = self.timelines.entry(session_id.clone()).or_default();
                if !map.contains_key(&item.key) {
                    order.push(item.key.clone());
                }
                map.insert(item.key.clone(), item.clone());
            }
            _ => {}
        }
    }

    /// 按顺序消费事件，直到 `pred` 命中，返回命中的那一条（之前没命中的都消费掉）。最多等 10 秒。
    fn until(&mut self, rt: &tokio::runtime::Runtime, what: &str, pred: impl Fn(&RemoteEvent) -> bool) -> RemoteEvent {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            while let Some(e) = self.pending.pop_front() {
                if pred(&e) {
                    return e;
                }
            }
            self.fetch(rt, 200);
            assert!(Instant::now() < deadline, "等「{what}」超时；收到过：{:#?}", self.log);
        }
    }

    /// 把队列里现有的都拉完（再等一小会儿确认没有新的）。
    fn settle(&mut self, rt: &tokio::runtime::Runtime) {
        while self.fetch(rt, 150) > 0 {}
    }

    fn texts(&self, sid: &str) -> Vec<(RemoteItemKind, String)> {
        match self.timelines.get(sid) {
            Some((order, map)) => order.iter().map(|k| (map[k].kind, map[k].text.clone())).collect(),
            None => Vec::new(),
        }
    }
}

fn link(data: Arc<Mutex<fake::Data>>) -> Arc<dyn AcpLink> {
    Arc::new(MemoryLink::new(move |s| {
        tokio::spawn(fake::serve(s, data.clone()));
    }))
}

fn rt() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap()
}

fn input(text: &str) -> UserInput {
    UserInput { text: text.into(), images: vec![], max_steps: None }
}

fn code_of<T: std::fmt::Debug>(r: Result<T, SoulError>) -> String {
    match r {
        Err(SoulError::Gate { code, .. } | SoulError::Busy { code, .. } | SoulError::NotConfigured { code, .. } | SoulError::Invalid { code, .. }) => code,
        other => format!("{other:?}"),
    }
}

fn turn_end(e: RemoteEvent) -> RemoteTurnEnd {
    match e {
        RemoteEvent::TurnEnded { end } => end,
        other => panic!("不是 TurnEnded：{other:?}"),
    }
}

fn is_turn_end(e: &RemoteEvent) -> bool {
    matches!(e, RemoteEvent::TurnEnded { .. })
}

/// 连接、列会话、载入（整份、增量）、发回合、收流式、用量和计划；本机先插的用户消息和回放出来的不重复。
#[test]
fn connect_list_load_prompt_and_incremental_reload() {
    let rt = rt();
    let dir = tempfile::tempdir().unwrap();
    let (engine, _e) = open(dir.path(), true);
    // 这条测实时回合本身（onTurnEnded 排在这一轮所有更新之后）：关掉定时同步，免得收尾后的补拉混进来；定时同步另有测试
    testing::set_sync(&engine, 0, false);
    assert_eq!(engine.info().ffi_api_version, 20);
    let st = engine.remote_status();
    assert_eq!((st.state, st.url.as_deref()), (RemoteState::Disconnected, None));
    // 没连上：方法报 ACP_CLOSED，不会落回本机
    assert_eq!(code_of(rt.block_on(engine.remote_sessions(None))), "ACP_CLOSED");
    assert_eq!(code_of(rt.block_on(engine.remote_prompt("sess_seed".into(), input("你好"), "r0".into()))), "ACP_CLOSED");

    let data = fake::Data::seeded();
    let mut ui = Ui::new();
    let info = rt.block_on(testing::connect_with_link(&engine, link(data.clone()), "ws://192.168.1.20:47000/api/acp/ws", ui.observer())).unwrap();
    assert_eq!((info.agent_name.as_str(), info.agent_title.as_deref(), info.protocol_version), ("fake-rs", Some("测试用假 agent"), 1));
    assert!(info.load_session && info.list_sessions && !info.resume && !info.images);
    assert_eq!(info.ext.as_ref().map(|e| e.version), Some(1));
    ui.until(&rt, "连上", |e| matches!(e, RemoteEvent::Connection { status } if status.state == RemoteState::Connected));
    let st = engine.remote_status();
    assert_eq!((st.state, st.protection, st.plaintext, st.agent_name.as_deref()), (RemoteState::Connected, Some(RemoteProtection::Plaintext), true, Some("fake-rs")));
    assert!(st.last_ok_at.is_some() && st.error_code.is_none());

    let page = rt.block_on(engine.remote_sessions(None)).unwrap();
    assert_eq!(page.items.len(), 1);
    assert_eq!((page.items[0].session_id.as_str(), page.items[0].cwd.as_str(), page.items[0].title.as_deref()), ("sess_seed", "/soul", Some("种子会话")));

    // 整份载入：先 onReset，回放全部到齐才返回
    let r = rt.block_on(engine.remote_load("sess_seed".into(), None)).unwrap();
    assert_eq!(r, RemoteLoadResult { reset: true, items: 4 });
    ui.settle(&rt);
    assert!(ui.log.iter().any(|e| matches!(e, RemoteEvent::Reset { session_id } if session_id == "sess_seed")));
    assert_eq!(ui.texts("sess_seed").iter().map(|(_, t)| t.as_str()).collect::<Vec<_>>(), ["你好", "你好，我在。", "今天记了什么", "记了两条。"]);
    assert_eq!(testing::max_seq(&engine, "sess_seed"), Some(4));
    assert_eq!(engine.remote_status().current_session_id.as_deref(), Some("sess_seed"));
    assert!(engine.remote_config("sess_seed".into()).is_some(), "载入的结果带了配置项");

    // 发一轮：用户消息先插，流式拼好，计划、用量、扩展通知，最后 onTurnEnded
    rt.block_on(engine.remote_prompt("sess_seed".into(), input("早上好"), "req-1".into())).unwrap();
    let end = turn_end(ui.until(&rt, "回合收尾", is_turn_end));
    assert_eq!((end.session_id.as_str(), end.request_id.as_str(), end.stop_reason.as_deref(), end.unconfirmed, end.error), ("sess_seed", "req-1", Some("end_turn"), false, None));
    assert!(ui.log.iter().any(|e| matches!(e, RemoteEvent::Usage { usage, .. } if usage.used == 100 && usage.size == 1000)));
    assert!(ui.log.iter().any(|e| matches!(e, RemoteEvent::Plan { entries, .. } if entries.len() == 1 && entries[0].status == "completed")));
    assert!(ui.log.iter().any(|e| matches!(e, RemoteEvent::Ext { method, params_json } if method == "_dev.agentsoul/affect" && params_json.contains("calm"))));
    let after_live = ui.texts("sess_seed");
    assert_eq!(after_live.len(), 7);
    assert_eq!(after_live[4], (RemoteItemKind::User, "早上好".to_string()));
    assert_eq!(after_live[5], (RemoteItemKind::Thought, "想一想".to_string()));
    assert_eq!(after_live[6], (RemoteItemKind::Agent, "收到：早上好".to_string()));
    // onTurnEnded 排在这一轮所有更新之后
    let pos_end = ui.log.iter().position(is_turn_end).unwrap();
    let pos_last_item = ui.log.iter().rposition(|e| matches!(e, RemoteEvent::Item { .. })).unwrap();
    assert!(pos_last_item < pos_end, "onTurnEnded 要在最后一个 onItem 之后");

    // 增量补拉：afterSeq = 4，电脑端回放这一轮的用户消息（带 requestId）和回答：key 不换、文字不重复、不 reset
    let r = rt.block_on(engine.remote_load("sess_seed".into(), Some(4))).unwrap();
    assert_eq!(r, RemoteLoadResult { reset: false, items: 2 });
    ui.settle(&rt);
    assert_eq!(ui.texts("sess_seed"), after_live, "增量回放不产生重复项，文字也不重复");
    assert_eq!(testing::max_seq(&engine, "sess_seed"), Some(6));

    // 不存在的会话
    assert!(matches!(rt.block_on(engine.remote_load("sess_nope".into(), None)), Err(SoulError::NotFound { .. }) | Err(SoulError::Invalid { .. })));

    // 断开：状态变 Disconnected，之后报 ACP_CLOSED；记下的地址还在
    engine.remote_disconnect();
    ui.until(&rt, "断开", |e| matches!(e, RemoteEvent::Connection { status } if status.state == RemoteState::Disconnected));
    let st = engine.remote_status();
    assert_eq!((st.state, st.error_code.as_deref()), (RemoteState::Disconnected, None), "主动断开不算错误");
    assert_eq!(code_of(rt.block_on(engine.remote_sessions(None))), "ACP_CLOSED");
    assert!(engine.remote_status().url.is_some(), "断开不忘地址");
    engine.remote_disconnect(); // 幂等
    engine.remote_forget();
    assert_eq!(engine.remote_status().url, None);
}

/// 新会话、配置项（模型、思考档位）、表单提问。
#[test]
fn new_session_config_and_elicitation() {
    let rt = rt();
    let dir = tempfile::tempdir().unwrap();
    let (engine, _e) = open(dir.path(), true);
    let data = fake::Data::seeded();
    let mut ui = Ui::new();
    rt.block_on(testing::connect_with_link(&engine, link(data.clone()), "wss://soul.example.invalid/api/acp/ws", ui.observer())).unwrap();
    assert_eq!(engine.remote_status().protection, Some(RemoteProtection::PublicCa));

    // cwd 不填用电脑端给的 defaultCwd
    let s = rt.block_on(engine.remote_new_session(None)).unwrap();
    assert_eq!((s.session_id.as_str(), s.cwd.as_str()), ("sess_1", "/soul"));
    assert_eq!(engine.remote_status().current_session_id.as_deref(), Some("sess_1"));
    let cfg = engine.remote_config("sess_1".into()).unwrap();
    assert_eq!((cfg.model_option_id.as_deref(), cfg.thought_level_option_id.as_deref()), (Some("model"), Some("effort")));
    let effort = cfg.options.iter().find(|o| o.id == "effort").unwrap();
    assert_eq!((effort.kind.as_str(), effort.current.as_str(), effort.choices.len()), ("select", "low", 2));
    ui.until(&rt, "onConfig", |e| matches!(e, RemoteEvent::Config { session_id, .. } if session_id == "sess_1"));

    let cfg = rt.block_on(engine.remote_set_config("sess_1".into(), "effort".into(), "high".into())).unwrap();
    assert_eq!(cfg.options.iter().find(|o| o.id == "effort").unwrap().current, "high");
    assert_eq!(data.lock().unwrap().sessions[1].effort, "high");
    // 绝不发列表外的值
    assert_eq!(code_of(rt.block_on(engine.remote_set_config("sess_1".into(), "effort".into(), "max".into()))), "ACP_INVALID");
    assert_eq!(code_of(rt.block_on(engine.remote_set_config("sess_1".into(), "nope".into(), "x".into()))), "ACP_INVALID");
    assert_eq!(data.lock().unwrap().sessions[1].effort, "high");

    // 表单提问：不合规报 REMOTE_FORM_INVALID、什么都不发；合规的送出去
    rt.block_on(engine.remote_prompt("sess_1".into(), input("问我一下"), "req-ask".into())).unwrap();
    let card = match ui.until(&rt, "提问卡", |e| matches!(e, RemoteEvent::Elicitation { .. })) {
        RemoteEvent::Elicitation { session_id, request } => {
            assert_eq!(session_id.as_deref(), Some("sess_1"));
            request
        }
        _ => unreachable!(),
    };
    assert_eq!((card.mode.as_str(), card.message.as_str()), ("form", "想叫你什么？"));
    assert!(card.schema_json.as_deref().unwrap().contains("\"required\""));
    assert_eq!(code_of(engine.remote_answer_elicitation(card.request_key.clone(), ElicitationAction::Accept, Some("{\"age\": 3}".into()))), "REMOTE_FORM_INVALID");
    assert_eq!(code_of(engine.remote_answer_elicitation(card.request_key.clone(), ElicitationAction::Accept, None)), "REMOTE_FORM_INVALID");
    assert!(engine.remote_answer_elicitation(card.request_key.clone(), ElicitationAction::Accept, Some("{\"name\": \"旅人\"}".into())).unwrap());
    assert!(!engine.remote_answer_elicitation(card.request_key.clone(), ElicitationAction::Decline, None).unwrap(), "答过了");
    let end = turn_end(ui.until(&rt, "回合收尾", is_turn_end));
    assert_eq!(end.stop_reason.as_deref(), Some("end_turn"));
    assert_eq!(ui.texts("sess_1").last().unwrap().1, "好的，旅人。");
}

/// 审批：允许一次、拒绝一次；对方没给「拒绝一次」时拒绝 = 停下这一轮；「总是允许 / 总是拒绝」从不发送。
#[test]
fn permissions_only_once_options() {
    let rt = rt();
    let dir = tempfile::tempdir().unwrap();
    let (engine, _e) = open(dir.path(), true);
    let data = fake::Data::seeded();
    let mut ui = Ui::new();
    rt.block_on(testing::connect_with_link(&engine, link(data.clone()), "ws://10.0.0.2:47000/api/acp/ws", ui.observer())).unwrap();
    let sid = rt.block_on(engine.remote_new_session(None)).unwrap().session_id;
    let card = |ui: &mut Ui| match ui.until(&rt, "审批卡", |e| matches!(e, RemoteEvent::Permission { .. })) {
        RemoteEvent::Permission { request, .. } => request,
        _ => unreachable!(),
    };

    // 允许一次
    rt.block_on(engine.remote_prompt(sid.clone(), input("用工具读一下"), "req-a".into())).unwrap();
    let c = card(&mut ui);
    assert_eq!((c.title.as_str(), c.tool_kind.as_deref(), c.tool_key.as_deref(), c.level.as_deref(), c.can_allow, c.can_reject), ("读账本", Some("read"), Some("t:call_1"), Some("L2"), true, true));
    // 回合在跑：同一个会话再发报 Busy
    assert_eq!(code_of(rt.block_on(engine.remote_prompt(sid.clone(), input("再来"), "req-b".into()))), "TURN_ACTIVE");
    assert!(engine.remote_answer_permission(c.request_key.clone(), true));
    assert!(!engine.remote_answer_permission(c.request_key.clone(), true), "答过了");
    assert_eq!(turn_end(ui.until(&rt, "收尾", is_turn_end)).stop_reason.as_deref(), Some("end_turn"));
    let tool = ui.timelines[&sid].1["t:call_1"].clone();
    assert_eq!((tool.kind, tool.tool_status.as_deref(), tool.text.as_str()), (RemoteItemKind::Tool, Some("completed"), "三条记录"));

    // 拒绝一次
    rt.block_on(engine.remote_prompt(sid.clone(), input("工具"), "req-c".into())).unwrap();
    let c = card(&mut ui);
    assert!(engine.remote_answer_permission(c.request_key.clone(), false));
    assert_eq!(turn_end(ui.until(&rt, "收尾", is_turn_end)).stop_reason.as_deref(), Some("end_turn"));
    assert!(ui.texts(&sid).contains(&(RemoteItemKind::Agent, "收到：好的，不读了。".to_string())), "{:?}", ui.texts(&sid));

    // 对方只给了「允许一次 / 总是允许 / 总是拒绝」：拒绝走取消这一轮
    rt.block_on(engine.remote_prompt(sid.clone(), input("强拒"), "req-d".into())).unwrap();
    let c = card(&mut ui);
    assert!(c.can_allow && !c.can_reject);
    assert!(engine.remote_answer_permission(c.request_key.clone(), false));
    let end = turn_end(ui.until(&rt, "收尾", is_turn_end));
    assert_eq!(end.stop_reason.as_deref(), Some("cancelled"));
    assert!(ui.log.iter().any(|e| matches!(e, RemoteEvent::Withdrawn { request_key, .. } if *request_key == c.request_key)));
    let d = data.lock().unwrap();
    // 第三次：先到的 session/cancel 已经让假 agent 收了这一轮，之后补的 cancelled 答复它不再记
    assert_eq!(d.answers, ["allow", "reject"], "从不发「总是允许 / 总是拒绝」");
    assert_eq!(d.cancels, 1, "拒绝时先发了 session/cancel");
}

/// 取消慢回合；回合中途断线：卡片只在本地收起，回合标「结果不明」，状态带 ACP_CLOSED。
#[test]
fn cancel_and_unexpected_disconnect() {
    let rt = rt();
    let dir = tempfile::tempdir().unwrap();
    let (engine, _e) = open(dir.path(), true);
    testing::set_timing(&engine, 30_000, 50);
    let data = fake::Data::seeded();
    let mut ui = Ui::new();
    rt.block_on(testing::connect_with_link(&engine, link(data.clone()), "ws://192.168.0.9:47000/api/acp/ws", ui.observer())).unwrap();
    let sid = rt.block_on(engine.remote_new_session(None)).unwrap().session_id;

    rt.block_on(engine.remote_prompt(sid.clone(), input("慢慢想"), "req-slow".into())).unwrap();
    ui.until(&rt, "我想想", |e| matches!(e, RemoteEvent::Item { item, .. } if item.text == "我想想……"));
    rt.block_on(engine.remote_cancel(sid.clone())).unwrap();
    let end = turn_end(ui.until(&rt, "取消后收尾", is_turn_end));
    assert_eq!((end.stop_reason.as_deref(), end.unconfirmed), (Some("cancelled"), false));

    // 挂着审批时断线
    rt.block_on(engine.remote_prompt(sid.clone(), input("工具"), "req-t".into())).unwrap();
    let key = match ui.until(&rt, "审批卡", |e| matches!(e, RemoteEvent::Permission { .. })) {
        RemoteEvent::Permission { request, .. } => request.request_key,
        _ => unreachable!(),
    };
    testing::drop_connection(&engine);
    // 断线：卡片本地收起，回合「结果不明」，状态 Reconnecting（带 ACP_CLOSED）；RemoteClient 退避后重连上，引擎恢复当前会话
    ui.until(&rt, "重连上", |e| matches!(e, RemoteEvent::Connection { status } if status.state == RemoteState::Connected));
    ui.until(&rt, "恢复当前会话", |e| matches!(e, RemoteEvent::Reset { session_id } if *session_id == sid));
    ui.settle(&rt);
    assert!(ui.log.iter().any(|e| matches!(e, RemoteEvent::Withdrawn { request_key, .. } if *request_key == key)), "卡片收起");
    assert!(
        ui.log.iter().any(|e| matches!(e, RemoteEvent::Connection { status } if status.state == RemoteState::Reconnecting && status.error_code.as_deref() == Some("ACP_CLOSED"))),
        "断线后进入 Reconnecting"
    );
    assert!(ui.log.iter().any(|e| matches!(e, RemoteEvent::Connection { status } if status.retry_in_ms == Some(50))), "带上这次重试要等多久");
    let end = ui.log.iter().rev().find_map(|e| match e {
        RemoteEvent::TurnEnded { end } if end.request_id == "req-t" => Some(end.clone()),
        _ => None,
    });
    let end = end.expect("断线的回合要收尾");
    assert!(end.unconfirmed && end.stop_reason.is_none(), "{end:?}");
    assert_eq!(end.error.as_ref().map(|e| e.code.as_str()), Some("ACP_CLOSED"));
    assert!(!engine.remote_answer_permission(key, true), "断线后答不出去");
    assert!(!data.lock().unwrap().answers.iter().any(|a| a == "cancelled"), "断线时不替用户答 cancelled");
    // 没见过 seq（都是实时到达的）：先清空，整份重放电脑端的历史
    assert_eq!(ui.texts(&sid).iter().map(|(_, t)| t.as_str()).collect::<Vec<_>>(), ["慢慢想", "我想想……", "工具"]);
    let st = engine.remote_status();
    assert_eq!((st.state, st.error_code, st.current_session_id.as_deref()), (RemoteState::Connected, None, Some(sid.as_str())));
    assert!(rt.block_on(engine.remote_new_session(None)).is_ok(), "重连以后照常用");
}

/// 一个第一次连得上、之后一律回 401 的传输：重连放弃，状态停在 Disconnected（LINK_UNPAIRED）。
struct RevokedAfterFirst {
    inner: MemoryLink,
    used: std::sync::atomic::AtomicBool,
}

impl AcpLink for RevokedAfterFirst {
    fn kind(&self) -> &'static str {
        "memory"
    }
    fn connect<'a>(&'a self, cancel: &'a tokio_util::sync::CancellationToken) -> soul_llm::link::BoxFuture<'a, Result<soul_llm::acp::AcpStream, soul_llm::acp::TransportError>> {
        if self.used.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return Box::pin(async { Err(soul_llm::acp::TransportError::Http { status: 401, code: Some("PAIRING_REQUIRED".into()) }) });
        }
        self.inner.connect(cancel)
    }
}

#[test]
fn revoked_device_gives_up_reconnecting() {
    let rt = rt();
    let dir = tempfile::tempdir().unwrap();
    let (engine, _e) = open(dir.path(), true);
    testing::set_timing(&engine, 30_000, 30);
    let data = fake::Data::seeded();
    let link: Arc<dyn AcpLink> = Arc::new(RevokedAfterFirst {
        inner: MemoryLink::new(move |s| {
            tokio::spawn(fake::serve(s, data.clone()));
        }),
        used: Default::default(),
    });
    let mut ui = Ui::new();
    rt.block_on(testing::connect_with_link(&engine, link, "ws://192.168.1.20:47000/api/acp/ws", ui.observer())).unwrap();
    testing::drop_connection(&engine);
    let st = match ui.until(&rt, "放弃重连", |e| matches!(e, RemoteEvent::Connection { status } if status.state == RemoteState::Disconnected)) {
        RemoteEvent::Connection { status } => status,
        _ => unreachable!(),
    };
    assert_eq!(st.error_code.as_deref(), Some("LINK_UNPAIRED"));
    assert_eq!(code_of(rt.block_on(engine.remote_sessions(None))), "ACP_CLOSED");
}

/// 切后台一阵子断开（Paused），回前台重连并按 afterSeq 增量恢复当前会话：不 reset、不重复。
#[test]
fn background_pause_and_foreground_resume() {
    let rt = rt();
    let dir = tempfile::tempdir().unwrap();
    let (engine, _e) = open(dir.path(), true);
    testing::set_timing(&engine, 100, 30);
    engine.set_app_visible(true);
    let data = fake::Data::seeded();
    let mut ui = Ui::new();
    rt.block_on(testing::connect_with_link(&engine, link(data.clone()), "ws://192.168.1.20:47000/api/acp/ws", ui.observer())).unwrap();
    rt.block_on(engine.remote_load("sess_seed".into(), None)).unwrap();
    ui.settle(&rt);
    let before = ui.texts("sess_seed");

    // 回后台又马上回来：不断开
    engine.set_app_visible(false);
    engine.set_app_visible(true);
    std::thread::sleep(Duration::from_millis(250));
    assert_eq!(engine.remote_status().state, RemoteState::Connected);

    engine.set_app_visible(false);
    ui.until(&rt, "暂停", |e| matches!(e, RemoteEvent::Connection { status } if status.state == RemoteState::Paused));
    assert_eq!(code_of(rt.block_on(engine.remote_sessions(None))), "ACP_CLOSED", "暂停时不联网");
    // 暂停期间电脑上多了一轮
    {
        let mut d = data.lock().unwrap();
        let s = d.sessions.iter_mut().find(|s| s.id == "sess_seed").unwrap();
        s.hist.push(fake::Hist { seq: 5, user: true, mid: "m_x_u".into(), text: "电脑上说的".into(), rid: None });
        s.hist.push(fake::Hist { seq: 6, user: false, mid: "m_x_a".into(), text: "电脑上答的".into(), rid: None });
    }
    ui.settle(&rt);
    let n_reset = ui.log.iter().filter(|e| matches!(e, RemoteEvent::Reset { .. })).count();
    engine.set_app_visible(true);
    ui.until(&rt, "回前台重连上", |e| matches!(e, RemoteEvent::Connection { status } if status.state == RemoteState::Connected));
    ui.until(&rt, "补拉到暂停期间的", |e| matches!(e, RemoteEvent::Item { item, .. } if item.text == "电脑上答的"));
    ui.settle(&rt);
    assert_eq!(ui.log.iter().filter(|e| matches!(e, RemoteEvent::Reset { .. })).count(), n_reset, "有扩展、见过 seq：增量补拉，不 reset");
    let after = ui.texts("sess_seed");
    assert_eq!(after.len(), before.len() + 2);
    assert_eq!(&after[..before.len()], &before[..]);
    assert_eq!(testing::max_seq(&engine, "sess_seed"), Some(6));
}

/// 定时同步（§1.19 D，卡点 B-01）：
/// ① 空闲时按间隔补拉，对得上就增量拼上、不 reset；
/// ② 回合收尾后补拉，电脑端回放换了 id 对不上：补拉到的一条都不推，先 onReset 再整份载入，界面不重复；
/// ③ 补拉时界面载入同一个会话不报 REMOTE_BUSY；
/// ④ 切后台就停。
#[test]
fn periodic_sync_reconciles_or_reloads() {
    let rt = rt();
    let dir = tempfile::tempdir().unwrap();
    let (engine, _e) = open(dir.path(), true);
    testing::set_timing(&engine, 100, 30);
    testing::set_sync(&engine, 200, true);
    engine.set_app_visible(true);
    let data = fake::Data::seeded();
    let mut ui = Ui::new();
    rt.block_on(testing::connect_with_link(&engine, link(data.clone()), "ws://192.168.1.20:47000/api/acp/ws", ui.observer())).unwrap();
    rt.block_on(engine.remote_load("sess_seed".into(), None)).unwrap();
    ui.settle(&rt);
    let resets = |ui: &Ui| ui.log.iter().filter(|e| matches!(e, RemoteEvent::Reset { .. })).count();
    let texts = |ui: &Ui| ui.texts("sess_seed").into_iter().map(|(_, t)| t).collect::<Vec<_>>();
    let n_reset = resets(&ui);

    // ① 电脑上多了一轮，手机什么都不调：定时补拉到，增量拼上，不 reset
    {
        let mut d = data.lock().unwrap();
        let s = d.sessions.iter_mut().find(|s| s.id == "sess_seed").unwrap();
        s.hist.push(fake::Hist { seq: 5, user: true, mid: "m_x_u".into(), text: "电脑上说的".into(), rid: None });
        s.hist.push(fake::Hist { seq: 6, user: false, mid: "m_x_a".into(), text: "电脑上答的".into(), rid: None });
    }
    ui.until(&rt, "定时补拉到", |e| matches!(e, RemoteEvent::Item { item, .. } if item.text == "电脑上答的"));
    ui.settle(&rt);
    assert_eq!(resets(&ui), n_reset, "对得上：增量，不 reset");
    assert_eq!(texts(&ui), ["你好", "你好，我在。", "今天记了什么", "记了两条。", "电脑上说的", "电脑上答的"]);
    assert_eq!(testing::max_seq(&engine, "sess_seed"), Some(6));

    // ② 回合收尾后补拉；电脑端存历史时换了 id（B-01）：补拉到的丢掉，先 onReset 再整份载入
    data.lock().unwrap().replay_ids_differ = true;
    let mark = ui.log.len();
    rt.block_on(engine.remote_prompt("sess_seed".into(), input("早上好"), "req-s1".into())).unwrap();
    turn_end(ui.until(&rt, "回合收尾", is_turn_end));
    ui.until(&rt, "对不上，整份重载", |e| matches!(e, RemoteEvent::Reset { session_id } if session_id == "sess_seed"));
    ui.until(&rt, "整份重载完", |e| matches!(e, RemoteEvent::Item { item, .. } if item.key.contains("seq") && item.text == "收到：早上好"));
    ui.settle(&rt);
    let tail = &ui.log[mark..];
    let reset_at = tail.iter().position(|e| matches!(e, RemoteEvent::Reset { .. })).unwrap();
    assert!(
        !tail[..reset_at].iter().any(|e| matches!(e, RemoteEvent::Item { item, .. } if item.key.contains("seq"))),
        "换了 id 的补拉内容在 reset 之前一条都没推：{:#?}",
        &tail[..reset_at]
    );
    assert_eq!(texts(&ui), ["你好", "你好，我在。", "今天记了什么", "记了两条。", "电脑上说的", "电脑上答的", "早上好", "收到：早上好"], "整份重载以后不重复");

    // ③ 回合收尾后马上载入同一个会话：补拉还在做也不报 REMOTE_BUSY，等它做完再载入
    data.lock().unwrap().replay_ids_differ = false;
    rt.block_on(engine.remote_prompt("sess_seed".into(), input("再来"), "req-s2".into())).unwrap();
    turn_end(ui.until(&rt, "回合收尾", is_turn_end));
    let after = testing::max_seq(&engine, "sess_seed");
    rt.block_on(engine.remote_load("sess_seed".into(), after)).expect("补拉时载入同一个会话不报 REMOTE_BUSY");
    ui.settle(&rt);
    let t = texts(&ui);
    assert_eq!(t.iter().filter(|x| x.as_str() == "收到：再来").count(), 1, "{t:?}");
    assert_eq!(t.iter().filter(|x| x.as_str() == "再来").count(), 1, "{t:?}");

    // ④ 切后台就停：暂停期间电脑上多的一轮不会被补拉，也不再发 session/load
    engine.set_app_visible(false);
    ui.until(&rt, "暂停", |e| matches!(e, RemoteEvent::Connection { status } if status.state == RemoteState::Paused));
    let loads = {
        let mut d = data.lock().unwrap();
        let s = d.sessions.iter_mut().find(|s| s.id == "sess_seed").unwrap();
        let seq = s.hist.len() as u64 + 1;
        s.hist.push(fake::Hist { seq, user: false, mid: "m_bg_a".into(), text: "后台时电脑上答的".into(), rid: None });
        d.loads
    };
    std::thread::sleep(Duration::from_millis(700));
    ui.settle(&rt);
    assert_eq!(data.lock().unwrap().loads, loads, "切后台后不再补拉");
    assert!(!ui.log.iter().any(|e| matches!(e, RemoteEvent::Item { item, .. } if item.text == "后台时电脑上答的")));
}

/// `remote.syncIntervalSecs`：没写用 60 秒，0 关掉，其余夹到 10..=3600 秒。
#[test]
fn sync_interval_from_link_json() {
    assert_eq!(testing::sync_interval_ms_of(None), 60_000);
    assert_eq!(testing::sync_interval_ms_of(Some(0)), 0);
    assert_eq!(testing::sync_interval_ms_of(Some(3)), 10_000);
    assert_eq!(testing::sync_interval_ms_of(Some(90)), 90_000);
    assert_eq!(testing::sync_interval_ms_of(Some(86_400)), 3_600_000);
}

/// FFI 20 E：`remoteSyncInterval` / `setRemoteSyncInterval`。
/// - 旧位置 `remote.syncIntervalSecs` 照读（宽松夹值）；
/// - setter 越界报 Invalid(secs)、不夹值；
/// - 写到顶层 `remoteSyncIntervalSecs`，别的键（包括不认识的）不动；
/// - remoteForget 不丢。
#[test]
fn sync_interval_getter_setter_and_link_json() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = data_root(dir.path()).join("config");
    std::fs::create_dir_all(&cfg).unwrap();
    let file = cfg.join("link.json");
    std::fs::write(
        &file,
        r#"{"futureKey": {"a": 1}, "remote": {"url": "ws://192.168.1.20:47000/api/acp/ws", "header": "Authorization", "prefix": "Bearer ", "source": "device-token", "syncIntervalSecs": 5}}"#,
    )
    .unwrap();
    let (engine, _e) = open(dir.path(), true);
    let read = || serde_json::from_slice::<serde_json::Value>(&std::fs::read(&file).unwrap()).unwrap();

    assert_eq!(engine.remote_sync_interval(), 10, "旧位置手写的 5 秒，读的时候宽松夹到 10");
    for bad in [1, 5, 9, 3601, 86_400] {
        let r = engine.set_remote_sync_interval(bad);
        assert!(matches!(&r, Err(SoulError::Invalid { field, .. }) if field == "secs"), "{bad} → {r:?}");
    }
    assert_eq!(engine.remote_sync_interval(), 10, "越界不改、不夹值");

    engine.set_remote_sync_interval(0).unwrap();
    assert_eq!(engine.remote_sync_interval(), 0);
    let v = read();
    assert_eq!(v["remoteSyncIntervalSecs"], 0);
    assert!(v["remote"].get("syncIntervalSecs").is_none(), "旧位置清掉，只留一处：{v}");
    assert_eq!((v["futureKey"]["a"].as_i64(), v["remote"]["url"].as_str()), (Some(1), Some("ws://192.168.1.20:47000/api/acp/ws")), "别的键不动：{v}");

    engine.set_remote_sync_interval(120).unwrap();
    assert_eq!(engine.remote_sync_interval(), 120);
    engine.remote_forget();
    let v = read();
    assert!(v.get("remote").is_none(), "{v}");
    assert_eq!((v["remoteSyncIntervalSecs"].as_u64(), v["futureKey"]["a"].as_i64()), (Some(120), Some(1)), "forget 不丢同步间隔和不认识的键：{v}");
    assert_eq!(engine.remote_sync_interval(), 120);
}

/// FFI 20 E：连着时改间隔立即生效。
/// - 从「关掉」改成非零、从很长改成很短，都马上按新的补拉，不用等完旧间隔；
/// - 测试用的短间隔走 testing::set_sync，它和 setter 改的是同一个量。
#[test]
fn sync_interval_change_takes_effect_now() {
    let rt = rt();
    let dir = tempfile::tempdir().unwrap();
    let (engine, _e) = open(dir.path(), true);
    testing::set_sync(&engine, 0, false);
    let data = fake::Data::seeded();
    let mut ui = Ui::new();
    rt.block_on(testing::connect_with_link(&engine, link(data.clone()), "ws://192.168.1.20:47000/api/acp/ws", ui.observer())).unwrap();
    rt.block_on(engine.remote_load("sess_seed".into(), None)).unwrap();
    ui.settle(&rt);
    let push = |seq: u64, text: &str| {
        let mut d = data.lock().unwrap();
        let s = d.sessions.iter_mut().find(|s| s.id == "sess_seed").unwrap();
        s.hist.push(fake::Hist { seq, user: false, mid: format!("m_desk_{seq}_a"), text: text.into(), rid: None });
        d.loads
    };
    let has = |ui: &Ui, text: &str| ui.log.iter().any(|e| matches!(e, RemoteEvent::Item { item, .. } if item.text == text));

    // 关着：电脑上多了一条也不补拉
    let loads = push(5, "电脑上答的一");
    std::thread::sleep(Duration::from_millis(500));
    ui.settle(&rt);
    assert_eq!(data.lock().unwrap().loads, loads, "间隔为 0 时不定时补拉");
    assert!(!has(&ui, "电脑上答的一"));
    // 打开：马上开始
    testing::set_sync(&engine, 150, false);
    ui.until(&rt, "打开后马上补拉到", |e| matches!(e, RemoteEvent::Item { item, .. } if item.text == "电脑上答的一"));

    // 改成很长：等着；再改短：正在等的那一轮按新间隔重新计时，不用等完一小时
    testing::set_sync(&engine, 3_600_000, false);
    std::thread::sleep(Duration::from_millis(300));
    ui.settle(&rt);
    let loads = push(6, "电脑上答的二");
    std::thread::sleep(Duration::from_millis(400));
    ui.settle(&rt);
    assert_eq!(data.lock().unwrap().loads, loads, "间隔一小时，400 毫秒里不补拉");
    testing::set_sync(&engine, 150, false);
    ui.until(&rt, "改短后马上补拉到", |e| matches!(e, RemoteEvent::Item { item, .. } if item.text == "电脑上答的二"));
}

/// `remoteConnect` 的参数和凭证规则；`remoteSetToken`；取消配对清掉远程凭证；shutdown 以后不再回调。
#[test]
fn connect_arguments_tokens_and_shutdown() {
    let rt = rt();
    let dir = tempfile::tempdir().unwrap();
    let (engine, _e) = open(dir.path(), false); // release 口径：不收 auth.source = none
    let ui = Ui::new();
    let remote = |url: Option<&str>| LinkTarget { kind: LinkKind::Remote, address: String::new(), url: url.map(str::to_string), pin: None };
    let lan = LinkTarget { kind: LinkKind::Lan, address: "192.168.1.20:47000".into(), url: None, pin: None };
    let auth = |h: &str, p: &str, s: &str| Some(RemoteAuth { header: h.into(), prefix: p.into(), source: s.into() });
    let c = |t: LinkTarget, a: Option<RemoteAuth>| code_of(rt.block_on(engine.remote_connect(t, ui.observer(), a)));
    let url = Some("ws://192.168.1.20:47000/api/acp/ws");

    assert_eq!(c(lan, None), "LINK_KIND_MISMATCH");
    assert_eq!(c(remote(None), None), "LINK_URL_INVALID");
    assert_eq!(c(remote(url), auth("Origin", "", "device-token")), "REMOTE_AUTH_INVALID");
    assert_eq!(c(remote(url), auth("Authorization", "Bearer ", "none")), "REMOTE_AUTH_INVALID", "release 不收 none");
    assert_eq!(c(remote(url), None), "LINK_NOT_PAIRED", "默认用设备凭证，要先配对");
    assert_eq!(c(remote(url), auth("Authorization", "Bearer ", "acp-token")), "REMOTE_TOKEN_MISSING");
    engine.remote_set_token(Some("FAKE-test-acp-token-0001".into())).unwrap();
    assert_eq!(code_of(engine.remote_set_token(Some("  ".into()))), "INVALID_INPUT");
    // 凭证有了，走到建传输这一步：地址、钉子由 WsTarget 校验（release 不收回环地址；不真的联网）
    let acp = || auth("Authorization", "Bearer ", "acp-token");
    assert_eq!(c(remote(Some("ws://127.0.0.1:9/api/acp/ws")), acp()), "LINK_ADDRESS_NOT_LAN");
    assert_eq!(c(remote(Some("ws://example.invalid/api/acp/ws")), acp()), "LINK_ADDRESS_NOT_LAN", "ws 不收主机名");
    assert_eq!(c(remote(Some("http://192.168.1.20:47000/api/acp/ws")), acp()), "LINK_URL_INVALID");
    assert_eq!(c(remote(Some("ws://u:p@192.168.1.20:47000/api/acp/ws")), acp()), "LINK_URL_INVALID", "不许带用户名密码");
    assert_eq!(c(remote(Some("ws://192.168.1.20:47000/api/acp/ws?token=x")), acp()), "LINK_URL_INVALID", "凭证不进查询串");
    let pinned = |u: &str, p: &str| LinkTarget { kind: LinkKind::Remote, address: String::new(), url: Some(u.into()), pin: Some(p.into()) };
    assert_eq!(c(pinned("ws://192.168.1.20:47000/api/acp/ws", "AAAA"), acp()), "LINK_PIN_INVALID", "ws 不能带钉子");
    assert_eq!(c(pinned("wss://soul.example.invalid/api/acp/ws", "not-base64!"), acp()), "LINK_PIN_INVALID");
    // 凭证不进状态、不进日志可见的字段
    assert!(!format!("{:?}", engine.remote_status()).contains("FAKE-test-acp-token"));
    engine.remote_set_token(None).unwrap();
    assert_eq!(c(remote(url), auth("Authorization", "Bearer ", "acp-token")), "REMOTE_TOKEN_MISSING", "清掉了");

    // shutdown：断开，之后不再回调
    let data = fake::Data::seeded();
    let mut ui = Ui::new();
    rt.block_on(testing::connect_with_link(&engine, link(data), "ws://192.168.1.20:47000/api/acp/ws", ui.observer())).unwrap();
    ui.until(&rt, "连上", |e| matches!(e, RemoteEvent::Connection { status } if status.state == RemoteState::Connected));
    engine.shutdown(3000);
    assert_eq!(engine.remote_status().state, RemoteState::Disconnected);
    ui.settle(&rt);
    let n = ui.log.len();
    std::thread::sleep(Duration::from_millis(200));
    ui.settle(&rt);
    assert_eq!(ui.log.len(), n, "shutdown 以后不再回调");
    assert_eq!(code_of(rt.block_on(engine.remote_sessions(None))), "ENGINE_CLOSED");
}

/// 第二次 remoteConnect 顶掉第一次：旧观察者不再收到回调。
#[test]
fn reconnect_replaces_old_observer() {
    let rt = rt();
    let dir = tempfile::tempdir().unwrap();
    let (engine, _e) = open(dir.path(), true);
    let data = fake::Data::seeded();
    let mut old = Ui::new();
    rt.block_on(testing::connect_with_link(&engine, link(data.clone()), "ws://192.168.1.20:47000/api/acp/ws", old.observer())).unwrap();
    old.settle(&rt);
    let mut new = Ui::new();
    rt.block_on(testing::connect_with_link(&engine, link(data.clone()), "ws://192.168.1.20:47000/api/acp/ws", new.observer())).unwrap();
    let n_old = {
        old.settle(&rt);
        old.log.len()
    };
    rt.block_on(engine.remote_load("sess_seed".into(), None)).unwrap();
    new.settle(&rt);
    old.settle(&rt);
    assert_eq!(old.log.len(), n_old, "旧观察者不再收到回调");
    assert_eq!(new.texts("sess_seed").len(), 4);
    assert_eq!(engine.remote_status().state, RemoteState::Connected);
}

/// 真走 WebSocket：拉起 `tools/acp-fake-agent.mjs --ws`（dshgo），经 `remoteConnect` 的 WsLink 连上（Bearer 凭证），
/// 列会话、载入、发回合、答审批、取消、断开。默认忽略，要本机有 node：
/// `cargo test -p soul-ffi --test p18_remote -- --ignored live_node_ws`
#[test]
#[ignore = "要本机有 node"]
fn live_node_ws() {
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};

    struct Kill(std::process::Child);
    impl Drop for Kill {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let token = format!("test-token-{}", "EXAMPLE");
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("tools").join("acp-fake-agent.mjs");
    let mut child = Command::new("node").arg(script).args(["--ws", "127.0.0.1:0", "--token", &token]).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().expect("拉起 node");
    let mut first = String::new();
    BufReader::new(child.stdout.take().unwrap()).read_line(&mut first).unwrap();
    let _guard = Kill(child);
    let url = first.trim().strip_prefix("listening ").expect("第一行是 listening …").to_string();

    let rt = rt();
    let dir = tempfile::tempdir().unwrap();
    let (engine, _e) = open(dir.path(), true); // debug 构建：允许回环地址
    engine.remote_set_token(Some(token.clone())).unwrap();
    let mut ui = Ui::new();
    let target = LinkTarget { kind: LinkKind::Remote, address: String::new(), url: Some(url.clone()), pin: None };
    let auth = RemoteAuth { source: "acp-token".into(), ..RemoteAuth::default() };

    // 凭证不对：401 → LINK_UNPAIRED
    engine.remote_set_token(Some("wrong-test-token".into())).unwrap();
    assert_eq!(code_of(rt.block_on(engine.remote_connect(target.clone(), ui.observer(), Some(auth.clone())))), "LINK_UNPAIRED");
    engine.remote_set_token(Some(token.clone())).unwrap();

    let info = rt.block_on(engine.remote_connect(target, ui.observer(), Some(auth))).unwrap();
    assert!(info.load_session && info.ext.is_some(), "{info:?}");
    assert_eq!(engine.remote_status().protection, Some(RemoteProtection::Plaintext));
    let page = rt.block_on(engine.remote_sessions(None)).unwrap();
    assert!(page.items.iter().any(|s| s.session_id == "sess_seed"));
    let r = rt.block_on(engine.remote_load("sess_seed".into(), None)).unwrap();
    assert_eq!(r, RemoteLoadResult { reset: true, items: 4 });

    rt.block_on(engine.remote_prompt("sess_seed".into(), input("你好"), "live-1".into())).unwrap();
    assert_eq!(turn_end(ui.until(&rt, "回合收尾", is_turn_end)).stop_reason.as_deref(), Some("end_turn"));

    let sid = rt.block_on(engine.remote_new_session(None)).unwrap().session_id;
    rt.block_on(engine.remote_prompt(sid.clone(), input("用工具读一下"), "live-2".into())).unwrap();
    let key = match ui.until(&rt, "审批卡", |e| matches!(e, RemoteEvent::Permission { .. })) {
        RemoteEvent::Permission { request, .. } => request.request_key,
        _ => unreachable!(),
    };
    assert!(engine.remote_answer_permission(key, true));
    assert_eq!(turn_end(ui.until(&rt, "回合收尾", is_turn_end)).stop_reason.as_deref(), Some("end_turn"));

    rt.block_on(engine.remote_prompt(sid.clone(), input("慢慢来"), "live-3".into())).unwrap();
    ui.until(&rt, "慢回合开始", |e| matches!(e, RemoteEvent::Item { item, .. } if item.kind == RemoteItemKind::Agent && item.text.contains("我想想")));
    rt.block_on(engine.remote_cancel(sid.clone())).unwrap();
    assert_eq!(turn_end(ui.until(&rt, "取消后收尾", is_turn_end)).stop_reason.as_deref(), Some("cancelled"));

    engine.remote_disconnect();
    ui.until(&rt, "断开", |e| matches!(e, RemoteEvent::Connection { status } if status.state == RemoteState::Disconnected));
    assert_eq!(engine.remote_status().url.as_deref(), Some(url.as_str()), "地址记下了");
    engine.remote_forget();
    assert_eq!(engine.remote_status().url, None, "忘掉记下的地址");
    engine.remote_forget(); // 幂等
}