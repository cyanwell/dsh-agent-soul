//! `chat_panel.rs` —— AgentSoulNative v2.2 对话工作台向后兼容门面。
//!
//! 原 8372 行巨型单文件已彻底解耦拆分至高内聚模块树 `src/workspace/`：
//! - `workspace/mod.rs`：弹性三栏主容器、多会话 SSE 防窜流路由、智能滚动贴底、v2.2 Welcome Hero
//! - `workspace/left_rail.rs`：会话树（置顶/星标/重命名/归档只读/后台脉冲灯）+ 底部 Hub 入口
//! - `workspace/markdown.rs`：GFM 斑马纹表格 + 多语言词法高亮 + 行号复制 + 连续引用合并
//! - `workspace/tool_group.rs`：Antigravity 工具调用聚合条 + 按需拉取完整输出 + 内联 `ask_user`
//! - `workspace/focus_capsule.rs`：Live Focus 悬浮胶囊 + 180ms 切文案 + Live Steps 打勾清单
//! - `workspace/composer.rs`：多行自适应 56..220px 输入舱 + 拖拽 + `/` Slash + `@` 微胶囊 + Queue/Steer
//! - `workspace/right_inspector.rs`：唯一可拖宽可收纳 5-Tab 右翼检查器（Artifact / Diff / Media / SoulRig / Telemetry）

#[allow(unused_imports)]
pub use crate::workspace::{
    build_entries_from_frames, decode_chat_image_base64_safe, detect_reply_emotion_motion,
    image_content_hash, render_chat_panel, render_chat_panel_with_companion, ChatCompanionContext,
    ChatEntry, ChatPanelState, ImageLightbox, NoticeKind, PendingImage, SessionRowAction,
    SessionSortMode, SessionStreamState, StepBudget, StepLimitBanner, ToolTraceEntry, UserImage,
    WorkspaceCrossNav, CHAT_PANEL_UI_LABELS, MAX_PENDING_IMAGES, MAX_SINGLE_IMAGE_BYTES,
    MAX_TOTAL_IMAGES_BYTES,
};

#[cfg(test)]
mod chat_p0_tests {
    use super::*;
    use crate::api::{ApiExtEvent, ApiHub};
    use crate::live2d::{Live2DAction, Live2DState, Live2DTextureBank};
    use crate::models::{
        CacheTelemetrySnapshot, SelectableModelItem, SelectableModelsResponse,
        SelectableProviderGroup, SessionCreateResponse, SessionFrame, SessionHeader, SessionMeta,
        SixSlotBreakdown, TurnStreamEvent,
    };
    use crate::soulrig_stage::SoulRigStageController;
    use crate::theme::{apply_theme_for, set_active_theme, ThemeId};
    use crate::workspace::DecodedImageJobResult;
    use egui::{pos2, vec2, Rect};

    #[test]
    fn test_v22_multi_session_sse_isolation_prevents_cross_bleed() {
        let mut st = ChatPanelState::default();
        st.selected_session_id = Some("sess-A".to_string());

        // 1. 会话 A 开始流式输出
        st.apply_ext_event(&ApiExtEvent::TurnStreamSession {
            session_id: "sess-A".to_string(),
            event: TurnStreamEvent::Start {
                session_id: "sess-A".to_string(),
                max_steps: Some(60),
                continue_turn: false,
            },
        });
        st.apply_ext_event(&ApiExtEvent::TurnStreamSession {
            session_id: "sess-A".to_string(),
            event: TurnStreamEvent::Delta {
                delta_type: "text".to_string(),
                delta: "来自会话A的回复".to_string(),
            },
        });
        assert!(st.streaming);
        assert_eq!(st.messages.len(), 1);

        // 2. 切往会话 B 时，会话 A 的后台 SSE 继续到达，绝不能窜流污染会话 B！
        let api = ApiHub::new("http://127.0.0.1:7310".to_string(), None).unwrap();
        st.select_session(&api, "sess-B".to_string());
        assert_eq!(st.selected_session_id.as_deref(), Some("sess-B"));
        assert!(!st.streaming);
        assert!(st.messages.is_empty());

        // 此时会话 A 的迟到 SSE 帧抵达
        st.apply_ext_event(&ApiExtEvent::TurnStreamSession {
            session_id: "sess-A".to_string(),
            event: TurnStreamEvent::Delta {
                delta_type: "text".to_string(),
                delta: "，且后台继续推进！".to_string(),
            },
        });

        // 会话 B 必须 100% 干净零污染；会话 A 在后台脉冲集合中且已安全拼接完整内容
        assert!(
            st.messages.is_empty(),
            "sess-B must never receive sess-A SSE delta"
        );
        assert!(!st.streaming);
        assert!(st.active_streaming_session_ids().contains("sess-A"));

        // 切回会话 A，必须完整看到前台+后台所有拼接后的回复且维持流式状态
        st.select_session(&api, "sess-A".to_string());
        assert!(st.streaming);
        match st.messages.last() {
            Some(ChatEntry::Assistant { text, .. }) => {
                assert_eq!(text, "来自会话A的回复，且后台继续推进！");
            }
            other => panic!("expected sess-A assistant message, got {other:?}"),
        }
    }

