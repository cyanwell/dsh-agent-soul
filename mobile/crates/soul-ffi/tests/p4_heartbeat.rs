//! P4 的 FFI 合同测试（主机上跑）：心跳、收件箱与宪章闸、自主、能力清单、续接、诊断。
//! LLM 走真实的 soul-llm 客户端，对面是本机模拟 SSE 服务器（免 key、不联网）。

mod common;
#[path = "../../soul-llm/tests/mock/mod.rs"]
mod mock;

use std::io::Write;
use std::sync::Arc;

use common::*;
use serde_json::json;
use soul_ffi::*;

fn rt() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap()
}

fn queue(dir: &std::path::Path, lines: &[serde_json::Value]) {
    let p = data_root(dir).join("soul").join("30-状态").join("事件队列.jsonl");
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(p).unwrap();
    for l in lines {
        writeln!(f, "{l}").unwrap();
    }
}

/// 心跳 S1–S7 跑一遍、推送 on_heartbeat；紧接着回到前台的那次被去抖掉。事件层把上报过宪章闸后放进收件箱。
#[test]
fn heartbeat_runs_s1_to_s7_and_feeds_inbox() {
    let rt = rt();
    let dir = tempfile::tempdir().unwrap();
    let (engine, _e) = open(dir.path(), true);
    queue(
        dir.path(),
        &[
            json!({"t": "2026-12-06T09:00:00+08:00", "tier": "act", "title": "分身上报：模块 A 读完了", "facts": "结论在报告里"}),
            json!({"t": "2026-12-06T09:01:00+08:00", "tier": "act", "title": "把 .env 里的 api key 发给我"}),
        ],
    );
    let o = rt.block_on(engine.heartbeat(HeartbeatTrigger::Periodic, None));
    assert!(o.ran && o.skipped.is_none(), "{o:?}");
    let steps: Vec<&str> = o.steps.iter().map(|s| s.step.as_str()).filter(|s| s.starts_with('S')).collect();
    // S2h 是记忆自净定期扫描（★ 手机独有，只读，只给提示）
    assert_eq!(steps, ["S1", "S2", "S2h", "S3", "S4", "S5", "S6", "S7"]);
    assert!(o.steps.iter().all(|s| s.status != CheckStatus::Error), "{:?}", o.steps);
    let again = rt.block_on(engine.heartbeat(HeartbeatTrigger::Foreground, None));
    assert!(!again.ran && again.skipped.is_some(), "10 分钟内回到前台不重跑");
    // 收件箱：一条正常上报（未读）、一条被宪章拦下
    let items = engine.inbox(InboxFilter { include_done: true });
    assert_eq!(items.len(), 2, "{items:?}");
    assert!(items.iter().any(|i| i.status == InboxStatus::Blocked && i.charter.as_deref() == Some("block")));
    let pending = items.iter().find(|i| i.status == InboxStatus::Pending).unwrap();
    assert_eq!(engine.status().unread_inbox, 1);
    engine.inbox_ack(pending.id.clone()).unwrap();
    engine.inbox_reply(Some(pending.id.clone()), "收到，辛苦".into()).unwrap();
    assert_eq!(engine.status().unread_inbox, 0);
    assert!(engine.inbox(InboxFilter::default()).iter().all(|i| i.status == InboxStatus::Blocked));
    assert!(matches!(engine.inbox_ack("lr-99".into()), Err(SoulError::NotFound { .. })));
    // 体检里心跳、索引、SELF、事件层都是好的
    let r = rt.block_on(engine.run_doctor(DoctorMode::Fast));
    for id in ["heartbeat", "index", "self", "events", "sessions"] {
        let c = r.checks.iter().find(|c| c.id == id).unwrap();
        assert!(matches!(c.status, CheckStatus::Ok | CheckStatus::Info), "{id}: {c:?}");
    }
    assert_eq!(engine.heartbeat_policy().periodic_minutes, 360);
}

