//! P3 的 FFI 合同测试（主机上跑）：会话与回合（DESIGN.md §5.2、§5.3、§6.1）。
//!
//! LLM 走真实的 soul-llm 客户端，对面是本机的模拟 SSE 服务器（本机地址免 key，不碰任何真实密钥、不联网）。

mod common;
#[path = "../../soul-llm/tests/mock/mod.rs"]
mod mock;

use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use common::*;
use mock::{Captured, Reply};
use serde_json::{Value, json};
use soul_ffi::*;

#[derive(Debug, Clone)]
enum Ev {
    State(TurnState),
    Text(String),
    Tool(ToolEvent),
    Ask(AskUserRequest),
    Approval(ApprovalRequest),
    Recall(MemoryRecall),
    Finished(TurnSummary),
}

#[derive(Default)]
struct Rec {
    evs: Mutex<Vec<Ev>>,
    cv: Condvar,
}

impl Rec {
    fn push(&self, e: Ev) {
        self.evs.lock().unwrap().push(e);
        self.cv.notify_all();
    }

    fn wait<T>(&self, what: &str, f: impl Fn(&[Ev]) -> Option<T>) -> T {
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut g = self.evs.lock().unwrap();
        loop {
            if let Some(t) = f(&g) {
                return t;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "20 秒内没等到：{what}；已收到 {:#?}", *g);
            g = self.cv.wait_timeout(g, left).unwrap().0;
        }
    }

    fn finished(&self) -> TurnSummary {
        self.wait("on_finished", |evs| evs.iter().find_map(|e| if let Ev::Finished(s) = e { Some(s.clone()) } else { None }))
    }

    fn text(&self) -> String {
        self.evs.lock().unwrap().iter().filter_map(|e| if let Ev::Text(t) = e { Some(t.clone()) } else { None }).collect()
    }

    fn all(&self) -> Vec<Ev> {
        self.evs.lock().unwrap().clone()
    }
}

struct Obs(Arc<Rec>);

impl TurnObserver for Obs {
    fn on_state(&self, _: String, s: TurnState) -> Result<(), UiCallbackError> {
        self.0.push(Ev::State(s));
        Ok(())
    }
    fn on_text(&self, _: String, c: TextChunk) -> Result<(), UiCallbackError> {
        self.0.push(Ev::Text(c.text));
        Ok(())
    }
    fn on_reasoning(&self, _: String, _: TextChunk) -> Result<(), UiCallbackError> {
        Ok(())
    }
    fn on_tool(&self, _: String, e: ToolEvent) -> Result<(), UiCallbackError> {
        self.0.push(Ev::Tool(e));
        Ok(())
    }
    fn on_ask_user(&self, _: String, r: AskUserRequest) -> Result<(), UiCallbackError> {
        self.0.push(Ev::Ask(r));
        Ok(())
    }
    fn on_approval(&self, _: String, r: ApprovalRequest) -> Result<(), UiCallbackError> {
        self.0.push(Ev::Approval(r));
        Ok(())
    }
    fn on_usage(&self, _: String, _: UsageView) -> Result<(), UiCallbackError> {
        Ok(())
    }
    fn on_memory_recall(&self, _: String, r: MemoryRecall) -> Result<(), UiCallbackError> {
        self.0.push(Ev::Recall(r));
        Ok(())
    }
    fn on_finished(&self, _: String, s: TurnSummary) -> Result<(), UiCallbackError> {
        self.0.push(Ev::Finished(s));
        Ok(())
    }
}

fn obs() -> (Arc<Rec>, Arc<dyn TurnObserver>) {
    let r = Arc::new(Rec::default());
    (r.clone(), Arc::new(Obs(r)))
}

/// 一段带工具调用的 openai 流。
fn sse_tool(id: &str, name: &str, args: Value) -> Reply {
    let delta = json!({"choices": [{"index": 0, "delta": {"tool_calls": [{"index": 0, "id": id, "type": "function", "function": {"name": name, "arguments": args.to_string()}}]}}]});
    Reply::Sse { chunks: vec![format!("data: {delta}\n\n"), "data: [DONE]\n\n".into()], delay: Duration::ZERO }
}

/// 起模拟服务器（自己的运行时），把引擎接到它上面（本机地址免 key）。
struct World {
    _rt: tokio::runtime::Runtime,
    mock: mock::Mock,
    _dir: tempfile::TempDir,
    engine: Arc<SoulEngine>,
    sid: String,
}

fn world(handler: impl Fn(&Captured, usize) -> Reply + Send + Sync + 'static) -> World {
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let mock = rt.block_on(mock::start(handler));
    let dir = tempfile::tempdir().unwrap();
    let (engine, _events) = open(dir.path(), true);
    engine
        .save_provider(ProviderInput {
            id: "mock-local".into(),
            name: "本机模拟".into(),
            protocol: "openai".into(),
            base_url: format!("{}/v1", mock.url),
            model: Some("mock-model".into()),
            models: None,
            api_key: None,
            temperature: None,
            auth_style: None,
            context_window: None,
        })
        .unwrap();
    let r = engine.select_model(ModelSelection { provider: "mock-local".into(), model: "mock-model".into(), reasoning_effort: None }).unwrap();
    assert!(r.ready && r.keyless, "本机地址免 key：{r:?}");
    let sid = engine.create_session(Some("测试会话".into())).unwrap().session_id;
    World { _rt: rt, mock, _dir: dir, engine, sid }
}

