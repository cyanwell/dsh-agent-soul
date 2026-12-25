use crate::api::ApiHub;
use crate::aurabot_ui::AURABOT_STUDIO_UI_LABELS;
use crate::chat_panel::{render_chat_panel, ChatPanelState, CHAT_PANEL_UI_LABELS};
use crate::command_palette::COMMAND_PALETTE_UI_LABELS;
#[cfg(test)]
use crate::command_palette::{render_command_palette, CommandPaletteState, PaletteContext};
use crate::config::{
    discover_assets, discover_cjk_font_paths, load_embedded_app_icon, validate_target_url,
    LaunchConfig, APP_VERSION,
};
use crate::events_panel::{render_events_panel, EventsPanelState, EVENTS_PANEL_UI_LABELS};
use crate::galaxy::GalaxyDimension;
use crate::github_feedback_ui::GITHUB_FEEDBACK_UI_LABELS;
use crate::lifecycle::TRAY_MENU_ITEMS;
use crate::live2d::{discover_theme_assets, HotspotZone, Live2DAction, Live2DState};
use crate::models::{
    DualCoreStatusResponse, FederationPeersResponse, HarnessesResponse, HealthResponse,
    HostLinkState, PluginsViewResponse, SearchResponse, StatusResponse,
};
#[cfg(test)]
use crate::panels::{render_cognitive_panel_with_actions, render_team_panel, PanelsState};
use crate::panels::{render_vital_panel, PANEL_UI_LABELS};
use crate::settings_panel::{
    render_settings_panel, render_setup_wizard_overlay, SettingsPanelState, SettingsSubTab,
    SETTINGS_PANEL_UI_LABELS,
};
use crate::soulrig_stage::{
    SkinInteractionManifest, BUILTIN_MOTION_SPECS, SOULRIG_STAGE_UI_LABELS,
};
#[cfg(test)]
use crate::theme::palette;
use crate::theme::{
    active_theme, apply_theme_for, build_cjk_font_definitions, build_dark_visuals,
    build_visuals_for, ensure_custom_font_families, glass_card_frame, metric_tile,
    minimal_white_lite_palette, p3r_cast_palette, set_active_theme, status_pill,
    verify_all_themes_wcag_compliance, wcag_contrast_ratio, MotionMode, SurfaceStyleOverride,
    ThemeArchetype, ThemeId,
};
use crate::ui_motion::{
    oneshot_progress_with_mode, oneshot_ring_progress_with_mode, ION_COMMIT_SEC,
    ION_CONCURRENT_CAP_SEC, ION_RING_SEC, ION_SCENE_SEC,
};
use crate::theme_center::THEME_CENTER_UI_LABELS;
use crate::ui_kit::{
    action_pill_button, block_card, bold_text, check_text_no_tofu_symbols, glass_card,
    interactive_chip, kbd_chip, layer_dock_pill, mono_meta, nav_pill_button, paint_glass_panel,
    paint_icon, paint_metric_ring, paint_sparkline, semantic_badge, serif_heading, status_beacon,
    toggle_pill_switch, workspace_header, IconKind,
};
use crate::panels::governance_panel::{
    render_governance_panel, GovernancePanelState, GOVERNANCE_UI_LABELS,
};
use crate::{PluginsHubSubTab, PrimaryNavDomain, ToolsSubSection, WorkspaceTab, CHROME_UI_LABELS};
use egui::{pos2, vec2, Color32, RawInput, Rect};
use serde::Serialize;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SelfCheckReport {
    pub ok: bool,
    pub service: &'static str,
    pub version: &'static str,
    pub renderer: &'static str,
    pub checks: Vec<CheckEntry>,
    pub font_loaded: bool,
    pub font_name: Option<String>,
    pub font_candidates: usize,
    pub live2d_assets_found: usize,
    pub nebula_bg_found: bool,
    pub workshop_bg_found: bool,
    pub theme_a_poses: usize,
    pub theme_a_backdrop_found: bool,
    pub theme_b_poses: usize,
    pub theme_b_backdrop_found: bool,
    pub target_url: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckEntry {
    pub name: &'static str,
    pub ok: bool,
    pub detail: String,
}

/// 感知亮度估算 (Rec.709, 0.0..=255.0)
pub fn perceived_luma(c: Color32) -> f32 {
    0.2126 * c.r() as f32 + 0.7152 * c.g() as f32 + 0.0722 * c.b() as f32
}

/// 双主题（墨曜蝶影 + 大肥鱼·深海鲸歌）无头验证全部 21 种矢量图标与核心玻璃组件可安全渲染并产出有效绘制图元。
pub fn verify_headless_ui_kit_render() -> usize {
    let prev_theme = active_theme();
    let mut total_shapes = 0usize;

    for theme in ThemeId::ALL {
        set_active_theme(theme);
        let ctx = egui::Context::default();
        apply_theme_for(&ctx, theme);
        let tp = theme.palette();
        let mut toggle_val = true;
        let output = ctx.run(RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let p = ui.painter();
                for (idx, kind) in IconKind::ALL.into_iter().enumerate() {
                    let c = pos2(
                        24.0 + (idx % 11) as f32 * 24.0,
                        24.0 + (idx / 11) as f32 * 24.0,
                    );
                    paint_icon(p, c, 16.0, kind, tp.accent_highlight, 1.25);
                }
                paint_glass_panel(
                    p,
                    Rect::from_min_size(pos2(16.0, 80.0), vec2(220.0, 96.0)),
                    14.0,
                    tp.bg_glass_strong,
                    tp.accent_secondary,
                    true,
                );
                paint_metric_ring(
                    p,
                    pos2(60.0, 128.0),
                    28.0,
                    0.86,
                    tp.accent_highlight,
                    4.5,
                    "健康度",
                    "86%",
                );
                paint_sparkline(
                    p,
                    Rect::from_min_size(pos2(104.0, 108.0), vec2(118.0, 38.0)),
                    &[12.0, 15.0, 11.0, 18.0, 14.0, 10.0],
                    tp.accent_secondary,
                );
                glass_card(ui, Some(tp.accent_primary), |ui| {
                    let _ = nav_pill_button(
                        ui,
                        IconKind::Galaxy,
                        "星系观测",
                        true,
                        tp.accent_highlight,
                        1.0,
                    );
                    let _ = action_pill_button(
                        ui,
                        Some(IconKind::Whale),
                        "同步遥测",
                        tp.accent_secondary,
                        true,
                        1.0,
                    );
                    let _ = action_pill_button(
                        ui,
                        Some(IconKind::ArkShield),
                        "灵魂方舟",
                        tp.accent_primary,
                        false,
                        1.0,
                    );
                    status_beacon(ui, "Core :7310 · 12ms", tp.accent_highlight, true, 1.0);
                    let _ = layer_dock_pill(
                        ui,
                        "0 核球总览",
                        tp.accent_highlight,
                        true,
                        tp.accent_highlight,
                        1.0,
                    );
                    let _ =
                        toggle_pill_switch(ui, &mut toggle_val, "关窗停 Core", tp.accent_highlight);
                });
                glass_card_frame(Some(tp.accent_secondary)).show(ui, |ui| {
                    status_pill(ui, HostLinkState::Connected.label_zh(), tp.accent_highlight);
                    metric_tile(
                        ui,
                        "体征自检",
                        "100%",
                        theme.display_name(),
                        tp.accent_secondary,
                    );
                });
                workspace_header(
                    ui,
                    &tp,
                    IconKind::Sparkles,
                    "一母多相设计校验",
                    theme.display_name(),
                    tp.accent_primary,
                    1.0,
                    |ui| {
                        kbd_chip(ui, &tp, "Ctrl+K");
                        semantic_badge(ui, &tp, "WCAG PASS", tp.semantic_ok);
                    },
                );
                block_card(ui, &tp, Some(tp.accent_secondary), |ui| {
                    ui.label(serif_heading("天青宋韵衬线标题", 18.0, tp.text_primary));
                    ui.label(bold_text("真粗体语义标题", 14.0, tp.text_primary));
                    ui.label(mono_meta("FPS 60 | 12ms", 11.0, tp.text_secondary));
                    let _ = interactive_chip(ui, &tp, "全部", true, tp.accent_primary);
                });
                let glass_rect = Rect::from_min_size(pos2(248.0, 80.0), vec2(120.0, 64.0));
                crate::liquid_glass::paint_liquid_glass_panel(
                    ui.painter(),
                    glass_rect,
                    12.0,
                    &tp,
                    Some(glass_rect.center()),
                );
                crate::ui_assets::paint_rounded_image(
                    ui.painter(),
                    Rect::from_min_size(pos2(380.0, 80.0), vec2(48.0, 48.0)),
                    egui::TextureId::default(),
                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                    10.0,
                    Color32::WHITE,
                );
            });
        });
        total_shapes += output.shapes.len();
    }

    set_active_theme(prev_theme);
    total_shapes
}

/// 在 `--self-check` 运行时实跑双主题下主程序全部核心面板（含灵魂方舟）的无头渲染验证（零网络请求）。
fn verify_headless_primary_panels_render(base_url: &str) -> bool {
    let Ok(api) = ApiHub::new(base_url.to_string(), None) else {
        return false;
    };
    let prev_theme = active_theme();
    let latency = [12.0_f32, 15.0, 11.0];
    let mut all_ok = true;

    for theme in ThemeId::ALL {
        set_active_theme(theme);
        let ctx = egui::Context::default();
        apply_theme_for(&ctx, theme);

        let out_vital = ctx.run(RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                render_vital_panel(ui, &api, true, Some(12), &latency, None, None, None, 1.0);
            });
        });

        let mut chat_state = ChatPanelState::default();
        chat_state.initialized = true;
        let out_chat = ctx.run(RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                render_chat_panel(ui, &api, &mut chat_state, None, None, 1.0);
            });
        });

        let mut events_state = EventsPanelState::default();
        events_state.initialized = true;
        let out_events = ctx.run(RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = render_events_panel(ui, &api, &mut events_state, 1.0);
            });
        });

        let mut settings_state = SettingsPanelState::default();
        settings_state.initialized = true;
        let mut settings_ok = true;
        for sub in SettingsSubTab::ALL {
            settings_state.sub_tab = sub;
            let out_sub = ctx.run(RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    render_settings_panel(ui, &api, &mut settings_state, None, 1.0);
                });
            });
            if out_sub.shapes.is_empty() {
                settings_ok = false;
            }
        }
        settings_state.wizard_open = true;
        let out_wizard = ctx.run(RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |_ui| {});
            render_setup_wizard_overlay(ctx, &api, &mut settings_state, None, 1.0);
        });

        let mut gov_state = GovernancePanelState::default();
        let out_gov = ctx.run(RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                render_governance_panel(ui, &mut gov_state, None, 1.0);
            });
        });

        if out_vital.shapes.is_empty()
            || out_chat.shapes.is_empty()
            || out_events.shapes.is_empty()
            || out_gov.shapes.is_empty()
            || !settings_ok
            || out_wizard.shapes.is_empty()
        {
            all_ok = false;
            break;
        }
    }

    set_active_theme(prev_theme);
    all_ok
}

fn verify_headless_motion_v3_10s_idle_0hz() -> bool {
    let ctx = egui::Context::default();
    let make_raw = |time_s: f64| RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0))),
        time: Some(time_s),
        ..Default::default()
    };

    // egui Context 初始化预热两帧
    let _ = ctx.run(make_raw(0.0), |_| {});
    let _ = ctx.run(make_raw(0.01), |_| {});

    let scene_id = egui::Id::new("self_check_motion_v3_scene");
    let ring_id = egui::Id::new("self_check_motion_v3_ring");
    let mut scene_done = false;
    let mut ring_done = false;

    for step in 1..=20 {
        let t = 0.01 + step as f64 * 0.04;
        let mut s_val = 0.0_f32;
        let mut r_val = 0.0_f32;
        let _ = ctx.run(make_raw(t), |ctx| {
            s_val = oneshot_progress_with_mode(ctx, scene_id, 1, ION_SCENE_SEC, MotionMode::Full);
            r_val = oneshot_ring_progress_with_mode(ctx, ring_id, 1, MotionMode::Full);
        });
        if (s_val - 1.0).abs() < 1e-6 && (t - 0.01) as f32 <= ION_CONCURRENT_CAP_SEC + 0.08 {
            scene_done = true;
        }
        if (r_val - 1.0).abs() < 1e-6 && (t - 0.01) as f32 >= ION_RING_SEC - 0.01 {
            ring_done = true;
        }
    }
    if !scene_done || !ring_done {
        return false;
    }

    // 连续 10 秒静态窗口（10 帧、每秒采样一次）必须全程保持 Duration::MAX（0Hz 零重绘）
    for sec in 1..=10 {
        let t = 1.0 + sec as f64;
        let mut s_val = 0.0_f32;
        let mut r_val = 0.0_f32;
        let mut off_val = 0.0_f32;
        let mut red_val = 0.0_f32;
        let out = ctx.run(make_raw(t), |ctx| {
            s_val = oneshot_progress_with_mode(ctx, scene_id, 1, ION_SCENE_SEC, MotionMode::Full);
            r_val = oneshot_ring_progress_with_mode(ctx, ring_id, 1, MotionMode::Full);
            off_val = oneshot_progress_with_mode(
                ctx,
                egui::Id::new("self_check_motion_v3_off"),
                2,
                ION_COMMIT_SEC,
                MotionMode::Off,
            );
            red_val = oneshot_progress_with_mode(
                ctx,
                egui::Id::new("self_check_motion_v3_red"),
                0,
                ION_COMMIT_SEC,
                MotionMode::Reduced,
            );
        });
        let repaint_delay = out
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map(|v| v.repaint_delay)
            .unwrap_or(std::time::Duration::MAX);
        if (s_val - 1.0).abs() > 1e-6
            || (r_val - 1.0).abs() > 1e-6
            || (off_val - 1.0).abs() > 1e-6
            || (red_val - 1.0).abs() > 1e-6
            || repaint_delay != std::time::Duration::MAX
        {
            return false;
        }
    }
    true
}

