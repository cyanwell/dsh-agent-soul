#[cfg(test)]
mod context_vitals_sync_tests {
    use super::super::*;
    use crate::models::ContextWatermarkSpec;
    use crate::powertools::models::QuotaItem;

    fn make_base_vitals(sid: &str, est: u64, win: u64) -> ContextVitalsResponse {
        ContextVitalsResponse {
            ok: true,
            session_id: Some(sid.to_string()),
            model: Some("deepseek-chat".to_string()),
            context_window_source: "model-catalog".to_string(),
            estimated_tokens: est,
            window_tokens: win,
            frame_count: 12,
            max_frames: 200,
            usage_ratio: if win > 0 {
                est as f64 / win as f64
            } else {
                0.0
            },
            watermark: ContextWatermarkSpec {
                warn: 0.65,
                alert: 0.80,
                emergency: 0.92,
                compact: 0.72,
            },
            level: "ok".to_string(),
            error: None,
            ..Default::default()
        }
    }

    #[test]
    fn merges_powertools_live_77k_when_static_vitals_is_zero() {
        // 复现真机痛点：/api/context/vitals 暂报 0%，右翼 Powertools 已有 77.17K / 131072
        let base = make_base_vitals("sess-1", 0, 131_072);
        let q = QuotaItem {
            key: "context".to_string(),
            used: Some(77_170.0),
            limit: Some(131_072.0),
            pct: Some(58.88),
            level: "ok".to_string(),
            ..Default::default()
        };
        let eff = resolve_effective_context_vitals(
            Some("sess-1"),
            Some(&base),
            None,
            Some((Some("sess-1"), &q)),
            true,
        )
        .expect("must produce merged vitals");
        assert_eq!(eff.estimated_tokens, 77_170);
        assert!((eff.usage_ratio - (77_170.0 / 131_072.0)).abs() < 1e-4);
        assert_eq!((eff.usage_ratio * 100.0).round() as u32, 59);
    }

    #[test]
    fn synthesizes_vitals_from_stream_cache_telemetry_and_escalates_level() {
        let snap = CacheTelemetrySnapshot {
            total_context_tokens: 110_000,
            budget_tokens: 131_072,
            watermark_ratio: 110_000.0 / 131_072.0,
            ..Default::default()
        };
        let eff =
            resolve_effective_context_vitals(Some("sess-stream"), None, Some(&snap), None, true)
                .expect("must synthesize from live cache telemetry");
        assert_eq!(eff.estimated_tokens, 110_000);
        assert_eq!(eff.window_tokens, 131_072);
        assert_eq!(eff.level, "alert");
    }

    #[test]
    fn ignores_mismatched_session_vitals_and_quota() {
        let stale_base = make_base_vitals("sess-old", 90_000, 131_072);
        let stale_q = QuotaItem {
            key: "context".to_string(),
            used: Some(80_000.0),
            limit: Some(131_072.0),
            pct: Some(61.0),
            ..Default::default()
        };
        let eff = resolve_effective_context_vitals(
            Some("sess-new"),
            Some(&stale_base),
            None,
            Some((Some("sess-old"), &stale_q)),
            false,
        );
        assert!(eff.is_none(), "不同会话的旧数据不得串台显示");
    }
}

#[cfg(test)]
mod ion_delivery_tests {
    use super::super::*;
    use crate::models::{SessionCreateResponse, SessionHeader};

    fn pending_photo() -> PendingImage {
        let context = egui::Context::default();
        let thumb = context.load_texture(
            "synthetic",
            egui::ColorImage::new([1, 1], Color32::WHITE),
            Default::default(),
        );
        PendingImage {
            media_type: "image/png".into(),
            data: "fixture".into(),
            thumb,
            raw_bytes_len: 7,
            thumb_size: [1, 1],
        }
    }

    #[test]
    fn responsive_workspace_uses_three_width_bands_and_preserves_preferences() {
        let mut state = ChatPanelState::default();
        state.inspector.open = true;
        state.left_rail_open = true;
        state.compact_layout = true;
        state.compact_inspector = true;
        let wide = state.panel_targets(1280., 8.);
        assert!(wide.0 > 0. && wide.1 > 0.);
        let mid = state.panel_targets(1100., 8.);
        assert_eq!(mid.0, 0.);
        assert!(mid.1 >= 300. && 1100. - mid.1 - 8. >= 520.);
        assert_eq!(state.panel_targets(959., 8.), (0.0, 0.0));
        assert!(state.inspector_is_visible());
        state.toggle_inspector();
        assert_eq!(state.panel_targets(1100., 8.).1, 0.);
        assert_eq!(wide, state.panel_targets(1280., 8.));
    }

    #[test]
    fn queue_follows_session_and_keeps_original_attachments() {
        let mut state = ChatPanelState::default();
        state.selected_session_id = Some("other".into());
        state.add_turn_to_queue("mine".into(), "one".into(), vec![pending_photo()]);
        state.add_turn_to_queue("mine".into(), "two".into(), vec![]);
        state.pending_images.push(pending_photo());
        assert!(state.take_turn_for_active_session().is_none());
        state.selected_session_id = Some("mine".into());
        state.viewing_archived_session = Some(SessionMeta::default());
        assert!(state.take_turn_for_active_session().is_none());
        state.viewing_archived_session = None;
        state.streaming = true;
        assert!(state.take_turn_for_active_session().is_none());
        state.streaming = false;
        let (sid, t) = state.take_turn_for_active_session().unwrap();
        assert_eq!(
            (sid.as_str(), t.text.as_str(), t.images.len()),
            ("mine", "one", 1)
        );
        let (_, t) = state.take_turn_for_active_session().unwrap();
        assert_eq!((t.text.as_str(), t.images.len()), ("two", 0));
        assert_eq!(state.pending_images.len(), 1);
        assert!(state.turn_queues.is_empty());
    }

