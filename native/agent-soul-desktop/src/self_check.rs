use crate::config::{
    discover_assets, discover_cjk_font_paths, validate_target_url, LaunchConfig, APP_VERSION,
};
use crate::live2d::{HotspotZone, Live2DAction, Live2DState};
use crate::models::{
    DualCoreStatusResponse, FederationPeersResponse, HarnessesResponse, HealthResponse,
    HostLinkState, PluginsViewResponse, SearchResponse, StatusResponse,
};
use crate::theme::{build_cjk_font_definitions, build_dark_visuals, palette};
use egui::pos2;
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
        && HostLinkState::classify(false, true) != HostLinkState::Connected;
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
}
