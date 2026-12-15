//! FFI 17「回合控制与设置」的合同测试（UI-CONTRACT §1.17 B、C 的 `FrameView.reasoning`、F 的 VITAL 新字段、G 供应商）：
//! 步数上限与「继续执行」、会话级模型、换气设置新字段、供应商的温度和鉴权写法、系统提示预览、换气记录。
//!
//! LLM 走真实的 soul-llm 客户端，对面是本机的模拟 SSE 服务器（本机地址免 key，不联网、不碰真实密钥）。
//! 观察者一律用内核自带的拉取队列（`TurnEventQueue`），不在测试里实现 `TurnObserver`。

mod common;
#[path = "../../soul-llm/tests/mock/mod.rs"]
mod mock;

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant};

use common::*;
use mock::{Captured, Reply};
use serde_json::json;
use soul_ffi::control::{CONTINUE_TEXT, HuanqiRecord};
use soul_ffi::*;

const TEXT: u8 = 0;
const TOOLS: u8 = 1;
const HANG: u8 = 2;
/// 每步列一个不存在的目录：参数各不相同，报错高度相似（行为监督的「模糊错误循环」）。
const FAILING: u8 = 3;
/// 交替列「.」和「./」：参数不同（死循环守卫不认），结果都见过（行为监督的「无进展」）。
const SAME_RESULT: u8 = 4;

/// 一段 openai 流：先一段思考，再正文。
fn sse_think_text(reasoning: &str, text: &str) -> Reply {
    let think = json!({"choices": [{"index": 0, "delta": {"reasoning_content": reasoning}}]});
    let body = json!({"choices": [{"index": 0, "delta": {"content": text}}]});
    Reply::Sse { chunks: vec![format!("data: {think}\n\n"), format!("data: {body}\n\n"), "data: [DONE]\n\n".into()], delay: Duration::ZERO }
}

/// 一段带一个工具调用的 openai 流。
fn sse_call(seq: usize, name: &str, args: serde_json::Value) -> Reply {
    let delta = json!({"choices": [{"index": 0, "delta": {"tool_calls": [{"index": 0, "id": format!("c{seq}"), "type": "function", "function": {"name": name, "arguments": args.to_string()}}]}}]});
    Reply::Sse { chunks: vec![format!("data: {delta}\n\n"), "data: [DONE]\n\n".into()], delay: Duration::ZERO }
}

/// 每步写一个新文件：参数和结果都不同、写入成功，算真有进展，死循环守卫和行为监督（H-01）都不介入，步数上限才测得到。
fn sse_tool(seq: usize) -> Reply {
    sse_call(seq, "write_file", json!({"path": format!("notes/n{seq}.md"), "content": format!("第 {seq} 条")}))
}

fn reply_for(mode: u8, seq: usize) -> Reply {
    match mode {
        TOOLS => sse_tool(seq),
        FAILING => sse_call(seq, "list_dir", json!({"path": format!("missing/d{seq}")})),
        SAME_RESULT => sse_call(seq, "list_dir", json!({"path": if seq.is_multiple_of(2) { "." } else { "./" }})),
        HANG => Reply::Hang,
        _ => sse_think_text("先想一想", "好"),
    }
}

fn provider(id: &str, base: &str, model: &str) -> ProviderInput {
    ProviderInput {
        id: id.into(),
        name: format!("本机模拟 {id}"),
        protocol: "openai".into(),
        base_url: format!("{base}/v1"),
        model: Some(model.into()),
        models: None,
        api_key: None,
        temperature: None,
        auth_style: None,
        context_window: None,
    }
}

struct World {
    rt: tokio::runtime::Runtime,
    mock: mock::Mock,
    mode: Arc<AtomicU8>,
    dir: tempfile::TempDir,
    engine: Arc<SoulEngine>,
    sid: String,
}

fn world() -> World {
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let mode = Arc::new(AtomicU8::new(TEXT));
    let m = mode.clone();
    let mock = rt.block_on(mock::start(move |_: &Captured, seq| reply_for(m.load(Ordering::SeqCst), seq)));
    let dir = tempfile::tempdir().unwrap();
    let (engine, _e) = open(dir.path(), true);
    engine.save_provider(provider("mock-a", &mock.url, "model-a")).unwrap();
    engine.select_model(ModelSelection { provider: "mock-a".into(), model: "model-a".into(), reasoning_effort: None }).unwrap();
    let sid = engine.create_session(Some("回合控制".into())).unwrap().session_id;
    World { rt, mock, mode, dir, engine, sid }
}

fn input(text: &str, max_steps: Option<u32>) -> UserInput {
    UserInput { text: text.into(), images: vec![], max_steps }
}

/// 开一个回合并等它结束，返回结果。
fn run_turn(w: &World, sid: &str, inp: UserInput) -> TurnSummary {
    let q = TurnEventQueue::new();
    w.engine.start_turn(sid.into(), inp, q.clone().observer()).unwrap();
    finished(&w.rt, &q)
}

fn finished(rt: &tokio::runtime::Runtime, q: &Arc<TurnEventQueue>) -> TurnSummary {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        for e in rt.block_on(q.next_batch(256, 500)) {
            if let TurnEvent::Finished { summary, .. } = e {
                return summary;
            }
        }
        assert!(Instant::now() < deadline, "回合 60 秒内没结束");
    }
}

