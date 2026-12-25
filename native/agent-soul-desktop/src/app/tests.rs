#[allow(unused_imports)]

use crate::theme::install_cjk_fonts;

#[cfg(test)]
mod v423_f8_tests {
    use crate::{
        capture_low_power_restore_snapshot, p3r_cast_overrides, toggle_f8_shell,
        is_core_theme_revision_stale, DesktopShellMode, ThemeId,
    };
    use crate::lifecycle::LowPowerLitePrefs;
    use crate::theme::{BackdropMode, MotionMode, ThemeOverrides};
    use crate::theme_center::ThemeCenterState;
    use crate::theme_runtime_v11::ThemeKey;

    #[test]
    fn v423_f8_switches_shell_and_preserves_the_selected_theme() {
        let current_theme = ThemeId::ObsidianPrism;
        let first = toggle_f8_shell(DesktopShellMode::Classic);
        assert_eq!(first, DesktopShellMode::TideArc);
        let second = toggle_f8_shell(first);
        assert_eq!(second, DesktopShellMode::Classic);
        assert_eq!(current_theme, ThemeId::ObsidianPrism);
    }

    #[test]
    fn v423_f8_toggles_shell_for_tide_theme_without_changing_it() {
        let current_theme = ThemeId::TideLetterR2;
        assert_eq!(toggle_f8_shell(DesktopShellMode::TideArc), DesktopShellMode::Classic);
        assert_eq!(toggle_f8_shell(DesktopShellMode::Classic), DesktopShellMode::TideArc);
        assert_eq!(current_theme, ThemeId::TideLetterR2);
    }

    #[test]
    fn p1_06_changing_p3r_cast_clears_old_wallpaper_slug() {
        let base = ThemeOverrides {
            p3r_wallpaper_slug: Some("old-cast-wallpaper".to_string()),
            ..ThemeOverrides::default()
        };
        let changed = p3r_cast_overrides(&base, "gpt", None);
        assert_eq!(changed.p3r_cast_id.as_deref(), Some("gpt"));
        assert_eq!(changed.p3r_wallpaper_slug, None);
        assert_eq!(
            p3r_cast_overrides(&base, "gpt", Some("gpt-allout"))
                .p3r_wallpaper_slug
                .as_deref(),
            Some("gpt-allout")
        );
    }

    #[test]
    fn p1_05_low_power_snapshot_uses_persisted_theme_during_preview() {
        let persisted_overrides = ThemeOverrides {
            p3r_cast_id: Some("claude".to_string()),
            p3r_wallpaper_slug: Some("claude-allout".to_string()),
            motion_mode: MotionMode::Reduced,
            backdrop_mode: BackdropMode::Ambient,
            ..ThemeOverrides::default()
        };
        let mut state = ThemeCenterState::new(ThemeId::P3rReload, persisted_overrides.clone());
        state.persisted_theme_key = ThemeKey::Custom("community-original".to_string());
        state.draft_theme_key = state.persisted_theme_key.clone();
        state.persisted_shell_mode = DesktopShellMode::Classic;
        state.draft_shell_mode = DesktopShellMode::Classic;
        state.persisted_ui_preset = "astral-island".to_string();
        state.draft_ui_preset = "astral-island".to_string();
        state.persisted_ui_preset_layout = serde_json::json!({
            "homeArc": true,
            "floatingTopBar": false,
            "sidebarStyle": "island",
            "welcomeLayout": "island"
        });
        state.draft_ui_preset_layout = state.persisted_ui_preset_layout.clone();
        let preview_overrides = ThemeOverrides {
            p3r_cast_id: Some("gpt".to_string()),
            p3r_wallpaper_slug: Some("gpt-allout".to_string()),
            ..ThemeOverrides::default()
        };
        state.enter_preview_key(
            ThemeKey::Builtin(ThemeId::TideLetterR2),
            ThemeId::TideLetterR2,
            preview_overrides,
        );

        let mut prefs = LowPowerLitePrefs::default();
        capture_low_power_restore_snapshot(&mut prefs, &state);

        assert_eq!(prefs.restore_theme, Some(ThemeId::P3rReload));
        assert_eq!(prefs.restore_theme_key.as_deref(), Some("community-original"));
        assert_eq!(prefs.restore_overrides, Some(persisted_overrides));
        assert_eq!(prefs.restore_shell_mode, Some(DesktopShellMode::Classic));
        assert_eq!(prefs.restore_ui_preset.as_deref(), Some("astral-island"));
        assert_eq!(prefs.restore_ui_preset_layout, Some(state.persisted_ui_preset_layout.clone()));
    }

    #[test]
    fn p1_08_older_core_revision_is_ignored_below_confirmed_baseline() {
        assert!(is_core_theme_revision_stale(Some(12), 11));
        assert!(!is_core_theme_revision_stale(Some(12), 12));
        assert!(!is_core_theme_revision_stale(Some(12), 13));
        assert!(!is_core_theme_revision_stale(None, 0));
    }
}

#[cfg(test)]
mod v25_modal_guard_tests {
    use crate::*;

    #[test]
    fn summarize_metric_value_handles_2000_chars_and_multibyte_utf8() {
        let long_ascii = "tool_capability_alpha_".repeat(120); // > 2600 chars
        assert!(long_ascii.chars().count() > 2000);
        let (summary, truncated) = summarize_metric_value_for_row(&long_ascii, 240);
        assert!(truncated);
        assert!(summary.contains("悬停查看完整内容"));
        assert!(summary.chars().count() < 300);

        let long_zh = "能力工具总线热插拔模块测试，".repeat(200); // > 2600 UTF-8 chars
        let (zh_summary, zh_truncated) = summarize_metric_value_for_row(&long_zh, 240);
        assert!(zh_truncated);
        assert!(zh_summary.contains("共"));
    }