    #[test]
    fn first_message_waits_for_its_own_receipt_even_when_another_session_opens() {
        let mut state = ChatPanelState::default();
        state.pending_first_message = Some("first".into());
        state.first_images = vec![pending_photo()];
        state.selected_session_id = Some("existing".into());
        assert!(state.take_turn_for_active_session().is_none());
        let _ = state.apply_ext_event(&ApiExtEvent::SessionCreated(Ok(SessionCreateResponse {
            ok: Some(true),
            session: Some(SessionHeader {
                id: "created".into(),
                ..Default::default()
            }),
            error: None,
        })));
        assert_eq!(state.selected_session_id.as_deref(), Some("existing"));
        assert!(state.take_turn_for_active_session().is_none());
        assert!(state.sessions.iter().any(|s| s.id == "created"));
        state.selected_session_id = Some("created".into());
        let (sid, turn) = state.take_turn_for_active_session().unwrap();
        assert_eq!(
            (sid.as_str(), turn.text.as_str(), turn.images.len()),
            ("created", "first", 1)
        );
    }

    #[test]
    fn failed_creation_and_welcome_actions_keep_drafts_local() {
        use crate::ion::WelcomeAction;
        let mut state = ChatPanelState::default();
        state.pending_first_message = Some("old".into());
        state.input_text = "new".into();
        state.first_images = vec![pending_photo()];
        state.first_workspace = Some(None);
        let _ = state.apply_ext_event(&ApiExtEvent::SessionCreated(Ok(SessionCreateResponse {
            ok: Some(false),
            session: None,
            error: None,
        })));
        assert_eq!(state.input_text, "old\nnew");
        assert_eq!(state.pending_images.len(), 1);
        assert!(!state.needs_workspace_choice());
        state.ion_start(WelcomeAction::Recall);
        assert_eq!(
            state.take_pending_cross_nav(),
            Some(WorkspaceCrossNav::OpenEchoObservatory)
        );
        state.ion_start(WelcomeAction::Diagnostics);
        assert_eq!(
            state.take_pending_cross_nav(),
            Some(WorkspaceCrossNav::OpenKernelDiagnostics)
        );
        state.ion_start(WelcomeAction::Plan);
        assert_eq!(state.input_text, "old\nnew");
        state.input_text.clear();
        state.ion_start(WelcomeAction::Plan);
        assert!(state.input_text.contains("待办"));
        assert_eq!(state.pending_images.len(), 1);
        assert!(!state.streaming && state.turn_queues.is_empty() && !state.create_session_busy);
    }
}

#[cfg(test)]
mod tide_arc_welcome_click_tests {
    use super::super::{
        compute_tide_split_prompt_rects, compute_welcome_hero_target_height,
        compute_widescreen_prompt_rects, render_tide_arc_welcome_hero,
        should_show_scroll_to_bottom_pill,
    };
    use crate::api::ApiHub;
    use crate::chat_panel::ChatPanelState;
    use crate::theme::{active_theme, set_active_theme, ThemeId};
    use egui::{pos2, vec2, Context, Event, Frame, PointerButton, RawInput, Rect};

    fn raw_frame(events: Vec<Event>) -> RawInput {
        RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 800.0))),
            events,
            ..RawInput::default()
        }
    }

    fn render_welcome(ctx: &Context, api: &ApiHub, state: &mut ChatPanelState, theme: ThemeId) {
        let _ = ctx.run(raw_frame(Vec::new()), |ctx| {
            set_active_theme(theme);
            egui::CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                render_tide_arc_welcome_hero(ui, api, state, None, 1200.0);
            });
        });
    }

    fn click_welcome_prompt(
        ctx: &Context,
        api: &ApiHub,
        state: &mut ChatPanelState,
        theme: ThemeId,
        pos: egui::Pos2,
    ) {
        for pressed in [true, false] {
            let _ = ctx.run(
                raw_frame(vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ]),
                |ctx| {
                    set_active_theme(theme);
                    egui::CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                        render_tide_arc_welcome_hero(ui, api, state, None, 1200.0);
                    });
                },
            );
        }
    }

    #[test]
    fn headless_pointer_clicks_fill_each_tide_arc_welcome_prompt() {
        let prev_theme = active_theme();
        let api = ApiHub::new("http://127.0.0.1:1".to_string(), None)
            .expect("loopback API client should initialize without opening a GUI");

        // 1. TideLetterR2 经典左右分栏（3 张纵向斜切卡）
        set_active_theme(ThemeId::TideLetterR2);
        let ctx_tide = Context::default();
        let bounds = Rect::from_min_size(pos2(0.0, 0.0), vec2(1200.0, 560.0));
        let copy_rect = Rect::from_min_max(
            pos2(bounds.width() * 0.54 + 18.0, bounds.top()),
            pos2(bounds.right() - 4.0, bounds.bottom()),
        );
        let tide_cards_top = (bounds.height() * 0.06).clamp(14.0, 34.0) + 8.0 + 46.0 + 34.0 + 26.0;
        let tide_rects = compute_tide_split_prompt_rects(copy_rect, tide_cards_top);
        let mut received_tide = Vec::new();
        for rect in tide_rects {
            assert!(rect.bottom() <= bounds.bottom());
            let mut state = ChatPanelState::default();
            state.create_session_busy = true;
            state.left_rail_ui.draft_workspace_choice = Some(None);
            render_welcome(&ctx_tide, &api, &mut state, ThemeId::TideLetterR2);
            click_welcome_prompt(
                &ctx_tide,
                &api,
                &mut state,
                ThemeId::TideLetterR2,
                rect.center(),
            );
            received_tide.push(
                state
                    .pending_first_message
                    .clone()
                    .expect("each TideLetterR2 welcome prompt should queue a message"),
            );
        }
        assert_eq!(received_tide.len(), 3);
        assert!(received_tide[0] != received_tide[1] && received_tide[1] != received_tide[2]);

        // 2. 非 TideLetterR2 宽屏剧照 + 下方横向 3 列快捷启程卡
        set_active_theme(ThemeId::NeoCeladonEditorial);
        let ctx_wide = Context::default();
        let banner_h = (bounds.height() * 0.46).clamp(150.0, 258.0);
        let gap_mid = (bounds.height() * 0.032).clamp(10.0, 16.0);
        let header_h = (bounds.height() * 0.115).clamp(38.0, 48.0);
        let gap_cards = (bounds.height() * 0.025).clamp(8.0, 12.0);
        let wide_rects =
            compute_widescreen_prompt_rects(bounds, 1.0 + banner_h + gap_mid + header_h + gap_cards);
        let mut received_wide = Vec::new();
        for rect in wide_rects {
            assert!(rect.bottom() <= bounds.bottom());
            let mut state = ChatPanelState::default();
            state.create_session_busy = true;
            state.left_rail_ui.draft_workspace_choice = Some(None);
            render_welcome(&ctx_wide, &api, &mut state, ThemeId::NeoCeladonEditorial);
            click_welcome_prompt(
                &ctx_wide,
                &api,
                &mut state,
                ThemeId::NeoCeladonEditorial,
                rect.center(),
            );
            received_wide.push(
                state
                    .pending_first_message
                    .clone()
                    .expect("each widescreen welcome prompt should queue a message"),
            );
        }
        assert_eq!(received_wide.len(), 3);
        assert!(received_wide[0] != received_wide[1] && received_wide[1] != received_wide[2]);

        set_active_theme(prev_theme);
    }

    #[test]
    fn empty_session_suppresses_scroll_to_bottom_and_adapts_welcome_height() {
        // 空会话即使存在残留滚动偏移，也绝不显示「回到底部」浮钮压住欢迎图
        assert!(!should_show_scroll_to_bottom_pill(false, true, 160.0));
        assert!(!should_show_scroll_to_bottom_pill(false, true, 25.0));
        // 非空会话且向上滚动超出阈值时才显示
        assert!(should_show_scroll_to_bottom_pill(true, true, 64.0));
        assert!(!should_show_scroll_to_bottom_pill(true, false, 64.0));
        assert!(!should_show_scroll_to_bottom_pill(true, true, 16.0));

        // 欢迎区响应式高度必须严格落入 [340, 560]，确保 3 张启程卡在紧凑/高屏视口均完整可见
        assert_eq!(compute_welcome_hero_target_height(240.0), 340.0);
        assert_eq!(compute_welcome_hero_target_height(450.0), 450.0);
        assert_eq!(compute_welcome_hero_target_height(920.0), 560.0);
        assert_eq!(compute_welcome_hero_target_height(f32::INFINITY), 480.0);

        for h in [340.0_f32, 420.0, 560.0] {
            let bounds = Rect::from_min_size(pos2(0.0, 0.0), vec2(960.0, h));
            let banner_h = (h * 0.46).clamp(150.0, 258.0);
            let gap_mid = (h * 0.032).clamp(10.0, 16.0);
            let header_h = (h * 0.115).clamp(38.0, 48.0);
            let gap_cards = (h * 0.025).clamp(8.0, 12.0);
            let wide_rects = compute_widescreen_prompt_rects(
                bounds,
                1.0 + banner_h + gap_mid + header_h + gap_cards,
            );
            for (idx, r) in wide_rects.iter().enumerate() {
                assert!(
                    r.bottom() <= bounds.bottom() + 0.5,
                    "h={h} card {idx} bottom {:.1} exceeded bounds {:.1}",
                    r.bottom(),
                    bounds.bottom()
                );
            }
        }
    }
}

