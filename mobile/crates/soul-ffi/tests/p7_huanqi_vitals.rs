//! FFI 11（对齐电脑端 2.5.0 期 D）的合同测试：换气设置、VITAL、工具原文分页。契约见 `UI-CONTRACT.md` §1.12。

mod common;
#[path = "../../soul-llm/tests/mock/mod.rs"]
mod mock;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::*;
use mock::Reply;
use serde_json::json;
use soul_ffi::*;

struct Quiet;
impl TurnObserver for Quiet {
    fn on_state(&self, _: String, _: TurnState) -> Result<(), UiCallbackError> {
        Ok(())
    }
    fn on_text(&self, _: String, _: TextChunk) -> Result<(), UiCallbackError> {
        Ok(())
    }
    fn on_reasoning(&self, _: String, _: TextChunk) -> Result<(), UiCallbackError> {
        Ok(())
    }
    fn on_tool(&self, _: String, _: ToolEvent) -> Result<(), UiCallbackError> {
        Ok(())
    }
    fn on_ask_user(&self, _: String, _: AskUserRequest) -> Result<(), UiCallbackError> {
        Ok(())
    }
    fn on_approval(&self, _: String, _: ApprovalRequest) -> Result<(), UiCallbackError> {
        Ok(())
    }
    fn on_usage(&self, _: String, _: UsageView) -> Result<(), UiCallbackError> {
        Ok(())
    }
    fn on_memory_recall(&self, _: String, _: MemoryRecall) -> Result<(), UiCallbackError> {
        Ok(())
    }
    fn on_finished(&self, _: String, _: TurnSummary) -> Result<(), UiCallbackError> {
        Ok(())
    }
}

fn wait_idle(engine: &SoulEngine) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !engine.active_turns().is_empty() {
        assert!(Instant::now() < deadline, "回合 20 秒内没结束");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn invalid_field<T: std::fmt::Debug>(r: Result<T, SoulError>) -> String {
    match r {
        Err(SoulError::Invalid { field, .. }) => field,
        other => panic!("应当是 Invalid：{other:?}"),
    }
}

/// 默认值取电脑端 Core；越界整包拒绝并点名；写了落盘、重开还在；只读拒写。
#[test]
fn huanqi_settings_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    {
        let (engine, _e) = open(dir.path(), true);
        assert!(engine.info().ffi_api_version >= 11);
        let d = engine.huanqi_settings();
        assert_eq!((d.watermark_warn, d.watermark_alert, d.watermark_emergency), (0.45, 0.60, 0.80));
        assert_eq!((d.compact_watermark, d.compact_ratio, d.keep_tail_frames, d.context_max_tokens), (0.72, 0.5, 12, 40_000));
        assert!(d.auto_compact && d.turn_fold && d.process_guard);
        // 逐项越界
        assert_eq!(invalid_field(engine.set_huanqi_settings(HuanqiSettings { watermark_alert: 0.47, ..d.clone() })), "watermarkAlert");
        assert_eq!(invalid_field(engine.set_huanqi_settings(HuanqiSettings { watermark_emergency: 2.0, ..d.clone() })), "watermarkEmergency");
        assert_eq!(invalid_field(engine.set_huanqi_settings(HuanqiSettings { compact_ratio: 0.9, ..d.clone() })), "compactRatio");
        assert_eq!(invalid_field(engine.set_huanqi_settings(HuanqiSettings { keep_tail_frames: 1, ..d.clone() })), "keepTailFrames");
        assert_eq!(invalid_field(engine.set_huanqi_settings(HuanqiSettings { context_max_tokens: 100, ..d.clone() })), "contextMaxTokens");
        assert_eq!(invalid_field(engine.set_huanqi_settings(HuanqiSettings { compact_watermark: f64::NAN, ..d.clone() })), "compactWatermark");
        assert_eq!(engine.huanqi_settings(), d, "整包拒绝：一项都没改");
        // 写入
        let want = HuanqiSettings { context_max_tokens: 20_000, keep_tail_frames: 6, turn_fold: false, watermark_warn: 0.5, ..d.clone() };
        assert_eq!(engine.set_huanqi_settings(want.clone()).unwrap(), want);
        // 预算跟着上下文上限走
        assert_eq!(engine.model_profile("deepseek".into(), "deepseek-chat".into()).unwrap().budget_tokens, 20_000);
        let text = std::fs::read_to_string(data_root(dir.path()).join("config/harness.json")).unwrap();
        assert!(text.contains("\"contextMaxTokens\": 20000") && text.contains("\"turnFold\": false"), "{text}");
    }
    let (engine, _e) = open(dir.path(), true);
    assert_eq!(engine.huanqi_settings().context_max_tokens, 20_000, "重开还在");
    drop(engine);
    // 坏文件：按默认值打开，不让引擎打不开
    std::fs::write(data_root(dir.path()).join("config/harness.json"), b"{ not json").unwrap();
    let (engine, _e) = open(dir.path(), true);
    assert_eq!(engine.huanqi_settings(), HuanqiSettings::default());
    drop(engine);
    // 整体只读：拒写
    let root = data_root(dir.path());
    let _other = soul_core::fsx::SingleWriterLock::acquire(&root.join(".lock"), "另一个进程", "t").unwrap();
    let (ro, _e2) = open(dir.path(), true);
    assert!(matches!(ro.set_huanqi_settings(HuanqiSettings::default()), Err(SoulError::ReadOnly { .. })));
}

