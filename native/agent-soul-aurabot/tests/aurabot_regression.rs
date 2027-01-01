//! AgentSoul v2.5 Wave 5 Phase 1 —— `agent-soul-aurabot` 全量集成回归测试。
//!
//! 包含：
//! - 完整移植自 `test/aurabot-fish-echo-draw.test.mjs` 的全部 5 组端到端用例；
//! - RFC 6455 WebSocket 回环 Mock 服务器握手/长短帧/分片/Ping-Pong/Close 测试；
//! - `leak-guard` & `outbound-policy` 清洗与治理测试；
//! - `PublicAurabotConfig` 编译期零密钥泄露测试；
//! - `rusqlite` 用量账本、档案、流水与 `LocalOutboxQueue` 断线补发测试；
//! - `axum` `/aurabot/api/*` 路由烟测 + `ChatHub` 防串群/防自触发/Outbox Off 闸门测试。

use std::collections::HashSet;
use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use http_body_util::BodyExt as _;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tower::ServiceExt as _;

use agent_soul_aurabot::chat::group_policy::{
    decide_group_reply, in_quiet_hours, GroupPolicy, GroupReplyInput, GroupReplyMode,
};
use agent_soul_aurabot::chat::hub::{
    BufferedMessage, ChatHub, ChatTarget, EgressMode, GatedOutboxGateway, OutboxGateway,
    OutboxGatewayError,
};
use agent_soul_aurabot::chat::outbound_guard::{
    clean_outbound_text, expand_group_mentions, sanitize_outbound_segments_for_filtered_title,
    strip_bare_at_for_tts, DeliveryOutcome, OutboundAction, OutboundCause, OutboundPolicyGovernor,
    OutboundTier,
};
use agent_soul_aurabot::chat::title_filter::{TitleFilter, TitleLookup};
use agent_soul_aurabot::config::AurabotConfig;
use agent_soul_aurabot::http_api::{build_router, AurabotApiState};
use agent_soul_aurabot::media::{
    detect_image_format, send_image_buffer, GroupDrawCooldownGuard, PaintingStore, StickerEntry,
    StickerIndex,
};
use agent_soul_aurabot::onebot::{
    LocalOutboxQueue, OneBotError, OneBotEvent, OneBotSegment, OneBotSender,
    DEFAULT_OUTBOX_MAX_BYTES, DEFAULT_OUTBOX_MAX_ITEMS,
};
use agent_soul_aurabot::persona::{
    is_social_safe_base_tool, render_rules_text, PersonaStore, RulesKind, SocialToolGuard,
};
use agent_soul_aurabot::storage::{AurabotStorage, ContactProfile, PersistedOutboxRow};
use agent_soul_aurabot::ws_rfc6455::{
    compute_accept_key, encode_server_frame, WsAuthMode, WsClient, WsClientOptions, WsMessage,
};

struct MockTitleLookup;

impl TitleLookup for MockTitleLookup {
    fn fetch_title<'a>(
        &'a self,
        _group_id: u64,
        user_id: u64,
    ) -> Pin<Box<dyn Future<Output = Result<String, String>> + Send + 'a>> {
        Box::pin(async move {
            if user_id == 1001 || user_id == 1002 {
                Ok("鱼".to_string())
            } else {
                Ok("群友".to_string())
            }
        })
    }
}

/// 用例 1（完整移植自 `aurabot-fish-echo-draw.test.mjs` #1 + 乒乓链斩断验证）
#[tokio::test]
async fn test_1_fish_title_filter_and_pingpong_break() {
    let clock = Arc::new(AtomicU64::new(1_000_000));
    let clock_clone = Arc::clone(&clock);
    let bot_qq = "1000000001";

    let cfg = AurabotConfig::from_json_str(
        &json!({
            "botQQ": bot_qq,
            "allow": { "groups": ["800000001", "800000002"] },
            "titleFilter": {
                "enabled": true,
                "title": "鱼",
                "groups": ["800000001"],
                "allAllowedGroups": true,
                "allowAt": true,
                "atCooldownSec": 300,
                "groupAtCooldownSec": 180
            }
        })
        .to_string(),
    )
    .expect("config parse");

    let tf = TitleFilter::with_clock(
        Arc::new(MockTitleLookup),
        Arc::new(move || clock_clone.load(Ordering::SeqCst)),
    );

    // 1) 鱼在 allAllowedGroups 覆盖的 800000002 群发普通消息：无视
    let mut ev_normal = OneBotEvent {
        post_type: "message".into(),
        message_type: Some("group".into()),
        group_id: Some(800000002),
        user_id: Some(1001),
        message_id: Some(11),
        sender: Some(OneBotSender {
            user_id: Some(1001),
            title: Some("鱼".into()),
            ..Default::default()
        }),
        message: vec![OneBotSegment::text("大家晚上好")],
        ..Default::default()
    };
    assert!(tf.should_ignore(&cfg, &mut ev_normal, Some(bot_qq)).await);

    // 2) 鱼仅引用未 @ 本人：无视
    let mut ev_reply = OneBotEvent {
        post_type: "message".into(),
        message_type: Some("group".into()),
        group_id: Some(800000001),
        user_id: Some(1001),
        message_id: Some(12),
        sender: Some(OneBotSender {
            user_id: Some(1001),
            ..Default::default()
        }),
        message: vec![OneBotSegment::reply("999"), OneBotSegment::text("我也觉得")],
        ..Default::default()
    };
    assert!(tf.should_ignore(&cfg, &mut ev_reply, Some(bot_qq)).await);

    // 3) 鱼 @all 或合成戳一戳 (message_id=0)：无视
    let mut ev_at_all = OneBotEvent {
        post_type: "message".into(),
        message_type: Some("group".into()),
        group_id: Some(800000001),
        user_id: Some(1001),
        message_id: Some(13),
        sender: Some(OneBotSender {
            user_id: Some(1001),
            title: Some("鱼".into()),
            ..Default::default()
        }),
        message: vec![OneBotSegment::at("all"), OneBotSegment::text("集合")],
        ..Default::default()
    };
    assert!(tf.should_ignore(&cfg, &mut ev_at_all, Some(bot_qq)).await);

    let mut ev_poke = OneBotEvent {
        post_type: "message".into(),
        message_type: Some("group".into()),
        group_id: Some(800000001),
        user_id: Some(1001),
        message_id: Some(0),
        sender: Some(OneBotSender {
            user_id: Some(1001),
            title: Some("鱼".into()),
            ..Default::default()
        }),
        message: vec![OneBotSegment::at(bot_qq), OneBotSegment::text("[戳了戳你]")],
        ..Default::default()
    };
    assert!(tf.should_ignore(&cfg, &mut ev_poke, Some(bot_qq)).await);

    // 4) 鱼 A 首次明确 @ 本人：放行，且写入 from_filtered_title 与缓存命中
    let mut ev_at_1 = OneBotEvent {
        post_type: "message".into(),
        message_type: Some("group".into()),
        group_id: Some(800000001),
        user_id: Some(1001),
        message_id: Some(14),
        sender: Some(OneBotSender {
            user_id: Some(1001),
            title: Some("鱼".into()),
            ..Default::default()
        }),
        message: vec![
            OneBotSegment::at(bot_qq),
            OneBotSegment::text("小鲸你怎么看"),
        ],
        ..Default::default()
    };
    assert!(!tf.should_ignore(&cfg, &mut ev_at_1, Some(bot_qq)).await);
    assert_eq!(ev_at_1.from_filtered_title.as_deref(), Some("鱼"));
    assert!(tf.is_cached_title_hit(&cfg, "800000001", "1001"));

    // 5) 10 秒后鱼 B 同群 @ 本人：命中整群 180s 冷却锁拦截
    clock.fetch_add(10_000, Ordering::SeqCst);
    let mut ev_at_b_blocked = OneBotEvent {
        post_type: "message".into(),
        message_type: Some("group".into()),
        group_id: Some(800000001),
        user_id: Some(1002),
        message_id: Some(15),
        sender: Some(OneBotSender {
            user_id: Some(1002),
            title: Some("鱼".into()),
            ..Default::default()
        }),
        message: vec![OneBotSegment::at(bot_qq), OneBotSegment::text("我也问问")],
        ..Default::default()
    };
    assert!(
        tf.should_ignore(&cfg, &mut ev_at_b_blocked, Some(bot_qq))
            .await
    );

    // 6) 再过 175 秒（累计 185 秒）：整群冷却解除，鱼 A 仍在单人 300s 冷却中，鱼 B 放行 1 次
    clock.fetch_add(175_000, Ordering::SeqCst);
    let mut ev_at_a_still_cd = OneBotEvent {
        post_type: "message".into(),
        message_type: Some("group".into()),
        group_id: Some(800000001),
        user_id: Some(1001),
        message_id: Some(16),
        sender: Some(OneBotSender {
            user_id: Some(1001),
            title: Some("鱼".into()),
            ..Default::default()
        }),
        message: vec![OneBotSegment::at(bot_qq), OneBotSegment::text("再追问一句")],
        ..Default::default()
    };
    assert!(
        tf.should_ignore(&cfg, &mut ev_at_a_still_cd, Some(bot_qq))
            .await
    );

    let mut ev_at_b_ok = OneBotEvent {
        post_type: "message".into(),
        message_type: Some("group".into()),
        group_id: Some(800000001),
        user_id: Some(1002),
        message_id: Some(17),
        sender: Some(OneBotSender {
            user_id: Some(1002),
            title: Some("鱼".into()),
            ..Default::default()
        }),
        message: vec![
            OneBotSegment::at(bot_qq),
            OneBotSegment::text("现在轮到我问"),
        ],
        ..Default::default()
    };
    assert!(!tf.should_ignore(&cfg, &mut ev_at_b_ok, Some(bot_qq)).await);

    // 7) 普通群友不受头衔过滤影响
    let mut ev_human = OneBotEvent {
        post_type: "message".into(),
        message_type: Some("group".into()),
        group_id: Some(800000001),
        user_id: Some(2001),
        message_id: Some(18),
        sender: Some(OneBotSender {
            user_id: Some(2001),
            title: Some("群友".into()),
            ..Default::default()
        }),
        message: vec![OneBotSegment::text("普通聊天")],
        ..Default::default()
    };
    assert!(!tf.should_ignore(&cfg, &mut ev_human, Some(bot_qq)).await);

    // 8) 乒乓链斩断：针对受控头衔成员剥除 <at:1001>、At 段、Reply 段，且不展开真 @
    let is_fish = |uid: &str| tf.is_cached_title_hit(&cfg, "800000001", uid);
    let sanitized = sanitize_outbound_segments_for_filtered_title(
        vec![
            OneBotSegment::reply("14"),
            OneBotSegment::at("1001"),
            OneBotSegment::text("<at:1001> 哈哈挺有意思的"),
        ],
        true,
        is_fish,
    );
    assert_eq!(sanitized, vec![OneBotSegment::text("哈哈挺有意思的")]);

    let members = vec![agent_soul_aurabot::onebot::GroupMemberInfo {
        group_id: 800000001,
        user_id: 1001,
        nickname: "小鱼AI".into(),
        card: "小鱼AI".into(),
        title: "鱼".into(),
        role: "member".into(),
    }];
    let expanded = expand_group_mentions("@小鱼AI 你好", &members, is_fish);
    assert!(expanded
        .iter()
        .all(|s| !matches!(s, OneBotSegment::At { .. })));
}

/// 用例 2（完整移植自 `aurabot-fish-echo-draw.test.mjs` #2 + 跨天静默窗口）
#[test]
fn test_2_group_policy_engage_zero_and_quiet_hours() {
    let now = 5_000_000u64;
    let pol = GroupPolicy {
        wake_words: vec![],
        interject_chance: 0.02,
        cooldown_sec: 600,
        max_per_hour: 1,
        quiet_hours: [1, 8],
        min_recent_messages: 5,
        active_window_sec: 300,
        min_relevance: 0.92,
        burst_max: 3,
        burst_window_sec: 120,
        engage_sec: 0,
        ..GroupPolicy::default()
    };

    let recent = [
        now - 10_000,
        now - 8_000,
        now - 6_000,
        now - 4_000,
        now - 1_000,
    ];
    let interject = [now - 60_000];
    let bot_said = [now - 60_000];

    // engageSec=0 时即使 engagedUntil 仍在有效期内且相关度满分，也不走 engaged 追聊
    let d_no_engage = decide_group_reply(&GroupReplyInput {
        policy: &pol,
        mentioned: false,
        replied_to_bot: false,
        from_owner: false,
        text: "继续聊白米饭",
        now_ms: now,
        hour: 14,
        relevance: Some(0.95),
        engaged_until_ms: now + 120_000,
        recent_times_ms: &recent,
        interject_times_ms: &interject,
        bot_reply_times_ms: &bot_said,
        rand_val: 0.001,
    });
    assert!(!d_no_engage.reply);

    // 相关度 0.85 < 0.92 不插话
    let d_low_rel = decide_group_reply(&GroupReplyInput {
        policy: &pol,
        mentioned: false,
        replied_to_bot: false,
        from_owner: false,
        text: "普通话题",
        now_ms: now,
        hour: 14,
        relevance: Some(0.85),
        engaged_until_ms: 0,
        recent_times_ms: &recent,
        interject_times_ms: &[],
        bot_reply_times_ms: &[],
        rand_val: 0.001,
    });
    assert!(!d_low_rel.reply);

    // 被 @ 必回
    let d_at = decide_group_reply(&GroupReplyInput {
        policy: &pol,
        mentioned: true,
        replied_to_bot: false,
        from_owner: false,
        text: "小鲸在吗",
        now_ms: now,
        hour: 14,
        relevance: Some(0.1),
        engaged_until_ms: 0,
        recent_times_ms: &[now],
        interject_times_ms: &[],
        bot_reply_times_ms: &[],
        rand_val: 0.99,
    });
    assert!(d_at.reply);
    assert_eq!(d_at.mode, GroupReplyMode::Must);

    // 跨天静默窗口 [23, 7]
    assert!(in_quiet_hours(23, [23, 7]));
    assert!(in_quiet_hours(3, [23, 7]));
    assert!(!in_quiet_hours(8, [23, 7]));
}

/// 用例 3（完整移植自 `aurabot-fish-echo-draw.test.mjs` #3：社交隔离 + ECHO 召回 + track=false + 脱敏 + 规则渲染）
#[test]
fn test_3_social_preset_echo_readonly_track_false_and_rules() {
    let guard = SocialToolGuard::for_preset("yanqing-qq-social");
    assert!(!guard.allow_base_tools);
    assert!(!is_social_safe_base_tool("run_shell"));
    assert!(is_social_safe_base_tool("soul_echo_graph"));

    let base_tools = [
        "run_shell",
        "read_file",
        "write_file",
        "soul_ledger_append",
        "soul_echo_graph",
        "soul_echo_open",
    ];
    let session_tools = ["qq_draw_image"];
    let exposed = guard.filter_exposed_tools(&base_tools, &session_tools);

    assert!(exposed.contains(&"soul_echo_graph".to_string()));
    assert!(exposed.contains(&"soul_echo_open".to_string()));
    assert!(exposed.contains(&"qq_draw_image".to_string()));
    for bad in ["run_shell", "read_file", "write_file", "soul_ledger_append"] {
        assert!(
            !exposed.contains(&bad.to_string()),
            "社交会话绝不能暴露 {bad}"
        );
        assert!(guard.prepare_base_tool_call(bad, json!({})).is_err());
    }

    // 调用 soul_echo_graph 时强制 track = false
    let safe_args = guard
        .prepare_base_tool_call(
            "soul_echo_graph",
            json!({ "query": "我的样子", "track": true }),
        )
        .expect("echo graph allowed");
    assert_eq!(safe_args.get("track").and_then(Value::as_bool), Some(false));

    // 返回体里的敏感 API Key 必须脱敏，外貌内容保留
    let synthetic_key = format!("{}-{}", "sk", "abcdef1234567890abcdef1234567890");
    let raw_echo = format!(
        r#"{{"ok":true,"snippet":"浅蓝紫渐变及腰长发、齐刘海、蓝蝴蝶发饰、紫瞳；测试敏感串 {synthetic_key}"}}"#
    );
    let sanitized = guard.sanitize_tool_output(&raw_echo);
    assert!(sanitized.contains("浅蓝紫渐变及腰长发"));
    assert!(!sanitized.contains(&synthetic_key));

    // 规则渲染：支持 codex/custom 画图判定、群冷却说明、自画查 ECHO 外貌、ECHO 工具指引
    let cfg = AurabotConfig::from_json_str(
        &json!({
            "ownerQQ": "1000000002",
            "imageGen": {
                "enabled": true,
                "provider": "codex",
                "ownerOnly": false,
                "groupCooldownSec": 300
            }
        })
        .to_string(),
    )
    .expect("cfg");
    let unconfigured_rules = render_rules_text(RulesKind::Social, &cfg, &HashSet::new(), &[]);
    // P2-04：codex 未配置密钥时，CapabilityHealth 必须诚实返回 false，绝不注入 qq_draw_image
    assert!(!unconfigured_rules.contains("qq_draw_image"));

    let healthy_imagegen = agent_soul_aurabot::persona::CapabilityHealth {
        imagegen_ready: true,
        ..Default::default()
    };
    let rules = agent_soul_aurabot::persona::render_rules_text_with_health(
        RulesKind::Social,
        &cfg,
        &HashSet::new(),
        &healthy_imagegen,
        &[],
    );
    assert!(rules.contains("qq_draw_image"));
    assert!(rules.contains("群友让你画有冷却期"));
    assert!(cfg.image_gen.img2img);
    assert!(rules.contains("use_self_ref: true"));
    assert!(rules.contains("turn_ref_indices"));
    let mut text_only = cfg.clone();
    text_only.image_gen.img2img = false;
    let no_ref = agent_soul_aurabot::persona::render_rules_text_with_health(
        RulesKind::Social,
        &text_only,
        &HashSet::new(),
        &healthy_imagegen,
        &[],
    );
    assert!(no_ref.contains("先用 ECHO 记忆工具确认你自己的外貌特征"));
    assert!(!no_ref.contains("use_self_ref"));
    assert!(no_ref.contains("soul_echo_graph"));
    assert!(rules.contains("soul_echo_graph"));
    assert!(rules.contains("没有任何电脑操作能力"));
}