#[cfg(test)]
mod virtual_message_layout_tests {
    use super::super::*;

    #[test]
    fn two_thousand_variable_height_messages_only_select_a_small_visible_window() {
        let messages = (0..2000)
            .map(|index| ChatEntry::Assistant {
                text: "x".repeat((index % 240) + 1),
                reasoning: String::new(),
                reasoning_open: false,
                streaming: false,
                time: None,
            })
            .collect::<Vec<_>>();
        let mut layout = MessageFlowLayout::default();
        layout.sync(
            &messages,
            &HashMap::new(),
            Some("session-a"),
            2000,
            720.0,
            ThemeId::default(),
            0,
        );
        let mid_offset = layout.heights.prefix_sum(1000) + 12.0;
        let visible = layout.visible_range(mid_offset, 640.0, 4);
        assert!(visible.start <= 1000 && visible.end > 1000);
        assert!(visible.len() < 80, "visible range unexpectedly large: {visible:?}");
        assert_eq!(layout.items.len(), 2000);

        let expected_prefix = layout.heights.values.iter().take(1000).sum::<f32>();
        assert!((layout.heights.prefix_sum(1000) - expected_prefix).abs() < 0.1);
    }

    #[test]
    fn measured_height_updates_keep_the_scrolled_anchor_stable() {
        let mut heights = FenwickHeightIndex::default();
        heights.reset((0..2000).map(|index| 40.0 + (index % 11) as f32 * 7.0));
        let anchor = 1200usize;
        let mut scroll_offset = heights.prefix_sum(anchor) + 15.0;
        let mut correction = 0.0;
        for index in 0..anchor {
            correction += heights.set(index, heights.values[index] + 3.0);
        }
        scroll_offset += correction;
        let new_anchor_screen_y = heights.prefix_sum(anchor) + 15.0 - scroll_offset;
        assert!(new_anchor_screen_y.abs() < 0.1);
    }
}

#[cfg(test)]
mod workspace_v45_core_tests {
    use super::super::*;
    use crate::models::HarnessSteerResponse;

    #[test]
    fn three_band_responsive_auto_collapses_left_and_triggers_fullpage_review() {
        let mut state = ChatPanelState::default();
        state.left_rail_open = true;
        state.inspector.open = false;

        // 1. 960..1279px with right inspector closed: left rail stays available
        let mid_no_right = state.panel_targets(1100.0, 8.0);
        assert!(mid_no_right.0 > 0.0);
        assert_eq!(mid_no_right.1, 0.0);
        assert!(!state.should_use_fullpage_review(1100.0, 8.0));

        // 2. 960..1279px with right inspector opened: auto-collapses left rail
        state.inspector.open = true;
        state.compact_layout = true;
        state.compact_inspector = true;
        let mid_with_right = state.panel_targets(1100.0, 8.0);
        assert_eq!(mid_with_right.0, 0.0);
        assert!(mid_with_right.1 >= 320.0);

        // 3. When center < 520px in 960..1279px, automatically switches to fullpage review
        state.inspector.width = 480.0;
        assert!(state.should_use_fullpage_review(980.0, 8.0));

        // 4. < 960px narrow band switches single-page stack without touching unsent draft
        state.input_text = "保留中的窄屏草稿".to_string();
        state.narrow_page = NarrowWorkspacePage::Artifacts;
        state.narrow_page = NarrowWorkspacePage::List;
        state.narrow_page = NarrowWorkspacePage::Chat;
        assert_eq!(state.input_text, "保留中的窄屏草稿");
    }