fn wait_handle(h: &TurnHandle) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !h.is_finished() {
        assert!(Instant::now() < deadline, "回合 60 秒内没结束");
        std::thread::sleep(Duration::from_millis(20));
    }
    // 回合结束时先移出活动表再推完成：等活动表也空了
    std::thread::sleep(Duration::from_millis(30));
}

fn invalid_field<T>(r: Result<T, SoulError>) -> String {
    match r {
        Err(SoulError::Invalid { field, .. }) => field,
        Err(other) => panic!("应当是 Invalid：{other:?}"),
        Ok(_) => panic!("应当是 Invalid，却成功了"),
    }
}

fn frames(w: &World, sid: &str) -> Vec<FrameView> {
    w.engine.frames(sid.into(), None, 200).unwrap().frames
}

/// 步数上限（`UserInput.maxSteps`）与「继续执行」（`continueTurn`）：0 不封顶、大于 500 报错；
/// 继续执行先把步数到顶的「中断」记成续跑，再落带 `continue: true` 的 user 帧，默认 80 步。
#[test]
fn max_steps_and_continue_turn() {
    let w = world();
    w.mode.store(TOOLS, Ordering::SeqCst);
    let s = run_turn(&w, &w.sid, input("一直列目录", Some(1)));
    assert_eq!((s.outcome, s.steps), (TurnOutcome::StepLimit, 1), "{s:?}");
    assert_eq!(w.mock.count(), 1);
    assert_eq!(w.engine.pending_resolutions().len(), 1, "步数到顶的回合末尾是工具结果，算中断");

    // 越界：大于 500 报 maxSteps
    assert_eq!(invalid_field(w.engine.start_turn(w.sid.clone(), input("x", Some(501)), TurnEventQueue::new().observer())), "maxSteps");
    assert_eq!(invalid_field(w.engine.continue_turn(w.sid.clone(), Some(501))), "maxSteps");
    assert!(matches!(w.engine.continue_turn("s_0123456789abcdef".into(), None), Err(SoulError::NotFound { .. })));

    // 继续执行 2 步
    let h = w.engine.continue_turn(w.sid.clone(), Some(2)).unwrap();
    wait_handle(&h);
    assert_eq!(w.mock.count(), 3, "继续执行只跑了 2 步");
    let fs = frames(&w, &w.sid);
    let cont = fs.iter().rposition(|f| f.kind == "user" && f.text == CONTINUE_TEXT).expect("落了「请继续」的 user 帧");
    let resolution = fs.iter().rposition(|f| f.kind == "system" && f.sub_kind.as_deref() == Some("turn-resolution")).expect("先记了处理");
    assert!(resolution < cont, "先处理中断，再落 user 帧");
    let limits: Vec<&FrameView> = fs.iter().filter(|f| f.sub_kind.as_deref() == Some("step-limit")).collect();
    assert_eq!(limits.len(), 2);
    let raw = std::fs::read_to_string(data_root(w.dir.path()).join("sessions").join(&w.sid).join("frames.jsonl")).unwrap();
    let line = raw.lines().find(|l| l.contains(CONTINUE_TEXT)).unwrap();
    let v: serde_json::Value = serde_json::from_str(line).unwrap();
    assert_eq!((v["type"].as_str(), v["continue"].as_bool()), (Some("user"), Some(true)), "{line}");
    assert!(raw.contains("\"maxSteps\":2"), "第二次的步数上限是 2");

    // 不传就是 80 步
    let before = w.mock.count();
    let h = w.engine.continue_turn(w.sid.clone(), None).unwrap();
    wait_handle(&h);
    assert_eq!(w.mock.count() - before, 80, "默认 80 步");
    let raw = std::fs::read_to_string(data_root(w.dir.path()).join("sessions").join(&w.sid).join("frames.jsonl")).unwrap();
    assert!(raw.contains("\"maxSteps\":80"));

    // 传 0：不封顶（安全上限 500），能开回合；这里模型直接答完
    w.mode.store(TEXT, Ordering::SeqCst);
    let h = w.engine.continue_turn(w.sid.clone(), Some(0)).unwrap();
    wait_handle(&h);
    assert_eq!(fs_last_assistant(&w), "好");
    let s = run_turn(&w, &w.sid, input("再来", Some(0)));
    assert_eq!(s.outcome, TurnOutcome::Completed);

    // 回合在跑：Busy(TURN_ACTIVE)
    w.mode.store(HANG, Ordering::SeqCst);
    let q = TurnEventQueue::new();
    let running = w.engine.start_turn(w.sid.clone(), input("等等", None), q.clone().observer()).unwrap();
    assert!(matches!(w.engine.continue_turn(w.sid.clone(), None), Err(SoulError::Busy { code, .. }) if code == "TURN_ACTIVE"));
    running.cancel();
    assert_eq!(finished(&w.rt, &q).outcome, TurnOutcome::Cancelled);
    drop(running);

    // 整体只读（单写锁被别人占着）
    let ro = read_only_engine(w);
    assert!(matches!(ro.engine.continue_turn(ro.sid.clone(), None), Err(SoulError::ReadOnly { .. })));
}