fn verify_headless_16_themes_archetypes_and_motion_modes() -> (bool, usize, usize) {
    let mut ion_count = 0usize;
    let mut tac_count = 0usize;
    let mut atm_count = 0usize;
    let mut ed_count = 0usize;
    let mut rendered_passes = 0usize;

    for theme in ThemeId::ALL {
        match theme.archetype() {
            ThemeArchetype::IonFrameless => ion_count += 1,
            ThemeArchetype::CharacterTactical => tac_count += 1,
            ThemeArchetype::AtmosphericGlass => atm_count += 1,
            ThemeArchetype::EditorialPaper => ed_count += 1,
        }
        let tp = theme.palette();
        let visuals = build_visuals_for(theme);
        for (m_idx, mode) in [MotionMode::Full, MotionMode::Reduced, MotionMode::Off]
            .into_iter()
            .enumerate()
        {
            let ctx = egui::Context::default();
            ensure_custom_font_families(&ctx);
            ctx.set_visuals(visuals.clone());
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(640.0, 480.0))),
                time: Some(0.1 + m_idx as f64 * 0.05),
                ..Default::default()
            };
            let out = ctx.run(raw, |ctx| {
                let id = egui::Id::new(("self_check_arch_motion", theme.code_num(), m_idx));
                let _p = oneshot_progress_with_mode(ctx, id, 0, ION_COMMIT_SEC, mode);
                let _r = oneshot_ring_progress_with_mode(ctx, id.with("ring"), 0, mode);
                egui::CentralPanel::default().show(ctx, |ui| {
                    block_card(ui, &tp, Some(tp.accent_primary), |ui| {
                        ui.label(bold_text(theme.display_name(), 14.0, tp.text_primary));
                        ui.label(mono_meta(theme.code_num(), 12.0, tp.text_secondary));
                    });
                });
            });
            if out.shapes.is_empty() {
                return (false, rendered_passes, ThemeId::COUNT);
            }
            rendered_passes += 1;
        }
    }

    let dec001_ok = p3r_cast_palette("glm")
        .is_some_and(|p| p.accent_primary == Color32::from_rgb(0x34, 0xE8, 0x9E));
    let lite = minimal_white_lite_palette();
    let lite_ok = lite.is_light && lite.glass_refraction == 0.0 && !lite.use_chamfer;
    let surface_styles_count = [
        SurfaceStyleOverride::Glass,
        SurfaceStyleOverride::LiquidGlass,
        SurfaceStyleOverride::Paper,
        SurfaceStyleOverride::Chamfer,
        SurfaceStyleOverride::Bookmark,
        SurfaceStyleOverride::DoubleRim,
        SurfaceStyleOverride::Solid,
        SurfaceStyleOverride::TacticalHud,
    ]
    .len();
    let counts_ok = ion_count == 4
        && tac_count == 4
        && atm_count == 3
        && ed_count == 5
        && (ion_count + tac_count + atm_count + ed_count) == ThemeId::COUNT
        && ThemeId::COUNT == 16
        && surface_styles_count == 8;

    (
        counts_ok && dec001_ok && lite_ok && rendered_passes == ThemeId::COUNT * 3,
        rendered_passes,
        ThemeId::COUNT,
    )
}

fn check_visuals_dark_luma(v: &egui::Visuals) -> bool {
    let surfaces_ok = [
        v.panel_fill,
        v.window_fill,
        v.faint_bg_color,
        v.extreme_bg_color,
        v.code_bg_color,
        v.selection.bg_fill,
        v.widgets.noninteractive.bg_fill,
        v.widgets.noninteractive.weak_bg_fill,
        v.widgets.inactive.bg_fill,
        v.widgets.inactive.weak_bg_fill,
        v.widgets.hovered.bg_fill,
        v.widgets.hovered.weak_bg_fill,
        v.widgets.active.bg_fill,
        v.widgets.open.bg_fill,
        v.widgets.open.weak_bg_fill,
    ]
    .iter()
    .all(|&c| perceived_luma(c) < 95.0);

    let text_ok = v
        .override_text_color
        .map(|c| perceived_luma(c) > 200.0)
        .unwrap_or(false);

    v.dark_mode && surfaces_ok && text_ok
}

fn check_visuals_light_contrast(v: &egui::Visuals) -> bool {
    let surfaces_ok = [
        v.panel_fill,
        v.window_fill,
        v.faint_bg_color,
        v.extreme_bg_color,
        v.code_bg_color,
        v.widgets.noninteractive.bg_fill,
        v.widgets.inactive.bg_fill,
    ]
    .iter()
    .all(|&c| perceived_luma(c) > 205.0);

    let Some(text) = v.override_text_color else {
        return false;
    };
    let text_dark = perceived_luma(text) < 60.0;
    let contrast_panel = wcag_contrast_ratio(text, v.panel_fill) >= 7.0;
    let contrast_window = wcag_contrast_ratio(text, v.window_fill) >= 7.0;
    !v.dark_mode && surfaces_ok && text_dark && contrast_panel && contrast_window
}

