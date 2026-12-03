use crate::api::ApiHub;
use crate::chat_panel::{render_chat_panel, ChatPanelState, CHAT_PANEL_UI_LABELS};
use crate::config::{
    discover_assets, discover_cjk_font_paths, load_embedded_app_icon, validate_target_url,
    LaunchConfig, APP_VERSION,
};
use crate::events_panel::{render_events_panel, EventsPanelState, EVENTS_PANEL_UI_LABELS};
use crate::galaxy::GalaxyDimension;
use crate::live2d::{HotspotZone, Live2DAction, Live2DState};
use crate::models::{
    DualCoreStatusResponse, FederationPeersResponse, HarnessesResponse, HealthResponse,
    HostLinkState, PluginsViewResponse, SearchResponse, StatusResponse,
};
use crate::panels::{render_vital_panel, PANEL_UI_LABELS};
use crate::settings_panel::{
    render_settings_panel, render_setup_wizard_overlay, SettingsPanelState,
    SETTINGS_PANEL_UI_LABELS,
};
use crate::theme::{
    build_cjk_font_definitions, build_dark_visuals, glass_card_frame, metric_tile, palette,
    status_pill,
};
use crate::ui_kit::{
    action_pill_button, check_text_no_tofu_symbols, glass_card, layer_dock_pill, nav_pill_button,
    paint_glass_panel, paint_icon, paint_metric_ring, paint_sparkline, status_beacon,
    toggle_pill_switch, IconKind,
};
use crate::{PluginsHubSubTab, WorkspaceTab, CHROME_UI_LABELS};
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

/// 无头验证全部 19 种矢量图标与核心玻璃组件可安全渲染并产出有效绘制图元。
pub fn verify_headless_ui_kit_render() -> usize {
    let ctx = egui::Context::default();
    let mut toggle_val = true;
    let output = ctx.run(RawInput::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            let p = ui.painter();
            for (idx, kind) in IconKind::ALL.into_iter().enumerate() {
                let c = pos2(24.0 + (idx % 10) as f32 * 24.0, 24.0 + (idx / 10) as f32 * 24.0);
                paint_icon(p, c, 16.0, kind, palette::NEON_CYAN, 1.25);
            }
            paint_glass_panel(
                p,
                Rect::from_min_size(pos2(16.0, 80.0), vec2(220.0, 96.0)),
                14.0,
                palette::BG_GLASS_STRONG,
                palette::ICE_BLUE,
                true,
            );
            paint_metric_ring(
                p,
                pos2(60.0, 128.0),
                28.0,
                0.86,
                palette::NEON_CYAN,
                4.5,
                "健康度",
                "86%",
            );
            paint_sparkline(
                p,
                Rect::from_min_size(pos2(104.0, 108.0), vec2(118.0, 38.0)),
                &[12.0, 15.0, 11.0, 18.0, 14.0, 10.0],
                palette::ICE_BLUE,
            );
            glass_card(ui, Some(palette::VIOLET), |ui| {
                let _ = nav_pill_button(ui, IconKind::Galaxy, "星系观测", true, palette::NEON_CYAN, 1.0);
                let _ = action_pill_button(ui, Some(IconKind::RefreshSync), "同步遥测", palette::ICE_BLUE, true, 1.0);
                status_beacon(ui, "Core :7310 · 12ms", palette::NEON_CYAN, true, 1.0);
                let _ = layer_dock_pill(ui, "0 核球总览", palette::NEON_CYAN, true, palette::NEON_CYAN, 1.0);
                let _ = toggle_pill_switch(ui, &mut toggle_val, "关窗停 Core", palette::NEON_CYAN);
            });
            glass_card_frame(Some(palette::ICE_BLUE)).show(ui, |ui| {
                status_pill(ui, HostLinkState::Connected.label_zh(), palette::NEON_CYAN);
                metric_tile(ui, "体征自检", "100%", "暗玻璃基准校验", palette::ICE_BLUE);
            });
        });
    });
    output.shapes.len()
}