/// 行为监督（H-01，默认开）经 FFI 的整条路：没进展时提前停，回合以 LoopFused 结束，不跑满 80 步。
/// - 模糊错误循环：每步列一个不存在的目录（参数都不同，死循环守卫不认）→ 第 3、6 步轻推，第 9 步停；
/// - 无进展：交替列「.」和「./」，结果都见过 → 第 10、18 步轻推，第 26 步停。
#[test]
fn watchdog_stops_turns_without_progress() {
    let w = world();
    for (mode, signal, steps, nudge_steps) in [(FAILING, "error_loop", 9u64, [3u64, 6]), (SAME_RESULT, "no_progress", 26, [10, 18])] {
        w.mode.store(mode, Ordering::SeqCst);
        let sid = w.engine.create_session(Some(format!("监督 {signal}"))).unwrap().session_id;
        let before = w.mock.count();
        let s = run_turn(&w, &sid, input("一直列目录", None));
        assert_eq!(s.outcome, TurnOutcome::LoopFused, "{signal}：{s:?}");
        assert_eq!(w.mock.count() - before, steps as usize, "{signal}：提前停，没跑满 80 步");
        let raw = std::fs::read_to_string(data_root(w.dir.path()).join("sessions").join(&sid).join("frames.jsonl")).unwrap();
        let events: Vec<serde_json::Value> = raw
            .lines()
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
            .filter(|v| v["type"] == "event" && v["kind"].as_str().is_some_and(|k| k.starts_with("watchdog")))
            .collect();
        let kinds: Vec<&str> = events.iter().map(|e| e["kind"].as_str().unwrap_or("")).collect();
        assert_eq!(kinds, ["watchdog-nudge", "watchdog-nudge", "watchdog-break"], "{signal}");
        assert!(events.iter().all(|e| e["signal"] == signal), "{signal}：{events:?}");
        let at: Vec<u64> = events[..2].iter().map(|e| e["step"].as_u64().unwrap()).collect();
        assert_eq!(at, nudge_steps, "{signal}");
        assert_eq!(events[2]["step"].as_u64(), Some(steps), "{signal}");
        // FFI 19：体征里看得到这一回合的监督数字
        let wd = w.engine.context_stats(sid.clone()).watchdog.expect("体征里有监督");
        assert_eq!((wd.nudge_count, wd.max_nudges, wd.last_signal.as_deref()), (2, 2, Some(signal)), "{wd:?}");
    }
    // 设置里关掉监督：内核照办，设置读回来也是关
    let mut hs = w.engine.huanqi_settings();
    assert!(hs.watchdog_enabled, "默认开");
    hs.watchdog_enabled = false;
    w.engine.set_huanqi_settings(hs).unwrap();
    assert!(!w.engine.huanqi_settings().watchdog_enabled);
}

/// FFI 19 时间旅行（§1.19 A）：书签、对比、两步回溯（令牌不对 / 中间又说了话都拒）、撤销；
/// 回溯以后模型看不见被跳过的那段，`frames()` 照样翻得到（标灰），还有一条回溯分隔帧。
#[test]
fn checkpoint_time_travel() {
    let w = world();
    let sid = w.sid.clone();
    let last_body_text = |w: &World| w.mock.bodies().last().map(|b| b["messages"].to_string()).unwrap_or_default();
    run_turn(&w, &sid, input("第一轮 暗号甲", None));
    let bm = w.engine.create_checkpoint(sid.clone(), Some("第一轮结束".into())).unwrap();
    assert_eq!((bm.kind.as_str(), bm.label.as_str(), bm.current, bm.frame_count), ("bookmark", "第一轮结束", true, 2));
    run_turn(&w, &sid, input("第二轮 暗号乙", None));
    let d = w.engine.checkpoint_diff(sid.clone(), bm.checkpoint_id.clone(), "current".into()).unwrap();
    assert_eq!((d.delta_frames, d.added_kinds.get("user").copied()), (2, Some(1)));
    assert!(d.added_previews.iter().any(|p| p.preview.contains("暗号乙")));

    // 令牌不对
    assert_eq!(invalid_field(w.engine.rewind_to_checkpoint(sid.clone(), bm.checkpoint_id.clone(), "rw_nope".into())), "confirmToken");
    // 预览以后又说了话：令牌作废
    let stale = w.engine.rewind_preview(sid.clone(), bm.checkpoint_id.clone()).unwrap();
    assert_eq!(stale.hidden_frames, 2);
    run_turn(&w, &sid, input("插一句", None));
    assert!(matches!(w.engine.rewind_to_checkpoint(sid.clone(), bm.checkpoint_id.clone(), stale.confirm_token), Err(SoulError::Gate { code, .. }) if code == "REWIND_STALE"));

    let pv = w.engine.rewind_preview(sid.clone(), bm.checkpoint_id.clone()).unwrap();
    assert_eq!((pv.hidden_frames, pv.expires_in_sec), (4, 120));
    let r = w.engine.rewind_to_checkpoint(sid.clone(), bm.checkpoint_id.clone(), pv.confirm_token.clone()).unwrap();
    assert_eq!(r.active_frame_count, 2);
    assert!(w.engine.rewind_to_checkpoint(sid.clone(), bm.checkpoint_id.clone(), pv.confirm_token).is_err(), "令牌只能用一次");
    let fs = frames(&w, &sid);
    let mark = fs.iter().find(|f| f.kind == "rewind").and_then(|f| f.rewind.clone()).expect("有回溯分隔帧");
    assert_eq!((mark.target_checkpoint_id.as_str(), mark.label.as_str(), mark.hidden_frames), (bm.checkpoint_id.as_str(), "第一轮结束", 4));
    assert!(fs.iter().filter(|f| f.text.contains("暗号乙")).all(|f| f.rewound_away), "被跳过的帧还在，标灰");
    assert!(fs.iter().filter(|f| f.text.contains("暗号甲")).all(|f| !f.rewound_away));
    assert!(!fs.iter().any(|f| f.sub_kind.as_deref() == Some("checkpoint-control")), "书签控制帧不进对话");

    // 回溯以后的回合：模型看不见被跳过的那段
    run_turn(&w, &sid, input("第三轮", None));
    let body = last_body_text(&w);
    assert!(body.contains("暗号甲") && !body.contains("暗号乙") && !body.contains("插一句"), "{body}");
    let tl = w.engine.checkpoints(sid.clone()).unwrap();
    assert_eq!(tl.iter().filter(|c| c.current).count(), 1);
    assert!(tl.iter().any(|c| c.kind == "safety" && c.checkpoint_id == r.safety_checkpoint_id));

    // 撤销：回溯到保护书签，被跳过的那段回来；回溯以后说的「第三轮」被跳过
    let undo = w.engine.rewind_preview(sid.clone(), r.safety_checkpoint_id.clone()).unwrap();
    w.engine.rewind_to_checkpoint(sid.clone(), r.safety_checkpoint_id.clone(), undo.confirm_token).unwrap();
    run_turn(&w, &sid, input("第四轮", None));
    let body = last_body_text(&w);
    assert!(body.contains("暗号乙") && body.contains("插一句") && !body.contains("第三轮"), "{body}");
}

