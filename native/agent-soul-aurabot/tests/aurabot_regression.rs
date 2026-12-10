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

    let cfg = AurabotConfig::from_json_str(&json!({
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
    }).to_string())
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
    assert!(tf.should_ignore(&cfg, &mut ev_at_b_blocked, Some(bot_qq)).await);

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
    assert!(tf.should_ignore(&cfg, &mut ev_at_a_still_cd, Some(bot_qq)).await);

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
        message: vec![OneBotSegment::at(bot_qq), OneBotSegment::text("现在轮到我问")],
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
    assert!(expanded.iter().all(|s| !matches!(s, OneBotSegment::At { .. })));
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
        assert!(!exposed.contains(&bad.to_string()), "社交会话绝不能暴露 {bad}");
        assert!(guard.prepare_base_tool_call(bad, json!({})).is_err());
    }

    // 调用 soul_echo_graph 时强制 track = false
    let safe_args = guard
        .prepare_base_tool_call("soul_echo_graph", json!({ "query": "我的样子", "track": true }))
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
    let cfg = AurabotConfig::from_json_str(&json!({
        "ownerQQ": "1000000002",
        "imageGen": {
            "enabled": true,
            "provider": "codex",
            "ownerOnly": false,
            "groupCooldownSec": 300
        }
    }).to_string())
    .expect("cfg");
    let rules = render_rules_text(RulesKind::Social, &cfg, &HashSet::new(), &[]);
    assert!(rules.contains("qq_draw_image"));
    assert!(rules.contains("群友让你画有冷却期"));
    assert!(rules.contains("先用 ECHO 记忆工具确认你自己的外貌特征"));
    assert!(rules.contains("soul_echo_graph"));
    assert!(rules.contains("没有任何电脑操作能力"));
}

