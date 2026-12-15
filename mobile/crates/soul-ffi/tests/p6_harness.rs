//! FFI 8（对齐电脑端 2.5.0 期 A）的合同测试：逐模型配置、上下文水位、轮内思考回传。契约见 `UI-CONTRACT.md` §1.10。
//!
//! LLM 走真实的 soul-llm 客户端，对面是本机的模拟 SSE 服务器（本机地址免 key，不碰任何真实密钥、不联网）。

mod common;
#[path = "../../soul-llm/tests/mock/mod.rs"]
mod mock;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::*;
use mock::Reply;
use serde_json::{Value, json};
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
        assert!(Instant::now() < deadline, "回合 20 秒内没结束：{:?}", engine.active_turns());
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn blank(provider: &str, model: &str) -> ModelOverride {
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

fn invalid_field<T: std::fmt::Debug>(r: Result<T, SoulError>) -> String {
    match r {
        Err(SoulError::Invalid { field, .. }) => field,
        other => panic!("应当是 Invalid：{other:?}"),
    }
}

/// 覆写写进 providers.json、重开还在；越界整包拒绝并点名字段；清除后回到预设；只读时拒写。
#[test]
fn model_override_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    {
        let (engine, _e) = open(dir.path(), true);
        // 这一组接口在 FFI 9 加入（并行分支合并后顺延过一次）；具体号以 FFI_API_VERSION 为准，p0 已核对两者一致
        assert!(engine.info().ffi_api_version >= 9);
        // 预设命中：别名换成正式 id；默认 4096 输出；大窗口的预算被上限 40000 封住
        let p = engine.model_profile("deepseek".into(), "deepseek-chat".into()).unwrap();
        assert_eq!((p.provider.as_str(), p.window_source, p.max_output_tokens, p.budget_tokens), ("deepseek-official", WindowSource::Preset, 4096, 40_000));
        assert!(p.user_override.is_none() && !p.supports_vision);
        // 预设外的模型：默认 1M
        assert_eq!(engine.model_profile("deepseek".into(), "my-own-model".into()).unwrap().window_source, WindowSource::Default);
        // 参数不合规 / 供应商不存在
        assert_eq!(invalid_field(engine.model_profile("deepseek".into(), " ".into())), "model");
        assert!(matches!(engine.model_profile("nope".into(), "m".into()), Err(SoulError::NotFound { .. })));
        assert_eq!(invalid_field(engine.set_model_override(ModelOverride { context_window: Some(1000), ..blank("deepseek", "deepseek-chat") })), "contextWindow");
        assert_eq!(invalid_field(engine.set_model_override(ModelOverride { max_output_tokens: Some(10), ..blank("deepseek", "deepseek-chat") })), "maxOutputTokens");
        assert_eq!(
            invalid_field(engine.set_model_override(ModelOverride { reasoning_efforts: Some(vec!["turbo".into()]), ..blank("deepseek", "deepseek-chat") })),
            "reasoningEfforts"
        );
        assert!(engine.model_profile("deepseek".into(), "deepseek-chat".into()).unwrap().user_override.is_none(), "整包拒绝：一项都没写进去");
        // 写入：32K 小窗口 → 预算按窗口算（比例 0.90，电脑端 v2.6.1 起：29491 − 2048 − 4096 = 23347）
        let v = engine
            .set_model_override(ModelOverride {
                context_window: Some(32_768),
                max_output_tokens: Some(2048),
                supports_vision: Some(true),
                reasoning_efforts: Some(vec!["high".into(), "low".into()]),
                ..blank("deepseek", "deepseek-chat")
            })
            .unwrap();
        assert_eq!((v.context_window, v.window_source, v.max_output_tokens, v.budget_tokens), (32_768, WindowSource::User, 2048, 23_347));
        assert!(v.supports_vision && v.supports_reasoning);
        assert_eq!(v.reasoning_efforts, ["high", "low"]);
        assert_eq!(v.user_override.as_ref().map(|o| o.provider.as_str()), Some("deepseek-official"));
        let text = std::fs::read_to_string(data_root(dir.path()).join("config/providers.json")).unwrap();
        assert!(text.contains("\"modelOverrides\"") && text.contains("\"contextWindow\": 32768"), "{text}");
    }
    // 重开还在
    let (engine, _e) = open(dir.path(), true);
    let v = engine.model_profile("deepseek-official".into(), "deepseek-chat".into()).unwrap();
    assert_eq!((v.context_window, v.window_source), (32_768, WindowSource::User));
    // 清除：回到预设；再清一次也不报错
    let v = engine.clear_model_override("deepseek".into(), "deepseek-chat".into()).unwrap();
    assert_eq!((v.window_source, v.user_override.is_none()), (WindowSource::Preset, true));
    engine.clear_model_override("deepseek".into(), "deepseek-chat".into()).unwrap();
    let text = std::fs::read_to_string(data_root(dir.path()).join("config/providers.json")).unwrap_or_default();
    assert!(!text.contains("modelOverrides"), "清空后不留空壳：{text}");
    drop(engine);
    // 整体只读（单写锁被别人占着）：拒写，一个字节都不写；读照常
    let root = data_root(dir.path());
    let _other = soul_core::fsx::SingleWriterLock::acquire(&root.join(".lock"), "另一个进程", "t").unwrap();
    let before = snapshot(&root);
    let (ro, _e2) = open(dir.path(), true);
    assert!(matches!(ro.set_model_override(blank("deepseek", "deepseek-chat")), Err(SoulError::ReadOnly { .. })));
    assert!(matches!(ro.clear_model_override("deepseek".into(), "deepseek-chat".into()), Err(SoulError::ReadOnly { .. })));
    assert_eq!(ro.model_profile("deepseek".into(), "deepseek-chat".into()).unwrap().window_source, WindowSource::Preset);
    assert_eq!(snapshot(&root), before, "一个字节都没写");
}