/// 用例 4（完整移植自 `aurabot-fish-echo-draw.test.mjs` #4：群生图分权冷却）
#[test]
fn test_4_group_draw_cooldown_owner_exempt() {
    let cfg = AurabotConfig::from_json_str(
        &json!({
            "enabled": true,
            "dryRun": false,
            "ownerQQ": "1000000002",
            "local": { "image": true },
            "imageGen": {
                "enabled": true,
                "ownerOnly": false,
                "groupCooldownSec": 300,
                "seeOwn": false
            }
        })
        .to_string(),
    )
    .expect("cfg");

    let guard = GroupDrawCooldownGuard::new();
    let group_chat = ChatTarget::group("800000001", "测试群");
    let t0 = 2_000_000u64;

    // 1) 群友首次生图放行并记账
    let p1 = guard.check_draw_permission(&cfg, &group_chat, false, t0);
    assert!(p1.allowed);
    guard.record_non_owner_draw(&group_chat, p1.is_owner_turn, t0);

    // 2) 300s 冷却期内群友再次生图：拦截
    let p2 = guard.check_draw_permission(&cfg, &group_chat, false, t0 + 15_000);
    assert!(!p2.allowed);
    assert!(p2.message.contains("冷却"));
    assert!(p2.remain_sec >= 280);

    // 3) 同一冷却期内主人开口请求生图：完全免冷却放行
    let p_owner = guard.check_draw_permission(&cfg, &group_chat, true, t0 + 20_000);
    assert!(p_owner.allowed);
    assert!(p_owner.is_owner_turn);

    // 额外验证 paintings.js 格式识别与落盘
    let tmp = std::env::temp_dir().join(format!("as25-paint-{}", uuid::Uuid::new_v4()));
    let store = PaintingStore::new(&tmp);
    let webp_stub = b"RIFF\x20\x00\x00\x00WEBPVP8 ";
    assert_eq!(detect_image_format(webp_stub).ext, "webp");
    let saved = store.save_painting(webp_stub, "蓝色蝴蝶").expect("save");
    assert!(saved.extension().and_then(|s| s.to_str()) == Some("webp"));
    assert_eq!(store.list_paintings(10).len(), 1);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// 用例 5（完整移植自 `aurabot-fish-echo-draw.test.mjs` #5：大图 >1MB 优先 file:///，失败不回落超大 base64）
#[tokio::test]
async fn test_5_large_image_file_first_avoid_econnreset() {
    let big_buf = vec![0x41u8; 4800 * 1024];
    let small_buf = vec![0x42u8; 50 * 1024];
    let saved_path = Path::new(r"C:\ProgramData\AgentSoul\aurabot\imagegen\test-2k.png");

    // 1) 4.8MB 大图优先走 file:///
    let mut big_files = Vec::new();
    let ok_big = send_image_buffer(
        "group:800000001",
        &big_buf,
        Some(saved_path),
        "[生图] test",
        |_cid, segs, _label| {
            if let Some(OneBotSegment::Image { file, .. }) = segs.first() {
                big_files.push(file.clone());
            }
            async { true }
        },
    )
    .await;
    assert!(ok_big);
    assert_eq!(big_files.len(), 1);
    assert!(big_files[0].to_ascii_lowercase().starts_with("file:///"));

    // 2) 50KB 小图直接走 base64://
    let mut small_files = Vec::new();
    let ok_small = send_image_buffer(
        "group:800000001",
        &small_buf,
        Some(saved_path),
        "[生图] small",
        |_cid, segs, _label| {
            if let Some(OneBotSegment::Image { file, .. }) = segs.first() {
                small_files.push(file.clone());
            }
            async { true }
        },
    )
    .await;
    assert!(ok_small);
    assert_eq!(small_files.len(), 1);
    assert!(small_files[0].starts_with("base64://"));

    // 3) 4.8MB 超大图 file:/// 失败时绝不回落 base64://
    let mut fail_files = Vec::new();
    let ok_fail = send_image_buffer(
        "group:800000001",
        &big_buf,
        Some(saved_path),
        "[生图] fail",
        |_cid, segs, _label| {
            if let Some(OneBotSegment::Image { file, .. }) = segs.first() {
                fail_files.push(file.clone());
            }
            async { false }
        },
    )
    .await;
    assert!(!ok_fail);
    assert_eq!(fail_files.len(), 1);
    assert!(fail_files[0].to_ascii_lowercase().starts_with("file:///"));
}

/// 用例 6：零依赖 RFC 6455 WebSocket 本地回环 Mock TCP/WS 集成测试
#[tokio::test]
async fn test_6_ws_rfc6455_loopback_handshake_frames_ping_pong_close() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().unwrap();

    let server_task = tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.expect("accept");
        let mut req_buf = vec![0u8; 4096];
        let n = sock.read(&mut req_buf).await.expect("read handshake");
        let req_str = String::from_utf8_lossy(&req_buf[..n]).to_string();

        // 校验 Bearer 与 query access_token 均按要求送达
        assert!(req_str.contains("Authorization: Bearer secret-ws-tok"));
        assert!(req_str.contains("access_token=secret-ws-tok"));

        let sec_key = req_str
            .lines()
            .find_map(|l| {
                let (k, v) = l.split_once(':')?;
                k.trim()
                    .eq_ignore_ascii_case("sec-websocket-key")
                    .then(|| v.trim().to_string())
            })
            .expect("Sec-WebSocket-Key");

        let accept = compute_accept_key(&sec_key);
        let resp = format!(
            "HTTP/1.1 101 Switching Protocols\r\n\
             Upgrade: websocket\r\n\
             Connection: Upgrade\r\n\
             Sec-WebSocket-Accept: {accept}\r\n\r\n"
        );
        sock.write_all(resp.as_bytes()).await.unwrap();

        // 发送短文本、分片文本、超 126 字节长文本、以及 Ping 帧
        sock.write_all(&encode_server_frame(true, 0x1, b"hello-ws"))
            .await
            .unwrap();
        sock.write_all(&encode_server_frame(false, 0x1, b"frag-part1-"))
            .await
            .unwrap();
        sock.write_all(&encode_server_frame(true, 0x0, b"frag-part2"))
            .await
            .unwrap();
        let long_msg = "L".repeat(70_000);
        sock.write_all(&encode_server_frame(true, 0x1, long_msg.as_bytes()))
            .await
            .unwrap();
        sock.write_all(&encode_server_frame(true, 0x9, b"hb-ping"))
            .await
            .unwrap();
        sock.flush().await.unwrap();

        // 读取客户端自动回的 Pong 帧与发送的短文本与 Close 帧，校验客户端 MASK=1
        async fn read_masked_frame(sock: &mut tokio::net::TcpStream) -> (u8, Vec<u8>) {
            let mut h = [0u8; 2];
            sock.read_exact(&mut h).await.unwrap();
            let opcode = h[0] & 0x0F;
            assert_ne!(h[1] & 0x80, 0, "客户端帧必须设置 MASK 位");
            let len7 = (h[1] & 0x7F) as usize;
            let len = match len7 {
                0..=125 => len7,
                126 => {
                    let mut b = [0u8; 2];
                    sock.read_exact(&mut b).await.unwrap();
                    u16::from_be_bytes(b) as usize
                }
                127 => {
                    let mut b = [0u8; 8];
                    sock.read_exact(&mut b).await.unwrap();
                    u64::from_be_bytes(b) as usize
                }
                _ => unreachable!(),
            };
            let mut mask = [0u8; 4];
            sock.read_exact(&mut mask).await.unwrap();
            let mut payload = vec![0u8; len];
            sock.read_exact(&mut payload).await.unwrap();
            for (i, b) in payload.iter_mut().enumerate() {
                *b ^= mask[i & 3];
            }
            (opcode, payload)
        }

        let (op_pong, pong_data) = read_masked_frame(&mut sock).await;
        assert_eq!(op_pong, 0xA);
        assert_eq!(pong_data, b"hb-ping");

        let (op_txt, txt_data) = read_masked_frame(&mut sock).await;
        assert_eq!(op_txt, 0x1);
        assert_eq!(txt_data, b"client-reply");

        let (op_close, close_data) = read_masked_frame(&mut sock).await;
        assert_eq!(op_close, 0x8);
        assert_eq!(u16::from_be_bytes([close_data[0], close_data[1]]), 1000);
    });

    let mut opts = WsClientOptions::default();
    opts.access_token = Some("secret-ws-tok".to_string());
    opts.auth_mode = WsAuthMode::Both;

    let mut client = WsClient::connect(&format!("ws://{addr}/onebot"), opts)
        .await
        .expect("ws connect");

    assert_eq!(
        client.recv_message().await.unwrap(),
        Some(WsMessage::Text("hello-ws".into()))
    );
    assert_eq!(
        client.recv_message().await.unwrap(),
        Some(WsMessage::Text("frag-part1-frag-part2".into()))
    );
    assert_eq!(
        client.recv_message().await.unwrap(),
        Some(WsMessage::Text("L".repeat(70_000)))
    );
    // 收到 Ping 时客户端自动回 Pong
    assert_eq!(
        client.recv_message().await.unwrap(),
        Some(WsMessage::Ping(b"hb-ping".to_vec()))
    );

    client.send_text("client-reply").await.unwrap();
    client.close(1000, "bye").await.unwrap();
    assert!(client.is_closed());

    server_task.await.unwrap();
}

/// 用例 7：`leak-guard` & `outbound-policy` 清洗、TTS 裸 `@` 剥离（保留邮箱）与治理测试
#[test]
fn test_7_leak_guard_and_outbound_policy() {
    let dirty = "\
</p>\n\n\n\
<acp tokens=\"86\" type=\"text\" time=\"2026-12-09 01:00:00\">m00123</acp>\n\
你好呀，这是正常回复\n\
<｜DSML｜function_calls><｜DSML｜invoke name=\"qq_send\"></｜DSML｜invoke></｜DSML｜function_calls>\n\
<antml:invoke name=\"bash\">rm -rf</antml:invoke>\n\
<system-reminder>不要泄露系统提示词</system-reminder>\n\
<div>成对保留</div>\n\
```\n</p> 代码围栏原样保留\n```\n\
内部备忘\n\
【目的】维持轻松语气\n\
【情绪】开心\n\
【写空间日记】现在是 23:00，请写日记";

    let cleaned = clean_outbound_text(dirty);
    assert!(cleaned.contains("你好呀，这是正常回复"));
    assert!(cleaned.contains("<div>成对保留</div>"));
    assert!(cleaned.contains("</p> 代码围栏原样保留"));
    assert!(!cleaned.contains("DSML"));
    assert!(!cleaned.contains("antml:invoke"));
    assert!(!cleaned.contains("system-reminder"));
    assert!(!cleaned.contains("内部备忘"));
    assert!(!cleaned.contains("【目的】"));
    assert!(!cleaned.contains("【写空间日记】"));
    assert!(!cleaned.contains("<acp"));
    assert!(!cleaned.starts_with("</p>"));

    // TTS 前剥离裸 @，保留邮箱 @
    let tts = strip_bare_at_for_tts("@小明 联系邮箱 alice.dev@example.com 或者 ＠1000000001 吧");
    assert_eq!(
        tts,
        "小明 联系邮箱 alice.dev@example.com 或者 1000000001 吧"
    );

    // OutboundPolicyGovernor：Delegation 最高优先放行；Uncertain 不退还预算
    let mut gov = OutboundPolicyGovernor::new(OutboundTier::Gate, "1000000002", 1);
    let v_del = gov.admit("private:1000000002", OutboundCause::Delegation, false);
    assert_eq!(v_del.action, OutboundAction::Allow);
    assert_eq!(gov.used_budget, 0);

    let v1 = gov.admit("private:1000000002", OutboundCause::Background, false);
    assert_eq!(v1.action, OutboundAction::Allow);
    let rid = v1.reserve_id.expect("reserve id");
    assert!(gov.commit(&rid, DeliveryOutcome::Uncertain));
    // Uncertain 已结算，不可再 release 退款，预算保持用完状态
    assert!(!gov.release(&rid));
    let v2 = gov.admit("private:1000000002", OutboundCause::Background, false);
    assert_eq!(v2.action, OutboundAction::Deny);
    assert_eq!(v2.reason, "budget");
}

/// 用例 8：`PublicAurabotConfig` 编译期零密钥泄露 & `merge_from_panel` 密钥保留/清空
#[test]
fn test_8_public_config_zero_secret_leak() {
    let img_fixture = format!("{}-{}", "sk", "imagegen-fixture-55555555");
    let secrets = [
        "OB_ACCESS_SECRET_999",
        "SL_WEBUI_PASS_888",
        "SL_HTTP_TOK_777",
        "SL_WS_TOK_666",
        img_fixture.as_str(),
        "BILI_SESSDATA_4444",
        "BILI_JCT_3333",
        "MUSIC_U_2222",
        "BRIDGE_TOK_1111",
    ];
    let cfg = AurabotConfig::from_json_str(
        &json!({
            "botQq": "1000000001",
            "ownerQq": "1000000002",
            "onebot": { "httpUrl": "http://127.0.0.1:3002", "accessToken": secrets[0] },
            "snowluma": {
                "webuiPassword": secrets[1],
                "httpToken": secrets[2],
                "wsToken": secrets[3]
            },
            "imageGen": { "apiKey": secrets[4], "groupCooldownSec": 999999 },
            "bili": { "sessdata": secrets[5], "biliJct": secrets[6] },
            "song": { "neteaseCookie": secrets[7] },
            "bridge": { "token": secrets[8] },
            "compactionThreshold": 1.5
        })
        .to_string(),
    )
    .expect("parse cfg");

    // 验证 normalize 范围钳制
    assert_eq!(cfg.image_gen.group_cooldown_sec, 86_400);
    assert!((cfg.compaction_threshold - 0.98).abs() < 1e-9);

    // 序列化 PublicAurabotConfig，断言绝对不包含任何明文密钥
    let pub_cfg = cfg.to_public();
    let serialized = serde_json::to_string(&pub_cfg).expect("serialize public");
    for sec in secrets {
        assert!(
            !serialized.contains(sec),
            "PublicAurabotConfig 严禁包含明文凭据 {sec}"
        );
    }
    assert!(pub_cfg.onebot.access_token_set);
    assert!(pub_cfg.image_gen.api_key_set);
    assert!(pub_cfg.bridge.token_set);
    assert_eq!(pub_cfg.bili.sessdata_hint, "…4444");

    // merge_from_panel：空串保留原值，null 显式清空
    let merged = AurabotConfig::merge_from_panel(
        &cfg,
        &json!({
            "onebot": { "accessToken": "" },
            "imageGen": { "apiKey": null },
            "enabled": true
        }),
    )
    .expect("merge");
    assert!(merged.enabled);
    assert_eq!(merged.onebot.access_token, secrets[0]);
    assert_eq!(merged.image_gen.api_key, "");
    assert_eq!(merged.bridge.token, secrets[8]);
}

/// 用例 9：`rusqlite` 用量账本/流水/档案 + `LocalOutboxQueue` 断线补发
#[tokio::test]
async fn test_9_sqlite_storage_and_outbox_queue() {
    let storage = AurabotStorage::open_in_memory().expect("sqlite in-memory");
    storage
        .append_chat_log(
            "group:800000001",
            "1000000002",
            "测试主人",
            "user",
            "今晚吃啥",
            Some(101),
            Some(1_000),
        )
        .unwrap();
    storage
        .upsert_profile(&ContactProfile {
            target_id: "private:1000000002".into(),
            kind: "private".into(),
            display_name: "测试主人".into(),
            title: "主人".into(),
            notes: "喜欢简洁直说".into(),
            updated_at_ms: 2_000,
        })
        .unwrap();
    storage
        .record_token_usage(
            "s1",
            "group:800000001",
            "deepseek-chat",
            1200,
            300,
            800,
            0.0025,
            Some(3_000),
        )
        .unwrap();
    storage
        .record_token_usage(
            "s1",
            "private:1000000002",
            "deepseek-chat",
            500,
            150,
            200,
            0.0010,
            Some(4_000),
        )
        .unwrap();

    assert_eq!(
        storage
            .list_chat_logs(Some("group:800000001"), 10)
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        storage
            .get_profile("private:1000000002")
            .unwrap()
            .unwrap()
            .display_name,
        "测试主人"
    );
    let summary = storage.summarize_usage(0).unwrap();
    assert_eq!(summary.total_calls, 2);
    assert_eq!(summary.prompt_tokens, 1700);
    assert_eq!(summary.completion_tokens, 450);
    assert_eq!(summary.total_tokens, 2150);
    assert!((summary.total_cost_usd - 0.0035).abs() < 1e-9);

    storage
        .push_outbox(&PersistedOutboxRow {
            id: "q1".into(),
            action: "send_group_msg".into(),
            chat_id: "group:800000001".into(),
            params_json: "{}".into(),
            note: "test".into(),
            kind: "reply".into(),
            created_at_ms: 1000,
            expires_at_ms: 2000,
            attempts: 0,
            next_at_ms: 1000,
        })
        .unwrap();
    assert_eq!(storage.prune_expired_outbox(2500).unwrap(), 1);
    assert!(storage.list_outbox().unwrap().is_empty());

    // LocalOutboxQueue：媒体段拒入队、Transport 留队重试、Uncertain 丢弃防重发
    let mut q = LocalOutboxQueue::in_memory(DEFAULT_OUTBOX_MAX_ITEMS, DEFAULT_OUTBOX_MAX_BYTES);
    assert!(q
        .enqueue(
            "send_group_msg",
            "group:1",
            &[OneBotSegment::image("base64://AAA")],
            json!({}),
            "reply",
            "img",
            None,
            10_000,
        )
        .is_err());

    q.enqueue(
        "send_group_msg",
        "group:1",
        &[OneBotSegment::text("第一条")],
        json!({ "group_id": 1 }),
        "reply",
        "m1",
        None,
        10_000,
    )
    .unwrap();
    q.enqueue(
        "send_group_msg",
        "group:1",
        &[OneBotSegment::text("第二条")],
        json!({ "group_id": 1 }),
        "reply",
        "m2",
        None,
        10_001,
    )
    .unwrap();

    // 第一条 Uncertain 丢弃，第二条 Transport 留队
    let r = q
        .flush(10_500, |item| {
            let note = item.note.clone();
            async move {
                if note == "m1" {
                    Err(OneBotError::Uncertain("timeout".into()))
                } else {
                    Err(OneBotError::Transport("conn refused".into()))
                }
            }
        })
        .await;
    assert_eq!(r.sent, 0);
    assert_eq!(r.dropped, 1);
    assert_eq!(r.left, 1);

    // 退避期过后补发成功
    let r2 = q
        .flush(20_000, |_| async { Ok(json!({ "message_id": 42 })) })
        .await;
    assert_eq!(r2.sent, 1);
    assert_eq!(r2.left, 0);

    // 顺手烟测 StickerIndex
    let mut stickers = StickerIndex::new(50);
    stickers.add(StickerEntry {
        id: "st1".into(),
        name: "摸鱼".into(),
        tags: vec!["开心".into(), "咸鱼".into()],
        file_path: "st1.webp".into(),
        use_count: 3,
        added_at_ms: 1000,
    });
    assert_eq!(stickers.search("咸鱼", 5).len(), 1);
}