    #[test]
    fn switching_sessions_preserves_and_restores_per_session_drafts_atomically() {
        let dir = std::env::temp_dir().join(format!(
            "as-ws-draft-iso-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let api = ApiHub::new("http://127.0.0.1:1".to_string(), None).unwrap();
        let mut state = ChatPanelState::default();
        state.prefs_dir = Some(dir.clone());
        state.selected_session_id = Some("sess-a".into());
        state.input_text = "甲组未发草稿".into();

        state.select_session(&api, "sess-b".into());
        assert_eq!(state.input_text, "");
        state.input_text = "乙组未发草稿".into();

        state.select_session(&api, "sess-a".into());
        assert_eq!(state.input_text, "甲组未发草稿");

        // Reload from disk verifies atomic persistence across restarts
        let reloaded = WorkspaceProjectIndex::load(&dir).unwrap();
        assert_eq!(reloaded.load_draft("sess-a"), "甲组未发草稿");
        assert_eq!(reloaded.load_draft("sess-b"), "乙组未发草稿");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn steering_receipt_transitions_on_steer_applied_and_failure_preserves_draft() {
        let mut state = ChatPanelState::default();
        state.workspace_group_filter = "丙组".into();
        state.composer_ui.steering_state.mark_pending(
            "丙组",
            "只改丙，让人物看向对方",
            "ts-1",
        );
        assert_eq!(
            state.composer_ui.steering_state.display_status().as_deref(),
            Some("已发给 丙组，正在等它接收…")
        );

        // SteerApplied ack flips receipt to "<目标> 已收到"
        let _ = state.apply_turn_stream_event_foreground(&TurnStreamEvent::SteerApplied {
            count: 1,
            texts: vec!["只改丙，让人物看向对方".into()],
            step: Some(3),
        });
        assert_eq!(
            state.composer_ui.steering_state.display_status().as_deref(),
            Some("丙组 已收到")
        );

        // Failed TurnSteer transitions to Failed and preserves draft
        state
            .composer_ui
            .steering_state
            .mark_pending("丙组", "补充细节", "ts-2");
        let _ = state.apply_ext_event(&ApiExtEvent::TurnSteer(Ok(HarnessSteerResponse {
            ok: false,
            queue_depth: None,
            error: Some("服务离线".into()),
            ..Default::default()
        })));
        assert_eq!(
            state.composer_ui.steering_state.display_status().as_deref(),
            Some("发给 丙组 失败：服务离线")
        );
        let (_, retry_draft) = state
            .composer_ui
            .steering_state
            .take_retry_payload()
            .expect("retry draft must be preserved");
        assert_eq!(retry_draft, "补充细节");
    }

    #[test]
    fn inline_remember_note_pins_persists_and_unpins_cleanly() {
        let dir = std::env::temp_dir().join(format!(
            "as-ws-pin-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let mut state = ChatPanelState::default();
        state.prefs_dir = Some(dir.clone());
        let pinned = state.project_index.pin_memory_note(
            "a_msg_2".into(),
            "保留两人视线交流的感觉".into(),
            MemoryScope::ThisProject,
            "sess-yi".into(),
            Some("proj-1".into()),
            Some("round-1".into()),
            String::new(),
        );
        state.persist_project_index();

        let reloaded = WorkspaceProjectIndex::load(&dir).unwrap();
        let found = reloaded
            .find_pinned_note("sess-yi", "a_msg_2")
            .expect("pinned note must persist");
        assert_eq!(found.scope, MemoryScope::ThisProject);

        assert!(state.project_index.unpin_memory_note(&pinned.id));
        state.persist_project_index();
        let reloaded2 = WorkspaceProjectIndex::load(&dir).unwrap();
        assert!(reloaded2.find_pinned_note("sess-yi", "a_msg_2").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn v450_huanqi_and_compact_events_never_show_fake_green_or_raw_reason_on_fidelity_block() {
        let mut state = ChatPanelState::default();

        // 1. POST /api/context/huanqi returning ok:true, compacted:false, skippedReason:fidelity-blocked
        let ctx_payload = r#"{
            "ok": true,
            "sessionId": "s-demo",
            "compacted": false,
            "wouldCommit": false,
            "skipped": true,
            "skippedReason": "fidelity-blocked",
            "savedTokens": 0,
            "reason": "desktop-vitals-bar",
            "message": "换气未保存：保真保护拦截（关键条件原文缺失），本次释放 0 tokens",
            "fidelityBlockDetails": {
                "blocked": true,
                "reasons": ["condition_missing"],
                "missingObligationCount": 2,
                "missingObligationSeqs": [3, 9]
            }
        }"#;
        let parsed_ctx: crate::models::ContextHuanqiResponse =
            serde_json::from_str(ctx_payload).expect("ContextHuanqiResponse parse");
        assert!(parsed_ctx.ok && !parsed_ctx.compacted);
        assert_eq!(parsed_ctx.skipped_reason.as_deref(), Some("fidelity-blocked"));
        assert!(parsed_ctx.error.is_none(), "message must not alias into error");
        let (msg1, green1) = state
            .apply_ext_event(&ApiExtEvent::ContextHuanqi(Ok(parsed_ctx)))
            .expect("must emit toast");
        assert!(!green1, "fidelity-blocked must NEVER emit a green toast");
        assert!(msg1.contains("保真") && msg1.contains("0 tokens"));
        assert!(!msg1.contains("通畅"), "must not claim window is healthy: {msg1}");

        // 2. POST /api/harness/compact returning ok:true, compacted:false, reason:manual-compact, skippedReason:fidelity-blocked
        let harness_payload = r#"{
            "ok": true,
            "mode": "native",
            "sessionId": "s-demo",
            "compacted": false,
            "wouldCommit": false,
            "skipped": true,
            "skippedReason": "fidelity-blocked",
            "savedTokens": 0,
            "reason": "manual-compact",
            "fidelityBlockDetails": {
                "blocked": true,
                "reasons": ["retention_below_threshold:0.25<0.75", "condition_missing"]
            }
        }"#;
        let parsed_harness: crate::models::HarnessCompactResponse =
            serde_json::from_str(harness_payload).expect("HarnessCompactResponse parse");
        let (msg2, green2) = state
            .apply_ext_event(&ApiExtEvent::HarnessCompact(Ok(parsed_harness)))
            .expect("must emit toast");
        assert!(!green2, "fidelity-blocked harness compact must NEVER emit a green toast");
        assert!(msg2.contains("未压缩") && msg2.contains("保真") && msg2.contains("0 tokens"));
        assert!(!msg2.contains("manual-compact"), "must never leak raw internal reason: {msg2}");

        // 3. True compaction success emits green toast with real frame/token counts
        let ok_payload = r#"{
            "ok": true,
            "sessionId": "s-demo",
            "compacted": true,
            "wouldCommit": true,
            "compactedFrames": 16,
            "keptTailFrames": 12,
            "savedTokens": 1280
        }"#;
        let parsed_ok: crate::models::ContextHuanqiResponse =
            serde_json::from_str(ok_payload).expect("ContextHuanqiResponse ok parse");
        let (msg3, green3) = state
            .apply_ext_event(&ApiExtEvent::ContextHuanqi(Ok(parsed_ok)))
            .expect("must emit toast");
        assert!(green3, "real compaction should emit green toast");
        assert!(msg3.contains("16") && msg3.contains("1280"));
    }
}

#[cfg(test)]
mod tool_group_layout_epoch_tests {
    use super::super::*;
    use crate::theme::ThemeId;

    fn user_msg(text: &str) -> ChatEntry {
        ChatEntry::User {
            text: text.to_string(),
            time: None,
            is_steer: false,
            images: Vec::new(),
        }
    }

    fn tool_msg(cid: &str, name: &str) -> ChatEntry {
        ChatEntry::ToolCall {
            call_id: Some(cid.to_string()),
            name: name.to_string(),
            args_summary: "{}".to_string(),
            result_summary: Some("ok".to_string()),
            ok: Some(true),
            parallel: false,
            expanded: false,
        }
    }

    fn assistant_streaming_empty() -> ChatEntry {
        ChatEntry::Assistant {
            text: String::new(),
            reasoning: String::new(),
            reasoning_open: false,
            streaming: true,
            time: None,
        }
    }

    #[test]
    fn crash_path_1_sliding_window_overwrite_triggers_layout_reset() {
        let mut state = ChatPanelState::default();
        let durs = HashMap::new();
        state.selected_session_id = Some("sess-win".to_string());
        state.replace_messages(vec![
            user_msg("u0"),
            tool_msg("t1", "shell_exec"),
            tool_msg("t2", "read_file"),
        ]);
        let mut layout = MessageFlowLayout::default();
        layout.sync(
            &state.messages,
            &durs,
            state.selected_session_id.as_deref(),
            300,
            740.0,
            ThemeId::ObsidianPrism,
            state.messages_epoch,
        );
        assert!(layout.items.iter().any(|i| i.tool_group));

        // 300-frame sliding window shifts / overwrites with same length but no tool calls at old indices
        let epoch_before = state.messages_epoch;
        state.replace_messages(vec![user_msg("u1"), user_msg("u2"), user_msg("u3")]);
        assert!(state.messages_epoch > epoch_before);
        layout.sync(
            &state.messages,
            &durs,
            state.selected_session_id.as_deref(),
            300,
            740.0,
            ThemeId::ObsidianPrism,
            state.messages_epoch,
        );
        assert!(
            layout.items.iter().all(|i| !i.tool_group),
            "layout must reset on messages_epoch change even when len is unchanged"
        );
    }

    #[test]
    fn crash_path_2_cached_session_swap_then_async_overwrite_resyncs() {
        let mut state = ChatPanelState::default();
        let durs = HashMap::new();
        state.selected_session_id = Some("sess-aurabot".to_string());
        state.replace_messages(vec![user_msg("cached-0"), tool_msg("c1", "soul_health")]);

        let mut layout = MessageFlowLayout::default();
        layout.sync(
            &state.messages,
            &durs,
            state.selected_session_id.as_deref(),
            300,
            740.0,
            ThemeId::ObsidianPrism,
            state.messages_epoch,
        );
        assert_eq!(layout.items.len(), 2);
        assert!(layout.items[1].tool_group);

        // Async reload returns >= cached.len() entries with completely different frame types
        state.replace_messages(vec![
            user_msg("fresh-0"),
            user_msg("fresh-1"),
            user_msg("fresh-2"),
        ]);
        layout.sync(
            &state.messages,
            &durs,
            state.selected_session_id.as_deref(),
            300,
            740.0,
            ThemeId::ObsidianPrism,
            state.messages_epoch,
        );
        assert_eq!(layout.items.len(), 3);
        assert!(layout.items.iter().all(|i| !i.tool_group));
    }

    #[test]
    fn crash_path_3_same_frame_pop_push_and_stale_layout_never_panic() {
        let mut state = ChatPanelState::default();
        let durs = HashMap::new();
        state.selected_session_id = Some("sess-pop".to_string());
        state.replace_messages(vec![user_msg("u0"), tool_msg("t1", "read_file")]);

        let mut layout = MessageFlowLayout::default();
        layout.sync(
            &state.messages,
            &durs,
            state.selected_session_id.as_deref(),
            300,
            740.0,
            ThemeId::ObsidianPrism,
            state.messages_epoch,
        );
        let stale_item = layout.items[1];
        assert!(stale_item.tool_group);

        // Same-frame pop() + push() keeping len identical while changing frame type
        let ep0 = state.messages_epoch;
        let _ = state.pop_message();
        assert_eq!(state.messages_epoch, ep0 + 1);
        state.push_message(assistant_streaming_empty());
        assert_eq!(state.messages_epoch, ep0 + 2);
        assert_eq!(state.messages.len(), 2);

        // Even if someone held a stale layout item directly, resolve_tool_group_span never panics
        assert!(resolve_tool_group_span(&state.messages, &durs, stale_item).is_none());
        assert!(resolve_tool_group_span(
            &state.messages,
            &durs,
            VirtualFlowItem {
                start: 5,
                end: 7,
                tool_group: true
            }
        )
        .is_none());

        // Syncing with updated epoch cleanly rebuilds the layout with no stale tool_group item
        layout.sync(
            &state.messages,
            &durs,
            state.selected_session_id.as_deref(),
            300,
            740.0,
            ThemeId::ObsidianPrism,
            state.messages_epoch,
        );
        assert!(layout.items.iter().all(|i| !i.tool_group));
    }
}

#[cfg(test)]
mod desktop_crash_killer_workspace_tests {
    use super::super::*;
    use crate::api::ApiHub;
    use crate::models::{SessionFrame, SessionMeta};

    #[test]
    fn build_entries_from_frames_handles_cjk_timestamps_without_panic() {
        let frames = vec![
            SessionFrame {
                frame_type: "user".into(),
                t: serde_json::json!("2026年12月25日T10:30:45Z"),
                text: Some("你好世界".into()),
                ..Default::default()
            },
            SessionFrame {
                frame_type: "assistant".into(),
                t: serde_json::json!("中文时间戳测试测试测试"),
                text: Some("回复".into()),
                ..Default::default()
            },
            SessionFrame {
                frame_type: "user".into(),
                t: serde_json::json!("2026-12-25T10:30:45Z"),
                text: Some("ascii".into()),
                ..Default::default()
            },
        ];
        let (entries, _traces) = build_entries_from_frames(&frames);
        assert_eq!(entries.len(), 3);
        match &entries[2] {
            ChatEntry::User { time, .. } => assert_eq!(time.as_deref(), Some("10:30")),
            other => panic!("expected User, got {other:?}"),
        }
    }

    #[test]
    fn render_single_message_out_of_range_and_empty_session_no_panic() {
        let api = ApiHub::new("http://127.0.0.1:7310".to_string(), None).unwrap();
        let mut state = ChatPanelState::default();
        let ctx = egui::Context::default();
        crate::theme::apply_theme_for(&ctx, ThemeId::ObsidianPrism);
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::pos2(0.0, 0.0),
                egui::vec2(1024.0, 720.0),
            )),
            ..Default::default()
        };

        let _ = ctx.run(raw.clone(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let res = render_single_message(ui, &api, &mut state, 99, 600.0, 640.0, false, 0.5);
                assert_eq!(res, (None, None, None));
            });
        });