fn input(text: &str) -> UserInput {
    UserInput { text: text.into(), images: vec![], max_steps: None }
}

fn tool_results(w: &World) -> Vec<String> {
    w.engine.frames(w.sid.clone(), None, 200).unwrap().frames.into_iter().filter(|f| f.kind == "tool_result").map(|f| f.text).collect()
}

/// 判据④：用模拟 LLM 整体跑一个不联网的回合（引擎 → soul-llm → 本机 SSE），事件顺序、落盘、统计都对。
#[test]
fn mock_llm_turn_offline() {
    let w = world(|_, _| mock::sse_text(&["你好，", "我在", "这里。"]));
    let (rec, o) = obs();
    let h = w.engine.start_turn(w.sid.clone(), input("在吗"), o).unwrap();
    assert_eq!(w.engine.active_turns().len(), 1);
    let s = rec.finished();
    assert_eq!((s.outcome, s.steps, s.usage.calls), (TurnOutcome::Completed, 1, 1));
    assert_eq!(rec.text(), "你好，我在这里。");
    assert!(h.is_finished());
    let evs = rec.all();
    assert!(matches!(evs.first(), Some(Ev::State(TurnState::Queued))), "{evs:?}");
    assert!(matches!(evs.last(), Some(Ev::Finished(_))), "on_finished 是最后一个");
    assert!(w.engine.active_turns().is_empty(), "收到 on_finished 时已经不在活动表里");
    let page = w.engine.frames(w.sid.clone(), None, 50).unwrap();
    let kinds: Vec<&str> = page.frames.iter().map(|f| f.kind.as_str()).collect();
    assert_eq!(kinds, ["session", "user", "assistant"]);
    assert_eq!(page.frames[2].text, "你好，我在这里。");
    // 请求体：正文 + 包尾。最后一条正文本来就是 user 时，包尾并进它的文字（不出现连续两条 user）；包尾不落盘
    let body = &w.mock.bodies()[0];
    let msgs = body["messages"].as_array().unwrap();
    assert_eq!(msgs[0]["role"], "system");
    assert!(msgs.last().unwrap()["content"].as_str().unwrap().starts_with("在吗\n\n<runtime_tail>\n"), "{msgs:?}");
    assert!(page.frames.iter().all(|f| !f.text.contains("runtime_tail")));
    let stats = w.engine.context_stats(w.sid.clone());
    assert!(stats.body_tokens.is_some() && stats.tail_tokens.is_some());
    assert_eq!(stats.prefix_ratio, None, "第一次请求没有前缀可比");
    // FFI 19：前缀锁死区只有开头的 system（还没有检查点）；没过压力线，没有步级遮蔽；监督开着、这一回合没出事
    assert_eq!((stats.prefix_cache_boundary, stats.step_masked_results, stats.step_mask_saved_tokens), (Some(1), 0, 0));
    let wd = stats.watchdog.expect("跑过回合就有监督的数字");
    assert!(wd.enabled && wd.nudge_count == 0 && wd.last_signal.is_none(), "{wd:?}");
    assert_eq!(w.engine.context_stats("s_ffffffffffffffff".into()), ContextStats::default(), "没采样的会话全是 None");
    let st = w.engine.status();
    assert_eq!((st.active_turns, st.pending_resolutions), (0, 0));
}

/// FFI 21 B 节（K-21 情绪）：用户回合结束时 TurnSummary 带上演化后的情绪；emotionState 读得出来；5 档气质、切换和越界。
#[test]
fn emotion_state_and_presets() {
    let w = world(|_, _| mock::sse_text(&["好"]));
    let e = &w.engine;
    let st = e.emotion_state();
    assert_eq!((st.dominant.as_str(), st.preset.as_str(), st.updated_at.is_none()), ("neutral", "balanced", true));
    let (rec, o) = obs();
    e.start_turn(w.sid.clone(), input("哈哈太好了，终于搞定了"), o).unwrap();
    let summary = rec.finished();
    let em = summary.emotion.expect("用户回合带情绪");
    assert_eq!((em.dominant.as_str(), em.dominant_label.as_str()), ("happy", "开心"));
    assert!(em.valence > 0.3 && em.timeline.len() == 1 && em.updated_at.is_some(), "{em:?}");
    let presets = e.emotion_presets();
    assert_eq!(presets.iter().map(|p| p.code.as_str()).collect::<Vec<_>>(), ["balanced", "lively", "gentle", "tsundere", "calm"]);
    assert_eq!(presets.iter().filter(|p| p.current).count(), 1);
    e.set_emotion_preset("gentle".into()).unwrap();
    assert_eq!(e.emotion_state().preset, "gentle");
    assert!(matches!(e.set_emotion_preset("nope".into()), Err(SoulError::Invalid { field, .. }) if field == "code"));
    // 情绪进提示词：默认开，这一轮的请求包尾里有情绪段；关掉以后下一轮没有
    assert!(e.emotion_state().inject_enabled);
    assert!(w.mock.bodies()[0].to_string().contains("情绪姿态"));
    e.set_emotion_inject(false).unwrap();
    assert!(!e.emotion_state().inject_enabled);
    let (rec, o) = obs();
    e.start_turn(w.sid.clone(), input("再聊一句"), o).unwrap();
    rec.finished();
    assert!(!w.mock.bodies().last().unwrap().to_string().contains("情绪姿态"));
}