/// 无头全套运行时自检（供 `--self-check` 与自动化 QA 验收使用，不弹出窗口，绝不泄露用户目录）。
pub fn run_self_check(cfg: &LaunchConfig) -> SelfCheckReport {
    let mut checks = Vec::new();

    // 1. 一母多相十一曜旗舰主题构建 + 暗玻璃亮度红线 + 全套 WCAG 2.1 自动对比度门禁校验
    let visuals = build_dark_visuals();
    let v_astral = build_visuals_for(ThemeId::SpatialAstralStudy);
    let v_celadon = build_visuals_for(ThemeId::NeoCeladonEditorial);
    let v_monolith = build_visuals_for(ThemeId::ObsidianPrism);
    let v_whale = build_visuals_for(ThemeId::AbyssalBiolume);
    let v_sunlit = build_visuals_for(ThemeId::SunlitConservatory);
    let v_astrolabe = build_visuals_for(ThemeId::AstrolabeLattice);
    let v_dusk = build_visuals_for(ThemeId::GoldenDuskStudy);
    let v_starcat = build_visuals_for(ThemeId::GeminiStarcat);
    let v_p3r = build_visuals_for(ThemeId::P3rReload);
    let v_porcelain = build_visuals_for(ThemeId::HorizonPorcelain);
    let v_void = build_visuals_for(ThemeId::HorizonVoid);
    let v_endfield = build_visuals_for(ThemeId::EndfieldIndustrial);
    let v_ion = build_visuals_for(ThemeId::IonTide);
    let v_weave_day = build_visuals_for(ThemeId::WeaveLinenDay);
    let v_weave_night = build_visuals_for(ThemeId::WeaveIndigoNight);
    let wcag_res = verify_all_themes_wcag_compliance();
    let celadon_contrast = v_celadon
        .override_text_color
        .map(|t| wcag_contrast_ratio(t, v_celadon.panel_fill))
        .unwrap_or(0.0);
    let theme_ok = visuals.dark_mode
        && visuals.panel_fill == ThemeId::default().palette().surface_0
        && visuals.window_fill == ThemeId::default().palette().surface_1
        && ThemeId::ALL.len() == ThemeId::COUNT
        && check_visuals_dark_luma(&v_astral)
        && check_visuals_dark_luma(&v_monolith)
        && check_visuals_dark_luma(&v_whale)
        && check_visuals_dark_luma(&v_astrolabe)
        && check_visuals_dark_luma(&v_dusk)
        && check_visuals_dark_luma(&v_starcat)
        && check_visuals_dark_luma(&v_p3r)
        && check_visuals_dark_luma(&v_void)
        && check_visuals_dark_luma(&v_endfield)
        && check_visuals_dark_luma(&v_ion)
        && check_visuals_dark_luma(&v_weave_night)
        && check_visuals_light_contrast(&v_celadon)
        && check_visuals_light_contrast(&v_sunlit)
        && check_visuals_light_contrast(&v_porcelain)
        && check_visuals_light_contrast(&v_weave_day)
        && wcag_res.is_ok()
        && v_astral.panel_fill != v_whale.panel_fill
        && v_astral.panel_fill != v_monolith.panel_fill
        && v_monolith.panel_fill != v_whale.panel_fill
        && v_celadon.panel_fill != v_astral.panel_fill;
    checks.push(CheckEntry {
        name: "theme_build",
        ok: theme_ok,
        detail: match wcag_res {
            Ok(()) => format!(
                "{} flagship themes verified (default ION Moonlit Tide + Weave Linen/Indigo AAA + NeoCeladonEditorial {celadon_contrast:.1}:1 + P3R/Horizon), WCAG 2.1 gate PASS",
                ThemeId::COUNT
            ),
            Err(errs) => format!("WCAG 2.1 violations: {}", errs.join("; ")),
        },
    });

    // 2. 中文字体发现与 FontDefinitions 注册校验
    let (fonts, font_report) = build_cjk_font_definitions();
    let prop_has_cjk = fonts
        .families
        .get(&egui::FontFamily::Proportional)
        .map(|v| v.iter().any(|k| k == "system_cjk"))
        .unwrap_or(false);
    let mono_has_cjk = fonts
        .families
        .get(&egui::FontFamily::Monospace)
        .map(|v| v.iter().any(|k| k == "system_cjk"))
        .unwrap_or(false);
    let font_ok =
        !discover_cjk_font_paths().is_empty() && font_report.loaded && prop_has_cjk && mono_has_cjk;
    checks.push(CheckEntry {
        name: "font_discovery",
        ok: font_ok,
        detail: format!(
            "loaded={} font={} bytes={} candidates={}",
            font_report.loaded,
            font_report.font_name.as_deref().unwrap_or("none"),
            font_report.bytes,
            font_report.candidates_found
        ),
    });

    // 3. 目标 URL 安全校验（白名单回环 + 拒绝外网/凭据/非 http）
    let url_ok = validate_target_url("http://127.0.0.1:7310").is_ok()
        && validate_target_url("http://localhost:7310").is_ok()
        && validate_target_url("http://evil.example.com:7310").is_err()
        && validate_target_url("https://127.0.0.1:7310").is_err()
        && validate_target_url("http://user:pass@127.0.0.1:7310").is_err()
        && validate_target_url("file:///C:/Windows/win.ini").is_err();
    checks.push(CheckEntry {
        name: "url_security",
        ok: url_ok,
        detail: "loopback-only http policy verified".to_string(),
    });

    // 4. Live2D 动作状态机 + 摸头/发饰交互粒子 + 物理步进校验
    let mut l2d = Live2DState::default();
    let mut actions_ok = true;
    for act in Live2DAction::ALL {
        l2d.set_action(act);
        l2d.tick(0.016);
        if l2d.action != act {
            actions_ok = false;
        }
    }
    l2d.trigger_hotspot(HotspotZone::HeadPat, pos2(300.0, 200.0));
    let pat_particles = l2d.active_particle_count();
    let blush_after_pat = l2d.blush_alpha;
    l2d.trigger_hotspot(HotspotZone::HairpinButterfly, pos2(240.0, 230.0));
    let after_butterfly = l2d.active_particle_count();
    l2d.tick(0.05);
    let l2d_ok = actions_ok
        && pat_particles >= 10
        && blush_after_pat > 0.9
        && after_butterfly > pat_particles
        && l2d.pat_count == 1
        && l2d.butterfly_count == 1;
    checks.push(CheckEntry {
        name: "live2d_state_machine",
        ok: l2d_ok,
        detail: format!(
            "7 actions cycled, pat_particles={pat_particles}, total_particles={after_butterfly}"
        ),
    });

    // 5. 全部 6 大工作台真实 API JSON 模型反序列化校验
    let api_ok = verify_all_api_models_deserialize();
    checks.push(CheckEntry {
        name: "api_models_deserialize",
        ok: api_ok,
        detail: "health/status/harnesses/search/plugins/dualcore/federation contracts verified"
            .to_string(),
    });

    // 6. 宿主 connected vs installed 严格区分校验
    let host_ok = HostLinkState::classify(true, true) == HostLinkState::Connected
        && HostLinkState::classify(false, true) == HostLinkState::InstalledOnly
        && HostLinkState::classify(false, false) == HostLinkState::NotInstalled
        && HostLinkState::classify(false, true) != HostLinkState::Connected
        && check_text_no_tofu_symbols(HostLinkState::Connected.label_zh())
        && check_text_no_tofu_symbols(HostLinkState::InstalledOnly.label_zh())
        && check_text_no_tofu_symbols(HostLinkState::NotInstalled.label_zh());
    checks.push(CheckEntry {
        name: "host_connected_vs_installed",
        ok: host_ok,
        detail: "installed-only never misreported as connected".to_string(),
    });

    // 7. 本地立绘与背景资源发现（缺图也不报错）
    let assets = discover_assets(cfg.app_root.as_deref());
    let theme_a_assets = discover_theme_assets(cfg.app_root.as_deref(), ThemeId::AstralLiquidGlass);
    let theme_b_assets = discover_theme_assets(cfg.app_root.as_deref(), ThemeId::DeepSeekWhale);
    checks.push(CheckEntry {
        name: "asset_discovery",
        ok: true,
        detail: format!(
            "live2d_poses={} nebula_bg={} workshop_bg={}",
            assets.loaded_pose_count(),
            assets.nebula_bg.is_some(),
            assets.workshop_bg.is_some()
        ),
    });

    // 8. 零豆腐块矢量图标库（21 图标）与双主题深空暗色控件审计
    let shapes_drawn = verify_headless_ui_kit_render();
    let labels_clean = WorkspaceTab::ALL
        .iter()
        .all(|t| check_text_no_tofu_symbols(t.label_zh()))
        && CHROME_UI_LABELS
            .iter()
            .all(|s| check_text_no_tofu_symbols(s))
        && PANEL_UI_LABELS
            .iter()
            .all(|s| check_text_no_tofu_symbols(s))
        && GalaxyDimension::ALL
            .iter()
            .all(|d| check_text_no_tofu_symbols(d.short_zh()))
        && ThemeId::ALL.iter().all(|t| {
            check_text_no_tofu_symbols(t.display_name()) && check_text_no_tofu_symbols(t.subtitle())
        })
        && SettingsSubTab::ALL
            .iter()
            .all(|s| check_text_no_tofu_symbols(s.label_zh()))
        && TRAY_MENU_ITEMS
            .iter()
            .all(|(_, s, _)| check_text_no_tofu_symbols(s));
    let widgets_theme_ok = check_visuals_dark_luma(&v_astral)
        && check_visuals_dark_luma(&v_whale)
        && check_visuals_dark_luma(&v_monolith)
        && check_visuals_dark_luma(&v_starcat)
        && check_visuals_light_contrast(&v_celadon);
    checks.push(CheckEntry {
        name: "ui_kit_no_tofu_and_dark_widgets",
        ok: shapes_drawn > 0 && labels_clean && widgets_theme_ok,
        detail: format!(
            "icons={} quad_theme_shapes={} labels_clean={} themes_visuals_ok={}",
            IconKind::ALL.len(),
            shapes_drawn,
            labels_clean,
            widgets_theme_ok
        ),
    });

    // 9. 官方内置应用图标解码 + 全 7 大主工作台 & 4 设置子页双主题无头实渲染与零豆腐块审计
    let icon_opt = load_embedded_app_icon();
    let icon_ok = icon_opt
        .as_ref()
        .map(|ic| {
            ic.width > 0
                && ic.height > 0
                && ic.rgba.len() == (ic.width as usize) * (ic.height as usize) * 4
        })
        .unwrap_or(false);
    let (icon_w, icon_h) = icon_opt
        .as_ref()
        .map(|ic| (ic.width, ic.height))
        .unwrap_or((0, 0));
    let tabs_parity_ok = WorkspaceTab::ALL.len() == 7
        && WorkspaceTab::ALL
            .iter()
            .map(|t| t.label_zh())
            .collect::<Vec<_>>()
            == vec!["对话", "灵境", "记忆", "团队", "AuraBot", "插件", "设置"]
        && PluginsHubSubTab::ALL.len() == 4
        && SettingsSubTab::ALL.len() == 7;
    let ext_panels_clean = WorkspaceTab::ALL
        .iter()
        .chain(WorkspaceTab::PLUGIN_TABS.iter())
        .all(|t| check_text_no_tofu_symbols(t.label_zh()))
        && PluginsHubSubTab::ALL
            .iter()
            .all(|s| check_text_no_tofu_symbols(s.label_zh()))
        && SettingsSubTab::ALL
            .iter()
            .all(|s| check_text_no_tofu_symbols(s.label_zh()))
        && CHAT_PANEL_UI_LABELS
            .iter()
            .all(|s| check_text_no_tofu_symbols(s))
        && COMMAND_PALETTE_UI_LABELS
            .iter()
            .all(|s| check_text_no_tofu_symbols(s))
        && EVENTS_PANEL_UI_LABELS
            .iter()
            .all(|s| check_text_no_tofu_symbols(s))
        && AURABOT_STUDIO_UI_LABELS
            .iter()
            .all(|s| check_text_no_tofu_symbols(s))
        && SETTINGS_PANEL_UI_LABELS
            .iter()
            .all(|s| check_text_no_tofu_symbols(s))
        && THEME_CENTER_UI_LABELS
            .iter()
            .all(|s| check_text_no_tofu_symbols(s))
        && GITHUB_FEEDBACK_UI_LABELS
            .iter()
            .all(|s| check_text_no_tofu_symbols(s))
        && SOULRIG_STAGE_UI_LABELS
            .iter()
            .all(|s| check_text_no_tofu_symbols(s))
        && GOVERNANCE_UI_LABELS
            .iter()
            .all(|s| check_text_no_tofu_symbols(s))
        && PrimaryNavDomain::ALL
            .iter()
            .all(|d| check_text_no_tofu_symbols(d.label_zh()))
        && ToolsSubSection::ALL
            .iter()
            .all(|s| check_text_no_tofu_symbols(s.label_zh()) && check_text_no_tofu_symbols(s.subtitle_zh()));
    let headless_panels_ok = verify_headless_primary_panels_render(&cfg.base_url);
    checks.push(CheckEntry {
        name: "primary_app_icon_and_full_parity",
        ok: icon_ok && tabs_parity_ok && ext_panels_clean && headless_panels_ok,
        detail: format!(
            "icon={}x{} tabs={} plugins_hub_subtabs={} settings_subtabs={} ext_labels_clean={} dual_theme_headless_panels={}",
            icon_w,
            icon_h,
            WorkspaceTab::ALL.len(),
            PluginsHubSubTab::ALL.len(),
            SettingsSubTab::ALL.len(),
            ext_panels_clean,
            headless_panels_ok
        ),
    });

    // 10. 双世界主题资产探测 + Live2D 双世界切换/口型/主动记忆闭环自检
    let mut l2d_dual = Live2DState::default();
    l2d_dual.sync_theme(ThemeId::DeepSeekWhale);
    l2d_dual.drive_streaming_lip_sync(true, 0.85, 0.016);
    l2d_dual.trigger_proactive_memory(
        "自检记忆线索",
        "深海鲸歌主动回忆",
        Some("log:s1#seq=1".to_string()),
    );
    l2d_dual.tick(0.016);
    l2d_dual.sync_theme(ThemeId::AstralLiquidGlass);
    let dual_sm_ok =
        l2d_dual.active_theme == ThemeId::AstralLiquidGlass && l2d_dual.proactive_cue.is_some();
    checks.push(CheckEntry {
        name: "dual_theme_assets",
        ok: dual_sm_ok,
        detail: format!(
            "obsidian_poses={} obsidian_bg={} whale_poses={} whale_bg={} live2d_dual_ok={}",
            theme_a_assets.pose_count(),
            theme_a_assets.backdrop.is_some(),
            theme_b_assets.pose_count(),
            theme_b_assets.backdrop.is_some(),
            dual_sm_ok
        ),
    });

    // 11. 全 13 项 SoulRig v4 3D 动作编舞 + SurfCore #6 数据驱动 SkinInteractionManifest 命中自检
    let all_13_motions_ok = BUILTIN_MOTION_SPECS.len() == 13
        && BUILTIN_MOTION_SPECS.iter().all(|spec| {
            studio_rig::motion::find_builtin_motion(spec.id).is_some()
                && check_text_no_tofu_symbols(spec.full_zh)
                && check_text_no_tofu_symbols(spec.short_zh)
        });
    let manifest = SkinInteractionManifest::builtin_default();
    let manifest_roundtrip_ok = serde_json::to_string(&manifest)
        .ok()
        .and_then(|j| serde_json::from_str::<SkinInteractionManifest>(&j).ok())
        .map(|m| m.regions.len() == 4)
        .unwrap_or(false);
    let manifest_hits_ok = manifest
        .hit_test(0.66, 0.14)
        .is_some_and(|r| r.id == "hairpin_butterfly" && r.motion_id == "butterfly_twirl")
        && manifest
            .hit_test(0.42, 0.12)
            .is_some_and(|r| r.id == "head_pat" && r.motion_id == "shy_fidget")
        && manifest
            .hit_test(0.50, 0.27)
            .is_some_and(|r| r.id == "cheek_poke" && r.motion_id == "wink_playful")
        && manifest
            .hit_test(0.50, 0.50)
            .is_some_and(|r| r.id == "shoulder_tap" && r.motion_id == "wave_hello")
        && manifest.hit_test(0.02, 0.98).is_none();
    checks.push(CheckEntry {
        name: "skin_manifest_and_13_motions",
        ok: all_13_motions_ok && manifest_roundtrip_ok && manifest_hits_ok,
        detail: format!(
            "motions={} all_playable={} manifest_regions={} hit_test_ok={} json_roundtrip={}",
            BUILTIN_MOTION_SPECS.len(),
            all_13_motions_ok,
            manifest.regions.len(),
            manifest_hits_ok,
            manifest_roundtrip_ok
        ),
    });

    // 11. 激进方案 B 3 域灵动岛 + 工具 4 子区 + ION 04 三态渲染契约校验
    let plan_b_ok = PrimaryNavDomain::ALL
        .iter()
        .map(|d| d.label_zh())
        .collect::<Vec<_>>()
        == vec!["工作台", "记忆", "工具"]
        && ToolsSubSection::ALL
            .iter()
            .map(|s| s.label_zh())
            .collect::<Vec<_>>()
            == vec!["自动化", "协作", "扩展", "治理"];
    let ion_contract_ok = !crate::ion::is_focus_solid_canvas(crate::ion::IonWindowMode::Home)
        && !crate::ion::is_focus_solid_canvas(crate::ion::IonWindowMode::Together)
        && crate::ion::is_focus_solid_canvas(crate::ion::IonWindowMode::Focus)
        && (crate::ion::backdrop_opacity_for_mode(crate::ion::IonWindowMode::Home) - 1.0).abs()
            < 1e-6
        && (crate::ion::backdrop_opacity_for_mode(crate::ion::IonWindowMode::Together) - 0.72).abs()
            < 1e-6
        && (crate::ion::backdrop_opacity_for_mode(crate::ion::IonWindowMode::Focus) - 0.0).abs()
            < 1e-6
        && crate::ion::panel_surface_alpha_for_mode(crate::ion::IonWindowMode::Home, true) == 198
        && crate::ion::panel_surface_alpha_for_mode(crate::ion::IonWindowMode::Home, false) == 224
        && crate::ion::panel_surface_alpha_for_mode(crate::ion::IonWindowMode::Together, true)
            == 222
        && crate::ion::panel_surface_alpha_for_mode(crate::ion::IonWindowMode::Together, false)
            == 240
        && crate::ion::panel_surface_alpha_for_mode(crate::ion::IonWindowMode::Focus, true) == 255
        && crate::ion::panel_surface_alpha_for_mode(crate::ion::IonWindowMode::Focus, false) == 255;
    checks.push(CheckEntry {
        name: "plan_b_shell_and_ion_three_state_contract",
        ok: plan_b_ok && ion_contract_ok,
        detail: format!(
            "plan_b_domains={} tools_sections={} ion_contract_ok={}",
            PrimaryNavDomain::ALL.len(),
            ToolsSubSection::ALL.len(),
            ion_contract_ok
        ),
    });

    // 13. 144Hz P95/P99 (<= 6.944ms) 剖析预算与连续 10s 0Hz 空载零唤醒自检（真机 OpenGL trace 另由 QA 清单签收）
    let sched_audit = crate::frame_scheduler::run_idle_10s_zero_wakeups_audit();
    let prof_audit = crate::frame_profiler::run_144hz_budget_self_audit();
    let motion_10s_0hz_ok = verify_headless_motion_v3_10s_idle_0hz();
    checks.push(CheckEntry {
        name: "frame_budget_144hz_and_0hz_idle",
        ok: sched_audit.ok && prof_audit.ok && motion_10s_0hz_ok,
        detail: format!(
            "budget_ms={:.3} sched_10s_0hz_ok={} prof_144hz_ok={} motion_10s_0hz_ok={} violations={} (hardware_gl_trace: pending_qa)",
            prof_audit.budget_ms,
            sched_audit.ok,
            prof_audit.ok,
            motion_10s_0hz_ok,
            sched_audit.idle_wakeup_violations
        ),
    });

    // 14. 16 主题 × 4 家族 Archetype × 3 动效降级档位 (Full/Reduced/Off) + LowPowerLite + DEC-001 无头验证
    let (arch_ok, arch_passes, theme_count) = verify_headless_16_themes_archetypes_and_motion_modes();
    checks.push(CheckEntry {
        name: "theme_archetypes_and_motion_modes",
        ok: arch_ok,
        detail: format!(
            "themes={} passes={} archetypes=4(4+4+3+5) surface_styles=8 motion_modes=3+LowPowerLite dec001_glm=#34E89E",
            theme_count,
            arch_passes
        ),
    });

        // 15. Hidden viewport repaint/CPU guard regression (prevents eframe ControlFlow::Poll spin)
        let hidden_guard_ok = verify_hidden_viewport_repaint_cpu_guard();
        checks.push(CheckEntry {
            name: "hidden_viewport_repaint_cpu_guard",
            ok: hidden_guard_ok,
            detail: format!(
                "hidden_interval_none=true request_repaint_gated=true ok={hidden_guard_ok}"
            ),
        });

        let all_ok = checks.iter().all(|c| c.ok);
    SelfCheckReport {
        ok: all_ok,
        service: "agent-soul-native-desktop",
        version: APP_VERSION,
        renderer: "egui-glow-opengl",
        checks,
        font_loaded: font_report.loaded,
        font_name: font_report.font_name,
        font_candidates: font_report.candidates_found,
        live2d_assets_found: assets.loaded_pose_count(),
        nebula_bg_found: assets.nebula_bg.is_some(),
        workshop_bg_found: assets.workshop_bg.is_some(),
        theme_a_poses: theme_a_assets.pose_count(),
        theme_a_backdrop_found: theme_a_assets.backdrop.is_some(),
        theme_b_poses: theme_b_assets.pose_count(),
        theme_b_backdrop_found: theme_b_assets.backdrop.is_some(),
        target_url: cfg.base_url.clone(),
    }
}