/// 一段先思考再调工具的 openai 流。
fn sse_think_then_tool(reasoning: &str, id: &str) -> Reply {
    let think = json!({"choices": [{"index": 0, "delta": {"reasoning_content": reasoning}}]});
    let call = json!({"choices": [{"index": 0, "delta": {"tool_calls": [{"index": 0, "id": id, "type": "function", "function": {"name": "list_dir", "arguments": "{\"path\":\".\"}"}}]}}]});
    Reply::Sse { chunks: vec![format!("data: {think}\n\n"), format!("data: {call}\n\n"), "data: [DONE]\n\n".into()], delay: Duration::ZERO }
}

fn rc_count(b: &Value) -> usize {
    b["messages"].as_array().map(|ms| ms.iter().filter(|m| m.get("reasoning_content").is_some()).count()).unwrap_or(0)
}

/// 端到端：轮内思考随下一步发回，新回合不带；上下文水位按当前模型算。
#[test]
fn reasoning_passback_and_context_vitals() {
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let srv = rt.block_on(mock::start(|_, seq| if seq == 0 { sse_think_then_tool("先看看目录", "c1") } else { mock::sse_text(&["好了"]) }));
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
    let sid = engine.create_session(Some("期 A".into())).unwrap().session_id;

    // 还没说话：只有系统前缀（人格、手册、索引，FFI 17 起算进分子，同回合的六槽位），水位很低、Ok
    let v = engine.context_vitals(sid.clone()).unwrap();
    assert!(v.estimated_tokens > 0 && v.estimated_tokens < 4_000, "{v:?}");
    assert_eq!((v.level, v.can_compact, v.calibrated), (ContextLevel::Ok, false, false));
    let prefix = v.estimated_tokens;
    assert_eq!((v.window_tokens, v.window_source, v.budget_tokens), (1_048_576, WindowSource::Default, 40_000));

    engine.start_turn(sid.clone(), UserInput { text: "看目录".into(), images: vec![], max_steps: None }, Arc::new(Quiet)).unwrap();
    wait_idle(&engine);
    engine.start_turn(sid.clone(), UserInput { text: "再来".into(), images: vec![], max_steps: None }, Arc::new(Quiet)).unwrap();
    wait_idle(&engine);
    let b = srv.bodies();
    assert_eq!(b.len(), 3);
    assert_eq!(rc_count(&b[0]), 0);
    let tc = b[1]["messages"].as_array().unwrap().iter().find(|m| m.get("tool_calls").is_some()).unwrap();
    assert_eq!((tc["reasoning_content"].as_str(), tc["tool_calls"][0]["id"].as_str()), (Some("先看看目录"), Some("c1")), "同一回合的下一步带回思考");
    assert_eq!(rc_count(&b[2]), 0, "新回合不带");

    // 水位：有内容了；把窗口改小，预算跟着变小，占比按预算算（不是窗口，FFI 17 起和回合同一把尺子），级别跟着水位线走
    let v = engine.context_vitals(sid.clone()).unwrap();
    assert!(v.estimated_tokens > prefix && v.frame_count >= 6, "{v:?}");
    assert!((v.usage_ratio - (v.estimated_tokens as f64 / v.budget_tokens as f64).min(1.5)).abs() < 1e-9, "{v:?}");
    let est = v.estimated_tokens;
    engine.set_model_override(ModelOverride { context_window: Some(2048), ..blank("mock-local", "mock-model") }).unwrap();
    let v = engine.context_vitals(sid.clone()).unwrap();
    assert_eq!((v.window_tokens, v.window_source, v.estimated_tokens), (2048, WindowSource::User, est));
    assert!(v.budget_tokens < 2048, "预算按小窗口重算：{v:?}");
    assert!((v.usage_ratio - (est as f64 / v.budget_tokens as f64).min(1.5)).abs() < 1e-9);
    let want = if v.usage_ratio >= 0.8 { ContextLevel::Emergency } else if v.usage_ratio >= 0.6 { ContextLevel::Alert } else if v.usage_ratio >= 0.45 { ContextLevel::Warn } else { ContextLevel::Ok };
    assert_eq!(v.level, want);
    assert_eq!(v.can_compact, matches!(want, ContextLevel::Alert | ContextLevel::Emergency));
    assert!(matches!(engine.context_vitals("s_nope".into()), Err(SoulError::NotFound { .. })));
    // 归档会话也能查
    engine.archive_session(sid.clone()).unwrap();
    assert_eq!(engine.context_vitals(sid).unwrap().estimated_tokens, est);
}