/// FFI 20 A 节：置顶目标、约束、文件、便签以后，下一回合的包尾里有置顶行；pinId 原样传回去取消置顶；越界报错不写入。
#[test]
fn focus_pin_enters_next_turn() {
    let w = world(|_, _| mock::sse_text(&["好"]));
    let e = &w.engine;
    let empty = e.focus_state(w.sid.clone()).unwrap();
    assert!(empty.goal.is_none() && empty.notes.is_empty() && empty.render_tokens == 0);
    let pin = |kind, text: Option<&str>, path: Option<&str>| FocusPinInput { kind, id: None, text: text.map(str::to_string), path: path.map(str::to_string) };
    e.focus_pin(w.sid.clone(), pin(FocusPinKind::Goal, Some("整理花园笔记"), None)).unwrap();
    e.focus_pin(w.sid.clone(), pin(FocusPinKind::Constraint, Some("不要删除原始笔记"), None)).unwrap();
    e.focus_pin(w.sid.clone(), pin(FocusPinKind::File, None, Some("notes/a.md"))).unwrap();
    let v = e.focus_pin(w.sid.clone(), pin(FocusPinKind::Note, Some("周五前交初稿"), None)).unwrap();
    assert_eq!(v.goal.as_ref().map(|g| (g.pin_id.as_str(), g.source.as_str(), g.pinned)), Some(("goal", "manual", true)));
    assert_eq!((v.constraints.len(), v.active_files[0].pin_id.as_str(), v.notes.len()), (1, "file:notes/a.md", 1));
    assert!(v.render_tokens > 0 && !v.truncated);
    assert!(matches!(e.focus_pin(w.sid.clone(), pin(FocusPinKind::Note, Some(&"长".repeat(201)), None)), Err(SoulError::Invalid { code, .. }) if code == "FOCUS_PIN_LIMIT"));
    assert!(matches!(e.focus_pin(w.sid.clone(), pin(FocusPinKind::File, None, Some("../etc"))), Err(SoulError::Invalid { field, .. }) if field == "path"));
    assert!(matches!(e.focus_state("s_0123456789abcdef".into()), Err(SoulError::NotFound { .. })));
    // 下一回合的包尾里有置顶行
    let (rec, o) = obs();
    e.start_turn(w.sid.clone(), input("开始吧"), o).unwrap();
    rec.finished();
    let body = w.mock.bodies().last().unwrap().to_string();
    assert!(body.contains("目标[置顶]：整理花园笔记") && body.contains("约束[置顶]：不要删除原始笔记") && body.contains("置顶锚点["), "{body}");
    // 取消置顶：用给的 pinId
    let note = e.focus_state(w.sid.clone()).unwrap().notes[0].pin_id.clone();
    let v = e.focus_unpin(w.sid.clone(), note).unwrap();
    let v2 = e.focus_unpin(w.sid.clone(), "goal".into()).unwrap();
    assert!(v.notes.is_empty() && !v2.goal.unwrap().pinned);
}

/// FFI 20 D 节：回合跑完，编译清单读得出来，最新的在前，带回合锚点；limit 夹值；会话不存在报 NotFound。
#[test]
fn compile_manifests_after_turn() {
    let w = world(|_, _| mock::sse_text(&["好"]));
    assert!(w.engine.compile_manifests(w.sid.clone(), 20).unwrap().is_empty(), "还没跑过回合");
    let (rec, o) = obs();
    w.engine.start_turn(w.sid.clone(), input("在吗"), o).unwrap();
    rec.finished();
    let (rec, o) = obs();
    w.engine.start_turn(w.sid.clone(), input("还在吗"), o).unwrap();
    rec.finished();
    let ms = w.engine.compile_manifests(w.sid.clone(), 20).unwrap();
    assert_eq!(ms.len(), 2, "{ms:?}");
    let user_seqs: Vec<u64> = w.engine.frames(w.sid.clone(), None, 50).unwrap().frames.iter().filter(|f| f.kind == "user").map(|f| f.seq).collect();
    assert_eq!(ms.iter().map(|m| m.anchor_seq).collect::<Vec<_>>(), [Some(user_seqs[1]), Some(user_seqs[0])], "最新的在前，按回合锚点");
    let m = &ms[0];
    assert_eq!((m.step, m.status.as_str(), m.provider.as_str(), m.model.as_str()), (1, "ok", "mock-local", "mock-model"));
    assert!(m.total > 0 && m.hot_dialog > 0 && m.budget > 0 && m.system_prefix_hash.len() == 16, "{m:?}");
    assert_eq!(w.engine.compile_manifests(w.sid.clone(), 0).unwrap().len(), 1, "limit 至少 1");
    assert!(matches!(w.engine.compile_manifests("s_0123456789abcdef".into(), 20), Err(SoulError::NotFound { .. })));
}