        // Empty-session left rail with short ASCII+CJK session IDs (regression for wb-/claude- byte slice panic)
        let mut rail_state = LeftRailUiState::default();
        let sessions = vec![
            SessionMeta { id: "ab你".into(), title: Some("测试会话1".into()), ..Default::default() },
            SessionMeta { id: "wb你".into(), title: Some("测试会话2".into()), ..Default::default() },
            SessionMeta { id: "claude你".into(), title: Some("测试会话3".into()), ..Default::default() },
        ];
        let streaming = HashSet::new();
        let mut filter = String::new();
        let mut sort = SessionSortMode::ByTime;
        let project_index = WorkspaceProjectIndex::default();
        let out = ctx.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = render_left_rail(
                    ui,
                    &api,
                    &sessions,
                    &[],
                    false,
                    Some("missing-id"),
                    None,
                    &streaming,
                    &mut filter,
                    &mut sort,
                    false,
                    None,
                    false,
                    &project_index,
                    None,
                    &mut rail_state,
                    0.5,
                );
            });
        });
        assert!(!out.shapes.is_empty());
    }

    #[test]
    fn markdown_cached_parse_hit_and_cjk_no_expect_panic() {
        let md = "# 标题\n\n**加粗** `代码` *斜体* [链接](https://example.com)\n\n```rust\nlet x = \"中文\";\n```";
        let first = markdown::parse_markdown_blocks_cached(md);
        let second = markdown::parse_markdown_blocks_cached(md);
        assert_eq!(first.len(), second.len());
        assert!(Arc::ptr_eq(&first, &second));
    }

    #[test]
    fn left_rail_honest_async_states_and_large_list_cap() {
        use crate::workspace::left_rail::{
            capped_session_render_limit, compute_left_rail_async_state, LeftRailAsyncState,
            MAX_EXPANDED_VISIBLE_ROWS,
        };
        assert_eq!(
            compute_left_rail_async_state(true, None, 0),
            LeftRailAsyncState::Loading
        );
        assert_eq!(
            compute_left_rail_async_state(false, Some("timeout"), 0),
            LeftRailAsyncState::Disconnected
        );
        assert_eq!(
            compute_left_rail_async_state(false, Some("timeout"), 3200),
            LeftRailAsyncState::CachedSnapshot
        );
        assert_eq!(
            compute_left_rail_async_state(false, None, 0),
            LeftRailAsyncState::Empty
        );
        assert_eq!(
            compute_left_rail_async_state(false, None, 3200),
            LeftRailAsyncState::Ready
        );
        // 3,500 sessions protection: never render all 3,500 widgets in a single frame
        assert_eq!(capped_session_render_limit(3500, false, false, 5), 5);
        assert_eq!(
            capped_session_render_limit(3500, true, false, 5),
            MAX_EXPANDED_VISIBLE_ROWS
        );
        assert_eq!(
            capped_session_render_limit(3500, false, true, 5),
            MAX_EXPANDED_VISIBLE_ROWS
        );
        assert_eq!(capped_session_render_limit(42, true, false, 5), 42);
    }

    #[test]
    fn automated_capture_mode_detection_and_sessions_timeout_guard() {
        assert!(!crate::is_automated_capture_mode_value(None));
        assert!(!crate::is_automated_capture_mode_value(Some("")));
        assert!(!crate::is_automated_capture_mode_value(Some("   ")));
        assert!(crate::is_automated_capture_mode_value(Some("D:\\shots")));
        assert!(
            crate::api::ApiHub::SESSIONS_LIST_TIMEOUT >= std::time::Duration::from_secs(15),
            "sessions timeout must tolerate 3,000+ session payloads"
        );
        assert!(
            crate::api::ApiHub::ARCHIVED_SESSIONS_TIMEOUT >= std::time::Duration::from_secs(15),
            "archived sessions timeout must tolerate large libraries"
        );
    }

    #[test]
    fn right_inspector_empty_and_out_of_range_media_selection_no_panic() {
        let api = ApiHub::new("http://127.0.0.1:7310".to_string(), None).unwrap();
        let chat = ChatPanelState::default();
        let mut inspector = RightInspectorState::default();
        inspector.media_selected_idx = 999;
        inspector.media_ab_other_idx = 999;
        inspector.media_ab_compare = true;
        inspector.active_tab = InspectorTab::Media;
        let ctx = egui::Context::default();
        crate::theme::apply_theme_for(&ctx, ThemeId::ObsidianPrism);
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::pos2(0.0, 0.0),
                egui::vec2(420.0, 720.0),
            )),
            ..Default::default()
        };
        let out = ctx.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = render_right_inspector(
                    ui,
                    &api,
                    &mut inspector,
                    &chat,
                    None,
                    None,
                    &[],
                    None,
                    None,
                    None,
                    None,
                    &[],
                    None,
                    0.5,
                );
            });
        });
        assert!(!out.shapes.is_empty());
    }

    #[test]
    fn v462_chat_image_pool_concurrent_decode_and_stale_generation_skip() {
        use base64::Engine as _;
        let pool = shared_chat_image_decode_pool();
        assert!(
            (2..=MAX_INFLIGHT_IMG_DECODES).contains(&pool.workers),
            "chat image pool must be bounded in 2..={MAX_INFLIGHT_IMG_DECODES}, got {}",
            pool.workers
        );

        let mut png_bytes = Vec::new();
        let img = image::RgbaImage::from_fn(4, 4, |x, y| {
            image::Rgba([(x * 50) as u8, (y * 50) as u8, 220, 255])
        });
        image::ImageEncoder::write_image(
            image::codecs::png::PngEncoder::new(&mut png_bytes),
            img.as_raw(),
            4,
            4,
            image::ExtendedColorType::Rgba8,
        )
        .unwrap();
        let b64 = base64::engine::general_purpose::STANDARD.encode(&png_bytes);

        let (tx, rx) = mpsc::channel();
        let inflight = Arc::new(AtomicUsize::new(0));
        let cur_gen = Arc::new(AtomicU64::new(5));
        let ctx = egui::Context::default();
        let mut decoding = HashSet::new();
        let failed = HashSet::new();

        // 1. Stale job (generation=4 < current=5) must be skipped before decoding and drop inflight guard
        request_chat_image_decode_if_room_fields(
            &ctx,
            101,
            &b64,
            &failed,
            &mut decoding,
            &inflight,
            &tx,
            4,
            &cur_gen,
        );
        // 2. Fresh job (generation=5 == current=5) must decode and deliver ColorImage
        request_chat_image_decode_if_room_fields(
            &ctx,
            202,
            &b64,
            &failed,
            &mut decoding,
            &inflight,
            &tx,
            5,
            &cur_gen,
        );

        let res = rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("fresh job should decode via bounded pool");
        assert_eq!(res.hash, 202);
        assert_eq!(res.generation, 5);
        assert_eq!(res.size, [4, 4]);
        assert!(res.color_image.is_some());
        assert!(
            rx.recv_timeout(std::time::Duration::from_millis(120)).is_err(),
            "stale job must not emit a decoded result"
        );
        assert_eq!(inflight.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn welcome_status_subtitle_avoids_single_char_orphan() {
        use super::super::welcome::welcome_status_subtitle;
        use crate::models::HealthResponse;
        use crate::theme::type_scale;

        let cases = [
            None,
            Some(HealthResponse {
                ok: true,
                sessions: Some(0),
                ..Default::default()
            }),
            Some(HealthResponse {
                ok: true,
                sessions: Some(12),
                ..Default::default()
            }),
            Some(HealthResponse {
                ok: true,
                sessions: Some(2300),
                ..Default::default()
            }),
            Some(HealthResponse {
                ok: true,
                sessions: Some(9999),
                ..Default::default()
            }),
        ];

        // 最小 wallpaper hero_w=340.0，扣除 Margin::symmetric(8, 6) 后可用 324.0px；
        // 按严格保守字宽（CJK/全角 1.0em，ASCII 0.60em，12.5px）校验单行容纳，避免掉单字孤行。
        let avail_px = 340.0_f32 - 16.0_f32;
        for health in &cases {
            let text = welcome_status_subtitle(health.as_ref());
            assert!(
                !text.contains("随时唤起全局指令板"),
                "legacy orphan-prone phrase should be tightened: {text}"
            );
            let est_px: f32 = text
                .chars()
                .map(|c| if c.is_ascii() { 0.60 } else { 1.0 })
                .sum::<f32>()
                * type_scale::CAPTION;
            assert!(
                est_px <= avail_px,
                "welcome subtitle too wide for {avail_px}px ({est_px:.1}px): {text}"
            );
        }
    }
}

#[cfg(test)]
mod composer_beta_state_machine_tests {
    use super::super::composer::ComposerUiState;
    use crate::models::{ConfigField, ConfigGroup, ConfigViewResponse, KernelHealth};
    use serde_json::json;
    use std::time::{Duration, Instant};

    #[test]
    fn intent_prediction_debounce_dedup_tab_accept_esc_cancel_and_stale_drop() {
        let mut st = ComposerUiState::default();
        assert!(st.intent_predict_enabled, "intent predict enabled by default");
        assert_eq!(st.intent_predict_idle_delay_ms, 650);

        let t0 = Instant::now();

        // 1. 首次进入空闲：启动防抖计时，返回剩余等待毫秒，不立即发请求
        let (req, wait) = st.tick_intent_prediction(t0, true, "sess-a", 4);
        assert!(req.is_none());
        assert_eq!(wait, Some(650));

        // 2. 未满 650ms：继续等待，不发请求
        let (req, wait) = st.tick_intent_prediction(t0 + Duration::from_millis(300), true, "sess-a", 4);
        assert!(req.is_none());
        assert!(wait.is_some_and(|w| w >= 300));

        // 3. 满 650ms：触发一次预测请求
        let (req1, wait) = st.tick_intent_prediction(t0 + Duration::from_millis(660), true, "sess-a", 4);
        let req1 = req1.expect("must fire intent predict after idleDelayMs");
        assert!(wait.is_none());

        // 4. 相同 (session_id, frame_count) 去重：不再重复发起请求
        let (dup, _) = st.tick_intent_prediction(t0 + Duration::from_millis(1500), true, "sess-a", 4);
        assert!(dup.is_none(), "same (session_id, frame_count) must deduplicate");

        // 5. 过期 req_id 回包必须被丢弃
        assert!(!st.apply_predict_response(req1.wrapping_sub(1), Some("stale".into()), true, true));
        assert!(st.predict_suggestion.is_none());

        // 6. 有效 req_id 回包展示建议，按 Tab 采纳并请求光标移至末尾
        assert!(st.apply_predict_response(req1, Some("帮我检查刚刚修改的单测".into()), true, true));
        assert_eq!(st.predict_suggestion.as_deref(), Some("帮我检查刚刚修改的单测"));

        let mut input = String::new();
        assert!(st.accept_predict_suggestion(&mut input));
        assert_eq!(input, "帮我检查刚刚修改的单测");
        assert!(st.predict_cursor_to_end);
        assert!(st.predict_suggestion.is_none());

        // 7. 帧数变化后触发新一轮预测，Esc 取消立即清空并丢弃在途响应
        let t1 = t0 + Duration::from_secs(3);
        let _ = st.tick_intent_prediction(t1, true, "sess-a", 6);
        let (req2, _) = st.tick_intent_prediction(t1 + Duration::from_millis(700), true, "sess-a", 6);
        let req2 = req2.expect("new frame_count should trigger next prediction");
        st.cancel_intent_prediction();
        assert!(
            !st.apply_predict_response(req2, Some("迟到的建议".into()), true, true),
            "in-flight response after Esc cancel must be dropped"
        );
        assert!(st.predict_suggestion.is_none());
    }

    #[test]
    fn prompt_enhance_trigger_replace_stale_drop_and_revert() {
        let mut st = ComposerUiState::default();
        assert!(st.begin_prompt_enhance("优化一下首页").is_none(), "disabled by default");

        st.prompt_enhance_enabled = true;
        assert!(st.begin_prompt_enhance("   ").is_none(), "empty text must not trigger");

        let req1 = st.begin_prompt_enhance("优化一下首页").expect("must start enhance");
        assert!(st.enhance_busy);
        assert!(st.begin_prompt_enhance("重复点击").is_none(), "busy must block re-entry");

        let mut input = "优化一下首页".to_string();
        assert!(
            !st.apply_enhance_response(req1 + 99, input.clone(), "错乱回包".into(), &mut input),
            "mismatched req_id must be ignored"
        );
        assert_eq!(input, "优化一下首页");
        assert!(st.enhance_busy);

        assert!(st.apply_enhance_response(
            req1,
            "优化一下首页".to_string(),
            "请结合当前项目结构重构首页视觉层级、响应式断点与加载性能，并给出改动清单。".to_string(),
            &mut input,
        ));
        assert!(!st.enhance_busy);
        assert!(input.contains("重构首页视觉层级"));
        assert_eq!(st.pre_enhance_draft.as_deref(), Some("优化一下首页"));
        assert!(st.predict_cursor_to_end);

        // 撤回原稿恢复初始文本并清空备份
        assert!(st.revert_enhanced_draft(&mut input));
        assert_eq!(input, "优化一下首页");
        assert!(st.pre_enhance_draft.is_none());
        assert!(!st.revert_enhanced_draft(&mut input));
    }

    #[test]
    fn wanwo_local_is_explicit_and_edits_or_switches_always_win() {
        let mut st = ComposerUiState::default();
        let mut input = "核查界面".to_owned();
        let req = st.begin_local_advice(&input).unwrap();
        input.push_str("和记忆");
        assert!(!st.apply_enhance_response(req,"核查界面".into(),"延迟的结果".into(),&mut input));
        assert_eq!(input,"核查界面和记忆");
        let req=st.begin_local_advice(&input).unwrap();
        st.on_session_or_stream_change();
        assert!(!st.apply_enhance_response(req,input.clone(),"旧会话".into(),&mut input));
        let req=st.begin_local_advice(&input).unwrap();
        assert!(st.apply_enhance_response(req,input.clone(),"建议".into(),&mut input));
        input.push_str("已修改");
        assert!(!st.revert_enhanced_draft(&mut input));
        assert_eq!(input,"建议已修改");
    }

    #[test]
    fn beta_config_sync_and_kernel_last_ping_ms_parse() {
        let mut st = ComposerUiState::default();
        let view = ConfigViewResponse {
            ok: true,
            groups: vec![ConfigGroup {
                id: "composer".into(),
                name: "Composer".into(),
                fields: vec![
                    ConfigField {
                        key: "composer.intentPredict.enabled".into(),
                        value: json!(true),
                        ..Default::default()
                    },
                    ConfigField {
                        key: "composer.intentPredict.provider".into(),
                        value: json!("deepseek"),
                        ..Default::default()
                    },
                    ConfigField {
                        key: "composer.intentPredict.model".into(),
                        value: json!("deepseek-chat"),
                        ..Default::default()
                    },
                    ConfigField {
                        key: "composer.intentPredict.idleDelayMs".into(),
                        value: json!(450),
                        ..Default::default()
                    },
                    ConfigField {
                        key: "composer.promptEnhance.enabled".into(),
                        value: json!(true),
                        ..Default::default()
                    },
                    ConfigField {
                        key: "composer.promptEnhance.provider".into(),
                        value: json!("openai"),
                        ..Default::default()
                    },
                    ConfigField {
                        key: "composer.promptEnhance.model".into(),
                        value: json!("gpt-4.1-mini"),
                        ..Default::default()
                    },
                ],
                ..Default::default()
            }],
            ..Default::default()
        };
        st.sync_beta_config_from_view(&view);
        assert!(st.intent_predict_enabled);
        assert_eq!(st.intent_predict_provider, "deepseek");
        assert_eq!(st.intent_predict_model, "deepseek-chat");
        assert_eq!(st.intent_predict_idle_delay_ms, 450);
        assert!(st.prompt_enhance_enabled);
        assert_eq!(st.prompt_enhance_provider, "openai");
        assert_eq!(st.prompt_enhance_model, "gpt-4.1-mini");

        let kh: KernelHealth = serde_json::from_value(json!({
            "available": true,
            "ready": true,
            "lastPingMs": 12.75
        }))
        .expect("KernelHealth must parse lastPingMs");
        assert_eq!(kh.last_ping_ms, Some(12.75));
    }
}