pub fn verify_all_api_models_deserialize() -> bool {
    let health_json = r#"{"ok":true,"service":"agent-soul-core","version":"1.5.0","pid":1234,"port":7310,"kernel":{"available":true,"ready":true,"pid":5678,"port":55123,"rssMb":14.2,"sessions":42,"rows":10800},"aurabot":{"state":"mounted","ready":true},"llmReady":true,"llmUsable":true,"model":"deepseek-chat","protocol":"openai","keySource":"dpapi:deepseek-official","sessions":42,"control":{"ok":true,"hostCount":1,"hosts":[]},"dataDirTail":"agent-soul/data"}"#;
    let status_json = r#"{"at":"2026-12-02T00:00:00Z","tookMs":45,"core":{"pid":1234,"uptimeSec":300,"rssMB":88},"watermarks":{"lead":{"ok":true,"pct":42.5},"active":{"ok":true,"count":2},"mirror":{"ok":true,"pct":12.1}},"layers":{"echo":{"key":"echo","name":"ECHO","level":"ok","items":[{"label":"会话容器","value":42,"unit":"个"}]}}}"#;
    let harnesses_json = r#"{"ok":true,"total":5,"installedCount":2,"connectedCount":1,"harnesses":[{"id":"dsh","name":"DeepSeek Harness","installed":true,"connected":true},{"id":"antigravity","name":"Antigravity","installed":true,"connected":false}]}"#;
    let search_json = r#"{"ok":true,"query":"soul","engine":"rust","tookMs":4,"hits":[{"sessionId":"s1","seq":7,"snippet":"hello soul world"}]}"#;
    let plugins_json = r#"{"ok":true,"total":3,"active":3,"disabled":0,"faulted":0,"dynamicTools":5,"dynamicMcpTools":1,"dynamicRoutes":3,"plugins":[{"id":"peer-watchdog","name":"双核互备自愈看护","version":"1.0.0","enabled":true,"status":"active","rev":2,"counts":{"tools":3,"mcpTools":1,"routes":3},"tools":["peer_probe"],"mcpTools":["soul_peer_status"],"routes":[{"method":"GET","pattern":"/api/p/peer-watchdog/ui"}]}],"snapshots":[{"id":"snap-1","reason":"manual"}]}"#;
    let dualcore_json = r#"{"ok":true,"plugin":"peer-watchdog","hostMutationPolicy":"read-only-proposal","peers":{"dsh":{"id":"dsh","name":"DSH","state":"healthy","failThreshold":3,"consecutiveFailures":0,"lastLatencyMs":12}}}"#;
    let fed_json = r#"{"ok":true,"total":2,"peers":[{"id":"dsh","platform":"dsh","label":"DSH","status":"online","transport":"ws-push","unreadCount":1},{"id":"antigravity","platform":"antigravity","label":"Antigravity","status":"standby","transport":"mcp-inbox","unreadCount":0}]}"#;

    let h: Result<HealthResponse, _> = serde_json::from_str(health_json);
    let st: Result<StatusResponse, _> = serde_json::from_str(status_json);
    let hr: Result<HarnessesResponse, _> = serde_json::from_str(harnesses_json);
    let sr: Result<SearchResponse, _> = serde_json::from_str(search_json);
    let pl: Result<PluginsViewResponse, _> = serde_json::from_str(plugins_json);
    let dc: Result<DualCoreStatusResponse, _> = serde_json::from_str(dualcore_json);
    let fd: Result<FederationPeersResponse, _> = serde_json::from_str(fed_json);

    matches!(
        (h, st, hr, sr, pl, dc, fd),
        (Ok(h), Ok(st), Ok(hr), Ok(sr), Ok(pl), Ok(dc), Ok(fd))
            if h.ok
                && st.layers.contains_key("echo")
                && hr.connected_count == 1
                && hr.installed_count == 2
                && sr.hits.len() == 1
                && pl.plugins.len() == 1
                && pl.plugins[0].routes.len() == 1
                && pl.plugins[0].routes[0].pattern == "/api/p/peer-watchdog/ui"
                && pl.plugins[0].tools.len() == 1
                && pl.plugins[0].mcp_tools.len() == 1
                && dc.peer_list().len() == 1
                && fd.peers.len() == 2
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{DshTurboStatusResponse, HarnessHostItem, StatusLayerItem};
    use serde_json::json;

    #[test]
    fn test_01_url_security_allows_loopback() {
        assert_eq!(
            validate_target_url("http://127.0.0.1:7310").unwrap(),
            "http://127.0.0.1:7310"
        );
        assert_eq!(
            validate_target_url("http://localhost:7310").unwrap(),
            "http://localhost:7310"
        );
        assert_eq!(
            validate_target_url("http://[::1]:7310").unwrap(),
            "http://[::1]:7310"
        );
    }

    #[test]
    fn test_02_url_security_rejects_non_loopback_and_schemes() {
        assert!(validate_target_url("http://example.com:7310").is_err());
        assert!(validate_target_url("http://192.168.1.10:7310").is_err());
        assert!(validate_target_url("https://127.0.0.1:7310").is_err());
        assert!(validate_target_url("file:///C:/Windows/system.ini").is_err());
        assert!(validate_target_url("http://admin:secret@127.0.0.1:7310").is_err());
        assert!(validate_target_url("http://127.0.0.1:7310\r\nX-Inject: 1").is_err());
    }

    #[test]
    fn test_03_cli_and_env_parsing_precedence() {
        let args = vec![
            "AgentSoulNative.exe".to_string(),
            "--port".to_string(),
            "7399".to_string(),
            "--token".to_string(),
            "cli-tok".to_string(),
            "--self-check".to_string(),
            "--no-autostart".to_string(),
        ];
        let cfg = LaunchConfig::parse_from(&args, |k| match k {
            "AGENT_SOUL_PORT" => Some("7311".to_string()),
            "AGENT_SOUL_TOKEN" => Some("env-tok".to_string()),
            _ => None,
        })
        .unwrap();
        assert_eq!(cfg.port, 7399);
        assert_eq!(cfg.token.as_deref(), Some("cli-tok"));
        assert!(cfg.self_check);
        assert!(!cfg.auto_start_core);
    }

    #[test]
    fn test_04_theme_palette_exact_match() {
        let _theme_guard = crate::theme::TEST_GLOBAL_THEME_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let v = build_dark_visuals();
        assert!(v.dark_mode);
        assert_eq!(v.panel_fill, egui::Color32::from_rgb(0x04, 0x0D, 0x22));
        assert_eq!(v.window_fill, egui::Color32::from_rgb(0x0A, 0x1C, 0x36));
        let whale = build_visuals_for(ThemeId::AbyssalBiolume);
        assert_eq!(whale.panel_fill, egui::Color32::from_rgb(0x04, 0x0D, 0x16));
        assert_eq!(whale.window_fill, egui::Color32::from_rgb(0x08, 0x17, 0x26));
        let v_astral = build_visuals_for(ThemeId::SpatialAstralStudy);
        assert_eq!(
            v_astral.panel_fill,
            egui::Color32::from_rgb(0x07, 0x0B, 0x14)
        );
        assert_eq!(
            v_astral.window_fill,
            egui::Color32::from_rgb(0x0C, 0x12, 0x20)
        );
        assert!(verify_all_themes_wcag_compliance().is_ok());
        assert_eq!(
            palette::NEON_CYAN,
            egui::Color32::from_rgb(0x3D, 0xD9, 0xB3)
        );
        assert_eq!(palette::ICE_BLUE, egui::Color32::from_rgb(0x76, 0xA9, 0xFA));
        assert_eq!(palette::VIOLET, egui::Color32::from_rgb(0xA7, 0x8B, 0xFA));
        let ctx = egui::Context::default();
        crate::theme::apply_theme(&ctx);
    }

    #[test]
    fn test_05_cjk_font_discovery_and_registration() {
        let paths = discover_cjk_font_paths();
        assert!(
            !paths.is_empty(),
            "Windows 系统应至少探测到一个中文字体 (msyh/simhei/simsun)"
        );
        let (defs, rep) = build_cjk_font_definitions();
        assert!(rep.loaded);
        assert!(rep.bytes > 16 * 1024);
        assert!(defs
            .families
            .get(&egui::FontFamily::Proportional)
            .unwrap()
            .contains(&"system_cjk".to_string()));
        assert!(defs
            .families
            .get(&egui::FontFamily::Monospace)
            .unwrap()
            .contains(&"system_cjk".to_string()));
    }

    #[test]
    fn test_06_live2d_action_switching_and_smooth_blend() {
        let mut st = Live2DState::default();
        assert_eq!(st.action, Live2DAction::Idle);
        st.set_action(Live2DAction::Happy);
        assert_eq!(st.action, Live2DAction::Happy);
        assert_eq!(st.prev_action, Live2DAction::Idle);
        assert_eq!(st.action_blend, 0.0);
        for _ in 0..30 {
            st.tick(0.02);
        }
        assert!(st.action_blend >= 0.99);
    }

    #[test]
    fn test_07_live2d_hotspots_pat_and_hairpin_butterfly() {
        assert_eq!(
            Live2DState::hit_test_hotspot(0.50, 0.14),
            Some(HotspotZone::HeadPat)
        );
        assert_eq!(
            Live2DState::hit_test_hotspot(0.28, 0.24),
            Some(HotspotZone::HairpinButterfly)
        );
        assert_eq!(
            Live2DState::hit_test_hotspot(0.50, 0.60),
            Some(HotspotZone::Body)
        );
        assert_eq!(Live2DState::hit_test_hotspot(0.02, 0.50), None);

        let mut st = Live2DState::default();
        st.trigger_hotspot(HotspotZone::HeadPat, pos2(100.0, 100.0));
        assert_eq!(st.pat_count, 1);
        assert!(st.blush_alpha > 0.95);
        assert!(st.active_particle_count() >= 10);

        let before = st.active_particle_count();
        st.trigger_hotspot(HotspotZone::HairpinButterfly, pos2(80.0, 120.0));
        assert_eq!(st.butterfly_count, 1);
        assert_eq!(st.action, Live2DAction::Butterfly);
        assert!(st.active_particle_count() > before);
    }

    #[test]
    fn test_08_host_connected_vs_installed_strict_distinction() {
        let dsh = HarnessHostItem {
            id: "dsh".into(),
            name: "DeepSeek Harness".into(),
            installed: true,
            connected: true,
            ..Default::default()
        };
        let agy = HarnessHostItem {
            id: "antigravity".into(),
            name: "Antigravity".into(),
            installed: true,
            connected: false,
            ..Default::default()
        };
        let zcode = HarnessHostItem {
            id: "zcode".into(),
            name: "ZCode".into(),
            installed: false,
            connected: false,
            ..Default::default()
        };
        assert_eq!(dsh.link_state(), HostLinkState::Connected);
        assert_eq!(agy.link_state(), HostLinkState::InstalledOnly);
        assert_eq!(zcode.link_state(), HostLinkState::NotInstalled);
        assert_ne!(agy.link_state(), HostLinkState::Connected);
    }

    #[test]
    fn test_09_all_api_models_deserialize() {
        assert!(verify_all_api_models_deserialize());
    }

    #[test]
    fn test_10_status_item_na_never_displays_zero() {
        let na_item = StatusLayerItem {
            label: "索引缓存".into(),
            value: json!(null),
            unit: "MB".into(),
            na: true,
            why: Some("文件不存在".into()),
            sub: None,
        };
        assert_eq!(na_item.display_value(), "无读数");

        let real_zero = StatusLayerItem {
            label: "故障数".into(),
            value: json!(0),
            unit: "个".into(),
            na: false,
            why: None,
            sub: None,
        };
        assert_eq!(real_zero.display_value(), "0 个");
    }

    #[test]
    fn test_11_dualcore_supports_map_and_array_peers() {
        let map_json = r#"{"ok":true,"peers":{"dsh":{"state":"circuit-open","rescueNeeded":true,"consecutiveFailures":5}}}"#;
        let dc_map: DualCoreStatusResponse = serde_json::from_str(map_json).unwrap();
        let list = dc_map.peer_list();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, "dsh");
        assert_eq!(list[0].state, "circuit-open");
        assert!(list[0].rescue_needed);

        let arr_json = r#"{"ok":true,"peers":[{"id":"dsh","state":"healthy","lastLatencyMs":8}]}"#;
        let dc_arr: DualCoreStatusResponse = serde_json::from_str(arr_json).unwrap();
        assert_eq!(dc_arr.peer_list().len(), 1);
        assert_eq!(dc_arr.peer_list()[0].last_latency_ms, Some(8));
    }

    #[test]
    fn test_12_dsh_turbo_and_self_check_report_ok() {
        let _theme_guard = crate::theme::TEST_GLOBAL_THEME_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let turbo_json = r#"{"ok":true,"running":true,"kernelReady":true,"listenPort":3081,"upstreamUrl":"http://127.0.0.1:3080","cacheHits":42,"proxiedRequests":100}"#;
        let turbo: DshTurboStatusResponse = serde_json::from_str(turbo_json).unwrap();
        assert!(turbo.running && turbo.kernel_ready && turbo.listen_port == 3081);

        let args = vec!["AgentSoulNative.exe".into(), "--self-check".into()];
        let cfg = LaunchConfig::parse_from(&args, |_| None).unwrap();
        let report = run_self_check(&cfg);
        assert!(report.ok, "self-check 应全部通过: {:?}", report.checks);
        let serialized = serde_json::to_string(&report).unwrap();
        assert!(serialized.contains("\"ok\":true"));
    }

    #[test]
    fn test_13_ui_kit_icons_and_no_tofu_labels() {
        let _theme_guard = crate::theme::TEST_GLOBAL_THEME_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        // 1. 全部 27 种矢量图标与核心玻璃组件在 4 套主题下均可无头渲染，无 panic 且产出图元
        assert_eq!(IconKind::ALL.len(), 27);
        let shapes = verify_headless_ui_kit_render();
        assert!(shapes > 0, "无头渲染 27 种矢量图标与玻璃组件应生成有效图元");

        // 2. 易乱码 Unicode / Emoji 必须全部被拦截
        for bad in [
            "✦ AgentSoul",
            "⌕ ECHO 检索",
            "🛡 Harness / 双核",
            "🦋 灵境 Live2D",
            "🌌 星系视图",
            "↻ 同步实时遥测",
            "⇄ 切换",
            "♥ 体征与宿主",
            "⚡ 插件工坊",
            "✧ 装饰",
            "🔍 搜索",
            "📸 快照",
        ] {
            assert!(
                !check_text_no_tofu_symbols(bad),
                "应拦截易乱码豆腐块文本: {bad}"
            );
        }

        // 3. 主导航、Chrome 按钮、底部六层胶囊文本必须 100% 洁净无豆腐块风险
        for tab in WorkspaceTab::ALL {
            assert!(
                check_text_no_tofu_symbols(tab.label_zh()),
                "工作台导航标签含高风险符号: {}",
                tab.label_zh()
            );
        }
        for label in CHROME_UI_LABELS {
            assert!(
                check_text_no_tofu_symbols(label),
                "Chrome 文案含高风险符号: {label}"
            );
        }
        for dim in GalaxyDimension::ALL {
            assert!(
                check_text_no_tofu_symbols(dim.short_zh()),
                "六层胶囊标签含高风险符号: {}",
                dim.short_zh()
            );
        }
    }

    #[test]
    fn test_14_glass_theme_no_white_widgets() {
        let _theme_guard = crate::theme::TEST_GLOBAL_THEME_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        assert_eq!(ThemeId::ALL.len(), ThemeId::COUNT);
        for theme in ThemeId::ALL {
            let v = build_visuals_for(theme);
            if theme.is_light() {
                assert!(
                    !v.dark_mode,
                    "浅色主题 {:?} 必须启用 Visuals::light()",
                    theme
                );
                let light_surfaces: [(&str, Color32); 5] = [
                    ("panel_fill", v.panel_fill),
                    ("window_fill", v.window_fill),
                    ("faint_bg_color", v.faint_bg_color),
                    ("extreme_bg_color", v.extreme_bg_color),
                    ("code_bg_color", v.code_bg_color),
                ];
                for (name, col) in light_surfaces {
                    let luma = perceived_luma(col);
                    assert!(
                        luma > 205.0,
                        "浅色宣纸主题 {:?} 表面 {name} ({col:?}) 亮度 {luma:.1} 过暗",
                        theme
                    );
                }
                let primary_text = v.override_text_color.expect("浅色主题应设置墨色主文本");
                assert!(
                    perceived_luma(primary_text) < 60.0,
                    "浅色主题 {:?} 主文字色应为高对比深墨色",
                    theme
                );
                let ratio_panel = wcag_contrast_ratio(primary_text, v.panel_fill);
                let ratio_window = wcag_contrast_ratio(primary_text, v.window_fill);
                assert!(
                    ratio_panel >= 7.0 && ratio_window >= 7.0,
                    "浅色主题 {:?} WCAG 对比度不足 7:1 (panel={ratio_panel:.2}, window={ratio_window:.2})",
                    theme
                );
            } else {
                assert!(v.dark_mode, "深色主题 {:?} 必须为深色模式", theme);

                let dark_surfaces: [(&str, Color32); 15] = [
                    ("panel_fill", v.panel_fill),
                    ("window_fill", v.window_fill),
                    ("faint_bg_color", v.faint_bg_color),
                    ("extreme_bg_color", v.extreme_bg_color),
                    ("code_bg_color", v.code_bg_color),
                    ("selection.bg_fill", v.selection.bg_fill),
                    ("noninteractive.bg_fill", v.widgets.noninteractive.bg_fill),
                    (
                        "noninteractive.weak_bg_fill",
                        v.widgets.noninteractive.weak_bg_fill,
                    ),
                    ("inactive.bg_fill", v.widgets.inactive.bg_fill),
                    ("inactive.weak_bg_fill", v.widgets.inactive.weak_bg_fill),
                    ("hovered.bg_fill", v.widgets.hovered.bg_fill),
                    ("hovered.weak_bg_fill", v.widgets.hovered.weak_bg_fill),
                    ("active.bg_fill", v.widgets.active.bg_fill),
                    ("open.bg_fill", v.widgets.open.bg_fill),
                    ("open.weak_bg_fill", v.widgets.open.weak_bg_fill),
                ];

                for (name, col) in dark_surfaces {
                    let luma = perceived_luma(col);
                    assert!(
                        luma < 95.0,
                        "主题 {:?} 控件底色 {name} ({col:?}) 亮度 {luma:.1} 过高，必须处于深空暗色域，禁止白底/亮灰控件",
                        theme
                    );
                }

                let primary_text = v.override_text_color.expect("应设置高对比主文本色");
                assert!(
                    perceived_luma(primary_text) > 200.0,
                    "主题 {:?} 深空暗玻璃下主文字色亮度应高于 200",
                    theme
                );
            }
        }
    }

    #[test]
    fn test_15_v150_echo_ledger_hmm_models_deserialize() {
        use crate::models::{
            EchoGraphResponse, EchoOpenResponse, EchoSearchResponse, HmmActionResponse,
            HmmObserveResponse, HmmStateResponse, LedgerAppendResponse, LedgerListResponse,
            LedgerStatsResponse, LedgerTraceResponse,
        };

        let echo_search_json = r#"{
            "ok": true,
            "engine": "echo-fts",
            "query": "星系",
            "surface": "both",
            "scanPath": "fts5-words+summaries",
            "workerOffloaded": true,
            "counts": {"total": 2, "words": 1, "summaries": 1, "candidates": 18, "scanned": 18},
            "results": [
                {"surface": "words", "ptr": "log:demo-s1#seq=12", "session": "demo-s1", "seq": 12, "t": "2026-12-03T01:00:00Z", "role": "user", "snippet": "星系观测视角升级", "score": 0.92},
                {"surface": "summaries", "ptr": "idx:cmp-01", "cmpId": "cmp-01", "t": "2026-12-03T01:05:00Z", "snippet": "摘要记录", "score": 0.85}
            ],
            "ms": 34
        }"#;
        let es: EchoSearchResponse = serde_json::from_str(echo_search_json).unwrap();
        assert!(es.ok && es.worker_offloaded == Some(true) && es.results.len() == 2);
        assert_eq!(es.counts.as_ref().unwrap().words, 1);

        let echo_graph_json = r#"{
            "ok": true,
            "engine": "echo-graph",
            "graphReady": true,
            "graphNodes": 4820,
            "results": [
                {"nodeId": "w:101", "ptr": "log:demo-s1#seq=12", "score": 1.12, "snippet": "图联想片段", "ephemeralWeight": 0.44, "fromSeed": false, "edgeKind": "cooccur"}
            ],
            "ms": 48
        }"#;
        let eg: EchoGraphResponse = serde_json::from_str(echo_graph_json).unwrap();
        assert!(eg.ok && eg.graph_ready && eg.graph_nodes == 4820);
        assert_eq!(eg.results[0].ephemeral_weight, Some(0.44));

        let echo_open_json = r#"{
            "ok": true,
            "kind": "word",
            "ptr": "log:demo-s1#seq=12",
            "word": {"text": "完整一手原文", "session": "demo-s1", "seq": 12, "t": "2026-12-03T01:00:00Z", "role": "user"},
            "context": {
                "before": [{"ptr": "log:demo-s1#seq=11", "seq": 11, "role": "assistant", "snippet": "前一句"}],
                "after": [{"ptr": "log:demo-s1#seq=13", "seq": 13, "role": "assistant", "snippet": "后一句"}]
            }
        }"#;
        let eo: EchoOpenResponse = serde_json::from_str(echo_open_json).unwrap();
        assert!(eo.ok && eo.word.as_ref().unwrap().text == "完整一手原文");
        assert_eq!(eo.context.as_ref().unwrap().before.len(), 1);
        assert_eq!(eo.context.as_ref().unwrap().after.len(), 1);

        let ledger_stats_json = r#"{
            "ok": true,
            "backend": "sqlite",
            "total": 823,
            "liveCount": 14,
            "importedCount": 809,
            "byType": {"fact": 320, "gain": 120, "shelved": 45, "loss": 30, "lead": 12, "promise": 18, "container": 200, "persona": 78},
            "first": "2026-01-01T00:00:00+08:00",
            "last": "2026-12-03T01:00:00+08:00",
            "batches": 2,
            "readonly": false
        }"#;
        let ls: LedgerStatsResponse = serde_json::from_str(ledger_stats_json).unwrap();
        assert!(ls.ok && ls.total == 823 && ls.live_count == 14 && ls.imported_count == 809);

        // 同时验证后端真实 `rows` 字段和 `items` 别名均可宽容反序列化
        let ledger_list_rows = r#"{"ok":true,"rows":[{"rowId":823,"type":"fact","t":"2026-12-03T01:00:00+08:00","text":"SQLite 真源验证","ref":"墨:1","imported":false}],"total":823}"#;
        let ll1: LedgerListResponse = serde_json::from_str(ledger_list_rows).unwrap();
        assert!(ll1.ok && ll1.items.len() == 1 && ll1.items[0].row_id == 823);
        assert_eq!(ll1.items[0].source_label(), "本机实时");

        let ledger_list_items = r#"{"ok":true,"items":[{"rowId":10,"type":"gain","text":"示例","source":"imported"}],"total":823}"#;
        let ll2: LedgerListResponse = serde_json::from_str(ledger_list_items).unwrap();
        assert_eq!(ll2.items[0].source_label(), "imported");

        let reject_ref = r#"{"ok":false,"code":"INVALID_REF","message":"非法 ref 门牌格式"}"#;
        let ar1: LedgerAppendResponse = serde_json::from_str(reject_ref).unwrap();
        assert!(!ar1.ok && ar1.code.as_deref() == Some("INVALID_REF"));

        let reject_promise =
            r#"{"ok":false,"code":"PROMISE_HUMAN_REQUIRED","message":"写入 promise 必须人工确认"}"#;
        let ar2: LedgerAppendResponse = serde_json::from_str(reject_promise).unwrap();
        assert!(!ar2.ok && ar2.code.as_deref() == Some("PROMISE_HUMAN_REQUIRED"));

        let trace_json = r#"{"ok":true,"traced":true,"targetKind":"echo-word","ref":"log:demo-s1#seq=12","text":"溯源命中文本"}"#;
        let tr: LedgerTraceResponse = serde_json::from_str(trace_json).unwrap();
        assert!(tr.ok && tr.traced && tr.best_text() == Some("溯源命中文本"));

        let hmm_state_json = r#"{
            "ok": true,
            "sessions": [{"sessionId": "desktop-live", "turn": 3, "activeNodeCount": 14, "lastPushedPtr": "log:demo-s1#seq=12"}],
            "config": {"pushThreshold": 0.72, "minTurnsForPush": 2}
        }"#;
        let hs: HmmStateResponse = serde_json::from_str(hmm_state_json).unwrap();
        assert!(hs.ok && hs.sessions.len() == 1);

        let hmm_obs_json = r#"{
            "ok": true,
            "sessionId": "desktop-live",
            "turn": 2,
            "topicShifted": false,
            "topicSimilarity": 0.68,
            "reclaimedCount": 1,
            "activeNodeCount": 9,
            "graphReady": true,
            "pushed": {
                "ptr": "log:demo-s1#seq=12",
                "nodeId": "w:101",
                "ephemeralWeight": 0.84,
                "turnsAccumulated": 2,
                "snippet": "聚焦推送片段",
                "reasoningTrace": [
                    {"turn": 1, "nodeId": "w:99", "kind": "seed", "delta": 0.36, "terms": ["星系"]},
                    {"turn": 2, "nodeId": "w:101", "kind": "spread-1hop", "viaEdge": "adjacent", "edgeWeight": 0.9, "delta": 0.48}
                ]
            },
            "topCandidates": [{"nodeId": "w:101", "ptr": "log:demo-s1#seq=12", "ephemeralWeight": 0.84, "turnsAccumulated": 2}]
        }"#;
        let ho: HmmObserveResponse = serde_json::from_str(hmm_obs_json).unwrap();
        assert!(
            ho.ok && !ho.topic_shifted && (ho.continuity - 0.68).abs() < 1e-6 && ho.reclaimed == 1
        );
        let pushed = ho.pushed.as_ref().unwrap();
        assert_eq!(pushed.reasoning_trace.len(), 2);

        let ack_json = r#"{"ok":true,"acknowledged":true,"updated":1,"ptr":"log:demo-s1#seq=12"}"#;
        let ha: HmmActionResponse = serde_json::from_str(ack_json).unwrap();
        assert!(ha.ok && ha.acknowledged == Some(true) && ha.updated == Some(1));
    }

    #[test]
    fn test_16_panels_zero_tofu_and_headless_render() {
        let _theme_guard = crate::theme::TEST_GLOBAL_THEME_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        use crate::api::{ApiHub, EchoSurface, SearchMode};
        use crate::panels::{
            render_dualcore_panel, render_echo_panel, render_federation_panel,
            render_plugins_panel, render_vital_panel, EchoSubTab, PanelsState, PANEL_UI_LABELS,
        };

        // 1. 五大工作台所有静态标签、子页名、引擎名必须 100% 洁净零豆腐块风险
        for label in PANEL_UI_LABELS {
            assert!(
                check_text_no_tofu_symbols(label),
                "panels.rs 标签含高风险易乱码符号: {label}"
            );
        }
        for sub in EchoSubTab::ALL {
            assert!(
                check_text_no_tofu_symbols(sub.label_zh()),
                "ECHO 子页标签含高风险符号: {}",
                sub.label_zh()
            );
        }
        for m in SearchMode::ALL {
            assert!(
                check_text_no_tofu_symbols(m.label_zh()),
                "检索模式标签含高风险符号: {}",
                m.label_zh()
            );
        }
        for sf in EchoSurface::ALL {
            assert!(
                check_text_no_tofu_symbols(sf.label_zh()),
                "检索面标签含高风险符号: {}",
                sf.label_zh()
            );
        }

        // 2. 源码级零豆腐块断言：兼容单文件 panels.rs 或模块化 panels/**/*.rs，所有代码（不含注释与 #[cfg(test)]）严禁出现禁用 Emoji / 箭头符号
        fn collect_panel_rs_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            if let Ok(entries) = std::fs::read_dir(dir) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if p.is_dir() {
                        collect_panel_rs_files(&p, out);
                    } else if p.extension().and_then(|e| e.to_str()) == Some("rs") {
                        out.push(p);
                    }
                }
            }
        }
        let src_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut panel_files = Vec::new();
        let single_panels = src_root.join("panels.rs");
        if single_panels.is_file() {
            panel_files.push(single_panels);
        }
        let panels_dir = src_root.join("panels");
        if panels_dir.is_dir() {
            collect_panel_rs_files(&panels_dir, &mut panel_files);
        }
        assert!(
            !panel_files.is_empty(),
            "应定位到 panels.rs 或 panels/**/*.rs 源文件"
        );
        for path in panel_files {
            if path.file_name().and_then(|n| n.to_str()) == Some("tests.rs") {
                continue;
            }
            let src = std::fs::read_to_string(&path).unwrap();
            let business_src = src.split("#[cfg(test)]").next().unwrap_or(&src);
            for (line_no, line) in business_src.lines().enumerate() {
                let trimmed = line.trim();
                if trimmed.starts_with("//") {
                    continue;
                }
                assert!(
                    check_text_no_tofu_symbols(line),
                    "{} 第 {} 行检出易乱码 Unicode/Emoji/箭头符号: {}",
                    path.display(),
                    line_no + 1,
                    trimmed
                );
            }
        }

        // 3. 无头实际渲染全部 5 大工作台（含 ECHO 全部 3 个子页），验证零 panic 且产出有效图元
        let api = ApiHub::new("http://127.0.0.1:7310".to_string(), None).unwrap();
        let mut state = PanelsState::default();
        let latency_hist = vec![14.0_f32, 18.0, 12.0, 21.0, 15.0];
        let ctx = egui::Context::default();
        apply_theme_for(&ctx, active_theme());

        for sub in EchoSubTab::ALL {
            state.echo_sub_tab = sub;
            let out = ctx.run(RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    render_echo_panel(ui, &api, &mut state, 1.2);
                });
            });
            assert!(
                !out.shapes.is_empty(),
                "无头渲染 ECHO 子页 {:?} 应生成有效图元",
                sub
            );
        }

        let out_vital = ctx.run(RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                render_vital_panel(
                    ui,
                    &api,
                    true,
                    Some(15),
                    &latency_hist,
                    None,
                    None,
                    None,
                    1.2,
                );
            });
        });
        assert!(!out_vital.shapes.is_empty());

        let out_plugins = ctx.run(RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                render_plugins_panel(ui, &api, &mut state, 1.2);
            });
        });
        assert!(!out_plugins.shapes.is_empty());

        let out_dc = ctx.run(RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                render_dualcore_panel(ui, &api, &mut state, 1.2);
            });
        });
        assert!(!out_dc.shapes.is_empty());

        let out_fed = ctx.run(RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                render_federation_panel(ui, &api, &mut state, 1.2);
            });
        });
        assert!(!out_fed.shapes.is_empty());
    }

    #[test]
    fn test_17_full_primary_app_zero_tofu_and_all_panels_headless() {
        let _theme_guard = crate::theme::TEST_GLOBAL_THEME_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        use crate::api::ApiHub;
        use crate::chat_panel::{render_chat_panel, ChatPanelState, CHAT_PANEL_UI_LABELS};
        use crate::events_panel::{
            render_events_panel, EventsPanelState, EventsSubTab, EVENTS_PANEL_UI_LABELS,
        };
        use crate::panels::{render_vital_panel_with_state, PanelsState, VitalSubTab};
        use crate::settings_panel::{
            render_settings_panel, render_setup_wizard_overlay, SettingsPanelState, SettingsSubTab,
            SETTINGS_PANEL_UI_LABELS,
        };

        // 1. 校验 7 大正交主域（对话 / 灵境 / 记忆 / 团队 / AuraBot / 插件 / 设置）、子域路由、PluginsHub 3 子页与全站静态文案 100% 零豆腐块
        assert_eq!(WorkspaceTab::ALL.len(), 7);
        assert_eq!(
            WorkspaceTab::ALL
                .iter()
                .map(|t| t.label_zh())
                .collect::<Vec<_>>(),
            vec!["对话", "灵境", "记忆", "团队", "AuraBot", "插件", "设置"]
        );
        assert_eq!(PluginsHubSubTab::ALL.len(), 4);
        for tab in WorkspaceTab::ALL
            .iter()
            .chain(WorkspaceTab::PLUGIN_TABS.iter())
        {
            assert!(
                check_text_no_tofu_symbols(tab.label_zh()),
                "主导航标签含易乱码符号: {}",
                tab.label_zh()
            );
        }
        for sub in PluginsHubSubTab::ALL {
            assert!(
                check_text_no_tofu_symbols(sub.label_zh()),
                "插件·双核子页标签含易乱码符号: {}",
                sub.label_zh()
            );
        }
        for label in CHAT_PANEL_UI_LABELS {
            assert!(
                check_text_no_tofu_symbols(label),
                "chat_panel.rs 标签含易乱码符号: {label}"
            );
        }
        for label in EVENTS_PANEL_UI_LABELS {
            assert!(
                check_text_no_tofu_symbols(label),
                "events_panel.rs 标签含易乱码符号: {label}"
            );
        }
        for label in AURABOT_STUDIO_UI_LABELS {
            assert!(
                check_text_no_tofu_symbols(label),
                "aurabot_ui 标签含易乱码符号: {label}"
            );
        }
        for label in SETTINGS_PANEL_UI_LABELS {
            assert!(
                check_text_no_tofu_symbols(label),
                "settings_panel.rs 标签含易乱码符号: {label}"
            );
        }
        for label in THEME_CENTER_UI_LABELS {
            assert!(
                check_text_no_tofu_symbols(label),
                "theme_center.rs 标签含易乱码符号: {label}"
            );
        }
        for label in GITHUB_FEEDBACK_UI_LABELS {
            assert!(
                check_text_no_tofu_symbols(label),
                "github_feedback_ui.rs 标签含易乱码符号: {label}"
            );
        }
        for label in SOULRIG_STAGE_UI_LABELS {
            assert!(
                check_text_no_tofu_symbols(label),
                "soulrig_stage.rs 标签含易乱码符号: {label}"
            );
        }

        // 2. 官方应用图标与 11/11 双世界自检全量通过校验
        assert_eq!(SettingsSubTab::ALL.len(), 7);
        let icon = load_embedded_app_icon().expect("官方内嵌图标应成功解码");
        assert!(icon.width >= 64 && icon.height >= 64);
        let args = vec!["AgentSoulNative.exe".into(), "--self-check".into()];
        let cfg = LaunchConfig::parse_from(&args, |_| None).unwrap();
        let report = run_self_check(&cfg);
        assert!(report.ok, "15 项自检应全部通过: {:?}", report.checks);
        assert_eq!(report.checks.len(), 15, "应包含完整 15 项旗舰主程序自检");
        assert!(report
            .checks
            .iter()
            .any(|c| c.name == "primary_app_icon_and_full_parity" && c.ok));
        assert!(report
            .checks
            .iter()
            .any(|c| c.name == "dual_theme_assets" && c.ok));
        assert!(report
            .checks
            .iter()
            .any(|c| c.name == "skin_manifest_and_13_motions" && c.ok));
        assert!(report
            .checks
            .iter()
            .any(|c| c.name == "plan_b_shell_and_ion_three_state_contract" && c.ok));
        assert!(report
            .checks
            .iter()
            .any(|c| c.name == "frame_budget_144hz_and_0hz_idle" && c.ok));
        assert!(report
            .checks
            .iter()
            .any(|c| c.name == "theme_archetypes_and_motion_modes" && c.ok));

        // 3. 无头 egui::Context 真实渲染 chat_panel / events_panel / settings_panel / setup_wizard / vital 3子页
        let api = ApiHub::new("http://127.0.0.1:7310".to_string(), None).unwrap();
        let ctx = egui::Context::default();
        apply_theme_for(&ctx, active_theme());

        let mut chat_state = ChatPanelState::default();
        chat_state.initialized = true;
        let out_chat = ctx.run(RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                render_chat_panel(ui, &api, &mut chat_state, None, None, 1.2);
            });
        });
        assert!(
            !out_chat.shapes.is_empty(),
            "无头渲染 chat_panel 应产出有效图元"
        );

        let mut events_state = EventsPanelState::default();
        events_state.initialized = true;
        for sub in EventsSubTab::ALL {
            events_state.sub_tab = sub;
            let out_ev = ctx.run(RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = render_events_panel(ui, &api, &mut events_state, 1.2);
                });
            });
            assert!(
                !out_ev.shapes.is_empty(),
                "无头渲染 events_panel 子页 {:?} 应产出有效图元",
                sub
            );
        }

        let mut settings_state = SettingsPanelState::default();
        settings_state.initialized = true;
        for sub in SettingsSubTab::ALL {
            settings_state.sub_tab = sub;
            let out_set = ctx.run(RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    render_settings_panel(ui, &api, &mut settings_state, None, 1.2);
                });
            });
            assert!(
                !out_set.shapes.is_empty(),
                "无头渲染 settings_panel 子页 {:?} 应产出有效图元",
                sub
            );
        }

        settings_state.wizard_open = true;
        for step in 0u8..3u8 {
            settings_state.wizard_step = step;
            let out_wiz = ctx.run(RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |_ui| {});
                render_setup_wizard_overlay(ctx, &api, &mut settings_state, None, 1.2);
            });
            assert!(
                !out_wiz.shapes.is_empty(),
                "无头渲染首启向导第 {step} 步应产出有效图元"
            );
        }

        let mut panels_state = PanelsState::default();
        let latency_hist = vec![12.0_f32, 16.0, 14.0];
        for vsub in VitalSubTab::ALL {
            panels_state.vital_sub_tab = vsub;
            let out_vital = ctx.run(RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    render_vital_panel_with_state(
                        ui,
                        &api,
                        &mut panels_state,
                        true,
                        Some(14),
                        &latency_hist,
                        None,
                        None,
                        None,
                        1.2,
                    );
                });
            });
            assert!(
                !out_vital.shapes.is_empty(),
                "无头渲染 Vital 子页 {:?} 应产出有效图元",
                vsub
            );
        }
    }

    #[test]
    fn test_18_ext_event_dispatch_and_primary_app_contracts() {
        use crate::api::ApiExtEvent;
        use crate::chat_panel::ChatPanelState;
        use crate::events_panel::EventsPanelState;
        use crate::live2d::Live2DState;
        use crate::models::{
            AvatarInfo, AvatarsListResponse, SetupStatusResponse, TurnStreamEvent,
        };
        use crate::panels::PanelsState;
        use crate::settings_panel::SettingsPanelState;

        let mut chat = ChatPanelState::default();
        let mut events = EventsPanelState::default();
        let mut settings = SettingsPanelState::default();
        let mut panels = PanelsState::default();
        let mut live2d = Live2DState::default();

        // 1. 验证未完成首启的 SetupStatus 可正常被 SettingsPanelState 接管
        let setup_ev = ApiExtEvent::SetupStatus(Ok(SetupStatusResponse {
            ok: true,
            completed: false,
            ..Default::default()
        }));
        let _ = settings.apply_ext_event(&setup_ev);
        assert!(settings
            .setup_status
            .as_ref()
            .map(|s| !s.completed)
            .unwrap_or(false));

        // 2. 验证 Avatars 事件同步到 Live2DState 与 PanelsState
        let av_ev = ApiExtEvent::Avatars(Ok(AvatarsListResponse {
            ok: true,
            active_id: "procedural-ink".to_string(),
            stage_mode: "live2d".to_string(),
            avatars: vec![AvatarInfo {
                id: "procedural-ink".to_string(),
                name: "青瓷星灵".to_string(),
                kind: "procedural-rig".to_string(),
                builtin: true,
                ..Default::default()
            }],
            error: None,
        }));
        let _ = panels.apply_ext_event(&av_ev);
        if let ApiExtEvent::Avatars(Ok(ref resp)) = av_ev {
            live2d.apply_avatars_list(resp);
        }
        assert_eq!(live2d.active_avatar_id, "procedural-ink");
        assert_eq!(live2d.available_avatars.len(), 1);

        // 3. 验证并行只读工具流式帧进入 ChatPanelState 并被 tool_trace 记录
        let tool_ev = ApiExtEvent::TurnStream(TurnStreamEvent::Tool {
            call_id: Some("call-ro-1".to_string()),
            name: "soul_echo_search".to_string(),
            args: json!({"q": "星系"}),
            parallel: true,
        });
        let _ = chat.apply_ext_event(&tool_ev);
        let _ = events.apply_ext_event(&tool_ev);
        assert!(chat
            .tool_trace
            .iter()
            .any(|t| t.name == "soul_echo_search" && t.parallel));
    }

    #[test]
    fn test_19_v200_dual_theme_harness_cache_and_ark_contracts() {
        let _theme_guard = crate::theme::TEST_GLOBAL_THEME_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        use crate::api::ApiExtEvent;
        use crate::chat_panel::ChatPanelState;
        use crate::models::{
            CacheTelemetrySnapshot, HarnessSubtaskItem, SessionEngineSnapshot, SixSlotBreakdown,
            SoulArkResponse, TurnStreamEvent,
        };
        use crate::settings_panel::SettingsPanelState;
        use crate::theme::{active_palette, active_theme, set_active_theme, ThemeId};

        // 1. 双世界主题切换与实时色板响应
        let prev = active_theme();
        set_active_theme(ThemeId::DeepSeekWhale);
        assert_eq!(active_theme(), ThemeId::DeepSeekWhale);
        assert_eq!(active_palette().id, ThemeId::DeepSeekWhale);
        assert_ne!(
            ThemeId::YanqingObsidian.palette().bg_void,
            ThemeId::DeepSeekWhale.palette().bg_void
        );
        set_active_theme(prev);

        // 2. 对话工作台 99% 前缀缓存遥测 + 星枢 6 槽位 + 子任务树 + Live2D 口型能量
        let mut chat = ChatPanelState::default();
        chat.streaming = true;
        let delta_ev = ApiExtEvent::TurnStream(TurnStreamEvent::Delta {
            delta_type: "text".to_string(),
            delta: "这是一段流式测试输出，用于脉冲抬高 Live2D 口型能量。".to_string(),
        });
        let _ = chat.apply_ext_event(&delta_ev);
        assert!(chat.is_streaming_output());
        assert!(chat.streaming_speech_energy() > 0.3);
        chat.tick_speech_energy(0.05);

        let cache_snap = CacheTelemetrySnapshot {
            cache_hit_ratio: Some(0.986),
            prefix_match_ratio: 0.986,
            prefix_stable: true,
            cache_read_tokens: 42000,
            cache_write_tokens: 400,
            cache_miss_tokens: Some(200),
            break_reason: None,
            ..Default::default()
        };
        let _ = chat.apply_ext_event(&ApiExtEvent::TurnStream(TurnStreamEvent::CacheTelemetry(
            cache_snap,
        )));
        assert!(chat
            .active_cache_snapshot()
            .map(|c| c.cache_hit_ratio.unwrap_or(c.prefix_match_ratio) > 0.98)
            .unwrap_or(false));

        let engine_snap = SessionEngineSnapshot {
            ok: true,
            session_id: Some("s-demo".to_string()),
            six_slot_breakdown: Some(SixSlotBreakdown {
                persona: 620,
                manual: 480,
                index: 1200,
                history: 8600,
                material: 900,
                input: 180,
            }),
            subtasks: vec![HarnessSubtaskItem {
                id: "sub-1".to_string(),
                label: "并行检索子代理".to_string(),
                status: "running".to_string(),
                depth: 0,
                steps: 3,
                ..Default::default()
            }],
            ..Default::default()
        };
        chat.selected_session_id = Some("s-demo".to_string());
        let _ = chat.apply_ext_event(&ApiExtEvent::HarnessEngine {
            session_id: "s-demo".to_string(),
            result: Ok(engine_snap),
        });
        assert_eq!(
            chat.active_six_slots().map(|s| s.total_tokens()),
            Some(11980)
        );
        assert_eq!(
            chat.engine_snapshot.as_ref().map(|e| e.subtasks.len()),
            Some(1)
        );

        // 3. Soul Ark 灵魂方舟导出与零凭据泄露认证处理
        let mut settings = SettingsPanelState::default();
        let ark_ok = SoulArkResponse {
            ok: true,
            exported: true,
            ark_path: Some("/src/data/ark-demo.soulark".to_string()),
            manifest_sha256: Some("abc123def456".to_string()),
            credential_leak_count: Some(0),
            valid: Some(true),
            ..Default::default()
        };
        let toast_opt = settings.apply_ext_event(&ApiExtEvent::SoulArkExport(Ok(ark_ok)));
        assert!(toast_opt.map(|(_, ok)| ok).unwrap_or(false));
        assert_eq!(settings.ark_path_input, "/src/data/ark-demo.soulark");

        // 4. 源码级零豆腐块全仓扫描：兼容单文件与模块化拆分子目录（app / workspace / panels / settings_panel）
        fn collect_audit_rs(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            if let Ok(entries) = std::fs::read_dir(dir) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if p.is_dir() {
                        collect_audit_rs(&p, out);
                    } else if p.extension().and_then(|e| e.to_str()) == Some("rs")
                        && p.file_name().and_then(|n| n.to_str()) != Some("tests.rs")
                    {
                        out.push(p);
                    }
                }
            }
        }
        let src_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut audit_files: Vec<std::path::PathBuf> = [
            "affective.rs",
            "chat_panel.rs",
            "command_palette.rs",
            "settings_panel.rs",
            "lifecycle.rs",
            "main.rs",
            "ui_kit.rs",
            "ui_assets.rs",
        ]
        .iter()
        .map(|f| src_root.join(f))
        .filter(|p| p.is_file())
        .collect();
        for subdir in ["workspace", "panels", "settings_panel", "app"] {
            let dir = src_root.join(subdir);
            if dir.is_dir() {
                collect_audit_rs(&dir, &mut audit_files);
            }
        }
        for path in audit_files {
            let fname = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("unknown");
            let src = std::fs::read_to_string(&path).unwrap();
            let business_src = src.split("#[cfg(test)]").next().unwrap_or(&src);
            for (line_no, line) in business_src.lines().enumerate() {
                let code_part = line.split("//").next().unwrap_or("").trim();
                if fname == "ui_kit.rs" && code_part.contains("fn check_text_no_tofu_symbols") {
                    break;
                }
                if code_part.is_empty() {
                    continue;
                }
                assert!(
                    check_text_no_tofu_symbols(code_part),
                    "{} 第 {} 行检出易乱码 Unicode/Emoji/箭头符号: {}",
                    path.display(),
                    line_no + 1,
                    code_part
                );
            }
        }

        // 5. v2.2 新增原生融合面板（团队指挥台 / 认知哨兵 / Command Palette / 拆分后 Workspace）四界主题无头实渲染校验
        let api_v22 = ApiHub::new("http://127.0.0.1:7310".to_string(), None).unwrap();
        let mut v22_panels = PanelsState::default();
        v22_panels.team_loaded = true;
        v22_panels.cognitive_loaded = true;
        let mut v22_chat = ChatPanelState::default();
        v22_chat.initialized = true;
        let mut v22_pal = CommandPaletteState::default();
        v22_pal.open_launcher();
        let pal_ctx = PaletteContext {
            sessions: &[],
            active_session_id: None,
            echo_hits: &[],
            floating_open: false,
            companion_mode: false,
            inspector_open: true,
            zen_mode: false,
            elapsed: 1.0,
        };
        for theme in ThemeId::ALL {
            set_active_theme(theme);
            let tctx = egui::Context::default();
            apply_theme_for(&tctx, theme);
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1366.0, 768.0))),
                ..Default::default()
            };
            let out_team = tctx.run(raw.clone(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    render_team_panel(ui, &api_v22, &mut v22_panels, 1.0);
                });
            });
            assert!(
                !out_team.shapes.is_empty(),
                "team_panel headless failed on {:?}",
                theme
            );

            let out_cog = tctx.run(raw.clone(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = render_cognitive_panel_with_actions(ui, &api_v22, &mut v22_panels, 1.0);
                });
            });
            assert!(
                !out_cog.shapes.is_empty(),
                "cognitive_panel headless failed on {:?}",
                theme
            );

            let out_ws = tctx.run(raw.clone(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    render_chat_panel(ui, &api_v22, &mut v22_chat, None, None, 1.0);
                });
            });
            assert!(
                !out_ws.shapes.is_empty(),
                "workspace headless failed on {:?}",
                theme
            );

            let out_pal = tctx.run(raw, |ctx| {
                let _ = render_command_palette(ctx, &mut v22_pal, &pal_ctx);
            });
            assert!(
                !out_pal.shapes.is_empty(),
                "command_palette headless failed on {:?}",
                theme
            );
        }
        set_active_theme(ThemeId::AstralLiquidGlass);
    }

    #[test]
    fn test_20_flagship_four_themes_manifest_and_ten_motions_contract() {
        // 1. 8 套视觉主题闭环循环与短名/ID 往返
        let mut cur = ThemeId::AstralLiquidGlass;
        let mut seen = Vec::new();
        for _ in 0..ThemeId::COUNT {
            assert_eq!(ThemeId::from_str_id(cur.as_str()), cur);
            assert!(check_text_no_tofu_symbols(cur.display_name()));
            assert!(check_text_no_tofu_symbols(cur.short_label_zh()));
            seen.push(cur);
            cur = cur.next();
        }
        assert_eq!(cur, ThemeId::AstralLiquidGlass);
        assert_eq!(seen.len(), ThemeId::COUNT);

        // 2. 全部 13 项内置 SoulRig v4 3D 动作与 SkinInteractionManifest 4 区域合同
        assert_eq!(BUILTIN_MOTION_SPECS.len(), 13);
        for spec in BUILTIN_MOTION_SPECS {
            assert!(
                studio_rig::motion::find_builtin_motion(spec.id).is_some(),
                "缺失内置 3D 动作: {}",
                spec.id
            );
        }
        let manifest = SkinInteractionManifest::builtin_default();
        assert_eq!(manifest.regions.len(), 4);
        assert_eq!(
            manifest.hit_test(0.66, 0.14).map(|r| r.id.as_str()),
            Some("hairpin_butterfly")
        );
        assert_eq!(
            manifest.hit_test(0.42, 0.12).map(|r| r.id.as_str()),
            Some("head_pat")
        );
        assert_eq!(
            manifest.hit_test(0.50, 0.27).map(|r| r.id.as_str()),
            Some("cheek_poke")
        );
        assert_eq!(
            manifest.hit_test(0.50, 0.50).map(|r| r.id.as_str()),
            Some("shoulder_tap")
        );
    }

    #[test]
    fn test_21_v22_design_system_wcag_onyx_sync_and_history_tool_ok() {
        let _theme_guard = crate::theme::TEST_GLOBAL_THEME_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        use crate::api::ApiExtEvent;
        use crate::chat_panel::{ChatEntry, ChatPanelState};
        use crate::models::{SessionFrame, SessionFramesResponse};
        use crate::onyx::{onyx, onyx_for};

        // 1. 四界全套语义色 WCAG 2.1 自动对比度门禁
        verify_all_themes_wcag_compliance().expect("all 4 flagship themes must pass WCAG 2.1");

        // 2. OnyxTokens 与 ThemePalette 实时联动（彻底废除写死 ONYX_DARK）
        let prev = active_theme();
        set_active_theme(ThemeId::NeoCeladonEditorial);
        assert!(
            !onyx().dark,
            "NeoCeladonEditorial must switch onyx() into light celadon mode"
        );
        assert_eq!(
            onyx().background,
            ThemeId::NeoCeladonEditorial.palette().surface_0
        );
        set_active_theme(ThemeId::KineticMonolith);
        assert!(onyx().dark);
        assert_eq!(
            onyx().primary,
            ThemeId::KineticMonolith.palette().accent_primary
        );
        assert_eq!(
            onyx_for(ThemeId::AstralLiquidGlass).card,
            ThemeId::AstralLiquidGlass.palette().surface_1
        );
        set_active_theme(prev);

        // 3. 历史 tool_result 帧真实读取 ok=false（不再硬编码 Some(true)）
        let mut chat = ChatPanelState::default();
        chat.selected_session_id = Some("s_hist".into());
        let resp = SessionFramesResponse {
            frames: vec![
                SessionFrame {
                    seq: 1,
                    frame_type: "tool_call".into(),
                    call_id: Some("c1".into()),
                    name: Some("shell_exec".into()),
                    args: Some(json!({"cmd": "false"})),
                    ..Default::default()
                },
                SessionFrame {
                    seq: 2,
                    frame_type: "tool_result".into(),
                    call_id: Some("c1".into()),
                    name: Some("shell_exec".into()),
                    ok: Some(false),
                    content: Some(json!("exit code 1")),
                    ..Default::default()
                },
                SessionFrame {
                    seq: 3,
                    frame_type: "tool_call".into(),
                    call_id: Some("c2".into()),
                    name: Some("read_file".into()),
                    ..Default::default()
                },
                SessionFrame {
                    seq: 4,
                    frame_type: "tool_result".into(),
                    call_id: Some("c2".into()),
                    name: Some("read_file".into()),
                    content: Some(json!({"ok": false, "error": "permission denied"})),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let _ = chat.apply_ext_event(&ApiExtEvent::SessionFrames {
            session_id: "s_hist".into(),
            result: Ok(resp),
        });
        let tool_oks: Vec<Option<bool>> = chat
            .messages
            .iter()
            .filter_map(|m| match m {
                ChatEntry::ToolCall { ok, .. } => Some(*ok),
                _ => None,
            })
            .collect();
        assert_eq!(tool_oks, vec![Some(false), Some(false)]);
    }

    #[test]
    fn test_22_v22_wave3_design_system_strict_guards() {
        use crate::config::load_runtime_app_icon;
        use crate::lifecycle::WorkspaceLayoutPrefs;
        use crate::theme::ThemeId;
        use std::collections::HashSet;
        use std::path::{Path, PathBuf};

        fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
            if let Ok(entries) = std::fs::read_dir(dir) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if p.is_dir() {
                        collect_rs_files(&p, out);
                    } else if p.extension().and_then(|e| e.to_str()) == Some("rs") {
                        out.push(p);
                    }
                }
            }
        }

        fn extract_font_size_literal(line: &str) -> Vec<f32> {
            let mut out = Vec::new();
            for prefix in [
                ".size(",
                "FontId::proportional(",
                "FontId::monospace(",
                "FontId::new(",
            ] {
                let mut offset = 0;
                while let Some(pos) = line[offset..].find(prefix) {
                    let start = offset + pos + prefix.len();
                    let rest = line[start..].trim_start();
                    let num_end = rest
                        .find(|c: char| !c.is_ascii_digit() && c != '.')
                        .unwrap_or(rest.len());
                    if num_end > 0 {
                        let tail = rest[num_end..].trim_start();
                        if tail.starts_with(')') || tail.starts_with(',') {
                            if let Ok(v) = rest[..num_end].parse::<f32>() {
                                out.push(v);
                            }
                        }
                    }
                    offset = start;
                }
            }
            out
        }

        let src_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut all_files = Vec::new();
        collect_rs_files(&src_root, &mut all_files);

        for path in all_files {
            let fname = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("unknown");
            // 全部业务文件（含 main/models/api/live2d/micro_motion/team_panel/chat_room_panel/vm_panel）均纳入严格视觉红线门禁。
            if matches!(
                fname,
                "theme.rs"
                    | "liquid_glass.rs"
                    | "ui_kit.rs"
                    | "self_check.rs"
                    | "soulrig_stage.rs"
                    | "tests.rs"
            ) {
                continue;
            }
            let src = std::fs::read_to_string(&path).unwrap();
            let business_src = src.split("#[cfg(test)]").next().unwrap_or(&src);
            for (idx, raw_line) in business_src.lines().enumerate() {
                let code = raw_line.split("//").next().unwrap_or("");
                if code.trim().is_empty() {
                    continue;
                }
                let line_no = idx + 1;

                // 铁闸 1: 严禁业务代码残留旧 palette::UPPER_CONST 暗荧光常量（词边界排除 command_palette::）
                let mut p_off = 0;
                while let Some(pos) = code[p_off..].find("palette::") {
                    let abs_pos = p_off + pos;
                    let preceded_by_ident = abs_pos > 0
                        && code[..abs_pos]
                            .chars()
                            .next_back()
                            .map(|c| c.is_ascii_alphanumeric() || c == '_')
                            .unwrap_or(false);
                    if !preceded_by_ident {
                        let after = &code[abs_pos + "palette::".len()..];
                        if let Some(first) = after.chars().next() {
                            assert!(
                                !first.is_ascii_uppercase(),
                                "{}:{} 检出遗留旧 palette:: 常量: {}",
                                path.display(),
                                line_no,
                                code.trim()
                            );
                        }
                    }
                    p_off = abs_pos + "palette::".len();
                }

                // 铁闸 2: 严禁无浅色守卫地把 specular_rim 用作文字颜色
                if code.contains("specular_rim")
                    && (code.contains(".color(")
                        || code.contains("bold_text(")
                        || code.contains("mono_meta(")
                        || code.contains("serif_heading(")
                        || code.contains("layout_no_wrap(")
                        || code.contains("painter.text(")
                        || code.contains("RichText::new("))
                {
                    assert!(
                        code.contains("is_light"),
                        "{}:{} 检出 specular_rim 直接用于文字色(浅色主题将触发白字事故): {}",
                        path.display(),
                        line_no,
                        code.trim()
                    );
                }

                // 铁闸 3: 严禁业务代码直接使用原生 egui 表单丑控件（含 .small_button( 永久封禁）
                for forbidden_widget in [
                    "egui::Slider::",
                    "Slider::new(",
                    "egui::DragValue::",
                    "DragValue::new(",
                    "egui::ComboBox::",
                    "ComboBox::from",
                    ".checkbox(",
                    ".small_button(",
                ] {
                    assert!(
                        !code.contains(forbidden_widget),
                        "{}:{} 检出未收敛的原生控件 {}: {}",
                        path.display(),
                        line_no,
                        forbidden_widget,
                        code.trim()
                    );
                }

                // 铁闸 4: 严禁伪粗体 .strong() 与 < 11.0 蚂蚁字
                assert!(
                    !code.contains(".strong()"),
                    "{}:{} 检出旧伪粗体 .strong()，请使用 ui_kit::bold_text: {}",
                    path.display(),
                    line_no,
                    code.trim()
                );
                for sz in extract_font_size_literal(code) {
                    assert!(
                        sz >= 11.0,
                        "{}:{} 检出小于 11.0px 的蚂蚁字 ({}): {}",
                        path.display(),
                        line_no,
                        sz,
                        code.trim()
                    );
                }
            }
        }

        // 行为校验 1 (P0-1): 运行期图标加载返回有效 256x256 图标
        let icon = load_runtime_app_icon(None).expect("embedded flagship whale icon must decode");
        assert_eq!(icon.width, 256);
        assert_eq!(icon.height, 256);

        // 行为校验 2 (P0-2): 带背景图的旗舰主题使用互不重复的 v2.2 WebP 舞台底图；纯纸墨主题（TideLetterR2 / WeaveLinenDay / WeaveIndigoNight）刻意无壁纸
        let mut backdrops = HashSet::new();
        for theme in ThemeId::ALL {
            let fname = theme.backdrop_filename();
            if matches!(
                theme,
                ThemeId::TideLetterR2 | ThemeId::WeaveLinenDay | ThemeId::WeaveIndigoNight
            ) {
                assert!(
                    fname.is_empty(),
                    "theme {:?} must stay paper-clean without backdrop image, got {}",
                    theme,
                    fname
                );
                continue;
            }
            assert!(
                fname.ends_with(".webp"),
                "theme {:?} backdrop must use v2.2 WebP asset, got {}",
                theme,
                fname
            );
            assert!(
                backdrops.insert(fname),
                "duplicate backdrop filename {} across themes",
                fname
            );
        }
        assert_eq!(backdrops.len(), ThemeId::COUNT - 3);

        // 行为校验 3 (P1-3): 工作台三栏布局偏好向后兼容反序列化与往返
        let empty_default: WorkspaceLayoutPrefs =
            serde_json::from_str("{}").expect("empty JSON must deserialize via #[serde(default)]");
        assert!(empty_default.left_rail_open);
        assert!(empty_default.left_rail_width >= 200.0);
        let custom = WorkspaceLayoutPrefs {
            left_rail_open: false,
            left_rail_width: 288.0,
            inspector_open: true,
            inspector_width: 440.0,
        };
        let encoded = serde_json::to_string(&custom).unwrap();
        let decoded: WorkspaceLayoutPrefs = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, custom);

        // harness_max_steps 必须保留有限预算入口，防止未来 UI 改动把它遮挡成不可达（兼容 settings_panel.rs 与模块化 settings_panel/**/*.rs）。
        let mut settings_sources = Vec::new();
        let settings_single = src_root.join("settings_panel.rs");
        if settings_single.is_file() {
            settings_sources.push(settings_single);
        }
        let settings_dir = src_root.join("settings_panel");
        if settings_dir.is_dir() {
            collect_rs_files(&settings_dir, &mut settings_sources);
        }
        let mut harness_source = String::new();
        for path in settings_sources {
            harness_source.push_str(&std::fs::read_to_string(&path).unwrap());
            harness_source.push('\n');
        }
        assert!(
            !harness_source.is_empty(),
            "settings_panel.rs or settings_panel/**/*.rs must exist"
        );
        assert!(harness_source.contains("harness_max_steps"));
        assert!(harness_source.contains("120") && harness_source.contains("300"));
        assert!(harness_source.contains("toggle_pill_switch"));

        // 行为校验 4: 版本号与 Cargo.toml 同步（合法 SemVer）、方案 B 顶栏 + ION 三态 + governance_panel 红线验收
        assert_eq!(APP_VERSION, env!("CARGO_PKG_VERSION"));
        assert!(!APP_VERSION.is_empty());
        let semver_core = APP_VERSION.split('-').next().unwrap_or("");
        let semver_parts: Vec<&str> = semver_core.split('.').collect();
        assert_eq!(
            semver_parts.len(),
            3,
            "APP_VERSION must be valid SemVer (major.minor.patch), got {APP_VERSION}"
        );
        assert!(
            semver_parts.iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())),
            "APP_VERSION numeric components invalid: {APP_VERSION}"
        );
        assert!(
            src_root.join("panels").join("governance_panel.rs").exists(),
            "panels/governance_panel.rs must exist and pass redline static audit"
        );
        assert_eq!(
            PrimaryNavDomain::ALL
                .iter()
                .map(|d| d.label_zh())
                .collect::<Vec<_>>(),
            vec!["工作台", "记忆", "工具"]
        );
        assert_eq!(
            ToolsSubSection::ALL
                .iter()
                .map(|s| s.label_zh())
                .collect::<Vec<_>>(),
            vec!["自动化", "协作", "扩展", "治理"]
        );
        assert!(crate::ion::is_focus_solid_canvas(
            crate::ion::IonWindowMode::Focus
        ));
        assert!((crate::ion::backdrop_opacity_for_mode(crate::ion::IonWindowMode::Together) - 0.72).abs() < 1e-6);
        assert_eq!(
            crate::ion::panel_surface_alpha_for_mode(crate::ion::IonWindowMode::Focus, true),
            255
        );
        assert_eq!(
            crate::ion::focus_solid_canvas_color(true),
            Color32::from_rgb(0x04, 0x0D, 0x22)
        );
        assert_eq!(
            crate::ion::focus_solid_canvas_color(false),
            Color32::from_rgb(0xFA, 0xF6, 0xEE)
        );
        assert_eq!(
            crate::compute_floating_repaint_interval_us(
                false, false, false, false, false, 0.0, false, false
            ),
            0
        );
        assert_eq!(
            crate::compute_floating_repaint_interval_us(
                false, false, false, false, false, 0.0, false, true
            ),
            120_000
        );
        assert_eq!(
            crate::compute_floating_repaint_interval_us(
                true, false, false, false, false, 0.0, false, false
            ),
            6_944
        );
        assert_eq!(
            crate::compute_floating_repaint_interval_us(
                false, false, true, false, false, 0.0, false, false
            ),
            6_944
        );
        assert_eq!(
            crate::compute_floating_repaint_interval_us(
                false, false, false, false, true, 0.0, false, false
            ),
            6_944
        );
    }

    #[test]
    fn test_23_phase3_144hz_budget_and_10s_idle_0hz_gate() {
        use crate::frame_profiler::{run_144hz_budget_self_audit, FRAME_BUDGET_144HZ_NS};
        use crate::frame_scheduler::{
            run_idle_10s_zero_wakeups_audit, FrameScheduler, IDLE_ZERO_WAKEUP_WINDOW,
            MAIN_VIEWPORT_KEY, TARGET_FRAME_BUDGET_NS, TARGET_FRAME_PERIOD,
        };
        use std::time::{Duration, Instant};

        assert_eq!(TARGET_FRAME_BUDGET_NS, 6_944_000);
        assert_eq!(FRAME_BUDGET_144HZ_NS, 6_944_000);
        assert_eq!(TARGET_FRAME_PERIOD, Duration::from_micros(6944));
        assert_eq!(IDLE_ZERO_WAKEUP_WINDOW, Duration::from_secs(10));

        let sched_audit = run_idle_10s_zero_wakeups_audit();
        assert!(sched_audit.ok, "10s 0Hz scheduler audit failed: {sched_audit:?}");

        let prof_audit = run_144hz_budget_self_audit();
        assert!(prof_audit.ok, "144Hz profiler audit failed: {prof_audit:?}");

        assert!(
            verify_headless_motion_v3_10s_idle_0hz(),
            "Motion v3 animations must settle to Duration::MAX and stay 0Hz over 10s"
        );

        let t0 = Instant::now();
        let mut sched = FrameScheduler::default();
        assert_eq!(sched.on_frame(MAIN_VIEWPORT_KEY, t0), None);
        assert!(sched.idle_10s_zero_wakeups(MAIN_VIEWPORT_KEY, t0 + Duration::from_secs(10)));
        sched.record_idle_static_repaint(MAIN_VIEWPORT_KEY);
        assert!(!sched.idle_10s_zero_wakeups(MAIN_VIEWPORT_KEY, t0 + Duration::from_secs(10)));
    }

    #[test]
    fn test_24_phase3_16_themes_archetype_and_motion_mode_headless() {
        use crate::theme::{with_test_low_power_lite_mode, TEST_GLOBAL_THEME_LOCK};

        let (ok, passes, count) = verify_headless_16_themes_archetypes_and_motion_modes();
        assert!(ok, "16 themes x 4 archetypes x 3 motion modes check failed");
        assert_eq!(count, 16);
        assert_eq!(passes, 48);

        let _guard = TEST_GLOBAL_THEME_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        with_test_low_power_lite_mode(true, || {
            assert_eq!(crate::theme::active_motion_mode(), MotionMode::Off);
            let ctx = egui::Context::default();
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(640.0, 480.0))),
                time: Some(0.5),
                ..Default::default()
            };
            let _ = ctx.run(raw.clone(), |_| {});
            let _ = ctx.run(raw.clone(), |_| {});
            let mut v = 0.0_f32;
            let out = ctx.run(
                RawInput {
                    time: Some(0.6),
                    ..raw
                },
                |ctx| {
                    v = crate::ui_motion::oneshot_ring_progress(
                        ctx,
                        egui::Id::new("test_24_low_power_lite"),
                        9,
                    );
                },
            );
            assert_eq!(v, 1.0);
    assert_eq!(
                out.viewport_output
                    .get(&egui::ViewportId::ROOT)
                    .map(|vp| vp.repaint_delay)
                    .unwrap_or(std::time::Duration::MAX),
                std::time::Duration::MAX
            );
        });
    }

    #[test]
    fn test_25_hidden_viewport_repaint_cpu_guard() {
        assert!(verify_hidden_viewport_repaint_cpu_guard());
    }
}