    #[test]
    fn test_zero_cache_and_six_slots_treated_as_unsampled() {
        let mut st = ChatPanelState::default();
        let empty_snap = CacheTelemetrySnapshot {
            prefix_stable: true,
            cache_hit_ratio: None,
            cache_read_tokens: 0,
            prefix_match_tokens: 0,
            six_slot_breakdown: Some(SixSlotBreakdown::default()),
            ..Default::default()
        };
        st.last_cache_telemetry = Some(empty_snap);

        assert!(st.active_cache_snapshot().is_some());
        assert!(st.sampled_cache_snapshot().is_none());
        assert!(st.sampled_six_slots().is_none());

        let real_snap = CacheTelemetrySnapshot {
            prefix_stable: true,
            cache_hit_ratio: Some(0.96),
            cache_read_tokens: 4200,
            prefix_match_tokens: 4200,
            six_slot_breakdown: Some(SixSlotBreakdown {
                persona: 600,
                manual: 800,
                index: 400,
                history: 1800,
                material: 400,
                input: 200,
            }),
            ..Default::default()
        };
        st.last_cache_telemetry = Some(real_snap);
        assert!(st.sampled_cache_snapshot().is_some());
        assert_eq!(st.sampled_six_slots().unwrap().total_tokens(), 4200);
    }