/// FFI 10：手动换气。规则版不联网；用模型时模型回的不是 JSON 就退回规则版；帧太少不算错；会话不存在报 NotFound。
#[test]
fn compact_session_manual() {
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    // 检查点填写请求里有「会话检查点语义提炼」：回一段不是 JSON 的话；其余请求正常回答
    let srv = rt.block_on(mock::start(|c, _| {
        if String::from_utf8_lossy(&c.body).contains("会话检查点语义提炼") { mock::sse_text(&["这不是 JSON"]) } else { mock::sse_text(&["好的，记下了。"]) }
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
    let sid = engine.create_session(Some("换气".into())).unwrap().session_id;
    assert!(matches!(rt.block_on(engine.compact_session("s_nope".into(), false)), Err(SoulError::NotFound { .. })));
    // 只有一问一答：帧太少，不压，也不报错
    engine.start_turn(sid.clone(), UserInput { text: "第一句".into(), images: vec![], max_steps: None }, Arc::new(Quiet)).unwrap();
    wait_idle(&engine);
    let r = rt.block_on(engine.compact_session(sid.clone(), false)).unwrap();
    assert_eq!((r.compacted, r.reason.as_str()), (false, "below-min-frames"));
    for i in 0..8 {
        engine.start_turn(sid.clone(), UserInput { text: format!("第 {i} 件事：决定先把渲染管线修好"), images: vec![], max_steps: None }, Arc::new(Quiet)).unwrap();
        wait_idle(&engine);
    }
    // 规则版
    let r = rt.block_on(engine.compact_session(sid.clone(), false)).unwrap();
    assert!(r.compacted && !r.used_model && r.degrade_reason.is_none(), "{r:?}");
    assert_eq!(r.reason, "manual-lung-huanqi");
    let seq = r.summary_seq.unwrap();
    let page = engine.frames(sid.clone(), None, 200).unwrap();
    let cp = page.frames.iter().find(|f| f.seq == seq).unwrap();
    assert_eq!((cp.kind.as_str(), cp.sub_kind.as_deref()), ("summary", Some("native-checkpoint")));
    assert!(cp.text.contains("会话检查点") && cp.text.contains("【时间-事件轴】"), "{}", cp.text);
    assert!(page.frames.iter().any(|f| f.kind == "event" && f.sub_kind.as_deref() == Some("huanqi-native-compact")));
    assert_eq!(engine.context_vitals(sid.clone()).unwrap().last_checkpoint_seq, Some(seq));
    // 用模型：回的不是 JSON → 退回规则版，照样压缩
    for i in 0..6 {
        engine.start_turn(sid.clone(), UserInput { text: format!("后来又聊了第 {i} 件"), images: vec![], max_steps: None }, Arc::new(Quiet)).unwrap();
        wait_idle(&engine);
    }
    let r = rt.block_on(engine.compact_session(sid.clone(), true)).unwrap();
    assert!(r.compacted && !r.used_model, "{r:?}");
    assert_eq!((r.reason.as_str(), r.degrade_reason.as_deref()), ("manual-compact", Some("invalid-json")));
    assert!(srv.bodies().iter().any(|b| b.to_string().contains("会话检查点语义提炼")), "确实问过模型");
    // 换气期间登记的占用已经放开：可以接着发消息
    engine.start_turn(sid.clone(), UserInput { text: "接着聊".into(), images: vec![], max_steps: None }, Arc::new(Quiet)).unwrap();
    wait_idle(&engine);
}