/// 关掉 world 的引擎，让「另一个进程」占住单写锁，再以整体只读方式打开。
struct ReadOnlyWorld {
    engine: Arc<SoulEngine>,
    sid: String,
    _lock: soul_core::fsx::SingleWriterLock,
    _dir: tempfile::TempDir,
}

fn read_only_engine(w: World) -> ReadOnlyWorld {
    let World { engine, dir, sid, rt, mock, .. } = w;
    drop(engine);
    drop((mock, rt));
    let lock = soul_core::fsx::SingleWriterLock::acquire(&data_root(dir.path()).join(".lock"), "另一个进程", "t").unwrap();
    let (engine, _e) = open(dir.path(), true);
    assert!(engine.read_only_state().is_some());
    ReadOnlyWorld { engine, sid, _lock: lock, _dir: dir }
}

fn fs_last_assistant(w: &World) -> String {
    frames(w, &w.sid).into_iter().rev().find(|f| f.kind == "assistant").map(|f| f.text).unwrap_or_default()
}

/// FrameView.reasoning：assistant 帧存了思考就给出来，别的帧没有。
#[test]
fn frame_view_carries_reasoning() {
    let w = world();
    assert_eq!(run_turn(&w, &w.sid, input("在吗", None)).outcome, TurnOutcome::Completed);
    let fs = frames(&w, &w.sid);
    let a = fs.iter().find(|f| f.kind == "assistant").unwrap();
    assert_eq!((a.text.as_str(), a.reasoning.as_deref()), ("好", Some("先想一想")));
    assert!(fs.iter().filter(|f| f.kind != "assistant").all(|f| f.reasoning.is_none()));
}