    #[test]
    fn test_reasoning_support_lookup_and_narrow_1024px_dual_theme_render() {
        let api = ApiHub::new("http://127.0.0.1:7310".to_string(), None).unwrap();
        let mut st = ChatPanelState::default();
        st.initialized = true;
        st.selected_provider = Some("deepseek-exclusive".to_string());
        st.selected_model = Some("deepseek-chat".to_string());
        st.model_picker_open = true;
        st.selectable_models = Some(SelectableModelsResponse {
            ok: true,
            providers: vec![SelectableProviderGroup {
                id: "deepseek-exclusive".to_string(),
                name: "DeepSeek".to_string(),
                configured: true,
                models: vec![
                    SelectableModelItem {
                        provider: "deepseek-exclusive".to_string(),
                        model: "deepseek-chat".to_string(),
                        name: "DeepSeek Chat".to_string(),
                        configured: true,
                        supports_reasoning: false,
                        ..Default::default()
                    },
                    SelectableModelItem {
                        provider: "deepseek-exclusive".to_string(),
                        model: "deepseek-reasoner".to_string(),
                        name: "DeepSeek Reasoner".to_string(),
                        configured: true,
                        supports_reasoning: true,
                        ..Default::default()
                    },
                ],
                ..Default::default()
            }],
            ..Default::default()
        });

        assert_eq!(st.current_model_supports_reasoning(), Some(false));
        st.selected_model = Some("deepseek-reasoner".to_string());
        assert_eq!(st.current_model_supports_reasoning(), Some(true));
        st.selected_model = Some("deepseek-chat".to_string());

        for theme in ThemeId::ALL {
            set_active_theme(theme);
            let ctx = egui::Context::default();
            apply_theme_for(&ctx, theme);
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1024.0, 700.0))),
                ..Default::default()
            };
            let out = ctx.run(raw, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    render_chat_panel(ui, &api, &mut st, None, None, 1.0);
                });
            });
            assert!(!out.shapes.is_empty());
        }
        set_active_theme(ThemeId::AstralLiquidGlass);
    }

    #[test]
    fn test_b3_switching_to_non_reasoning_model_clears_effort_and_toast() {
        let mut st = ChatPanelState::default();
        st.selected_session_id = Some("sess-1".to_string());
        st.selected_provider = Some("deepseek-exclusive".to_string());
        st.selected_model = Some("deepseek-reasoner".to_string());
        st.reasoning_effort = "high".to_string();
        st.selectable_models = Some(SelectableModelsResponse {
            ok: true,
            providers: vec![SelectableProviderGroup {
                id: "deepseek-exclusive".to_string(),
                name: "DeepSeek".to_string(),
                configured: true,
                models: vec![
                    SelectableModelItem {
                        provider: "deepseek-exclusive".to_string(),
                        model: "deepseek-reasoner".to_string(),
                        configured: true,
                        supports_reasoning: true,
                        ..Default::default()
                    },
                    SelectableModelItem {
                        provider: "deepseek-exclusive".to_string(),
                        model: "deepseek-chat".to_string(),
                        configured: true,
                        supports_reasoning: false,
                        ..Default::default()
                    },
                ],
                ..Default::default()
            }],
            ..Default::default()
        });
        assert_eq!(st.effective_reasoning_effort(), "high");
        st.select_configured_model(
            "deepseek-exclusive".to_string(),
            "deepseek-chat".to_string(),
            false,
        );
        assert_eq!(st.reasoning_effort, "off");

        let resp = crate::models::SetSessionModelResponse {
            ok: true,
            model_config: Some(crate::models::SessionModelConfig {
                provider: "deepseek-exclusive".to_string(),
                model: "deepseek-chat".to_string(),
                reasoning_effort: "high".to_string(),
                ..Default::default()
            }),
            ..Default::default()
        };
        let (toast_msg, ok) = st
            .apply_ext_event(&ApiExtEvent::SessionModelSet {
                session_id: "sess-1".to_string(),
                result: Ok(resp),
            })
            .expect("should emit switch toast");
        assert!(ok);
        assert_eq!(st.reasoning_effort, "off");
        assert!(toast_msg.contains("思考强度 [不支持 · 已关闭]"));
    }

    #[test]
    fn test_companion_emotion_detection_and_pip_render() {
        assert_eq!(
            detect_reply_emotion_motion("太棒了，所有单元测试全部通过！"),
            Some(("happy_cheer", Live2DAction::Happy))
        );
        assert_eq!(
            detect_reply_emotion_motion("让我们逐步分析这个架构的根本原因"),
            Some(("think_chin", Live2DAction::Think))
        );

        let api = ApiHub::new("http://127.0.0.1:7310".to_string(), None).unwrap();
        let mut st = ChatPanelState::default();
        st.initialized = true;
        st.streaming = true;
        st.streaming_text_energy = 0.78;
        st.messages.push(ChatEntry::Assistant {
            text: "太棒了，任务已圆满完成！".to_string(),
            reasoning: String::new(),
            reasoning_open: false,
            streaming: false,
            time: None,
        });
        assert!(st
            .latest_assistant_reply_text()
            .as_deref()
            .is_some_and(|s| s.contains("任务已圆满完成")));

        let mut live2d = Live2DState::default();
        let live2d_bank = Live2DTextureBank::new(None);
        let mut soulrig = SoulRigStageController::new(None, None, false);

        for theme in ThemeId::ALL {
            set_active_theme(theme);
            let ctx = egui::Context::default();
            apply_theme_for(&ctx, theme);
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 760.0))),
                ..Default::default()
            };
            let out = ctx.run(raw, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let comp = ChatCompanionContext {
                        live2d: &mut live2d,
                        live2d_bank: &live2d_bank,
                        soulrig: &mut soulrig,
                        stage_ctrl: None,
                        powertools: None,
                        frame_id: 1,
                        dt: 0.016,
                        floating_open: false,
                    };
                    render_chat_panel_with_companion(
                        ui,
                        &api,
                        &mut st,
                        None,
                        None,
                        1.5,
                        Some(comp),
                    );
                });
            });
            assert!(!out.shapes.is_empty());
        }
        set_active_theme(ThemeId::AstralLiquidGlass);
    }

    #[test]
    fn test_pr45_image_hash_pure_image_frames_and_archive_contracts() {
        let prefix = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAAB";
        let a = format!("{prefix}AAAAAA");
        let b = format!("{prefix}AAAAAB");
        assert_ne!(image_content_hash(&a), image_content_hash(&b));

        let pure_img_frame: SessionFrame = serde_json::from_str(
            r#"{
                "seq": 1,
                "t": "2026-12-06T04:00:00Z",
                "type": "user",
                "text": "",
                "images": [{"mediaType": "image/png", "data": "iVBORw0KGgoAAAANSUhEUg=="}]
            }"#,
        )
        .unwrap();
        let (entries, _) = build_entries_from_frames(&[pure_img_frame]);
        assert_eq!(entries.len(), 1);

        let ctx = egui::Context::default();
        let mut st = ChatPanelState::default();
        for idx in 0..3 {
            let tex = ctx.load_texture(
                format!("t_{idx}"),
                egui::ColorImage::example(),
                egui::TextureOptions::LINEAR,
            );
            st.pending_images.push(PendingImage {
                media_type: "image/png".to_string(),
                data: format!("DATA_{idx}"),
                raw_bytes_len: 128,
                thumb: tex,
                thumb_size: [16, 16],
            });
        }
        st.preview_lightbox = Some(ImageLightbox::Pending(2));
        st.remove_pending_image(0);
        assert_eq!(st.preview_lightbox, Some(ImageLightbox::Pending(1)));
        st.remove_pending_image(1);
        assert_eq!(st.preview_lightbox, None);
    }

    #[test]
    fn test_session_archive_restore_delete_strict_ok_check() {
        let mut st = ChatPanelState::default();
        let active_meta = SessionMeta {
            id: "sess-active-1".to_string(),
            title: Some("活跃会话".to_string()),
            cwd: None,
            persona: None,
            created_at: None,
            mtime: None,
            bytes: Some(128),
            frames: Some(4),
            ..Default::default()
        };
        let archived_meta = SessionMeta {
            id: "sess-arch-2".to_string(),
            title: Some("归档中会话".to_string()),
            cwd: None,
            persona: None,
            created_at: None,
            mtime: None,
            bytes: Some(64),
            frames: Some(2),
            ..Default::default()
        };
        st.sessions.push(active_meta.clone());
        st.archived_sessions.push(archived_meta.clone());
        st.selected_session_id = Some(active_meta.id.clone());
        st.viewing_archived_session = Some(archived_meta.clone());
        st.show_archived = true;

        let bad = serde_json::json!({"ok": false, "error": "busy"});
        assert!(matches!(
            st.apply_ext_event(&ApiExtEvent::SessionArchived {
                session_id: active_meta.id.clone(),
                result: Ok(bad.clone()),
            }),
            Some((_, false))
        ));
        assert_eq!(st.sessions.len(), 1);

        assert!(matches!(
            st.apply_ext_event(&ApiExtEvent::SessionRestored {
                session_id: archived_meta.id.clone(),
                result: Ok(serde_json::json!({"ok": true})),
            }),
            Some((_, true))
        ));
        assert!(st.archived_sessions.is_empty());
        assert!(st.viewing_archived_session.is_none());
    }

    #[test]
    fn test_pending_first_message_preserved_until_session_created() {
        let api = ApiHub::new("http://127.0.0.1:7310".to_string(), None).unwrap();
        let ctx = egui::Context::default();
        apply_theme_for(&ctx, ThemeId::AstralLiquidGlass);
        let mut st = ChatPanelState::default();
        st.initialized = true;
        st.pending_first_message = Some("第一条必须完整送达的消息".to_string());

        for _ in 0..2 {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 760.0))),
                ..Default::default()
            };
            let _ = ctx.run(raw, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    render_chat_panel(ui, &api, &mut st, None, None, 0.5);
                });
            });
            assert_eq!(
                st.pending_first_message.as_deref(),
                Some("第一条必须完整送达的消息")
            );
        }

        let _ = st.apply_ext_event(&ApiExtEvent::SessionCreated(Ok(SessionCreateResponse {
            ok: Some(true),
            session: Some(SessionHeader {
                id: "sess-new-001".to_string(),
                ..Default::default()
            }),
            error: None,
        })));
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 760.0))),
            ..Default::default()
        };
        let _ = ctx.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                render_chat_panel(ui, &api, &mut st, None, None, 0.6);
            });
        });
        assert!(st.pending_first_message.is_none());
        assert!(st.streaming);
        assert_eq!(st.messages.len(), 2);
    }

    #[test]
    fn test_history_image_decode_safety_and_generation_isolation() {
        use base64::Engine as _;

        let mut tiny_png = Vec::new();
        {
            let img = image::RgbaImage::from_pixel(1, 1, image::Rgba([0x22, 0xD3, 0xEE, 0xFF]));
            let dynimg = image::DynamicImage::ImageRgba8(img);
            let mut cur = std::io::Cursor::new(&mut tiny_png);
            dynimg.write_to(&mut cur, image::ImageFormat::Png).unwrap();
        }
        let b64_ok = base64::engine::general_purpose::STANDARD.encode(&tiny_png);
        let decoded = decode_chat_image_base64_safe(&b64_ok).expect("valid 1x1 PNG must decode");
        assert_eq!(decoded.1, [1, 1]);

        let mut bomb_png = tiny_png.clone();
        bomb_png[16..20].copy_from_slice(&20_000_u32.to_be_bytes());
        bomb_png[20..24].copy_from_slice(&20_000_u32.to_be_bytes());
        let b64_bomb = base64::engine::general_purpose::STANDARD.encode(&bomb_png);
        assert!(decode_chat_image_base64_safe(&b64_bomb).is_none());

        let ctx = egui::Context::default();
        let mut st = ChatPanelState::default();
        let old_gen = st.image_cache_generation;
        let stale_hash = image_content_hash(&b64_ok);
        st.clear_session_image_cache();

        st.img_decode_tx
            .send(DecodedImageJobResult {
                hash: stale_hash,
                generation: old_gen,
                color_image: Some(decoded.0.clone()),
                size: [1, 1],
            })
            .unwrap();
        st.drain_async_image_workers(&ctx);
        assert!(st.peek_cached_chat_texture(stale_hash).is_none());

        st.img_decode_tx
            .send(DecodedImageJobResult {
                hash: stale_hash,
                generation: st.image_cache_generation,
                color_image: Some(decoded.0),
                size: [1, 1],
            })
            .unwrap();
        st.drain_async_image_workers(&ctx);
        assert!(st.peek_cached_chat_texture(stale_hash).is_some());
    }

    #[test]
    fn test_v221_chat_composer_never_clipped_by_bottom_bar_or_expanded_live_steps() {
        use crate::models::PlanStepItem;

        for (w, h) in [
            (1360.0_f32, 860.0_f32),
            (1280.0_f32, 720.0_f32),
            (1024.0_f32, 700.0_f32),
        ] {
            set_active_theme(ThemeId::MoonlightGlass);
            let ctx = egui::Context::default();
            apply_theme_for(&ctx, ThemeId::MoonlightGlass);

            let api = ApiHub::new("http://127.0.0.1:7310".to_string(), None).unwrap();
            let mut st = ChatPanelState::default();
            st.selected_session_id = Some("sess-layout".to_string());
            st.selected_session_title = Some("布局几何回归测试".to_string());
            st.input_text = "第一行测试消息\n第二行测试消息\n第三行确保多行不截断".to_string();

            // 注入上下文换气 SystemNotice ("watermark" 必须已本地化)
            st.apply_ext_event(&ApiExtEvent::TurnStreamSession {
                session_id: "sess-layout".to_string(),
                event: TurnStreamEvent::ContextCompacted {
                    session_id: Some("sess-layout".to_string()),
                    before_chars: None,
                    after_chars: None,
                    saved_chars: None,
                    reason: Some("watermark".to_string()),
                    summary: None,
                },
            });
            match st.messages.last() {
                Some(ChatEntry::SystemNotice { title, detail, .. }) => {
                    assert_eq!(title, "上下文换气整理");
                    assert!(
                        !detail.contains("watermark") && detail.contains("阈值"),
                        "watermark must be localized, got: {detail}"
                    );
                }
                other => panic!("expected localized SystemNotice, got {other:?}"),
            }

            // 填充 12 条 Live Steps 并展开抽屉（复现截图 1 极端场景）
            let steps: Vec<PlanStepItem> = (1..=12)
                .map(|i| PlanStepItem {
                    id: format!("s{i}"),
                    title: format!("执行工具波次 #{i} (swarm_status, swarm_read)"),
                    status: if i <= 11 {
                        "done".to_string()
                    } else {
                        "running".to_string()
                    },
                    detail: None,
                })
                .collect();
            st.focus_capsule.update_steps(steps);
            st.focus_capsule.steps_drawer_open = true;
            st.focus_capsule.update_focus(
                "正在汇总智能体团队汇报",
                Some("tool"),
                Some("swarm_read"),
            );

            let mut central_bottom = 0.0_f32;
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(w, h))),
                ..Default::default()
            };

            // 连续运行 4 帧收敛动态高度测量（含顶栏 54px 与底栏 32px，与真实主窗一致）
            for frame_idx in 0..4 {
                let mut frame_input = raw.clone();
                frame_input.time = Some(frame_idx as f64 * 0.25);
                let _ = ctx.run(frame_input, |ctx| {
                    egui::TopBottomPanel::top("test_top_chrome")
                        .exact_height(54.0)
                        .show(ctx, |ui| {
                            ui.label("top");
                        });
                    egui::TopBottomPanel::bottom("test_bottom_bar")
                        .exact_height(32.0)
                        .show(ctx, |ui| {
                            ui.label("bottom");
                        });
                    egui::CentralPanel::default().show(ctx, |ui| {
                        central_bottom = ui.max_rect().bottom();
                        render_chat_panel(ui, &api, &mut st, None, None, frame_idx as f32 * 0.25);
                    });
                });
            }

            let comp_rect = st
                .last_composer_rect
                .expect("composer must be rendered and measured");
            let focus_rect = st
                .last_focus_rect
                .expect("expanded focus capsule must be rendered and measured");

            assert!(
                focus_rect.height() <= 230.0,
                "[{w}x{h}] Live Steps expanded height {} must be capped <= 230px",
                focus_rect.height()
            );
            assert!(
                focus_rect.bottom() <= comp_rect.top() + 2.0,
                "[{w}x{h}] focus bottom {} must stay above composer top {}",
                focus_rect.bottom(),
                comp_rect.top()
            );
            assert!(
                comp_rect.bottom() <= central_bottom + 1.0,
                "[{w}x{h}] composer bottom {} must NOT be clipped below central_bottom {}",
                comp_rect.bottom(),
                central_bottom
            );
            assert!(
                comp_rect.height() >= 96.0,
                "[{w}x{h}] composer height {} must remain fully usable",
                comp_rect.height()
            );

            // 再测空白会话 + 收起 Live Steps 态（复现截图 3 输入舱底栏遮挡场景），确认同样零裁切
            st.focus_capsule.steps_drawer_open = false;
            st.focus_capsule.clear_turn();
            st.focus_capsule.update_steps(Vec::new());
            st.messages.clear();
            for frame_idx in 4..8 {
                let mut frame_input = raw.clone();
                frame_input.time = Some(frame_idx as f64 * 0.25);
                let _ = ctx.run(frame_input, |ctx| {
                    egui::TopBottomPanel::top("test_top_chrome")
                        .exact_height(54.0)
                        .show(ctx, |ui| {
                            ui.label("top");
                        });
                    egui::TopBottomPanel::bottom("test_bottom_bar")
                        .exact_height(32.0)
                        .show(ctx, |ui| {
                            ui.label("bottom");
                        });
                    egui::CentralPanel::default().show(ctx, |ui| {
                        central_bottom = ui.max_rect().bottom();
                        render_chat_panel(ui, &api, &mut st, None, None, frame_idx as f32 * 0.25);
                    });
                });
            }
            let empty_comp_rect = st
                .last_composer_rect
                .expect("empty-session composer must render");
            assert!(
                empty_comp_rect.bottom() <= central_bottom - 2.0,
                "[{w}x{h}] empty-session composer bottom {} must stay cleanly above bottom bar {}",
                empty_comp_rect.bottom(),
                central_bottom
            );
        }
    }

    #[test]
    fn test_v24_golden_three_column_1360_default_stage_and_all_7_themes() {
        use crate::stage::StageController;
        use crate::workspace::right_inspector::InspectorTab;

        let api = ApiHub::new("http://127.0.0.1:7310".to_string(), None).unwrap();
        let mut st = ChatPanelState::default();
        st.initialized = true;
        assert!(st.left_rail_open);
        assert!((206.0..=248.0).contains(&st.left_rail_width));
        assert!(!st.inspector.open);
        st.inspector.open = true;
        assert_eq!(st.inspector.active_tab, InspectorTab::SoulRig);
        assert!((360.0..=420.0).contains(&st.inspector.width));

        st.messages.push(ChatEntry::User {
            text: "请用 Rust 实现参数化立面生成，并附上核心工具调用结果。".to_string(),
            time: Some("11:20".to_string()),
            is_steer: false,
            images: vec![],
        });
        st.messages.push(ChatEntry::ToolCall {
            call_id: Some("call-v24-1".to_string()),
            name: "soul_echo_search".to_string(),
            args_summary: "{\"q\":\"parametric\"}".to_string(),
            result_summary: Some("ok".to_string()),
            ok: Some(true),
            parallel: false,
            expanded: false,
        });
        st.messages.push(ChatEntry::Assistant {
            text: "## Analysis\n\n```rust\npub fn generate_facade() -> usize { 42 }\n```"
                .to_string(),
            reasoning: "先对齐三栏构图与七曜材质。".to_string(),
            reasoning_open: false,
            streaming: false,
            time: Some("11:21".to_string()),
        });

        let mut live2d = Live2DState::default();
        let live2d_bank = Live2DTextureBank::new(None);
        let mut soulrig = SoulRigStageController::new(None, None, false);
        let mut stage_ctrl = StageController::new(false);

        for theme in ThemeId::ALL {
            set_active_theme(theme);
            let ctx = egui::Context::default();
            apply_theme_for(&ctx, theme);
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1360.0, 860.0))),
                ..Default::default()
            };
            let out = ctx.run(raw, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let comp = ChatCompanionContext {
                        live2d: &mut live2d,
                        live2d_bank: &live2d_bank,
                        soulrig: &mut soulrig,
                        stage_ctrl: Some(&mut stage_ctrl),
                        powertools: None,
                        frame_id: 2,
                        dt: 0.016,
                        floating_open: false,
                    };
                    render_chat_panel_with_companion(
                        ui,
                        &api,
                        &mut st,
                        None,
                        None,
                        1.0,
                        Some(comp),
                    );
                });
            });
            assert!(!out.shapes.is_empty(), "theme {theme:?} must render shapes");
            // 验证 1360px 下右翼默认展开且处于伴随舞台态
            assert!(
                st.companion_pip_expanded,
                "theme {theme:?} must keep right stage expanded at 1360px"
            );
            let comp_r = st.last_composer_rect.expect("composer rect measured");
            assert!(
                comp_r.width() >= 520.0,
                "theme {theme:?} center composer width {} must stay >= 520px",
                comp_r.width()
            );
        }
        set_active_theme(ThemeId::AbyssalBiolume);
    }

    #[test]
    fn test_v302_harness_sidebar_native_isolation_auto_title_and_drawer_render() {
        let native = SessionMeta {
            id: "s_1a2b3c4d".to_string(),
            title: Some("排查 Rust 侧边栏滚动".to_string()),
            source: Some("native".to_string()),
            is_native: Some(true),
            pinned: true,
            ..Default::default()
        };
        let agy = SessionMeta {
            id: "agy-1588a9".to_string(),
            title: None,
            ..Default::default()
        };
        let aurabot = SessionMeta {
            id: "ab-rust-pr".to_string(),
            title: None,
            ..Default::default()
        };

        assert!(native.resolved_is_native());
        assert_eq!(native.resolved_source_tag(), None);
        assert!(!agy.resolved_is_native());
        assert_eq!(agy.resolved_source_tag(), Some("AGY"));
        assert!(!aurabot.resolved_is_native());
        assert_eq!(aurabot.resolved_source_tag(), Some("AuraBot"));

        // SSE session_title 实时刷新标题
        let mut st = ChatPanelState::default();
        st.initialized = true;
        st.selected_session_id = Some(native.id.clone());
        st.sessions = vec![native.clone(), agy.clone(), aurabot.clone()];
        assert!(
            !st.left_rail_ui.external_drawer_open,
            "外部平台抽屉必须默认收起"
        );

        let parsed = TurnStreamEvent::parse_sse_json(&serde_json::json!({
            "kind": "session_title",
            "sessionId": "s_1a2b3c4d",
            "title": "自动精炼后的精准标题",
            "autoTitled": true
        }))
        .expect("session_title event must parse");
        st.apply_ext_event(&ApiExtEvent::TurnStreamSession {
            session_id: "s_1a2b3c4d".to_string(),
            event: parsed,
        });
        assert_eq!(
            st.selected_session_title.as_deref(),
            Some("自动精炼后的精准标题")
        );

        // 渲染默认收起态 + 展开外部抽屉态均不崩溃且正常输出图形
        let api = ApiHub::new("http://127.0.0.1:7310".to_string(), None).unwrap();
        let ctx = egui::Context::default();
        apply_theme_for(&ctx, ThemeId::AstralLiquidGlass);
        for drawer_open in [false, true] {
            st.left_rail_ui.external_drawer_open = drawer_open;
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 760.0))),
                ..Default::default()
            };
            let out = ctx.run(raw, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    render_chat_panel(ui, &api, &mut st, None, None, 1.0);
                });
            });
            assert!(!out.shapes.is_empty());
        }
    }

    #[test]
    fn test_v320_ptc_checkpoint_sse_parse_and_tool_binding() {
        // 1. 解析 kind/type == "ptc_checkpoint"
        let ev1 = TurnStreamEvent::parse_sse_json(&serde_json::json!({
            "kind": "ptc_checkpoint",
            "type": "ptc_checkpoint",
            "sessionId": "sess-ptc-1",
            "turnId": "turn-9",
            "description": "批量扫描目录并统计行数",
            "checkpoint": {
                "index": 1,
                "label": "列出候选文件",
                "data": { "files": 12, "matched": 4 },
                "truncated": false,
                "at": "2026-12-11T08:10:00Z"
            }
        }))
        .expect("ptc_checkpoint must parse");
        assert_eq!(ev1.session_id(), Some("sess-ptc-1"));
        match &ev1 {
            TurnStreamEvent::PtcCheckpoint {
                description,
                checkpoint,
                ..
            } => {
                assert_eq!(description, "批量扫描目录并统计行数");
                assert_eq!(checkpoint.index, 1);
                assert_eq!(checkpoint.label, "列出候选文件");
                assert!(checkpoint.data_summary.contains("\"matched\":4"));
                assert!(!checkpoint.truncated);
            }
            other => panic!("expected PtcCheckpoint, got {other:?}"),
        }

        // 2. 挂载到当前活跃 soul_ptc_exec 工具调用卡片，并确保无跨会话窜流
        let mut st = ChatPanelState::default();
        st.selected_session_id = Some("sess-ptc-1".to_string());
        st.apply_ext_event(&ApiExtEvent::TurnStreamSession {
            session_id: "sess-ptc-1".to_string(),
            event: TurnStreamEvent::Tool {
                call_id: Some("call_ptc_1".to_string()),
                name: "soul_ptc_exec".to_string(),
                args: serde_json::json!({ "description": "批量扫描目录并统计行数" }),
                parallel: false,
            },
        });
        st.apply_ext_event(&ApiExtEvent::TurnStreamSession {
            session_id: "sess-ptc-1".to_string(),
            event: ev1,
        });
        let bound = st
            .tool_group_ui
            .checkpoints_for_call(Some("call_ptc_1"), true, true);
        assert_eq!(bound.len(), 1);
        assert_eq!(bound[0].label, "列出候选文件");
        assert_eq!(st.tool_group_ui.active_ptc_checkpoints.len(), 1);
    }

    #[test]
    fn test_v320_harness_presets_and_session_preset_readonly_enforcement() {
        let presets_resp: crate::models::HarnessPresetsResponse = serde_json::from_str(
            r#"{
                "ok": true,
                "count": 2,
                "presets": [
                    {
                        "id": "yanqing-all",
                        "name": "全能探索（默认）",
                        "badge": "默认",
                        "description": "完整原生工具直连 + 按需增强版 PTC 开启",
                        "builtin": true,
                        "readonly": false,
                        "ptc": { "enabled": true, "maxToolCalls": 30, "allowWrite": false },
                        "toolPolicy": { "allow": null, "deny": [] }
                    },
                    {
                        "id": "yanqing-social-readonly",
                        "name": "社交零执行安全",
                        "badge": "只读安全",
                        "description": "严格只读安全沙箱",
                        "builtin": true,
                        "readonly": true,
                        "ptc": { "enabled": false, "maxToolCalls": 0, "allowWrite": false },
                        "toolPolicy": { "allow": null, "deny": ["run_command", "soul_ptc_exec"], "readonly": true }
                    }
                ]
            }"#,
        )
        .expect("HarnessPresetsResponse must deserialize");
        assert!(presets_resp.ok);
        assert_eq!(presets_resp.presets.len(), 2);
        assert!(!presets_resp.presets[0].is_readonly());
        assert!(presets_resp.presets[1].is_readonly());

        let ro_session: crate::models::SessionPresetResponse = serde_json::from_str(
            r#"{
                "ok": true,
                "sessionId": "s_ro_1",
                "presetId": "yanqing-social-readonly",
                "ptcEnabled": true,
                "ptcOverride": null,
                "readonly": true,
                "preset": {
                    "id": "yanqing-social-readonly",
                    "name": "社交零执行安全",
                    "readonly": true,
                    "ptc": { "enabled": false }
                }
            }"#,
        )
        .expect("SessionPresetResponse must deserialize");

        let mut st = ChatPanelState::default();
        st.selected_session_id = Some("s_ro_1".to_string());
        st.apply_ext_event(&ApiExtEvent::HarnessPresets(Ok(presets_resp)));
        assert!(st.presets_loaded);
        assert_eq!(st.harness_presets.len(), 2);

        let toast = st.apply_ext_event(&ApiExtEvent::SessionPresetSet {
            session_id: "s_ro_1".to_string(),
            result: Ok(ro_session),
        });
        assert!(toast.is_some());
        assert_eq!(st.active_preset_id, "yanqing-social-readonly");
        assert!(st.active_preset_readonly);
        assert!(
            !st.active_ptc_enabled,
            "readonly preset must force ptc_enabled = false"
        );
    }
}