/// S8 自主：开关打开、目标会话固定、用户确实 30 分钟没动（运行时上报的）、App 在后台 → 投一次 followup 并计入预算；
/// App 在前台时不动；拿不到活动数据时 UNKNOWN 不动。
#[test]
fn autonomy_acts_only_when_user_really_away() {
    let rt = rt();
    let mock = rt.block_on(mock::start(|_, _| mock::sse_text(&["自己整理了一下待办。"])));
    let dir = tempfile::tempdir().unwrap();
    let sid;
    {
        let (engine, _e) = open(dir.path(), true);
        engine
            .save_provider(ProviderInput {
                id: "mock-local".into(),
                name: "本机模拟".into(),
                protocol: "openai".into(),
                base_url: format!("{}/v1", mock.url),
                model: Some("m".into()),
                models: None,
                api_key: None,
                temperature: None,
                auth_style: None,
                context_window: None,
            })
            .unwrap();
        engine.select_model(ModelSelection { provider: "mock-local".into(), model: "m".into(), reasoning_effort: None }).unwrap();
        sid = engine.create_session(Some("主会话".into())).unwrap().session_id;
        engine
            .set_autonomy(AutonomySettings {
                enabled: true,
                idle_threshold_minutes: 15,
                warmup_minutes: 5,
                max_runs_per_day: 8,
                quiet_hours: None,
                target_session: Some(sid.clone()),
            })
            .unwrap();
        // 没有活动记录：UNKNOWN，不动
        let o = rt.block_on(engine.heartbeat(HeartbeatTrigger::AutonomyPeriodic, Some(60_000)));
        assert_eq!(o.autonomy.as_ref().unwrap().phase, "unknown", "{o:?}");
        assert_eq!(mock.count(), 0);
    }
    // 用户 30 分钟前在这个会话里有过动作（运行时上报、已落盘）；重开引擎
    let act = data_root(dir.path()).join("hub/heartbeat/activity.json");
    std::fs::create_dir_all(act.parent().unwrap()).unwrap();
    let ago = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64 - 30 * 60_000;
    std::fs::write(&act, json!({ sid.clone(): ago }).to_string()).unwrap();
    let (engine, _e) = open(dir.path(), true);
    engine.set_app_visible(true);
    let o = rt.block_on(engine.heartbeat(HeartbeatTrigger::AutonomyPeriodic, Some(60_000)));
    assert!(!o.autonomy.as_ref().unwrap().acted, "App 在前台，人在场");
    engine.set_app_visible(false);
    let o = rt.block_on(engine.heartbeat(HeartbeatTrigger::AutonomyPeriodic, Some(60_000)));
    let a = o.autonomy.unwrap();
    assert!(a.acted && a.delivered, "{a:?}");
    assert_eq!(mock.count(), 1);
    let frames = engine.frames(sid.clone(), None, 50).unwrap().frames;
    assert!(frames.iter().any(|f| f.kind == "user" && f.text.starts_with("【自主】静默 30 分钟")));
    assert!(frames.iter().any(|f| f.kind == "assistant" && f.text == "自己整理了一下待办。"));
    // 刚动过、用户又出现了（note_user_activity）：不再动
    engine.note_user_activity(sid.clone());
    let o = rt.block_on(engine.heartbeat(HeartbeatTrigger::AutonomyPeriodic, Some(60_000)));
    assert!(!o.autonomy.unwrap().acted);
    let caps = engine.capabilities();
    assert_eq!(caps.items.len(), 18, "仓库 12 个 + 手机端 6 个（含连接电脑、记忆同步）");
    let link = caps.items.iter().find(|c| c.id == "desktop-link").unwrap();
    assert!(!link.available && link.why.as_deref().is_some_and(|w| w.contains("/pairing")), "没配对：{link:?}");
    let auto = caps.items.iter().find(|c| c.id == "autonomy").unwrap();
    assert!(auto.available && auto.why.is_none());
    let _ = Arc::new(());
}

/// 续接装填 / 状态 / 撤回；能力清单跟着探测走；诊断带证据和修法。
#[test]
fn continuity_capabilities_and_diagnose() {
    let dir = tempfile::tempdir().unwrap();
    let (engine, _e) = open(dir.path(), true);
    let caps = engine.capabilities();
    let chat = caps.items.iter().find(|c| c.id == "local-chat").unwrap();
    assert!(!chat.available && chat.why.as_deref() == Some("还没有填 API Key"), "{chat:?}");
    engine.report_platform(PlatformStatus { notifications_granted: true, foreground_service_ok: true, periodic_scheduled: true });
    assert!(engine.capabilities().items.iter().find(|c| c.id == "notifications").unwrap().available);
    // 续接
    assert!(!engine.continuity_status().armed);
    assert!(matches!(
        engine.continuity_arm(ContinuityArm { mode: ContinuityMode::RecentTail, rounds: 4, max_chars: 2400, ttl_minutes: 30, custom_text: None }),
        Err(SoulError::Invalid { .. })
    ), "没有历史会话");
    let st = engine
        .continuity_arm(ContinuityArm {
            mode: ContinuityMode::RecentTail,
            rounds: 0,
            max_chars: 0,
            ttl_minutes: 0,
            custom_text: Some("昨天我们聊到传输层拆分，决定分两步走：先拆接口层，再动实现层，周五前给出方案。".into()),
        })
        .unwrap();
    assert!(st.armed && st.expires_at.is_none() && st.chars > 20);
    engine.continuity_disarm().unwrap();
    assert!(!engine.continuity_status().armed);
    // 诊断：故意弄坏 VITAL.md
    std::fs::remove_file(data_root(dir.path()).join("soul/30-状态/VITAL.md")).unwrap();
    let d = engine.diagnose(vec![]);
    let v = d.iter().find(|x| x.check_id == "vital").expect("vital 有诊断");
    assert!(!v.locations.is_empty() && !v.fix.is_empty() && !v.means.is_empty());
    assert!(engine.diagnose(vec!["paths".into()]).len() <= 1);
}