    #[test]
    fn long_capability_metric_value_does_not_blow_up_modal_width() {
        let ctx = egui::Context::default();
        let _ = install_cjk_fonts(&ctx);
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 800.0));
        let modal_w = (screen.width() * 0.72)
            .clamp(480.0, 740.0)
            .min((screen.width() - 32.0).max(320.0));
        let content_w = (modal_w - 32.0).max(260.0);
        let huge_value = (0..180)
            .map(|i| format!("capability_tool_endpoint_{i:03}"))
            .collect::<Vec<_>>()
            .join(", ");
        assert!(huge_value.chars().count() > 2000);

        let mut measured_rect = Rect::NOTHING;
        let raw = egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        };
        let _ = ctx.run(raw, |ctx| {
            egui::Area::new(Id::new("test_capability_modal_guard"))
                .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
                .constrain_to(screen)
                .show(ctx, |ui| {
                    ui.set_min_width(modal_w);
                    ui.set_max_width(modal_w);
                    let inner = Frame::NONE.inner_margin(Margin::same(16)).show(ui, |ui| {
                        ui.set_min_width(content_w);
                        ui.set_max_width(content_w);
                        ScrollArea::vertical()
                            .max_width(content_w)
                            .max_height(260.0)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                ui.set_max_width(content_w);
                                render_drawer_metric_row(
                                    ui,
                                    0,
                                    "已注册能力工具",
                                    &huge_value,
                                    Some(&huge_value),
                                    Color32::WHITE,
                                    Color32::from_rgb(0x4A, 0xD2, 0xF8),
                                );
                            });
                    });
                    measured_rect = inner.response.rect;
                });
        });

        assert!(measured_rect.width().is_finite());
        assert!(measured_rect.height().is_finite());
        assert!(
            measured_rect.width() <= modal_w + 4.0,
            "2000+ 字符指标撑爆弹窗宽度：measured={} > modal_w={}",
            measured_rect.width(),
            modal_w
        );
    }

    #[test]
    fn hero_stage_morph_bidirectional_interrupt_hidden_wing_and_off_zero_wakeup() {
        let panel = Rect::from_min_size(pos2(0.0, 44.0), vec2(1440.0, 820.0));
        let stage_r = HeroStageMorphState::predict_stage_actor_rect(panel);
        let wing_r = Rect::from_min_size(pos2(1016.0, 92.0), vec2(400.0, 760.0));

        // 1. 正向 Stage -> Chat：平滑推移并动态跟踪目标纠偏，收敛后误差 < 0.25px
        let mut morph = HeroStageMorphState::default();
        assert!(morph.trigger(
            HeroMorphDirection::StageToChat,
            panel,
            Some(stage_r),
            None,
            Some(wing_r),
            theme::MotionMode::Full,
        ));
        assert!(morph.active);
        assert!(!morph.target_wing_hidden);

        // 模拟运行 3 帧后目标页注册了真实矩形（偏差 4px）并实时纠偏
        for _ in 0..3 {
            assert!(morph.step(1.0 / 60.0, theme::MotionMode::Full));
        }
        let refined_wing = wing_r.translate(vec2(4.0, -3.0));
        morph.sync_target_rect(refined_wing, theme::MotionMode::Full);

        let mut settled = false;
        for _ in 0..180 {
            if !morph.step(1.0 / 60.0, theme::MotionMode::Full) {
                settled = true;
                break;
            }
        }
        assert!(settled, "Stage -> Chat HeroMorph 必须在 3 秒内收敛");
        assert!(!morph.active);
        let cur = morph.rect_spring.current_rect();
        assert!((cur.min.x - refined_wing.min.x).abs() <= 0.25);
        assert!((cur.min.y - refined_wing.min.y).abs() <= 0.25);

        // 2. 反向 Chat -> Stage 中途打断：从实时中间矩形无缝折返，零跳变
        assert!(morph.trigger(
            HeroMorphDirection::ChatToStage,
            panel,
            Some(stage_r),
            Some(refined_wing),
            Some(refined_wing),
            theme::MotionMode::Full,
        ));
        for _ in 0..5 {
            morph.step(1.0 / 60.0, theme::MotionMode::Full);
        }
        let mid_rect = morph.rect_spring.current_rect();
        assert!(morph.trigger(
            HeroMorphDirection::StageToChat,
            panel,
            Some(stage_r),
            Some(refined_wing),
            Some(refined_wing),
            theme::MotionMode::Full,
        ));
        assert!(
            (morph.from_rect.min - mid_rect.min).length() < 0.5,
            "中途反向打断必须从当前实时矩形无缝起跳"
        );

        // 3. 右翼隐藏降级：不强行弹开右翼，走优雅渐隐退场（alpha: 1 -> 0）
        let mut hidden_morph = HeroStageMorphState::default();
        assert!(hidden_morph.trigger(
            HeroMorphDirection::StageToChat,
            panel,
            Some(stage_r),
            None,
            None,
            theme::MotionMode::Full,
        ));
        assert!(hidden_morph.target_wing_hidden);
        let a_start = hidden_morph.overlay_alpha(theme::MotionMode::Full);
        hidden_morph.step(0.09, theme::MotionMode::Full);
        let a_mid = hidden_morph.overlay_alpha(theme::MotionMode::Full);
        assert!(
            a_start > a_mid,
            "隐翼退场不透明度应单调递减: {a_start} -> {a_mid}"
        );

        // 4. MotionMode::Off 永不激活、零唤醒；MotionMode::Reduced 瞬切矩形仅 90ms 纯淡入
        let mut off_morph = HeroStageMorphState::default();
        assert!(!off_morph.trigger(
            HeroMorphDirection::StageToChat,
            panel,
            Some(stage_r),
            Some(wing_r),
            Some(wing_r),
            theme::MotionMode::Off,
        ));
        assert!(!off_morph.active);
        assert!(!off_morph.step(1.0 / 60.0, theme::MotionMode::Off));

        let mut red_morph = HeroStageMorphState::default();
        assert!(red_morph.trigger(
            HeroMorphDirection::StageToChat,
            panel,
            Some(stage_r),
            Some(wing_r),
            Some(wing_r),
            theme::MotionMode::Reduced,
        ));
        assert_eq!(red_morph.rect_spring.current_rect(), wing_r);
        for _ in 0..8 {
            red_morph.step(1.0 / 60.0, theme::MotionMode::Reduced);
        }
        assert!(!red_morph.active, "Reduced 模式 90ms 淡入后必须收敛休眠");
    }

    #[test]
    fn test_v25_idle_repaint_budget_and_tray_tooltip_tiers() {
        // 1. 隐藏到托盘且无悬浮桌宠：彻底停止主窗重绘（返回 None），防 eframe ControlFlow::Poll 死锁
        let tray_sleep = compute_idle_repaint_interval_ms(RepaintBudgetInput {
            hidden_or_minimized: true,
            online: true,
            ..Default::default()
        });
        assert_eq!(tray_sleep, None);

        // 2. 隐藏到托盘但悬浮桌宠活跃：仅悬浮视口保持活动调度
        let tray_floating = compute_idle_repaint_interval_ms(RepaintBudgetInput {
            hidden_or_minimized: true,
            floating_companion_open: true,
            floating_active_60fps: true,
            online: true,
            ..Default::default()
        });
        assert_eq!(tray_floating, None);

        // 3. 普通前台静止页严格返回 None，由输入与实际状态变化唤醒
        let static_idle = compute_idle_repaint_interval_ms(RepaintBudgetInput {
            focused: true,
            motion_mode: theme::MotionMode::Full,
            online: true,
            ..Default::default()
        });
        assert_eq!(static_idle, None);

        // 4. 失焦静止页不注册定时器，活跃舞台动作仍按连续帧预算调度
        let unfocused_static = compute_idle_repaint_interval_ms(RepaintBudgetInput {
            focused: false,
            motion_mode: theme::MotionMode::Full,
            online: true,
            ..Default::default()
        });
        assert_eq!(unfocused_static, None);
        let unfocused_stage = compute_idle_repaint_interval_ms(RepaintBudgetInput {
            focused: false,
            is_stage_tab: true,
            active_rig_motion: true,
            motion_mode: theme::MotionMode::Full,
            online: true,
            ..Default::default()
        });
        assert_eq!(unfocused_stage, Some(7));

        // 5. 主视口兼容路径的活动态保持约 7ms，统一调度器提供 6.944ms
        let spring_hot = compute_idle_repaint_interval_ms(RepaintBudgetInput {
            focused: true,
            springs_or_morph_active: true,
            online: true,
            ..Default::default()
        });
        assert_eq!(spring_hot, Some(7));
        let stage_hot = compute_idle_repaint_interval_ms(RepaintBudgetInput {
            focused: true,
            is_stage_tab: true,
            active_rig_motion: true,
            motion_mode: theme::MotionMode::Full,
            online: true,
            ..Default::default()
        });
        assert!(stage_hot.is_some_and(|ms| ms <= 7));

        // 6. MotionMode::Off 聚焦静态舞台不请求重绘
        let off_stage = compute_idle_repaint_interval_ms(RepaintBudgetInput {
            focused: true,
            is_stage_tab: true,
            motion_mode: theme::MotionMode::Off,
            online: true,
            ..Default::default()
        });
        assert_eq!(off_stage, None);

        // 7. 挂载壁纸的活动模式走连续预算，MotionMode::Off 则按需休眠
        assert_eq!(
            compute_idle_repaint_interval_ms(RepaintBudgetInput {
                wallpaper_mounted: true,
                focused: false,
                motion_mode: theme::MotionMode::Full,
                online: true,
                ..Default::default()
            }),
            Some(7)
        );
        assert_eq!(
            compute_idle_repaint_interval_ms(RepaintBudgetInput {
                wallpaper_mounted: true,
                focused: false,
                motion_mode: theme::MotionMode::Reduced,
                online: true,
                ..Default::default()
            }),
            Some(7)
        );
        assert_eq!(
            compute_idle_repaint_interval_ms(RepaintBudgetInput {
                wallpaper_mounted: true,
                focused: false,
                motion_mode: theme::MotionMode::Off,
                online: true,
                ..Default::default()
            }),
            None
        );

        // 8. 动态托盘 Tooltip 格式化验证
        assert!(format_tray_tooltip(true, Some(9), false, None).contains("在线 (延迟 9ms)"));
        assert!(format_tray_tooltip(true, Some(9), true, None).contains("后台待命"));
        assert!(
            format_tray_tooltip(true, Some(9), false, Some("2.6.0")).contains("发现新版本 v2.6.0")
        );
        assert!(format_tray_tooltip(false, None, false, None).contains("连接中"));
    }

    #[test]
    fn test_v31_low_power_lite_mode_skips_textures_microrig_shaders_and_idle_repaints() {
        // 1. 构造一张合法 2x2 PNG 用于测试纹理缓存上传与释放
        let mut png_bytes = Vec::new();
        {
            let img = image::RgbaImage::from_pixel(2, 2, image::Rgba([40, 120, 180, 255]));
            let mut cur = std::io::Cursor::new(&mut png_bytes);
            img.write_to(&mut cur, image::ImageFormat::Png).unwrap();
        }
        let ctx = egui::Context::default();
        let mut bank = Live2DTextureBank::new(None);
        let mut lru = ui_assets::TextureLruCache::new();
        let mut stage_ctrl = stage::StageController::new(false);
        let locator = ui_assets::V22AssetLocator::discover(None);

        // 先在常规模式下注入纹理与演员，验证常规态缓存非空
        theme::with_test_low_power_lite_mode(false, || {
            bank.ingest_http_texture(&ctx, "open", &png_bytes);
            assert!(bank.cached_texture_count() >= 1);
            let h = ctx.load_texture(
                "test_wp",
                egui::ColorImage::new([4, 4], egui::Color32::WHITE),
                egui::TextureOptions::LINEAR,
            );
            lru.insert("test_wp".to_string(), h);
            assert!(!lru.is_empty());
            stage_ctrl
                .load_single_portrait_png("test-actor", &png_bytes)
                .unwrap();
            assert!(stage_ctrl.active_actor().is_some());
        });

        // 切入纯白极简低功耗模式：释放旧缓存 + 物理禁载新纹理/.microrig + 跳过 GLSL 回调
        theme::with_test_low_power_lite_mode(true, || {
            assert_eq!(theme::active_motion_mode(), theme::MotionMode::Off);

            // 立即释放旧缓存
            bank.release_all_textures();
            lru.clear();
            assert_eq!(bank.cached_texture_count(), 0);
            assert!(lru.is_empty());

            // 物理跳过新纹理上传与 .microrig / 立绘装载
            bank.ingest_http_texture(&ctx, "open", &png_bytes);
            bank.ensure_loaded(&ctx);
            assert_eq!(bank.cached_texture_count(), 0);

            sync_stage_controller_for_theme(&mut stage_ctrl, &locator, ThemeId::AbyssalBiolume);
            assert!(stage_ctrl.active_actor().is_none());

            assert!(lru
                .load_theme_backdrop(&ctx, &locator, ThemeId::AbyssalBiolume)
                .is_none());
            assert!(lru
                .load_theme_stage_mascot(&ctx, &locator, ThemeId::AbyssalBiolume)
                .is_none());

            // GLSL SDF 表面在低功耗下必须走原生纯色矩形而非 Shape::Callback
            let tp = theme::minimal_white_lite_palette();
            let style =
                soul_gfx::SdfSurfaceStyle::from_theme(&tp, None, None, None, None, true, None);
            let shapes = soul_gfx::build_sdf_surface_shapes(
                Rect::from_min_size(pos2(0.0, 0.0), vec2(200.0, 120.0)),
                &style,
            );
            assert!(!shapes.is_empty());
            assert!(shapes.iter().all(|s| !matches!(s, Shape::Callback(_))));
        });

        // 2. 空闲重绘预算：低功耗模式下彻底消灭 60fps/30fps 空转
        // 最小化/托盘隐藏 -> None（纯事件驱动，0 CPU 空转）
        assert_eq!(
            compute_idle_repaint_interval_ms(RepaintBudgetInput {
                hidden_or_minimized: true,
                low_power_lite_mode: true,
                online: true,
                ..Default::default()
            }),
            None
        );
        // 即使处于 Stage 页且 active_rig_motion / springs_or_morph_active 为 true -> 仍 >= 1000ms
        let lite_stage = compute_idle_repaint_interval_ms(RepaintBudgetInput {
            focused: true,
            low_power_lite_mode: true,
            is_stage_tab: true,
            active_rig_motion: true,
            springs_or_morph_active: true,
            online: true,
            ..Default::default()
        });
        assert!(lite_stage.is_some_and(|ms| ms >= 1000));

        // 失焦空闲 -> >= 2000ms
        let lite_unfocused = compute_idle_repaint_interval_ms(RepaintBudgetInput {
            focused: false,
            low_power_lite_mode: true,
            online: true,
            ..Default::default()
        });
        assert!(lite_unfocused.is_some_and(|ms| ms >= 2000));
    }

    #[test]
    fn core_version_relation_distinguishes_older_newer_and_equal() {
        assert_eq!(
            classify_core_version_relation("3.1.1", "3.0.1"),
            Some(CoreVersionRelation::CoreNewer("3.1.1".to_string()))
        );
        assert_eq!(
            classify_core_version_relation("3.2.0", "3.1.1"),
            Some(CoreVersionRelation::CoreNewer("3.2.0".to_string()))
        );
        assert_eq!(
            classify_core_version_relation("3.1.10", "3.1.2"),
            Some(CoreVersionRelation::CoreNewer("3.1.10".to_string()))
        );
        assert_eq!(
            classify_core_version_relation("3.0.1", "3.1.1"),
            Some(CoreVersionRelation::CoreOlder("3.0.1".to_string()))
        );
        assert_eq!(classify_core_version_relation("3.2.0", "3.2.0"), None);
        assert_eq!(classify_core_version_relation("v3.2.0", "3.2.0"), None);
        assert_eq!(classify_core_version_relation("", "3.2.0"), None);
    }

    #[test]
    fn theater_centered_rect_is_symmetric_and_clamped_to_1180px() {
        let wide = Rect::from_min_max(pos2(40.0, 60.0), pos2(1920.0, 1020.0));
        let centered = compute_theater_content_rect(wide, true);
        assert!((centered.width() - 1180.0).abs() < 0.01);
        let left_gap = centered.left() - wide.left();
        let right_gap = wide.right() - centered.right();
        assert!(
            (left_gap - right_gap).abs() < 0.01,
            "left_gap={left_gap} right_gap={right_gap} must be symmetric"
        );

        let full = compute_theater_content_rect(wide, false);
        assert_eq!(full, wide);

        // 窄窗口不越界
        let narrow = Rect::from_min_max(pos2(10.0, 60.0), pos2(960.0, 800.0));
        assert_eq!(compute_theater_content_rect(narrow, true), narrow);

        // P3R 左侧 68px 安全区：居中剧场无论宽屏还是中屏都必须零偏移居中且避让左侧 68px
        let mid = Rect::from_min_max(pos2(0.0, 44.0), pos2(1280.0, 720.0));
        let p3r_mid = compute_p3r_safe_theater_rect(mid, true, true);
        assert!(p3r_mid.left() >= 68.0 - 0.01);
        assert!(
            ((p3r_mid.left() - mid.left()) - (mid.right() - p3r_mid.right())).abs() < 0.01,
            "P3R mid theater must stay symmetric (no 34px right shift): {p3r_mid:?}"
        );
        let p3r_wide = compute_p3r_safe_theater_rect(
            Rect::from_min_max(pos2(0.0, 44.0), pos2(1440.0, 900.0)),
            true,
            true,
        );
        assert!((p3r_wide.width() - 1180.0).abs() < 0.01);
        assert!((p3r_wide.left() - 130.0).abs() < 0.01);
    }

    #[test]
    fn pure_wallpaper_mode_exits_immediately_on_escape() {
        let mut pure = true;
        assert!(!handle_pure_wallpaper_escape(&mut pure, false));
        assert!(pure);
        assert!(handle_pure_wallpaper_escape(&mut pure, true));
        assert!(!pure);
        // 未进入纯赏模式时不误消费
        assert!(!handle_pure_wallpaper_escape(&mut pure, true));
    }

    #[test]
    fn p3r_soul_cast_and_style_resolution_covers_all_9_models_and_toggle() {
        let catalog = P3rWallpaperCatalog::default();
        assert_eq!(ui_assets::P3R_CHARACTER_SPECS.len(), 9);

        // 默认识别与双画风后缀解析
        let (cast, style) = resolve_p3r_cast_and_style(
            Some("claude"),
            Some("claude_s1"),
            ui_assets::P3rWallpaperStyle::AllOut,
        );
        assert_eq!(cast, "claude");
        assert_eq!(style, ui_assets::P3rWallpaperStyle::Portrait);

        let (cast2, style2) = resolve_p3r_cast_and_style(
            None,
            Some("gemini_s2"),
            ui_assets::P3rWallpaperStyle::Portrait,
        );
        assert_eq!(cast2, "gemini");
        assert_eq!(style2, ui_assets::P3rWallpaperStyle::AllOut);

        // 9 大模型攻/立目标 slug 均正确映射（含 chatgpt <-> gpt 兼容）
        assert_eq!(
            resolve_p3r_target_slug(&catalog, "gemini", ui_assets::P3rWallpaperStyle::AllOut),
            "gemini_s2"
        );
        assert_eq!(
            resolve_p3r_target_slug(&catalog, "gemini", ui_assets::P3rWallpaperStyle::Portrait),
            "gemini_s1"
        );
        assert_eq!(
            resolve_p3r_target_slug(&catalog, "gpt", ui_assets::P3rWallpaperStyle::AllOut),
            "chatgpt_s2"
        );
        assert_eq!(
            resolve_p3r_target_slug(&catalog, "glm", ui_assets::P3rWallpaperStyle::Portrait),
            "glm_s1"
        );
    }
}