/// 会话级模型：校验、落在会话目录、列会话时带上、这个会话的请求走它、窗口和看图门禁按它算、跟着归档和删除走。
#[test]
fn session_model_routes_requests() {
    let w = world();
    let mode_b = Arc::new(AtomicU8::new(TEXT));
    let mb = mode_b.clone();
    let mock_b = w.rt.block_on(mock::start(move |_: &Captured, seq| reply_for(mb.load(Ordering::SeqCst), seq)));
    w.engine.save_provider(provider("mock-b", &mock_b.url, "model-b")).unwrap();
    // 远端、没 key 的供应商
    w.engine.save_provider(provider("remote-nokey", "https://relay.example", "r1")).unwrap();
    let e = &w.engine;
    let sel_b = ModelSelection { provider: "mock-b".into(), model: "model-b".into(), reasoning_effort: Some("high".into()) };

    assert!(matches!(
        e.set_session_model(w.sid.clone(), Some(ModelSelection { provider: "remote-nokey".into(), model: "r1".into(), reasoning_effort: None })),
        Err(SoulError::NotConfigured { code, .. }) if code == "PROVIDER_UNCONFIGURED"
    ));
    assert_eq!(invalid_field(e.set_session_model(w.sid.clone(), Some(ModelSelection { reasoning_effort: Some("turbo".into()), ..sel_b.clone() }))), "reasoningEffort");
    assert!(matches!(e.set_session_model("s_0123456789abcdef".into(), Some(sel_b.clone())), Err(SoulError::NotFound { .. })));
    assert!(matches!(e.session_model("s_0123456789abcdef".into()), Err(SoulError::NotFound { .. })));
    assert_eq!(e.session_model(w.sid.clone()).unwrap(), None, "没设就是跟随全局");

    e.set_session_model(w.sid.clone(), Some(sel_b.clone())).unwrap();
    assert_eq!(e.session_model(w.sid.clone()).unwrap(), Some(sel_b.clone()));
    let model_file = data_root(w.dir.path()).join("sessions").join(&w.sid).join("model.json");
    assert!(model_file.is_file());
    let listed = e.list_sessions(SessionFilter::default());
    assert_eq!(listed.iter().find(|s| s.session_id == w.sid).unwrap().model, Some(sel_b.clone()));

    // 这个会话的请求走 B，带它的挡位；另一个会话照旧走全局的 A
    assert_eq!(run_turn(&w, &w.sid, input("走 B", None)).outcome, TurnOutcome::Completed);
    assert_eq!((w.mock.count(), mock_b.count()), (0, 1));
    let body = &mock_b.bodies()[0];
    assert_eq!((body["model"].as_str(), body["reasoning_effort"].as_str()), (Some("model-b"), Some("high")));
    let other = e.create_session(Some("跟随全局".into())).unwrap().session_id;
    assert_eq!(run_turn(&w, &other, input("走 A", None)).outcome, TurnOutcome::Completed);
    assert_eq!((w.mock.count(), mock_b.count()), (1, 1));
    assert_eq!(e.context_vitals(w.sid.clone()).unwrap().provider, "mock-b", "水位按会话级模型算");
    assert_eq!(e.context_vitals(other.clone()).unwrap().provider, "mock-a");

    // 看图门禁按会话级模型：全局模型打开了图片识别，会话级模型没有
    let mut ov = blank_override("mock-a", "model-a");
    ov.supports_vision = Some(true);
    e.set_model_override(ov).unwrap();
    let img = || vec![ImageInput { media_type: "image/png".into(), bytes: png() }];
    let r = e.start_turn(w.sid.clone(), UserInput { text: "看图".into(), images: img(), max_steps: None }, TurnEventQueue::new().observer());
    assert!(matches!(r, Err(SoulError::Invalid { code, .. }) if code == "MODEL_NO_VISION"));
    let s = run_turn(&w, &other, UserInput { text: "看图".into(), images: img(), max_steps: None });
    assert_eq!(s.outcome, TurnOutcome::Completed, "跟随全局的会话可以发图");

    // 恢复跟随全局
    e.set_session_model(w.sid.clone(), None).unwrap();
    assert!(!model_file.exists());
    e.set_session_model(w.sid.clone(), None).unwrap();
    assert_eq!(run_turn(&w, &w.sid, input("回到 A", None)).outcome, TurnOutcome::Completed);
    assert_eq!((w.mock.count(), mock_b.count()), (3, 1));

    // 跟着归档、删除走；文件登记在权威源表里
    e.set_session_model(w.sid.clone(), Some(sel_b.clone())).unwrap();
    assert!(soul_core::authority::scan_unregistered(&data_root(w.dir.path())).unwrap().iter().all(|f| !f.ends_with("model.json")));
    e.archive_session(w.sid.clone()).unwrap();
    assert!(data_root(w.dir.path()).join("sessions-archive").join(&w.sid).join("model.json").is_file());
    assert_eq!(e.session_model(w.sid.clone()).unwrap(), Some(sel_b.clone()));
    let archived = e.list_sessions(SessionFilter { archived: true });
    assert_eq!(archived.iter().find(|s| s.session_id == w.sid).unwrap().model, Some(sel_b.clone()));
    assert!(soul_core::authority::scan_unregistered(&data_root(w.dir.path())).unwrap().iter().all(|f| !f.ends_with("model.json")));
    e.restore_session(w.sid.clone()).unwrap();
    e.delete_session(w.sid.clone(), DeleteConfirm { session_id: w.sid.clone() }).unwrap();
    assert!(matches!(e.session_model(w.sid.clone()), Err(SoulError::NotFound { .. })));
    e.set_session_model(other.clone(), Some(sel_b.clone())).unwrap();
    drop(mock_b);

    // 整体只读：拒写，照样能读
    let ro = read_only_engine(World { sid: other.clone(), ..w });
    assert!(matches!(ro.engine.set_session_model(other.clone(), None), Err(SoulError::ReadOnly { .. })));
    assert_eq!(ro.engine.session_model(other).unwrap(), Some(sel_b));
}

fn blank_override(provider: &str, model: &str) -> ModelOverride {
    ModelOverride {
        provider: provider.into(),
        model: model.into(),
        context_window: None,
        max_output_tokens: None,
        supports_vision: None,
        supports_reasoning: None,
        reasoning_efforts: None,
        default_reasoning_effort: None,
        disable_thinking_compat: None,
    }
}

fn png() -> Vec<u8> {
    let mut v = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    v.extend_from_slice(b"fake-png-body-for-test");
    v
}

