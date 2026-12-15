//! T-36 soul_compact：模型在回合里调 soul_compact，工具只登记；回合结束后运行时（turns.rs 的 run_post_turn）
//! 用规则压缩当前会话，写出检查点帧。

mod common;
#[path = "../../soul-llm/tests/mock/mod.rs"]
mod mock;

use std::time::{Duration, Instant};

use common::*;
use mock::Reply;
use serde_json::json;
use soul_ffi::*;

/// 一段带工具调用的 openai 流。
fn sse_tool(id: &str, name: &str, args: serde_json::Value) -> Reply {
    let delta = json!({"choices": [{"index": 0, "delta": {"tool_calls": [{"index": 0, "id": id, "type": "function", "function": {"name": name, "arguments": args.to_string()}}]}}]});
    Reply::Sse { chunks: vec![format!("data: {delta}\n\n"), "data: [DONE]\n\n".into()], delay: Duration::ZERO }
}

/// 开一个回合并等它结束。
fn run_turn(rt: &tokio::runtime::Runtime, engine: &SoulEngine, sid: &str, text: &str) -> TurnSummary {
    let q = TurnEventQueue::new();
    engine.start_turn(sid.into(), UserInput { text: text.into(), images: vec![], max_steps: None }, q.clone().observer()).unwrap();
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

fn summaries(engine: &SoulEngine, sid: &str) -> Vec<FrameView> {
    engine.frames(sid.into(), None, 200).unwrap().frames.into_iter().filter(|f| f.kind == "summary").collect()
}

#[test]
fn soul_compact_registers_in_turn_and_compacts_after_it() {
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    // 前 8 个请求是普通回合；第 9 个请求模型调 soul_compact，之后收尾
    let srv = rt.block_on(mock::start(|_, seq| match seq {
        0..8 => mock::sse_text(&["嗯，记下了。"]),
        8 => sse_tool("c1", "soul_compact", json!({})),
        _ => mock::sse_text(&["好了"]),
    }));
    let dir = tempfile::tempdir().unwrap();
    let (engine, _e) = open(dir.path(), true);
    engine
        .save_provider(ProviderInput {
            id: "mock-local".into(),
            name: "本机模拟".into(),
            protocol: "openai".into(),
            base_url: format!("{}/v1", srv.url),
            model: Some("mock-model".into()),
            models: None,
            api_key: None,
            temperature: None,
            auth_style: None,
            context_window: None,
        })
        .unwrap();
    engine.select_model(ModelSelection { provider: "mock-local".into(), model: "mock-model".into(), reasoning_effort: None }).unwrap();
    let sid = engine.create_session(Some("回合后压缩".into())).unwrap().session_id;
    for i in 0..8 {
        assert_eq!(run_turn(&rt, &engine, &sid, &format!("第 {i} 句：今天聊了模块 A 的日志。")).outcome, TurnOutcome::Completed);
    }
    assert!(summaries(&engine, &sid).is_empty(), "还没压过");

    let s = run_turn(&rt, &engine, &sid, "上下文有点长了，压一下");
    assert_eq!(s.outcome, TurnOutcome::Completed);
    let frames = engine.frames(sid.clone(), None, 200).unwrap().frames;
    let receipt = frames.iter().find(|f| f.kind == "tool_result").expect("soul_compact 的回执");
    assert!(receipt.text.contains("已登记"), "{}", receipt.text);

    // 压缩在回合收尾时跑（回合从表里移除之后、增量索引之前），这里等它写出检查点帧
    let deadline = Instant::now() + Duration::from_secs(20);
    let found = loop {
        let s = summaries(&engine, &sid);
        if !s.is_empty() {
            break s;
        }
        assert!(Instant::now() < deadline, "回合结束后 20 秒内没压缩");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(found.len(), 1, "只压一次");

    // 下一个回合照常能开（换气占用已经放开），也不会再压一次（登记取完即清）
    assert_eq!(run_turn(&rt, &engine, &sid, "继续").outcome, TurnOutcome::Completed);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(summaries(&engine, &sid).len(), 1, "登记取完即清，不会每个回合都压");
}