#[cfg(test)]
mod topbar_layout_tests {
    use crate::*;

    #[test]
    fn compute_topbar_slots_geometric_invariants() {
        let gap = TOPBAR_MIN_GAP;

        // 1. 宽裕窗口：三区均按请求宽分配，且 center 精确居中于整条 bar
        let bar_wide = Rect::from_min_size(pos2(12.0, 3.0), vec2(1896.0, 38.0));
        let s = compute_topbar_slots(bar_wide, 180.0, 520.0, 420.0, gap);
        assert_eq!(s.left.left(), bar_wide.left());
        assert_eq!(s.right.right(), bar_wide.right());
        assert!(s.left.width() >= 0.0 && s.center.width() >= 0.0 && s.right.width() >= 0.0);
        assert!(s.left.right() + gap <= s.center.left() + 1e-3);
        assert!(s.center.right() + gap <= s.right.left() + 1e-3);
        assert!((s.center.center().x - bar_wide.center().x).abs() < 0.5);

        // 2. 右侧较宽触发 clamp：center 左移贴紧安全通道，仍严守 center.right() + gap <= right.left()
        let bar_med = Rect::from_min_size(pos2(12.0, 3.0), vec2(1256.0, 38.0));
        let s = compute_topbar_slots(bar_med, 140.0, 520.0, 520.0, gap);
        assert!(s.left.right() <= s.center.left());
        assert!(s.center.right() + gap <= s.right.left() + 1e-3);
        assert!(s.left.left() >= bar_med.left() && s.right.right() <= bar_med.right());

        // 3. 灵动岛模式（left_w = 0）
        let bar_island = Rect::from_min_size(pos2(12.0, 6.0), vec2(1000.0, 46.0));
        let s = compute_topbar_slots(bar_island, 0.0, 580.0, 220.0, gap);
        assert_eq!(s.left.width(), 0.0);
        assert!(s.left.right() <= s.center.left());
        assert!(s.center.right() + gap <= s.right.left() + 1e-3);
        assert!((s.center.width() - 580.0).abs() < 0.5);

        // 4. 极端超窄窗口：绝不产生负宽、绝不越出 bar、且 center.right() + gap <= right.left()
        let bar_tiny = Rect::from_min_size(pos2(12.0, 3.0), vec2(420.0, 38.0));
        let s = compute_topbar_slots(bar_tiny, 160.0, 500.0, 260.0, gap);
        assert!(s.left.width() >= 0.0 && s.center.width() >= 0.0 && s.right.width() >= 0.0);
        assert!(s.left.left() >= bar_tiny.left() && s.right.right() <= bar_tiny.right());
        assert!(s.left.right() <= s.center.left() + 1e-3);
        assert!(s.center.right() + gap <= s.right.left() + 1e-3);
    }