/// 换气设置新字段：默认值、逐项越界点名、`contextMaxTokens = 0` 只按窗口算、落盘与重开、老文件和坏值宽松回落、
/// 设置里的 `maxSteps` 真的管住回合。
#[test]
fn huanqi_settings_new_fields() {
    let w = world();
    let e = &w.engine;
    let d = e.huanqi_settings();
    // 预算比例默认 0.90（电脑端 v2.6.1 起；使用者 12-10 拍板跟进），上限仍是 40000
    assert_eq!((d.max_steps, d.loop_repeat_limit, d.parallel_read_only, d.budget_ratio), (120, 4, true, 0.90));
    assert_eq!(d.context_max_tokens, 40_000);
    assert!(d.checkpoint_model_fill && d.checkpoint_keep_relational && d.stall_detect && d.recall_enabled);
    assert_eq!((d.stall_threshold, d.containment_min), (3, 0.85));
    assert_eq!((d.recall_min_score, d.recall_dwell_turns, d.recall_cooldown_turns), (0.60, 2, 4));

    let bad: Vec<(HuanqiSettings, &str)> = vec![
        (HuanqiSettings { max_steps: 501, ..d.clone() }, "maxSteps"),
        (HuanqiSettings { loop_repeat_limit: 1, ..d.clone() }, "loopRepeatLimit"),
        (HuanqiSettings { loop_repeat_limit: 51, ..d.clone() }, "loopRepeatLimit"),
        (HuanqiSettings { budget_ratio: 0.39, ..d.clone() }, "budgetRatio"),
        (HuanqiSettings { budget_ratio: f64::NAN, ..d.clone() }, "budgetRatio"),
        (HuanqiSettings { stall_threshold: 0, ..d.clone() }, "stallThreshold"),
        (HuanqiSettings { stall_threshold: 51, ..d.clone() }, "stallThreshold"),
        (HuanqiSettings { containment_min: 0.49, ..d.clone() }, "containmentMin"),
        (HuanqiSettings { containment_min: 1.0, ..d.clone() }, "containmentMin"),
        (HuanqiSettings { recall_min_score: 0.33, ..d.clone() }, "recallMinScore"),
        (HuanqiSettings { recall_min_score: 1.01, ..d.clone() }, "recallMinScore"),
        (HuanqiSettings { recall_dwell_turns: 0, ..d.clone() }, "recallDwellTurns"),
        (HuanqiSettings { recall_dwell_turns: 11, ..d.clone() }, "recallDwellTurns"),
        (HuanqiSettings { recall_cooldown_turns: 51, ..d.clone() }, "recallCooldownTurns"),
        (HuanqiSettings { context_max_tokens: 1999, ..d.clone() }, "contextMaxTokens"),
    ];
    for (s, field) in bad {
        assert_eq!(invalid_field(e.set_huanqi_settings(s)), field);
    }
    assert_eq!(e.huanqi_settings(), d, "整包拒绝：一项都没改");

    // contextMaxTokens = 0：只按模型窗口算
    let want = HuanqiSettings {
        context_max_tokens: 0,
        max_steps: 0,
        loop_repeat_limit: 50,
        parallel_read_only: false,
        budget_ratio: 0.95,
        checkpoint_model_fill: false,
        checkpoint_keep_relational: false,
        stall_detect: false,
        stall_threshold: 50,
        containment_min: 0.5,
        recall_enabled: false,
        recall_min_score: 1.0,
        recall_dwell_turns: 10,
        recall_cooldown_turns: 0,
        ..d.clone()
    };
    assert_eq!(e.set_huanqi_settings(want.clone()).unwrap(), want);
    let p = e.model_profile("mock-a".into(), "model-a".into()).unwrap();
    // 界面上的预算和回合循环同一个口径：比例取刚设的 budgetRatio（0.95）
    assert_eq!(
        p.budget_tokens,
        soul_core::agent::window::effective_budget_with(p.context_window, u64::from(p.max_output_tokens), 0, 0.95),
        "不封顶时只按窗口算，比例用设置里的 budgetRatio"
    );
    let text = std::fs::read_to_string(data_root(w.dir.path()).join("config/harness.json")).unwrap();
    for k in ["\"maxSteps\": 0", "\"loopRepeatLimit\": 50", "\"parallelReadOnly\": false", "\"budgetRatio\": 0.95", "\"contextMaxTokens\": 0", "\"recallCooldownTurns\": 0", "\"budgetRev\": 2"] {
        assert!(text.contains(k), "{k} 不在 {text}");
    }

    // 设置里的步数上限管住回合；同时显式存一个旧默认的比例 0.80，重开以后不能被迁移成 0.90（文件里有 budgetRev）
    e.set_huanqi_settings(HuanqiSettings { max_steps: 2, budget_ratio: 0.80, ..d.clone() }).unwrap();
    w.mode.store(TOOLS, Ordering::SeqCst);
    let s = run_turn(&w, &w.sid, input("一直列", None));
    assert_eq!((s.outcome, s.steps), (TurnOutcome::StepLimit, 2));
    let s = run_turn(&w, &w.sid, input("这回只走一步", Some(1)));
    assert_eq!((s.outcome, s.steps), (TurnOutcome::StepLimit, 1), "本回合的步数上限覆盖设置");
    w.mode.store(TEXT, Ordering::SeqCst);

    // 重开还在
    let dir = w.dir.path().to_path_buf();
    let World { engine, rt, mock, .. } = w;
    drop(engine);
    let (e, _ev) = open(&dir, true);
    assert_eq!((e.huanqi_settings().max_steps, e.huanqi_settings().budget_ratio), (2, 0.80), "新口径下显式存的 0.80 照原样");
    drop(e);

    // 旧口径的文件（没有 budgetRev）：比例和上限都是旧默认 → 比例迁到 0.90、上限不动；用户改过的照原样
    let file = data_root(&dir).join("config/harness.json");
    std::fs::write(&file, br#"{"budgetRatio": 0.8, "contextMaxTokens": 40000, "keepTailFrames": 8}"#).unwrap();
    let (e, _ev) = open(&dir, true);
    let s = e.huanqi_settings();
    assert_eq!((s.budget_ratio, s.context_max_tokens, s.keep_tail_frames), (0.90, 40_000, 8));
    drop(e);
    std::fs::write(&file, br#"{"budgetRatio": 0.8, "contextMaxTokens": 60000}"#).unwrap();
    let (e, _ev) = open(&dir, true);
    assert_eq!((e.huanqi_settings().budget_ratio, e.huanqi_settings().context_max_tokens), (0.80, 60_000), "上限改过就不迁移");
    drop(e);

    // 老文件（没有新键）：新字段用默认值
    let file = data_root(&dir).join("config/harness.json");
    std::fs::write(&file, br#"{"contextMaxTokens": 20000, "turnFold": false}"#).unwrap();
    let (e, _ev) = open(&dir, true);
    let s = e.huanqi_settings();
    assert_eq!((s.context_max_tokens, s.turn_fold), (20_000, false));
    assert_eq!(HuanqiSettings { context_max_tokens: 20_000, turn_fold: false, ..HuanqiSettings::default() }, s);
    drop(e);

    // 坏值宽松回落：越界、类型不对、和已收下的冲突的键按默认值，其余照用
    std::fs::write(&file, br#"{"contextMaxTokens": 20000, "maxSteps": 9999, "loopRepeatLimit": "x", "stallThreshold": 7, "watermarkWarn": 0.7, "bogus": 1}"#).unwrap();
    let (e, _ev) = open(&dir, true);
    let s = e.huanqi_settings();
    assert_eq!((s.context_max_tokens, s.max_steps, s.loop_repeat_limit, s.stall_threshold), (20_000, 120, 4, 7));
    assert_eq!(s.watermark_warn, 0.45, "比 alert 还大的 warn 回落默认值");
    drop((e, rt, mock));
}

/// 系统提示预览：拼法同回合（persona + manual + index，包尾带本轮时空），不发请求、不写盘。
#[test]
fn system_prompt_preview_is_read_only() {
    let dir = tempfile::tempdir().unwrap();
    let (e, _ev) = open(dir.path(), true);
    let sid = e.create_session(None).unwrap().session_id;
    let root = data_root(dir.path());
    let before = snapshot(&root);
    let p = e.system_prompt_preview(sid.clone()).unwrap();
    assert!(p.persona.contains("记忆账本"), "persona 末尾告诉模型账本叫什么：{}", p.persona);
    assert!(p.manual.contains("可用工具"), "{}", p.manual);
    assert!(p.tail.starts_with("<runtime_tail>") && p.tail.trim_end().ends_with("</runtime_tail>"), "{}", p.tail);
    assert!(p.tail.contains(&sid) && p.tail.contains("本轮时空与运行态"), "{}", p.tail);
    assert!(p.approx_tokens > 0);
    assert_eq!(snapshot(&root), before, "一个字节都没写");
    assert!(matches!(e.system_prompt_preview("s_0123456789abcdef".into()), Err(SoulError::NotFound { .. })));
    // 改了账本名，预览马上跟着变（和回合开头一样现读）
    e.set_ledger_name("小本子".into()).unwrap();
    assert!(e.system_prompt_preview(sid).unwrap().persona.contains("小本子"));
}

/// VITAL 新字段：索引规模与提交时间、停滞与主动想起的计数。
#[test]
fn vitals_index_fields() {
    let dir = tempfile::tempdir().unwrap();
    let (e, _ev) = open(dir.path(), true);
    let v = e.vitals(None);
    assert_eq!((v.index_units, v.index_updated_at.clone(), v.stall_breaks, v.recall_pushes), (0, None, 0, 0));
    let paths = soul_core::paths::Paths::new(data_root(dir.path()), dir.path().join("cache")).unwrap();
    let sessions = soul_core::session::SessionStore::new(paths.clone());
    soul_core::echo::ngram::update(&paths, &sessions).unwrap();
    let meta = soul_core::echo::ngram::load_meta(&paths);
    let want: u64 = meta.sources.values().flat_map(|s| s.shards.iter()).map(|s| s.units).sum();
    let v = e.vitals(None);
    assert!(want > 0, "首装种子和书房至少有几条");
    assert_eq!(v.index_units, want);
    let at = v.index_updated_at.expect("建过索引就有时间");
    assert!(chrono::DateTime::parse_from_rfc3339(&at).is_ok(), "{at}");
}

/// 换气记录：跨会话（含归档区）扫事件帧，映射成契约里的 kind，按时间倒序；熔断后的隔离压缩不单列。
#[test]
fn huanqi_history_across_sessions() {
    let w = world();
    for i in 0..8 {
        assert_eq!(run_turn(&w, &w.sid, input(&format!("第 {i} 句"), None)).outcome, TurnOutcome::Completed);
    }
    assert!(w.rt.block_on(w.engine.compact_session(w.sid.clone(), false)).unwrap().compacted);
    let other = w.engine.create_session(Some("要归档的".into())).unwrap().session_id;
    let first = w.rt.block_on(w.engine.huanqi_history(10));
    assert_eq!(first.iter().map(|r| r.kind.as_str()).collect::<Vec<_>>(), ["manual"]);
    let sid = w.sid.clone();
    let dir = w.dir.path().to_path_buf();
    let World { engine, rt, mock, dir: _keep, .. } = w;
    drop(engine);

    // 引擎关着的时候直接往会话里追加几条事件帧（模拟回合里落的熔断、停滞、换模型压缩）
    let paths = soul_core::paths::Paths::new(data_root(&dir), dir.join("cache")).unwrap();
    let store = soul_core::session::SessionStore::new(paths);
    let ev = |sid: &str, v: serde_json::Value| {
        store.append(sid, soul_core::session::FrameType::Event, v.as_object().cloned().unwrap()).unwrap();
        std::thread::sleep(Duration::from_millis(3));
    };
    ev(&sid, json!({"kind": "huanqi-break", "step": 3, "reason": "窗口复读"}));
    ev(&sid, json!({"kind": "huanqi-native-compact", "reason": "huanqi-break", "text": "熔断后的隔离压缩"}));
    ev(&sid, json!({"kind": "turn-aborted", "step": 1}));
    ev(&sid, json!({"kind": "huanqi-stall", "step": 4, "text": "连续停滞 3 次"}));
    ev(&sid, json!({"kind": "huanqi-stall-retry", "step": 5}));
    ev(&other, json!({"kind": "huanqi-native-compact", "reason": "overflow-400", "savedTokens": 1200}));
    ev(&other, json!({"kind": "huanqi-native-compact", "reason": "model-switch"}));
    ev(&other, json!({"kind": "huanqi-decl-warn", "step": 2}));

    let (e, _ev) = open(&dir, true);
    e.archive_session(other.clone()).unwrap();
    let h: Vec<HuanqiRecord> = rt.block_on(e.huanqi_history(100));
    let kinds: Vec<&str> = h.iter().map(|r| r.kind.as_str()).collect();
    assert_eq!(kinds, ["decl", "model-switch", "overflow", "stall-retry", "stall", "guard-break", "manual"], "{h:?}");
    assert!(h.windows(2).all(|p| p[0].t >= p[1].t), "时间倒序");
    assert_eq!(h[0].session_id, other, "归档区的会话也算");
    assert!(h.iter().find(|r| r.kind == "guard-break").unwrap().detail.contains("窗口复读"));
    assert_eq!(h.iter().find(|r| r.kind == "stall").unwrap().detail, "连续停滞 3 次");
    assert!(h.iter().all(|r| chrono::DateTime::parse_from_rfc3339(&r.t).is_ok()));
    let two = rt.block_on(e.huanqi_history(2));
    assert_eq!(two, h[..2].to_vec(), "limit 截断");
    assert_eq!(rt.block_on(e.huanqi_history(0)).len(), 1, "limit 夹到至少 1");
    drop((e, mock));
}

/// 供应商的温度和鉴权写法（契约 §1.17 G）：校验、落盘、`ProviderView` 给出来、请求里真的用上。
#[test]
fn provider_temperature_and_auth_style() {
    const KEY: &str = "fake-EXAMPLE-key-0001/+";
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let srv = rt.block_on(mock::start(|_, _| mock::sse_text(&["好"])));
    let dir = tempfile::tempdir().unwrap();
    let (e, _ev) = open(dir.path(), true);
    let base = |t: Option<f64>, a: Option<&str>| ProviderInput { temperature: t, auth_style: a.map(str::to_string), api_key: Some(KEY.into()), ..provider("q-relay", &srv.url, "m") };
    assert_eq!(invalid_field(e.save_provider(base(Some(2.5), None))), "temperature");
    assert_eq!(invalid_field(e.save_provider(base(Some(-0.1), None))), "temperature");
    assert_eq!(invalid_field(e.save_provider(base(None, Some("cookie")))), "authStyle");
    let v = e.save_provider(base(Some(1.1), Some(" QUERY "))).unwrap();
    assert_eq!((v.temperature, v.auth_style.as_str()), (Some(1.1), "query"));
    let preset = e.providers().into_iter().find(|p| p.id == "deepseek-official").unwrap();
    assert_eq!((preset.temperature, preset.auth_style.as_str()), (None, "auto"), "没配的是 auto、温度空");
    let text = std::fs::read_to_string(data_root(dir.path()).join("config/providers.json")).unwrap();
    assert!(text.contains("\"temperature\": 1.1") && text.contains("\"authStyle\": \"query\"") && !text.contains("EXAMPLE-key"), "{text}");

    e.select_model(ModelSelection { provider: "q-relay".into(), model: "m".into(), reasoning_effort: None }).unwrap();
    let sid = e.create_session(None).unwrap().session_id;
    let q = TurnEventQueue::new();
    e.start_turn(sid, input("在吗", None), q.clone().observer()).unwrap();
    assert_eq!(finished(&rt, &q).outcome, TurnOutcome::Completed);
    let req = &srv.captured()[0];
    assert!(req.path.ends_with("/chat/completions?key=fake-EXAMPLE-key-0001%2F%2B"), "{}", req.path);
    assert_eq!((req.header("authorization"), req.header("x-api-key")), (None, None), "query 写法不带鉴权头");
    assert_eq!(req.json()["temperature"].as_f64(), Some(1.1));

    // auto 存成不填；重开还在
    let v = e.save_provider(base(None, Some("auto"))).unwrap();
    assert_eq!((v.temperature, v.auth_style.as_str()), (None, "auto"));
    drop(e);
    let (e, _ev) = open(dir.path(), true);
    let v = e.providers().into_iter().find(|p| p.id == "q-relay").unwrap();
    assert_eq!((v.temperature, v.auth_style.as_str()), (None, "auto"));
}