/// 审批往返：L3 的调用弹审批 → 用户批准（引擎签票）→ 循环核销 → 工具真的执行；拒绝则不执行。
#[test]
fn approval_roundtrip() {
    let args = json!({"type": "promise", "text": "明天早上提醒你喝水"});
    let a2 = args.clone();
    let w = world(move |_, n| if n % 2 == 0 { sse_tool("call_p", "soul_ledger_append", a2.clone()) } else { mock::sse_text(&["好的"]) });
    // 批准
    let (rec, o) = obs();
    let h = w.engine.start_turn(w.sid.clone(), input("答应我"), o).unwrap();
    let req = rec.wait("on_approval", |evs| evs.iter().find_map(|e| if let Ev::Approval(r) = e { Some(r.clone()) } else { None }));
    assert_eq!((req.tool.as_str(), req.level, req.expires_in_sec), ("soul_ledger_append", CapabilityLevel::L3, 60));
    assert!(matches!(h.state(), TurnState::WaitingApproval { .. }));
    assert!(matches!(h.approve("apr_wrong".into(), ApprovalDecision::Approve), Err(SoulError::NotFound { .. })));
    // FFI 19 E：L3 不给「本会话允许同类」，报错后审批还挂着，照常能批
    assert_eq!((req.session_grantable, req.category.as_deref()), (false, Some("execute")));
    assert!(matches!(h.approve_for_session(req.request_id.clone()), Err(SoulError::Invalid { code, .. }) if code == "APPROVAL_NOT_GRANTABLE"));
    assert!(matches!(h.state(), TurnState::WaitingApproval { .. }));
    h.approve(req.request_id.clone(), ApprovalDecision::Approve).unwrap();
    assert!(matches!(h.approve(req.request_id.clone(), ApprovalDecision::Approve), Err(SoulError::NotFound { .. })), "一次性");
    assert_eq!(rec.finished().outcome, TurnOutcome::Completed);
    let r = tool_results(&w);
    // 票据核销通过，promise 的人签闸放行；接下来的触发器（这个会话不是当前主导）照仓库拦下
    assert!(!r[0].contains("CAPABILITY") && !r[0].contains("TICKET") && !r[0].contains("PROMISE_HUMAN_REQUIRED"), "{r:?}");
    assert!(r[0].contains("MO_NO_LEAD") || r[0].contains("MO_NOT_CURRENT_LEAD") || r[0].contains("已写入"), "{r:?}");
    // 拒绝
    let (rec, o) = obs();
    let h = w.engine.start_turn(w.sid.clone(), input("再答应一次"), o).unwrap();
    let req = rec.wait("on_approval", |evs| evs.iter().find_map(|e| if let Ev::Approval(r) = e { Some(r.clone()) } else { None }));
    h.approve(req.request_id, ApprovalDecision::Deny).unwrap();
    assert_eq!(rec.finished().outcome, TurnOutcome::Completed);
    assert!(tool_results(&w)[1].contains("CAPABILITY_APPROVAL_DENIED"));
    let denied = rec.all().into_iter().filter_map(|e| if let Ev::Tool(t) = e { Some(t) } else { None }).find(|t| t.phase == ToolPhase::Denied);
    assert!(denied.is_some(), "工具卡片显示「被拒」");
}