/// 用例 4（完整移植自 `aurabot-fish-echo-draw.test.mjs` #4：群生图分权冷却）
#[test]
fn test_4_group_draw_cooldown_owner_exempt() {
    let cfg = AurabotConfig::from_json_str(&json!({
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
    }).to_string())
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
    let cfg = AurabotConfig::from_json_str(&json!({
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
    }).to_string())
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
        .append_chat_log("group:800000001", "1000000002", "测试主人", "user", "今晚吃啥", Some(101), Some(1_000))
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
        .record_token_usage("s1", "group:800000001", "deepseek-chat", 1200, 300, 800, 0.0025, Some(3_000))
        .unwrap();
    storage
        .record_token_usage("s1", "private:1000000002", "deepseek-chat", 500, 150, 200, 0.0010, Some(4_000))
        .unwrap();

    assert_eq!(storage.list_chat_logs(Some("group:800000001"), 10).unwrap().len(), 1);
    assert_eq!(
        storage.get_profile("private:1000000002").unwrap().unwrap().display_name,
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
    let cfg = AurabotConfig::from_json_str(&json!({
        "enabled": true,
        "dryRun": false,
        "botQq": "1000000001",
        "ownerQq": "1000000002",
        "onebot": { "accessToken": "TOP_SECRET_HTTP_TOKEN" },
        "imageGen": { "apiKey": top_img_fixture },
        "allow": { "groups": ["800000001"] }
    }).to_string())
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
        assert!(!raw.contains("TOP_SECRET_HTTP_TOKEN"), "{uri} 泄露 HTTP token");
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
                        return (StatusCode::UNAUTHORIZED, AxJson(json!({ "status": "failed", "retcode": 1403 })));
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
                        return (StatusCode::UNAUTHORIZED, AxJson(json!({ "status": "failed", "retcode": 1403 })));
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
    let bad_report = probe_qq_gateway(&http_url, &ws_url, "WRONG_TOK_XYZ", None, Duration::from_secs(2)).await;
    assert_eq!(bad_report.status, GatewayProbeStatus::AuthFailed);
    let bad_json = serde_json::to_string(&bad_report).unwrap();
    assert!(!bad_json.contains("WRONG_TOK_XYZ"));

    // 2) 正确 Token + WS 端口连通 → Ready，且报告中不泄露 Token
    let ok_report = probe_qq_gateway(&http_url, &ws_url, secret_tok, None, Duration::from_secs(2)).await;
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

    let expected_cfg_path = config_path.display().to_string();
    let expected_data_dir = dir.display().to_string();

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
        assert_eq!(v1.get("configPath").and_then(Value::as_str), Some(expected_cfg_path.as_str()));
        assert_eq!(v1.get("dataDir").and_then(Value::as_str), Some(expected_data_dir.as_str()));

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
        assert_eq!(v2.get("current").and_then(Value::as_str), Some("whale-zero-rollback"));
        assert_eq!(v2.get("configPath").and_then(Value::as_str), Some(expected_cfg_path.as_str()));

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
        assert_eq!(v3.pointer("/policy/cooldownSec").and_then(Value::as_u64), Some(45));
        assert_eq!(v3.get("configPath").and_then(Value::as_str), Some(expected_cfg_path.as_str()));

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
        assert_eq!(v4.pointer("/titleFilter/title").and_then(Value::as_str), Some("测试头衔"));
        assert_eq!(v4.pointer("/titleFilter/atCooldownSec").and_then(Value::as_u64), Some(420));
        assert_eq!(v4.get("configPath").and_then(Value::as_str), Some(expected_cfg_path.as_str()));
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
        assert_eq!(v_cfg.get("configPath").and_then(Value::as_str), Some(expected_cfg_path.as_str()));
        assert_eq!(v_cfg.pointer("/config/enabled").and_then(Value::as_bool), Some(true));
        assert_eq!(v_cfg.pointer("/config/dryRun").and_then(Value::as_bool), Some(false));
        assert_eq!(v_cfg.pointer("/config/botQq").and_then(Value::as_str), Some("10000001"));
        assert_eq!(v_cfg.pointer("/config/ownerQq").and_then(Value::as_str), Some("10000002"));
        assert_eq!(v_cfg.pointer("/config/persona/current").and_then(Value::as_str), Some("whale-zero-rollback"));
        assert_eq!(v_cfg.pointer("/config/group/cooldownSec").and_then(Value::as_u64), Some(45));
        assert_eq!(v_cfg.pointer("/config/titleFilter/title").and_then(Value::as_str), Some("测试头衔"));
        assert_eq!(v_cfg.pointer("/config/titleFilter/atCooldownSec").and_then(Value::as_u64), Some(420));

        // 模拟外部进程（如 Web 面板）修改了磁盘 config.json，验证 POST /aurabot/api/reload 立即同步
        let mut ext_cfg = AurabotConfig::load_from_path(&config_path).expect("ext load");
        ext_cfg.owner_name = "外部已更新昵称".to_string();
        ext_cfg.save_to_path(&config_path).expect("ext save");

        let (st_rel, v_rel) = send_req(&app, Method::POST, "/aurabot/api/reload", None).await;
        assert_eq!(st_rel, StatusCode::OK);
        assert_eq!(v_rel.get("reloaded").and_then(Value::as_bool), Some(true));
        assert_eq!(v_rel.pointer("/config/ownerName").and_then(Value::as_str), Some("外部已更新昵称"));
        assert_eq!(v_rel.get("configPath").and_then(Value::as_str), Some(expected_cfg_path.as_str()));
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
        assert_eq!(v_gp.get("savedToDisk").and_then(Value::as_bool), Some(false));

        let (st_tf, v_tf) = send_req(
            &app,
            Method::POST,
            "/aurabot/api/title-filter",
            Some(json!({ "enabled": true, "title": "不应静默成功" })),
        )
        .await;
        assert_eq!(st_tf, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(v_tf.get("ok").and_then(Value::as_bool), Some(false));
        assert_eq!(v_tf.get("savedToDisk").and_then(Value::as_bool), Some(false));
    }

    let _ = std::fs::remove_dir_all(&dir);
}