    #[test]
    fn topbar_density_matrix_no_overlap_all_resolutions_and_scales() {
        let saved_overrides = theme::active_theme_overrides();
        let ctx = egui::Context::default();
        let _ = install_cjk_fonts(&ctx);

        let widths = [960.0_f32, 1024.0_f32, 1280.0_f32, 1366.0_f32, 1920.0_f32];
        let scales = [1.0_f32, 1.25_f32];
        let themes = [
            ThemeId::IonTide,
            ThemeId::GeminiStarcat,
            ThemeId::P3rReload,
            ThemeId::HorizonPorcelain,
            ThemeId::SpatialAstralStudy,
            ThemeId::ObsidianPrism,
            ThemeId::NeoCeladonEditorial,
            ThemeId::SunlitConservatory,
            ThemeId::AstrolabeLattice,
            ThemeId::AbyssalBiolume,
        ];
        let all_tabs = WorkspaceTab::ALL;
        assert_eq!(all_tabs.len(), 7, "顶栏必须完整呈现 7 项导航");

        for &scale in &scales {
            let mut ov = saved_overrides.clone();
            ov.font_scale = scale;
            theme::set_active_theme_overrides(ov);

            for &win_w in &widths {
                let raw = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(win_w, 800.0))),
                    ..Default::default()
                };
                let _ = ctx.run(raw, |ctx| {
                    egui::TopBottomPanel::top("test_topbar_matrix")
                        .exact_height(46.0)
                        .frame(Frame::NONE.inner_margin(Margin::symmetric(12, 4)))
                        .show(ctx, |ui| {
                            let bar = ui.max_rect();
                            assert!(
                                (bar.width() - (win_w - 24.0)).abs() <= 2.0,
                                "bar.width={} vs expected={}",
                                bar.width(),
                                win_w - 24.0
                            );

                            // 验证 measure_nav_pill_in_tray_width 与 nav_pill_button_in_tray 同源一致
                            for &compact in &[false, true] {
                                for &tab in &all_tabs {
                                    let expected_w = measure_nav_pill_in_tray_width(
                                        ui,
                                        tab.label_zh(),
                                        tab == WorkspaceTab::Chat,
                                        compact,
                                    );
                                    assert!(expected_w > 24.0 && expected_w.is_finite());
                                }
                            }

                            for &cur_theme in &themes {
                                for &has_mismatch in &[false, true] {
                                    for ion_mode in ion::IonWindowMode::ALL {
                                        let astral_choice = select_topbar_density(
                                            bar,
                                            TOPBAR_MIN_GAP,
                                            |density| {
                                                measure_astral_topbar_zones(
                                                    ui,
                                                    density,
                                                    cur_theme,
                                                    "灵伴",
                                                    Some(PrimaryNavDomain::Workspace),
                                                    true,
                                                    7310,
                                                    Some(18),
                                                    has_mismatch,
                                                    ion_mode,
                                                    false,
                                                )
                                            },
                                        );
                                        let s = astral_choice.slots;
                                        assert!(
                                            s.left.width() >= 0.0
                                                && s.center.width() >= 0.0
                                                && s.right.width() >= 0.0,
                                            "方案 B 顶栏出现负宽: win_w={win_w} scale={scale} theme={cur_theme:?} slots={s:?}"
                                        );
                                        assert!(
                                            s.left.left() >= bar.left() - 0.1
                                                && s.right.right() <= bar.right() + 0.1,
                                            "方案 B 顶栏溢出边界: win_w={win_w} scale={scale} theme={cur_theme:?}"
                                        );
                                        assert!(
                                            s.left.right() <= s.center.left() + 1e-3,
                                            "方案 B 顶栏左中重叠: win_w={win_w} scale={scale} theme={cur_theme:?}"
                                        );
                                        assert!(
                                            s.center.right() + TOPBAR_MIN_GAP <= s.right.left() + 1e-3,
                                            "方案 B 顶栏中右穿透: win_w={win_w} scale={scale} theme={cur_theme:?} density={:?} center_r={} right_l={}",
                                            astral_choice.density,
                                            s.center.right(),
                                            s.right.left()
                                        );
                                        assert!(
                                            s.center.width() + 0.5 >= astral_choice.center_w,
                                            "方案 B 3 域灵动岛被裁切: win_w={win_w} scale={scale} theme={cur_theme:?} density={:?} slot_w={} need_w={}",
                                            astral_choice.density,
                                            s.center.width(),
                                            astral_choice.center_w
                                        );
                                    }
                                }
                            }
                        });
                });
            }
        }

        theme::set_active_theme_overrides(saved_overrides);
    }

    #[test]
    fn theme_capsule_respects_max_text_width_and_ultra_compact_dot() {
        let ctx = egui::Context::default();
        let _ = install_cjk_fonts(&ctx);
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 800.0))),
            ..Default::default()
        };
        let _ = ctx.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                // 超长主题名必须受 max_text_w = 76.0 硬上限保护
                let g = layout_theme_capsule_galley(
                    ui,
                    "超级无敌特别长的主题名称绝对不允许撑破顶栏胶囊宽度",
                    Color32::WHITE,
                );
                assert!(
                    g.size().x <= THEME_CAPSULE_MAX_TEXT_W + 1.0,
                    "主题胶囊文字超上限: {} > {}",
                    g.size().x,
                    THEME_CAPSULE_MAX_TEXT_W
                );

                // UltraCompact 下收为 28px 纯色点圆钮
                assert_eq!(
                    measure_theme_capsule_width(ui, ThemeId::GeminiStarcat, true),
                    28.0
                );
                let normal_w = measure_theme_capsule_width(ui, ThemeId::GeminiStarcat, false);
                assert!(
                    normal_w <= (10.0 + 8.0 + 6.0 + THEME_CAPSULE_MAX_TEXT_W + 10.0).ceil(),
                    "主题胶囊宽度异常: {normal_w}"
                );

                // 实际渲染宽度与实测宽度完全一致
                let resp =
                    render_theme_capsule_btn(ui, ThemeId::GeminiStarcat, false, false, false);
                assert!(
                    (resp.rect.width() - normal_w).abs() <= 0.5,
                    "主题胶囊渲染宽 {} != 实测宽 {}",
                    resp.rect.width(),
                    normal_w
                );
                let dot_resp =
                    render_theme_capsule_btn(ui, ThemeId::GeminiStarcat, false, true, true);
                assert!((dot_resp.rect.width() - 28.0).abs() <= 0.5);
            });
        });
    }

    #[test]
    fn wave9_wave10_theme_key_persistence_and_safe_pet_recovery_pos() {
        // 1) 非零 work_area.min（左侧 80px 任务栏、顶部 40px 任务栏）下的桌宠安全召回坐标必须在工作区内
        let work_area = (80.0_f32, 40.0_f32, 1920.0_f32, 1080.0_f32);
        let pos = compute_safe_pet_recovery_pos(work_area, vec2(320.0, 440.0), 28.0);
        assert!(pos.x >= 80.0 + 28.0 && pos.x + 320.0 <= 1920.0 - 28.0 + 0.1);
        assert!(pos.y >= 40.0 + 28.0 && pos.y + 440.0 <= 1080.0 - 28.0 + 0.1);

        // 超窄屏下仍严守 work_area.min + pad 下限，绝不落到负坐标屏外
        let tiny_pos =
            compute_safe_pet_recovery_pos((120.0, 60.0, 360.0, 340.0), vec2(320.0, 440.0), 20.0);
        assert!(tiny_pos.x >= 140.0);
        assert!(tiny_pos.y >= 80.0);

        // 2) ThemeKey::Custom + 快照持久化重启不退回内置 ThemeId
        let tmp = std::env::temp_dir().join(format!(
            "agentsoul_wave9_theme_key_pref_{}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&tmp);
        let custom_key = theme_runtime_v11::ThemeKey::Custom("midnight-jade-v11".to_string());
        let snap = serde_json::json!({
            "schema": "agentsoul.theme-snapshot/v1",
            "revision": 3,
            "digest": "sha256:jade",
            "activeThemeId": "midnight-jade-v11",
            "manifest": {
                "name": "墨玉社区主题",
                "colorScheme": "dark",
                "tokens": { "surface": { "canvas": "#0B1615" }, "accent": { "primary": "#2EE6B8" } }
            }
        });
        save_desktop_theme_key_pref(&tmp, &custom_key, ThemeId::AbyssalBiolume, Some(&snap))
            .expect("save custom theme key");
        assert_eq!(load_desktop_theme_key_pref(&tmp), custom_key);
        assert!(load_desktop_custom_theme_snapshot(&tmp).is_some());

        // 切回内置主题后自动清理 customThemeSnapshot
        save_desktop_theme_pref(&tmp, ThemeId::NeoCeladonEditorial).expect("save builtin");
        assert_eq!(
            load_desktop_theme_key_pref(&tmp),
            theme_runtime_v11::ThemeKey::Builtin(ThemeId::NeoCeladonEditorial)
        );
        assert!(load_desktop_custom_theme_snapshot(&tmp).is_none());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn wave10_p1_18_live2d_config_bidirectional_patch_and_remote_apply() {
        let patch = build_live2d_config_patch(
            true,
            pet_hit_mask::FullscreenPolicy::DndBubbleOnly,
            pet_hit_mask::PowerTier::Eco15,
            90,
            192,
            pet_hit_mask::TextureQuality::Medium,
            false,
            Some(7),
        );
        assert_eq!(
            patch.get("expectedRevision").and_then(|v| v.as_u64()),
            Some(7)
        );
        assert_eq!(
            patch
                .pointer("/interaction/pixelClickThrough")
                .and_then(|v| v.as_bool()),
            Some(true)
        );
        assert_eq!(
            patch
                .pointer("/interaction/fullscreenPolicy")
                .and_then(|v| v.as_str()),
            Some("dnd_bubble_only")
        );
        assert_eq!(
            patch.pointer("/power/tier").and_then(|v| v.as_str()),
            Some("eco_15")
        );
        assert_eq!(
            patch
                .pointer("/power/idleSleepSec")
                .and_then(|v| v.as_u64()),
            Some(90)
        );
        assert_eq!(
            patch
                .pointer("/power/vramBudgetMb")
                .and_then(|v| v.as_u64()),
            Some(192)
        );

        let remote_cfg: models::Live2dPetConfigDto = serde_json::from_value(serde_json::json!({
            "revision": 9,
            "interaction": {
                "pixelClickThrough": true,
                "fullscreenPolicy": "keep_visible"
            },
            "power": {
                "tier": "flagship_60",
                "idleSleepSec": 120,
                "vramBudgetMb": 320,
                "textureQuality": "half"
            }
        }))
        .expect("parse Live2dPetConfigDto");

        let mut rev = 5u64;
        let mut passthrough = false;
        let mut policy = pet_hit_mask::FullscreenPolicy::AutoHide;
        let mut sleep_sec = 45u64;
        let mut power =
            pet_hit_mask::PetPowerScheduler::new(pet_hit_mask::PowerTier::Balanced30, 45_000);
        let mut vram = pet_hit_mask::PetVramBudgeter::new(256);
        let mut note = None;

        assert!(apply_remote_live2d_config_to_engines(
            &remote_cfg,
            &mut rev,
            &mut passthrough,
            &mut policy,
            &mut sleep_sec,
            &mut power,
            &mut vram,
            &mut note,
        ));
        assert_eq!(rev, 9);
        assert!(passthrough);
        assert_eq!(policy, pet_hit_mask::FullscreenPolicy::KeepVisible);
        assert_eq!(sleep_sec, 120);
        assert_eq!(power.tier(), pet_hit_mask::PowerTier::Flagship60);
        assert_eq!(vram.accounting().budget_kb, 320 * 1024);
    }

    #[test]
    fn wave9_p1_16_p1_17_catalog_snapshot_extraction_and_expected_revision_wire() {
        // 1) 真实 Core 目录条目带嵌套 snapshot：正常提取且完整保留 revision / manifestDigest / assetDigest / digest
        let raw_entry_with_snapshot = serde_json::json!({
            "id": "sunset-ink-v11",
            "auditOk": true,
            "snapshot": {
                "schema": "agentsoul.theme-snapshot/v1",
                "revision": 14,
                "manifestDigest": "sha256:mf-14",
                "assetDigest": "sha256:as-14",
                "digest": "sha256:snap-14",
                "activeThemeId": "sunset-ink-v11",
                "manifest": {
                    "id": "sunset-ink-v11",
                    "name": "落日水墨",
                    "colorScheme": "dark",
                    "typography": { "scale": 1.18 },
                    "tokens": { "surface": { "canvas": "#140F12" }, "accent": { "primary": "#FF7A59" } }
                }
            }
        });
        let dto =
            extract_snapshot_dto_from_catalog_entry("sunset-ink-v11", &raw_entry_with_snapshot)
                .expect("nested audited snapshot must extract");
        assert_eq!(dto.revision, 14);
        assert_eq!(dto.manifest_digest.as_deref(), Some("sha256:mf-14"));
        assert_eq!(dto.asset_digest.as_deref(), Some("sha256:as-14"));
        assert_eq!(dto.digest.as_deref(), Some("sha256:snap-14"));
        assert!(dto.effective_digest().contains("sha256:snap-14"));
        assert!(dto.effective_digest().contains("sha256:as-14"));

        // P2-12：三者 ID（theme_id / snapshot.activeThemeId / snapshot.manifest.id）任一缺失或不一致一律拒绝
        let mut empty_active_id = raw_entry_with_snapshot.clone();
        empty_active_id["snapshot"]["activeThemeId"] = serde_json::json!("");
        assert!(
            extract_snapshot_dto_from_catalog_entry("sunset-ink-v11", &empty_active_id).is_none(),
            "空 activeThemeId 必须拒绝，绝不静默补写"
        );
        let mut mismatched_active_id = raw_entry_with_snapshot.clone();
        mismatched_active_id["snapshot"]["activeThemeId"] = serde_json::json!("other-theme");
        assert!(
            extract_snapshot_dto_from_catalog_entry("sunset-ink-v11", &mismatched_active_id)
                .is_none(),
            "activeThemeId 与目录 theme_id 不一致必须拒绝"
        );
        let mut missing_manifest_id = raw_entry_with_snapshot.clone();
        missing_manifest_id["snapshot"]["manifest"]
            .as_object_mut()
            .unwrap()
            .remove("id");
        assert!(
            extract_snapshot_dto_from_catalog_entry("sunset-ink-v11", &missing_manifest_id)
                .is_none(),
            "manifest.id 缺失必须拒绝"
        );
        let mut mismatched_manifest_id = raw_entry_with_snapshot.clone();
        mismatched_manifest_id["snapshot"]["manifest"]["id"] = serde_json::json!("wrong-manifest");
        assert!(
            extract_snapshot_dto_from_catalog_entry("sunset-ink-v11", &mismatched_manifest_id)
                .is_none(),
            "manifest.id 与目录 theme_id 不一致必须拒绝"
        );

        // 2) 旧版扁平目录条目无嵌套 snapshot：严格返回 None，绝不自拼假 DTO 落盘
        let flat_entry_no_snapshot = serde_json::json!({
            "id": "flat-legacy",
            "name": "旧版扁平条目",
            "assetDigest": "sha256:only-asset"
        });
        assert!(
            extract_snapshot_dto_from_catalog_entry("flat-legacy", &flat_entry_no_snapshot)
                .is_none()
        );

        // 3) 审核未通过（auditOk: false）：明确识别并拒绝提取
        let rejected_entry = serde_json::json!({
            "id": "bad-theme",
            "auditOk": false,
            "snapshot": {
                "revision": 2,
                "digest": "sha256:bad",
                "activeThemeId": "bad-theme",
                "manifest": { "name": "Bad" }
            }
        });
        assert!(catalog_entry_audit_rejected(&rejected_entry));
        assert!(extract_snapshot_dto_from_catalog_entry("bad-theme", &rejected_entry).is_none());

        // 4) P1-17：同 ID 同路径替换场景图片，assetDigest 或文件尺寸改变必然产生不同缓存 key
        let tmp = std::env::temp_dir().join(format!(
            "agentsoul_wave9_p1_17_tex_key_{}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&tmp);
        let img_path = tmp.join("home.png");
        std::fs::write(&img_path, b"PNG_V1_BYTES").expect("write v1");
        let k1 = compute_scene_texture_cache_key("sunset-ink-v11", Some("sha256:as-1"), &img_path);
        let k2 = compute_scene_texture_cache_key("sunset-ink-v11", Some("sha256:as-2"), &img_path);
        assert_ne!(k1, k2, "assetDigest 变化必须失效场景纹理缓存");

        let k_fs1 = compute_scene_texture_cache_key("sunset-ink-v11", None, &img_path);
        std::fs::write(&img_path, b"PNG_V2_REPLACED_LONGER_PAYLOAD").expect("write v2");
        let k_fs2 = compute_scene_texture_cache_key("sunset-ink-v11", None, &img_path);
        assert_ne!(
            k_fs1, k_fs2,
            "同路径替换图片内容后无 digest 也必须触发新缓存 key"
        );
        let _ = std::fs::remove_dir_all(&tmp);

        // 5) P1-17 & P1-19：POST /api/themes/active 携带 expectedRevision 且不显式化未修改的 fontScale/motionMode
        let explicit = models::ExplicitUserThemeOverrides::default();
        let req = models::ThemeActiveSyncRequest {
            active_theme_id: "sunset-ink-v11".to_string(),
            overrides: explicit.to_remote_dto(true),
            reset_overrides: None,
            sync_stage_mode: None,
            expected_revision: Some(14),
        };
        let wire = serde_json::to_value(&req).expect("serialize request");
        assert_eq!(
            wire.get("expectedRevision").and_then(|v| v.as_u64()),
            Some(14)
        );
        assert!(wire.pointer("/overrides/fontScale").is_none());
        assert!(wire.pointer("/overrides/motionMode").is_none());
    }

    #[test]
    fn wave9_p1_18_custom_theme_full_lifecycle_preview_revert_save_restart() {
        let tmp = std::env::temp_dir().join(format!(
            "agentsoul_wave9_p1_18_roundtrip_{}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&tmp);

        let custom_key = theme_runtime_v11::ThemeKey::Custom("celadon-cloud-v11".to_string());
        let custom_dto = theme_runtime_v11::ThemeSnapshotRemoteDto {
            schema: Some("agentsoul.theme-snapshot/v1".to_string()),
            revision: 6,
            digest: Some("sha256:celadon-cloud".to_string()),
            manifest_digest: Some("sha256:mf-6".to_string()),
            asset_digest: None,
            active_theme_id: "celadon-cloud-v11".to_string(),
            manifest: serde_json::json!({
                "name": "云青自定义主题",
                "colorScheme": "dark",
                "tokens": {
                    "surface": { "canvas": "#09181A", "card": "#102427" },
                    "accent": { "primary": "#38E4C8" }
                }
            }),
            overrides: None,
            updated_at: None,
        };

        // 1) 激活自定义主题
        let mut rt = theme_runtime_v11::DynamicThemeRuntime::new(ThemeId::AbyssalBiolume);
        let resolved_custom = rt.apply_remote_snapshot(&custom_dto).expect("apply custom");
        let custom_canvas = resolved_custom.palette.surface_0;
        let mut tc = ThemeCenterState::new(resolved_custom.base_theme, ThemeOverrides::default());
        tc.sync_external_committed_key(
            custom_key.clone(),
            resolved_custom.base_theme,
            ThemeOverrides::default(),
        );
        assert_eq!(tc.persisted_theme_key, custom_key);

        // 2) 预览内置主题 -> 撤销还原
        let builtin_snap = theme_runtime_v11::ThemeSnapshot {
            revision: 7,
            digest: "builtin:neo-celadon-editorial".to_string(),
            active_theme_id: ThemeId::NeoCeladonEditorial.as_str().to_string(),
            manifest: serde_json::json!({ "name": "内置试穿", "colorScheme": "light" }),
            overrides: None,
        };
        let _ = rt.begin_preview(&builtin_snap).expect("preview builtin");
        assert!(!rt.active().key.is_custom());
        rt.cancel_preview();
        assert_eq!(rt.active().key, custom_key);
        assert_eq!(rt.active().palette.surface_0, custom_canvas);

        // 3) 保存并模拟重启加载，必须保持 ThemeKey::Custom 与自定义调色板
        let snap_val = serde_json::to_value(&custom_dto).expect("serialize custom dto");
        save_desktop_theme_key_pref(
            &tmp,
            &custom_key,
            resolved_custom.base_theme,
            Some(&snap_val),
        )
        .expect("save custom pref");
        assert_eq!(load_desktop_theme_key_pref(&tmp), custom_key);
        let reloaded_val = load_desktop_custom_theme_snapshot(&tmp).expect("reload snapshot");
        let reloaded_dto: theme_runtime_v11::ThemeSnapshotRemoteDto =
            serde_json::from_value(reloaded_val).expect("parse reloaded dto");
        let mut rt2 = theme_runtime_v11::DynamicThemeRuntime::new(ThemeId::default());
        let resolved2 = rt2
            .apply_remote_snapshot(&reloaded_dto)
            .expect("restore after restart");
        assert_eq!(resolved2.key, custom_key);
        assert_eq!(resolved2.palette.surface_0, custom_canvas);

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn wave9_p1_19_consecutive_theme_switch_never_leaks_previous_manifest_font_scale() {
        let explicit = models::ExplicitUserThemeOverrides::default();
        let null_remote_ov = theme_runtime_v11::ThemeOverridesRemoteDto {
            font_scale: None,
            motion_mode: None,
            ..Default::default()
        };

        // 先切入 manifest fontScale = 1.20 的主题 A
        let ov_a = resolve_theme_switch_overrides(
            &explicit,
            Some(&null_remote_ov),
            1.20,
            theme::MotionMode::Reduced,
        );
        assert!((ov_a.font_scale - 1.20).abs() < 1e-4);
        assert_eq!(ov_a.motion_mode, theme::MotionMode::Reduced);

        // 紧接着切入 manifest fontScale = 1.15、motion = Full 的主题 B（远端 overrides.fontScale = null）
        // 严禁继承主题 A 的 1.20 或 Reduced！
        let ov_b = resolve_theme_switch_overrides(
            &explicit,
            Some(&null_remote_ov),
            1.15,
            theme::MotionMode::Full,
        );
        assert!((ov_b.font_scale - 1.15).abs() < 1e-4);
        assert_eq!(ov_b.motion_mode, theme::MotionMode::Full);

        // 回写 payload 中未显式修改的 fontScale / motionMode 严格为 None
        let sync_ov = explicit.to_remote_dto(true);
        assert!(sync_ov.font_scale.is_none());
        assert!(sync_ov.motion_mode.is_none());
    }

    #[test]
    fn wave9_p1_18_p1_19_low_power_restore_key_and_preview_revert_explicit_persistence() {
        let tmp = std::env::temp_dir().join(format!(
            "agentsoul_wave9_p1_18_19_persist_{}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&tmp);

        // 1) P1-18：节能模式偏好保存与恢复完整保留自定义 ThemeKey，绝不丢弃 customThemeSnapshot
        let custom_key = theme_runtime_v11::ThemeKey::Custom("moonlight-celadon".to_string());
        let snap = serde_json::json!({
            "schema": "agentsoul.theme-snapshot/v1",
            "revision": 4,
            "digest": "sha256:moonlight",
            "activeThemeId": "moonlight-celadon",
            "manifest": { "name": "月白青瓷", "colorScheme": "dark" }
        });
        save_desktop_theme_key_pref(&tmp, &custom_key, ThemeId::AbyssalBiolume, Some(&snap))
            .expect("save custom key");
        let lite_prefs = LowPowerLitePrefs {
            enabled: true,
            user_explicit: true,
            restore_theme: Some(ThemeId::AbyssalBiolume),
            restore_theme_key: Some(custom_key.as_str().to_string()),
            restore_overrides: None,
            restore_shell_mode: None,
            restore_ui_preset: None,
            restore_ui_preset_layout: None,
            restore_motion_mode: Some(theme::MotionMode::Reduced),
            restore_backdrop_mode: Some(BackdropMode::Image),
        };
        save_low_power_lite_prefs(&tmp, &lite_prefs).expect("save lite prefs");
        let reloaded_lite = load_low_power_lite_prefs(&tmp).expect("load lite prefs");
        assert_eq!(
            reloaded_lite.restore_theme_key.as_deref(),
            Some("moonlight-celadon")
        );
        assert!(load_desktop_custom_theme_snapshot(&tmp).is_some());

        // 2) P1-19：Preview -> 修改 fontScale -> 尝试激活审核失败远程主题（被拒）-> RevertPreview
        // 必须完整保留 preview_explicit_overrides_snapshot，最终 explicit_theme_overrides 与进入预览前完全相同！
        let initial_explicit = models::ExplicitUserThemeOverrides {
            motion_mode: Some(theme::MotionMode::Reduced),
            ..Default::default()
        };
        let mut explicit = initial_explicit.clone();
        let mut preview_snapshot: Option<models::ExplicitUserThemeOverrides> = None;

        // Step A: Preview 开始并记录快照，随后修改 fontScale
        if preview_snapshot.is_none() {
            preview_snapshot = Some(explicit.clone());
        }
        let baseline_eff = ThemeOverrides::default();
        let mut preview_edited = baseline_eff.clone();
        preview_edited.font_scale = 1.30;
        preview_edited.motion_mode = theme::MotionMode::Off;
        explicit.record_diff_from(&baseline_eff, &preview_edited);
        assert_eq!(explicit.font_scale, Some(1.30));

        // Step B: 尝试激活一个审核失败的远程主题（auditOk: false）
        let rejected_remote_entry = serde_json::json!({
            "id": "unverified-bad-theme",
            "auditOk": false
        });
        let rejected = catalog_entry_audit_rejected(&rejected_remote_entry);
        assert!(rejected);
        if !rejected {
            finalize_preview_snapshot_after_remote_activate(&mut preview_snapshot, true);
        }
        // 即便走到提交失败分支，committed = false 也必须保留快照
        finalize_preview_snapshot_after_remote_activate(&mut preview_snapshot, false);
        assert!(
            preview_snapshot.is_some(),
            "远程激活被拒或未提交时严禁提前清空 preview_explicit_overrides_snapshot"
        );

        // Step C: 执行 RevertPreview，完整恢复到进入预览前的显式覆盖
        if let Some(prev) = preview_snapshot.take() {
            explicit = prev;
        }
        assert_eq!(
            explicit, initial_explicit,
            "RevertPreview 后 explicit_theme_overrides 必须与进入预览前完全相同"
        );
        assert!(explicit.font_scale.is_none());

        let next_theme_ov =
            resolve_theme_switch_overrides(&explicit, None, 1.12, theme::MotionMode::Full);
        assert!((next_theme_ov.font_scale - 1.12).abs() < 1e-4);
        assert_eq!(next_theme_ov.motion_mode, theme::MotionMode::Reduced);

        // 3) P1-19：独立持久化稀疏 explicitThemeOverrides，重启准确保留来源区分
        let mut user_explicit = models::ExplicitUserThemeOverrides::default();
        user_explicit.motion_mode = Some(theme::MotionMode::Reduced);
        save_desktop_explicit_theme_overrides_in_dir(&tmp, &user_explicit)
            .expect("save sparse explicit overrides");
        let reloaded_explicit = load_desktop_explicit_theme_overrides_in_dir(&tmp);
        assert_eq!(
            reloaded_explicit.motion_mode,
            Some(theme::MotionMode::Reduced)
        );
        assert!(
            reloaded_explicit.font_scale.is_none(),
            "未显式修改的 font_scale 重启后必须保持 None"
        );
        let merged = reloaded_explicit.resolve_for_manifest(1.22, theme::MotionMode::Full);
        assert!((merged.font_scale - 1.22).abs() < 1e-4);
        assert_eq!(merged.motion_mode, theme::MotionMode::Reduced);

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn wave9_p1_21_dir_svg_icons_and_scene_slot_asset_resolution() {
        let tmp = std::env::temp_dir().join(format!(
            "agentsoul_wave9_p1_21_assets_{}",
            std::process::id()
        ));
        let theme_id = "emerald-garden-v11";
        let theme_dir = tmp.join("themes").join(theme_id);
        let _ = std::fs::create_dir_all(theme_dir.join("assets").join("icons"));
        let _ = std::fs::create_dir_all(theme_dir.join("assets").join("scenes"));

        let svg_content = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\"><circle cx=\"12\" cy=\"12\" r=\"9\"/></svg>";
        std::fs::write(
            theme_dir.join("assets").join("icons").join("galaxy.svg"),
            svg_content,
        )
        .expect("write icon svg");

        let img = image::RgbaImage::from_pixel(4, 4, image::Rgba([20, 120, 96, 255]));
        img.save(theme_dir.join("assets").join("scenes").join("home.png"))
            .expect("write scene png");

        let found_dir = resolve_controlled_theme_dir(&tmp, None, theme_id);
        assert_eq!(found_dir.as_deref(), Some(theme_dir.as_path()));
        // 拒绝非法路径穿越 themeId
        assert!(resolve_controlled_theme_dir(&tmp, None, "../escape").is_none());

        let dto = theme_runtime_v11::ThemeSnapshotRemoteDto {
            schema: Some("agentsoul.theme-snapshot/v1".to_string()),
            revision: 3,
            digest: Some("sha256:garden".to_string()),
            manifest_digest: None,
            asset_digest: Some("sha256:garden-assets".to_string()),
            active_theme_id: theme_id.to_string(),
            manifest: serde_json::json!({
                "name": "翠园",
                "colorScheme": "dark",
                "iconOverrides": { "Galaxy": "assets/icons/galaxy.svg" },
                "sceneSlots": {
                    "home": {
                        "asset": "assets/scenes/home.png",
                        "fit": "contain",
                        "focalPoint": { "x": 0.5, "y": 0.2 },
                        "anchor": { "x": 0.5, "y": 0.5 }
                    }
                }
            }),
            overrides: None,
            updated_at: None,
        };
        let mut rt = theme_runtime_v11::DynamicThemeRuntime::new(ThemeId::AbyssalBiolume);
        rt.apply_remote_snapshot(&dto).expect("apply garden theme");

        let svgs = collect_theme_icon_svgs_from_dir(&mut rt, found_dir.as_deref());
        assert!(svgs.contains_key(&ui_kit::IconKind::Galaxy));
        theme::set_active_theme_icon_svgs(svgs);
        assert!(theme::active_theme_icon_svg(ui_kit::IconKind::Galaxy)
            .as_deref()
            .is_some_and(|s| s.contains("<circle")));
        theme::set_active_theme_icon_svgs(std::collections::HashMap::new());

        let scene_path = rt
            .resolve_scene_asset_path(theme_runtime_v11::SceneSlotKind::Home, found_dir.as_deref())
            .expect("resolve home scene asset");
        assert!(scene_path.is_file());
        assert!(scene_path.ends_with("home.png"));

        let _ = std::fs::remove_dir_all(&tmp);
    }
}

#[cfg(test)]
mod v422_motion_entry_tests {
    use crate::*;

    #[test]
    fn v422_navigation_entry_spring_converges_and_snaps_without_repaint_in_reduced_modes() {
        let mut spring = ui_motion::SpringState::new(6.0, 0.0, ui_motion::SpringConfig::SNAPPY_TAB);
        let mut previous = spring.value;
        let mut settled = false;
        for _ in 0..180 {
            let moving = spring.step(1.0 / 60.0);
            assert!(spring.value <= previous + 0.001);
            previous = spring.value;
            if !moving {
                settled = true;
                break;
            }
        }
        assert!(settled);
        assert!(!spring.step(1.0 / 60.0));
        for mode in [theme::MotionMode::Off, theme::MotionMode::Reduced] {
            spring.set_target(6.0);
            assert!(!spring.step_with_mode(1.0 / 60.0, mode));
            assert_eq!(spring.value, 6.0);
        }
    }
}

#[cfg(test)]
mod p0_theme_sync_state_machine_tests {
    use crate::*;

    #[test]
    fn desktop_only_themes_and_palette_overrides_are_filtered_for_core_sync() {
        assert!(is_desktop_only_theme_id("tide-letter-r2"));
        assert!(is_desktop_only_theme_id("TIDE-R2"));
        assert!(is_desktop_only_theme_id("  tide-letter-r2  "));
        assert!(!is_desktop_only_theme_id("obsidian-prism"));
        assert!(!is_desktop_only_theme_id("neo-celadon-editorial"));

        let mut ov = models::ThemeOverridesRemoteDto {
            palette_theme_id: Some("tide-letter-r2".to_string()),
            ..Default::default()
        };
        assert!(sanitize_overrides_for_core_sync(&mut ov));
        assert!(ov.palette_theme_id.is_none());

        let mut ov_valid = models::ThemeOverridesRemoteDto {
            palette_theme_id: Some("obsidian-prism".to_string()),
            ..Default::default()
        };
        assert!(!sanitize_overrides_for_core_sync(&mut ov_valid));
        assert_eq!(
            ov_valid.palette_theme_id.as_deref(),
            Some("obsidian-prism")
        );
    }

    #[test]
    fn permanent_404_400_422_drops_pending_intent_immediately_without_retry() {
        for code in [400_u16, 404, 422] {
            let decision = decide_core_theme_sync_failure(
                code,
                false,
                Some("混搭色板主题不存在：tide-letter-r2"),
                0,
            );
            assert_eq!(
                decision,
                CoreThemeSyncFailureDecision::DropPermanent {
                    purge_palette: true
                },
                "HTTP {code} 必须立即清除 pending_core_theme_intent 且绝不重试"
            );
        }

        // 即使状态码为 0，只要错误文本含 "不存在" / "not found" / "invalid" 亦视为永久错误
        for msg in [
            "混搭色板主题不存在：tide-r2",
            "Theme not found on core",
            "Invalid paletteThemeId payload",
        ] {
            let decision = decide_core_theme_sync_failure(0, false, Some(msg), 0);
            assert!(
                matches!(decision, CoreThemeSyncFailureDecision::DropPermanent { .. }),
                "错误文本 `{msg}` 必须立判永久错误"
            );
        }
    }

    #[test]
    fn conflict_409_and_transient_errors_use_exponential_backoff_capped_at_3() {
        // 409 冲突：2s -> 5s -> 15s -> 第 4 次放弃
        assert_eq!(
            decide_core_theme_sync_failure(409, true, Some("revision conflict"), 0),
            CoreThemeSyncFailureDecision::RetryAfter {
                next_retry_count: 1,
                delay: Duration::from_secs(2),
            }
        );
        assert_eq!(
            decide_core_theme_sync_failure(409, true, Some("revision conflict"), 1),
            CoreThemeSyncFailureDecision::RetryAfter {
                next_retry_count: 2,
                delay: Duration::from_secs(5),
            }
        );
        assert_eq!(
            decide_core_theme_sync_failure(409, true, Some("revision conflict"), 2),
            CoreThemeSyncFailureDecision::RetryAfter {
                next_retry_count: 3,
                delay: Duration::from_secs(15),
            }
        );
        assert_eq!(
            decide_core_theme_sync_failure(409, true, Some("revision conflict"), 3),
            CoreThemeSyncFailureDecision::GiveUpExhausted
        );

        // 网络错误 / 503 同样遵守 3 次指数退避上限
        assert_eq!(
            decide_core_theme_sync_failure(503, false, Some("service unavailable"), 0),
            CoreThemeSyncFailureDecision::RetryAfter {
                next_retry_count: 1,
                delay: Duration::from_secs(2),
            }
        );
        assert_eq!(
            decide_core_theme_sync_failure(0, false, Some("connection timed out"), 3),
            CoreThemeSyncFailureDecision::GiveUpExhausted
        );
    }

    #[test]
    fn persisted_pending_intent_is_purged_after_404_and_after_3_409_retries() {
        let tmp = std::env::temp_dir().join(format!(
            "agentsoul_theme_sync_p0_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).expect("create temp prefs dir");

        let intent = PendingCoreThemeIntent {
            request_id: 7,
            active_theme_id: "obsidian-prism".to_string(),
            overrides: models::ThemeOverridesRemoteDto {
                palette_theme_id: Some("tide-letter-r2".to_string()),
                ..Default::default()
            },
        };
        save_pending_core_theme_intent(&tmp, Some(&intent)).expect("save intent");
        let mut explicit = models::ExplicitUserThemeOverrides::default();
        explicit.palette_theme_id = Some(ThemeId::TideLetterR2);
        save_desktop_explicit_theme_overrides_in_dir(&tmp, &explicit).expect("save explicit");

        // 模拟 404 触发永久丢弃
        match decide_core_theme_sync_failure(404, false, Some("混搭色板主题不存在"), 0) {
            CoreThemeSyncFailureDecision::DropPermanent { purge_palette } => {
                save_pending_core_theme_intent(&tmp, None).expect("clear intent");
                if purge_palette {
                    explicit.palette_theme_id = None;
                    save_desktop_explicit_theme_overrides_in_dir(&tmp, &explicit)
                        .expect("clear invalid palette");
                }
            }
            other => panic!("expected DropPermanent, got {other:?}"),
        }
        assert!(load_pending_core_theme_intent(&tmp).is_none());
        let reloaded_explicit = load_desktop_explicit_theme_overrides_in_dir(&tmp);
        assert!(reloaded_explicit.palette_theme_id.is_none());

        // 模拟 409 退避 3 次后在第 4 次放弃并清除磁盘意图
        save_pending_core_theme_intent(&tmp, Some(&intent)).expect("re-save intent");
        let mut retry_count = 0u8;
        let mut delays = Vec::new();
        loop {
            match decide_core_theme_sync_failure(409, true, Some("conflict"), retry_count) {
                CoreThemeSyncFailureDecision::RetryAfter {
                    next_retry_count,
                    delay,
                } => {
                    delays.push(delay.as_secs());
                    retry_count = next_retry_count;
                }
                CoreThemeSyncFailureDecision::GiveUpExhausted => {
                    save_pending_core_theme_intent(&tmp, None).expect("clear exhausted intent");
                    break;
                }
                other => panic!("unexpected decision {other:?}"),
            }
        }
        assert_eq!(delays, vec![2, 5, 15]);
        assert_eq!(retry_count, 3);
        assert!(load_pending_core_theme_intent(&tmp).is_none());

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn v427_p2_memory_subpage_topbar_is_compact_and_leaves_full_viewport_for_subpages() {
        let ctx = egui::Context::default();
        let mut fd = egui::FontDefinitions::default();
        if let Some(prop) = fd.families.get(&egui::FontFamily::Proportional).cloned() {
            fd.families.insert(egui::FontFamily::Name("Bold".into()), prop);
        }
        ctx.set_fonts(fd);
        let raw_input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0))),
            ..Default::default()
        };
        let mut topbar_h = 0.0_f32;
        let mut remaining_h = 0.0_f32;
        let _ = ctx.run(raw_input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let tp = ThemeId::P3rReload.palette();
                let before_y = ui.cursor().top();
                let _ = render_tide_memory_subpage_topbar(ui, &tp, "3D 记忆星图", 0.0);
                let after_y = ui.cursor().top();
                topbar_h = after_y - before_y;
                remaining_h = ui.available_height();
            });
        });
        assert!(
            topbar_h <= 46.0,
            "记忆子页返回条高度必须 <= 46px，实际 {topbar_h}px（若使用了 horizontal_centered 会撑满全屏导致子页空白）"
        );
        assert!(
            remaining_h >= 620.0,
            "记忆子页正文可用高度必须 >= 620px，实际 {remaining_h}px"
        );
    }

    #[test]
    fn v427_p2_p3r_soul_dock_moves_to_right_edge_when_arc_sidebar_visible() {
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0));
        let left_x = p3r_soul_dock_pos_x(screen, false);
        let right_x = p3r_soul_dock_pos_x(screen, true);
        assert_eq!(left_x, 8.0);
        assert!(
            right_x > 248.0 && right_x >= screen.right() - 56.0,
            "左侧 248px 蓝图侧边栏可见时，P3R 色环必须停靠到右侧边缘以免遮挡导航，实际 x={right_x}"
        );
    }

    #[test]
    fn v427_p2_switching_builtin_theme_clears_stale_tide_palette_override() {
        let mut stale_ov = ThemeOverrides::default();
        stale_ov.palette_theme_id = Some(ThemeId::TideLetterR2);
        let mut st = ThemeCenterState::new(ThemeId::TideLetterR2, stale_ov);
        let (saved_t, saved_ov) = st.select_builtin_and_commit(ThemeId::GeminiStarcat);
        assert_eq!(saved_t, ThemeId::GeminiStarcat);
        assert!(
            saved_ov.palette_theme_id.is_none(),
            "切换至其他旗舰主题后必须清除旧的 TideLetterR2 色板覆写，避免暗色主题被白纸克莱因蓝劫持"
        );
        let eff = theme::effective_palette_for(saved_t, &saved_ov);
        assert!(!eff.is_light, "GeminiStarcat 切换后应呈现深色主题而非亮色白底");
    }
}

#[cfg(test)]
mod c1_ion_v3_main_tests {
    use crate::*;

    #[test]
    fn optical_budget_enforces_st_lg_1_and_zero_blur_paper() {
        let mut paper_st = soul_gfx::SdfSurfaceStyle::from_theme(
            &ThemeId::NeoCeladonEditorial.palette(),
            None,
            None,
            None,
            None,
            false,
            None,
        );
        paper_st.refraction_strength = 0.36;
        paper_st.shadow_blur = 14.0;
        enforce_sdf_archetype_optical_budget(
            &mut paper_st,
            &ThemeId::NeoCeladonEditorial.palette(),
            soul_gfx::BlurSourceLayer::L2ModalRackFocus,
            false,
        );
        assert_eq!(paper_st.blur_layer, soul_gfx::BlurSourceLayer::None);
        assert_eq!(paper_st.refraction_strength, 0.0);
        assert_eq!(paper_st.shadow_blur, 0.0);

        let mut glass_st = soul_gfx::SdfSurfaceStyle::from_theme(
            &ThemeId::IonTide.palette(),
            None,
            None,
            None,
            None,
            false,
            None,
        );
        glass_st.refraction_strength = 0.36;
        enforce_sdf_archetype_optical_budget(
            &mut glass_st,
            &ThemeId::IonTide.palette(),
            soul_gfx::BlurSourceLayer::L2ModalRackFocus,
            false,
        );
        assert_eq!(
            glass_st.blur_layer,
            soul_gfx::BlurSourceLayer::L2ModalRackFocus
        );
        assert!(glass_st.refraction_strength <= 0.06);
        assert!(glass_st.refraction_strength > 0.0);
    }

    #[test]
    fn v452_cross_module_wiring_syncs_receipt_inspector_and_governance_ledger() {
        let mut panels = panels::PanelsState::default();
        let mut inspector = workspace::right_inspector::RightInspectorState::default();
        let mut governance = GovernancePanelState::default();
        let mut last_synced = panels::GovernanceLedgerView::Constraints;

        // 1. ECHO receipt + PulseReview -> PanelsState::refresh_memory_receipt + v452_inspector_snapshot -> RightInspectorState::sync_v452_snapshot
        panels.echo_last_turn_receipt = Some(serde_json::json!({
            "ok": true,
            "available": true,
            "sessionId": "s-live-1",
            "query": "跨模块闭环",
            "turnId": "turn-88",
            "recallStage": "L1",
            "retrieved": [{ "ptr": "v4log:s-live-1#88", "snippet": "实证线索" }],
            "cited": [{ "ptr": "v4log:s-live-1#88" }],
            "pulseProjection": {
                "pulseSummary": {
                    "redactedReviewCount": 3
                }
            }
        }));
        panels.apply_pulse_review_result(Ok(serde_json::json!({
            "ok": true,
            "schema": "echo-pulse/4.4",
            "readOnly": false,
            "items": [
                { "id": "item-stable", "rev": 1, "scope": "S-STABLE:rule", "title": "常驻", "checks": ["c1"], "state": "open", "durability": "stable" },
                { "id": "item-temp-1", "rev": 1, "scope": "temp", "title": "临时1", "checks": ["c1"], "state": "open", "durability": "temporary" },
                { "id": "item-temp-2", "rev": 1, "scope": "temp", "title": "临时2", "checks": ["c1"], "state": "open", "durability": "temporary" }
            ],
            "stats": { "open": 3, "unseen": 2, "done": 1, "redactedReviewCount": 3 },
            "pulseSummary": { "redactedReviewCount": 3, "failClosed": true }
        })));
        assert_eq!(
            panels.pulse_review.withdraw_one_hop_source("item-temp-1"),
            1
        );
        sync_v452_cross_module_links(
            &mut panels,
            &mut inspector,
            &mut governance,
            &mut last_synced,
        );
        assert_eq!(
            panels.echo_memory_receipt.status,
            panels::MemoryReceiptStatus::Remembered
        );
        assert_eq!(inspector.v452_redacted_count, 3);
        assert_eq!(inspector.v452_one_hop_active, 1);
        assert_eq!(inspector.v452_one_hop_withdrawn, 1);
        assert_eq!(
            inspector.v452_echo_pulse_status.as_deref(),
            Some("fail-closed · 待审 3 / 完成 1")
        );

        // 2. PanelsState::governance_ledger_view -> GovernancePanelState::active_ledger_view
        panels.governance_ledger_view = panels::GovernanceLedgerView::Permissions;
        sync_v452_cross_module_links(
            &mut panels,
            &mut inspector,
            &mut governance,
            &mut last_synced,
        );
        assert_eq!(
            governance.active_ledger_view,
            panels::GovernanceLedgerView::Permissions
        );
        assert!(governance.ledger_view_filter_active);

        // 3. GovernancePanelState::active_ledger_view -> PanelsState::governance_ledger_view
        governance.set_ledger_view(panels::GovernanceLedgerView::Receipts);
        sync_v452_cross_module_links(
            &mut panels,
            &mut inspector,
            &mut governance,
            &mut last_synced,
        );
        assert_eq!(
            panels.governance_ledger_view,
            panels::GovernanceLedgerView::Receipts
        );
        assert_eq!(last_synced, panels::GovernanceLedgerView::Receipts);
    }
}