/// FFI 19 E 会话权限档：默认档 AcceptEdits 不问改动；会话切到 Default 后 L2 要批，选「本会话允许同类」后同会话不再问；
/// 档位落盘，重开引擎还在；同类许可只在内存里。
#[test]
fn permission_modes_and_session_grant() {
    let args = json!({"type": "fact", "text": "用户喜欢喝茶"});
    let a2 = args.clone();
    let w = world(move |_, n| if n % 2 == 0 { sse_tool("call_f", "soul_ledger_append", a2.clone()) } else { mock::sse_text(&["记下了"]) });
    let e = &w.engine;
    assert_eq!(e.permission_modes().iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["default", "accept-edits", "auto", "plan"]);
    assert!(e.permission_modes().iter().all(|m| !m.label.is_empty() && !m.description.is_empty()));
    assert_eq!(e.default_permission_mode(), PermissionMode::AcceptEdits);
    let p = e.session_permission(w.sid.clone()).unwrap();
    assert_eq!((p.mode, p.explicit, p.grants.len()), (PermissionMode::AcceptEdits, false, 0));
    assert!(matches!(e.session_permission("s_0123456789abcdef".into()), Err(SoulError::NotFound { .. })));
    // 默认档：改动直接放行，不弹审批
    let (rec, o) = obs();
    e.start_turn(w.sid.clone(), input("记一下"), o).unwrap();
    assert_eq!(rec.finished().outcome, TurnOutcome::Completed);
    assert!(!rec.all().iter().any(|ev| matches!(ev, Ev::Approval(_))), "AcceptEdits 不问改动");
    // 切到 Default：L2 要批，可以本会话允许
    e.set_session_permission_mode(w.sid.clone(), Some(PermissionMode::Default)).unwrap();
    let (rec, o) = obs();
    let h = e.start_turn(w.sid.clone(), input("再记一下"), o).unwrap();
    let req = rec.wait("on_approval", |evs| evs.iter().find_map(|ev| if let Ev::Approval(r) = ev { Some(r.clone()) } else { None }));
    assert_eq!((req.level, req.session_grantable, req.category.as_deref()), (CapabilityLevel::L2, true, Some("edit")));
    h.approve_for_session(req.request_id.clone()).unwrap();
    assert!(matches!(h.approve_for_session(req.request_id), Err(SoulError::NotFound { .. })), "一次性");
    assert_eq!(rec.finished().outcome, TurnOutcome::Completed);
    let p = e.session_permission(w.sid.clone()).unwrap();
    assert_eq!((p.mode, p.explicit, p.grants.clone()), (PermissionMode::Default, true, vec!["edit".to_string()]));
    // 同会话再来：不再问
    let (rec, o) = obs();
    e.start_turn(w.sid.clone(), input("第三次"), o).unwrap();
    assert_eq!(rec.finished().outcome, TurnOutcome::Completed);
    assert!(!rec.all().iter().any(|ev| matches!(ev, Ev::Approval(_))), "同类已允许");
    // 收回许可
    e.clear_session_grants(w.sid.clone()).unwrap();
    assert!(e.session_permission(w.sid.clone()).unwrap().grants.is_empty());
    // 默认档落盘；会话档位落在会话目录
    e.set_default_permission_mode(PermissionMode::Plan).unwrap();
    assert_eq!(e.default_permission_mode(), PermissionMode::Plan);
    e.shutdown(3000);
    let (reopened, _e) = open(w._dir.path(), true);
    assert_eq!(reopened.default_permission_mode(), PermissionMode::Plan);
    let p = reopened.session_permission(w.sid.clone()).unwrap();
    assert_eq!((p.mode, p.explicit, p.grants.len()), (PermissionMode::Default, true, 0), "许可只在内存里");
    // 回到跟随默认档
    reopened.set_session_permission_mode(w.sid.clone(), None).unwrap();
    let p = reopened.session_permission(w.sid.clone()).unwrap();
    assert_eq!((p.mode, p.explicit), (PermissionMode::Plan, false));
}

/// 挂起的 ask_user / 审批：换 observer（转屏、从通知点回来）后先补发当前状态，再补发挂起的弹窗。
#[test]
fn attach_replays_pending_ask_and_approval() {
    let w = world(|_, n| match n {
        0 => sse_tool("q1", "ask_user", json!({"question": "喝茶还是咖啡？", "options": ["茶", "咖啡"]})),
        1 => sse_tool("w1", "soul_ledger_append", json!({"type": "promise", "text": "下午三点泡茶"})),
        _ => mock::sse_text(&["好"]),
    });
    let (rec_a, oa) = obs();
    let h = w.engine.start_turn(w.sid.clone(), input("问我"), oa).unwrap();
    let ask = rec_a.wait("on_ask_user", |evs| evs.iter().find_map(|e| if let Ev::Ask(r) = e { Some(r.clone()) } else { None }));
    // 换 observer：B 先收到 WaitingUser，再收到同一个问题
    let (rec_b, ob) = obs();
    w.engine.attach_observer(h.turn_id(), ob).unwrap();
    let got = rec_b.wait("补发", |evs| (evs.len() >= 2).then(|| evs[..2].to_vec()));
    assert!(matches!(&got[0], Ev::State(TurnState::WaitingUser { ask_id }) if *ask_id == ask.ask_id), "{got:?}");
    assert!(matches!(&got[1], Ev::Ask(r) if *r == ask), "{got:?}");
    h.answer(ask.ask_id.clone(), AskAnswer::Choice { index: 0 }).unwrap();
    // 接着是审批：再换一个 observer C
    let apr = rec_b.wait("on_approval", |evs| evs.iter().find_map(|e| if let Ev::Approval(r) = e { Some(r.clone()) } else { None }));
    let (rec_c, oc) = obs();
    w.engine.attach_observer(h.turn_id(), oc).unwrap();
    let got = rec_c.wait("补发审批", |evs| (evs.len() >= 2).then(|| evs[..2].to_vec()));
    assert!(matches!(&got[0], Ev::State(TurnState::WaitingApproval { request_id }) if *request_id == apr.request_id), "{got:?}");
    assert!(matches!(&got[1], Ev::Approval(r) if *r == apr), "{got:?}");
    h.approve(apr.request_id, ApprovalDecision::Deny).unwrap();
    let s = rec_c.finished();
    assert_eq!(s.outcome, TurnOutcome::Completed);
    assert!(rec_a.all().iter().all(|e| !matches!(e, Ev::Finished(_))), "换下来的 observer 不再收事件");
    assert_eq!(tool_results(&w)[0], "用户选择了：茶");
    assert!(matches!(w.engine.attach_observer(h.turn_id(), obs().1), Err(SoulError::NotFound { .. })), "结束的回合不能再挂");
}