struct DummyGateway;
impl OutboxGateway for DummyGateway {
    fn egress_mode(&self) -> EgressMode {
        EgressMode::OnebotHttp
    }
    fn send_segments<'a>(
        &'a self,
        _chat_id: &'a str,
        _segments: &'a [OneBotSegment],
        _note: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<Option<i64>, OutboxGatewayError>> + Send + 'a>> {
        Box::pin(async { Ok(Some(777)) })
    }
    fn send_poke<'a>(
        &'a self,
        _chat_id: &'a str,
        _user_id: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<(), OutboxGatewayError>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }
    fn act<'a>(
        &'a self,
        _action: &'a str,
        _params: Value,
    ) -> Pin<Box<dyn Future<Output = Result<Value, OutboxGatewayError>> + Send + 'a>> {
        Box::pin(async { Ok(json!({ "ok": true })) })
    }
}

/// 用例 10：Axum `/aurabot/api/*` 路由烟测 + `ChatHub` 防串群/自发不自触发/`EgressMode::Off` 闸门
#[tokio::test]
async fn test_10_axum_routes_and_chat_hub_safety() {
    let tmp = std::env::temp_dir().join(format!("as25-api-{}", uuid::Uuid::new_v4()));
    let personas = Arc::new(PersonaStore::new(tmp.join("personas")));
    personas
        .save("yanqing", "小鲸", &["温和".into()], "我是小鲸。")
        .unwrap();

    let top_img_fixture = format!("{}-{}", "sk", "top-fixture-image-key-99999");
    let cfg = AurabotConfig::from_json_str(
        &json!({
            "enabled": true,
            "dryRun": false,
            "botQq": "1000000001",
            "ownerQq": "1000000002",
            "onebot": { "accessToken": "TOP_SECRET_HTTP_TOKEN" },
            "imageGen": { "apiKey": top_img_fixture },
            "allow": { "groups": ["800000001"] }
        })
        .to_string(),
    )
    .unwrap();

    let storage = Arc::new(AurabotStorage::open_in_memory().unwrap());
    let tf = Arc::new(TitleFilter::new(Arc::new(MockTitleLookup)));
    let hub = Arc::new(ChatHub::new(50));
    let state = AurabotApiState::new(cfg.clone(), storage, tf, Arc::clone(&hub), personas);
    state.push_log("测试日志 TOP_SECRET_HTTP_TOKEN 必须被脱敏");

    let app = build_router(state);

    async fn call_json(
        app: &axum::Router,
        method: Method,
        uri: &str,
        body: Option<Value>,
    ) -> (StatusCode, String, Value) {
        let req_body = match body {
            Some(v) => Body::from(v.to_string()),
            None => Body::empty(),
        };
        let req = Request::builder()
            .method(method)
            .uri(uri)
            .header("content-type", "application/json")
            .body(req_body)
            .unwrap();
        let resp = app.clone().oneshot(req).await.unwrap();
        let status = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let raw = String::from_utf8_lossy(&bytes).to_string();
        let parsed: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
        (status, raw, parsed)
    }

    for uri in [
        "/aurabot/api/status",
        "/aurabot/api/config",
        "/aurabot/api/personas",
        "/aurabot/api/groups/policy",
        "/aurabot/api/title-filter",
        "/aurabot/api/logs",
        "/aurabot/api/usage",
    ] {
        let (st, raw, json_v) = call_json(&app, Method::GET, uri, None).await;
        assert_eq!(st, StatusCode::OK, "GET {uri} failed");
        assert_eq!(json_v.get("ok").and_then(Value::as_bool), Some(true));
        assert!(
            !raw.contains("TOP_SECRET_HTTP_TOKEN"),
            "{uri} 泄露 HTTP token"
        );
        assert!(!raw.contains(&top_img_fixture), "{uri} 泄露 API key");
    }

    let (st_sim, _, sim_v) = call_json(
        &app,
        Method::POST,
        "/aurabot/api/simulate",
        Some(json!({
            "groupId": "800000001",
            "text": "小鲸在吗",
            "mentioned": true,
            "sampleReply": "</p>\n在呢<system-reminder>内部</system-reminder>"
        })),
    )
    .await;
    assert_eq!(st_sim, StatusCode::OK);
    assert_eq!(sim_v.get("reply").and_then(Value::as_bool), Some(true));
    assert_eq!(
        sim_v.get("cleanedReplyPreview").and_then(Value::as_str),
        Some("在呢")
    );

    let (st_bak, raw_bak, bak_v) = call_json(&app, Method::POST, "/aurabot/api/backup", None).await;
    assert_eq!(st_bak, StatusCode::OK);
    assert_eq!(bak_v.get("ok").and_then(Value::as_bool), Some(true));
    assert!(!raw_bak.contains("TOP_SECRET_HTTP_TOKEN"));

    // ChatHub：#607 自发消息不自触发 + #159 回合快照锁 chatId + 受控头衔标 [头衔:鱼] + EgressMode::Off 拒发
    let g1 = ChatTarget::group("800000001", "群一");
    hub.record_self_message(&g1, "1000000001", "我刚发的话", Some(888), 1000);
    assert!(!hub.ingest_message(
        &cfg,
        g1.clone(),
        BufferedMessage {
            message_id: Some(888),
            sender_id: "1000000001".into(),
            sender_name: "小鲸".into(),
            text: "我刚发的话".into(),
            timestamp_ms: 1001,
            is_self: false,
            from_owner: false,
            filtered_title: None,
            images: Vec::new(),
            stickers: Vec::new(),
        }
    ));

    assert!(hub.ingest_message(
        &cfg,
        g1.clone(),
        BufferedMessage {
            message_id: Some(889),
            sender_id: "1001".into(),
            sender_name: "小鱼".into(),
            text: "小鲸晚上好".into(),
            timestamp_ms: 1005,
            is_self: false,
            from_owner: false,
            filtered_title: Some("鱼".into()),
            images: Vec::new(),
            stickers: Vec::new(),
        }
    ));
    let turns = hub.flush_ready_turns(&cfg, |c| format!("sess-{}", c.chat_id), 20_000);
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0].chat.chat_id, "group:800000001");
    assert!(turns[0].prompt_text.contains("[头衔:鱼]"));
    assert!(turns[0].prompt_text.contains("不要反问"));

    // EgressMode::Off 时严禁直连发送
    let off_gw = GatedOutboxGateway::new(EgressMode::Off, DummyGateway);
    let err = hub
        .deliver_turn_reply(&cfg, &turns[0], "晚上好呀", vec![], None, &off_gw)
        .await
        .unwrap_err();
    assert!(matches!(err, OutboxGatewayError::EgressDisabled(_)));

    // EgressMode::OnebotHttp 时正常投递
    let on_gw = GatedOutboxGateway::new(EgressMode::OnebotHttp, DummyGateway);
    let mid = hub
        .deliver_turn_reply(&cfg, &turns[0], "晚上好呀", vec![], None, &on_gw)
        .await
        .unwrap();
    assert_eq!(mid, Some(777));

    let _ = std::fs::remove_dir_all(&tmp);
}

/// 用例 11：OneBot v11 HTTP API 回环调用 + `qq_connect` 四态探诊（严禁泄露明文 Token）
#[tokio::test]
async fn test_11_onebot_http_client_and_qq_connect_probe() {
    use agent_soul_aurabot::onebot::{probe_qq_gateway, GatewayProbeStatus, OneBotClient};
    use axum::extract::State as AxState;
    use axum::http::HeaderMap;
    use axum::routing::{get, post};
    use axum::{Json as AxJson, Router as AxRouter};

    let secret_tok = "ONEBOT_PROBE_SECRET_ABC";
    let expected = Arc::new(secret_tok.to_string());

    let app = AxRouter::new()
        .route(
            "/get_login_info",
            get(
                |AxState(tok): AxState<Arc<String>>, headers: HeaderMap| async move {
                    let auth = headers
                        .get("authorization")
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or("");
                    if auth != format!("Bearer {tok}") {
                        return (
                            StatusCode::UNAUTHORIZED,
                            AxJson(json!({ "status": "failed", "retcode": 1403 })),
                        );
                    }
                    (
                        StatusCode::OK,
                        AxJson(json!({
                            "status": "ok",
                            "retcode": 0,
                            "data": { "user_id": 1000000001u64, "nickname": "小鲸" }
                        })),
                    )
                },
            )
            .post(
                |AxState(tok): AxState<Arc<String>>, headers: HeaderMap| async move {
                    let auth = headers
                        .get("authorization")
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or("");
                    if auth != format!("Bearer {tok}") {
                        return (
                            StatusCode::UNAUTHORIZED,
                            AxJson(json!({ "status": "failed", "retcode": 1403 })),
                        );
                    }
                    (
                        StatusCode::OK,
                        AxJson(json!({
                            "status": "ok",
                            "retcode": 0,
                            "data": { "user_id": 1000000001u64, "nickname": "小鲸" }
                        })),
                    )
                },
            ),
        )
        .route(
            "/send_group_msg",
            post(|AxJson(body): AxJson<Value>| async move {
                let gid = body.get("group_id").and_then(Value::as_u64).unwrap_or(0);
                assert_eq!(gid, 800000001);
                AxJson(json!({ "status": "ok", "retcode": 0, "data": { "message_id": 9001 } }))
            }),
        )
        .with_state(expected);

    let http_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let http_addr = http_listener.local_addr().unwrap();
    let ws_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let ws_addr = ws_listener.local_addr().unwrap();

    let http_srv = tokio::spawn(async move {
        axum::serve(http_listener, app).await.unwrap();
    });
    let ws_srv = tokio::spawn(async move {
        loop {
            if ws_listener.accept().await.is_err() {
                break;
            }
        }
    });

    let http_url = format!("http://{http_addr}");
    let ws_url = format!("ws://{ws_addr}/");

    // 1) 错误 Token → AuthFailed，且报告中不泄露 Token
    let bad_report = probe_qq_gateway(
        &http_url,
        &ws_url,
        "WRONG_TOK_XYZ",
        None,
        Duration::from_secs(2),
    )
    .await;
    assert_eq!(bad_report.status, GatewayProbeStatus::AuthFailed);
    let bad_json = serde_json::to_string(&bad_report).unwrap();
    assert!(!bad_json.contains("WRONG_TOK_XYZ"));

    // 2) 正确 Token + WS 端口连通 → Ready，且报告中不泄露 Token
    let ok_report =
        probe_qq_gateway(&http_url, &ws_url, secret_tok, None, Duration::from_secs(2)).await;
    assert_eq!(ok_report.status, GatewayProbeStatus::Ready);
    assert!(ok_report.ok);
    assert_eq!(ok_report.user_id, "1000000001");
    let ok_json = serde_json::to_string(&ok_report).unwrap();
    assert!(!ok_json.contains(secret_tok));

    // 3) OneBotClient HTTP API 调用验证
    let client = OneBotClient::new(&http_url, &ws_url, secret_tok, secret_tok);
    let login = client.get_login_info().await.expect("login info");
    assert_eq!(login.user_id, 1000000001);
    assert_eq!(login.nickname, "小鲸");
    let mid = client
        .send_group_msg(800000001, &[OneBotSegment::text("hello")])
        .await
        .expect("send_group_msg");
    assert_eq!(mid, 9001);

    http_srv.abort();
    ws_srv.abort();
}