/// Verifies that hiding the main window strictly suppresses repaint scheduling
/// and returns `None` from `compute_idle_repaint_interval_ms`, preventing the
/// eframe-0.31.1 `ControlFlow::Poll` hidden-window 98% CPU spin deadlock.
pub fn verify_hidden_viewport_repaint_cpu_guard() -> bool {
    use crate::app::viewport_math::{compute_idle_repaint_interval_ms, RepaintBudgetInput};
    use crate::frame_scheduler::{
        is_main_window_hidden, request_repaint_after_if_visible, request_repaint_if_visible,
        set_main_window_hidden,
    };
    use std::time::Duration;

    let cases = [
        RepaintBudgetInput {
            hidden_or_minimized: true,
            online: true,
            ..Default::default()
        },
        RepaintBudgetInput {
            hidden_or_minimized: true,
            online: false,
            update_downloading: true,
            ..Default::default()
        },
        RepaintBudgetInput {
            hidden_or_minimized: true,
            low_power_lite_mode: true,
            online: false,
            update_downloading: true,
            ..Default::default()
        },
        RepaintBudgetInput {
            hidden_or_minimized: true,
            floating_companion_open: true,
            floating_active_60fps: true,
            online: true,
            ..Default::default()
        },
    ];
    let budget_ok = cases
        .iter()
        .all(|input| compute_idle_repaint_interval_ms(*input).is_none());

    let ctx = egui::Context::default();
    let raw = RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(640.0, 480.0))),
        time: Some(0.5),
        ..Default::default()
    };
    // Settle egui's initial 2 warmup frames so frame 0/1 startup repaints don't mask the guard.
    let _ = ctx.run(raw.clone(), |_ctx| {});
    let _ = ctx.run(raw.clone(), |_ctx| {});

    // Serialize concurrent self-check tests toggling the process-wide MAIN_WINDOW_HIDDEN atomic.
    static HIDDEN_GUARD_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = HIDDEN_GUARD_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let prev_hidden = is_main_window_hidden();
    set_main_window_hidden(true);
    let gated_now = !request_repaint_if_visible(&ctx);
    let gated_after = !request_repaint_after_if_visible(&ctx, Duration::from_millis(16));
    let out = ctx.run(
        RawInput {
            time: Some(0.6),
            ..raw
        },
        |_ctx| {},
    );
    let delay = out
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .map(|vp| vp.repaint_delay)
        .unwrap_or(Duration::MAX);
    let no_wakeup = delay == Duration::MAX;
    set_main_window_hidden(prev_hidden);

    budget_ok && gated_now && gated_after && no_wakeup
}