/// 发出后结果不明：只发一次、不重试，判为 Unconfirmed；列进待处理；放弃后清掉。
#[test]
fn unconfirmed_never_auto_retried_over_ffi() {
    let w = world(|_, _| Reply::SseThenDrop { chunks: vec![format!("data: {}\n\n", json!({"choices": [{"index": 0, "delta": {"content": "说到一半"}}]}))] });
    let (rec, o) = obs();
    w.engine.start_turn(w.sid.clone(), input("讲个故事"), o).unwrap();
    let s = rec.finished();
    assert_eq!(s.outcome, TurnOutcome::Unconfirmed, "{s:?}");
    assert_eq!(s.error.as_ref().map(|e| e.code.as_str()), Some("UNCONFIRMED"));
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(w.mock.count(), 1, "绝不自动重发");
    let p = w.engine.pending_resolutions();
    assert_eq!(p.len(), 1);
    assert_eq!((p[0].kind, p[0].session_id.as_str()), (InterruptKind::Unconfirmed, w.sid.as_str()));
    assert_eq!(w.engine.status().pending_resolutions, 1);
    assert!(w.engine.resolve_interrupted(w.sid.clone(), InterruptAction::Abandon).unwrap().is_none());
    assert!(w.engine.pending_resolutions().is_empty());
    assert_eq!(w.mock.count(), 1);
}