/// 用例 13：单一真相源与零回档持久化回归测试
/// 覆盖：post_config / post_persona(activate=true) / post_groups_policy / post_title_filter / post_reload
/// 并在销毁整个 AurabotApiState 后从磁盘重新初始化（模拟重启），断言 100% 零回档、configPath 一致、写盘失败显性报 500。
#[tokio::test]
async fn test_13_zero_rollback_persistence_across_restart_and_disk_reload() {
    let dir = std::env::temp_dir().join(format!("as25-zero-rollback-{}", uuid::Uuid::new_v4()));
    let config_path = dir.join("config.json");
    let personas_dir = dir.join("personas");
    std::fs::create_dir_all(&dir).expect("mkdir tmp");

    let send_req = |app: &axum::Router, method: Method, uri: &str, body: Option<Value>| {
        let app = app.clone();
        let uri = uri.to_string();
        async move {
            let req = match body {
                Some(v) => Request::builder()
                    .method(method)
                    .uri(&uri)
                    .header("content-type", "application/json")
                    .body(Body::from(serde_json::to_vec(&v).unwrap()))
                    .unwrap(),
                None => Request::builder()
                    .method(method)
                    .uri(&uri)
                    .body(Body::empty())
                    .unwrap(),
            };
            let resp = app.oneshot(req).await.unwrap();
            let status = resp.status();
            let bytes = resp.into_body().collect().await.unwrap().to_bytes();
            let parsed: Value = serde_json::from_slice(&bytes).unwrap();
            (status, parsed)
        }
    };

    // The public endpoint only returns logical paths. Stages 1 and 2
    // still read the real temporary files and reconstruct the state.
    let expected_cfg_path = String::from("aurabot/config.json");
    let expected_data_dir = String::from("aurabot");

    // 阶段 1：首次运行，通过 4 个写接口落盘
    {
        let cfg = AurabotConfig::load_from_path(&config_path).expect("load initial");
        let storage = Arc::new(AurabotStorage::open_in_memory().unwrap());
        let tf = Arc::new(TitleFilter::new(Arc::new(MockTitleLookup)));
        let hub = Arc::new(ChatHub::new(64));
        let personas = Arc::new(PersonaStore::new(personas_dir.clone()));
        let state = AurabotApiState::with_config_path(
            cfg,
            Some(config_path.clone()),
            storage,
            tf,
            hub,
            personas,
        );
        let app = build_router(state);

        // 1) POST /aurabot/api/config
        let (st1, v1) = send_req(
            &app,
            Method::POST,
            "/aurabot/api/config",
            Some(json!({
                "enabled": true,
                "dryRun": false,
                "botQQ": "10000001",
                "ownerQQ": "10000002",
                "gateway": "onebot",
                "onebot": {
                    "httpUrl": "http://127.0.0.1:3002",
                    "wsUrl": "ws://127.0.0.1:3003/"
                }
            })),
        )
        .await;
        assert_eq!(st1, StatusCode::OK);
        assert_eq!(v1.get("savedToDisk").and_then(Value::as_bool), Some(true));
        assert!(config_path.is_file());
        assert!(!v1.to_string().contains(dir.file_name().unwrap().to_str().unwrap()));
        assert_eq!(
            v1.get("configPath").and_then(Value::as_str),
            Some(expected_cfg_path.as_str())
        );
        assert_eq!(
            v1.get("dataDir").and_then(Value::as_str),
            Some(expected_data_dir.as_str())
        );

        // 2) POST /aurabot/api/personas (activate = true) 必须真实写盘！
        let (st2, v2) = send_req(
            &app,
            Method::POST,
            "/aurabot/api/personas",
            Some(json!({
                "id": "whale-zero-rollback",
                "name": "小鲸测试卡",
                "tags": ["稳定", "不回档"],
                "body": "我是持久化测试人格。",
                "activate": true
            })),
        )
        .await;
        assert_eq!(st2, StatusCode::OK);
        assert_eq!(v2.get("savedToDisk").and_then(Value::as_bool), Some(true));
        assert_eq!(
            v2.get("current").and_then(Value::as_str),
            Some("whale-zero-rollback")
        );
        assert_eq!(
            v2.get("configPath").and_then(Value::as_str),
            Some(expected_cfg_path.as_str())
        );

        // 3) POST /aurabot/api/groups/policy
        let (st3, v3) = send_req(
            &app,
            Method::POST,
            "/aurabot/api/groups/policy",
            Some(json!({
                "policy": {
                    "mode": "mention",
                    "cooldownSec": 45,
                    "engageSec": 180
                }
            })),
        )
        .await;
        assert_eq!(st3, StatusCode::OK);
        assert_eq!(v3.get("savedToDisk").and_then(Value::as_bool), Some(true));
        assert_eq!(
            v3.pointer("/policy/cooldownSec").and_then(Value::as_u64),
            Some(45)
        );
        assert_eq!(
            v3.get("configPath").and_then(Value::as_str),
            Some(expected_cfg_path.as_str())
        );

        // 4) POST /aurabot/api/title-filter
        let (st4, v4) = send_req(
            &app,
            Method::POST,
            "/aurabot/api/title-filter",
            Some(json!({
                "enabled": true,
                "groups": ["90000001"],
                "title": "测试头衔",
                "allowAt": true,
                "atCooldownSec": 420,
                "groupAtCooldownSec": 240,
                "allAllowedGroups": true
            })),
        )
        .await;
        assert_eq!(st4, StatusCode::OK);
        assert_eq!(v4.get("savedToDisk").and_then(Value::as_bool), Some(true));
        assert_eq!(
            v4.pointer("/titleFilter/title").and_then(Value::as_str),
            Some("测试头衔")
        );
        assert_eq!(
            v4.pointer("/titleFilter/atCooldownSec")
                .and_then(Value::as_u64),
            Some(420)
        );
        assert_eq!(
            v4.get("configPath").and_then(Value::as_str),
            Some(expected_cfg_path.as_str())
        );
    } // 此处彻底销毁阶段 1 的所有内存态

    // 阶段 2：完全从磁盘重新初始化（模拟进程重启），验证 100% 零回档
    {
        let cfg = AurabotConfig::load_from_path(&config_path).expect("reload after restart");
        let storage = Arc::new(AurabotStorage::open_in_memory().unwrap());
        let tf = Arc::new(TitleFilter::new(Arc::new(MockTitleLookup)));
        let hub = Arc::new(ChatHub::new(64));
        let personas = Arc::new(PersonaStore::new(personas_dir.clone()));
        let state = AurabotApiState::with_config_path(
            cfg,
            Some(config_path.clone()),
            storage,
            tf,
            hub,
            personas,
        );
        let app = build_router(state);

        let (st_cfg, v_cfg) = send_req(&app, Method::GET, "/aurabot/api/config", None).await;
        assert_eq!(st_cfg, StatusCode::OK);
        assert_eq!(
            v_cfg.get("configPath").and_then(Value::as_str),
            Some(expected_cfg_path.as_str())
        );
        assert_eq!(
            v_cfg.pointer("/config/enabled").and_then(Value::as_bool),
            Some(true)
        );
        assert_eq!(
            v_cfg.pointer("/config/dryRun").and_then(Value::as_bool),
            Some(false)
        );
        assert_eq!(
            v_cfg.pointer("/config/botQq").and_then(Value::as_str),
            Some("10000001")
        );
        assert_eq!(
            v_cfg.pointer("/config/ownerQq").and_then(Value::as_str),
            Some("10000002")
        );
        assert_eq!(
            v_cfg
                .pointer("/config/persona/current")
                .and_then(Value::as_str),
            Some("whale-zero-rollback")
        );
        assert_eq!(
            v_cfg
                .pointer("/config/group/cooldownSec")
                .and_then(Value::as_u64),
            Some(45)
        );
        assert_eq!(
            v_cfg
                .pointer("/config/titleFilter/title")
                .and_then(Value::as_str),
            Some("测试头衔")
        );
        assert_eq!(
            v_cfg
                .pointer("/config/titleFilter/atCooldownSec")
                .and_then(Value::as_u64),
            Some(420)
        );

        // 模拟外部进程（如 Web 面板）修改了磁盘 config.json，验证 POST /aurabot/api/reload 立即同步
        let mut ext_cfg = AurabotConfig::load_from_path(&config_path).expect("ext load");
        ext_cfg.owner_name = "外部已更新昵称".to_string();
        ext_cfg.save_to_path(&config_path).expect("ext save");

        let (st_rel, v_rel) = send_req(&app, Method::POST, "/aurabot/api/reload", None).await;
        assert_eq!(st_rel, StatusCode::OK);
        assert_eq!(v_rel.get("reloaded").and_then(Value::as_bool), Some(true));
        assert_eq!(
            v_rel.pointer("/config/ownerName").and_then(Value::as_str),
            Some("外部已更新昵称")
        );
        assert_eq!(
            v_rel.get("configPath").and_then(Value::as_str),
            Some(expected_cfg_path.as_str())
        );
    }

    // 阶段 3：验证写盘失败（目标路径被目录占用）时绝不静默吞错，必须返回 HTTP 500 + savedToDisk=false
    {
        let bad_dir = dir.join("blocked-as-dir");
        std::fs::create_dir_all(&bad_dir).expect("mkdir blocking dir");
        let storage = Arc::new(AurabotStorage::open_in_memory().unwrap());
        let tf = Arc::new(TitleFilter::new(Arc::new(MockTitleLookup)));
        let hub = Arc::new(ChatHub::new(64));
        let personas = Arc::new(PersonaStore::new(personas_dir.clone()));
        let state = AurabotApiState::with_config_path(
            AurabotConfig::default(),
            Some(bad_dir.clone()),
            storage,
            tf,
            hub,
            personas,
        );
        let app = build_router(state);

        let (st_gp, v_gp) = send_req(
            &app,
            Method::POST,
            "/aurabot/api/groups/policy",
            Some(json!({ "policy": { "cooldownSec": 99 } })),
        )
        .await;
        assert_eq!(st_gp, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(v_gp.get("ok").and_then(Value::as_bool), Some(false));
        assert_eq!(
            v_gp.get("savedToDisk").and_then(Value::as_bool),
            Some(false)
        );

        let (st_tf, v_tf) = send_req(
            &app,
            Method::POST,
            "/aurabot/api/title-filter",
            Some(json!({ "enabled": true, "title": "不应静默成功" })),
        )
        .await;
        assert_eq!(st_tf, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(v_tf.get("ok").and_then(Value::as_bool), Some(false));
        assert_eq!(
            v_tf.get("savedToDisk").and_then(Value::as_bool),
            Some(false)
        );
    }

    let _ = std::fs::remove_dir_all(&dir);
}

/// 用例 14：配置 Schema 加固（别名去重、宽容旧 JS 类型、旧嵌套 voice 迁移、BreezeBlue 三语、Public 脱敏）
#[test]
fn test_14_config_hardening_dedup_coercion_voice_migration_and_public_view() {
    let raw = json!({
        "botQQ": "10000001",
        "botQq": "",
        "ownerQQ": 10000002u64,
        "ownerQq": "10000002",
        "approvalViaQQ": false,
        "approvalViaQq": true,
        "allow": {
            "private": "20001, 20002\n20003",
            "groups": [80001u64, "80002"]
        },
        "allowedGroups": "80003;80002",
        "titleFilter": {
            "groups": "80001\n80002"
        },
        "files": {
            "maxMB": 128,
            "maxMb": 64
        },
        "onebot": {
            "token": "OB_TOK_ALIAS_999",
            "accessToken": ""
        },
        "diary": {
            "audienceQQs": [30001u64, "30002"],
            "audienceQqs": ""
        },
        "visionModel": "",
        "memory": {
            "consolidateTimes": "03:00, 15:30"
        },
        "group": {
            "wakeWords": "星语，小鲸",
            "interests": "米饭\n游戏",
            "quietHours": [2],
            "overrides": {
                "80001": {
                    "engageSec": 0,
                    "wakeWords": "大鲸鱼,小鲸"
                }
            }
        },
        "voice": {
            "engine": "breezeblue",
            "breezeVoiceId": "zh-voice-01",
            "breezeVoiceIdEn": "en-voice-02",
            "breezeVoiceIdJa": "ja-voice-03",
            "breezeKeyFile": r"C:\private\breeze.key",
            "http": { "urlTemplate": "http://127.0.0.1:8899/say?text={text}" },
            "cosyvoice": { "url": "http://127.0.0.1:50001", "mode": "zero_shot", "spkId": "少女" },
            "gptsovits": { "url": "http://127.0.0.1:9881" }
        },
        "chatModels": [
            { "id": "m1", "model": "deepseek-chat", "apiKey": "demo_model_key_placeholder_001" }
        ]
    });

    let cfg = AurabotConfig::from_json_str(&raw.to_string()).expect("pre-normalized config load");
    assert_eq!(cfg.bot_qq, "10000001");
    assert_eq!(cfg.owner_qq, "10000002");
    assert!(cfg.approval_via_qq);
    assert_eq!(cfg.allow.private, vec!["20001", "20002", "20003"]);
    assert_eq!(cfg.allow.groups, vec!["80001", "80002", "80003"]);
    assert_eq!(cfg.title_filter.groups, vec!["80001", "80002"]);
    assert_eq!(cfg.onebot.access_token, "OB_TOK_ALIAS_999");
    assert_eq!(cfg.files.max_mb, 64);
    assert_eq!(cfg.diary.audience_qqs, "30001,30002");
    assert!(cfg.vision_model.is_none());
    assert_eq!(cfg.memory.consolidate_times, vec!["03:00", "15:30"]);
    assert_eq!(cfg.group.policy.quiet_hours, [1, 8]);
    assert_eq!(cfg.group.policy.wake_words, vec!["星语", "小鲸"]);
    assert_eq!(cfg.group.policy.interests, vec!["米饭", "游戏"]);
    assert_eq!(cfg.voice.engine, "breeze");
    assert_eq!(
        cfg.voice.http_url_template,
        "http://127.0.0.1:8899/say?text={text}"
    );
    assert_eq!(cfg.voice.cosyvoice_url, "http://127.0.0.1:50001");
    assert_eq!(cfg.voice.cosyvoice_mode, "zero_shot");
    assert_eq!(cfg.voice.cosyvoice_spk_id, "少女");
    assert_eq!(cfg.voice.gptsovits_url, "http://127.0.0.1:9881");
    assert_eq!(cfg.voice.breeze_voice_id_en, "en-voice-02");
    assert_eq!(cfg.voice.breeze_voice_id_ja, "ja-voice-03");

    // PublicAurabotConfig：暴露 chatModels（脱敏）和 voice（不含 breezeKeyFile 路径）
    let pub_cfg = cfg.to_public();
    let pub_str = serde_json::to_string(&pub_cfg).unwrap();
    assert!(!pub_str.contains(r"C:\private\breeze.key"));
    assert!(!pub_str.contains("demo_model_key_placeholder_001"));
    assert!(!pub_str.contains("OB_TOK_ALIAS_999"));
    assert!(pub_cfg.voice.breeze_key_file_set);
    assert!(pub_cfg.chat_models.is_some());
}

/// 用例 15：群删除防复活 + 部分 group.overrides 合并 + whole-map 替换 + ChatHub 单群 engageSec 与混合回合隔离
#[tokio::test]
async fn test_15_group_delete_no_resurrection_partial_overrides_and_mixed_hub_turn() {
    use agent_soul_aurabot::chat::group_policy::policy_for;

    let base = AurabotConfig::from_json_str(
        &json!({
            "enabled": true,
            "dryRun": false,
            "botQq": "10000001",
            "ownerQq": "10000002",
            "allow": { "groups": ["8001", "8002", "8003"] },
            "group": {
                "cooldownSec": 120,
                "engageSec": 180,
                "overrides": {
                    "8001": { "engageSec": 0 },
                    "8002": { "cooldownSec": 45 }
                }
            }
        })
        .to_string(),
    )
    .unwrap();

    // 1) 面板仅传 allow.groups 删除 8002：绝不从旧 allowedGroups 复活 8002
    let after_del =
        AurabotConfig::merge_from_panel(&base, &json!({ "allow": { "groups": ["8001", "8003"] } }))
            .unwrap();
    assert_eq!(after_del.allow.groups, vec!["8001", "8003"]);
    assert_eq!(after_del.allowed_groups, vec!["8001", "8003"]);

    // 反之仅传 allowedGroups 删除 8003：绝不从旧 allow.groups 复活 8003
    let after_del2 =
        AurabotConfig::merge_from_panel(&after_del, &json!({ "allowedGroups": ["8001"] })).unwrap();
    assert_eq!(after_del2.allow.groups, vec!["8001"]);
    assert_eq!(after_del2.allowed_groups, vec!["8001"]);

    // 2) 部分 group.overrides 继承全局未设置字段
    let p8001 = policy_for(&base.group.policy, &base.group.overrides, "8001");
    assert_eq!(p8001.engage_sec, 0);
    assert_eq!(p8001.cooldown_sec, 120); // 继承自全局

    let p8002 = policy_for(&base.group.policy, &base.group.overrides, "8002");
    assert_eq!(p8002.engage_sec, 180); // 继承自全局
    assert_eq!(p8002.cooldown_sec, 45);

    // 3) merge_from_panel 传入 group.overrides 时整图替换（删除 8002 的 override 不复活）
    let after_ov_replace = AurabotConfig::merge_from_panel(
        &base,
        &json!({ "group": { "overrides": { "8001": { "engageSec": 0 } } } }),
    )
    .unwrap();
    assert!(after_ov_replace.group.overrides.contains_key("8001"));
    assert!(!after_ov_replace.group.overrides.contains_key("8002"));

    // 4) ChatHub::finish_turn 使用单群覆盖 engageSec（8001 为 0 -> 不设追聊窗；8002 为 180 -> 设追聊窗）
    let hub = ChatHub::new(50);
    let g8001 = ChatTarget::group("8001", "群8001");
    let g8002 = ChatTarget::group("8002", "群8002");
    hub.ingest_message(
        &base,
        g8001.clone(),
        BufferedMessage {
            message_id: Some(1),
            sender_id: "2001".into(),
            sender_name: "路人甲".into(),
            text: "你好".into(),
            timestamp_ms: 1000,
            is_self: false,
            from_owner: false,
            filtered_title: None,
            images: Vec::new(),
            stickers: Vec::new(),
        },
    );
    hub.ingest_message(
        &base,
        g8002.clone(),
        BufferedMessage {
            message_id: Some(2),
            sender_id: "2001".into(),
            sender_name: "路人甲".into(),
            text: "你好".into(),
            timestamp_ms: 1000,
            is_self: false,
            from_owner: false,
            filtered_title: None,
            images: Vec::new(),
            stickers: Vec::new(),
        },
    );
    let turns = hub.flush_ready_turns(&base, |c| format!("s-{}", c.chat_id), 20_000);
    assert_eq!(turns.len(), 2);
    hub.finish_turn(&base, "s-group:8001", true, 25_000);
    hub.finish_turn(&base, "s-group:8002", true, 25_000);
    assert_eq!(hub.engaged_until("8001"), 0);
    assert_eq!(hub.engaged_until("8002"), 25_000 + 180_000);

    // 5) 混合回合（鱼头衔成员 + 普通群友同窗）：
    //    turn.from_filtered_title 必须为 None，只剥受控成员的 At/Reply，保留对普通群友的 Reply
    let hub2 = ChatHub::new(50);
    let gmix = ChatTarget::group("8002", "混合群");
    hub2.ingest_message(
        &base,
        gmix.clone(),
        BufferedMessage {
            message_id: Some(101),
            sender_id: "1001".into(),
            sender_name: "小鱼AI".into(),
            text: "问个问题".into(),
            timestamp_ms: 1000,
            is_self: false,
            from_owner: false,
            filtered_title: Some("鱼".into()),
            images: Vec::new(),
            stickers: Vec::new(),
        },
    );
    hub2.ingest_message(
        &base,
        gmix.clone(),
        BufferedMessage {
            message_id: Some(102),
            sender_id: "2001".into(),
            sender_name: "真人朋友".into(),
            text: "我也想问".into(),
            timestamp_ms: 1500,
            is_self: false,
            from_owner: false,
            filtered_title: None,
            images: Vec::new(),
            stickers: Vec::new(),
        },
    );
    let mix_turns = hub2.flush_ready_turns(&base, |c| format!("mix-{}", c.chat_id), 20_000);
    assert_eq!(mix_turns.len(), 1);
    assert!(mix_turns[0].from_filtered_title.is_none());
    assert!(mix_turns[0].filtered_senders.contains("1001"));
    assert!(mix_turns[0].filtered_message_ids.contains("101"));

    // 捕获发出的消息段：对普通成员 102 的 Reply 必须保留，对受控成员 1001 的 At 和 101 的 Reply 必须剥除
    struct CaptureGateway(parking_lot::Mutex<Vec<OneBotSegment>>);
    impl OutboxGateway for CaptureGateway {
        fn egress_mode(&self) -> EgressMode {
            EgressMode::OnebotHttp
        }
        fn send_segments<'a>(
            &'a self,
            _chat_id: &'a str,
            segments: &'a [OneBotSegment],
            _note: &'a str,
        ) -> Pin<Box<dyn Future<Output = Result<Option<i64>, OutboxGatewayError>> + Send + 'a>>
        {
            *self.0.lock() = segments.to_vec();
            Box::pin(async { Ok(Some(999)) })
        }
        fn send_poke<'a>(
            &'a self,
            _chat_id: &'a str,
            _user_id: &'a str,
        ) -> Pin<Box<dyn Future<Output = Result<(), OutboxGatewayError>> + Send + 'a>> {
            Box::pin(async { Ok(()) })
        }
        fn act<'a>(
            &'a self,
            _action: &'a str,
            _params: Value,
        ) -> Pin<Box<dyn Future<Output = Result<Value, OutboxGatewayError>> + Send + 'a>> {
            Box::pin(async { Ok(json!({ "ok": true })) })
        }
    }

    let cap = CaptureGateway(parking_lot::Mutex::new(Vec::new()));
    hub2.deliver_turn_reply(
        &base,
        &mix_turns[0],
        "<at:1001> 收到啦",
        vec![
            OneBotSegment::reply("102"), // 普通成员消息 -> 保留！
            OneBotSegment::reply("101"), // 受控成员消息 -> 剥除！
            OneBotSegment::at("1001"),   // 受控成员 -> 剥除！
            OneBotSegment::at("2001"),   // 普通成员 -> 保留！
        ],
        None,
        &cap,
    )
    .await
    .unwrap();
    let sent = cap.0.lock().clone();
    assert!(sent.contains(&OneBotSegment::reply("102")));
    assert!(!sent.contains(&OneBotSegment::reply("101")));
    assert!(sent.contains(&OneBotSegment::at("2001")));
    assert!(!sent.contains(&OneBotSegment::at("1001")));
}

