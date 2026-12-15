//! P5 的 FFI 合同测试（主机上跑）：会话归档 / 恢复 / 删除、首启、图片输入、导出拦截密钥。

mod common;
#[path = "../../soul-llm/tests/mock/mod.rs"]
mod mock;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::*;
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

fn png() -> Vec<u8> {
    let mut v = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    v.extend_from_slice(b"fake-png-body-for-test");
    v
}

fn wait_idle(engine: &SoulEngine) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !engine.active_turns().is_empty() {
        assert!(Instant::now() < deadline, "回合 20 秒内没结束：{:?}", engine.active_turns());
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn archive_restore_delete_with_busy_and_images() {
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    // 按请求内容回：「等一下」那一回合挂住（用来测回合中的 Busy），别的正常回答。按顺序回会和取消时机赛跑。
    let srv = rt.block_on(mock::start(|c, _| {
        // 带图那一回合的请求里有「看这张」（历史里也有「等一下」，所以不能按它判）
        if String::from_utf8_lossy(&c.body).contains("看这张") { mock::sse_text(&["看到图了"]) } else { mock::Reply::Hang }
    }));
    let dir = tempfile::tempdir().unwrap();
    let (engine, _e) = open(dir.path(), true);
    engine
        .save_provider(ProviderInput {
            id: "mock-local".into(),
            name: "本机模拟".into(),
            protocol: "openai".into(),
            base_url: format!("{}/v1", srv.url),
            model: Some("m".into()),
            models: None,
            api_key: None,
            temperature: None,
            auth_style: None,
            context_window: None,
        })
        .unwrap();
    engine.select_model(ModelSelection { provider: "mock-local".into(), model: "m".into(), reasoning_effort: None }).unwrap();
    // 首启
    assert!(!engine.status().onboarding_done);
    let d = engine.onboarding_defaults();
    engine.complete_onboarding(OnboardingAnswers { assistant_name: "小墨".into(), user_call: d.user_call, ledger_name: None }).unwrap();
    assert!(engine.status().onboarding_done);
    let self_src = std::fs::read_to_string(data_root(dir.path()).join("hub/SELF.src.md")).unwrap();
    assert!(self_src.contains("小墨") && !self_src.contains("{助手名称}"));
    // 回合进行中：归档、删除都返回 Busy
    let sid = engine.create_session(Some("要归档的".into())).unwrap().session_id;
    let h = engine.start_turn(sid.clone(), UserInput { text: "等一下".into(), images: vec![], max_steps: None }, Arc::new(Quiet)).unwrap();
    assert!(matches!(engine.archive_session(sid.clone()), Err(SoulError::Busy { .. })));
    assert!(matches!(engine.delete_session(sid.clone(), DeleteConfirm { session_id: sid.clone() }), Err(SoulError::Busy { .. })));
    h.cancel();
    wait_idle(&engine);
    // 图片门禁（FFI 8）：模型 m 不认识，不猜它收图片，先被拦；在模型设置里打开图片识别后放行
    let good = UserInput { text: "看这张".into(), images: vec![ImageInput { media_type: "image/png".into(), bytes: png() }], max_steps: None };
    match engine.start_turn(sid.clone(), good.clone(), Arc::new(Quiet)) {
        Err(SoulError::Invalid { code, field, .. }) => assert_eq!((code.as_str(), field.as_str()), ("MODEL_NO_VISION", "images")),
        other => panic!("应当被图片门禁拦下：{:?}", other.map(|_| ())),
    }
    let vision_on = ModelOverride {
        provider: "mock-local".into(),
        model: "m".into(),
        context_window: None,
        max_output_tokens: None,
        supports_vision: Some(true),
        supports_reasoning: None,
        reasoning_efforts: None,
        default_reasoning_effort: None,
        disable_thinking_compat: None,
    };
    assert!(engine.set_model_override(vision_on).unwrap().supports_vision);
    // 图片：坏的拒绝，好的进帧，按需取回原图
    let bad = UserInput { text: "看".into(), images: vec![ImageInput { media_type: "image/png".into(), bytes: b"not png".to_vec() }], max_steps: None };
    assert!(matches!(engine.start_turn(sid.clone(), bad, Arc::new(Quiet)), Err(SoulError::Invalid { code, .. }) if code == "INVALID_IMAGE"));
    engine.start_turn(sid.clone(), good, Arc::new(Quiet)).unwrap();
    wait_idle(&engine);
    let page = engine.frames(sid.clone(), None, 50).unwrap();
    let f = page.frames.iter().find(|f| f.images == 1).expect("带图的帧");
    let img = engine.frame_image(sid.clone(), f.seq, 0).unwrap();
    assert_eq!((img.media_type.as_str(), img.bytes.clone()), ("image/png", png()));
    let body = srv.bodies().into_iter().find(|b| b.to_string().contains("看这张")).unwrap();
    assert!(body.to_string().contains("data:image/png;base64,"), "最新一条带图的消息把图发出去了");
    // 归档 → 列表里换区 → 照样能翻页 → 恢复 → 删除（要确认）
    engine.archive_session(sid.clone()).unwrap();
    assert!(engine.list_sessions(SessionFilter { archived: false }).iter().all(|s| s.session_id != sid));
    let arch = engine.list_sessions(SessionFilter { archived: true });
    assert!(arch.iter().any(|s| s.session_id == sid && s.archived));
    assert!(!engine.frames(sid.clone(), None, 10).unwrap().frames.is_empty(), "归档的会话照样能翻页");
    engine.restore_session(sid.clone()).unwrap();
    assert!(engine.list_sessions(SessionFilter::default()).iter().any(|s| s.session_id == sid));
    assert!(matches!(engine.delete_session(sid.clone(), DeleteConfirm { session_id: "s_wrong".into() }), Err(SoulError::Invalid { .. })));
    engine.delete_session(sid.clone(), DeleteConfirm { session_id: sid.clone() }).unwrap();
    assert!(matches!(engine.frames(sid, None, 10), Err(SoulError::NotFound { .. })));
    let trash = data_root(dir.path()).join("sessions-trash");
    assert!(!trash.exists() || std::fs::read_dir(trash).unwrap().count() == 0, "回收站里不留东西");
}

/// 账本展示名只是叫法：默认「记忆账本」，首启和设置里都能改；体检标签、人格提示跟着变，
/// 下一个回合就生效（不用重启）；底层目录 `ledger/02-墨/`、门牌 `墨:<行号>`、体检项 id `mo` 都不变。
#[test]
fn ledger_display_name_is_presentation_only() {
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let srv = rt.block_on(mock::start(|_, _| mock::sse_text(&["好"])));
    let dir = tempfile::tempdir().unwrap();
    let (engine, _e) = open(dir.path(), true);
    engine
        .save_provider(ProviderInput {
            id: "mock-local".into(),
            name: "本机模拟".into(),
            protocol: "openai".into(),
            base_url: format!("{}/v1", srv.url),
            model: Some("m".into()),
            models: None,
            api_key: None,
            temperature: None,
            auth_style: None,
            context_window: None,
        })
        .unwrap();
    engine.select_model(ModelSelection { provider: "mock-local".into(), model: "m".into(), reasoning_effort: None }).unwrap();

    // 1. 默认中性名；首装种子的正文不叫《墨》，门牌照旧
    assert_eq!(engine.status().ledger_name, "记忆账本");
    assert_eq!(engine.onboarding_defaults().ledger_name, None, "账本名不预填");
    let seed = engine.ledger_page(LedgerQuery { after_row: 0, limit: 10, entry_type: None, keyword: None }).unwrap().entries;
    let fact = seed.iter().find(|e| e.entry_type == "fact").expect("首装种子 fact");
    assert!(!fact.text.contains('墨'), "种子正文：{}", fact.text);
    assert_eq!(fact.ledger_ref.as_deref(), Some("墨:1"), "门牌是协议，照旧");

    // 2. 校验：空串回到默认，换行和超长拒绝；改名不碰自主设置（app.json 串行读-改-写）
    let mut auto = engine.autonomy_settings();
    auto.enabled = true;
    engine.set_autonomy(auto).unwrap();
    assert_eq!(engine.set_ledger_name("  ".into()).unwrap(), "记忆账本");
    assert!(matches!(engine.set_ledger_name("两\n行".into()), Err(SoulError::Invalid { .. })));
    assert!(matches!(engine.set_ledger_name("字".repeat(21)), Err(SoulError::Invalid { .. })));
    assert!(engine.autonomy_settings().enabled, "改账本名没有把自主设置冲掉");

    // 3. 首启时起名；体检里账本那一项用这个名字，id 照旧是 mo
    engine
        .complete_onboarding(OnboardingAnswers { assistant_name: "阿青".into(), user_call: "你".into(), ledger_name: Some(" 小本本 ".into()) })
        .unwrap();
    assert_eq!(engine.status().ledger_name, "小本本");
    let report = rt.block_on(engine.run_doctor(DoctorMode::Fast));
    let mo = report.checks.iter().find(|c| c.id == "mo").expect("体检项 mo");
    assert_eq!((mo.label.as_str(), mo.status), ("小本本", CheckStatus::Ok));

    // 4. 不重启：下一个回合的系统提示里就有新的自我层（阿青）和账本名
    let sid = engine.create_session(None).unwrap().session_id;
    engine.start_turn(sid.clone(), UserInput { text: "第一句".into(), images: vec![], max_steps: None }, Arc::new(Quiet)).unwrap();
    wait_idle(&engine);
    engine.set_ledger_name("新账本".into()).unwrap();
    engine.start_turn(sid.clone(), UserInput { text: "第二句".into(), images: vec![], max_steps: None }, Arc::new(Quiet)).unwrap();
    wait_idle(&engine);
    let bodies: Vec<String> = srv.bodies().into_iter().map(|b| b.to_string()).collect();
    let first = bodies.iter().find(|b| b.contains("第一句") && !b.contains("第二句")).expect("第一回合的请求");
    let second = bodies.iter().find(|b| b.contains("第二句")).expect("第二回合的请求");
    assert!(first.contains("阿青") && first.contains("「小本本」"), "首启后的第一个回合就用新的自我层和账本名");
    assert!(second.contains("「新账本」") && !second.contains("「小本本」"), "改名后下一个回合就生效");

    // 5. 底层不动：目录还是 ledger/02-墨，按门牌写的 ref 照样通过闸门
    assert!(data_root(dir.path()).join("ledger").join("02-墨").is_dir());
    let row = engine
        .ledger_append(LedgerDraft {
            entry_type: "fact".into(),
            text: "引用第一行".into(),
            ledger_ref: Some("墨:1".into()),
            feel: None,
            actor_uuid: sid,
            audience: None,
            scene: None,
        })
        .unwrap();
    assert_eq!(row.ledger_ref.as_deref(), Some("墨:1"));
}

/// 导出：已配置 key 的原文出现在帧里就整个拦下，config/ 永不出包；干净时能导出。
#[test]
fn export_blocks_configured_key_plaintext() {
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let (engine, _e) = open(dir.path(), true);
    let key = "fake-key-for-export-test-EXAMPLE-0001";
    engine.set_api_key("deepseek".into(), key.into()).unwrap();
    let r = rt.block_on(engine.export_bundle()).unwrap();
    assert!(r.blocked.is_empty() && !r.path.is_empty(), "{r:?}");
    assert!(r.excluded.contains(&"config/".to_string()));
    let tar = std::fs::read(&r.path).unwrap();
    assert!(!tar.windows(key.len()).any(|w| w == key.as_bytes()));
    std::fs::remove_file(&r.path).unwrap();
    // 把 key 的原文埋进一个会话
    let sid = engine.create_session(None).unwrap().session_id;
    let frames = data_root(dir.path()).join("sessions").join(&sid).join("frames.jsonl");
    let mut text = std::fs::read_to_string(&frames).unwrap();
    text.push_str(&format!("{{\"seq\":1,\"t\":1,\"type\":\"user\",\"text\":\"key 是 {key}\"}}\n"));
    std::fs::write(&frames, text).unwrap();
    let r = rt.block_on(engine.export_bundle()).unwrap();
    assert!(r.path.is_empty(), "命中就中止");
    assert!(r.blocked.iter().any(|b| b.location == format!("v4log:{sid}#seq=1") && b.kind.contains("已配置")), "{:?}", r.blocked);
    assert!(!format!("{:?}", r.blocked).contains(key), "报告里不带 key 原文");
}