/// 在 `--self-check` 运行时实跑一次主程序新增面板与体征兼容入口的无头渲染验证（零网络请求）。
fn verify_headless_primary_panels_render(base_url: &str) -> bool {
    let Ok(api) = ApiHub::new(base_url.to_string(), None) else {
        return false;
    };
    let ctx = egui::Context::default();
    let latency = [12.0_f32, 15.0, 11.0];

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
            render_events_panel(ui, &api, &mut events_state, 1.0);
        });
    });

    let mut settings_state = SettingsPanelState::default();
    settings_state.initialized = true;
    settings_state.wizard_open = true;
    let out_settings = ctx.run(RawInput::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            render_settings_panel(ui, &api, &mut settings_state, None, 1.0);
        });
        render_setup_wizard_overlay(ctx, &api, &mut settings_state, None, 1.0);
    });

    !out_vital.shapes.is_empty()
        && !out_chat.shapes.is_empty()
        && !out_events.shapes.is_empty()
        && !out_settings.shapes.is_empty()
}

/// 无头全套运行时自检（供 `--self-check` 与自动化 QA 验收使用，不弹出窗口，绝不泄露用户目录）。
pub fn run_self_check(cfg: &LaunchConfig) -> SelfCheckReport {
    let mut checks = Vec::new();

    // 1. 墨曜极光深色主题构建校验
    let visuals = build_dark_visuals();
    let theme_ok = visuals.dark_mode
        && visuals.panel_fill == palette::BG_VOID
        && visuals.window_fill == palette::BG_CARD;
    checks.push(CheckEntry {
        name: "theme_build",
        ok: theme_ok,
        detail: "Obsidian Aurora dark theme (#080B12 / #0F1420 / #3DD9B3)".to_string(),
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
    let font_ok = !discover_cjk_font_paths().is_empty() && font_report.loaded && prop_has_cjk && mono_has_cjk;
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

    // 8. 零豆腐块矢量图标库与深空暗色控件审计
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
            .all(|d| check_text_no_tofu_symbols(d.short_zh()));
    let dark_widgets_ok = [
        visuals.widgets.noninteractive.bg_fill,
        visuals.widgets.inactive.bg_fill,
        visuals.widgets.inactive.weak_bg_fill,
        visuals.widgets.hovered.bg_fill,
        visuals.widgets.active.bg_fill,
        visuals.widgets.open.bg_fill,
        visuals.widgets.open.weak_bg_fill,
    ]
    .iter()
    .all(|&c| perceived_luma(c) < 95.0);
    checks.push(CheckEntry {
        name: "ui_kit_no_tofu_and_dark_widgets",
        ok: shapes_drawn > 0 && labels_clean && dark_widgets_ok,
        detail: format!(
            "icons={} shapes={} labels_clean={} dark_widgets={}",
            IconKind::ALL.len(),
            shapes_drawn,
            labels_clean,
            dark_widgets_ok
        ),
    });

    // 9. 官方内置应用图标解码 + 全 7 大主工作台 1:1 对齐、无头实渲染与零豆腐块审计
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
    let tabs_parity_ok = WorkspaceTab::ALL.len() == 7 && PluginsHubSubTab::ALL.len() == 3;
    let ext_panels_clean = WorkspaceTab::ALL
        .iter()
        .all(|t| check_text_no_tofu_symbols(t.label_zh()))
        && PluginsHubSubTab::ALL
            .iter()
            .all(|s| check_text_no_tofu_symbols(s.label_zh()))
        && CHAT_PANEL_UI_LABELS
            .iter()
            .all(|s| check_text_no_tofu_symbols(s))
        && EVENTS_PANEL_UI_LABELS
            .iter()
            .all(|s| check_text_no_tofu_symbols(s))
        && SETTINGS_PANEL_UI_LABELS
            .iter()
            .all(|s| check_text_no_tofu_symbols(s));
    let headless_panels_ok = verify_headless_primary_panels_render(&cfg.base_url);
    checks.push(CheckEntry {
        name: "primary_app_icon_and_full_parity",
        ok: icon_ok && tabs_parity_ok && ext_panels_clean && headless_panels_ok,
        detail: format!(
            "icon={}x{} tabs={} plugins_hub_subtabs={} ext_labels_clean={} headless_panels={}",
            icon_w,
            icon_h,
            WorkspaceTab::ALL.len(),
            PluginsHubSubTab::ALL.len(),
            ext_panels_clean,
            headless_panels_ok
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
        target_url: cfg.base_url.clone(),
    }
}

pub fn verify_all_api_models_deserialize() -> bool {
    let health_json = r#"{"ok":true,"service":"agent-soul-core","version":"1.5.0","pid":1234,"port":7310,"kernel":{"available":true,"ready":true,"pid":5678,"port":55123,"rssMb":14.2,"sessions":42,"rows":10800},"aurabot":{"state":"mounted","ready":true},"llmReady":true,"llmUsable":true,"model":"deepseek-chat","protocol":"openai","keySource":"dpapi:deepseek-official","sessions":42,"control":{"ok":true,"hostCount":1,"hosts":[]},"dataDirTail":"agent-soul/data"}"#;
    let status_json = r#"{"at":"2026-12-02T00:00:00Z","tookMs":45,"core":{"pid":1234,"uptimeSec":300,"rssMB":88},"watermarks":{"lead":{"ok":true,"pct":42.5},"active":{"ok":true,"count":2},"mirror":{"ok":true,"pct":12.1}},"layers":{"echo":{"key":"echo","name":"ECHO","level":"ok","items":[{"label":"会话容器","value":42,"unit":"个"}]}}}"#;
    let harnesses_json = r#"{"ok":true,"total":5,"installedCount":2,"connectedCount":1,"harnesses":[{"id":"dsh","name":"DeepSeek Harness","installed":true,"connected":true},{"id":"antigravity","name":"Antigravity","installed":true,"connected":false}]}"#;
    let search_json = r#"{"ok":true,"query":"soul","engine":"rust","tookMs":4,"hits":[{"sessionId":"s1","seq":7,"snippet":"hello soul world"}]}"#;
    let plugins_json = r#"{"ok":true,"total":3,"active":3,"disabled":0,"faulted":0,"dynamicTools":5,"dynamicRoutes":3,"plugins":[{"id":"peer-watchdog","name":"双核互备自愈看护","version":"1.0.0","enabled":true,"status":"active","rev":2,"counts":{"tools":3,"routes":3}}],"snapshots":[{"id":"snap-1","reason":"manual"}]}"#;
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
        let v = build_dark_visuals();
        assert!(v.dark_mode);
        assert_eq!(v.panel_fill, egui::Color32::from_rgb(0x08, 0x0B, 0x12));
        assert_eq!(v.window_fill, egui::Color32::from_rgb(0x0F, 0x14, 0x20));
        assert_eq!(palette::NEON_CYAN, egui::Color32::from_rgb(0x3D, 0xD9, 0xB3));
        assert_eq!(palette::ICE_BLUE, egui::Color32::from_rgb(0x76, 0xA9, 0xFA));
        assert_eq!(palette::VIOLET, egui::Color32::from_rgb(0xA7, 0x8B, 0xFA));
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
        assert_eq!(Live2DState::hit_test_hotspot(0.50, 0.14), Some(HotspotZone::HeadPat));
        assert_eq!(
            Live2DState::hit_test_hotspot(0.28, 0.24),
            Some(HotspotZone::HairpinButterfly)
        );
        assert_eq!(Live2DState::hit_test_hotspot(0.50, 0.60), Some(HotspotZone::Body));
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
        // 1. 全部 19 种矢量图标与核心玻璃组件可无头渲染，无 panic 且产出图元
        assert_eq!(IconKind::ALL.len(), 19);
        let shapes = verify_headless_ui_kit_render();
        assert!(shapes > 0, "无头渲染 19 种矢量图标与玻璃组件应生成有效图元");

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
        let v = build_dark_visuals();
        assert!(v.dark_mode);

        let dark_surfaces: [(&str, Color32); 15] = [
            ("panel_fill", v.panel_fill),
            ("window_fill", v.window_fill),
            ("faint_bg_color", v.faint_bg_color),
            ("extreme_bg_color", v.extreme_bg_color),
            ("code_bg_color", v.code_bg_color),
            ("selection.bg_fill", v.selection.bg_fill),
            ("noninteractive.bg_fill", v.widgets.noninteractive.bg_fill),
            ("noninteractive.weak_bg_fill", v.widgets.noninteractive.weak_bg_fill),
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
                "控件底色 {name} ({col:?}) 亮度 {luma:.1} 过高，必须处于深空暗色域，禁止白底/亮灰控件"
            );
        }

        let primary_text = v.override_text_color.expect("应设置高对比主文本色");
        assert!(
            perceived_luma(primary_text) > 200.0,
            "深空暗玻璃下主文字色亮度应高于 200"
        );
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

        let reject_promise = r#"{"ok":false,"code":"PROMISE_HUMAN_REQUIRED","message":"写入 promise 必须人工确认"}"#;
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
        assert!(ho.ok && !ho.topic_shifted && (ho.continuity - 0.68).abs() < 1e-6 && ho.reclaimed == 1);
        let pushed = ho.pushed.as_ref().unwrap();
        assert_eq!(pushed.reasoning_trace.len(), 2);

        let ack_json = r#"{"ok":true,"acknowledged":true,"updated":1,"ptr":"log:demo-s1#seq=12"}"#;
        let ha: HmmActionResponse = serde_json::from_str(ack_json).unwrap();
        assert!(ha.ok && ha.acknowledged == Some(true) && ha.updated == Some(1));
    }

    #[test]
    fn test_16_panels_zero_tofu_and_headless_render() {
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

        // 2. 源码级零豆腐块断言：panels.rs 所有代码（不含注释）严禁出现禁用 Emoji / 箭头符号
        let src = include_str!("panels.rs");
        for (line_no, line) in src.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed.starts_with("//") {
                continue;
            }
            assert!(
                check_text_no_tofu_symbols(line),
                "panels.rs 第 {} 行检出易乱码 Unicode/Emoji/箭头符号: {}",
                line_no + 1,
                trimmed
            );
        }

        // 3. 无头实际渲染全部 5 大工作台（含 ECHO 全部 3 个子页），验证零 panic 且产出有效图元
        let api = ApiHub::new("http://127.0.0.1:7310".to_string(), None).unwrap();
        let mut state = PanelsState::default();
        let latency_hist = vec![14.0_f32, 18.0, 12.0, 21.0, 15.0];
        let ctx = egui::Context::default();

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
                render_vital_panel(ui, &api, true, Some(15), &latency_hist, None, None, None, 1.2);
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

        // 1. 校验 7 大主导航、PluginsHub 3 子页与三联新面板全部静态文案 100% 零豆腐块
        assert_eq!(WorkspaceTab::ALL.len(), 7);
        assert_eq!(PluginsHubSubTab::ALL.len(), 3);
        for tab in WorkspaceTab::ALL {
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
        for label in SETTINGS_PANEL_UI_LABELS {
            assert!(
                check_text_no_tofu_symbols(label),
                "settings_panel.rs 标签含易乱码符号: {label}"
            );
        }

        // 2. 官方应用图标与 9/9 自检全量通过校验
        let icon = load_embedded_app_icon().expect("官方内嵌图标应成功解码");
        assert!(icon.width >= 64 && icon.height >= 64);
        let args = vec!["AgentSoulNative.exe".into(), "--self-check".into()];
        let cfg = LaunchConfig::parse_from(&args, |_| None).unwrap();
        let report = run_self_check(&cfg);
        assert!(report.ok, "9 项自检应全部通过: {:?}", report.checks);
        assert_eq!(report.checks.len(), 9, "应包含完整 9 项主程序自检");
        assert!(report
            .checks
            .iter()
            .any(|c| c.name == "primary_app_icon_and_full_parity" && c.ok));

        // 3. 无头 egui::Context 真实渲染 chat_panel / events_panel / settings_panel / setup_wizard / vital 3子页
        let api = ApiHub::new("http://127.0.0.1:7310".to_string(), None).unwrap();
        let ctx = egui::Context::default();

        let mut chat_state = ChatPanelState::default();
        chat_state.initialized = true;
        let out_chat = ctx.run(RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                render_chat_panel(ui, &api, &mut chat_state, None, None, 1.2);
            });
        });
        assert!(!out_chat.shapes.is_empty(), "无头渲染 chat_panel 应产出有效图元");

        let mut events_state = EventsPanelState::default();
        events_state.initialized = true;
        for sub in EventsSubTab::ALL {
            events_state.sub_tab = sub;
            let out_ev = ctx.run(RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    render_events_panel(ui, &api, &mut events_state, 1.2);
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
        assert!(settings.setup_status.as_ref().map(|s| !s.completed).unwrap_or(false));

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
        assert!(chat.tool_trace.iter().any(|t| t.name == "soul_echo_search" && t.parallel));
    }
}