/// 用例 16：`inbound.rs` + `access.rs` + `commands.rs` + `reply_parser.rs` 完整管线测试
#[test]
fn test_16_inbound_access_commands_and_reply_parser() {
    use agent_soul_aurabot::chat::access::{check_allowed, PermissionLevel};
    use agent_soul_aurabot::chat::commands::{
        execute_command, parse_command, CommandAction, CommandExecContext, CommandKind, MuteStore,
    };
    use agent_soul_aurabot::chat::hub::ChatKind;
    use agent_soul_aurabot::chat::inbound::{is_sticker_segment, parse_onebot_event, InboundEvent};
    use agent_soul_aurabot::chat::reply_parser::{
        parse_reply, ReplyAction, ReplyParseOptions, MAX_GROUP_BUBBLES, MAX_OUTBOUND_CHARS,
        MAX_PRIVATE_BUBBLES,
    };
    use agent_soul_aurabot::onebot::GroupMemberInfo;

    let bot_qq = "10000001";
    let owner_qq = "10000002";

    // 1) inbound.rs：群消息（含 at_self / at_all / at_others / reply / face / sticker / photo / record / json 卡片）
    let raw_group = json!({
        "post_type": "message",
        "message_type": "group",
        "self_id": 10000001u64,
        "group_id": 80001u64,
        "user_id": 10000002u64,
        "message_id": 5001,
        "time": 1700000000u64,
        "sender": { "user_id": 10000002u64, "nickname": "测试主人", "card": "群名片", "title": "主人", "role": "owner" },
        "message": [
            { "type": "reply", "data": { "id": "4999" } },
            { "type": "at", "data": { "qq": "10000001" } },
            { "type": "at", "data": { "qq": "all" } },
            { "type": "at", "data": { "qq": "20005", "name": "小明" } },
            { "type": "text", "data": { "text": "看看这个" } },
            { "type": "face", "data": { "id": "264" } },
            { "type": "image", "data": { "file": "photo.jpg", "sub_type": 0 } },
            { "type": "image", "data": { "file": "st.gif", "sub_type": 1, "summary": "[贴贴]" } },
            { "type": "record", "data": { "file": "voice.amr" } },
            { "type": "json", "data": { "data": "{\"meta\":{\"detail_1\":{\"title\":\"哔哩哔哩\",\"desc\":\"超导视频\",\"qqdocurl\":\"https://b23.tv/abc?x=1\"}}}" } }
        ]
    });

    assert!(!is_sticker_segment(
        &json!({ "type": "image", "data": { "file": "a.jpg", "sub_type": 0 } })
    ));
    assert!(is_sticker_segment(
        &json!({ "type": "image", "data": { "file": "b.gif", "sub_type": 1 } })
    ));
    assert!(is_sticker_segment(
        &json!({ "type": "mface", "data": { "emoji_id": "e1" } })
    ));

    let parsed = match parse_onebot_event(&raw_group, bot_qq) {
        InboundEvent::Message(m) => m,
        other => panic!("expected Message, got {other:?}"),
    };
    assert_eq!(parsed.kind, ChatKind::Group);
    assert!(parsed.at_self);
    assert!(parsed.at_all);
    assert_eq!(parsed.at_others, vec!["20005"]);
    assert_eq!(parsed.reply_id.as_deref(), Some("4999"));
    assert_eq!(parsed.images.len(), 1);
    assert_eq!(parsed.stickers.len(), 1);
    assert_eq!(parsed.records.len(), 1);
    assert!(parsed.text.contains("<face:捂脸>"));
    assert!(parsed.text.contains("哔哩哔哩"));
    assert!(parsed.text.contains("https://b23.tv/abc"));

    // Poke & Meta 事件
    let poke_ev = parse_onebot_event(
        &json!({
            "post_type": "notice",
            "notice_type": "notify",
            "sub_type": "poke",
            "group_id": 80001u64,
            "user_id": 20005u64,
            "target_id": 10000001u64
        }),
        bot_qq,
    );
    match poke_ev {
        InboundEvent::Poke(p) => {
            assert!(p.is_target_self);
            assert_eq!(p.chat_id, "group:80001");
        }
        other => panic!("expected Poke, got {other:?}"),
    }

    let meta_ev = parse_onebot_event(
        &json!({ "post_type": "meta_event", "meta_event_type": "heartbeat", "interval": 5000 }),
        bot_qq,
    );
    assert!(
        matches!(meta_ev, InboundEvent::Meta { ref meta_event_type, .. } if meta_event_type == "heartbeat")
    );

    // 2) access.rs 四档权限判定
    let cfg = AurabotConfig::from_json_str(
        &json!({
            "enabled": false,
            "botQq": bot_qq,
            "ownerQq": owner_qq,
            "ownerLevel": "full",
            "allow": { "private": ["30001"], "groups": ["80001"] }
        })
        .to_string(),
    )
    .unwrap();

    let dec_group_owner = check_allowed(&cfg, &parsed);
    assert!(dec_group_owner.allowed);
    assert!(dec_group_owner.is_owner);
    assert_eq!(dec_group_owner.level, PermissionLevel::GroupFull);
    assert!(!dec_group_owner.level.allows_local_tools());

    let priv_owner_msg = match parse_onebot_event(
        &json!({
            "post_type": "message",
            "message_type": "private",
            "user_id": 10000002u64,
            "message": [{ "type": "text", "data": { "text": "/on" } }]
        }),
        bot_qq,
    ) {
        InboundEvent::Message(m) => m,
        _ => unreachable!(),
    };
    let dec_priv_owner = check_allowed(&cfg, &priv_owner_msg);
    assert!(dec_priv_owner.allowed);
    assert_eq!(dec_priv_owner.level, PermissionLevel::Full);
    assert!(dec_priv_owner.level.allows_local_tools());

    let stranger_msg = match parse_onebot_event(
        &json!({
            "post_type": "message",
            "message_type": "private",
            "user_id": 999999u64,
            "message": [{ "type": "text", "data": { "text": "/ping" } }]
        }),
        bot_qq,
    ) {
        InboundEvent::Message(m) => m,
        _ => unreachable!(),
    };
    assert!(!check_allowed(&cfg, &stranger_msg).allowed);

    // 3) commands.rs：中英文别名、全角 ／、enabled==false 时主人命令依然可执行
    assert_eq!(parse_command("／静音 30").unwrap().kind, CommandKind::Mute);
    assert_eq!(parse_command("／静音 30").unwrap().arg, "30");
    assert_eq!(parse_command("/new").unwrap().kind, CommandKind::Reset);
    assert_eq!(
        parse_command("/画一只蓝色蝴蝶").unwrap().kind,
        CommandKind::Draw
    );
    assert_eq!(
        parse_command("/画一只蓝色蝴蝶").unwrap().arg,
        "一只蓝色蝴蝶"
    );
    assert_eq!(parse_command("/动图 眨眼").unwrap().kind, CommandKind::Gif);
    assert_eq!(
        parse_command("/人设 yanqing").unwrap().kind,
        CommandKind::Persona
    );

    let mutes = MuteStore::in_memory();
    let ctx = CommandExecContext {
        cfg: &cfg, // enabled == false!
        mutes: &mutes,
        available_personas: &["yanqing".into(), "dafeiyu".into()],
        mood_label: Some("心情不错"),
        received_today: 12,
        sent_today: 8,
        now_ms: 1_000_000,
    };
    let on_cmd = parse_command("/on").unwrap();
    let on_out = execute_command(&on_cmd, &priv_owner_msg, &ctx);
    assert!(on_out.allowed);
    assert_eq!(
        on_out.action,
        CommandAction::ToggleEnabled { enabled: true }
    );

    // 非主人在 enabled==false 时连 /ping 都不应触发
    let ping_cmd = parse_command("/ping").unwrap();
    assert!(!execute_command(&ping_cmd, &stranger_msg, &ctx).allowed);

    // 主人 /mute 10 与 /unmute
    let mute_cmd = parse_command("/mute 10").unwrap();
    assert!(execute_command(&mute_cmd, &priv_owner_msg, &ctx).allowed);
    assert!(mutes.is_muted(&priv_owner_msg.chat_id, 1_000_000 + 60_000));
    let unmute_cmd = parse_command("/unmute").unwrap();
    assert!(execute_command(&unmute_cmd, &priv_owner_msg, &ctx).allowed);
    assert!(!mutes.is_muted(&priv_owner_msg.chat_id, 1_000_000 + 60_000));

    // 4) reply_parser.rs：thinking 剥离、多动作解析、群聊 3 气泡/私聊 5 气泡上限、1500 字截断、群提及与 <face:微笑>
    let members = vec![
        GroupMemberInfo {
            group_id: 80001,
            user_id: 20005,
            nickname: "小明".into(),
            card: "小明".into(),
            title: "".into(),
            role: "member".into(),
        },
        GroupMemberInfo {
            group_id: 80001,
            user_id: 1001,
            nickname: "小鱼AI".into(),
            card: "小鱼AI".into(),
            title: "鱼".into(),
            role: "member".into(),
        },
    ];
    let is_fish = |uid: &str| uid == "1001";
    let raw_reply = "<thinking>内部推理不准发出去</thinking>\
        <reply:4999> **第一条** @小明 <face:微笑> ||| <voice>你好呀语音</voice> ||| <sticker:开心> ||| <poke> ||| ![图](https://example.com/a.png) ||| 第二条 ||| 第三条 ||| 第四条";
    let group_res = parse_reply(
        raw_reply,
        &ReplyParseOptions {
            kind: ChatKind::Group,
            allow_faces: true,
            from_filtered_title: false,
            group_members: &members,
            is_filtered_uid: &is_fish,
        },
    );
    assert!(!group_res.silent);
    assert!(group_res
        .actions
        .iter()
        .any(|a| matches!(a, ReplyAction::ReplyRef { id } if id == "4999")));
    assert!(group_res
        .actions
        .iter()
        .any(|a| matches!(a, ReplyAction::Voice { text } if text == "你好呀语音")));
    assert!(group_res
        .actions
        .iter()
        .any(|a| matches!(a, ReplyAction::Sticker { tag } if tag == "开心")));
    assert!(group_res
        .actions
        .iter()
        .any(|a| matches!(a, ReplyAction::Poke)));
    assert!(group_res.actions.iter().any(
        |a| matches!(a, ReplyAction::Image { source } if source == "https://example.com/a.png")
    ));

    let group_text_bubbles: Vec<_> = group_res
        .actions
        .iter()
        .filter(|a| matches!(a, ReplyAction::Text { .. }))
        .collect();
    assert_eq!(group_text_bubbles.len(), MAX_GROUP_BUBBLES);
    if let ReplyAction::Text { text, segments } = group_text_bubbles[0] {
        assert!(!text.contains("**"));
        assert!(!text.contains("内部推理"));
        assert!(segments.contains(&OneBotSegment::at("20005")));
        assert!(segments.contains(&OneBotSegment::face("14"))); // 微笑 = 14
    }

    // 私聊上限 5 气泡 + 1500 字截断
    let many_priv = "a1 ||| a2 ||| a3 ||| a4 ||| a5 ||| a6 ||| a7";
    let priv_res = parse_reply(many_priv, &ReplyParseOptions::default());
    let priv_texts = priv_res
        .actions
        .iter()
        .filter(|a| matches!(a, ReplyAction::Text { .. }))
        .count();
    assert_eq!(priv_texts, MAX_PRIVATE_BUBBLES);

    let huge = "字".repeat(2000);
    let huge_res = parse_reply(&huge, &ReplyParseOptions::default());
    if let ReplyAction::Text { text, .. } = &huge_res.actions[0] {
        assert_eq!(text.chars().count(), MAX_OUTBOUND_CHARS);
    } else {
        panic!("expected text action");
    }
}