/// 一段带工具调用的 openai 流。
fn sse_tool(id: &str, name: &str, args: serde_json::Value) -> Reply {
    let delta = json!({"choices": [{"index": 0, "delta": {"tool_calls": [{"index": 0, "id": id, "type": "function", "function": {"name": name, "arguments": args.to_string()}}]}}]});
    Reply::Sse { chunks: vec![format!("data: {delta}\n\n"), "data: [DONE]\n\n".into()], delay: Duration::ZERO }
}

/// VITAL 聚合与工具原文分页。
#[test]
fn vitals_and_tool_log_slice() {
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let srv = rt.block_on(mock::start(|_, seq| if seq == 0 { sse_tool("c1", "list_dir", json!({"path": "."})) } else { mock::sse_text(&["好了"]) }));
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
    let sid = engine.create_session(Some("期 D".into())).unwrap().session_id;
    engine.start_turn(sid.clone(), UserInput { text: "看看目录".into(), images: vec![], max_steps: None }, Arc::new(Quiet)).unwrap();
    wait_idle(&engine);

    let v = engine.vitals(Some(sid.clone()));
    assert_eq!((v.sessions, v.archived_sessions, v.active_turns), (1, 0, 0));
    assert!(v.context.is_some() && v.huanqi == engine.huanqi_settings());
    assert_eq!((v.auto_compactions, v.manual_compactions, v.guard_breaks), (0, 0, 0));
    assert_eq!((v.last_doctor_at.clone(), v.doctor_failed), (None, 0), "还没体检过");
    assert!(engine.vitals(Some("s_nope".into())).context.is_none(), "会话不存在不抛");
    rt.block_on(engine.run_doctor(DoctorMode::Fast));
    assert!(engine.vitals(None).last_doctor_at.is_some());

    // 工具原文分页
    let page = engine.frames(sid.clone(), None, 50).unwrap();
    let call = page.frames.iter().find(|f| f.kind == "tool_call").unwrap().seq;
    let result = page.frames.iter().find(|f| f.kind == "tool_result").unwrap().seq;
    let a = engine.tool_log_slice(sid.clone(), call, 0, 16_000).unwrap();
    assert_eq!((a.kind.as_str(), a.tool_name.as_deref(), a.next_offset), ("tool_call", Some("list_dir"), None));
    assert!(a.text.contains("\"path\""));
    let full = engine.tool_log_slice(sid.clone(), result, 0, 16_000).unwrap();
    assert_eq!(full.kind, "tool_result");
    let n = full.total_chars;
    assert!(n >= 2, "{full:?}");
    let first = engine.tool_log_slice(sid.clone(), result, 0, 1).unwrap();
    assert_eq!((first.text.chars().count(), first.next_offset), (1, Some(1)));
    let rest = engine.tool_log_slice(sid.clone(), result, 1, 16_000).unwrap();
    assert_eq!(format!("{}{}", first.text, rest.text), full.text, "分页拼起来就是原文");
    assert_eq!(engine.tool_log_slice(sid.clone(), result, n + 5, 10).unwrap().text, "", "偏移超出夹到末尾");
    let user = page.frames.iter().find(|f| f.kind == "user").unwrap().seq;
    assert_eq!(invalid_field(engine.tool_log_slice(sid.clone(), user, 0, 10)), "seq");
    assert!(matches!(engine.tool_log_slice(sid.clone(), 9999, 0, 10), Err(SoulError::NotFound { .. })));
    assert!(matches!(engine.tool_log_slice("s_nope".into(), 1, 0, 10), Err(SoulError::NotFound { .. })));

    // 手动换气计数
    for i in 0..6 {
        engine.start_turn(sid.clone(), UserInput { text: format!("第 {i} 句"), images: vec![], max_steps: None }, Arc::new(Quiet)).unwrap();
        wait_idle(&engine);
    }
    assert!(rt.block_on(engine.compact_session(sid.clone(), false)).unwrap().compacted);
    assert_eq!(engine.vitals(None).manual_compactions, 1);
}

/// 自审修复：整体只读时，索引对不上（这里直接删掉）也只在内存里重建，数据根一个字节都不写。
#[test]
fn read_only_does_not_rebuild_index_on_disk() {
    let dir = tempfile::tempdir().unwrap();
    let sid = {
        let (engine, _e) = open(dir.path(), true);
        engine.create_session(Some("只读".into())).unwrap().session_id
    };
    let root = data_root(dir.path());
    let index = root.join("sessions").join(&sid).join("index.jsonl");
    std::fs::remove_file(&index).unwrap();
    let _other = soul_core::fsx::SingleWriterLock::acquire(&root.join(".lock"), "另一个进程", "t").unwrap();
    let before = snapshot(&root);
    let (ro, _e) = open(dir.path(), true);
    assert!(ro.list_sessions(SessionFilter::default()).iter().any(|s| s.session_id == sid));
    assert!(!ro.frames(sid.clone(), None, 10).unwrap().frames.is_empty(), "照样能翻页");
    let _ = ro.status();
    let _ = ro.pending_resolutions();
    assert!(!index.exists(), "没有把索引写回去");
    assert_eq!(snapshot(&root), before, "一个字节都没写");
}