/// 续跑：返回新的回合句柄（origin = Resume，不带新消息），界面挂上 observer 后照常收事件。
#[test]
fn resume_returns_new_handle() {
    let w = world(|_, n| if n == 0 { Reply::CloseWithoutResponse } else { mock::sse_text(&["续上了"]) });
    let (rec, o) = obs();
    w.engine.start_turn(w.sid.clone(), input("在吗"), o).unwrap();
    assert_eq!(rec.finished().outcome, TurnOutcome::Unconfirmed);
    let h = w.engine.resolve_interrupted(w.sid.clone(), InterruptAction::Resume).unwrap().expect("续跑返回句柄");
    let brief = w.engine.active_turns().into_iter().find(|b| b.turn_id == h.turn_id());
    if let Some(b) = brief {
        assert_eq!(b.origin, TurnOrigin::Resume);
    }
    let (rec2, o2) = obs();
    let _ = w.engine.attach_observer(h.turn_id(), o2);
    let deadline = Instant::now() + Duration::from_secs(20);
    while !h.is_finished() {
        assert!(Instant::now() < deadline, "续跑回合 20 秒内没结束");
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = rec2;
    let frames = w.engine.frames(w.sid.clone(), None, 50).unwrap().frames;
    assert_eq!(frames.last().unwrap().text, "续上了");
    assert_eq!(w.mock.count(), 2, "续跑只发一次");
    assert!(w.engine.pending_resolutions().is_empty());
}

/// 一个会话同时只跑一个回合；没配好供应商不开回合；取消是幂等的。
#[test]
fn busy_not_configured_and_cancel() {
    let dir = tempfile::tempdir().unwrap();
    let (engine, _e) = open(dir.path(), true);
    let sid = engine.create_session(None).unwrap().session_id;
    assert!(matches!(engine.start_turn(sid.clone(), input("在吗"), obs().1), Err(SoulError::NotConfigured { code, .. }) if code == "PROVIDER_UNCONFIGURED"));
    assert!(matches!(engine.start_turn("s_0123456789abcdef".into(), input("x"), obs().1), Err(SoulError::NotFound { .. }) | Err(SoulError::NotConfigured { .. })));

    let w = world(|_, _| Reply::Hang);
    let (rec, o) = obs();
    let h = w.engine.start_turn(w.sid.clone(), input("等等"), o).unwrap();
    assert!(matches!(w.engine.start_turn(w.sid.clone(), input("再来"), obs().1), Err(SoulError::Busy { code, .. }) if code == "TURN_ACTIVE"));
    assert!(matches!(w.engine.start_turn(w.sid.clone(), input("   "), obs().1), Err(SoulError::Invalid { .. })));
    rec.wait("Requesting", |evs| evs.iter().any(|e| matches!(e, Ev::State(TurnState::Requesting { .. }))).then_some(()));
    h.cancel();
    h.cancel();
    assert_eq!(rec.finished().outcome, TurnOutcome::Cancelled);
    assert!(w.engine.pending_resolutions().is_empty(), "用户取消算放弃，不再弹续跑");
    assert!(h.steer("太晚了".into()).is_err());
    // 取消后同一个会话可以马上再开
    std::thread::sleep(Duration::from_millis(50));
    assert!(w.engine.active_turns().is_empty());
}

/// FFI 17 主动想起：话题连续停留两轮（默认 dwellTurns = 2），第二轮把别的会话里说过的那句带门牌放进包尾，
/// 经 on_memory_recall 推一次，在 on_finished 之前；当前会话最近的帧不算；包尾不落盘。
#[test]
fn memory_recall_pushed_over_ffi() {
    let w = world(|_, _| mock::sse_text(&["好"]));
    let other = w.engine.create_session(Some("以前聊过".into())).unwrap().session_id;
    let (rec, o) = obs();
    w.engine.start_turn(other.clone(), input("番茄炒蛋怎么做才好吃：先炒蛋再炒番茄"), o).unwrap();
    rec.finished();
    // 第一轮：话题才停留 1 轮，不放
    let (rec, o) = obs();
    w.engine.start_turn(w.sid.clone(), input("番茄炒蛋怎么做好吃"), o).unwrap();
    rec.finished();
    assert!(rec.all().iter().all(|e| !matches!(e, Ev::Recall(_))));
    // 第二轮：还在这个话题上，放分数最高的那条（自己这个会话里刚说的不算）
    let (rec, o) = obs();
    w.engine.start_turn(w.sid.clone(), input("番茄炒蛋怎么做才好吃呢"), o).unwrap();
    rec.finished();
    let evs = rec.all();
    let recalls: Vec<(usize, MemoryRecall)> = evs.iter().enumerate().filter_map(|(i, e)| if let Ev::Recall(r) = e { Some((i, r.clone())) } else { None }).collect();
    assert_eq!(recalls.len(), 1, "{evs:?}");
    let (at, r) = &recalls[0];
    assert!(*at < evs.len() - 1 && matches!(evs.last(), Some(Ev::Finished(_))), "在 on_finished 之前");
    assert_eq!((r.ptr.clone(), r.surface, r.origin.clone()), (format!("v4log:{other}#seq=1"), soul_ffi::echo_ffi::EchoSurface::Sessions, None));
    assert_eq!((r.session_id.as_deref(), r.session_title.as_deref()), (Some(other.as_str()), Some("以前聊过")));
    assert!(r.t.as_deref().is_some_and(|t| chrono::DateTime::parse_from_rfc3339(t).is_ok()), "{r:?}");
    assert!(r.score >= 0.6 && r.snippet.contains("先炒蛋再炒番茄") && r.snippet.chars().count() <= 200, "{r:?}");
    let body = w.mock.bodies().last().cloned().unwrap();
    let tail = body["messages"].as_array().unwrap().last().unwrap()["content"].as_str().unwrap().to_string();
    assert!(tail.contains("主动想起") && tail.contains(&r.ptr) && tail.contains("不一定相关"), "{tail}");
    let frames = w.engine.frames(w.sid.clone(), None, 50).unwrap().frames;
    assert!(frames.iter().all(|f| !f.text.contains("主动想起")), "包尾不落盘");
}

/// R-18：回合结束后马上做一次增量索引，不扫尾帧（fresh = false）也能搜到这一轮说的话；不等心跳。
#[test]
fn turn_end_indexes_the_session() {
    let w = world(|_, _| mock::sse_text(&["记下了"]));
    let (rec, o) = obs();
    w.engine.start_turn(w.sid.clone(), input("检索暗号 翡翠钟楼"), o).unwrap();
    rec.finished();
    let q = || soul_ffi::echo_ffi::EchoQuery {
        query: "翡翠钟楼".into(),
        surfaces: vec![],
        session_id: None,
        mode: soul_ffi::echo_ffi::SearchMode::All,
        since: None,
        until: None,
        kinds: vec![],
        limit: 10,
        fresh: false,
        explain: false,
        include_injected: false,
        include_transcripts: false,
    };
    // 索引在 on_finished 之后的后台任务里写，最多等 5 秒
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let r = w._rt.block_on(w.engine.echo_search(q())).unwrap();
        if r.hits.iter().any(|h| h.session_id.as_deref() == Some(w.sid.as_str()) && h.kind == "user") {
            assert!(r.indexed_units > 0 && r.index_updated_at.is_some(), "{r:?}");
            break;
        }
        assert!(Instant::now() < deadline, "回合结束 5 秒后索引里还没有这一轮的话：{r:?}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// FFI 17 shutdown（UI-CONTRACT §1.17 H）：有回合在跑时关掉引擎——回合被取消、observer 照常收到 on_finished；
/// 返回后同一个数据根马上能再打开（不报 ENGINE_OPEN）；旧对象的调用报 ENGINE_CLOSED，旧句柄报回合已结束；连调两次不出错。
#[test]
fn shutdown_cancels_turns_and_frees_the_root() {
    let w = world(|_, _| Reply::Hang);
    let (rec, o) = obs();
    let h = w.engine.start_turn(w.sid.clone(), input("等一下再关"), o).unwrap();
    rec.wait("Requesting", |evs| evs.iter().any(|e| matches!(e, Ev::State(TurnState::Requesting { .. }))).then_some(()));

    let started = Instant::now();
    let r = w.engine.shutdown(3000);
    assert_eq!(r.cancelled_turns, 1, "{r:?}");
    assert!(started.elapsed() < Duration::from_secs(5), "关引擎不能卡住：{:?}", started.elapsed());
    // shutdown 返回时 on_finished 已经发到 observer（派发队列先发完再停）
    assert!(rec.all().iter().any(|e| matches!(e, Ev::Finished(s) if s.outcome == TurnOutcome::Cancelled)), "{:#?}", rec.all());
    assert!(matches!(rec.all().last(), Some(Ev::Finished(_))), "on_finished 是最后一条");

    // 同一个数据根马上再打开：不报 Busy(ENGINE_OPEN)，而且拿得到单写锁（不是整体只读）
    let (again, _e) = open(w._dir.path(), true);
    assert!(again.read_only_state().is_none(), "{:?}", again.read_only_state());
    assert!(again.frames(w.sid.clone(), None, 50).unwrap().frames.iter().any(|f| f.text.contains("等一下再关")), "回合帧都在");

    // 旧对象：会报错的方法一律 Busy(ENGINE_CLOSED)；旧句柄：回合已结束
    let closed = |e: SoulError| matches!(e, SoulError::Busy { ref code, .. } if code == "ENGINE_CLOSED");
    assert!(closed(w.engine.create_session(None).unwrap_err()));
    assert!(matches!(w.engine.start_turn(w.sid.clone(), input("还在吗"), obs().1), Err(SoulError::Busy { ref code, .. }) if code == "ENGINE_CLOSED"));
    assert!(closed(w.engine.frames(w.sid.clone(), None, 10).unwrap_err()));
    assert!(closed(w.engine.echo_open(format!("v4log:{}#seq=1", w.sid), 0).unwrap_err()));
    assert!(closed(w._rt.block_on(w.engine.export_bundle()).unwrap_err()));
    assert!(h.steer("太晚了".into()).is_err());
    assert!(w._rt.block_on(w.engine.heartbeat(HeartbeatTrigger::ColdStart, None)).skipped.is_some_and(|s| s.contains("关闭")));

    // 幂等：再关一次什么都不做
    assert_eq!(w.engine.shutdown(3000), ShutdownReport::default());
    // 旧对象被回收时不能把新引擎的登记撤掉：之后再开第三个，仍然报 ENGINE_OPEN；新引擎照常能写
    let dir = w._dir.path().to_path_buf();
    drop(h);
    let World { engine: old, _rt, mock, _dir, .. } = w;
    drop(old);
    std::thread::sleep(Duration::from_millis(50));
    match SoulEngine::open(config(&dir, true), Arc::new(XorCipher), Arc::new(Events::default())) {
        Err(SoulError::Busy { code, .. }) => assert_eq!(code, "ENGINE_OPEN"),
        Ok(_) => panic!("同一个数据根被打开了两次"),
        Err(e) => panic!("应当报 ENGINE_OPEN：{e:?}"),
    }
    assert!(again.create_session(Some("重开以后".into())).is_ok());
    drop((again, mock, _rt, _dir));
}

/// 没有回合在跑时关引擎：很快返回，不算强行放下。
#[test]
fn shutdown_idle_engine_is_quick() {
    let dir = tempfile::tempdir().unwrap();
    let (engine, _e) = open(dir.path(), true);
    let started = Instant::now();
    assert_eq!(engine.shutdown(3000), ShutdownReport { cancelled_turns: 0, forced: false });
    assert!(started.elapsed() < Duration::from_secs(2), "{:?}", started.elapsed());
    let (again, _e2) = open(dir.path(), true);
    assert!(again.read_only_state().is_none());
}

/// 翻页、按需取图、账本用会话身份写。
#[test]
fn sessions_paging_and_ledger_actor() {
    let dir = tempfile::tempdir().unwrap();
    let (engine, _e) = open(dir.path(), true);
    let s = engine.create_session(Some("账本会话".into())).unwrap();
    assert!(s.session_id.starts_with("s_") && s.actor_uuid.len() == 36);
    assert_eq!(engine.list_sessions(SessionFilter::default())[0].session_id, s.session_id);
    assert!(engine.list_sessions(SessionFilter { archived: true }).is_empty());
    let p = engine.frames(s.session_id.clone(), None, 10).unwrap();
    assert_eq!((p.frames.len(), p.has_more), (1, false));
    assert!(matches!(engine.frame_image(s.session_id.clone(), 0, 0), Err(SoulError::NotFound { .. })));
    let e = engine
        .ledger_append(LedgerDraft {
            entry_type: "fact".into(),
            text: "用会话身份写".into(),
            ledger_ref: None,
            feel: None,
            actor_uuid: s.session_id.clone(),
            audience: None,
            scene: None,
        })
        .unwrap();
    assert_eq!(e.actor_session.as_deref(), Some(s.actor_uuid.as_str()));
}