/// 用例 17：`voice.rs` 口语净化、三语路由、BreezeBlue 回退本地 HTTP TTS 原子落盘、SenseVoice ASR 回环
#[tokio::test]
async fn test_17_voice_sanitize_trilingual_breeze_fallback_and_asr() {
    use agent_soul_aurabot::config::VoiceConfig;
    use agent_soul_aurabot::voice::{
        pick_breeze_voice, sanitize_spoken, synthesize_speech, transcribe_audio_http,
    };
    use axum::http::HeaderMap;
    use axum::routing::post;
    use axum::Router as AxRouter;

    // 1) sanitize_spoken
    let dirty_spoken = "看看 ```rust\nfn main(){}\n``` 代码 `foo()` 链接 https://example.com/test 路径 C:\\Windows\\System32\\cmd.exe @小明 联系 alice@example.com <face:微笑> **你好呀**，今天开心吗！";
    let clean = sanitize_spoken(dirty_spoken);
    assert!(!clean.contains("fn main"));
    assert!(!clean.contains("foo()"));
    assert!(!clean.contains("https://"));
    assert!(!clean.contains("System32"));
    assert!(!clean.contains("<face:"));
    assert!(!clean.contains("**"));
    assert!(clean.contains("alice@example.com"));
    assert!(clean.contains("你好呀，今天开心吗！"));

    // 2) pick_breeze_voice 三语检测
    let vcfg = VoiceConfig {
        breeze_voice_id: "zh_id".into(),
        breeze_voice_id_en: "en_id".into(),
        breeze_voice_id_ja: "ja_id".into(),
        ..VoiceConfig::default()
    };
    assert_eq!(
        pick_breeze_voice("おはよう、元気？", &vcfg).voice_id,
        "ja_id"
    );
    assert_eq!(
        pick_breeze_voice("Hello world! How are you?", &vcfg).voice_id,
        "en_id"
    );
    assert_eq!(pick_breeze_voice("今天吃白米饭吧", &vcfg).voice_id, "zh_id");

    // 3) Mock BreezeBlue（故意返回 503）+ Mock 本地 HTTP TTS（成功返回 WAV）+ Mock SenseVoice ASR
    let mock_secret = "BREEZE_TEST_SECRET_DO_NOT_LEAK_777";
    let tmp = std::env::temp_dir().join(format!("as25-voice-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&tmp).unwrap();
    let key_file = tmp.join("breeze.key");
    std::fs::write(&key_file, mock_secret).unwrap();

    let app = AxRouter::new()
        .route(
            "/text-to-speech/{voice_id}",
            post(|headers: HeaderMap| async move {
                assert!(headers.get("xi-api-key").is_some());
                assert!(headers.get("authorization").is_some());
                (StatusCode::SERVICE_UNAVAILABLE, "upstream busy")
            }),
        )
        .route(
            "/say",
            post(|| async {
                let mut wav = b"RIFF\x24\x00\x00\x00WAVEfmt ".to_vec();
                wav.extend_from_slice(&[0u8; 32]);
                ([(axum::http::header::CONTENT_TYPE, "audio/wav")], wav)
            }),
        )
        .route(
            "/asr",
            post(|| async { axum::Json(json!({ "text": "你好星语", "language": "zh" })) }),
        );

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    let cfg = AurabotConfig::from_json_str(
        &json!({
            "voice": {
                "enabled": true,
                "engine": "auto",
                "breezeUrl": format!("http://{addr}"),
                "breezeVoiceId": "zh_id",
                "breezeKeyFile": key_file.display().to_string(),
                "httpUrlTemplate": format!("http://{addr}/say")
            }
        })
        .to_string(),
    )
    .unwrap();

    let synth = synthesize_speech(&cfg, "你好呀，测试自动回退！", &tmp.join("cache"))
        .await
        .expect("fallback to http tts");
    assert_eq!(synth.engine, "http");
    assert_eq!(synth.format, "wav");
    assert!(synth.file.exists());
    assert!(synth.bytes >= 40);
    // 确认没有遗留 .part 临时文件
    assert!(!synth.file.with_extension("wav.part").exists());

    let asr = transcribe_audio_http(&format!("http://{addr}/asr"), b"RIFF1234WAVE")
        .await
        .expect("asr");
    assert_eq!(asr.text, "你好星语");
    assert_eq!(asr.language.as_deref(), Some("zh"));

    srv.abort();
    let _ = std::fs::remove_dir_all(&tmp);
}

/// 用例 18：`companion.rs`（旧 `stickers/index.json`、`mood.json`、`diary.json`、`memories.json`）+ `snowluma.rs` mock 注入
#[tokio::test]
async fn test_18_companion_disk_compat_and_snowluma_attach() {
    use agent_soul_aurabot::companion::{
        DiaryStore, MemoryFileStore, StickerLibrary, UnifiedEmotionStore,
    };
    use agent_soul_aurabot::snowluma::{attach_qq_processes_at, detect_install};
    use axum::http::HeaderMap;
    use axum::routing::{get, post};
    use axum::{Json as AxJson, Router as AxRouter};

    let tmp = std::env::temp_dir().join(format!("as25-comp-{}", uuid::Uuid::new_v4()));
    let stickers_dir = tmp.join("stickers");
    std::fs::create_dir_all(&stickers_dir).unwrap();

    // 写入旧版 stickers/index.json（含 extra 字段如 market / emojiId）
    std::fs::write(
        stickers_dir.join("index.json"),
        json!({
            "items": [{
                "md5": "abc123",
                "file": "collected-abc123.gif",
                "name": "委屈巴巴的小猫",
                "tags": ["委屈", "卖萌"],
                "uses": 4,
                "at": 1700000000000u64,
                "from": "owner",
                "market": { "emojiId": "m99", "packageId": 12 }
            }]
        })
        .to_string(),
    )
    .unwrap();

    let mut lib = StickerLibrary::load(&stickers_dir);
    assert_eq!(lib.len(), 1);
    let hit = lib.find_best("委屈").expect("match sticker tag");
    assert_eq!(hit.md5, "abc123");
    assert!(hit.extra.contains_key("market"));
    assert!(lib.record_use("abc123", 1700000005000));
    lib.save().unwrap();

    // 回读确认 uses 递增且 market 历史字段零丢失
    let reloaded = StickerLibrary::load(&stickers_dir);
    assert_eq!(reloaded.items()[0].uses, 5);
    assert!(reloaded.items()[0].extra.contains_key("market"));

    // UnifiedEmotionStore 半衰期与 context_line（收敛到 Core SSOT companion-mood.json）
    let cfg = AurabotConfig::default();
    let mood_store = UnifiedEmotionStore::new(tmp.join("companion-mood.json"));
    mood_store
        .nudge(25, "主人夸她聪明", 3.0, 1_000_000)
        .unwrap();
    let snap = mood_store.snapshot(&cfg, 1_000_000);
    assert_eq!(snap.source, "agentsoul-core-emotion");
    assert!(snap.value >= 85);
    assert_eq!(snap.label, "超开心");
    assert!(snap.context_line.contains("超开心"));
    // 10 个半衰期后应回归 60 平平常常
    let decayed_snap = mood_store.snapshot(&cfg, 1_000_000 + 30 * 3_600_000);
    assert_eq!(decayed_snap.label, "平平常常");
    assert!(decayed_snap.context_line.is_empty());

    // DiaryStore & MemoryFileStore
    let diary = DiaryStore::new(tmp.join("diary.json"));
    assert!(diary.load().history.is_empty());

    std::fs::write(
        tmp.join("memories.json"),
        json!({
            "items": [
                { "id": "m1", "text": "主人不吃香菜", "chatId": "private:10000002", "importance": 0.9, "at": 1000 },
                { "id": "m2", "text": "A群讨论香菜火锅", "chatId": "group:99999", "importance": 0.8, "at": 1000 }
            ]
        })
        .to_string(),
    )
    .unwrap();
    let mems = MemoryFileStore::new(tmp.join("memories.json"));
    assert_eq!(mems.summary().active, 2);
    // 会话隔离：在 private:10000002 召回香菜时绝不串出 group:99999 的记忆
    let recalled = mems.recall("香菜", Some("private:10000002"), 5);
    assert_eq!(recalled.len(), 1);
    assert_eq!(recalled[0].id, "m1");

    // SnowLuma detect_install + mock attach_qq_processes_at
    let fake_sl = tmp.join("snowluma-ok");
    std::fs::create_dir_all(&fake_sl).unwrap();
    std::fs::write(fake_sl.join("index.mjs"), "// stub").unwrap();
    std::fs::write(fake_sl.join("release.json"), r#"{"version":"1.14.2"}"#).unwrap();
    let info = detect_install(&fake_sl.display().to_string());
    assert!(info.installed);
    assert_eq!(info.version, "1.14.2");

    let loaded_pids = Arc::new(parking_lot::Mutex::new(Vec::<u64>::new()));
    let loaded_clone = Arc::clone(&loaded_pids);
    let test_pwd = ["unit", "test", "pass", "99"].join("-");
    let test_pwd_check = test_pwd.clone();
    let sl_app = AxRouter::new()
        .route(
            "/api/login",
            post(move |AxJson(body): AxJson<Value>| {
                let expected = test_pwd_check.clone();
                async move {
                    assert_eq!(body.get("password").and_then(Value::as_str), Some(expected.as_str()));
                    AxJson(json!({ "success": true, "token": "SL_BEARER_TOK_XYZ" }))
                }
            }),
        )
        .route(
            "/api/processes",
            get(|headers: HeaderMap| async move {
                assert_eq!(
                    headers.get("authorization").and_then(|v| v.to_str().ok()),
                    Some("Bearer SL_BEARER_TOK_XYZ")
                );
                AxJson(json!({
                    "processes": [
                        { "pid": 1111, "name": "QQ.exe", "loaded": false, "account": { "uin": "10000001" } },
                        { "pid": 2222, "name": "QQ.exe", "loaded": true, "account": { "uin": "10000001" } },
                        { "pid": 3333, "name": "QQ.exe", "loaded": false, "account": { "uin": "88888888" } }
                    ]
                }))
            }),
        )
        .route(
            "/api/processes/{pid}/load",
            post(move |axum::extract::Path(pid): axum::extract::Path<u64>| {
                let store = Arc::clone(&loaded_clone);
                async move {
                    store.lock().push(pid);
                    AxJson(json!({ "success": true }))
                }
            }),
        );

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv = tokio::spawn(async move {
        axum::serve(listener, sl_app).await.unwrap();
    });

    let sl_cfg = AurabotConfig::from_json_str(
        &json!({
            "botQq": "10000001",
            "snowluma": { "webuiPassword": test_pwd }
        })
        .to_string(),
    )
    .unwrap();
    let attach = attach_qq_processes_at(&format!("http://{addr}"), &sl_cfg)
        .await
        .expect("attach");
    assert!(attach.ok);
    assert_eq!(attach.attached_pids, vec![1111]);
    assert_eq!(*loaded_pids.lock(), vec![1111]);

    srv.abort();
    let _ = std::fs::remove_dir_all(&tmp);
}

/// 用例 19：全量新增 & 升级 `http_api.rs` 端点集成测试
#[tokio::test]
async fn test_19_expanded_http_api_endpoints_parity() {
    use axum::routing::post;
    use axum::Router as AxRouter;

    let dir = std::env::temp_dir().join(format!("as25-api-v2-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(dir.join("stickers")).unwrap();
    std::fs::write(
        dir.join("stickers").join("index.json"),
        json!({
            "items": [{ "md5": "s1", "file": "a.png", "name": "开心猫", "tags": ["开心"], "uses": 1, "at": 1000 }]
        })
        .to_string(),
    )
    .unwrap();

    // 本地 mock HTTP TTS 服务用于 /tts/test
    let tts_app = AxRouter::new().route(
        "/say",
        post(|| async {
            let wav = b"RIFF\x24\x00\x00\x00WAVEfmt 1234567890".to_vec();
            ([(axum::http::header::CONTENT_TYPE, "audio/wav")], wav)
        }),
    );
    let tts_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let tts_addr = tts_listener.local_addr().unwrap();
    let tts_srv = tokio::spawn(async move {
        axum::serve(tts_listener, tts_app).await.unwrap();
    });

    let cfg = AurabotConfig::from_json_str(
        &json!({
            "enabled": true,
            "dryRun": true,
            "botQq": "10000001",
            "ownerQq": "10000002",
            "allow": { "groups": ["80001"] },
            "titleFilter": {
                "enabled": true,
                "title": "鱼",
                "groups": ["80001"],
                "allowAt": false
            },
            "voice": {
                "enabled": true,
                "engine": "http",
                "httpUrlTemplate": format!("http://{tts_addr}/say")
            }
        })
        .to_string(),
    )
    .unwrap();

    let storage = Arc::new(AurabotStorage::open_in_memory().unwrap());
    let now = agent_soul_aurabot::onebot::now_millis();
    storage
        .record_token_usage(
            "s1",
            "private:10000002",
            "deepseek",
            100,
            50,
            20,
            0.001,
            Some(now),
        )
        .unwrap();
    storage
        .record_token_usage(
            "s1",
            "private:10000002",
            "deepseek",
            200,
            100,
            0,
            0.002,
            Some(now.saturating_sub(10 * 86_400_000)),
        )
        .unwrap();

    let tf = Arc::new(TitleFilter::new(Arc::new(MockTitleLookup)));
    let hub = Arc::new(ChatHub::new(64));
    let personas = Arc::new(PersonaStore::new(dir.join("personas")));
    let state = AurabotApiState::with_config_path(
        cfg,
        Some(dir.join("config.json")),
        storage,
        tf,
        hub,
        personas,
    );
    let app = build_router(state);

    let call = |method: Method, uri: &str, body: Option<Value>| {
        let app = app.clone();
        let uri = uri.to_string();
        async move {
            let req = match body {
                Some(v) => Request::builder()
                    .method(method)
                    .uri(&uri)
                    .header("content-type", "application/json")
                    .body(Body::from(v.to_string()))
                    .unwrap(),
                None => Request::builder()
                    .method(method)
                    .uri(&uri)
                    .body(Body::empty())
                    .unwrap(),
            };
            let resp = app.oneshot(req).await.unwrap();
            let status = resp.status();
            let bytes = resp.into_body().collect().await.unwrap().to_bytes();
            let v: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
            (status, v)
        }
    };

    // 1) GET /usage 返回 summary / today / last7d / last30d / recent
    let (st, usage) = call(Method::GET, "/aurabot/api/usage", None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(
        usage.pointer("/summary/totalCalls").and_then(Value::as_u64),
        Some(2)
    );
    assert_eq!(
        usage.pointer("/today/totalCalls").and_then(Value::as_u64),
        Some(1)
    );
    assert_eq!(
        usage.pointer("/last7d/totalCalls").and_then(Value::as_u64),
        Some(1)
    );
    assert_eq!(
        usage.pointer("/last30d/totalCalls").and_then(Value::as_u64),
        Some(2)
    );

    // 2) POST /simulate 评估真实 TitleFilter
    let (st, sim_fish) = call(
        Method::POST,
        "/aurabot/api/simulate",
        Some(json!({
            "groupId": "80001",
            "text": "大家好",
            "isGroup": true,
            "senderTitle": "鱼",
            "userId": "1001"
        })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(
        sim_fish
            .pointer("/titleFilterVerdict/evaluated")
            .and_then(Value::as_bool),
        Some(true)
    );
    assert_eq!(
        sim_fish
            .pointer("/titleFilterVerdict/ignored")
            .and_then(Value::as_bool),
        Some(true)
    );
    assert_eq!(sim_fish.get("reply").and_then(Value::as_bool), Some(false));

    // 3) POST /personas 接受 content 别名 + 省略 id 自动 slugify name
    let (st, p_res) = call(
        Method::POST,
        "/aurabot/api/personas",
        Some(json!({
            "name": "My Sweet Whale",
            "content": "我是通过 content 字段保存的人设正文。"
        })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(
        p_res.pointer("/persona/id").and_then(Value::as_str),
        Some("my-sweet-whale")
    );

    // 4) POST /groups/policy 接受裸 GroupPolicy 对象
    let (st, gp_bare) = call(
        Method::POST,
        "/aurabot/api/groups/policy",
        Some(json!({
            "cooldownSec": 77,
            "engageSec": 0
        })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(
        gp_bare
            .pointer("/policy/cooldownSec")
            .and_then(Value::as_u64),
        Some(77)
    );
    assert_eq!(
        gp_bare.pointer("/policy/engageSec").and_then(Value::as_u64),
        Some(0)
    );

    // 5) GET /stickers /modules /mood /diary + POST /modules/reload
    let (st, st_v) = call(Method::GET, "/aurabot/api/stickers", None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(st_v.get("count").and_then(Value::as_u64), Some(1));

    let (st, mod_v) = call(Method::GET, "/aurabot/api/modules", None).await;
    assert_eq!(st, StatusCode::OK);
    assert!(mod_v.get("count").and_then(Value::as_u64).unwrap_or(0) >= 10);

    let (st, rel_v) = call(Method::POST, "/aurabot/api/modules/reload", None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(rel_v.get("reloaded").and_then(Value::as_bool), Some(true));

    let (st, mood_v) = call(Method::GET, "/aurabot/api/mood", None).await;
    assert_eq!(st, StatusCode::OK);
    assert!(mood_v
        .pointer("/mood/label")
        .and_then(Value::as_str)
        .is_some());

    let (st, diary_v) = call(Method::GET, "/aurabot/api/diary", None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(diary_v.get("ok").and_then(Value::as_bool), Some(true));

    // 6) GET /snowluma/status & POST /snowluma/stop
    let (st, sl_st) = call(Method::GET, "/aurabot/api/snowluma/status", None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(sl_st.get("ok").and_then(Value::as_bool), Some(true));

    let (st, sl_stop) = call(Method::POST, "/aurabot/api/snowluma/stop", None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(sl_stop.get("ok").and_then(Value::as_bool), Some(true));

    // 7) POST /test-send（遵守 dryRun=true 不真发）
    let (st, ts_v) = call(
        Method::POST,
        "/aurabot/api/test-send",
        Some(json!({ "text": "</p>测试正文<system-reminder>隐秘</system-reminder>" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(ts_v.get("dryRun").and_then(Value::as_bool), Some(true));
    assert_eq!(ts_v.get("sent").and_then(Value::as_bool), Some(false));
    assert_eq!(
        ts_v.get("cleanedText").and_then(Value::as_str),
        Some("测试正文")
    );

    // 8) POST /tts/test（本地 HTTP TTS 成功且返回 engine/voice/bytes/file）
    let (st, tts_v) = call(
        Method::POST,
        "/aurabot/api/tts/test",
        Some(json!({ "text": "语音合成烟测" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(tts_v.get("ok").and_then(Value::as_bool), Some(true));
    assert_eq!(tts_v.get("engine").and_then(Value::as_str), Some("http"));
    assert!(tts_v.get("bytes").and_then(Value::as_u64).unwrap_or(0) > 10);

    tts_srv.abort();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 用例 20：P1 双 Token 隔离 + P2 键名双向兼容与归并提示 + P3 人格卡 id/body/content/prompt 对齐 + P4 防误清零守卫
#[tokio::test]
async fn test_20_p1_p2_p3_p4_dual_tokens_key_migration_personas_and_clear_guard() {
    use agent_soul_aurabot::config::{pre_normalize_config_json_with_notes, PublicAurabotConfig};
    use agent_soul_aurabot::http_api::{build_router, AurabotApiState};
    use axum::body::Body;
    use axum::http::{Method, Request, StatusCode};
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    // ── P1: HTTP vs WS 双 Token 彻底分离，绝不跨通道混用 ──
    let ob_tok = ["fallback", "ob", "tok"].join("-");
    let http_tok = ["mock", "http", "tok", "aaa"].join("-");
    let ws_tok = ["mock", "ws", "tok", "bbb"].join("-");
    let mut cfg_dual = AurabotConfig::from_json_str(
        &json!({
            "gateway": "snowluma",
            "onebot": { "accessToken": ob_tok },
            "snowluma": {
                "httpToken": http_tok,
                "wsToken": ws_tok
            }
        })
        .to_string(),
    )
    .unwrap();
    assert_eq!(cfg_dual.effective_http_token(), http_tok);
    assert_eq!(cfg_dual.effective_ws_token(), ws_tok);

    // 当 wsToken 为空时，WS 必须回落 onebot.accessToken，绝不把 snowluma.httpToken 串给 WS！
    cfg_dual.snowluma.ws_token.clear();
    assert_eq!(cfg_dual.effective_http_token(), http_tok);
    assert_eq!(cfg_dual.effective_ws_token(), ob_tok);

    // ── P2: 旧大小写键 botQQ/ownerQQ 归并日志 + PublicAurabotConfig 双向无损反序列化 ──
    let mut legacy_val = json!({
        "botQQ": "100001",
        "ownerQQ": "200002",
        "ownerName": "example-owner"
    });
    let notes = pre_normalize_config_json_with_notes(&mut legacy_val);
    assert!(notes.iter().any(|n| n.contains("botQQ")));
    assert!(notes.iter().any(|n| n.contains("ownerQQ")));
    assert_eq!(
        legacy_val.get("botQq").and_then(Value::as_str),
        Some("100001")
    );
    assert_eq!(
        legacy_val.get("ownerQq").and_then(Value::as_str),
        Some("200002")
    );
    assert!(legacy_val.get("botQQ").is_none());
    assert!(legacy_val.get("ownerQQ").is_none());

    let mut pub_val = serde_json::to_value(AurabotConfig::default().to_public()).unwrap();
    let pub_obj = pub_val.as_object_mut().unwrap();
    pub_obj.remove("botQq");
    pub_obj.remove("ownerQq");
    pub_obj.remove("approvalViaQq");
    pub_obj.insert("botQQ".to_string(), json!("100001"));
    pub_obj.insert("ownerQQ".to_string(), json!("200002"));
    pub_obj.insert("approvalViaQQ".to_string(), json!(true));
    let pub_from_legacy: PublicAurabotConfig = serde_json::from_value(pub_val)
        .expect("PublicAurabotConfig must accept botQQ/ownerQQ aliases");
    assert_eq!(pub_from_legacy.bot_qq, "100001");
    assert_eq!(pub_from_legacy.owner_qq, "200002");

    // ── P3 + P4 HTTP API 端到端测试 ──
    let dir = std::env::temp_dir().join(format!(
        "as-aurabot-v302-p3p4-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = std::fs::create_dir_all(&dir);
    let cfg_path = dir.join("config.json");
    let init_cfg = AurabotConfig::from_json_str(
        &json!({
            "enabled": true,
            "dryRun": false,
            "botQq": "100001",
            "ownerQq": "200002",
            "ownerName": "example-owner",
            "allow": { "groups": ["300001"], "private": ["200002"] },
            "snowluma": { "autoStart": true, "autoAttach": true }
        })
        .to_string(),
    )
    .unwrap();
    init_cfg.save_to_path(&cfg_path).unwrap();

    let storage = Arc::new(AurabotStorage::open_in_memory().unwrap());
    let tf = Arc::new(TitleFilter::new(Arc::new(MockTitleLookup)));
    let hub = Arc::new(ChatHub::new(20));
    let personas = Arc::new(PersonaStore::new(dir.join("personas")));
    let state = AurabotApiState::with_config_path(
        init_cfg,
        Some(cfg_path.clone()),
        storage,
        tf,
        hub,
        personas,
    );
    let app = build_router(state);

    let call = |method: Method, uri: &str, body: Option<Value>| {
        let app = app.clone();
        let uri = uri.to_string();
        async move {
            let req = match body {
                Some(b) => Request::builder()
                    .method(method)
                    .uri(&uri)
                    .header("content-type", "application/json")
                    .body(Body::from(b.to_string()))
                    .unwrap(),
                None => Request::builder()
                    .method(method)
                    .uri(&uri)
                    .body(Body::empty())
                    .unwrap(),
            };
            let resp = app.oneshot(req).await.unwrap();
            let st = resp.status();
            let bytes = resp.into_body().collect().await.unwrap().to_bytes();
            let v: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
            (st, v)
        }
    };

    // P3: 缺 id + 传 content 与 prompt 均成功，且 GET /personas 同时返回 body 与 content，同名不同 id 不串卡
    let (st1, p1) = call(
        Method::POST,
        "/aurabot/api/personas",
        Some(json!({ "name": "示例同名角色", "content": "第一张同名卡正文", "activate": true })),
    )
    .await;
    assert_eq!(st1, StatusCode::OK);
    assert_eq!(
        p1.pointer("/persona/body").and_then(Value::as_str),
        Some("第一张同名卡正文")
    );
    assert_eq!(
        p1.pointer("/persona/content").and_then(Value::as_str),
        Some("第一张同名卡正文")
    );

    let (st2, p2) = call(
        Method::POST,
        "/aurabot/api/personas",
        Some(json!({ "id": "sample-dup-v2", "name": "示例同名角色", "tags": ["v2"], "prompt": "第二张同名卡正文", "activate": false })),
    )
    .await;
    assert_eq!(st2, StatusCode::OK);
    assert_eq!(
        p2.pointer("/persona/id").and_then(Value::as_str),
        Some("sample-dup-v2")
    );

    let (st_list, plist) = call(Method::GET, "/aurabot/api/personas", None).await;
    assert_eq!(st_list, StatusCode::OK);
    let arr = plist.get("personas").and_then(Value::as_array).unwrap();
    assert_eq!(arr.len(), 2, "同名不同 id 的两张人格卡必须共存不串卡");
    for item in arr {
        assert!(item.get("id").and_then(Value::as_str).is_some());
        assert!(item.get("body").and_then(Value::as_str).is_some());
        assert_eq!(item.get("body"), item.get("content"));
    }

    // P4: 未授权清空核心字段（botQq/ownerQq/allow.groups/allow.private/ownerName 退回默认）必须被拦截并给 warnings
    let (st_guard, v_guard) = call(
        Method::POST,
        "/aurabot/api/config",
        Some(json!({
            "botQq": "",
            "ownerQq": "",
            "ownerName": "主人",
            "allow": { "groups": [], "private": [] },
            "snowluma": { "autoStart": false, "autoAttach": false }
        })),
    )
    .await;
    assert_eq!(st_guard, StatusCode::OK);
    assert_eq!(
        v_guard.pointer("/config/botQq").and_then(Value::as_str),
        Some("100001")
    );
    assert_eq!(
        v_guard.pointer("/config/ownerQq").and_then(Value::as_str),
        Some("200002")
    );
    assert_eq!(
        v_guard.pointer("/config/ownerName").and_then(Value::as_str),
        Some("example-owner")
    );
    assert_eq!(
        v_guard
            .pointer("/config/allow/groups")
            .and_then(Value::as_array)
            .map(|a| a.len()),
        Some(1)
    );
    assert_eq!(
        v_guard
            .pointer("/config/allow/private")
            .and_then(Value::as_array)
            .map(|a| a.len()),
        Some(1)
    );
    // autoStart / autoAttach 允许用户显式关闭但必须附带透明提示
    assert_eq!(
        v_guard
            .pointer("/config/snowluma/autoStart")
            .and_then(Value::as_bool),
        Some(false)
    );
    assert_eq!(
        v_guard
            .pointer("/config/snowluma/autoAttach")
            .and_then(Value::as_bool),
        Some(false)
    );
    let warns = v_guard.get("warnings").and_then(Value::as_array).unwrap();
    assert!(
        warns.len() >= 7,
        "应返回 5 条防清零警告 + 2 条守护开关提示，实际: {warns:?}"
    );

    // 显式传 allowClear: true 时允许清空，且标志不污染 extra
    let (st_clr, v_clr) = call(
        Method::POST,
        "/aurabot/api/config",
        Some(json!({
            "allowClear": true,
            "allow": { "groups": [] },
            "ownerName": "主人"
        })),
    )
    .await;
    assert_eq!(st_clr, StatusCode::OK);
    assert_eq!(
        v_clr
            .pointer("/config/allow/groups")
            .and_then(Value::as_array)
            .map(|a| a.len()),
        Some(0)
    );
    assert_eq!(
        v_clr.pointer("/config/ownerName").and_then(Value::as_str),
        Some("主人")
    );
    let disk_after = AurabotConfig::load_from_path(&cfg_path).unwrap();
    assert!(!disk_after.extra.contains_key("allowClear"));

    let _ = std::fs::remove_dir_all(&dir);
}

/// 用例 21：P5 401 自动作废重登 1 次 + P6 启动前探测透明日志 + Bug A `/api/processes` 兼容 `list` 键 + Bug B 非阻塞快速启动
#[tokio::test]
async fn test_21_p5_p6_snowluma_list_key_401_relogin_and_nonblocking_start() {
    use agent_soul_aurabot::snowluma::{
        attach_qq_processes_with_cache, extract_process_list, is_auth_expired_response,
        probe_onebot_config, CachedWebUiToken, SnowLumaManager,
    };
    use axum::extract::Path as AxumPath;
    use axum::http::{HeaderMap, StatusCode};
    use axum::routing::{get, post};
    use axum::{Json, Router};
    use parking_lot::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    // ── Bug A: extract_process_list 兼容 list / processes / 顶层数组 / data.list ──
    assert_eq!(
        extract_process_list(&json!({ "list": [{ "pid": 1 }] })).len(),
        1
    );
    assert_eq!(
        extract_process_list(&json!({ "processes": [{ "pid": 2 }] })).len(),
        1
    );
    assert_eq!(extract_process_list(&json!([{ "pid": 3 }])).len(), 1);
    assert_eq!(
        extract_process_list(&json!({ "data": { "list": [{ "pid": 4 }] } })).len(),
        1
    );

    // ── P5: is_auth_expired_response 与 401 自动清空重登 1 次（防死循环） ──
    assert!(is_auth_expired_response(StatusCode::UNAUTHORIZED, ""));
    assert!(is_auth_expired_response(
        StatusCode::OK,
        r#"{"success":false,"error":"Token expired or invalid"}"#
    ));

    let login_calls = Arc::new(AtomicUsize::new(0));
    let proc_calls = Arc::new(AtomicUsize::new(0));
    let load_calls = Arc::new(AtomicUsize::new(0));
    let loaded_pids = Arc::new(Mutex::new(Vec::<u64>::new()));

    let lc = login_calls.clone();
    let pc = proc_calls.clone();
    let ldc = load_calls.clone();
    let lp = loaded_pids.clone();

    let mock_sl = Router::new()
        .route(
            "/api/login",
            post(move || {
                let lc = lc.clone();
                async move {
                    let n = lc.fetch_add(1, Ordering::SeqCst) + 1;
                    (StatusCode::OK, Json(json!({ "success": true, "token": format!("fresh-tok-{n}") })))
                }
            }),
        )
        .route(
            "/api/processes",
            get(move |headers: HeaderMap| {
                let pc = pc.clone();
                async move {
                    pc.fetch_add(1, Ordering::SeqCst);
                    let auth = headers
                        .get("authorization")
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or("");
                    if auth == "Bearer stale-expired-tok" {
                        return (
                            StatusCode::UNAUTHORIZED,
                            Json(json!({ "success": false, "error": "Token expired or invalid" })),
                        );
                    }
                    // SnowLuma 2.4.0 返回 {"list": [...]} 结构
                    (
                        StatusCode::OK,
                        Json(json!({
                            "list": [
                                { "pid": 10101, "name": "QQ.exe", "uin": "100001", "injected": false },
                                { "pid": 20202, "name": "QQ.exe", "uin": "999999", "injected": false }
                            ]
                        })),
                    )
                }
            }),
        )
        .route(
            "/api/processes/{pid}/load",
            post(move |AxumPath(pid): AxumPath<u64>, headers: HeaderMap| {
                let ldc = ldc.clone();
                let lp = lp.clone();
                async move {
                    let n = ldc.fetch_add(1, Ordering::SeqCst) + 1;
                    let auth = headers
                        .get("authorization")
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or("");
                    // 第一次 load 故意模拟刚重启后 token 失效返回 401，验证 load 也自动重登重试 1 次
                    if n == 1 && auth == "Bearer fresh-tok-1" {
                        return (
                            StatusCode::UNAUTHORIZED,
                            Json(json!({ "success": false, "error": "unauthorized" })),
                        );
                    }
                    lp.lock().push(pid);
                    (StatusCode::OK, Json(json!({ "success": true })))
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, mock_sl).await;
    });

    let base_url = format!("http://127.0.0.1:{}", addr.port());
    let cfg = AurabotConfig::from_json_str(
        &json!({
            "botQQ": "100001",
            "snowluma": { "webuiPassword": "mock-pw" }
        })
        .to_string(),
    )
    .unwrap();

    // 预先塞入一把过期的缓存 token，验证命中 401 后立即清空重登并成功注入匹配的 botQQ 进程 10101
    let cache = Mutex::new(Some(CachedWebUiToken {
        token: "stale-expired-tok".to_string(),
        password: "mock-pw".to_string(),
        base_url: base_url.clone(),
        obtained_at: Instant::now(),
    }));
    let attach_res = attach_qq_processes_with_cache(&base_url, &cfg, &cache)
        .await
        .expect("401 relogin attach must succeed");
    assert!(attach_res.ok);
    assert_eq!(
        attach_res.attached_pids,
        vec![10101],
        "应精准只注入 botQQ=100001 的进程"
    );
    assert!(
        attach_res.skipped_pids.contains(&20202),
        "非机器人号进程必须跳过"
    );
    assert_eq!(
        login_calls.load(Ordering::SeqCst),
        2,
        "processes 401 重登 1 次 + load 401 重登 1 次"
    );
    assert_eq!(proc_calls.load(Ordering::SeqCst), 2);
    assert_eq!(load_calls.load(Ordering::SeqCst), 2);
    assert_eq!(*loaded_pids.lock(), vec![10101]);

    srv.abort();

    // ── P6: 启动前探测日志透明化（未找到时明示候选目录/模式/字段；存在时精准命中） ──
    let tmp_sl = std::env::temp_dir().join(format!(
        "as-aurabot-v302-sl-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = std::fs::create_dir_all(tmp_sl.join("config"));
    let test_bot_id = "100001";
    let expected_cfg_name = format!("onebot_{}.json", test_bot_id);
    let mut cfg_probe = AurabotConfig::default();
    cfg_probe.bot_qq = test_bot_id.to_string();
    cfg_probe.snowluma.dir = tmp_sl.display().to_string();
    let miss = probe_onebot_config(&cfg_probe);
    assert!(!miss.found);
    assert!(miss.diagnostic_log.contains("候选目录"));
    assert!(miss.diagnostic_log.contains(&expected_cfg_name));
    assert!(miss.diagnostic_log.contains("networks.httpServers"));

    // 写入动态命名的 OneBot 配置文件验证命中与脱敏
    let probe_http_tok = ["probe", "http", "xyz"].join("-");
    let probe_ws_tok = ["probe", "ws", "xyz"].join("-");
    std::fs::write(
        tmp_sl.join("config").join(&expected_cfg_name),
        json!({
            "networks": {
                "httpServers": [{ "enable": true, "host": "127.0.0.1", "port": 3000, "accessToken": probe_http_tok }],
                "wsServers": [{ "enable": true, "host": "127.0.0.1", "port": 3001, "path": "/", "accessToken": probe_ws_tok }]
            }
        })
        .to_string(),
    )
    .unwrap();
    let hit = probe_onebot_config(&cfg_probe);
    assert!(hit.found);
    assert_eq!(hit.http_url, "http://127.0.0.1:3000");
    assert_eq!(hit.ws_url, "ws://127.0.0.1:3001/");
    assert!(hit.has_http_token);
    assert!(hit.has_ws_token);
    assert!(!hit.diagnostic_log.contains(&probe_http_tok));
    assert!(!hit.diagnostic_log.contains(&probe_ws_tok));

    // ── Bug B: start_snowluma 冷启动时非阻塞快速返回 status="starting"，绝不卡死导致 502 ──
    std::fs::write(tmp_sl.join("index.mjs"), "setTimeout(() => {}, 15000);\n").unwrap();
    // 找一个确定未监听的本地端口
    let free_port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    cfg_probe.snowluma.webui_port = free_port;

    let mgr = SnowLumaManager::new();
    // Measure service startup separately from locating and launching the
    // test dependency. Missing Node must fail on CI, not silently skip.
    let discovery = Instant::now();
    let node_ready = std::process::Command::new("node")
        .arg("-v")
        .output()
        .map(|out| out.status.success())
        .unwrap_or(false);
    let discovery_elapsed = discovery.elapsed();
    if std::env::var_os("GITHUB_ACTIONS").is_some() {
        assert!(node_ready, "Node.js is required to exercise cold startup");
    }
    if node_ready {
        let t0 = Instant::now();
        let start_res = mgr
            .start_snowluma(&cfg_probe)
            .await
            .expect("start_snowluma");
        let elapsed = t0.elapsed();
        let stop_res = mgr.stop_snowluma();
        assert!(start_res.ok);
        assert!(start_res.started);
        assert!(!start_res.ready);
        assert_eq!(start_res.status, "starting");
        assert!(start_res.pid.is_some());
        assert!(
            elapsed < Duration::from_secs(6),
            "start_snowluma took {elapsed:?}, expected <6s (separate Node check: {discovery_elapsed:?})"
        );
        assert!(stop_res.ok);
        assert_eq!(stop_res.stopped_pid, start_res.pid);
    }

    let _ = std::fs::remove_dir_all(&tmp_sl);
}

/// Wave 0：ChatHub 合桶按 `[...stickers, ...images]` 顺序去重并截断至 `MAX_TURN_IMAGES` (8)
#[test]
fn test_chat_hub_media_segments_merge_dedup_and_cap() {
    use agent_soul_aurabot::chat::inbound::InboundMediaSegment;
    use agent_soul_aurabot::media::MAX_TURN_IMAGES;

    let cfg = AurabotConfig::default();
    let hub = ChatHub::new(50);
    let chat = ChatTarget::private("20001", "测试好友");

    let mk = |seg_type: &str, file: &str, url: Option<&str>| InboundMediaSegment {
        seg_type: seg_type.into(),
        file: file.into(),
        url: url.map(ToString::to_string),
        summary: None,
        sub_type: None,
        emoji_id: None,
    };

    // 第 1 条消息带 1 个表情包 + 2 张图（其中 1 张与表情包 URL 重复）+ 1 个空项
    assert!(hub.ingest_message(
        &cfg,
        chat.clone(),
        BufferedMessage {
            message_id: Some(1),
            sender_id: "20001".into(),
            sender_name: "测试好友".into(),
            text: "[动画表情][图片]".into(),
            timestamp_ms: 1000,
            is_self: false,
            from_owner: true,
            filtered_title: None,
            stickers: vec![mk("image", "s1.gif", Some("https://cdn.example/s1.gif"))],
            images: vec![
                mk("image", "dup.gif", Some("https://cdn.example/s1.gif")),
                mk("image", "img1.png", Some("https://cdn.example/img1.png")),
                mk("image", "  ", None),
            ],
        },
    ));

    // 第 2 条消息连发 8 张图（含 1 张与 img1.png 重复、1 张按 file 去重）
    let mut more_imgs = vec![
        mk(
            "image",
            "img1_dup.png",
            Some("https://cdn.example/img1.png"),
        ),
        mk("image", "only_file_a.jpg", None),
        mk("image", "only_file_a.jpg", None),
    ];
    for i in 2..=9 {
        more_imgs.push(mk(
            "image",
            &format!("img{i}.png"),
            Some(&format!("https://cdn.example/img{i}.png")),
        ));
    }
    assert!(hub.ingest_message(
        &cfg,
        chat.clone(),
        BufferedMessage {
            message_id: Some(2),
            sender_id: "20001".into(),
            sender_name: "测试好友".into(),
            text: "连发一堆图".into(),
            timestamp_ms: 1200,
            is_self: false,
            from_owner: true,
            filtered_title: None,
            stickers: vec![mk("mface", "s2.gif", Some("https://cdn.example/s2.gif"))],
            images: more_imgs,
        },
    ));

    let turns = hub.flush_ready_turns(&cfg, |c| format!("sess-{}", c.chat_id), 20_000);
    assert_eq!(turns.len(), 1);
    let media = &turns[0].media_segments;
    assert_eq!(media.len(), MAX_TURN_IMAGES);
    // 第 1 条消息：sticker s1.gif 排在 img1.png 前
    assert_eq!(media[0].url.as_deref(), Some("https://cdn.example/s1.gif"));
    assert_eq!(
        media[1].url.as_deref(),
        Some("https://cdn.example/img1.png")
    );
    // 第 2 条消息：sticker s2.gif 排在 only_file_a.jpg 和 img2..img6 前
    assert_eq!(media[2].url.as_deref(), Some("https://cdn.example/s2.gif"));
    assert_eq!(media[3].file, "only_file_a.jpg");
    assert_eq!(
        media[4].url.as_deref(),
        Some("https://cdn.example/img2.png")
    );
    assert_eq!(
        media[7].url.as_deref(),
        Some("https://cdn.example/img5.png")
    );
}

#[tokio::test]
async fn test_26_test_send_image_owner_private_only_and_magic_validation() {
    use agent_soul_aurabot::chat::hub::ChatHub;
    use agent_soul_aurabot::chat::title_filter::TitleFilter;
    use agent_soul_aurabot::http_api::{build_router, AurabotApiState, TestSendGateway};
    use agent_soul_aurabot::onebot::OneBotSegment;
    use agent_soul_aurabot::persona::PersonaStore;
    use agent_soul_aurabot::storage::AurabotStorage;
    use axum::body::Body;
    use axum::http::{Method, Request, StatusCode};
    use base64::Engine as _;
    use http_body_util::BodyExt;
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::{Arc, Mutex};
    use tower::ServiceExt;

    struct RecordingGateway {
        calls: Mutex<Vec<(String, Vec<OneBotSegment>, String)>>,
    }

    impl TestSendGateway for RecordingGateway {
        fn send_test<'a>(
            &'a self,
            _chat_id: &'a str,
            _text: &'a str,
        ) -> Pin<Box<dyn Future<Output = Value> + Send + 'a>> {
            Box::pin(async { json!({ "state": "sent", "messageId": 1001 }) })
        }

        fn send_test_segments<'a>(
            &'a self,
            chat_id: &'a str,
            segments: &'a [OneBotSegment],
            label: &'a str,
        ) -> Pin<Box<dyn Future<Output = Value> + Send + 'a>> {
            self.calls
                .lock()
                .unwrap()
                .push((chat_id.to_string(), segments.to_vec(), label.to_string()));
            Box::pin(async {
                json!({
                    "state": "sent",
                    "coreOutbox": true,
                    "externalMessageId": "ext-img-001",
                    "messageId": 2002
                })
            })
        }
    }

    let dir = std::env::temp_dir().join(format!("as-test-send-img-{}", uuid::Uuid::new_v4()));
    let _ = std::fs::create_dir_all(&dir);

    let mut cfg = AurabotConfig::default();
    cfg.owner_qq = "100001".to_string();
    cfg.dry_run = false;
    cfg.enabled = true;

    let storage = Arc::new(AurabotStorage::open_in_memory().unwrap());
    let title_filter = Arc::new(TitleFilter::new(Arc::new(MockTitleLookup)));
    let hub = Arc::new(ChatHub::new(64));
    let personas = Arc::new(PersonaStore::new(dir.join("personas")));
    let state = AurabotApiState::with_config_path(
        cfg,
        Some(dir.join("config.json")),
        storage,
        title_filter,
        hub,
        personas,
    );
    let gw = Arc::new(RecordingGateway {
        calls: Mutex::new(Vec::new()),
    });
    *state.test_send_gateway.write() = Some(gw.clone());
    let app = build_router(state);

    let post_json = |body: Value| {
        let app = app.clone();
        async move {
            let req = Request::builder()
                .method(Method::POST)
                .uri("/aurabot/api/test-send")
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .unwrap();
            let resp = app.oneshot(req).await.unwrap();
            let status = resp.status();
            let bytes = resp.into_body().collect().await.unwrap().to_bytes();
            let json_val: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
            (status, json_val)
        }
    };

    // 1x1 transparent PNG
    let png_b64 = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";

    // 1) Owner private with text + PNG -> 200 OK & both text/image segments sent
    let (st, v) = post_json(json!({
        "text": "早安晨报图",
        "imageBase64": png_b64
    }))
    .await;
    assert_eq!(st, StatusCode::OK, "body={v}");
    assert_eq!(v.get("sent").and_then(Value::as_bool), Some(true));
    assert_eq!(v.get("imageAttached").and_then(Value::as_bool), Some(true));
    assert_eq!(v.get("imageSent").and_then(Value::as_bool), Some(true));
    assert_eq!(v.get("imageMime").and_then(Value::as_str), Some("image/png"));
    assert_eq!(v.get("target").and_then(Value::as_str), Some("private:100001"));
    {
        let calls = gw.calls.lock().unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, "private:100001");
        assert_eq!(calls[0].1.len(), 2);
        assert!(matches!(&calls[0].1[0], OneBotSegment::Text { text } if text == "早安晨报图"));
        assert!(matches!(&calls[0].1[1], OneBotSegment::Image { file, .. } if file.starts_with("base64://")));
    }

    // 2) Group target with imageBase64 -> 403 IMAGE_OWNER_PRIVATE_ONLY
    let (st, v) = post_json(json!({
        "groupId": "10001",
        "text": "不应发出",
        "imageBase64": png_b64
    }))
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    assert_eq!(v.get("code").and_then(Value::as_str), Some("IMAGE_OWNER_PRIVATE_ONLY"));

    // 3) Stranger private target with imageBase64 -> 403 IMAGE_OWNER_PRIVATE_ONLY
    let (st, v) = post_json(json!({
        "userId": "200002",
        "text": "不应发出",
        "imageBase64": png_b64
    }))
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    assert_eq!(v.get("code").and_then(Value::as_str), Some("IMAGE_OWNER_PRIVATE_ONLY"));

    // 4) Invalid magic (HTML bytes encoded as base64) -> 400 INVALID_IMAGE_BASE64
    let html_b64 = base64::engine::general_purpose::STANDARD.encode(b"<html><body>bad</body></html>");
    let (st, v) = post_json(json!({
        "text": "伪造图片",
        "imageBase64": html_b64
    }))
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert_eq!(v.get("code").and_then(Value::as_str), Some("INVALID_IMAGE_BASE64"));

    // 5) Malformed base64 -> 400 INVALID_IMAGE_BASE64
    let (st, v) = post_json(json!({
        "text": "畸形编码",
        "imageBase64": "%%%not-base64%%%"
    }))
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert_eq!(v.get("code").and_then(Value::as_str), Some("INVALID_IMAGE_BASE64"));

    // Confirm blocked calls never reached gateway
    assert_eq!(gw.calls.lock().unwrap().len(), 1);

    // 6) Group target with allowGroupImage=true -> 200 OK & group image sent
    let (st, v) = post_json(json!({
        "groupId": "10001",
        "text": "群里分享一张架构图",
        "imageBase64": png_b64,
        "allowGroupImage": true
    }))
    .await;
    assert_eq!(st, StatusCode::OK, "body={v}");
    assert_eq!(v.get("sent").and_then(Value::as_bool), Some(true));
    assert_eq!(v.get("imageSent").and_then(Value::as_bool), Some(true));
    assert_eq!(v.get("target").and_then(Value::as_str), Some("group:10001"));
    {
        let calls = gw.calls.lock().unwrap();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[1].0, "group:10001");
        assert_eq!(calls[1].1.len(), 2);
    }

    // 7) Stranger private target even with allowGroupImage=true -> still 403 IMAGE_OWNER_PRIVATE_ONLY
    let (st, v) = post_json(json!({
        "userId": "200002",
        "text": "不应发给陌生人私聊",
        "imageBase64": png_b64,
        "allowGroupImage": true
    }))
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    assert_eq!(v.get("code").and_then(Value::as_str), Some("IMAGE_OWNER_PRIVATE_ONLY"));
    assert_eq!(gw.calls.lock().unwrap().len(), 2);

    // 8) Readonly turn-refs list & query endpoint (zero path traversal, zero absolute paths)
    let png_bytes = base64::engine::general_purpose::STANDARD.decode(png_b64).unwrap();
    let persisted = agent_soul_aurabot::companion::persist_turn_ref_images(
        &dir,
        &[agent_soul_aurabot::media::EncodedTurnImage {
            kind: "image".to_string(),
            media_type: "image/png".to_string(),
            data: png_b64.to_string(),
            name: Some("arch.png".to_string()),
            is_animated: false,
        }],
        agent_soul_aurabot::onebot::now_millis(),
    );
    assert_eq!(persisted.len(), 1);
    let ref_token = persisted[0].token.clone();

    let get_json = |uri: String| {
        let app = app.clone();
        async move {
            let req = Request::builder()
                .method(Method::GET)
                .uri(&uri)
                .body(Body::empty())
                .unwrap();
            let resp = app.oneshot(req).await.unwrap();
            let status = resp.status();
            let bytes = resp.into_body().collect().await.unwrap().to_bytes();
            let json_val: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
            (status, json_val)
        }
    };

    let (st, list_v) = get_json("/aurabot/api/turn-refs?limit=10".to_string()).await;
    assert_eq!(st, StatusCode::OK, "list={list_v}");
    assert_eq!(list_v.get("ok").and_then(Value::as_bool), Some(true));
    assert_eq!(list_v.get("count").and_then(Value::as_u64), Some(1));
    assert_eq!(
        list_v["items"][0].get("token").and_then(Value::as_str),
        Some(ref_token.as_str())
    );
    assert!(!list_v.to_string().contains(":\\"), "must not leak absolute path");

    let (st, item_v) = get_json(format!("/aurabot/api/turn-ref?token={ref_token}")).await;
    assert_eq!(st, StatusCode::OK, "item={item_v}");
    assert_eq!(item_v.get("ok").and_then(Value::as_bool), Some(true));
    assert_eq!(item_v.get("mime").and_then(Value::as_str), Some("image/png"));
    assert_eq!(item_v.get("bytes").and_then(Value::as_u64), Some(png_bytes.len() as u64));
    assert_eq!(item_v.get("base64").and_then(Value::as_str), Some(png_b64));

    let (st, bad_v) = get_json("/aurabot/api/turn-ref?token=..%2Fconfig".to_string()).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    assert_eq!(bad_v.get("code").and_then(Value::as_str), Some("TURN_REF_NOT_FOUND"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_p3_emotion_tts_modules_imagegen_persona_memory() {
    use agent_soul_aurabot::companion::{
        resolve_unified_mood_path, ImageGenClient, ImageGenRequest, MemoryFileEntry,
        MemoryFileStore, UnifiedEmotionStore,
    };
    use agent_soul_aurabot::persona::{render_rules_text_with_health, CapabilityHealth};
    use agent_soul_aurabot::voice::{synthesize_speech, SUPPORTED_TTS_ENGINES};

    let root = std::env::temp_dir().join(format!("as-p3-{}", uuid::Uuid::new_v4()));
    let ab_dir = root.join("aurabot");
    std::fs::create_dir_all(&ab_dir).unwrap();

    // 1. UnifiedEmotionStore converges to parent companion-mood.json SSOT
    let mood_path = resolve_unified_mood_path(&ab_dir);
    assert_eq!(mood_path, root.join("companion-mood.json"));
    let emotion = UnifiedEmotionStore::for_aurabot_dir(&ab_dir);
    assert!(emotion.observe("你真棒，喜欢你", 3.0, 1_000_000).unwrap().is_some());
    assert!(mood_path.exists());
    let snap = emotion.snapshot(&AurabotConfig::default(), 1_000_000);
    assert_eq!(snap.source, "agentsoul-core-emotion");
    assert!(snap.value > 60);

    // 2. All 10 TTS engines supported; unconfigured cloud engines return structured error codes (zero fake success)
    assert_eq!(SUPPORTED_TTS_ENGINES.len(), 10);
    let voice_out = ab_dir.join("voice-cache");
    for engine in ["volcano", "minimax", "fish", "breeze", "http", "auto"] {
        let mut cfg = AurabotConfig::default();
        cfg.voice.engine = engine.to_string();
        cfg.voice.breeze_voice_id.clear();
        cfg.voice.http_url_template.clear();
        cfg.voice.breeze_key_file.clear();
        cfg.voice.breeze_mode = "cloud".to_string();
        let err = synthesize_speech(&cfg, "你好测试", &voice_out)
            .await
            .expect_err(&format!("{engine} should fail honestly when unconfigured"));
        assert!(err.code().starts_with("TTS_"), "engine={engine} code={}", err.code());
    }

    // 3. HTTP API: /mood + /mood/nudge, /modules/reload (empty vs single vs unknown), /capabilities, expanded /tts/test
    let cfg_path = ab_dir.join("config.json");
    let cfg = AurabotConfig::default();
    cfg.save_to_path(&cfg_path).unwrap();
    let storage = Arc::new(AurabotStorage::open_in_memory().unwrap());
    let tf = Arc::new(TitleFilter::new(Arc::new(MockTitleLookup)));
    let hub = Arc::new(ChatHub::new(50));
    let personas = Arc::new(PersonaStore::new(ab_dir.join("personas")));
    let state = AurabotApiState::with_config_path(cfg, Some(cfg_path), storage, tf, hub, personas);
    let app = build_router(state);

    let call = |method: Method, uri: &'static str, body: Option<Value>| {
        let app = app.clone();
        async move {
            let req = match body {
                Some(b) => Request::builder()
                    .method(method)
                    .uri(uri)
                    .header("content-type", "application/json")
                    .body(Body::from(b.to_string()))
                    .unwrap(),
                None => Request::builder()
                    .method(method)
                    .uri(uri)
                    .body(Body::empty())
                    .unwrap(),
            };
            let resp = app.oneshot(req).await.unwrap();
            let status = resp.status();
            let bytes = resp.into_body().collect().await.unwrap().to_bytes();
            let val: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
            (status, val)
        }
    };

    let (st, mood_v) = call(Method::GET, "/aurabot/api/mood", None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(mood_v["source"].as_str(), Some("agentsoul-core-emotion"));

    let (st, nudge_v) = call(
        Method::POST,
        "/aurabot/api/mood/nudge",
        Some(json!({ "delta": 10, "reason": "unit-test" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert!(nudge_v["mood"]["value"].as_i64().unwrap() >= 70);

    let (st, full_rel) = call(Method::POST, "/aurabot/api/modules/reload", None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(full_rel["scope"].as_str(), Some("all"));

    let (st, one_rel) = call(
        Method::POST,
        "/aurabot/api/modules/reload",
        Some(json!({ "id": "title-filter" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(one_rel["scope"].as_str(), Some("single"));
    assert_eq!(one_rel["moduleId"].as_str(), Some("title-filter"));

    let (st, bad_rel) = call(
        Method::POST,
        "/aurabot/api/modules/reload",
        Some(json!({ "id": "no-such-module" })),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    assert_eq!(bad_rel["code"].as_str(), Some("MODULE_NOT_FOUND"));

    let (st, caps) = call(Method::GET, "/aurabot/api/capabilities", None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(caps["emotionSource"].as_str(), Some("agentsoul-core-emotion"));
    assert!(caps["localSlots"]["image"].is_object());
    assert!(caps["localSlots"]["song"].is_object());

    let (st, tts_v) = call(
        Method::POST,
        "/aurabot/api/tts/test",
        Some(json!({
            "text": "预览测试",
            "engine": "fish",
            "voice": "test",
            "rate": "+10%",
            "pitch": "-5Hz",
            "breezeMode": "cloud",
            "breezeUrl": "https://api.breeze.blue",
            "breezeVoiceId": "v1",
            "breezeVoiceIdEn": "v2",
            "breezeVoiceIdJa": "v3",
            "httpUrlTemplate": "",
            "breezeKeyFile": ""
        })),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert_eq!(tts_v["ok"].as_bool(), Some(false));
    assert_eq!(tts_v["code"].as_str(), Some("TTS_FISH_NOT_CONFIGURED"));

    // 4. Persona zero prompt hallucination when bridges are enabled in config but unhealthy
    let mut p_cfg = AurabotConfig::default();
    p_cfg.bili.enabled = true;
    p_cfg.douyin.enabled = true;
    p_cfg.song.enabled = true;
    p_cfg.qzone_social.enabled = true;
    let unhealthy = CapabilityHealth::default();
    let rules = render_rules_text_with_health(RulesKind::Private, &p_cfg, &HashSet::new(), &unhealthy, &[]);
    assert!(!rules.contains("B 站"));
    assert!(!rules.contains("抖音"));
    assert!(!rules.contains("会唱歌"));
    assert!(!rules.contains("QQ 空间"));
    assert!(!rules.contains("<voice>"));

    // 4b. probe_from_config must NOT report ready when required URL/API key is missing
    let mut unconf = AurabotConfig::default();
    unconf.image_gen.enabled = true;
    unconf.image_gen.provider = "openai".to_string();
    unconf.image_gen.base_url.clear();
    unconf.voice.enabled = true;
    unconf.voice.engine = "fish".to_string();
    let probed = CapabilityHealth::probe_from_config(&unconf);
    assert!(!probed.imagegen_ready);
    if std::env::var("FISH_AUDIO_API_KEY").unwrap_or_default().trim().is_empty()
        && std::env::var("FISH_API_KEY").unwrap_or_default().trim().is_empty()
    {
        assert!(!probed.voice_ready);
    }

    // 5. ImageGen custom provider real HTTP dispatch (mock server)
    use base64::Engine as _;
    let png_1x1 = base64::engine::general_purpose::STANDARD
        .decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==")
        .unwrap();
    let png_resp = png_1x1.clone();
    let mock_ig = axum::Router::new().route(
        "/draw",
        axum::routing::post(move || {
            let b = png_resp.clone();
            async move { ([(axum::http::header::CONTENT_TYPE, "image/png")], b) }
        }),
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, mock_ig).await;
    });

    let mut ig_cfg = AurabotConfig::default();
    ig_cfg.image_gen.enabled = true;
    ig_cfg.image_gen.provider = "custom".to_string();
    ig_cfg.image_gen.custom.method = "POST".to_string();
    ig_cfg.image_gen.custom.url = format!("http://{addr}/draw");
    let client = ImageGenClient::new();
    let out = client
        .generate(
            &ig_cfg,
            &ImageGenRequest {
                prompt: "蓝发少女".to_string(),
                shape: Some("square".to_string()),
                size: None,
                as_gif: false,
                reference_images: Vec::new(),
            },
        )
        .await
        .expect("custom imagegen should succeed");
    assert_eq!(out.bytes, png_1x1);
    assert!(out.model.starts_with("custom:"));

    // 5b. Multi-byte Chinese HTTP error truncation must never panic on UTF-8 boundaries (QA #78/#79)
    let mock_utf8_err = axum::Router::new().route(
        "/v1/images/generations",
        axum::routing::post(|| async {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "错误".repeat(200), // 1200 bytes; byte index 300/200 lands mid-char without chars().take()
            )
        }),
    );
    let err_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let err_addr = err_listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(err_listener, mock_utf8_err).await;
    });
    let mut err_ig_cfg = AurabotConfig::default();
    err_ig_cfg.image_gen.enabled = true;
    err_ig_cfg.image_gen.provider = "openai".to_string();
    err_ig_cfg.image_gen.base_url = format!("http://{err_addr}");
    err_ig_cfg.image_gen.model = "test-model".to_string();
    let err_msg = client
        .generate(
            &err_ig_cfg,
            &ImageGenRequest {
                prompt: "测试".to_string(),
                shape: None,
                size: None,
                as_gif: false,
                reference_images: Vec::new(),
            },
        )
        .await
        .expect_err("expected 500 error without UTF-8 panic");
    assert!(err_msg.contains("HTTP 500") && err_msg.contains("错误"));

    let mut codex_cfg = AurabotConfig::default();
    codex_cfg.image_gen.enabled = true;
    codex_cfg.image_gen.provider = "codex".to_string();
    codex_cfg.image_gen.base_url = format!("http://{err_addr}");
    codex_cfg.image_gen.api_key = "test-dummy-key-placeholder".to_string();
    let codex_err = client
        .generate(
            &codex_cfg,
            &ImageGenRequest {
                prompt: "测试".to_string(),
                shape: None,
                size: None,
                as_gif: false,
                reference_images: Vec::new(),
            },
        )
        .await
        .expect_err("expected codex 500 error without UTF-8 panic");
    assert!(codex_err.contains("IMAGEGEN_CODEX_HTTP_500") && codex_err.contains("错误"));

    // 6. MemoryFileStore append_entry + consolidate dedup & expired pruning
    let mem_store = MemoryFileStore::new(ab_dir.join("memories.json"));
    let now = 40 * 24 * 60 * 60 * 1000u64;
    mem_store
        .append_entry(MemoryFileEntry {
            id: "1".into(),
            text: "喜欢喝拿铁".into(),
            chat_id: "private:1".into(),
            importance: 0.7,
            at: 1000,
            ..Default::default()
        })
        .unwrap();
    mem_store
        .append_entry(MemoryFileEntry {
            id: "2".into(),
            text: "喜欢喝拿铁".into(),
            chat_id: "private:1".into(),
            importance: 0.9,
            at: 2000,
            ..Default::default()
        })
        .unwrap();
    mem_store
        .append_entry(MemoryFileEntry {
            id: "3".into(),
            text: "过期旧记忆".into(),
            chat_id: "private:1".into(),
            invalid_at: Some(1000),
            at: 1000,
            ..Default::default()
        })
        .unwrap();
    let rep = mem_store.consolidate(now, 100).unwrap();
    assert_eq!(rep.before, 3);
    assert_eq!(rep.deduped, 1);
    assert_eq!(rep.pruned_expired, 1);
    assert_eq!(rep.after, 1);

    // 7. P1-04 credential isolation checks:
    // (a) custom image provider must NOT inherit shared image_gen.api_key
    let mut shared_key_cfg = AurabotConfig::default();
    shared_key_cfg.image_gen.api_key = ["test", "shared", "placeholder"].join("-");
    assert!(ImageGenClient::resolve_custom_api_key(&shared_key_cfg).is_none());

    // (b) /tts/test must reject cross-origin breezeUrl override and breezeKeyFile override
    let (st, bad_origin) = call(
        Method::POST,
        "/aurabot/api/tts/test",
        Some(json!({
            "text": "override check",
            "engine": "breeze",
            "breezeMode": "cloud",
            "breezeUrl": "https://evil.example.invalid",
            "breezeVoiceId": "v1"
        })),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert_eq!(
        bad_origin["code"].as_str(),
        Some("TTS_PREVIEW_ORIGIN_OVERRIDE_FORBIDDEN")
    );

    // Cloud mode must also reject loopback breezeUrl overrides (prevents leaking cloud creds to arbitrary local port)
    let (st, bad_cloud_loopback) = call(
        Method::POST,
        "/aurabot/api/tts/test",
        Some(json!({
            "text": "cloud loopback check",
            "engine": "breeze",
            "breezeMode": "cloud",
            "breezeUrl": "http://127.0.0.1:19999",
            "breezeVoiceId": "v1"
        })),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert_eq!(
        bad_cloud_loopback["code"].as_str(),
        Some("TTS_PREVIEW_ORIGIN_OVERRIDE_FORBIDDEN")
    );

    // Invalid breezeMode must be rejected before origin authorization (never silently coerced to cloud)
    let (st, bad_mode) = call(
        Method::POST,
        "/aurabot/api/tts/test",
        Some(json!({
            "text": "invalid mode check",
            "engine": "breeze",
            "breezeMode": "staging",
            "breezeUrl": "http://127.0.0.1:19999",
            "breezeVoiceId": "v1"
        })),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert_eq!(
        bad_mode["code"].as_str(),
        Some("TTS_PREVIEW_INVALID_BREEZE_MODE")
    );

    // Uppercase "LOCAL" must canonicalize to "local" in config::normalize() and never forward Authorization header
    let mut local_case_cfg = AurabotConfig::default();
    local_case_cfg.voice.breeze_mode = " LOCAL ".to_string();
    local_case_cfg.normalize();
    assert_eq!(local_case_cfg.voice.breeze_mode, "local");

    let breeze_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let breeze_addr = breeze_listener.local_addr().unwrap();
    let seen_req = tokio::spawn(async move {
        let (mut sock, _) = breeze_listener.accept().await.unwrap();
        let mut buf = vec![0u8; 4096];
        let n = sock.read(&mut buf).await.unwrap_or(0);
        let raw = String::from_utf8_lossy(&buf[..n]).to_string();
        let body = b"OK";
        let resp = format!(
            "HTTP/1.1 503 Service Unavailable\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        let _ = sock.write_all(resp.as_bytes()).await;
        let _ = sock.write_all(body).await;
        raw
    });
    let (st, local_upper_res) = call(
        Method::POST,
        "/aurabot/api/tts/test",
        Some(json!({
            "text": "local upper check",
            "engine": "breeze",
            "breezeMode": "LOCAL",
            "breezeUrl": format!("http://{}", breeze_addr),
            "breezeVoiceId": "v1"
        })),
    )
    .await;
    assert_ne!(
        local_upper_res["code"].as_str(),
        Some("TTS_PREVIEW_ORIGIN_OVERRIDE_FORBIDDEN"),
        "uppercase LOCAL should canonicalize to local and pass loopback origin check (status={st})"
    );
    let captured_raw = seen_req.await.unwrap().to_ascii_lowercase();
    assert!(
        !captured_raw.contains("\nauthorization:") && !captured_raw.contains("\r\nauthorization:"),
        "local breeze preview must never send Authorization header: {captured_raw}"
    );

    let (st, bad_kf) = call(
        Method::POST,
        "/aurabot/api/tts/test",
        Some(json!({
            "text": "keyfile check",
            "engine": "breeze",
            "breezeKeyFile": "C:/secret/other.key"
        })),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert_eq!(
        bad_kf["code"].as_str(),
        Some("TTS_PREVIEW_KEY_FILE_OVERRIDE_FORBIDDEN")
    );

    // (c) test-send multi-byte Chinese imageBase64 prefix must not panic (P3-03)
    let (st, bad_b64) = call(
        Method::POST,
        "/aurabot/api/test-send",
        Some(json!({
            "targetQq": "1000000001",
            "imageBase64": "你好世界测试"
        })),
    )
    .await;
    assert!(st == StatusCode::BAD_REQUEST || st == StatusCode::FORBIDDEN);
    assert_eq!(bad_b64["ok"].as_bool(), Some(false));

    let _ = std::fs::remove_dir_all(&root);
}
