#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![recursion_limit = "256"]

mod affective;
mod api;
#[cfg(test)]
mod api_contract_gate;
mod aurabot_ui;
mod chat_panel;
mod command_palette;
mod config;
mod events_panel;
mod frame_profiler;
mod frame_scheduler;
mod galaxy;
mod github_feedback_ui;
mod hardware_profile;
mod ion;
#[allow(dead_code)]
mod ion_tokens;
mod lifecycle;
mod liquid_glass;
mod live2d;
mod models;
mod notify;
mod panels;
pub mod pet_hit_mask;
mod self_check;
mod settings_panel;
mod setup_wizard;
mod soul_gfx;
mod spotlight_tour;
mod soulrig_stage;
mod stage;
mod theme;
mod theme_center;
pub mod theme_runtime_v11;
mod tide_r2;
mod ui_assets;
mod ui_kit;
mod ui_motion;
mod ui_recovery;
mod update_ui;
mod updater_ui;
mod vm_panel;
mod wallpaper;
mod workspace;
// Powertools 设计稿融合：Onyx Token + 嵌入遥测 + 仪表盘浮窗
mod onyx;
mod powertools;

use api::{ApiEvent, ApiExtEvent, ApiHub, EchoSurface};
use chat_panel::{
    render_chat_panel_with_companion, ChatCompanionContext, ChatEntry, ChatPanelState,
    WorkspaceCrossNav,
};
use command_palette::CommandPaletteState;
use config::{load_runtime_app_icon, validate_target_url, LaunchConfig, APP_VERSION};
use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Id, Key, Layout,
    Margin, Modifiers, Order, Rect, RichText, ScrollArea, Sense, Shape, Stroke, StrokeKind, Ui,
    Vec2, ViewportBuilder, ViewportCommand, ViewportId, WindowLevel,
};
use events_panel::{render_events_panel, EventsPanelState, EventsSubTab};
use galaxy::GalaxyDimension;
use github_feedback_ui::{render_github_feedback_modal, GithubFeedbackAction, GithubFeedbackState};
use lifecycle::{
    has_saved_desktop_prefs, load_close_window_behavior, load_desktop_custom_theme_snapshot,
    load_core_theme_revision, load_pending_core_theme_intent,
    load_desktop_explicit_theme_overrides_in_dir, load_desktop_role_quick_prefs,
    load_desktop_shell_mode_pref, load_desktop_ui_preset_pref,
    load_desktop_ui_preset_layout_pref,
    load_desktop_theme_key_pref, load_desktop_theme_overrides_in_dir, load_desktop_theme_pref,
    load_low_power_lite_prefs, load_setup_wizard_completed, load_skipped_update_version,
    load_spotlight_tour_completed, load_theater_centered_pref, load_tide_arc_restore_pref,
    load_workspace_layout_pref, resolve_desktop_prefs_dir, save_close_window_behavior,
    save_desktop_explicit_theme_overrides_in_dir, save_desktop_ion_window_mode_pref,
    save_desktop_role_quick_prefs, save_desktop_shell_mode_pref,
    save_desktop_ui_preset_pref, save_desktop_ui_preset_layout_pref,
    save_desktop_theme_key_pref, save_desktop_theme_overrides_in_dir, save_desktop_theme_pref,
    save_core_theme_revision, save_pending_core_theme_intent,
    save_low_power_lite_prefs, save_setup_wizard_completed, save_skipped_update_version,
    save_spotlight_tour_completed, save_theater_centered_pref, save_tide_arc_restore_pref,
    save_workspace_layout_pref,
    spawn_relaunch_self, CloseWindowBehavior, CoreLifecycle, CoreOwnership, GlobalHotkeyService,
    LowPowerLitePrefs, PendingCoreThemeIntent, RoleQuickPrefs, SingleInstanceGuard,
    SingleInstanceOutcome, SystemTrayIcon, TrayAction, WorkspaceLayoutPrefs,
};
use live2d::{
    render_live2d_stage_full, render_live2d_stage_v24, Live2DAction, Live2DState,
    Live2DTextureBank, StageDeckAction, StageDeckTabTarget, StageTelemetryContext,
};
use models::{
    AvatarsListResponse, HarnessesResponse, HealthResponse, StatusLayer, StatusResponse,
    TurnStreamEvent,
};
use panels::{
    governance_panel::{render_governance_panel, GovernancePanelState},
    render_cognitive_panel_with_actions, render_committee_panel, render_dejavu_panel,
    render_dualcore_panel, render_echo_panel, render_federation_panel, render_plugins_panel,
    render_team_panel, render_vital_panel_with_state, AlwaysOnIntentAction, CognitiveSubTab,
    EchoSubTab, PanelsState, TeamRoomId, VitalSubTab,
};
use settings_panel::{
    render_settings_panel_with_addons, render_setup_wizard_overlay, SettingsPanelState,
    SettingsSubTab,
};
use setup_wizard::{
    build_wizard_config_patch, build_wizard_setup_save_payload, render_setup_wizard_modal,
    should_auto_open_setup_wizard, SetupWizardAction, SetupWizardState, SetupWizardStep,
};
use soulrig_stage::{
    ambient_light_for_palette, find_motion_spec, FloatingRigGlSlot, SoulRigStageController,
    BUILTIN_MOTION_SPECS, QUICK_COMPANION_MOTION_IDS,
};
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
#[cfg(test)]
use theme::install_cjk_fonts;
use theme::{
    active_palette, active_theme, active_theme_overrides, apply_theme_for,
    apply_theme_with_overrides, palette, set_active_desktop_shell_mode, BackdropMode,
    DesktopShellMode, FontLoadReport, ThemeId, ThemeOverrides,
};
use theme_center::{ThemeCenterAction, ThemeCenterAssets, ThemeCenterState, ThemeCenterTab};
use updater_ui::{
    render_dual_channel_update_popup, DualChannelUpdaterAction, DualChannelUpdaterState,
};
use ui_assets::P3rWallpaperCatalog;
use ui_kit::{
    action_pill_button, layer_dock_pill, measure_action_pill_width, measure_nav_pill_in_tray_width,
    nav_pill_button_in_tray, paint_fading_hairline, paint_glass_panel_into_slot, paint_icon,
    paint_metric_ring, paint_pill_tray_into_slot, paint_radial_glow, paint_sparkline,
    paint_spring_nav_capsule_into_slot, paint_themed_control_surface, status_beacon,
    toggle_pill_switch, ControlRole, IconKind,
};
use ui_recovery::{
    reconnect_toast_text, CoreLinkState, CoreRecoveryTracker, HealthProbeOutcome, HealthTransition,
};

fn toggle_f8_shell(shell_mode: DesktopShellMode) -> DesktopShellMode {
    match shell_mode {
        DesktopShellMode::Classic => DesktopShellMode::TideArc,
        DesktopShellMode::TideArc => DesktopShellMode::Classic,
    }
}

fn ui_preset_shell_mode(preset: &str) -> DesktopShellMode {
    match preset.trim().to_ascii_lowercase().as_str() {
        "classic" => DesktopShellMode::Classic,
        _ => DesktopShellMode::TideArc,
    }
}

fn capture_low_power_restore_snapshot(
    prefs: &mut LowPowerLitePrefs,
    theme_center: &ThemeCenterState,
) {
    let overrides = theme_center.persisted_overrides.clone().sanitized();
    prefs.restore_theme = Some(theme_center.persisted_theme);
    prefs.restore_theme_key = Some(theme_center.persisted_theme_key.as_str().to_string());
    prefs.restore_overrides = Some(overrides.clone());
    prefs.restore_shell_mode = Some(theme_center.persisted_shell_mode);
    prefs.restore_ui_preset = Some(theme_center.persisted_ui_preset.clone());
    prefs.restore_ui_preset_layout = Some(theme_center.persisted_ui_preset_layout.clone());
    prefs.restore_motion_mode = Some(overrides.motion_mode);
    prefs.restore_backdrop_mode = Some(overrides.backdrop_mode);
}

fn p3r_cast_overrides(
    base: &ThemeOverrides,
    cast_id: &str,
    wallpaper_slug: Option<&str>,
) -> ThemeOverrides {
    let mut next = base.clone();
    next.p3r_cast_id = Some(cast_id.to_string());
    next.p3r_wallpaper_slug = wallpaper_slug.map(str::to_string);
    next.palette_theme_id = None;
    next.backdrop_mode = BackdropMode::Image;
    next.sanitized()
}

fn is_core_theme_revision_stale(confirmed_revision: Option<u64>, candidate_revision: u64) -> bool {
    confirmed_revision.is_some_and(|confirmed| candidate_revision < confirmed)
}

#[cfg(test)]
mod v423_f8_tests {
    use super::{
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
use update_ui::{
    render_update_modal, render_update_status_pill, UpdatePillClick, UpdateUiAction, UpdateUiState,
};
use wallpaper::WallpaperMountState;

/// 供自检审计的全局固定 Chrome 文案清单（严禁出现任何易乱码 Unicode/Emoji 符号）
#[allow(dead_code)]
pub(crate) const CHROME_UI_LABELS: &[&str] = &[
    "AgentSoul",
    "灵境",
    "灵境舞台",
    "系统体征",
    "对话",
    "团队",
    "团队指挥台",
    "委员会审议详情",
    "认知",
    "认知与情绪",
    "记忆",
    "记忆中枢",
    "既视感认识卡",
    "体征",
    "ECHO",
    "既视感",
    "AuraBot",
    "灵犀",
    "恢复交互",
    "事件",
    "委员会",
    "插件",
    "设置",
    "主题中心",
    "指令板 Ctrl+K",
    "新手向导",
    "微内核插件工坊",
    "Harness · 双核自愈 & MCP Hub",
    "跨平台联邦星图 & 自愈直投",
    "同步遥测",
    "同步",
    "刷新",
    "刷新当前页面",
    "重启 AgentSoul",
    "检查更新",
    "反馈 / 提 Issue",
    "关窗停 Core",
    "进入工作台",
    "返回灵境",
    "Token 就绪",
    "仅只读",
    "Web 面板",
    "星穹",
    "天青",
    "仪轨",
    "棱镜",
    "鲸歌",
    "温室",
    "星象",
    "暖暮",
    "悬浮桌宠",
    "解穿透",
    "伴随态",
    "展开主窗",
    "灵犀极速唤起",
    "ECHO 检索",
    "快捷跳转工作台",
    "切换世界主题",
    "退出伴随态",
    "进入伴随态",
    "灵魂方舟",
    "穿透",
    "贴角",
    "主窗",
    "更多动作",
    "工作台",
    "记忆",
    "工具",
    "自动化",
    "协作",
    "扩展",
    "治理",
    "回家",
    "陪伴",
    "专注",
    "角色快调",
    "进入全屏灵境舞台",
    "系统体征",
];

/// 激进方案 B 中央灵动岛 3 大直觉主域（工作台 / 记忆 / 工具）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PrimaryNavDomain {
    Workspace,
    Memory,
    Tools,
}

impl PrimaryNavDomain {
    pub(crate) const ALL: [Self; 3] = [Self::Workspace, Self::Memory, Self::Tools];

    pub(crate) fn label_zh(self) -> &'static str {
        match self {
            Self::Workspace => "工作台",
            Self::Memory => "记忆",
            Self::Tools => "工具",
        }
    }

    pub(crate) fn icon(self) -> IconKind {
        match self {
            Self::Workspace => IconKind::Sparkles,
            Self::Memory => IconKind::SearchEcho,
            Self::Tools => IconKind::PluginCube,
        }
    }

    pub(crate) fn accent(self) -> Color32 {
        let tp = active_palette();
        match self {
            Self::Workspace => tp.accent_primary,
            Self::Memory => tp.accent_secondary,
            Self::Tools => tp.accent_highlight,
        }
    }
}

/// 方案 B「工具」统一聚合容器左侧 180px 紧凑导航轨 4 个直觉子区。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ToolsSubSection {
    Automation,    // 自动化（原 Events / AuraBot / QQ）
    Collaboration, // 协作（原 Team / Swarm v2 / 委员会 / 聊天室）
    Extensions,    // 扩展（原 PluginsHub / 插件工坊 / MCP / 联邦）
    Governance,    // 治理（JOUSKA 四大运维台账）
}

impl ToolsSubSection {
    pub(crate) const ALL: [Self; 4] = [
        Self::Automation,
        Self::Collaboration,
        Self::Extensions,
        Self::Governance,
    ];

    pub(crate) fn label_zh(self) -> &'static str {
        match self {
            Self::Automation => "自动化",
            Self::Collaboration => "协作",
            Self::Extensions => "扩展",
            Self::Governance => "治理",
        }
    }

    pub(crate) fn subtitle_zh(self) -> &'static str {
        match self {
            Self::Automation => "AuraBot · QQ · 唤醒",
            Self::Collaboration => "Swarm · 委员会 · 群聊",
            Self::Extensions => "插件 · MCP · 联邦",
            Self::Governance => "观察 · 维护 · 规则 · 验收",
        }
    }

    pub(crate) fn icon(self) -> IconKind {
        match self {
            Self::Automation => IconKind::VoiceWave,
            Self::Collaboration => IconKind::FederationMesh,
            Self::Extensions => IconKind::PluginCube,
            Self::Governance => IconKind::DualCoreShield,
        }
    }

    pub(crate) fn accent(self) -> Color32 {
        let tp = active_palette();
        match self {
            Self::Automation => tp.semantic_warn,
            Self::Collaboration => tp.seal_red,
            Self::Extensions => tp.accent_secondary,
            Self::Governance => tp.accent_primary,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WorkspaceTab {
    Chat,       // ① 对话：原生真 SSE 流式对话 & 三栏工作台
    Stage,      // ② 灵境：灵境活体舞台 | 系统体征（体征与宿主 / 换气自愈 / 自主运行）
    Echo,       // ③ 记忆：记忆中枢 (ECHO/星图/墨/HMM/索引/体检/日记) | 认知与情绪 | 既视感认识卡
    Team,       // ④ 团队：Swarm 编队 + Committee 委员会统一指挥台与审议详情
    Events,     // ⑤ AuraBot：AuraBot 4 步向导与工坊 / QQ 打通 / 唤醒台账 / 向你提问 / 事件出站
    PluginsHub, // ⑥ 插件：微内核插件工坊 / Harness 双核自愈 & MCP Hub / 跨平台联邦星图
    Settings,   // ⑦ 设置：LLM 供应商 / 主题中心 / 手机配对 / 灵魂方舟
    // ── 历史兼容路由变体：switch_to_tab 自动归并至上述 7 大正交主域，绝不再冒出第 8 隐藏 Tab ──
    Vital,     // 自动路由 -> Stage (系统体征)
    Cognitive, // 自动路由 -> Echo (认知与情绪)
    DejaVu,    // 自动路由 -> Echo (既视感认识卡)
    Committee, // 自动路由 -> Team (委员会审议详情)
}

impl WorkspaceTab {
    /// 顶栏常驻 7 大正交主域（零隐藏降级、零临时第 8 位 Tab、1366px 舒朗留白）：
    /// 对话 / 灵境 / 记忆 / 团队 / AuraBot / 插件 / 设置
    pub(crate) const ALL: [Self; 7] = [
        Self::Chat,
        Self::Stage,
        Self::Echo,
        Self::Team,
        Self::Events,
        Self::PluginsHub,
        Self::Settings,
    ];

    pub(crate) const PLUGIN_TABS: [Self; 4] =
        [Self::Vital, Self::Cognitive, Self::DejaVu, Self::Committee];

    pub(crate) fn nav_index(self) -> i32 {
        match self {
            Self::Chat => 0,
            Self::Stage | Self::Vital => 1,
            Self::Echo | Self::Cognitive | Self::DejaVu => 2,
            Self::Team | Self::Committee => 3,
            Self::Events => 4,
            Self::PluginsHub => 5,
            Self::Settings => 6,
        }
    }

    /// 第 13 旗舰主题（终末纪元 · Endfield）多阶段战术光幕切屏目标页极简工业代号（纯 ASCII，100% 零豆腐块）。
    pub(crate) fn endfield_sector_code(self) -> &'static str {
        match self {
            Self::Chat => "SEC-01 // CHAT",
            Self::Stage | Self::Vital => "SEC-02 // STAGE",
            Self::Echo | Self::Cognitive | Self::DejaVu => "SEC-03 // MEMORY",
            Self::Team | Self::Committee => "SEC-04 // SWARM",
            Self::Events => "SEC-05 // AURABOT",
            Self::PluginsHub => "SEC-06 // PLUGINS",
            Self::Settings => "SEC-07 // SYSTEM",
        }
    }

    pub(crate) fn label_zh(self) -> &'static str {
        match self {
            Self::Chat => "对话",
            Self::Stage => "灵境",
            Self::Echo => "记忆",
            Self::Team => "团队",
            Self::Events => "AuraBot",
            Self::PluginsHub => "插件",
            Self::Settings => "设置",
            Self::Vital => "系统体征",
            Self::Cognitive => "认知与情绪",
            Self::DejaVu => "既视感认识卡",
            Self::Committee => "委员会审议详情",
        }
    }

    pub(crate) fn icon(self) -> IconKind {
        match self {
            Self::Chat => IconKind::Sparkles,
            Self::Stage => IconKind::Galaxy,
            Self::Echo => IconKind::SearchEcho,
            Self::Team => IconKind::FederationMesh,
            Self::Events => IconKind::VoiceWave,
            Self::PluginsHub => IconKind::PluginCube,
            Self::Settings => IconKind::ArkShield,
            Self::Vital => IconKind::VitalPulse,
            Self::Cognitive => IconKind::EyeDejaVu,
            Self::DejaVu => IconKind::EyeDejaVu,
            Self::Committee => IconKind::CommitteeGroup,
        }
    }

    #[allow(dead_code)]
    pub(crate) fn badge_id(self) -> &'static str {
        match self {
            Self::Chat => "inspiration_spark",
            Self::Stage => "compass_astrolabe",
            Self::Team => "agent_fleet",
            Self::Cognitive | Self::DejaVu => "crescent_wave_moon",
            Self::Echo => "echo_constellation",
            Self::Events => "obsidian_inkstone",
            Self::Settings => "security_shield",
            Self::Vital => "jade_pendant",
            Self::PluginsHub => "ink_brush_quill",
            Self::Committee => "cinnabar_seal_hun",
        }
    }

    pub(crate) fn accent(self) -> Color32 {
        let tp = active_palette();
        match self {
            Self::Stage => tp.semantic_ok,
            Self::Chat => tp.accent_primary,
            Self::Team => tp.seal_red,
            Self::Cognitive => tp.semantic_ok,
            Self::Vital => tp.accent_highlight,
            Self::Echo => tp.accent_secondary,
            Self::DejaVu => tp.semantic_ok,
            Self::Events => tp.semantic_warn,
            Self::Committee => tp.seal_red,
            Self::PluginsHub => tp.seal_red,
            Self::Settings => tp.accent_secondary,
        }
    }

    /// 各非星系工作台对应的深空氛围底光主题色
    #[allow(dead_code)]
    fn backdrop_accent(self) -> Color32 {
        let tp = active_palette();
        match self {
            Self::Stage => tp.accent_highlight,
            Self::Chat => palette::mix_color(tp.accent_secondary, tp.accent_primary, 0.36, 255),
            Self::Team => palette::mix_color(tp.seal_red, tp.accent_primary, 0.36, 255),
            Self::Cognitive => palette::mix_color(tp.semantic_ok, tp.accent_secondary, 0.40, 255),
            Self::Vital => tp.accent_highlight,
            Self::Echo => tp.accent_secondary,
            Self::DejaVu => palette::mix_color(tp.accent_highlight, tp.accent_secondary, 0.44, 255),
            Self::Events => palette::mix_color(
                crate::theme::active_palette().semantic_warn,
                tp.accent_primary,
                0.42,
                255,
            ),
            Self::Committee => palette::mix_color(
                crate::theme::active_palette().seal_red,
                tp.accent_primary,
                0.42,
                255,
            ),
            Self::PluginsHub => palette::mix_color(
                crate::theme::active_palette().accent_highlight,
                tp.accent_primary,
                0.46,
                255,
            ),
            Self::Settings => palette::mix_color(tp.text_primary, tp.accent_secondary, 0.58, 255),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PluginsHubSubTab {
    Plugins,
    DualCore,
    Federation,
    SoulVm,
}

impl PluginsHubSubTab {
    pub(crate) const ALL: [Self; 4] = [
        Self::Plugins,
        Self::DualCore,
        Self::Federation,
        Self::SoulVm,
    ];

    pub(crate) fn label_zh(self) -> &'static str {
        match self {
            Self::Plugins => "微内核插件工坊",
            Self::DualCore => "Harness · 双核自愈 & MCP Hub",
            Self::Federation => "跨平台联邦星图 & 自愈直投",
            Self::SoulVm => "灵境虚拟机",
        }
    }

    fn icon(self) -> IconKind {
        match self {
            Self::Plugins => IconKind::PluginCube,
            Self::DualCore => IconKind::DualCoreShield,
            Self::Federation => IconKind::FederationMesh,
            Self::SoulVm => IconKind::Layers,
        }
    }

    fn accent(self) -> Color32 {
        match self {
            Self::Plugins => crate::theme::active_palette().accent_secondary,
            Self::DualCore => crate::theme::active_palette().semantic_warn,
            Self::Federation => crate::theme::active_palette().seal_red,
            Self::SoulVm => crate::theme::active_palette().accent_primary,
        }
    }
}

/// 灵境主域页内双轻切换：灵境舞台 | 系统体征（收拢原隐藏 Vital 3 子页）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StageSubTab {
    Live2D,
    Vital,
}

impl StageSubTab {
    pub(crate) const ALL: [Self; 2] = [Self::Live2D, Self::Vital];

    pub(crate) fn label_zh(self) -> &'static str {
        match self {
            Self::Live2D => "灵境舞台",
            Self::Vital => "系统体征",
        }
    }

    fn icon(self) -> IconKind {
        match self {
            Self::Live2D => IconKind::Galaxy,
            Self::Vital => IconKind::VitalPulse,
        }
    }

    fn accent(self) -> Color32 {
        let tp = active_palette();
        match self {
            Self::Live2D => tp.semantic_ok,
            Self::Vital => tp.accent_highlight,
        }
    }
}

/// 记忆主域页内子域切换：记忆中枢 (ECHO/星图/墨/HMM/索引/体检/日记) | 认知与情绪 | 既视感认识卡
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MemoryViewTab {
    Echo,
    Cognitive,
    DejaVu,
}

impl MemoryViewTab {
    pub(crate) const ALL: [Self; 3] = [Self::Echo, Self::Cognitive, Self::DejaVu];

    pub(crate) fn label_zh(self) -> &'static str {
        match self {
            Self::Echo => "记忆中枢",
            Self::Cognitive => "认知与情绪",
            Self::DejaVu => "既视感认识卡",
        }
    }

    fn icon(self) -> IconKind {
        match self {
            Self::Echo => IconKind::SearchEcho,
            Self::Cognitive => IconKind::EyeDejaVu,
            Self::DejaVu => IconKind::Sparkles,
        }
    }

    fn accent(self) -> Color32 {
        let tp = active_palette();
        match self {
            Self::Echo => tp.accent_secondary,
            Self::Cognitive => tp.semantic_ok,
            Self::DejaVu => tp.accent_highlight,
        }
    }
}

/// 团队主域视图：默认统一「团队作战群聊室」（融合 Swarm + Codex 专家台 + Committee），
/// 仅在点击「14态 DAG 详图」时按需切入委员会深度状态机并支持一键返回。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TeamViewTab {
    Unified,
    ChatRoom,
    Committee,
}

#[allow(dead_code)]
impl TeamViewTab {
    pub(crate) const ALL: [Self; 3] = [Self::Unified, Self::ChatRoom, Self::Committee];

    pub(crate) fn label_zh(self) -> &'static str {
        match self {
            Self::Unified => "团队指挥台",
            Self::ChatRoom => "群聊室",
            Self::Committee => "委员会审议详情",
        }
    }

    fn icon(self) -> IconKind {
        match self {
            Self::Unified => IconKind::FederationMesh,
            Self::ChatRoom => IconKind::VoiceWave,
            Self::Committee => IconKind::CommitteeGroup,
        }
    }

    fn accent(self) -> Color32 {
        let tp = active_palette();
        match self {
            Self::Unified => tp.accent_secondary,
            Self::ChatRoom => tp.accent_primary,
            Self::Committee => tp.seal_red,
        }
    }
}

#[derive(Debug, Clone)]
struct Toast {
    text: String,
    ok: bool,
    until: Instant,
}

#[derive(Debug, Clone)]
enum FloatingCmd {
    SetLook(f32, f32),
    InteractNormalized(f32, f32),
    PlayMotion(&'static str),
    StopMotion,
    SendQuickChat(String),
    FocusMain,
    TogglePassthrough,
    RestoreInteractive,
    ToggleBossKey,
    CycleCorner,
    CloseFloating,
}

struct FloatingCompanionState {
    doc: Option<Arc<studio_rig::ir::SoulRigDocument>>,
    eval: Option<Arc<studio_rig::eval::EvaluatedFrame>>,
    use_soulrig: bool,
    stage_input: stage::StageAffectiveInput,
    theme: ThemeId,
    voice_energy: f32,
    bounce: f32,
    whisper: Option<String>,
    active_motion_id: Option<String>,
    passthrough: bool,
    pixel_passthrough_enabled: bool,
    interactive_override: bool,
    boss_key_hidden: bool,
    power_interval_ms: Option<u64>,
    power_sleep_zero_fps: bool,
    vram_secondary_fx_enabled: bool,
    vram_quality_pct: u64,
    hit_mask_snapshot: pet_hit_mask::AlphaHitMask,
    hit_mask_sync_rev: u64,
    pending_passthrough_sync: bool,
    pending_recover_position: bool,
    corner_idx: u8,
    pending_corner_snap: bool,
    show_all_motions: bool,
    quick_chat_open: bool,
    quick_chat_input: String,
    quick_chat_focus_req: bool,
    rig_needs_60fps: bool,
    last_active_60fps: bool,
    hud_alpha: f32,
    elapsed: f32,
    cmds: Vec<FloatingCmd>,
}

impl Default for FloatingCompanionState {
    fn default() -> Self {
        Self {
            doc: None,
            eval: None,
            use_soulrig: false,
            stage_input: stage::StageAffectiveInput::default(),
            theme: ThemeId::default(),
            voice_energy: 0.0,
            bounce: 0.0,
            whisper: None,
            active_motion_id: None,
            passthrough: false,
            pixel_passthrough_enabled: false,
            interactive_override: false,
            boss_key_hidden: false,
            power_interval_ms: None,
            power_sleep_zero_fps: false,
            vram_secondary_fx_enabled: true,
            vram_quality_pct: 100,
            hit_mask_snapshot: pet_hit_mask::AlphaHitMask::new(),
            hit_mask_sync_rev: 0,
            pending_passthrough_sync: false,
            pending_recover_position: false,
            corner_idx: 0,
            pending_corner_snap: false,
            show_all_motions: false,
            quick_chat_open: false,
            quick_chat_input: String::new(),
            quick_chat_focus_req: false,
            rig_needs_60fps: false,
            last_active_60fps: false,
            hud_alpha: 0.0,
            elapsed: 0.0,
            cmds: Vec::new(),
        }
    }
}

fn theme_icon_for(theme: ThemeId) -> IconKind {
    match theme {
        ThemeId::AbyssalBiolume => IconKind::Whale,
        ThemeId::ObsidianPrism => IconKind::Layers,
        ThemeId::SpatialAstralStudy | ThemeId::IonTide => IconKind::MoonGlass,
        ThemeId::NeoCeladonEditorial => IconKind::CeladonLeaf,
        ThemeId::SunlitConservatory => IconKind::VitalPulse,
        ThemeId::AstrolabeLattice => IconKind::Galaxy,
        ThemeId::GoldenDuskStudy => IconKind::VoiceWave,
        ThemeId::GeminiStarcat => IconKind::Sparkles,
        ThemeId::P3rReload => IconKind::Sparkles,
        ThemeId::HorizonPorcelain => IconKind::MoonGlass,
        ThemeId::HorizonVoid => IconKind::Galaxy,
        ThemeId::TideLetterR2 => IconKind::SearchEcho,
        ThemeId::EndfieldIndustrial => IconKind::Layers,
        ThemeId::WeaveLinenDay => IconKind::CeladonLeaf,
        ThemeId::WeaveIndigoNight => IconKind::MoonGlass,
    }
}

/// 为动态着色器背景（Horizon / Endfield）与无壁纸主题合成并缓存一张轻量 96×54 多色柔光渐变纹理，
/// 确保 L1 Dual-Kawase 模糊金字塔永不退化为死单色块。
fn ensure_procedural_l1_ambient_tex(
    ctx: &egui::Context,
    tp: &theme::ThemePalette,
) -> (egui::TextureId, [usize; 2]) {
    let key = format!(
        "v45_l1_ambient_grad_{}_{}",
        tp.id.as_str(),
        if tp.is_light { "l" } else { "d" }
    );
    let cache_id = Id::new(&key);
    if let Some(h) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(cache_id)) {
        return (h.id(), h.size());
    }
    const W: usize = 96;
    const H: usize = 54;
    let mut pixels = Vec::with_capacity(W * H);
    let base = if tp.is_light { tp.surface_0 } else { tp.bg_void };
    let deep = if tp.is_light { tp.surface_1 } else { tp.bg_deep };
    let p_gain = if tp.is_light { 0.22_f32 } else { 0.34_f32 };
    let s_gain = if tp.is_light { 0.18_f32 } else { 0.28_f32 };
    for y in 0..H {
        let v = y as f32 / (H - 1) as f32;
        for x in 0..W {
            let u = x as f32 / (W - 1) as f32;
            let mut col = palette::mix_color(base, deep, (u * 0.35 + v * 0.65).clamp(0.0, 1.0), 255);
            let d1 = ((u - 0.24).powi(2) + (v - 0.22).powi(2)).sqrt();
            let w1 = (1.0 - (d1 / 0.68)).clamp(0.0, 1.0).powi(2) * p_gain;
            if w1 > 0.002 {
                col = palette::mix_color(col, tp.accent_primary, w1, 255);
            }
            let d2 = ((u - 0.78).powi(2) + (v - 0.74).powi(2)).sqrt();
            let w2 = (1.0 - (d2 / 0.72)).clamp(0.0, 1.0).powi(2) * s_gain;
            if w2 > 0.002 {
                col = palette::mix_color(col, tp.accent_secondary, w2, 255);
            }
            pixels.push(col);
        }
    }
    let img = egui::ColorImage {
        size: [W, H],
        pixels,
    };
    let handle = ctx.load_texture(&key, img, egui::TextureOptions::LINEAR);
    let id = handle.id();
    ctx.data_mut(|d| d.insert_temp(cache_id, handle));
    (id, [W, H])
}

/// 查询系统当前鼠标指针物理屏幕坐标（用于已开启 `MousePassthrough(true)` 的浮窗仍可感知指针回到角色不透明区）。
#[cfg(target_os = "windows")]
fn query_os_cursor_screen_pos() -> Option<(f32, f32)> {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let mut pt = POINT { x: 0, y: 0 };
    if unsafe { GetCursorPos(&mut pt) } != 0 {
        Some((pt.x as f32, pt.y as f32))
    } else {
        None
    }
}

#[cfg(not(target_os = "windows"))]
fn query_os_cursor_screen_pos() -> Option<(f32, f32)> {
    None
}

/// 查询主监视器可用工作区逻辑矩形 `(min_x, min_y, max_x, max_y)`（兼顾非零 `work_area.min`，如左侧/顶部任务栏）。
#[cfg(target_os = "windows")]
fn query_primary_work_area_logical(dpi_scale: f32) -> (f32, f32, f32, f32) {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETWORKAREA};
    let scale = if dpi_scale.is_finite() && dpi_scale > 0.1 {
        dpi_scale
    } else {
        1.0
    };
    let mut rc = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    let ok = unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, (&mut rc as *mut RECT).cast(), 0) };
    if ok != 0 && rc.right > rc.left && rc.bottom > rc.top {
        (
            rc.left as f32 / scale,
            rc.top as f32 / scale,
            rc.right as f32 / scale,
            rc.bottom as f32 / scale,
        )
    } else {
        (0.0, 0.0, 1920.0, 1080.0)
    }
}

#[cfg(not(target_os = "windows"))]
fn query_primary_work_area_logical(_dpi_scale: f32) -> (f32, f32, f32, f32) {
    (0.0, 0.0, 1920.0, 1080.0)
}

/// 计算主监视器工作区内的桌宠安全召回坐标（绝不超出四边或落入非零 `work_area.min` 任务栏盲区）。
pub(crate) fn compute_safe_pet_recovery_pos(
    work_area: (f32, f32, f32, f32),
    win_size: Vec2,
    pad: f32,
) -> egui::Pos2 {
    let (min_x, min_y, max_x, max_y) = work_area;
    let safe_w = win_size.x.clamp(200.0, (max_x - min_x).max(200.0));
    let safe_h = win_size.y.clamp(240.0, (max_y - min_y).max(240.0));
    let lo_x = min_x + pad;
    let hi_x = (max_x - safe_w - pad).max(lo_x);
    let lo_y = min_y + pad;
    let hi_y = (max_y - safe_h - pad).max(lo_y);
    pos2(hi_x, hi_y)
}

/// 查找当前进程主窗口的 Win32 `HWND`（供桌面动态壁纸层 WorkerW 挂载/卸载使用）。
#[cfg(target_os = "windows")]
fn find_own_main_hwnd() -> isize {
    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM};
    use windows_sys::Win32::System::Threading::GetCurrentProcessId;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId,
    };

    struct OwnHwndSearch {
        my_pid: u32,
        found: HWND,
    }

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let state = &mut *(lparam as *mut OwnHwndSearch);
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid != state.my_pid {
            return 1;
        }
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 || len > 512 {
            return 1;
        }
        let mut buf = vec![0u16; (len + 1) as usize];
        let copied = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        if copied <= 0 {
            return 1;
        }
        let title = String::from_utf16_lossy(&buf[..copied as usize]);
        if title.starts_with("AgentSoul v") || title.starts_with("AgentSoul Native") {
            state.found = hwnd;
            return 0;
        }
        1
    }

    unsafe {
        let mut state = OwnHwndSearch {
            my_pid: GetCurrentProcessId(),
            found: std::ptr::null_mut(),
        };
        let _ = EnumWindows(
            Some(enum_proc),
            (&mut state as *mut OwnHwndSearch) as LPARAM,
        );
        state.found as isize
    }
}

#[cfg(not(target_os = "windows"))]
fn find_own_main_hwnd() -> isize {
    0
}

/// 提案 A：灵境 ↔ 对话右翼共享坐标镜头推移方向。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HeroMorphDirection {
    StageToChat,
    ChatToStage,
}

/// 提案 A：灵境 ↔ 对话右翼 Live2D 共享坐标镜头推移状态机。
#[derive(Debug, Clone)]
pub(crate) struct HeroStageMorphState {
    pub active: bool,
    pub direction: HeroMorphDirection,
    pub from_rect: Rect,
    pub to_rect: Rect,
    pub rect_spring: ui_motion::RectSpring,
    /// 0.0 -> 1.0 同步淡化进度（供 Reduced 模式 90ms 纯淡入、HUD 分层视差与隐翼退场）
    pub blend_t: f32,
    /// 目标页 Chat 右翼关闭 / Zen / 不在 SoulRig Tab / 窗口 < 1160px 时，优雅侧翼退隐/入场
    pub target_wing_hidden: bool,
}

impl Default for HeroStageMorphState {
    fn default() -> Self {
        Self {
            active: false,
            direction: HeroMorphDirection::StageToChat,
            from_rect: Rect::NOTHING,
            to_rect: Rect::NOTHING,
            rect_spring: ui_motion::RectSpring::default(),
            blend_t: 1.0,
            target_wing_hidden: false,
        }
    }
}

impl HeroStageMorphState {
    /// 首次启动尚无历史注册矩形时，按 45:55 黄金分割公式确定性预测 Stage 角色矩形。
    pub(crate) fn predict_stage_actor_rect(panel_full_rect: Rect) -> Rect {
        if !panel_full_rect.is_finite() || panel_full_rect.width() < 16.0 {
            return Rect::from_min_size(pos2(520.0, 44.0), vec2(680.0, 700.0));
        }
        if panel_full_rect.width() >= 860.0 {
            let left = panel_full_rect.left() + panel_full_rect.width() * 0.43;
            Rect::from_min_max(
                pos2(left, panel_full_rect.top()),
                panel_full_rect.right_bottom(),
            )
        } else {
            panel_full_rect
        }
    }

    /// 按 `workspace/mod.rs` 同源宽度规则确定性预测 Chat 右翼 SoulRig 矩形；
    /// 关闭、Zen 或窄屏切回会话栏时返回 None，避免将人物移到隐藏面板。
    pub(crate) fn predict_chat_wing_rect(
        panel_full_rect: Rect,
        chat: &ChatPanelState,
    ) -> Option<Rect> {
        if !panel_full_rect.is_finite()
            || chat.zen_mode
            || !chat.inspector.open
            || chat.inspector.active_tab != workspace::right_inspector::InspectorTab::SoulRig
        {
            return None;
        }
        let inner = panel_full_rect.shrink(12.0);
        let (_, wing_w) = chat.panel_targets(inner.width(), 8.);
        if wing_w <= 0. {
            return None;
        }
        let tab_bar_h = 36.0_f32;
        Some(Rect::from_min_max(
            pos2(inner.right() - wing_w, inner.top() + tab_bar_h),
            inner.right_bottom(),
        ))
    }

    /// 触发灵境 ↔ 对话共享坐标镜头推移；`MotionMode::Off` 返回 `false`（0ms 瞬切零唤醒）。
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn trigger(
        &mut self,
        direction: HeroMorphDirection,
        panel_rect: Rect,
        registered_stage: Option<Rect>,
        registered_chat_wing: Option<Rect>,
        predicted_chat_wing: Option<Rect>,
        mode: theme::MotionMode,
    ) -> bool {
        if mode == theme::MotionMode::Off {
            self.active = false;
            self.blend_t = 1.0;
            self.target_wing_hidden = predicted_chat_wing.is_none();
            return false;
        }
        let stage_r = registered_stage
            .filter(|r| r.is_finite() && r.width() > 32.0 && r.height() > 32.0)
            .unwrap_or_else(|| Self::predict_stage_actor_rect(panel_rect));
        let wing_visible = predicted_chat_wing.is_some();
        let wing_r = if wing_visible {
            registered_chat_wing
                .filter(|r| r.is_finite() && r.width() > 32.0 && r.height() > 32.0)
                .or(predicted_chat_wing)
                .unwrap_or(stage_r)
        } else {
            // 右翼隐藏：向右边缘偏移 +48px 并缩放 0.92，优雅退隐/入场（零黑闪）
            Rect::from_center_size(stage_r.center() + vec2(48.0, 0.0), stage_r.size() * 0.92)
        };

        let (from_r, to_r) = match direction {
            HeroMorphDirection::StageToChat => (stage_r, wing_r),
            HeroMorphDirection::ChatToStage => (wing_r, stage_r),
        };
        // 若正在推移中途反向打断，无缝从当前实时矩形起跳，不跳变！
        let start_r = if self.active && self.rect_spring.current_rect().width() > 32.0 {
            self.rect_spring.current_rect()
        } else {
            from_r
        };

        self.direction = direction;
        self.from_rect = start_r;
        self.to_rect = to_r;
        self.target_wing_hidden = !wing_visible;
        self.blend_t = 0.0;
        self.active = true;

        if mode == theme::MotionMode::Reduced {
            self.rect_spring.snap(to_r);
        } else {
            self.rect_spring.snap(start_r);
            self.rect_spring
                .set_target(to_r, ui_motion::SpringConfig::HERO_MORPH, mode);
        }
        true
    }

    /// 推移期间收到目标页真实布局矩形时动态纠偏 1–3px，确保落位交接零跳变。
    pub(crate) fn sync_target_rect(&mut self, real_rect: Rect, mode: theme::MotionMode) {
        if !self.active || self.target_wing_hidden || !real_rect.is_finite() {
            return;
        }
        let delta = (real_rect.min - self.to_rect.min)
            .length()
            .max((real_rect.max - self.to_rect.max).length());
        if delta > 0.5 {
            self.to_rect = real_rect;
            self.rect_spring
                .set_target(real_rect, ui_motion::SpringConfig::HERO_MORPH, mode);
        }
    }

    /// 步进一帧推移物理；收敛后自动 `active = false` 返回 `false`（0% CPU 休眠）。
    pub(crate) fn step(&mut self, dt: f32, mode: theme::MotionMode) -> bool {
        if !self.active {
            return false;
        }
        let dt_c = if dt.is_finite() && dt > 0.0 {
            dt.clamp(0.001, 0.05)
        } else {
            1.0 / 60.0
        };
        match mode {
            theme::MotionMode::Off => {
                self.rect_spring.snap(self.to_rect);
                self.blend_t = 1.0;
                self.active = false;
                false
            }
            theme::MotionMode::Reduced => {
                self.rect_spring.snap(self.to_rect);
                self.blend_t = (self.blend_t + dt_c / ui_motion::REDUCED_FADE_SEC).min(1.0);
                if self.blend_t >= 0.999 {
                    self.blend_t = 1.0;
                    self.active = false;
                }
                self.active
            }
            theme::MotionMode::Full => {
                let spring_active = self.rect_spring.step(dt_c, mode);
                let geo_p = self.rect_spring.progress(self.from_rect, self.to_rect);
                if self.target_wing_hidden {
                    self.blend_t = (self.blend_t + dt_c / 0.18).min(1.0);
                    if !spring_active && self.blend_t >= 0.999 {
                        self.blend_t = 1.0;
                        self.active = false;
                    }
                } else {
                    self.blend_t = geo_p;
                    if !spring_active {
                        self.blend_t = 1.0;
                        self.active = false;
                    }
                }
                self.active
            }
        }
    }

    /// 当前推移层的视觉不透明度（常规共享坐标推移始终 `1.0`；隐翼退场渐隐、隐翼入场渐显）。
    pub(crate) fn overlay_alpha(&self, mode: theme::MotionMode) -> f32 {
        if !self.active {
            return 0.0;
        }
        if mode == theme::MotionMode::Reduced {
            return self.blend_t.clamp(0.0, 1.0);
        }
        if self.target_wing_hidden {
            match self.direction {
                HeroMorphDirection::StageToChat => (1.0 - self.blend_t).clamp(0.0, 1.0),
                HeroMorphDirection::ChatToStage => self.blend_t.clamp(0.0, 1.0),
            }
        } else {
            1.0
        }
    }
}

/// 主题切换 240ms 平滑色板插值状态（节流刷新 `set_visuals` + 收敛后触发一次 L1 Blur）。
#[derive(Debug, Clone)]
struct ThemeCrossfadeState {
    active: bool,
    from_theme: ThemeId,
    from_palette: theme::ThemePalette,
    to_palette: theme::ThemePalette,
    last_visuals_t: f32,
}

impl Default for ThemeCrossfadeState {
    fn default() -> Self {
        let cur = active_theme();
        let pal = cur.palette();
        Self {
            active: false,
            from_theme: cur,
            from_palette: pal,
            to_palette: pal,
            last_visuals_t: 1.0,
        }
    }
}

struct AgentSoulApp {
    cfg: LaunchConfig,
    prefs_dir: PathBuf,
    api: ApiHub,
    lifecycle: CoreLifecycle,
    /// 用户点击「稍后」临时隐藏后台旧 Core 版本错配自愈横幅
    core_mismatch_dismissed: bool,
    core_mismatch_open: bool,
    /// 关窗确认弹框是否正在显示（点 X 且行为设为每次询问时置 true）
    close_prompt_open: bool,
    /// 主窗口是否已主动隐藏到系统托盘（用于零能耗休眠、15s 低功耗心跳与托盘左键显隐切换）
    hidden_to_tray: bool,
    /// 上一帧是否处于隐藏/最小化休眠态（恢复到前台时自动补发一次实时遥测刷新）
    was_sleeping_in_tray: bool,
    /// 放行标志：确认彻底退出 / 托盘退出 / 自动更新退出时置 true，避免再次被 CancelClose 拦截
    allow_close: bool,
    /// F-16：因自动更新退出时的临时强制停 Core 标记（不覆盖用户的 `stop_core_on_exit` 持久化偏好）
    force_stop_core_for_update: bool,
    /// 点击 X 时的持久化行为偏好（默认 Ask 每次询问，可选记住隐藏到托盘或彻底退出）
    close_behavior: CloseWindowBehavior,
    /// 关窗确认框内的「记住此选择」勾选框临时态
    close_prompt_remember: bool,
    /// 平滑重启标记：托盘/指令板触发重启时置 true，待退出释放单实例锁后由 `main()` 拉起新实例
    restart_after_exit: Arc<AtomicBool>,
    hotkey_service: GlobalHotkeyService,
    tray_icon: SystemTrayIcon,
    /// P1-2 零每帧堆分配：缓存上次同步到 Win32 托盘的 tooltip 状态元组
    last_tray_tooltip_key: Option<(bool, Option<u64>, bool, Option<String>)>,
    /// P0-6 Events 页动静分离：记录静态配置（config/personas/stickers/modules）上次轮询时刻
    last_events_static_poll: Option<Instant>,
    #[allow(dead_code)]
    font_report: FontLoadReport,
    spring_pool: ui_motion::SpringPool,
    frame_scheduler: Arc<Mutex<frame_scheduler::FrameScheduler>>,
    frame_profiler: frame_profiler::FrameTimeProfiler,
    saved_layout_prefs: WorkspaceLayoutPrefs,
    saved_ui_prefs: config::DesktopUiPrefs,
    vm_panel: vm_panel::VmPanelState,
    tab: WorkspaceTab,
    /// 方向性切 Tab 方向符（`+1.0` 向右切页 / `-1.0` 向左切页），驱动 `SNAPPY_TAB` `±18px` 微位移
    tab_transition_dir: f32,
    /// 最近一帧主工作区矩形（供提案 A `switch_to_tab` 预测锚点与镜头推移）
    last_panel_rect: Rect,
    /// 提案 A：灵境 ↔ 对话右翼共享坐标镜头推移状态机
    hero_morph: HeroStageMorphState,
    /// 主题切换 240ms 平滑色彩插值状态
    theme_xfade: ThemeCrossfadeState,
    plugins_hub_tab: PluginsHubSubTab,
    stage_sub_tab: StageSubTab,
    memory_view_tab: MemoryViewTab,
    team_view_tab: TeamViewTab,
    /// 激进方案 B：工具聚合容器当前子区（自动化 / 协作 / 扩展 / 治理）
    tools_sub_section: ToolsSubSection,
    /// 当工具子区切到「治理」台账时置 true（保持 WorkspaceTab 100% 兼容）
    tools_governance_active: bool,
    /// JOUSKA 四大运维治理台账状态
    governance_panel: GovernancePanelState,
    /// 顶栏左侧角色头像快调轻弹层显隐与偏好（仅作用于当前角色，不改项目与权限）
    role_quick_popover_open: bool,
    role_quick_prefs: RoleQuickPrefs,
    /// 最近一帧顶栏左侧角色头像按钮屏幕坐标（供角色快调轻弹层精准锚定）
    last_avatar_anchor_rect: Option<Rect>,

    // 六层聚焦与详情弹窗动画状态
    focused_dim: Option<GalaxyDimension>,
    last_drawer_dim: Option<GalaxyDimension>,

    // v2.0.0 迷你伴随态、独立无边框透明悬浮桌宠与全局 Alt+Space 灵犀极速唤起浮层状态
    companion_mode: bool,
    saved_normal_size: Vec2,
    companion_input: String,
    floating_companion_open: bool,
    floating_bridge: Arc<Mutex<FloatingCompanionState>>,
    floating_gl: FloatingRigGlSlot,
    floating_stage_ctrl: Arc<Mutex<stage::StageController>>,
    // v4.0.0 Wave 9-B 动态主题运行时 + Wave 10-B 逐像素穿透/功耗/显存/气泡调度引擎
    base_font_defs: egui::FontDefinitions,
    tide_r2_font_defs: egui::FontDefinitions,
    theme_runtime_v11: theme_runtime_v11::DynamicThemeRuntime,
    last_remote_theme_rev_digest: Option<(u64, String)>,
    remote_theme_known_revision: Option<u64>,
    confirmed_core_theme_revision: Option<u64>,
    pending_core_theme_intent: Option<PendingCoreThemeIntent>,
    next_core_theme_request_id: u64,
    core_theme_sync_in_flight: Option<u64>,
    core_theme_inflight_expected_revision: Option<u64>,
    core_theme_sync_retry_count: u8,
    core_theme_sync_next_retry_at: Option<Instant>,
    tide_memory_hub_overview: bool,
    remote_theme_snapshots:
        std::collections::HashMap<String, theme_runtime_v11::ThemeSnapshotRemoteDto>,
    committed_custom_snapshot: Option<theme_runtime_v11::ThemeSnapshotRemoteDto>,
    explicit_theme_overrides: models::ExplicitUserThemeOverrides,
    preview_explicit_overrides_snapshot: Option<models::ExplicitUserThemeOverrides>,
    custom_scene_home_tex: Option<(String, egui::TextureHandle, [usize; 2])>,
    pet_hit_mask: pet_hit_mask::AlphaHitMask,
    pet_power: pet_hit_mask::PetPowerScheduler,
    pet_vram: pet_hit_mask::PetVramBudgeter,
    pet_bubbles: pet_hit_mask::PetBubbleQueue,
    pet_active_bubble: Option<(String, u64)>,
    pet_pixel_passthrough_enabled: bool,
    pet_fullscreen_policy: pet_hit_mask::FullscreenPolicy,
    pet_idle_sleep_sec: u64,
    pet_vram_last_note: Option<String>,
    pet_config_revision: u64,
    pet_started_at: Instant,
    // v2.4 Cinema Rack Focus 双光轨内核诊断弹窗 & 灵境六层星轨展开态
    kernel_diag_open: bool,
    live2d_layer_dock_expanded: bool,
    // v2.2 全局 Ctrl+K / Alt+Space 灵犀指令板 & 公私双轨美术资产缓存
    palette_state: CommandPaletteState,
    v22_assets: ui_assets::V22AssetLocator,
    v22_tex_cache: ui_assets::TextureLruCache,

    // 实时遥测与冷启动自愈状态（全部来自真实 HTTP API）
    online: bool,
    recovery: CoreRecoveryTracker,
    pre_tide_restore: Option<(ThemeId, DesktopShellMode)>,
    shell_mode: DesktopShellMode,
    last_latency_ms: Option<u64>,
    latency_history: Vec<f32>,
    health: Option<HealthResponse>,
    status: Option<StatusResponse>,
    harnesses: Option<HarnessesResponse>,
    elapsed: f32,
    last_poll: Instant,

    // 首启与形象同步一次性标志（防重复弹出或重复刷新）
    setup_wizard_auto_prompted: bool,
    setup_wizard_completed_pref: Option<bool>,
    latest_setup_status: Option<models::SetupStatusResponse>,
    setup_wizard: SetupWizardState,
    spotlight_tour: spotlight_tour::SpotlightTourState,
    initial_avatar_synced: bool,
    avatar_custom_active: bool,

    // v2.5 无痛检测更新状态（启动仅提醒一次 + 底栏胶囊 + 双模式应用）
    update_ui: UpdateUiState,
    // v4.3.2 Wave 11 双轨更新检测状态（稳定版/预览版偏好 + 非侵入式通知浮卡）
    dual_updater: DualChannelUpdaterState,
    dual_updater_boot_triggered: bool,

    // v2.6.0 GitHub 反馈提 Issue / P3R 高清壁纸目录 / WorkerW 壁纸挂载 / P3R 斜切转场 / 情绪流光轮询 / 双端主题热同步
    github_feedback: GithubFeedbackState,
    p3r_wallpapers: P3rWallpaperCatalog,
    wallpaper_mount: Option<WallpaperMountState>,
    p3r_wipe_progress: f32,
    p3r_wipe_from_color: Color32,
    p3r_wipe_to_color: Color32,
    /// v4.3.1 第 13 旗舰主题（终末纪元 × P3R）多阶段电影级战术光幕切屏状态机（420ms Full / 180ms Reduced / 0ms Off，收敛即 0Hz）
    endfield_transition: soul_gfx::EndfieldTransitionState,
    /// v3.2.0 JOUSKA ✦ 一键纯赏壁纸模式（Esc 或点击右下角胶囊立即恢复）
    pure_wallpaper_mode: bool,
    /// v3.2.0 全站对称悬空液璃剧场（「居中平衡」= true ↔ 「铺满全宽」= false，持久化至 desktop-prefs.json）
    theater_centered: bool,
    last_p3r_slug: Option<String>,
    last_p3r_cast: Option<String>,
    last_always_on_poll: Instant,
    last_remote_theme_updated_at: Option<String>,

    live2d_state: Live2DState,
    live2d_bank: Live2DTextureBank,
    soulrig: SoulRigStageController,
    stage_ctrl: stage::StageController,
    /// v3.1.0 纯白极简低功耗模式状态与本机硬件检测画像
    low_power_lite_mode: bool,
    low_power_prefs: LowPowerLitePrefs,
    local_hardware: hardware_profile::LocalHardwareSnapshot,
    hardware_rec: hardware_profile::LiteModeRecommendation,
    /// 切入低功耗模式后在下一帧主视口一次性销毁 L1/L2 Dual-Kawase 离屏模糊金字塔 FBO 释放显存
    pending_gl_blur_purge: bool,
    /// 舞台大纹理与 `.microrig` 懒加载状态（仅在非低功耗且真正需要展示舞台/右翼活体时才加载）
    stage_assets_bootstrapped: bool,
    panels: PanelsState,
    chat: ChatPanelState,
    events: EventsPanelState,
    settings: SettingsPanelState,
    theme_center: ThemeCenterState,
    tide_r2: tide_r2::TideR2State,
    toast: Option<Toast>,
    powertools: powertools::PowertoolsUi,
}

impl AgentSoulApp {
    fn new(
        cc: &eframe::CreationContext<'_>,
        cfg: LaunchConfig,
        api: ApiHub,
        lifecycle: CoreLifecycle,
        hotkey_service: GlobalHotkeyService,
        tray_icon: SystemTrayIcon,
        restart_after_exit: Arc<AtomicBool>,
    ) -> Self {
        // 1. 启动即探测本机硬件画像 + 读取持久化偏好（低配/核显首次启动自动温和回落纯白极简低功耗模式，绝不覆盖已有偏好）
        let prefs_dir = resolve_desktop_prefs_dir(cfg.app_root.as_deref());
        let local_hardware = hardware_profile::probe_local_hardware_fast();
        let hardware_rec = hardware_profile::evaluate_hardware_for_lite_mode(&local_hardware);
        let has_existing_prefs = has_saved_desktop_prefs(&prefs_dir);
        let loaded_lite_prefs = load_low_power_lite_prefs(&prefs_dir);
        let startup_lite = hardware_profile::decide_startup_lite_mode(
            has_existing_prefs,
            loaded_lite_prefs.as_ref(),
            &hardware_rec,
        );
        let low_power_lite_mode = startup_lite.enable_lite_mode;
        let mut low_power_prefs = loaded_lite_prefs.unwrap_or_default();
        low_power_prefs.enabled = low_power_lite_mode;
        theme::set_low_power_lite_mode(low_power_lite_mode);

        let mut saved_theme = load_desktop_theme_pref(&prefs_dir);
        let mut saved_shell_mode = load_desktop_shell_mode_pref(&prefs_dir);
        let mut saved_ui_preset = load_desktop_ui_preset_pref(&prefs_dir);
        let saved_ui_preset_layout = load_desktop_ui_preset_layout_pref(&prefs_dir);
        let pre_tide_restore = load_tide_arc_restore_pref(&prefs_dir);
        let saved_theme_key = load_desktop_theme_key_pref(&prefs_dir);
        let saved_custom_snapshot = load_desktop_custom_theme_snapshot(&prefs_dir);
        let mut initial_explicit_overrides = load_desktop_explicit_theme_overrides_in_dir(&prefs_dir);
        let mut saved_overrides = load_desktop_theme_overrides_in_dir(&prefs_dir);
        // 清理存量 desktop-prefs.json 中跨主题遗留的潮汐来信色板覆写，避免暗色旗舰主题被劫持为白纸蓝底
        if saved_theme != ThemeId::TideLetterR2
            && saved_overrides.palette_theme_id == Some(ThemeId::TideLetterR2)
        {
            saved_overrides.palette_theme_id = None;
            let _ = save_desktop_theme_overrides_in_dir(&prefs_dir, &saved_overrides);
        }
        if saved_theme != ThemeId::TideLetterR2
            && initial_explicit_overrides.palette_theme_id == Some(ThemeId::TideLetterR2)
        {
            initial_explicit_overrides.palette_theme_id = None;
            let _ = save_desktop_explicit_theme_overrides_in_dir(
                &prefs_dir,
                &initial_explicit_overrides,
            );
        }
        if low_power_lite_mode {
            if low_power_prefs.restore_theme.is_none() {
                low_power_prefs.restore_theme = Some(saved_theme);
                low_power_prefs.restore_motion_mode = Some(saved_overrides.motion_mode);
                low_power_prefs.restore_backdrop_mode = Some(saved_overrides.backdrop_mode);
            }
            if low_power_prefs.restore_theme_key.is_none() {
                low_power_prefs.restore_theme_key = Some(saved_theme_key.as_str().to_string());
            }
            if low_power_prefs.restore_overrides.is_none() {
                low_power_prefs.restore_overrides = Some(saved_overrides.clone());
            }
            if low_power_prefs.restore_shell_mode.is_none() {
                low_power_prefs.restore_shell_mode = Some(saved_shell_mode);
            }
            saved_theme = ThemeId::NeoCeladonEditorial;
            saved_overrides.motion_mode = theme::MotionMode::Off;
            saved_overrides.backdrop_mode = BackdropMode::None;
        }
        let (base_font_defs, base_font_report) =
            theme::build_cjk_font_definitions_for(ThemeId::AbyssalBiolume);
        // P0-4 内存瘦身：TideLetterR2 浅克隆共享同一批系统字体 Arc<FontData>（直省 52.8 MB 常驻 CPU RAM）
        let (tide_r2_font_defs, tide_font_report) =
            theme::derive_tide_r2_font_definitions(&base_font_defs, &base_font_report);
        let font_report = if saved_theme == ThemeId::TideLetterR2 {
            tide_font_report
        } else {
            base_font_report
        };
        let initial_fonts = if saved_theme == ThemeId::TideLetterR2 {
            tide_r2_font_defs.clone()
        } else {
            base_font_defs.clone()
        };
        cc.egui_ctx.set_fonts(initial_fonts);
        cc.egui_ctx
            .data_mut(|d| d.insert_temp(egui::Id::new("as_v22_custom_font_families_ready"), true));

        let mut theme_runtime_v11 = theme_runtime_v11::DynamicThemeRuntime::new(saved_theme);
        let mut restored_custom_key: Option<theme_runtime_v11::ThemeKey> = None;
        let mut initial_committed_custom_snapshot: Option<
            theme_runtime_v11::ThemeSnapshotRemoteDto,
        > = None;
        let mut initial_remote_theme_snapshots: std::collections::HashMap<
            String,
            theme_runtime_v11::ThemeSnapshotRemoteDto,
        > = std::collections::HashMap::new();
        let mut initial_remote_theme_known_revision = load_core_theme_revision(&prefs_dir);
        let mut initial_custom_scene_home_tex: Option<(String, egui::TextureHandle, [usize; 2])> =
            None;
        if let Some(ref snap_val) = saved_custom_snapshot {
            if let Ok(dto) = serde_json::from_value::<theme_runtime_v11::ThemeSnapshotRemoteDto>(
                snap_val.clone(),
            ) {
                if dto.revision > 0 {
                    initial_remote_theme_known_revision = Some(
                        initial_remote_theme_known_revision
                            .map_or(dto.revision, |prev| prev.max(dto.revision)),
                    );
                }
                initial_remote_theme_snapshots.insert(dto.active_theme_id.clone(), dto.clone());
                initial_committed_custom_snapshot = Some(dto.clone());
                if !low_power_lite_mode && saved_theme_key.is_custom() {
                    if let Ok(resolved) = theme_runtime_v11.apply_remote_snapshot(&dto) {
                        saved_theme = resolved.base_theme;
                        let theme_fonts = if resolved.base_theme == ThemeId::TideLetterR2 {
                            &tide_r2_font_defs
                        } else {
                            &base_font_defs
                        };
                        cc.egui_ctx.set_fonts(theme_fonts.clone());
                        saved_overrides = resolve_theme_switch_overrides(
                            &initial_explicit_overrides,
                            dto.overrides.as_ref(),
                            resolved.typography.scale,
                            resolved.motion,
                        );
                        let theme_dir = resolve_controlled_theme_dir(
                            &prefs_dir,
                            cfg.app_root.as_deref(),
                            resolved.key.as_str(),
                        );
                        theme::apply_resolved_runtime_theme(
                            &cc.egui_ctx,
                            &resolved,
                            &saved_overrides,
                        );
                        let _ = theme_runtime_v11.resolve_and_install_active_fonts_with_dir(
                            &cc.egui_ctx,
                            theme_fonts,
                            theme_dir.as_deref(),
                        );
                        let svg_map = collect_theme_icon_svgs_from_dir(
                            &mut theme_runtime_v11,
                            theme_dir.as_deref(),
                        );
                        theme::set_active_theme_icon_svgs(svg_map);
                        if let Some(scene_path) = theme_runtime_v11.resolve_scene_asset_path(
                            theme_runtime_v11::SceneSlotKind::Home,
                            theme_dir.as_deref(),
                        ) {
                            let cache_key = compute_scene_texture_cache_key(
                                resolved.key.as_str(),
                                dto.asset_digest
                                    .as_deref()
                                    .or(Some(resolved.digest.as_str())),
                                &scene_path,
                            );
                            initial_custom_scene_home_tex = load_theme_scene_texture(
                                &cc.egui_ctx,
                                resolved.key.as_str(),
                                &scene_path,
                                cache_key,
                            );
                        }
                        restored_custom_key = Some(resolved.key.clone());
                    }
                }
            }
        }
        if restored_custom_key.is_none() {
            let theme_fonts = if saved_theme == ThemeId::TideLetterR2 {
                &tide_r2_font_defs
            } else {
                &base_font_defs
            };
            cc.egui_ctx.set_fonts(theme_fonts.clone());
            theme::set_active_theme_icon_svgs(std::collections::HashMap::new());
            apply_theme_with_overrides(&cc.egui_ctx, saved_theme, &saved_overrides);
        }
        let active_runtime_theme = theme_runtime_v11.active();
        if let Some(preset) = saved_ui_preset.as_deref() {
            saved_shell_mode = ui_preset_shell_mode(preset);
        } else {
            if theme_runtime_v11::theme_has_refactored_ui(
                saved_theme_key.as_str(),
                active_runtime_theme.shell_profile.as_deref(),
            ) {
                saved_shell_mode = DesktopShellMode::TideArc;
                saved_ui_preset = active_runtime_theme
                    .ui_preset
                    .as_ref()
                    .map(|preset| preset.id.clone())
                    .or_else(|| Some("tide-arc".to_string()));
            } else {
                saved_shell_mode = DesktopShellMode::Classic;
            }
        }
        if saved_ui_preset.is_none() {
            saved_ui_preset = Some(match saved_shell_mode {
                DesktopShellMode::Classic => "classic".to_string(),
                DesktopShellMode::TideArc => "tide-arc".to_string(),
            });
        }
        set_active_desktop_shell_mode(saved_shell_mode);
        // 第一时间绑定 egui::Context，确保真 SSE Token、全局热键与托盘激活即时重绘
        api.attach_egui_ctx(cc.egui_ctx.clone());
        hotkey_service.attach_egui_ctx(cc.egui_ctx.clone());
        tray_icon.attach_egui_ctx(cc.egui_ctx.clone());
        // 提示音与语音播报：后台订阅内核事件流（断线退避重连，连不上时轮询兜底）
        notify::init(&cfg.base_url, cfg.token.clone(), cc.egui_ctx.clone());

        let saved_layout_prefs = load_workspace_layout_pref(&prefs_dir);
        let mut live2d_state = Live2DState::default();
        live2d_state.sync_theme(saved_theme);
        let mut live2d_bank = Live2DTextureBank::new(cfg.app_root.as_deref());

        // 初始化 Phase 3 原生实时 SoulRig 骨骼活体控制器与 soul_gfx OpenGL 3.3 图形内核
        let has_gl = cc.gl.is_some();
        soul_gfx::enable_gl_if_present(cc);
        liquid_glass::enable_gl_if_present(cc);
        let mut soulrig =
            SoulRigStageController::new(cfg.app_root.as_deref(), Some(&prefs_dir), has_gl);
        // 默认主舞台优先呈现高定微动立绘/视频（低功耗模式下物理禁载，常规模式按需懒加载）
        soulrig.set_enabled(false);
        soulrig.attach_egui_ctx(cc.egui_ctx.clone());

        // 启动时仅拉取核心基础遥测（避免启动风暴，各工作台在首次切换时懒加载）
        api.fetch_health();
        api.fetch_status();
        api.fetch_harnesses();
        api.fetch_ledger_stats();
        api.fetch_ledger_list(5, None, None);
        api.fetch_hmm_state(None);
        api.fetch_avatars();
        api.fetch_setup_status();
        // 启动即探一次已装插件清单与 Live2D 统一配置，确保桌面与 Core 共享持久化设置
        api.fetch_plugins();
        api.fetch_live2d_config();

        let powertools =
            powertools::PowertoolsUi::new(&cfg.base_url, cfg.token.clone(), &prefs_dir);
        let v22_assets = ui_assets::V22AssetLocator::discover(cfg.app_root.as_deref());
        let mut stage_ctrl = stage::StageController::new(has_gl);
        let mut stage_assets_bootstrapped = false;

        // 仅当非低功耗模式且启动界面可见右翼活体舞台时才在首帧预热舞台资产，其余场景按需懒加载！
        if !low_power_lite_mode && saved_layout_prefs.inspector_open {
            live2d_bank.sync_theme(&cc.egui_ctx, saved_theme);
            sync_stage_controller_for_theme(&mut stage_ctrl, &v22_assets, saved_theme);
            stage_assets_bootstrapped = true;

            // 若本地目录缺某张立绘 PNG，异步走 /api/avatars/asset/default/<name>.png 优雅补齐
            let fallback_pairs: [(&'static str, &'static str, bool); 9] = [
                ("open", "base.png", live2d_bank.manifest.open.is_none()),
                (
                    "blink",
                    "eyesClosed.png",
                    live2d_bank.manifest.blink.is_none(),
                ),
                ("talk", "mouthOpen.png", live2d_bank.manifest.talk.is_none()),
                ("alert", "alert.png", live2d_bank.manifest.alert.is_none()),
                ("happy", "happy.png", live2d_bank.manifest.happy.is_none()),
                ("think", "think.png", live2d_bank.manifest.think.is_none()),
                ("focus", "focus.png", live2d_bank.manifest.focus.is_none()),
                (
                    "butterfly",
                    "butterfly.png",
                    live2d_bank.manifest.butterfly.is_none(),
                ),
                (
                    "sleepy",
                    "sleepy.png",
                    live2d_bank.manifest.sleepy.is_none(),
                ),
            ];
            for (key, fname, missing) in fallback_pairs {
                if missing {
                    api.fetch_avatar_asset_fallback(key, fname);
                }
            }
        }
        let floating_stage_ctrl = Arc::new(Mutex::new(stage::StageController::new(has_gl)));
        let mut chat = ChatPanelState::default();
        chat.configure_assets(cfg.app_root.as_deref(), None);
        theme::set_active_ion_window_mode(chat.active_ion_mode());
        let role_quick_prefs = load_desktop_role_quick_prefs(&prefs_dir);
        chat.apply_layout_prefs(saved_layout_prefs);
        if saved_shell_mode == DesktopShellMode::TideArc {
            chat.left_rail_open = false;
            chat.inspector.open = false;
        }

        let mut theme_center = ThemeCenterState::new(saved_theme, saved_overrides.clone());
        theme_center.persisted_shell_mode = saved_shell_mode;
        theme_center.draft_shell_mode = saved_shell_mode;
        theme_center.persisted_ui_preset = saved_ui_preset.clone().unwrap_or_else(|| "classic".to_string());
        theme_center.draft_ui_preset = theme_center.persisted_ui_preset.clone();
        if let Some(layout) = saved_ui_preset_layout.or_else(|| {
            theme_runtime_v11.active().ui_preset.as_ref().map(|preset| preset.layout.clone())
        }) {
            theme_center.commit_ui_preset_with_layout(
                &theme_center.persisted_ui_preset.clone(),
                saved_shell_mode,
                layout,
            );
        }
        theme_center.low_power_lite_mode = low_power_lite_mode;
        if let Some(custom_key) = restored_custom_key {
            theme_center.sync_external_committed_key(
                custom_key,
                saved_theme,
                saved_overrides.clone(),
            );
        }
        theme_center.hardware_summary_zh = local_hardware.summary_zh();
        theme_center.hardware_recommend_lite = hardware_rec.recommend_lite_mode;
        theme_center.hardware_saving_zh = hardware_rec.estimated_saving_zh.clone();

        let initial_online = matches!(lifecycle.ownership, CoreOwnership::AttachedExisting);
        let initial_pending_core_theme_intent =
            load_pending_core_theme_intent(&prefs_dir).and_then(|mut intent| {
                if is_desktop_only_theme_id(&intent.active_theme_id) {
                    let _ = save_pending_core_theme_intent(&prefs_dir, None);
                    return None;
                }
                if sanitize_overrides_for_core_sync(&mut intent.overrides) {
                    let _ = save_pending_core_theme_intent(&prefs_dir, Some(&intent));
                }
                Some(intent)
            });
        let initial_next_core_theme_request_id = initial_pending_core_theme_intent
            .as_ref()
            .map_or(1, |intent| intent.request_id.saturating_add(1));
        let initial_confirmed_core_theme_revision = initial_remote_theme_known_revision;
        let close_behavior = load_close_window_behavior(&prefs_dir);
        let skipped_update_version = load_skipped_update_version(&prefs_dir);
        let setup_wizard_completed_pref = load_setup_wizard_completed(&prefs_dir);
        let spotlight_tour_completed = load_spotlight_tour_completed(&prefs_dir).unwrap_or(false);
        let mut spotlight_tour = spotlight_tour::SpotlightTourState::default();
        spotlight_tour.completed = spotlight_tour_completed;
        let theater_centered = load_theater_centered_pref(&prefs_dir);
        let mut setup_wizard = SetupWizardState::new(saved_theme);
        setup_wizard.low_power_lite_mode = low_power_lite_mode;
        setup_wizard.local_hardware_summary = local_hardware.summary_zh();
        setup_wizard.hardware_recommend_lite = hardware_rec.recommend_lite_mode;
        setup_wizard.hardware_lite_reason = hardware_rec.reason_zh.clone();

        let initial_toast = if startup_lite.auto_fallback_applied {
            Some(Toast {
                text:
                    "检测到核显/轻量配置，已自动开启纯白极简低功耗模式（顶栏/主题中心可一键切回）"
                        .to_string(),
                ok: true,
                until: Instant::now() + Duration::from_secs(9),
            })
        } else {
            None
        };
        let p3r_wallpapers = if low_power_lite_mode {
            P3rWallpaperCatalog::default()
        } else {
            P3rWallpaperCatalog::discover()
        };
        let mut app = Self {
            cfg,
            prefs_dir,
            api,
            lifecycle,
            core_mismatch_dismissed: false,
            core_mismatch_open: false,
            close_prompt_open: false,
            hidden_to_tray: false,
            was_sleeping_in_tray: false,
            allow_close: false,
            force_stop_core_for_update: false,
            close_behavior,
            close_prompt_remember: false,
            restart_after_exit,
            hotkey_service,
            tray_icon,
            font_report,
            spring_pool: ui_motion::SpringPool::new(),
            frame_scheduler: Arc::new(Mutex::new(frame_scheduler::FrameScheduler::default())),
            frame_profiler: frame_profiler::FrameTimeProfiler::new(),
            saved_layout_prefs,
            saved_ui_prefs: config::DesktopUiPrefs::default(),
            vm_panel: vm_panel::VmPanelState::default(),
            tab: WorkspaceTab::Chat,
            tab_transition_dir: 1.0,
            last_panel_rect: Rect::from_min_size(pos2(0.0, 44.0), vec2(1360.0, 790.0)),
            hero_morph: HeroStageMorphState::default(),
            theme_xfade: ThemeCrossfadeState::default(),
            plugins_hub_tab: PluginsHubSubTab::Plugins,
            stage_sub_tab: StageSubTab::Live2D,
            memory_view_tab: MemoryViewTab::Echo,
            team_view_tab: TeamViewTab::Unified,
            tools_sub_section: ToolsSubSection::Automation,
            tools_governance_active: false,
            governance_panel: GovernancePanelState::default(),
            role_quick_popover_open: false,
            role_quick_prefs,
            last_avatar_anchor_rect: None,
            focused_dim: None,
            last_drawer_dim: None,
            companion_mode: false,
            saved_normal_size: Vec2::new(1360.0, 860.0),
            companion_input: String::new(),
            floating_companion_open: false,
            floating_bridge: Arc::new(Mutex::new(FloatingCompanionState {
                theme: saved_theme,
                ..Default::default()
            })),
            floating_gl: FloatingRigGlSlot::new(),
            floating_stage_ctrl,
            base_font_defs,
            tide_r2_font_defs,
            theme_runtime_v11,
            last_remote_theme_rev_digest: None,
            remote_theme_known_revision: initial_remote_theme_known_revision,
            confirmed_core_theme_revision: initial_confirmed_core_theme_revision,
            pending_core_theme_intent: initial_pending_core_theme_intent,
            next_core_theme_request_id: initial_next_core_theme_request_id,
            core_theme_sync_in_flight: None,
            core_theme_inflight_expected_revision: None,
            core_theme_sync_retry_count: 0,
            core_theme_sync_next_retry_at: None,
            tide_memory_hub_overview: true,
            last_tray_tooltip_key: None,
            last_events_static_poll: None,
            remote_theme_snapshots: initial_remote_theme_snapshots,
            committed_custom_snapshot: initial_committed_custom_snapshot,
            explicit_theme_overrides: initial_explicit_overrides,
            preview_explicit_overrides_snapshot: None,
            custom_scene_home_tex: initial_custom_scene_home_tex,
            pet_hit_mask: pet_hit_mask::AlphaHitMask::new(),
            pet_power: pet_hit_mask::PetPowerScheduler::new(
                pet_hit_mask::PowerTier::Balanced30,
                45_000,
            ),
            pet_vram: pet_hit_mask::PetVramBudgeter::new(256),
            pet_bubbles: pet_hit_mask::PetBubbleQueue::default(),
            pet_active_bubble: None,
            pet_pixel_passthrough_enabled: false,
            pet_fullscreen_policy: pet_hit_mask::FullscreenPolicy::AutoHide,
            pet_idle_sleep_sec: 45,
            pet_vram_last_note: None,
            pet_config_revision: 0,
            pet_started_at: Instant::now(),
            kernel_diag_open: false,
            live2d_layer_dock_expanded: false,
            palette_state: CommandPaletteState::default(),
            v22_assets,
            v22_tex_cache: ui_assets::TextureLruCache::new(),
            online: initial_online,
            recovery: CoreRecoveryTracker::new(initial_online),
            pre_tide_restore,
            shell_mode: saved_shell_mode,
            last_latency_ms: None,
            latency_history: Vec::with_capacity(24),
            health: None,
            status: None,
            harnesses: None,
            elapsed: 0.0,
            last_poll: Instant::now(),
            setup_wizard_auto_prompted: false,
            setup_wizard_completed_pref,
            latest_setup_status: None,
            setup_wizard,
            spotlight_tour,
            initial_avatar_synced: false,
            avatar_custom_active: false,
            update_ui: UpdateUiState::new(skipped_update_version),
            dual_updater: DualChannelUpdaterState::default(),
            dual_updater_boot_triggered: false,
            live2d_state,
            live2d_bank,
            soulrig,
            stage_ctrl,
            low_power_lite_mode,
            low_power_prefs,
            local_hardware,
            hardware_rec,
            pending_gl_blur_purge: false,
            stage_assets_bootstrapped,
            panels: PanelsState::default(),
            chat,
            events: EventsPanelState::default(),
            settings: SettingsPanelState::default(),
            theme_center,
            tide_r2: tide_r2::TideR2State::default(),
            github_feedback: GithubFeedbackState::default(),
            p3r_wallpapers,
            wallpaper_mount: None,
            p3r_wipe_progress: 1.0,
            p3r_wipe_from_color: active_palette().accent_primary,
            p3r_wipe_to_color: active_palette().accent_primary,
            endfield_transition: soul_gfx::EndfieldTransitionState::default(),
            pure_wallpaper_mode: false,
            theater_centered,
            last_p3r_slug: saved_overrides.p3r_wallpaper_slug.clone(),
            last_p3r_cast: saved_overrides.p3r_cast_id.clone(),
            last_always_on_poll: Instant::now() - Duration::from_secs(20),
            last_remote_theme_updated_at: None,
            toast: initial_toast,
            powertools,
        };
        // Wave C1: 启动加载 4 项扩展高频偏好（右翼展开态 / 侧栏折叠态 / ECHO 默认检索模式 / 协作页默认视图）
        {
            let loaded_ui_prefs = config::load_desktop_ui_prefs(&app.prefs_dir);
            app.chat.inspector.open = loaded_ui_prefs.right_inspector_open;
            app.chat.left_rail_open = !loaded_ui_prefs.left_rail_collapsed;
            app.panels.search_mode = match loaded_ui_prefs.echo_search_mode.as_str() {
                "graph" => api::SearchMode::EchoGraph,
                "frames" => api::SearchMode::SessionFrames,
                "rust" => api::SearchMode::RustKernel,
                _ => api::SearchMode::EchoFts,
            };
            app.team_view_tab = match loaded_ui_prefs.team_default_view.as_str() {
                "committee" => TeamViewTab::Committee,
                "chat_room" => TeamViewTab::ChatRoom,
                _ => TeamViewTab::Unified,
            };
            app.saved_ui_prefs = loaded_ui_prefs;
        }
        app.apply_start_view_from_env(&cc.egui_ctx);
        app
    }

    /// 只读确定性视觉回归钩子：仅当 `AGENT_SOUL_NO_SINGLE_INSTANCE=1` 时读取一次 `AGENT_SOUL_START_VIEW`，
    /// 将初始窗口精准定位到目标页面/三态/弹层/主题，零写盘、不影响常规单实例启动路径。
    fn apply_start_view_from_env(&mut self, ctx: &egui::Context) {
        if std::env::var("AGENT_SOUL_NO_SINGLE_INSTANCE")
            .ok()
            .as_deref()
            != Some("1")
        {
            return;
        }
        let Ok(raw_view) = std::env::var("AGENT_SOUL_START_VIEW") else {
            return;
        };
        let view = raw_view.trim().to_ascii_lowercase().replace('_', "-");
        if view.is_empty() {
            return;
        }
        // 确定性视觉回归模式下抑制首次聚光灯询问与新手向导弹窗，避免遮挡目标场景
        self.spotlight_tour.completed = true;
        self.spotlight_tour.prompted_this_launch = true;
        self.setup_wizard_auto_prompted = true;
        self.tools_governance_active = false;
        match view.as_str() {
            "workbench" => {
                self.switch_to_tab(WorkspaceTab::Chat);
                self.chat.set_ion_window_mode(ion::IonWindowMode::Together);
                theme::set_active_ion_window_mode(ion::IonWindowMode::Together);
                self.chat.inspector.open = false;
            }
            "workbench-focus" => {
                self.switch_to_tab(WorkspaceTab::Chat);
                self.chat.set_ion_window_mode(ion::IonWindowMode::Focus);
                theme::set_active_ion_window_mode(ion::IonWindowMode::Focus);
                self.chat.inspector.open = false;
            }
            "workbench-drafts" => {
                self.switch_to_tab(WorkspaceTab::Chat);
                self.chat.set_ion_window_mode(ion::IonWindowMode::Together);
                theme::set_active_ion_window_mode(ion::IonWindowMode::Together);
                self.chat.left_rail_open = true;
                self.chat.inspector.open = true;
                self.chat.inspector.active_tab =
                    workspace::right_inspector::InspectorTab::DraftReview;
            }
            "avatar-popover" => {
                self.switch_to_tab(WorkspaceTab::Chat);
                self.chat.inspector.open = false;
                self.role_quick_popover_open = true;
            }
            "memory" => {
                self.memory_view_tab = MemoryViewTab::Echo;
                self.switch_to_tab(WorkspaceTab::Echo);
            }
            "tools-automation" | "automation" | "events" => {
                self.tools_governance_active = false;
                self.tools_sub_section = ToolsSubSection::Automation;
                self.select_tools_sub_section(ToolsSubSection::Automation);
            }
            "tools-collab" | "collab" | "team" => {
                self.tools_governance_active = false;
                self.select_tools_sub_section(ToolsSubSection::Collaboration);
            }
            "tools-extensions" | "extensions" | "plugins" => {
                self.tools_governance_active = false;
                self.select_tools_sub_section(ToolsSubSection::Extensions);
            }
            "tools-governance" | "governance" => {
                self.select_tools_sub_section(ToolsSubSection::Governance);
            }
            "settings" => {
                self.switch_to_tab(WorkspaceTab::Settings);
            }
            "theme-center" => {
                self.settings.open_theme_center();
                self.switch_to_tab(WorkspaceTab::Settings);
            }
            "weave-day" => {
                let mut ov = ThemeOverrides::default();
                ov.motion_mode = theme::MotionMode::Off;
                self.apply_theme_live(ctx, ThemeId::WeaveLinenDay, &ov);
                self.theme_center
                    .sync_external_committed(ThemeId::WeaveLinenDay, ov);
                self.switch_to_tab(WorkspaceTab::Chat);
                self.chat.set_ion_window_mode(ion::IonWindowMode::Together);
                theme::set_active_ion_window_mode(ion::IonWindowMode::Together);
                self.chat.inspector.open = false;
            }
            "weave-night" => {
                let mut ov = ThemeOverrides::default();
                ov.motion_mode = theme::MotionMode::Off;
                self.apply_theme_live(ctx, ThemeId::WeaveIndigoNight, &ov);
                self.theme_center
                    .sync_external_committed(ThemeId::WeaveIndigoNight, ov);
                self.switch_to_tab(WorkspaceTab::Chat);
                self.chat.set_ion_window_mode(ion::IonWindowMode::Together);
                theme::set_active_ion_window_mode(ion::IonWindowMode::Together);
                self.chat.inspector.open = false;
            }
            _ => {}
        }
        // 启动直达视图立刻落稳，防止首帧捕获落在切页动画半途
        self.spring_pool.snap("tab_enter_t", 1.0);
    }

    /// 惰性初始化舞台活体与纹理（常规模式按需加载，低功耗模式下物理跳过）。
    fn ensure_stage_assets_loaded(&mut self, ctx: &egui::Context) {
        if self.low_power_lite_mode || theme::is_low_power_lite_mode() {
            return;
        }
        let cur = active_theme();
        self.live2d_bank.ensure_loaded(ctx);
        if !self.stage_assets_bootstrapped || self.stage_ctrl.active_actor().is_none() {
            sync_stage_controller_for_theme(&mut self.stage_ctrl, &self.v22_assets, cur);
            self.stage_assets_bootstrapped = true;
        }
    }

    /// 一键切换「纯白极简低功耗模式」：
    /// - 开启：记录恢复快照 -> 切纯白极简主题 + MotionMode::Off -> 物理禁载并立即释放全部壁纸/立绘/`.microrig`/FBO 显存 -> 落盘；
    /// - 关闭：恢复此前保存的主题与动效模式 -> 按需恢复舞台资产 -> 落盘，绝不锁死用户选择！
    fn set_low_power_lite_mode(&mut self, ctx: &egui::Context, enable: bool, user_explicit: bool) {
        if enable {
            if !self.low_power_lite_mode {
                if let Some(persisted_explicit) = self.preview_explicit_overrides_snapshot.take() {
                    self.explicit_theme_overrides = persisted_explicit;
                }
                capture_low_power_restore_snapshot(
                    &mut self.low_power_prefs,
                    &self.theme_center,
                );
                let persisted_key = self.theme_center.persisted_theme_key.clone();
                let persisted_theme = self.theme_center.persisted_theme;
                let persisted_overrides = self.theme_center.persisted_overrides.clone();
                self.last_p3r_slug = persisted_overrides.p3r_wallpaper_slug.clone();
                self.last_p3r_cast = persisted_overrides.p3r_cast_id.clone();
                self.theme_center.sync_external_committed_key(
                    persisted_key,
                    persisted_theme,
                    persisted_overrides,
                );
                self.set_desktop_shell_mode_preview(
                    self.theme_center.persisted_shell_mode,
                );
            }
            self.low_power_lite_mode = true;
            self.low_power_prefs.enabled = true;
            if user_explicit {
                self.low_power_prefs.user_explicit = true;
            }
            theme::set_low_power_lite_mode(true);

            // 若开启了桌面动态壁纸、纯赏壁纸或悬浮桌宠，一并安全卸载以彻底释放显存
            self.pure_wallpaper_mode = false;
            self.p3r_wipe_progress = 1.0;
            self.endfield_transition.reset();
            if self.wallpaper_mount.is_some() {
                self.toggle_wallpaper_mount(false);
            }
            if self.floating_companion_open {
                self.floating_companion_open = false;
                if let Ok(mut fsc) = self.floating_stage_ctrl.lock() {
                    fsc.clear_actor();
                }
            }

            // 立即物理释放全部缓存的壁纸、立绘、.microrig 与模糊金字塔显存
            self.live2d_bank.release_all_textures();
            self.v22_tex_cache.clear();
            self.stage_ctrl.clear_actor();
            self.soulrig.set_enabled(false);
            self.live2d_state.clear_fx();
            self.stage_assets_bootstrapped = false;
            self.pending_gl_blur_purge = true;
            self.theme_xfade.active = false;
            theme::set_render_palette_override(None);
            self.theme_runtime_v11.cancel_preview();

            let mut lite_ov = self.theme_center.persisted_overrides.clone();
            lite_ov.motion_mode = theme::MotionMode::Off;
            lite_ov.backdrop_mode = BackdropMode::None;
            let clean_ov = lite_ov.sanitized();
            apply_theme_with_overrides(ctx, ThemeId::NeoCeladonEditorial, &clean_ov);
            self.theme_center
                .sync_external_committed(ThemeId::NeoCeladonEditorial, clean_ov);
            self.setup_wizard.low_power_lite_mode = true;
            self.setup_wizard.selected_theme = ThemeId::NeoCeladonEditorial;
            let _ = save_low_power_lite_prefs(&self.prefs_dir, &self.low_power_prefs);
            self.show_toast(
                "已开启纯白极简低功耗模式（已释放活体与壁纸显存，随时可一键切回）",
                true,
            );
            ctx.request_repaint();
        } else {
            self.low_power_lite_mode = false;
            self.low_power_prefs.enabled = false;
            if user_explicit {
                self.low_power_prefs.user_explicit = true;
            }
            theme::set_low_power_lite_mode(false);
            self.pending_gl_blur_purge = false;

            if self.p3r_wallpapers.entries().is_empty() {
                self.p3r_wallpapers = P3rWallpaperCatalog::discover();
                self.v22_tex_cache.clear_p3r_wallpaper_full_cache();
            }

            // Wave 9 P1-18：退出极简低功耗模式按完整 ThemeKey 恢复（社区 Custom 主题无损还原快照，绝不删 customThemeSnapshot）
            let restore_shell_mode = self
                .low_power_prefs
                .restore_shell_mode
                .unwrap_or(self.theme_center.persisted_shell_mode);
            let restore_overrides = self.low_power_prefs.restore_overrides.clone();
            let restore_key_opt = self
                .low_power_prefs
                .restore_theme_key
                .as_deref()
                .and_then(|s| theme_runtime_v11::ThemeKey::parse(s).ok());
            if let Some(theme_runtime_v11::ThemeKey::Custom(custom_id)) = restore_key_opt {
                let custom_dto_opt = self
                    .committed_custom_snapshot
                    .as_ref()
                    .filter(|d| d.active_theme_id == custom_id)
                    .cloned()
                    .or_else(|| self.remote_theme_snapshots.get(&custom_id).cloned())
                    .or_else(|| {
                        load_desktop_custom_theme_snapshot(&self.prefs_dir).and_then(|v| {
                            serde_json::from_value::<theme_runtime_v11::ThemeSnapshotRemoteDto>(v)
                                .ok()
                                .filter(|d| d.active_theme_id == custom_id)
                        })
                    });
                if let Some(dto) = custom_dto_opt {
                    let _ = save_low_power_lite_prefs(&self.prefs_dir, &self.low_power_prefs);
                    if self.apply_remote_theme_snapshot_dto(ctx, &dto, None, true) {
                        if let Some(full_ov) = restore_overrides.clone() {
                            let clean = full_ov.sanitized();
                            let resolved = self.theme_runtime_v11.committed().clone();
                            theme::apply_resolved_runtime_theme(ctx, &resolved, &clean);
                            self.last_p3r_slug = clean.p3r_wallpaper_slug.clone();
                            self.last_p3r_cast = clean.p3r_cast_id.clone();
                            self.theme_center.sync_external_committed_key(
                                resolved.key.clone(),
                                resolved.base_theme,
                                clean.clone(),
                            );
                            let _ = save_desktop_theme_overrides_in_dir(&self.prefs_dir, &clean);
                        }
                        self.restore_low_power_shell_preset(restore_shell_mode);
                        self.setup_wizard.low_power_lite_mode = false;
                        self.setup_wizard.selected_theme = active_theme();
                        self.show_toast(
                            format!("已退出极简模式并恢复社区主题「{custom_id}」"),
                            true,
                        );
                        ctx.request_repaint();
                        return;
                    }
                }
            }

            let target_theme = self
                .low_power_prefs
                .restore_theme
                .unwrap_or(ThemeId::default());
            let restored_ov = restore_overrides.unwrap_or_else(|| {
                let mut legacy_ov = active_theme_overrides();
                legacy_ov.motion_mode = self
                    .low_power_prefs
                    .restore_motion_mode
                    .unwrap_or(theme::MotionMode::Full);
                legacy_ov.backdrop_mode = self
                    .low_power_prefs
                    .restore_backdrop_mode
                    .unwrap_or(BackdropMode::Image);
                legacy_ov
            });
            let clean_ov = restored_ov.sanitized();
            self.last_p3r_slug = clean_ov.p3r_wallpaper_slug.clone();
            self.last_p3r_cast = clean_ov.p3r_cast_id.clone();
            self.theme_center.sync_external_committed_key(
                theme_runtime_v11::ThemeKey::Builtin(target_theme),
                target_theme,
                clean_ov.clone(),
            );
            self.setup_wizard.low_power_lite_mode = false;
            self.setup_wizard.selected_theme = target_theme;
            self.apply_theme_live(ctx, target_theme, &clean_ov);
            if target_theme == ThemeId::TideLetterR2 {
                self.prepare_shell_for_theme(target_theme);
            } else {
                self.restore_low_power_shell_preset(restore_shell_mode);
            }
            let _ = save_low_power_lite_prefs(&self.prefs_dir, &self.low_power_prefs);
            let _ = save_desktop_theme_key_pref(
                &self.prefs_dir,
                &theme_runtime_v11::ThemeKey::Builtin(target_theme),
                target_theme,
                None,
            );
            let _ = save_desktop_theme_overrides_in_dir(&self.prefs_dir, &clean_ov);
            self.show_toast(
                format!("已退出极简模式并恢复 {}", target_theme.display_name()),
                true,
            );
            ctx.request_repaint();
        }
    }

    /// 当用户在极简模式下显式挑选并应用其他华丽主题时自动退出低功耗模式（绝不锁死用户选择）。
    fn exit_lite_mode_for_explicit_theme(&mut self) {
        if !self.low_power_lite_mode {
            return;
        }
        self.low_power_lite_mode = false;
        self.low_power_prefs.enabled = false;
        self.low_power_prefs.user_explicit = true;
        theme::set_low_power_lite_mode(false);
        self.pending_gl_blur_purge = false;
        self.setup_wizard.low_power_lite_mode = false;
        if self.p3r_wallpapers.entries().is_empty() {
            self.p3r_wallpapers = P3rWallpaperCatalog::discover();
            self.v22_tex_cache.clear_p3r_wallpaper_full_cache();
        }
        let _ = save_low_power_lite_prefs(&self.prefs_dir, &self.low_power_prefs);
    }

    /// 融合后端 `/api/echo/reranker/status` 返回的权威硬件画像，实时更新向导与主题中心推荐状态。
    fn sync_hardware_from_reranker(&mut self, hw: &api::RerankerHardwareProfile) {
        self.local_hardware = hardware_profile::LocalHardwareSnapshot::from_reranker_hardware(hw);
        self.hardware_rec = hardware_profile::evaluate_hardware_for_lite_mode(&self.local_hardware);
        let summary = self.local_hardware.summary_zh();
        self.theme_center.hardware_summary_zh = summary.clone();
        self.theme_center.hardware_recommend_lite = self.hardware_rec.recommend_lite_mode;
        self.theme_center.hardware_saving_zh = self.hardware_rec.estimated_saving_zh.clone();
        self.setup_wizard.local_hardware_summary = summary;
        self.setup_wizard.hardware_recommend_lite = self.hardware_rec.recommend_lite_mode;
        self.setup_wizard.hardware_lite_reason = self.hardware_rec.reason_zh.clone();
    }

    fn sync_stage_actor(&mut self, target: ThemeId) {
        if self.low_power_lite_mode || theme::is_low_power_lite_mode() {
            self.stage_ctrl.clear_actor();
            self.stage_assets_bootstrapped = false;
            return;
        }
        sync_stage_controller_for_theme(&mut self.stage_ctrl, &self.v22_assets, target);
        self.stage_assets_bootstrapped = true;
        if self.floating_companion_open {
            if let Ok(mut fsc) = self.floating_stage_ctrl.lock() {
                sync_stage_controller_for_theme(&mut fsc, &self.v22_assets, target);
            }
        }
    }

    fn open_kernel_diagnostics(&mut self) {
        if !self.kernel_diag_open {
            soul_gfx::bump_modal_rack_focus_epoch();
        }
        self.kernel_diag_open = true;
        self.api.fetch_health();
        self.api.fetch_status();
        self.api.fetch_harnesses();
        self.api.fetch_ledger_stats();
    }

    /// 返回后台运行中的 Core 版本与当前桌面端 `APP_VERSION` 的严格 SemVer 关系。
    fn core_version_relation(&self) -> Option<CoreVersionRelation> {
        if !self.online {
            return None;
        }
        let raw_core = self.health.as_ref().and_then(|h| h.version.as_deref())?;
        classify_core_version_relation(raw_core, APP_VERSION)
    }

    /// 仅当后台 Core 严格旧于当前桌面端时返回旧 Core 版本号。
    fn core_version_is_older(&self) -> bool {
        matches!(
            self.core_version_relation(),
            Some(CoreVersionRelation::CoreOlder(_))
        )
    }

    /// 一键平滑升级/重启 Core：
    /// 无论当前是自托管 Core 还是外部接管的旧版 Core，都先发送优雅关闭，短暂等待端口释放，
    /// 再拉起最新 `app/current.txt` 的托管 Core 并触发自动重连与全量刷新。
    fn upgrade_restart_core(&mut self) {
        self.api.request_graceful_shutdown_blocking();
        // P0-2 根治：无论 stop_on_exit 或外部 Core，均等待旧进程退出且端口与 core.lock 释放（上限 3s）后再拉起新实例
        self.lifecycle.stop_for_restart(&self.cfg);
        self.lifecycle = CoreLifecycle::spawn_managed(&self.cfg);
        self.recovery.mark_restarting();
        self.online = false;
        self.core_mismatch_dismissed = false;
        self.update_ui.check_error = None;
        self.api.fetch_health();
        self.api.fetch_status();
        self.show_toast(
            format!("正在平滑重启 Core 并切换至最新 v{APP_VERSION}，连接恢复后自动刷新…"),
            true,
        );
    }

    fn restart_or_probe_core(&mut self) {
        if self.lifecycle.is_spawned_by_self() || self.core_version_is_older() {
            self.upgrade_restart_core();
        } else {
            self.sync_realtime_now();
            self.show_toast(
                "当前为外部独立 Core（未由本窗托管），已触发全量重探与遥测刷新",
                true,
            );
        }
    }

    /// 后台 Core 与桌面端版本不一致提示横幅（严格按 SemVer 分流：Core 真旧显示琥珀升级重启；Core 更新显示蓝色桌面端更新提示，绝不降级 Core）。
    fn render_core_version_mismatch_banner(&mut self, ctx: &egui::Context) {
        if self.core_mismatch_dismissed {
            return;
        }
        let Some(rel) = self.core_version_relation() else {
            return;
        };
        if !self.core_mismatch_open {
            // G-059：版本不匹配微角标已收敛至顶栏 Core 状态呼吸点旁，点击展开本前景浮层（零整屏下压）
            return;
        }
        let tp = active_palette();
        let mut do_upgrade_core = false;
        let mut do_check_desktop_update = false;
        let mut do_dismiss = false;

        match rel {
            CoreVersionRelation::CoreOlder(core_ver) => {
                let bg = palette::mix_color(
                    tp.surface_2,
                    tp.semantic_warn,
                    0.14,
                    if tp.is_light { 246 } else { 236 },
                );
                let border = palette::with_alpha(tp.semantic_warn, 175);
                egui::Area::new(egui::Id::new("core_version_mismatch_banner"))
                    .order(egui::Order::Foreground)
                    .anchor(egui::Align2::RIGHT_TOP, vec2(-16.0, 54.0))
                    .show(ctx, |ui| {
                        Frame::NONE
                            .fill(bg)
                            .stroke(Stroke::new(1.0_f32, border))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::symmetric(12, 8))
                            .show(ui, |ui| {
                                ui.set_max_width(520.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
                                    ui_kit::semantic_badge(
                                        ui,
                                        &tp,
                                        format!("Core v{core_ver} < v{APP_VERSION}").as_str(),
                                        tp.semantic_warn,
                                    );
                                    ui.label(
                                        RichText::new(format!(
                                            "后台 Core 仍为旧版 v{core_ver}，建议平滑重启切至 v{APP_VERSION}。"
                                        ))
                                        .size(theme::scaled_px(theme::type_scale::CAPTION))
                                        .color(tp.text_primary),
                                    );
                                    if action_pill_button(
                                        ui,
                                        Some(IconKind::RefreshSync),
                                        &format!("一键平滑重启 Core 切至 v{APP_VERSION}"),
                                        tp.semantic_warn,
                                        true,
                                        self.elapsed,
                                    )
                                    .on_hover_text("优雅退出旧后台 Core 并立即拉起最新托管 Core 自动重连")
                                    .clicked()
                                    {
                                        do_upgrade_core = true;
                                    }
                                    if ui_kit::interactive_chip(
                                        ui,
                                        &tp,
                                        "稍后",
                                        false,
                                        tp.text_secondary,
                                    )
                                    .clicked()
                                    {
                                        do_dismiss = true;
                                    }
                                });
                            });
                    });
            }
            CoreVersionRelation::CoreNewer(core_ver) => {
                let bg = palette::mix_color(
                    tp.surface_2,
                    tp.semantic_info,
                    0.14,
                    if tp.is_light { 246 } else { 236 },
                );
                let border = palette::with_alpha(tp.semantic_info, 175);
                egui::Area::new(egui::Id::new("core_version_mismatch_banner"))
                    .order(egui::Order::Foreground)
                    .anchor(egui::Align2::RIGHT_TOP, vec2(-16.0, 54.0))
                    .show(ctx, |ui| {
                        Frame::NONE
                            .fill(bg)
                            .stroke(Stroke::new(1.0_f32, border))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::symmetric(12, 8))
                            .show(ui, |ui| {
                                ui.set_max_width(520.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
                                    ui_kit::semantic_badge(
                                        ui,
                                        &tp,
                                        format!("Core v{core_ver} > v{APP_VERSION}").as_str(),
                                        tp.semantic_info,
                                    );
                                    ui.label(
                                        RichText::new(format!(
                                            "后台 Core (v{core_ver}) 新于当前桌面端 (v{APP_VERSION})，请检查桌面端更新包。"
                                        ))
                                        .size(theme::scaled_px(theme::type_scale::CAPTION))
                                        .color(tp.text_primary),
                                    );
                                    if action_pill_button(
                                        ui,
                                        Some(IconKind::Sparkles),
                                        "检查更新",
                                        tp.semantic_info,
                                        true,
                                        self.elapsed,
                                    )
                                    .on_hover_text("打开桌面端无痛更新检测以升级至与 Core 匹配的新版本")
                                    .clicked()
                                    {
                                        do_check_desktop_update = true;
                                    }
                                    if ui_kit::interactive_chip(
                                        ui,
                                        &tp,
                                        "忽略",
                                        false,
                                        tp.text_secondary,
                                    )
                                    .clicked()
                                    {
                                        do_dismiss = true;
                                    }
                                });
                            });
                    });
            }
        }

        if do_upgrade_core {
            self.upgrade_restart_core();
        } else if do_check_desktop_update {
            self.update_ui.modal_open = true;
            self.update_ui.check_error = None;
            self.api.check_update(true);
            ctx.request_repaint();
        } else if do_dismiss {
            self.core_mismatch_dismissed = true;
            self.core_mismatch_open = false;
        }
    }

    /// 隐藏主窗口至系统托盘并进入零能耗休眠态。
    fn hide_to_tray(&mut self, ctx: &egui::Context, silent: bool) {
        if self.wallpaper_mount.is_some() {
            // 动态壁纸挂载态严禁发送 Visible(false)（否则 winit 会重写 GWL_STYLE/EXSTYLE 破坏 Progman 子窗并藏没壁纸），
            // 仅提示用户在托盘菜单点击「退出动态壁纸」或「显示主窗口」即可无损恢复
            if !silent {
                self.show_toast(
                    "当前正处于动态壁纸模式，可在托盘菜单点击「退出动态壁纸」恢复窗口",
                    true,
                );
            }
            return;
        }
        self.hidden_to_tray = true;
        self.allow_close = false;
        self.close_prompt_open = false;
        ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        self.sync_tray_tooltip();
        if !silent {
            self.show_toast("已最小化到系统托盘（点托盘图标或 Alt+Space 唤回）", true);
        }
        ctx.request_repaint();
    }

    /// 从系统托盘或最小化态唤回并置顶聚焦主窗口，若此前处于壁纸挂载或休眠态则立刻解除并恢复正常心跳。
    fn restore_from_tray(&mut self, ctx: &egui::Context) {
        // 挂载成壁纸后主窗口在桌面图标层下面且点击穿透，托盘「显示主窗口」或快捷键唤回时先自动卸载壁纸
        if self.wallpaper_mount.is_some() {
            self.toggle_wallpaper_mount(false);
        }
        let was_hidden = self.hidden_to_tray || self.was_sleeping_in_tray;
        self.hidden_to_tray = false;
        self.was_sleeping_in_tray = false;
        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(ViewportCommand::Focus);
        // ★ FIX(force-show-main)：隐藏态下 egui 的 Visible(true) 在实机上不生效，
        //   补一发 Win32 ShowWindow 兜底（按标题 `AgentSoul v` 精确命中主窗）。
        #[cfg(windows)]
        {
            let _ = lifecycle::force_show_main_window();
        }
        self.sync_tray_tooltip();
        if was_hidden {
            self.sync_realtime_now();
        }
        ctx.request_repaint();
    }

    /// 根据当前在线态、延迟、休眠态与新版本发现状态，去重同步 Win32 托盘悬停 Tooltip（状态未变时 0 堆分配）。
    fn sync_tray_tooltip(&mut self) {
        let upd_ver = if self.update_ui.has_available_update() {
            self.update_ui.latest_version_str()
        } else {
            None
        };
        let sleeping = self.hidden_to_tray || self.was_sleeping_in_tray;
        let key = (
            self.online,
            self.last_latency_ms,
            sleeping,
            upd_ver.map(str::to_string),
        );
        if self.last_tray_tooltip_key.as_ref() == Some(&key) {
            return;
        }
        let tip = format_tray_tooltip(
            self.online,
            self.last_latency_ms,
            sleeping,
            upd_ver,
        );
        self.tray_icon.update_tooltip(&tip);
        self.last_tray_tooltip_key = Some(key);
    }

    fn open_theme_center(&mut self) {
        self.settings.open_theme_center();
        self.switch_to_tab(WorkspaceTab::Settings);
    }

    fn set_desktop_shell_mode(&mut self, mode: DesktopShellMode) {
        if mode == DesktopShellMode::TideArc && self.shell_mode != DesktopShellMode::TideArc {
            self.chat.left_rail_open = false;
            self.chat.inspector.open = false;
        }
        self.shell_mode = mode;
        set_active_desktop_shell_mode(mode);
        self.theme_center.commit_shell_mode(mode);
        let _ = save_desktop_shell_mode_pref(&self.prefs_dir, mode);
        let _ = save_desktop_ui_preset_pref(&self.prefs_dir, &self.theme_center.persisted_ui_preset);
        let _ = save_desktop_ui_preset_layout_pref(&self.prefs_dir, &self.theme_center.persisted_ui_preset_layout);
    }

    fn set_desktop_ui_preset(&mut self, preset: &str) {
        let normalized = preset.trim().to_ascii_lowercase();
        let mode = ui_preset_shell_mode(&normalized);
        self.set_desktop_shell_mode(mode);
        self.theme_center.commit_ui_preset(&normalized);
        let _ = save_desktop_ui_preset_pref(&self.prefs_dir, &normalized);
        let _ = save_desktop_ui_preset_layout_pref(
            &self.prefs_dir,
            &self.theme_center.persisted_ui_preset_layout,
        );
    }

    fn restore_low_power_shell_preset(&mut self, mode: DesktopShellMode) {
        self.set_desktop_shell_mode(mode);
        if let Some(preset) = self.low_power_prefs.restore_ui_preset.clone() {
            let layout = self
                .low_power_prefs
                .restore_ui_preset_layout
                .clone()
                .unwrap_or_else(|| {
                    theme_runtime_v11::normalize_ui_preset(
                        &serde_json::Value::String(preset.clone()),
                        Some(match mode {
                            DesktopShellMode::Classic => "classic",
                            DesktopShellMode::TideArc => "tide-arc",
                        }),
                    )
                    .map(|normalized| normalized.layout)
                    .unwrap_or(serde_json::Value::Null)
                });
            self.theme_center
                .commit_ui_preset_with_layout(&preset, mode, layout);
            let _ = save_desktop_ui_preset_pref(&self.prefs_dir, &preset);
            let _ = save_desktop_ui_preset_layout_pref(
                &self.prefs_dir,
                &self.theme_center.persisted_ui_preset_layout,
            );
        }
    }

    fn set_desktop_shell_mode_preview(&mut self, mode: DesktopShellMode) {
        if mode == DesktopShellMode::TideArc && self.shell_mode != DesktopShellMode::TideArc {
            self.chat.left_rail_open = false;
            self.chat.inspector.open = false;
        }
        self.shell_mode = mode;
        set_active_desktop_shell_mode(mode);
    }

    fn font_defs_for_theme(&self, target: ThemeId) -> &egui::FontDefinitions {
        if target == ThemeId::TideLetterR2 {
            &self.tide_r2_font_defs
        } else {
            &self.base_font_defs
        }
    }

    fn prepare_shell_for_theme_preview(&mut self, target: ThemeId) {
        if target == ThemeId::TideLetterR2 {
            self.theme_center
                .preview_shell_mode(DesktopShellMode::TideArc);
            self.set_desktop_shell_mode_preview(DesktopShellMode::TideArc);
            self.tide_r2.set_view(tide_r2::TideR2View::Workspace);
        }
    }

    fn prepare_shell_for_theme(&mut self, target: ThemeId) {
        if target != ThemeId::TideLetterR2 {
            return;
        }
        if active_theme() != ThemeId::TideLetterR2 && self.pre_tide_restore.is_none() {
            self.pre_tide_restore = Some((active_theme(), self.shell_mode));
            let _ = save_tide_arc_restore_pref(&self.prefs_dir, self.pre_tide_restore);
        }
        self.set_desktop_shell_mode(DesktopShellMode::TideArc);
        self.tide_r2.set_view(
            if self.tab == WorkspaceTab::Settings
                && self.settings.sub_tab == SettingsSubTab::ThemeCenter
            {
                tide_r2::TideR2View::Workspace
            } else {
                tide_r2::TideR2View::Home
            },
        );
    }

    fn restore_original_interface(&mut self, ctx: &egui::Context) {
        let (theme, shell_mode) = self
            .pre_tide_restore
            .take()
            .unwrap_or((active_theme(), DesktopShellMode::Classic));
        let _ = save_tide_arc_restore_pref(&self.prefs_dir, None);
        if theme != active_theme() {
            self.apply_and_persist_theme(ctx, theme);
        }
        self.set_desktop_shell_mode(shell_mode);
        self.tide_r2.set_view(tide_r2::TideR2View::Workspace);
        self.show_toast("已恢复进入 Tide Arc 前的界面", true);
    }

    fn begin_theme_crossfade(
        &mut self,
        ctx: &egui::Context,
        target: ThemeId,
        overrides: &ThemeOverrides,
    ) {
        let clean = overrides.clone().sanitized();
        let prev_theme = active_theme();
        let from_pal = active_palette();
        let to_pal = theme::effective_palette_for(target, &clean);
        let mode = clean.motion_mode;

        ctx.set_fonts(self.font_defs_for_theme(target).clone());

        if mode == theme::MotionMode::Off {
            self.theme_xfade.active = false;
            theme::set_render_palette_override(None);
            apply_theme_with_overrides(ctx, target, &clean);
        } else {
            // 先更新底层主题/字号/动效覆写，再由 240ms 弹簧驱动色彩平滑插值
            apply_theme_with_overrides(ctx, target, &clean);
            self.theme_xfade = ThemeCrossfadeState {
                active: true,
                from_theme: prev_theme,
                from_palette: from_pal,
                to_palette: to_pal,
                last_visuals_t: 0.0,
            };
            theme::set_render_palette_override(Some(from_pal));
            ctx.set_visuals(theme::build_visuals_for_palette(from_pal));
            self.spring_pool.restart_channel(
                "theme_xfade",
                0.0,
                1.0,
                ui_motion::SpringConfig::THEME_CROSSFADE,
                ui_motion::MotionChannel::OpacityOrColor,
            );
        }
    }

    fn apply_theme_live(
        &mut self,
        ctx: &egui::Context,
        target: ThemeId,
        overrides: &ThemeOverrides,
    ) {
        if target == ThemeId::TideLetterR2
            && !(self.tab == WorkspaceTab::Settings
                && self.settings.sub_tab == SettingsSubTab::ThemeCenter)
        {
            self.tide_r2.set_view(tide_r2::TideR2View::Home);
        } else {
            self.tide_r2.set_view(tide_r2::TideR2View::Workspace);
        }
        let prev_theme = active_theme();
        let clean = overrides.clone().sanitized();
        let was_custom = theme::active_custom_theme_id().is_some()
            || self.theme_runtime_v11.active().key.is_custom()
            || self.theme_center.active_theme_key().is_custom();
        self.theme_runtime_v11 = theme_runtime_v11::DynamicThemeRuntime::new(target);
        if was_custom {
            // Wave 9 P1-19 / P1-21 + P2-3：切回内置主题时按目标主题还原字体（含 Tide R2 专属衬线/Display 字体）、SVG 覆盖缓存与自定义场景纹理
            ctx.set_fonts(self.font_defs_for_theme(target).clone());
            theme::set_active_theme_icon_svgs(std::collections::HashMap::new());
            self.custom_scene_home_tex = None;
        } else if (prev_theme == ThemeId::TideLetterR2) != (target == ThemeId::TideLetterR2) {
            ctx.set_fonts(self.font_defs_for_theme(target).clone());
        }
        self.begin_theme_crossfade(ctx, target, &clean);
        if target != ThemeId::EndfieldIndustrial {
            self.spring_pool.snap("endfield_grid_wipe", 1.0);
            self.endfield_transition.reset();
        }
        if clean.sync_avatar_on_theme_change {
            self.live2d_state.sync_theme(target);
            self.live2d_bank.sync_theme(ctx, target);
            self.sync_stage_actor(target);
        }
        if clean.motion_mode != theme::MotionMode::Off {
            ctx.request_repaint();
        }
    }

    /// Wave 9 P1-17 / P1-21：解析当前主题受控本地目录并热加载目录内 `embeddedFonts`、相对路径 SVG 图标与 `sceneSlots.home.asset` 插画。
    /// 场景纹理缓存 key 绑定 `assetDigest`（缺失时使用文件 `mtime + len` 指纹），确保同 ID 同路径替换图片立即刷新纹理。
    fn refresh_theme_runtime_dir_assets(
        &mut self,
        ctx: &egui::Context,
        theme_id: &str,
        asset_digest: Option<&str>,
    ) {
        let theme_dir =
            resolve_controlled_theme_dir(&self.prefs_dir, self.cfg.app_root.as_deref(), theme_id);
        let base_fonts = self
            .font_defs_for_theme(self.theme_runtime_v11.active().base_theme)
            .clone();
        let _ = self
            .theme_runtime_v11
            .resolve_and_install_active_fonts_with_dir(
                ctx,
                &base_fonts,
                theme_dir.as_deref(),
            );
        let svg_map =
            collect_theme_icon_svgs_from_dir(&mut self.theme_runtime_v11, theme_dir.as_deref());
        theme::set_active_theme_icon_svgs(svg_map);

        if let Some(scene_path) = self
            .theme_runtime_v11
            .resolve_scene_asset_path(theme_runtime_v11::SceneSlotKind::Home, theme_dir.as_deref())
        {
            let cache_key = compute_scene_texture_cache_key(theme_id, asset_digest, &scene_path);
            let same_cached = self
                .custom_scene_home_tex
                .as_ref()
                .is_some_and(|(k, _, _)| k == &cache_key);
            if !same_cached {
                self.custom_scene_home_tex =
                    load_theme_scene_texture(ctx, theme_id, &scene_path, cache_key);
            }
        } else {
            self.custom_scene_home_tex = None;
        }
    }

    fn queue_core_theme_sync(
        &mut self,
        active_theme_id: String,
        mut overrides: models::ThemeOverridesRemoteDto,
    ) {
        sanitize_overrides_for_core_sync(&mut overrides);
        if is_desktop_only_theme_id(&active_theme_id) {
            // 桌面端独占主题仅保存在本地 desktop-prefs.json，不向 Core 发 POST /api/themes/active
            self.pending_core_theme_intent = None;
            self.core_theme_sync_retry_count = 0;
            self.core_theme_sync_next_retry_at = None;
            let _ = save_pending_core_theme_intent(&self.prefs_dir, None);
            self.theme_center.remote_sync_status =
                Some(("桌面独占主题仅保存在本地配置".to_string(), true));
            return;
        }
        let request_id = self.next_core_theme_request_id;
        self.next_core_theme_request_id = request_id.saturating_add(1);
        let intent = PendingCoreThemeIntent {
            request_id,
            active_theme_id,
            overrides,
        };
        self.pending_core_theme_intent = Some(intent.clone());
        self.core_theme_sync_retry_count = 0;
        self.core_theme_sync_next_retry_at = None;
        let _ = save_pending_core_theme_intent(&self.prefs_dir, Some(&intent));
        self.send_pending_core_theme_sync();
    }

    fn send_pending_core_theme_sync(&mut self) {
        if self.core_theme_sync_in_flight.is_some() {
            return;
        }
        if self
            .core_theme_sync_next_retry_at
            .is_some_and(|next_at| Instant::now() < next_at)
        {
            return;
        }
        let Some(mut intent) = self.pending_core_theme_intent.clone() else {
            return;
        };
        if is_desktop_only_theme_id(&intent.active_theme_id) {
            self.pending_core_theme_intent = None;
            self.core_theme_sync_retry_count = 0;
            self.core_theme_sync_next_retry_at = None;
            let _ = save_pending_core_theme_intent(&self.prefs_dir, None);
            return;
        }
        if sanitize_overrides_for_core_sync(&mut intent.overrides) {
            self.pending_core_theme_intent = Some(intent.clone());
            let _ = save_pending_core_theme_intent(&self.prefs_dir, Some(&intent));
        }
        let expected_revision = self
            .remote_theme_known_revision
            .or(self.confirmed_core_theme_revision);
        self.core_theme_sync_in_flight = Some(intent.request_id);
        self.core_theme_inflight_expected_revision = expected_revision;
        self.api.set_active_theme_remote_with_request_id(
            intent.active_theme_id,
            intent.overrides,
            expected_revision,
            Some(intent.request_id),
        );
    }

    fn confirm_core_theme_revision(&mut self, revision: u64) {
        if revision == 0 {
            return;
        }
        self.confirmed_core_theme_revision = Some(
            self.confirmed_core_theme_revision
                .map_or(revision, |prev| prev.max(revision)),
        );
        self.remote_theme_known_revision = Some(revision);
        let _ = save_core_theme_revision(
            &self.prefs_dir,
            self.confirmed_core_theme_revision,
        );
    }

    fn confirm_pending_core_theme_intent(&mut self, request_id: u64, revision: u64) {
        if self
            .pending_core_theme_intent
            .as_ref()
            .is_some_and(|intent| intent.request_id == request_id)
        {
            self.pending_core_theme_intent = None;
            self.core_theme_sync_retry_count = 0;
            self.core_theme_sync_next_retry_at = None;
            let _ = save_pending_core_theme_intent(&self.prefs_dir, None);
        }
        self.confirm_core_theme_revision(revision);
    }

    fn clear_pending_core_theme_intent_with_invalid_palette(&mut self, purge_palette_override: bool) {
        self.pending_core_theme_intent = None;
        self.core_theme_sync_retry_count = 0;
        self.core_theme_sync_next_retry_at = None;
        let _ = save_pending_core_theme_intent(&self.prefs_dir, None);
        if purge_palette_override && self.explicit_theme_overrides.palette_theme_id.is_some() {
            self.explicit_theme_overrides.palette_theme_id = None;
            let _ = save_desktop_explicit_theme_overrides_in_dir(
                &self.prefs_dir,
                &self.explicit_theme_overrides,
            );
        }
    }

    fn handle_core_theme_sync_result(
        &mut self,
        ctx: &egui::Context,
        request_id: Option<u64>,
        result: Result<models::ThemeActiveSyncResponse, String>,
    ) {
        let matching_ticket = request_id
            .filter(|id| self.core_theme_sync_in_flight == Some(*id));
        let expected_revision = matching_ticket
            .and_then(|_| self.core_theme_inflight_expected_revision.take());
        if matching_ticket.is_some() {
            self.core_theme_sync_in_flight = None;
        }

        match result {
            Ok(response) if response.ok && !response.conflict => {
                self.core_theme_sync_retry_count = 0;
                self.core_theme_sync_next_retry_at = None;
                let mut dto = response.snapshot.as_ref().and_then(|value| {
                    (!catalog_entry_audit_rejected(value))
                        .then(|| {
                            serde_json::from_value::<
                                theme_runtime_v11::ThemeSnapshotRemoteDto,
                            >(value.clone())
                            .ok()
                        })
                        .flatten()
                });
                let mut revision = response
                    .state
                    .as_ref()
                    .map_or(0, |state| state.revision);
                if let Some(snapshot) = dto.as_ref() {
                    revision = revision.max(snapshot.revision);
                }
                if revision == 0 {
                    revision = expected_revision.map_or(0, |expected| expected.saturating_add(1));
                }
                let confirmed_ticket = matching_ticket.filter(|ticket| {
                    self.pending_core_theme_intent
                        .as_ref()
                        .is_some_and(|intent| intent.request_id == *ticket)
                });
                if let Some(ticket) = confirmed_ticket {
                    self.confirm_pending_core_theme_intent(ticket, revision);
                } else {
                    self.confirm_core_theme_revision(revision);
                }

                if let Some(snapshot) = dto.as_mut() {
                    if snapshot.revision == 0 {
                        snapshot.revision = revision;
                    }
                    if snapshot.revision > 0 {
                        self.remote_theme_known_revision = Some(snapshot.revision);
                    }
                    self.remote_theme_snapshots
                        .insert(snapshot.active_theme_id.clone(), snapshot.clone());
                }
                if let Some(ts) = response
                    .state
                    .as_ref()
                    .and_then(|state| state.updated_at.as_deref())
                    .map(str::trim)
                    .filter(|ts| !ts.is_empty())
                {
                    self.last_remote_theme_updated_at = Some(ts.to_string());
                }
                if let Some(snapshot) = dto.as_ref() {
                    self.last_remote_theme_rev_digest =
                        Some((snapshot.revision, snapshot.effective_digest()));
                    if self.pending_core_theme_intent.is_none()
                        && !self.theme_center.is_previewing()
                    {
                        let _ = self.apply_remote_theme_snapshot_dto(ctx, snapshot, None, true);
                    }
                }
                if !response.themes.is_empty() {
                    let active_id = response
                        .state
                        .as_ref()
                        .map(|state| state.active_theme_id.as_str());
                    for raw_entry in &response.themes {
                        if let Some(theme_id) = raw_entry
                            .get("id")
                            .and_then(|value| value.as_str())
                            .map(str::trim)
                            .filter(|value| !value.is_empty())
                        {
                            if let Some(entry_dto) =
                                extract_snapshot_dto_from_catalog_entry(theme_id, raw_entry)
                            {
                                self.remote_theme_snapshots
                                    .insert(theme_id.to_string(), entry_dto);
                            } else if catalog_entry_audit_rejected(raw_entry) {
                                self.remote_theme_snapshots.remove(theme_id);
                            }
                        }
                    }
                    self.theme_center
                        .update_remote_themes_from_values(&response.themes, active_id);
                }
                if self.pending_core_theme_intent.is_some() {
                    self.theme_center.remote_sync_status = Some((
                        "较新的本地主题选择仍在等待 Core 确认".to_string(),
                        false,
                    ));
                    self.send_pending_core_theme_sync();
                } else {
                    self.theme_center.remote_sync_status =
                        Some(("已同步 Core".to_string(), true));
                }
            }
            Ok(response) => {
                if let Some(state) = response.state.as_ref() {
                    self.remote_theme_known_revision = Some(state.revision);
                }
                let status_code = if response.conflict && response.status_code == 0 {
                    409
                } else {
                    response.status_code
                };
                let err_msg = response.error.as_deref();
                let now = Instant::now();
                match decide_core_theme_sync_failure(
                    status_code,
                    response.conflict,
                    err_msg,
                    self.core_theme_sync_retry_count,
                ) {
                    CoreThemeSyncFailureDecision::DropPermanent { purge_palette } => {
                        let msg = response.error.unwrap_or_else(|| {
                            format!("Core 拒绝该主题配置 (HTTP {status_code})，已停止同步重试")
                        });
                        eprintln!(
                            "[theme-sync] 永久客户端错误 (HTTP {status_code})，已清除 pendingCoreThemeIntent 且不再重试: {msg}"
                        );
                        self.clear_pending_core_theme_intent_with_invalid_palette(purge_palette);
                        self.theme_center.remote_sync_status = Some((msg.clone(), false));
                        self.show_toast(msg, false);
                    }
                    CoreThemeSyncFailureDecision::RetryAfter {
                        next_retry_count,
                        delay,
                    } => {
                        self.core_theme_sync_retry_count = next_retry_count;
                        self.core_theme_sync_next_retry_at = Some(now + delay);
                        let msg = response.error.unwrap_or_else(|| {
                            format!(
                                "Core 主题同步冲突/暂不可用，将于 {}s 后重试（第 {next_retry_count}/3 次）",
                                delay.as_secs()
                            )
                        });
                        eprintln!(
                            "[theme-sync] 临时错误 (HTTP {status_code})，退避 {}s 后进行第 {next_retry_count}/3 次重试: {msg}",
                            delay.as_secs()
                        );
                        self.theme_center.remote_sync_status = Some((msg.clone(), false));
                        self.show_toast(msg, false);
                    }
                    CoreThemeSyncFailureDecision::GiveUpExhausted => {
                        let msg = response.error.unwrap_or_else(|| {
                            "Core 主题同步连续重试 3 次仍未成功，已放弃并保留本地偏好".to_string()
                        });
                        eprintln!(
                            "[theme-sync] 达到最大重试上限 (3 次，HTTP {status_code})，已放弃并清除 pendingCoreThemeIntent: {msg}"
                        );
                        self.clear_pending_core_theme_intent_with_invalid_palette(false);
                        self.theme_center.remote_sync_status = Some((msg.clone(), false));
                        self.show_toast(msg, false);
                    }
                }
            }
            Err(error) => {
                let now = Instant::now();
                match decide_core_theme_sync_failure(
                    0,
                    false,
                    Some(error.as_str()),
                    self.core_theme_sync_retry_count,
                ) {
                    CoreThemeSyncFailureDecision::DropPermanent { purge_palette } => {
                        eprintln!(
                            "[theme-sync] 不可恢复错误，已清除 pendingCoreThemeIntent: {error}"
                        );
                        self.clear_pending_core_theme_intent_with_invalid_palette(purge_palette);
                        self.theme_center.remote_sync_status =
                            Some((format!("主题同步已停止：{error}"), false));
                    }
                    CoreThemeSyncFailureDecision::RetryAfter {
                        next_retry_count,
                        delay,
                    } => {
                        self.core_theme_sync_retry_count = next_retry_count;
                        self.core_theme_sync_next_retry_at = Some(now + delay);
                        eprintln!(
                            "[theme-sync] 网络/临时错误，退避 {}s 后第 {next_retry_count}/3 次重试: {error}",
                            delay.as_secs()
                        );
                        self.theme_center.remote_sync_status = Some((
                            format!(
                                "离线 · {}s 后重试同步（{next_retry_count}/3）",
                                delay.as_secs()
                            ),
                            false,
                        ));
                        self.show_toast(format!("Core 主题同步暂不可用：{error}"), false);
                    }
                    CoreThemeSyncFailureDecision::GiveUpExhausted => {
                        eprintln!(
                            "[theme-sync] 网络同步连续失败 3 次，已放弃并清除 pendingCoreThemeIntent: {error}"
                        );
                        self.clear_pending_core_theme_intent_with_invalid_palette(false);
                        self.theme_center.remote_sync_status = Some((
                            "Core 主题同步已达重试上限，已保留本地配置".to_string(),
                            false,
                        ));
                        self.show_toast(
                            "Core 主题同步连续失败 3 次，已保留本地配置".to_string(),
                            false,
                        );
                    }
                }
            }
        }
    }

    /// Wave 9 P1-18：在不破坏已提交自定义快照的前提下，对自定义 `ThemeKey::Custom` 执行实时预览。
    fn apply_custom_theme_preview_dto(
        &mut self,
        ctx: &egui::Context,
        dto: &theme_runtime_v11::ThemeSnapshotRemoteDto,
        preview_overrides: &ThemeOverrides,
    ) -> bool {
        let snap = theme_runtime_v11::ThemeSnapshot {
            revision: dto.revision,
            digest: dto.effective_digest(),
            active_theme_id: dto.active_theme_id.clone(),
            manifest: dto.manifest.clone(),
            overrides: None,
        };
        let Ok(resolved) = self.theme_runtime_v11.begin_preview(&snap) else {
            return false;
        };
        self.theme_center.draft_theme = resolved.base_theme;
        if resolved.base_theme == ThemeId::TideLetterR2
            && resolved.shell_profile.as_deref() != Some("classic")
        {
            self.prepare_shell_for_theme_preview(ThemeId::TideLetterR2);
        } else if let Some(profile) = resolved.shell_profile.as_deref() {
            let mode = match profile {
                "tide-arc" => Some(DesktopShellMode::TideArc),
                "astral-island" => Some(DesktopShellMode::TideArc),
                "classic" => Some(DesktopShellMode::Classic),
                _ => None,
            };
            if let Some(mode) = mode {
                let preset_id = resolved
                    .ui_preset
                    .as_ref()
                    .map(|preset| preset.id.as_str())
                    .unwrap_or(profile);
                let layout = resolved
                    .ui_preset
                    .as_ref()
                    .map(|preset| preset.layout.clone())
                    .unwrap_or(serde_json::Value::Null);
                self.theme_center.preview_ui_preset_with_layout(
                    preset_id,
                    mode,
                    layout,
                );
                self.set_desktop_shell_mode_preview(mode);
            }
        }
        ctx.set_fonts(self.font_defs_for_theme(resolved.base_theme).clone());
        let clean = preview_overrides.clone().sanitized();
        self.theme_xfade.active = false;
        theme::set_render_palette_override(None);
        theme::apply_resolved_runtime_theme(ctx, &resolved, &clean);
        self.refresh_theme_runtime_dir_assets(
            ctx,
            resolved.key.as_str(),
            dto.asset_digest
                .as_deref()
                .or(Some(resolved.digest.as_str())),
        );
        ctx.request_repaint();
        true
    }

    /// 经由 Wave 9-B `theme_runtime_v11::DynamicThemeRuntime::apply_remote_snapshot` 解析并热应用
    /// Core `ThemeSnapshotRemoteDto`（完整消费 `revision` / `manifestDigest` / `assetDigest` / `digest` / 可空 `overrides`，
    /// 绝不读取上一主题 `active_theme_overrides()` 跨主题污染新主题 manifest 的 `fontScale`/`motion`，
    /// 并加载 `<dataDir>/themes/<id>` 字体/SVG/场景资产 + 持久化 `ThemeKey` 快照与稀疏 `explicitThemeOverrides`）。
    fn apply_remote_theme_snapshot_dto(
        &mut self,
        ctx: &egui::Context,
        dto: &theme_runtime_v11::ThemeSnapshotRemoteDto,
        explicit_override_for_call: Option<&models::ExplicitUserThemeOverrides>,
        persist_local: bool,
    ) -> bool {
        let previous_key = self.theme_runtime_v11.active().key.clone();
        let previous_shell_profile = self.theme_runtime_v11.active().shell_profile.clone();
        let previous_ui_preset = self.theme_runtime_v11.active().ui_preset.clone();
        match self.theme_runtime_v11.apply_remote_snapshot(dto) {
            Ok(resolved) => {
                let runtime_profile_changed = previous_key != resolved.key
                    || previous_shell_profile != resolved.shell_profile
                    || previous_ui_preset != resolved.ui_preset;
                if runtime_profile_changed {
                    let declared_profile = resolved.shell_profile.as_deref();
                    let mode = match declared_profile {
                        Some("classic") => Some(DesktopShellMode::Classic),
                        Some("tide-arc" | "astral-island") => Some(DesktopShellMode::TideArc),
                        Some(_) => None,
                        None if theme_runtime_v11::theme_has_refactored_ui(
                            resolved.key.as_str(),
                            resolved.ui_preset.as_ref().map(|preset| preset.shell_profile.as_str()),
                        ) => Some(DesktopShellMode::TideArc),
                        None => None,
                    };
                    if let Some(mode) = mode {
                        let preset_id = resolved.ui_preset.as_ref().map(|preset| preset.id.as_str())
                            .or(declared_profile)
                            .unwrap_or("tide-arc");
                        if persist_local {
                            self.set_desktop_shell_mode(mode);
                            if let Some(preset) = resolved.ui_preset.as_ref() {
                                self.theme_center.commit_ui_preset_with_layout(
                                    preset_id,
                                    mode,
                                    preset.layout.clone(),
                                );
                            } else {
                                self.theme_center.commit_ui_preset(preset_id);
                            }
                            let _ = save_desktop_ui_preset_pref(&self.prefs_dir, preset_id);
                            let _ = save_desktop_ui_preset_layout_pref(
                                &self.prefs_dir,
                                &self.theme_center.persisted_ui_preset_layout,
                            );
                        } else {
                            if let Some(preset) = resolved.ui_preset.as_ref() {
                                self.theme_center.preview_ui_preset_with_layout(
                                    preset_id,
                                    mode,
                                    preset.layout.clone(),
                                );
                            } else {
                                self.theme_center.preview_ui_preset(preset_id, mode);
                            }
                            self.set_desktop_shell_mode_preview(mode);
                        }
                        self.tide_r2.set_view(if self.tab == WorkspaceTab::Settings
                            && self.settings.sub_tab == SettingsSubTab::ThemeCenter
                        {
                            tide_r2::TideR2View::Workspace
                        } else {
                            tide_r2::TideR2View::Home
                        });
                    }
                }
                let explicit = explicit_override_for_call
                    .cloned()
                    .unwrap_or_else(|| self.explicit_theme_overrides.clone());
                let effective_ov = resolve_theme_switch_overrides(
                    &explicit,
                    dto.overrides.as_ref(),
                    resolved.typography.scale,
                    resolved.motion,
                );
                self.theme_xfade.active = false;
                theme::set_render_palette_override(None);
                ctx.set_fonts(self.font_defs_for_theme(resolved.base_theme).clone());
                if resolved.key.is_custom() {
                    theme::apply_resolved_runtime_theme(ctx, &resolved, &effective_ov);
                    self.refresh_theme_runtime_dir_assets(
                        ctx,
                        resolved.key.as_str(),
                        dto.asset_digest
                            .as_deref()
                            .or(Some(resolved.digest.as_str())),
                    );
                    self.committed_custom_snapshot = Some(dto.clone());
                    self.remote_theme_snapshots
                        .insert(resolved.key.as_str().to_string(), dto.clone());
                } else {
                    theme::set_active_theme_icon_svgs(std::collections::HashMap::new());
                    self.custom_scene_home_tex = None;
                    self.committed_custom_snapshot = None;
                    apply_theme_with_overrides(ctx, resolved.base_theme, &effective_ov);
                }
                if dto.revision > 0 {
                    self.remote_theme_known_revision = Some(
                        self.remote_theme_known_revision
                            .map_or(dto.revision, |prev| prev.max(dto.revision)),
                    );
                }
                if effective_ov.sync_avatar_on_theme_change {
                    self.live2d_state.sync_theme(resolved.base_theme);
                    self.live2d_bank.sync_theme(ctx, resolved.base_theme);
                    self.sync_stage_actor(resolved.base_theme);
                }
                self.theme_center.sync_external_committed_key(
                    resolved.key.clone(),
                    resolved.base_theme,
                    effective_ov.clone(),
                );
                self.last_remote_theme_rev_digest = Some((dto.revision, dto.effective_digest()));
                if persist_local {
                    let snap_val = serde_json::to_value(dto).ok();
                    let _ = save_desktop_theme_key_pref(
                        &self.prefs_dir,
                        &resolved.key,
                        resolved.base_theme,
                        snap_val.as_ref(),
                    );
                    let _ = save_desktop_theme_overrides_in_dir(&self.prefs_dir, &effective_ov);
                    let _ =
                        save_desktop_explicit_theme_overrides_in_dir(&self.prefs_dir, &explicit);
                    if dto.revision > 0 {
                        self.confirmed_core_theme_revision = Some(
                            self.confirmed_core_theme_revision
                                .map_or(dto.revision, |prev| prev.max(dto.revision)),
                        );
                        let _ = save_core_theme_revision(
                            &self.prefs_dir,
                            self.confirmed_core_theme_revision,
                        );
                    }
                }
                ctx.request_repaint();
                true
            }
            Err(_) => false,
        }
    }

    /// 触发 320ms 棱镜虹光斜扫换魂转场（在 `MotionMode::Off` 或极简低功耗模式自动静音跳过）。
    fn trigger_p3r_prism_wipe(
        &mut self,
        from_accent: Color32,
        to_accent: Color32,
        motion: theme::MotionMode,
    ) {
        if self.low_power_lite_mode || motion == theme::MotionMode::Off {
            self.p3r_wipe_progress = 1.0;
            return;
        }
        self.p3r_wipe_from_color = from_accent;
        self.p3r_wipe_to_color = to_accent;
        self.p3r_wipe_progress = 0.0;
    }

    /// 推断当前 P3R 激活角色 ID（如 `"gemini"` / `"deepseek"` / `"gpt"` ... `"glm"`）与当前画风（攻/立）。
    fn current_p3r_cast_and_style(&self) -> (String, ui_assets::P3rWallpaperStyle) {
        let ov = active_theme_overrides();
        resolve_p3r_cast_and_style(
            ov.p3r_cast_id.as_deref(),
            ov.p3r_wallpaper_slug.as_deref(),
            self.theme_center.p3r_style_filter,
        )
    }

    /// 左侧 01-09 换魂色环或「攻/立」速切一键换魂：
    /// 同步切换 P3R 角色色板 + 对应画风高清壁纸 + 320ms 棱镜虹光斜扫 + 原子落盘！
    fn switch_p3r_soul_cast(
        &mut self,
        ctx: &egui::Context,
        raw_cast_id: &str,
        style_override: Option<ui_assets::P3rWallpaperStyle>,
    ) {
        let prev_accent = active_palette().accent_primary;
        let (_, cur_style) = self.current_p3r_cast_and_style();
        let target_style = style_override.unwrap_or(cur_style);
        self.theme_center.p3r_style_filter = target_style;

        let norm_cast = theme::normalize_p3r_cast_id(raw_cast_id)
            .unwrap_or("deepseek")
            .to_string();
        if let Some(index) = theme::P3R_CAST_THEMES
            .iter()
            .position(|cast| cast.id == norm_cast)
        {
            self.theme_center.p3r_selected_idx = index;
        }
        let target_slug = self
            .find_p3r_wallpaper_for_cast(&norm_cast)
            .map(|wp| wp.slug.clone());
        let clean = p3r_cast_overrides(
            &active_theme_overrides(),
            &norm_cast,
            target_slug.as_deref(),
        );
        let next_accent = theme::effective_palette_for(ThemeId::P3rReload, &clean).accent_primary;
        self.trigger_p3r_prism_wipe(prev_accent, next_accent, clean.motion_mode);
        self.last_p3r_slug = clean.p3r_wallpaper_slug.clone();
        self.last_p3r_cast = clean.p3r_cast_id.clone();
        self.theme_center
            .sync_external_committed(ThemeId::P3rReload, clean.clone());
        self.committed_custom_snapshot = None;
        self.apply_theme_live(ctx, ThemeId::P3rReload, &clean);
        self.explicit_theme_overrides.p3r_cast_id = clean.p3r_cast_id.clone();
        self.explicit_theme_overrides.p3r_wallpaper_slug = clean.p3r_wallpaper_slug.clone();
        let _ = save_desktop_theme_pref(&self.prefs_dir, ThemeId::P3rReload);
        let _ = save_desktop_theme_overrides_in_dir(&self.prefs_dir, &clean);
        let _ = save_desktop_explicit_theme_overrides_in_dir(
            &self.prefs_dir,
            &self.explicit_theme_overrides,
        );
        let remote_ov = self
            .explicit_theme_overrides
            .to_remote_dto(clean.sync_avatar_on_theme_change);
        self.queue_core_theme_sync(
            ThemeId::P3rReload.as_str().to_string(),
            remote_ov,
        );

        let style_zh = match target_style {
            ui_assets::P3rWallpaperStyle::AllOut => "总攻击",
            ui_assets::P3rWallpaperStyle::Portrait => "负空间立绘",
        };
        let char_label = theme::p3r_cast_spec(&norm_cast)
            .map(|s| format!("{} {}", s.num, s.name_zh))
            .unwrap_or_else(|| norm_cast.clone());
        self.show_toast(format!("已换魂「{char_label} · {style_zh}」"), true);
        ctx.request_repaint();
    }

    /// 切换「攻（16:9 总攻击）⇄ 立（负空间立绘）」双画风并触发棱镜虹光斜扫。
    fn toggle_p3r_wallpaper_style(&mut self, ctx: &egui::Context) {
        let (cast_id, cur_style) = self.current_p3r_cast_and_style();
        let next_style = match cur_style {
            ui_assets::P3rWallpaperStyle::AllOut => ui_assets::P3rWallpaperStyle::Portrait,
            ui_assets::P3rWallpaperStyle::Portrait => ui_assets::P3rWallpaperStyle::AllOut,
        };
        self.switch_p3r_soul_cast(ctx, &cast_id, Some(next_style));
    }

    /// 根据 P3R 角色 ID 自动在本地壁纸目录中匹配对应壁纸条目（兼容 `"gpt"` <-> `"chatgpt"`，优先当前画风）。
    fn find_p3r_wallpaper_for_cast(&self, cast_id: &str) -> Option<&ui_assets::P3rWallpaperEntry> {
        let matches_char = |e: &ui_assets::P3rWallpaperEntry| -> bool {
            e.character_id.eq_ignore_ascii_case(cast_id)
                || (cast_id == "gpt" && e.character_id.eq_ignore_ascii_case("chatgpt"))
                || theme::normalize_p3r_cast_id(e.character_id) == Some(cast_id)
        };
        let preferred = self.theme_center.p3r_style_filter;
        self.p3r_wallpapers
            .entries()
            .iter()
            .find(|e| matches_char(e) && e.style == preferred)
            .or_else(|| {
                self.p3r_wallpapers
                    .entries()
                    .iter()
                    .find(|e| matches_char(e))
            })
    }

    /// 识别形如 `"p3r-<char>"`（例如 `"p3r-claude"`、`"p3r-gpt"`）的远端/社区主题 ID，
    /// 直接切换原生桌面端至 `ThemeId::P3rReload` + 对应角色完整色板 + 匹配高清壁纸 + 对角线斜切转场。
    fn try_apply_p3r_cast_theme_by_id(&mut self, ctx: &egui::Context, theme_id: &str) -> bool {
        let trimmed = theme_id.trim().to_ascii_lowercase();
        let has_p3r_prefix = trimmed.starts_with("p3r-") || trimmed.starts_with("p3r_");
        if !has_p3r_prefix {
            return false;
        }
        let Some(cast_id) = theme::normalize_p3r_cast_id(&trimmed) else {
            return false;
        };
        let target_slug = self
            .find_p3r_wallpaper_for_cast(cast_id)
            .map(|wp| wp.slug.clone());
        let clean = p3r_cast_overrides(
            &self.theme_center.draft_overrides,
            cast_id,
            target_slug.as_deref(),
        );
        let prev_accent = active_palette().accent_primary;
        let next_accent = theme::effective_palette_for(ThemeId::P3rReload, &clean).accent_primary;
        self.trigger_p3r_prism_wipe(prev_accent, next_accent, clean.motion_mode);
        self.last_p3r_slug = clean.p3r_wallpaper_slug.clone();
        self.last_p3r_cast = clean.p3r_cast_id.clone();
        self.theme_center
            .sync_external_committed(ThemeId::P3rReload, clean.clone());
        self.theme_center.active_remote_theme_id = Some(theme_id.to_string());
        self.committed_custom_snapshot = None;
        self.apply_theme_live(ctx, ThemeId::P3rReload, &clean);
        self.explicit_theme_overrides.p3r_cast_id = clean.p3r_cast_id.clone();
        self.explicit_theme_overrides.p3r_wallpaper_slug = clean.p3r_wallpaper_slug.clone();
        let _ = save_desktop_theme_pref(&self.prefs_dir, ThemeId::P3rReload);
        let _ = save_desktop_theme_overrides_in_dir(&self.prefs_dir, &clean);
        let _ = save_desktop_explicit_theme_overrides_in_dir(
            &self.prefs_dir,
            &self.explicit_theme_overrides,
        );
        let remote_ov = self
            .explicit_theme_overrides
            .to_remote_dto(clean.sync_avatar_on_theme_change);
        self.queue_core_theme_sync(
            theme_id.to_string(),
            remote_ov,
        );
        let label = theme::p3r_cast_spec(cast_id)
            .map(|s| format!("{} {} · {}", s.num, s.name_zh, s.title_zh))
            .unwrap_or_else(|| theme_id.to_string());
        self.show_toast(format!("已原生变身 P3R 主题「{label}」"), true);
        true
    }

    fn handle_theme_center_action(&mut self, ctx: &egui::Context, action: ThemeCenterAction) {
        match action {
            ThemeCenterAction::SetUiPreset(preset) => {
                let was_classic = self.shell_mode == DesktopShellMode::Classic;
                self.set_desktop_ui_preset(&preset);
                self.tide_r2.set_view(if self.shell_mode == DesktopShellMode::Classic
                    || (self.tab == WorkspaceTab::Settings
                        && self.settings.sub_tab == SettingsSubTab::ThemeCenter)
                {
                    tide_r2::TideR2View::Workspace
                } else if was_classic {
                    tide_r2::TideR2View::Home
                } else {
                    self.tide_r2.view
                });
                ctx.request_repaint();
            }
            ThemeCenterAction::ExportUiPreset(manifest) => {
                let json = serde_json::to_string_pretty(&serde_json::json!({
                    "schema": "agentsoul.ui-preset/v1.2",
                    "manifest": manifest,
                }))
                .unwrap_or_else(|_| "{}".to_string());
                ctx.copy_text(json);
                self.theme_center.package_busy = true;
                self.api.package_theme(serde_json::json!({ "manifest": manifest }));
                self.theme_center.set_feedback(
                    "已复制 UI 预设 JSON，并开始生成 .soultheme 包",
                    true,
                    self.elapsed,
                );
            }
            ThemeCenterAction::EnableTideLetter => {
                self.apply_and_persist_theme(ctx, ThemeId::TideLetterR2);
            }
            ThemeCenterAction::RestoreOriginalInterface => {
                self.restore_original_interface(ctx);
            }
            ThemeCenterAction::Preview {
                theme,
                mut overrides,
            } => {
                if self.low_power_lite_mode {
                    self.preview_explicit_overrides_snapshot = None;
                    self.theme_center.revert_preview_key();
                    self.show_toast("请先退出纯白极简模式再试穿", false);
                    return;
                }
                let preview_shell = if theme == ThemeId::TideLetterR2 {
                    DesktopShellMode::TideArc
                } else {
                    self.theme_center.draft_shell_mode
                };
                let preset_id = if theme == ThemeId::TideLetterR2 {
                    "tide-arc".to_string()
                } else {
                    self.theme_center.draft_ui_preset.clone()
                };
                let preset_layout = if theme == ThemeId::TideLetterR2 {
                    theme_runtime_v11::normalize_ui_preset(
                        &serde_json::Value::String("tide-arc".to_string()),
                        None,
                    )
                    .map(|preset| preset.layout)
                    .unwrap_or(serde_json::Value::Null)
                } else {
                    self.theme_center.draft_ui_preset_layout.clone()
                };
                self.theme_center.preview_ui_preset_with_layout(
                    &preset_id,
                    preview_shell,
                    preset_layout,
                );
                self.set_desktop_shell_mode_preview(preview_shell);
                if theme == ThemeId::TideLetterR2 {
                    self.tide_r2.set_view(tide_r2::TideR2View::Workspace);
                }
                // Wave 9 P1-19：首次进入预览时保存显式覆盖快照，撤销时完整还原，杜绝未保存编辑污染下次切换
                if self.preview_explicit_overrides_snapshot.is_none() {
                    self.preview_explicit_overrides_snapshot =
                        Some(self.explicit_theme_overrides.clone());
                }
                if theme == ThemeId::P3rReload {
                    if let Some(cast_id) = overrides.p3r_cast_id.as_deref() {
                        let cast_changed = self
                            .last_p3r_cast
                            .as_deref()
                            .map_or(true, |last| !last.eq_ignore_ascii_case(cast_id));
                        if cast_changed {
                            overrides.p3r_wallpaper_slug = None;
                            if let Some(wallpaper) = self.find_p3r_wallpaper_for_cast(cast_id) {
                                overrides.p3r_wallpaper_slug = Some(wallpaper.slug.clone());
                            }
                            self.theme_center.draft_overrides = overrides.clone();
                        }
                    }
                }
                let prev_eff = active_theme_overrides();
                self.explicit_theme_overrides
                    .record_diff_from(&prev_eff, &overrides);
                let target_key = self.theme_center.active_theme_key().clone();
                if let theme_runtime_v11::ThemeKey::Custom(ref custom_id) = target_key {
                    let dto_opt = self
                        .committed_custom_snapshot
                        .as_ref()
                        .filter(|d| d.active_theme_id == *custom_id)
                        .cloned()
                        .or_else(|| self.remote_theme_snapshots.get(custom_id).cloned())
                        .or_else(|| {
                            custom_id
                                .eq_ignore_ascii_case("tide-r2")
                                .then(tide_r2_local_snapshot)
                        });
                    let Some(dto) = dto_opt else {
                        self.preview_explicit_overrides_snapshot = None;
                        self.theme_center.revert_preview_key();
                        self.theme_runtime_v11.cancel_preview();
                        self.set_desktop_shell_mode_preview(
                            self.theme_center.draft_shell_mode,
                        );
                        self.show_toast(
                            format!("自定义主题「{custom_id}」缺少可验证快照，已取消试穿"),
                            false,
                        );
                        return;
                    };
                    if !self.apply_custom_theme_preview_dto(ctx, &dto, &overrides) {
                        self.preview_explicit_overrides_snapshot = None;
                        self.theme_center.revert_preview_key();
                        self.theme_runtime_v11.cancel_preview();
                        self.set_desktop_shell_mode_preview(
                            self.theme_center.draft_shell_mode,
                        );
                        self.show_toast(
                            format!("自定义主题「{custom_id}」校验失败，已取消试穿"),
                            false,
                        );
                    }
                    return;
                }
                let was_endfield = active_theme() == ThemeId::EndfieldIndustrial;
                if theme == ThemeId::P3rReload
                    && (active_theme() != ThemeId::P3rReload
                        || overrides.p3r_wallpaper_slug != self.last_p3r_slug
                        || overrides.p3r_cast_id != self.last_p3r_cast)
                {
                    let prev_accent = active_palette().accent_primary;
                    let next_accent =
                        theme::effective_palette_for(ThemeId::P3rReload, &overrides).accent_primary;
                    self.trigger_p3r_prism_wipe(prev_accent, next_accent, overrides.motion_mode);
                    self.last_p3r_slug = overrides.p3r_wallpaper_slug.clone();
                    self.last_p3r_cast = overrides.p3r_cast_id.clone();
                }
                self.apply_theme_live(ctx, theme, &overrides);
                if !was_endfield && theme == ThemeId::EndfieldIndustrial {
                    self.endfield_transition.trigger(
                        "SEC-13 // ENDFIELD",
                        1.0,
                        overrides.motion_mode,
                        self.low_power_lite_mode,
                    );
                }
            }
            ThemeCenterAction::PreviewStore {
                theme,
                key,
                overrides,
                manifest,
            } => {
                if self.low_power_lite_mode {
                    self.preview_explicit_overrides_snapshot = None;
                    self.theme_center.revert_preview_key();
                    self.show_toast("请先退出纯白极简模式再试穿", false);
                    return;
                }
                let baseline_shell = if theme == ThemeId::TideLetterR2 {
                    DesktopShellMode::TideArc
                } else {
                    self.theme_center.draft_shell_mode
                };
                let baseline_preset = self.theme_center.draft_ui_preset.clone();
                let baseline_layout = self.theme_center.draft_ui_preset_layout.clone();
                self.theme_center.preview_ui_preset_with_layout(
                    &baseline_preset,
                    baseline_shell,
                    baseline_layout,
                );
                self.set_desktop_shell_mode_preview(baseline_shell);
                let Some(manifest) = manifest else {
                    self.preview_explicit_overrides_snapshot = None;
                    self.theme_center.revert_preview_key();
                    self.set_desktop_shell_mode_preview(
                        self.theme_center.draft_shell_mode,
                    );
                    self.show_toast("商店主题缺少 manifest，已取消试穿", false);
                    return;
                };
                let snap = theme_runtime_v11::ThemeSnapshot {
                    revision: 0,
                    digest: format!("store-preview:{}", key.as_str()),
                    active_theme_id: key.as_str().to_string(),
                    manifest,
                    overrides: None,
                };
                if theme_runtime_v11::resolve_theme_snapshot(&snap).is_err() {
                    self.preview_explicit_overrides_snapshot = None;
                    self.theme_center.revert_preview_key();
                    self.set_desktop_shell_mode_preview(
                        self.theme_center.draft_shell_mode,
                    );
                    self.show_toast("商店主题 manifest 校验失败，已取消试穿", false);
                    return;
                }
                let dto = theme_runtime_v11::ThemeSnapshotRemoteDto {
                    schema: Some("agentsoul.theme-snapshot/v1".to_string()),
                    revision: 0,
                    digest: Some(snap.digest),
                    manifest_digest: None,
                    asset_digest: None,
                    active_theme_id: snap.active_theme_id,
                    manifest: snap.manifest,
                    overrides: None,
                    updated_at: None,
                };
                if !self.apply_custom_theme_preview_dto(ctx, &dto, &overrides) {
                    self.preview_explicit_overrides_snapshot = None;
                    self.theme_center.revert_preview_key();
                    self.theme_runtime_v11.cancel_preview();
                    self.set_desktop_shell_mode_preview(
                        self.theme_center.draft_shell_mode,
                    );
                    self.show_toast("商店主题无法应用，已取消试穿", false);
                }
            }
            ThemeCenterAction::ApplyAndSave { theme, overrides } => {
                let target_key = self.theme_center.active_theme_key().clone();
                let custom_dto = if let theme_runtime_v11::ThemeKey::Custom(custom_id) = &target_key {
                    let dto = self
                        .committed_custom_snapshot
                        .as_ref()
                        .filter(|d| d.active_theme_id == *custom_id)
                        .cloned()
                        .or_else(|| self.remote_theme_snapshots.get(custom_id).cloned())
                        .or_else(|| {
                            custom_id
                                .eq_ignore_ascii_case("tide-r2")
                                .then(tide_r2_local_snapshot)
                        });
                    let Some(dto) = dto else {
                        self.show_toast(
                            format!("自定义主题「{custom_id}」缺少可验证快照，未应用或保存"),
                            false,
                        );
                        return;
                    };
                    if theme_runtime_v11::resolve_remote_theme_snapshot(&dto).is_err() {
                        self.show_toast(
                            format!("自定义主题「{custom_id}」快照校验失败，未应用或保存"),
                            false,
                        );
                        return;
                    }
                    Some(dto)
                } else {
                    None
                };
                self.exit_lite_mode_for_explicit_theme();
                self.preview_explicit_overrides_snapshot = None;
                if theme != ThemeId::TideLetterR2 && active_theme() == ThemeId::TideLetterR2 {
                    self.pre_tide_restore = None;
                    let _ = save_tide_arc_restore_pref(&self.prefs_dir, None);
                }
                self.prepare_shell_for_theme(theme);
                let prev_eff = active_theme_overrides();
                let clean = overrides.sanitized();
                self.explicit_theme_overrides
                    .record_diff_from(&prev_eff, &clean);
                if clean.palette_theme_id.is_none() {
                    self.explicit_theme_overrides.palette_theme_id = None;
                }
                if clean.sync_avatar_on_theme_change {
                    self.avatar_custom_active = false;
                }
                let remote_ov = self
                    .explicit_theme_overrides
                    .to_remote_dto(clean.sync_avatar_on_theme_change);

                if let theme_runtime_v11::ThemeKey::Custom(custom_id) = &target_key {
                    let Some(dto) = custom_dto else {
                        self.show_toast(
                            format!("自定义主题「{custom_id}」快照缺失，未覆盖本地主题"),
                            false,
                        );
                        return;
                    };
                    if !self.apply_remote_theme_snapshot_dto(ctx, &dto, None, true) {
                        self.show_toast(
                            format!("自定义主题「{custom_id}」无法解析，未覆盖本地主题"),
                            false,
                        );
                        return;
                    }
                    if custom_id.eq_ignore_ascii_case("tide-r2") {
                        self.tide_r2.set_view(tide_r2::TideR2View::Home);
                        self.show_toast("已应用并保存本地 Tide R2 主题".to_string(), true);
                        return;
                    }
                    self.queue_core_theme_sync(custom_id.clone(), remote_ov);
                    self.show_toast(format!("已应用并保存社区主题「{custom_id}」"), true);
                    return;
                }

                let was_endfield = active_theme() == ThemeId::EndfieldIndustrial;
                if theme == ThemeId::P3rReload
                    && (active_theme() != ThemeId::P3rReload
                        || clean.p3r_wallpaper_slug != self.last_p3r_slug
                        || clean.p3r_cast_id != self.last_p3r_cast)
                {
                    let prev_accent = active_palette().accent_primary;
                    let next_accent =
                        theme::effective_palette_for(ThemeId::P3rReload, &clean).accent_primary;
                    self.trigger_p3r_prism_wipe(prev_accent, next_accent, clean.motion_mode);
                    self.last_p3r_slug = clean.p3r_wallpaper_slug.clone();
                    self.last_p3r_cast = clean.p3r_cast_id.clone();
                }
                self.committed_custom_snapshot = None;
                self.apply_theme_live(ctx, theme, &clean);
                if !was_endfield && theme == ThemeId::EndfieldIndustrial {
                    self.endfield_transition.trigger(
                        "SEC-13 // ENDFIELD",
                        1.0,
                        clean.motion_mode,
                        self.low_power_lite_mode,
                    );
                }
                if theme == ThemeId::TideLetterR2 {
                    self.tide_r2.set_view(tide_r2::TideR2View::Home);
                }
                let _ = save_desktop_theme_key_pref(
                    &self.prefs_dir,
                    &theme_runtime_v11::ThemeKey::Builtin(theme),
                    theme,
                    None,
                );
                let _ = save_desktop_theme_overrides_in_dir(&self.prefs_dir, &clean);
                let _ = save_desktop_explicit_theme_overrides_in_dir(
                    &self.prefs_dir,
                    &self.explicit_theme_overrides,
                );
                self.queue_core_theme_sync(
                    theme.as_str().to_string(),
                    remote_ov,
                );
                let toast_name = if theme == ThemeId::P3rReload {
                    clean
                        .p3r_cast_id
                        .as_deref()
                        .and_then(theme::p3r_cast_spec)
                        .map(|s| format!("{} {} · {}", s.num, s.name_zh, s.title_zh))
                        .unwrap_or_else(|| theme.display_name().to_string())
                } else {
                    theme.display_name().to_string()
                };
                self.show_toast(format!("已应用并保存 {toast_name}"), true);
            }
            ThemeCenterAction::RevertPreview { theme, overrides } => {
                if theme == ThemeId::TideLetterR2 {
                    self.tide_r2.set_view(tide_r2::TideR2View::Workspace);
                }
                // Wave 9 P1-19：撤销预览时无条件还原进入预览前的显式覆盖快照，防止已撤销编辑污染下次主题切换
                if let Some(prev_explicit) = self.preview_explicit_overrides_snapshot.take() {
                    self.explicit_theme_overrides = prev_explicit;
                }
                let clean = overrides.sanitized();
                self.last_p3r_slug = clean.p3r_wallpaper_slug.clone();
                self.last_p3r_cast = clean.p3r_cast_id.clone();
                let persisted_key = self.theme_center.persisted_theme_key.clone();
                if let theme_runtime_v11::ThemeKey::Custom(ref custom_id) = persisted_key {
                    self.theme_runtime_v11.cancel_preview();
                    let dto_opt = self
                        .committed_custom_snapshot
                        .as_ref()
                        .filter(|d| d.active_theme_id == *custom_id)
                        .cloned()
                        .or_else(|| self.remote_theme_snapshots.get(custom_id).cloned());
                    if let Some(dto) = dto_opt {
                        if !self.apply_remote_theme_snapshot_dto(ctx, &dto, None, false) {
                            self.show_toast(
                                format!("社区主题「{custom_id}」无法还原，已保留当前状态"),
                                false,
                            );
                            return;
                        }
                        self.set_desktop_shell_mode_preview(
                            self.theme_center.draft_shell_mode,
                        );
                        self.show_toast(
                            format!("已取消试穿并还原至社区主题「{custom_id}」"),
                            true,
                        );
                        return;
                    }
                    self.show_toast(
                        format!("社区主题「{custom_id}」快照缺失，无法安全还原"),
                        false,
                    );
                    return;
                }
                self.apply_theme_live(ctx, theme, &clean);
                self.set_desktop_shell_mode_preview(self.theme_center.draft_shell_mode);
                self.live2d_state.sync_theme(theme);
                self.live2d_bank.sync_theme(ctx, theme);
                self.sync_stage_actor(theme);
                self.show_toast(format!("已取消试穿并还原至 {}", theme.display_name()), true);
            }
            ThemeCenterAction::OpenStage => {
                self.switch_to_tab(WorkspaceTab::Stage);
            }
            ThemeCenterAction::RefreshRemoteThemes => {
                self.api.fetch_themes();
            }
            ThemeCenterAction::ActivateRemoteTheme(theme_id) => {
                if theme_id.eq_ignore_ascii_case("tide-r2") {
                    self.exit_lite_mode_for_explicit_theme();
                    let dto = tide_r2_local_snapshot();
                    if self.apply_remote_theme_snapshot_dto(ctx, &dto, None, true) {
                        self.tide_r2.set_view(tide_r2::TideR2View::Home);
                        self.show_toast("已应用本地 Tide R2 · 潮汐来信主题".to_string(), true);
                    } else {
                        self.show_toast("Tide R2 主题初始化失败，已保留原主题".to_string(), false);
                    }
                    return;
                }
                if !self.try_apply_p3r_cast_theme_by_id(ctx, &theme_id) {
                    let remote_entry = self
                        .theme_center
                        .remote_themes
                        .iter()
                        .find(|t| t.id == theme_id)
                        .cloned();
                    // Wave 9 P1-16 & P1-19：若目录条目明确标注未通过安全审核（auditOk == false），
                    // 直接拒绝激活并告警，且完整保留 preview_explicit_overrides_snapshot 供后续 RevertPreview 恢复
                    if remote_entry
                        .as_ref()
                        .is_some_and(|e| catalog_entry_audit_rejected(&e.raw_manifest))
                    {
                        self.show_toast(
                            format!("社区主题「{theme_id}」未通过安全审核，已阻止激活"),
                            false,
                        );
                        return;
                    }

                    // 仅接受来自 Core 经审核的权威 snapshot DTO；绝不在缺少 snapshot 时自拼假 DTO 并本地落盘！
                    let authoritative_dto = self
                        .remote_theme_snapshots
                        .get(&theme_id)
                        .cloned()
                        .or_else(|| {
                            remote_entry.as_ref().and_then(|entry| {
                                extract_snapshot_dto_from_catalog_entry(
                                    &theme_id,
                                    &entry.raw_manifest,
                                )
                            })
                        });

                    let remote_ov = self
                        .explicit_theme_overrides
                        .to_remote_dto(active_theme_overrides().sync_avatar_on_theme_change);

                    if let Some(dto) = authoritative_dto {
                        let committed = self.apply_remote_theme_snapshot_dto(ctx, &dto, None, true);
                        finalize_preview_snapshot_after_remote_activate(
                            &mut self.preview_explicit_overrides_snapshot,
                            committed,
                        );
                        if committed {
                            self.queue_core_theme_sync(
                                theme_id.clone(),
                                remote_ov,
                            );
                            self.show_toast(format!("已应用社区主题「{theme_id}」"), true);
                        } else {
                            self.show_toast(
                                format!("社区主题「{theme_id}」快照校验失败，未应用"),
                                false,
                            );
                        }
                    } else {
                        // 目录条目暂未携带权威 snapshot：向 Core 请求激活并同步拉取权威 snapshot，
                        // 尚未本地提交前保留 preview_explicit_overrides_snapshot，绝不自拼假快照落盘
                        self.queue_core_theme_sync(
                            theme_id.clone(),
                            remote_ov,
                        );
                        self.api.fetch_themes();
                        self.show_toast(
                            format!("正在向 Core 校验并拉取主题「{theme_id}」权威快照"),
                            true,
                        );
                    }
                }
            }
            ThemeCenterAction::DeleteRemoteTheme(theme_id) => {
                self.api.delete_theme(theme_id);
            }
            ThemeCenterAction::PackageTheme(payload) => {
                self.api.package_theme(payload);
            }
            ThemeCenterAction::ImportThemePayload(payload) => {
                let manifest = payload
                    .get("manifest")
                    .cloned()
                    .unwrap_or_else(|| payload.clone());
                let has_ui_profile = manifest.get("uiPreset").is_some()
                    || manifest.get("ui_preset").is_some()
                    || manifest.get("shellProfile").is_some()
                    || manifest.get("shell_profile").is_some();
                if has_ui_profile {
                    let theme_id = manifest
                        .get("id")
                        .or_else(|| manifest.get("activeThemeId"))
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or_else(|| self.theme_center.draft_theme_key.as_str());
                    let snapshot = theme_runtime_v11::ThemeSnapshot {
                        revision: 0,
                        digest: "ui-preset-import-validation".to_string(),
                        active_theme_id: theme_id.to_string(),
                        manifest: manifest.clone(),
                        overrides: None,
                    };
                    let resolved = match theme_runtime_v11::resolve_theme_snapshot(&snapshot) {
                        Ok(resolved) => resolved,
                        Err(error) => {
                            self.show_toast(format!("UI 预设校验失败，未导入：{error:?}"), false);
                            return;
                        }
                    };
                    let profile = resolved.shell_profile.as_deref();
                    let preset_id = resolved.ui_preset.as_ref().map(|preset| preset.id.as_str())
                        .or(profile);
                    if let Some(profile) = profile {
                        let mode = match profile {
                            "classic" => DesktopShellMode::Classic,
                            "tide-arc" | "astral-island" => DesktopShellMode::TideArc,
                            _ => {
                                self.show_toast("UI 预设 shellProfile 不受支持，未导入", false);
                                return;
                            }
                        };
                        self.set_desktop_shell_mode(mode);
                        if let (Some(preset), Some(ui_preset)) = (preset_id, resolved.ui_preset.as_ref()) {
                            self.theme_center.commit_ui_preset_with_layout(
                                preset,
                                mode,
                                ui_preset.layout.clone(),
                            );
                            let _ = save_desktop_ui_preset_pref(&self.prefs_dir, preset);
                            let _ = save_desktop_ui_preset_layout_pref(
                                &self.prefs_dir,
                                &self.theme_center.persisted_ui_preset_layout,
                            );
                        } else if let Some(preset) = preset_id {
                            self.theme_center.commit_ui_preset(preset);
                            let _ = save_desktop_ui_preset_pref(&self.prefs_dir, preset);
                            let _ = save_desktop_ui_preset_layout_pref(
                                &self.prefs_dir,
                                &self.theme_center.persisted_ui_preset_layout,
                            );
                        }
                        self.tide_r2.set_view(if self.tab == WorkspaceTab::Settings
                            && self.settings.sub_tab == SettingsSubTab::ThemeCenter
                        {
                            tide_r2::TideR2View::Workspace
                        } else if mode == DesktopShellMode::TideArc {
                            tide_r2::TideR2View::Home
                        } else {
                            tide_r2::TideR2View::Workspace
                        });
                        ctx.request_repaint();
                    }
                }
                self.api.import_theme(payload);
            }
            ThemeCenterAction::PrepareThemePr(payload) => {
                self.api.prepare_theme_pr(payload);
            }
            ThemeCenterAction::ValidateMicroRig(file_path) => {
                self.api.validate_microrig(file_path);
            }
            ThemeCenterAction::OpenExternalUrl(url) => {
                self.open_trusted_external_url(&url);
            }
            ThemeCenterAction::FetchThemeStore { force_refresh } => {
                self.theme_center.store_busy = true;
                self.theme_center.store_error = None;
                self.api.fetch_theme_store(force_refresh);
            }
            ThemeCenterAction::InstallStoreTheme { id, raw_manifest } => {
                self.theme_center.store_installing_id = Some(id.clone());
                self.api.install_store_theme(id, raw_manifest);
            }
            ThemeCenterAction::UninstallStoreTheme(id) => {
                self.theme_center.store_installing_id = Some(id.clone());
                self.api.uninstall_store_theme(id);
            }
            ThemeCenterAction::DownloadExternalAsset { theme_id, url } => {
                self.theme_center.external_asset_busy_id = Some(theme_id.clone());
                self.api.download_theme_external_asset(theme_id, url);
                self.show_toast(
                    "正在按需下载外置 4K 扩展资源包（已启用白名单与 SHA-256 校验）…",
                    true,
                );
            }
            ThemeCenterAction::SubmitThemePrViaGh {
                manifest,
                title,
                notes,
            } => {
                let theme_id = manifest
                    .get("id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                self.theme_center.gh_pr_busy = true;
                self.theme_center.last_gh_pr_msg =
                    Some("正在校验并调用 GitHub CLI 提交主题 PR…".to_string());
                self.api.submit_github_theme_pr(serde_json::json!({
                    "themeId": theme_id,
                    "manifest": manifest,
                    "title": title,
                    "description": notes,
                }));
            }
            ThemeCenterAction::ToggleWallpaperMount(enable) => {
                self.toggle_wallpaper_mount(enable);
            }
            ThemeCenterAction::ToggleLowPowerLiteMode(enable) => {
                self.set_low_power_lite_mode(ctx, enable, true);
            }
        }
    }

    fn open_trusted_external_url(&mut self, url: &str) {
        let clean = url.trim();
        if clean.is_empty() || clean.contains(['\r', '\n', '\0']) {
            self.show_toast("已拦截不安全的链接", false);
            return;
        }
        let is_local_http = clean.starts_with("http://") && validate_target_url(clean).is_ok();
        let safe_url_owned = if is_local_http {
            match validate_target_url(clean) {
                Ok(u) => u,
                Err(e) => {
                    self.show_toast(format!("已拦截非法本机链接: {e}"), false);
                    return;
                }
            }
        } else {
            if !clean.starts_with("https://") {
                self.show_toast(
                    "已拦截不安全的链接（仅允许合法 https:// 或本机回环 http://）",
                    false,
                );
                return;
            }
            let Ok(parsed) = url::Url::parse(clean) else {
                self.show_toast("外部链接格式无效", false);
                return;
            };
            if parsed.scheme() != "https" {
                self.show_toast("已拦截非 HTTPS 外部链接", false);
                return;
            }
            parsed.into()
        };
        let safe_url = safe_url_owned.as_str();
        let ok_msg = if is_local_http {
            "已在浏览器打开插件面板"
        } else {
            "已在浏览器打开外部页面"
        };
        #[cfg(target_os = "windows")]
        {
            // 直调 Win32 ShellExecuteW，彻底绕开 cmd.exe，杜绝命令注入与 `&` 参数截断
            let verb: Vec<u16> = "open\0".encode_utf16().collect();
            let target: Vec<u16> = safe_url.encode_utf16().chain(std::iter::once(0)).collect();
            let ret = unsafe {
                windows_sys::Win32::UI::Shell::ShellExecuteW(
                    std::ptr::null_mut(),
                    verb.as_ptr(),
                    target.as_ptr(),
                    std::ptr::null(),
                    std::ptr::null(),
                    windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
                )
            } as isize;
            if ret > 32 {
                self.show_toast(ok_msg.to_string(), true);
            } else {
                self.show_toast(format!("调用系统浏览器失败 (ShellExecuteW={ret})"), false);
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            match launch_browser_url(safe_url) {
                Ok(()) => self.show_toast(ok_msg.to_string(), true),
                Err(e) => self.show_toast(format!("打开页面失败: {e}"), false),
            }
        }
    }

    fn toggle_wallpaper_mount(&mut self, enable: bool) {
        if enable {
            if self.wallpaper_mount.is_some() {
                self.theme_center.wallpaper_mounted = true;
                return;
            }
            let hwnd = find_own_main_hwnd();
            match wallpaper::mount_hwnd_as_wallpaper(hwnd) {
                Ok(st) => {
                    let msg = format!(
                        "已挂载至桌面动态壁纸层 ({}x{}, {})",
                        st.mounted_size.0,
                        st.mounted_size.1,
                        if st.is_raised_desktop {
                            "Win11 24H2 RaisedDesktop"
                        } else {
                            "Win10/11 WorkerW"
                        }
                    );
                    self.wallpaper_mount = Some(st);
                    self.theme_center.wallpaper_mounted = true;
                    self.theme_center.wallpaper_status_msg = Some(msg.clone());
                    self.show_toast(msg, true);
                }
                Err(e) => {
                    self.theme_center.wallpaper_mounted = false;
                    self.theme_center.wallpaper_status_msg = Some(format!("挂载失败: {e}"));
                    self.show_toast(format!("动态壁纸挂载失败: {e}"), false);
                }
            }
        } else if let Some(mut st) = self.wallpaper_mount.take() {
            let res = wallpaper::unmount_hwnd_from_wallpaper(st.hwnd, &st);
            st.mark_cleaned_up();
            match res {
                Ok(()) => {
                    self.theme_center.wallpaper_mounted = false;
                    self.theme_center.wallpaper_status_msg =
                        Some("已无损恢复为普通桌面窗口".to_string());
                    self.show_toast("已从桌面壁纸层无损恢复为普通窗口", true);
                }
                Err(e) => {
                    self.theme_center.wallpaper_mounted = false;
                    self.theme_center.wallpaper_status_msg = Some(format!("恢复异常: {e}"));
                    self.show_toast(format!("恢复普通窗口异常: {e}"), false);
                }
            }
        } else {
            self.theme_center.wallpaper_mounted = false;
        }
    }

    fn handle_github_feedback_action(&mut self, action: GithubFeedbackAction) {
        match action {
            GithubFeedbackAction::RefreshStatus => {
                self.github_feedback.busy = true;
                // 用户主动刷新：绕过服务端 60 秒缓存（例如刚在浏览器里完成 gh 登录）
                self.api.fetch_github_status(true);
            }
            GithubFeedbackAction::LaunchAuthLogin => {
                self.github_feedback.busy = true;
                self.api.trigger_github_auth_login();
                self.show_toast("正在唤起 GitHub 浏览器 OAuth 登录…", true);
            }
            GithubFeedbackAction::CollectDiagnostics => {
                self.github_feedback.busy = true;
                self.api.collect_github_diagnostics();
            }
            GithubFeedbackAction::PreviewIssue {
                title,
                body,
                category,
                include_diagnostics,
            } => {
                self.github_feedback.previewing = true;
                self.api.create_github_issue(serde_json::json!({
                    "title": title,
                    "body": body,
                    "category": category.api_key(),
                    "includeDiagnostics": include_diagnostics,
                    "dryRun": true,
                }));
            }
            GithubFeedbackAction::SubmitIssue {
                title,
                body,
                category,
                include_diagnostics,
                content_hash,
            } => {
                self.github_feedback.submitting = true;
                let mut payload = serde_json::json!({
                    "title": title,
                    "body": body,
                    "category": category.api_key(),
                    "includeDiagnostics": include_diagnostics,
                });
                if let Some(hash) = content_hash {
                    payload["contentHash"] = serde_json::Value::String(hash);
                }
                self.api.create_github_issue(payload);
            }
            GithubFeedbackAction::CopyDiagnostics => {
                self.show_toast("已复制脱敏后的系统诊断快照到剪贴板", true);
            }
            GithubFeedbackAction::OpenUrl(url) => {
                self.open_trusted_external_url(&url);
            }
        }
    }

    fn handle_always_on_intent_action(&mut self, action: AlwaysOnIntentAction) {
        match action {
            AlwaysOnIntentAction::Refresh => {
                self.panels.always_on_intent.busy = true;
                self.api.fetch_always_on_status();
                self.api.fetch_always_on_emotion();
            }
            AlwaysOnIntentAction::InitProfile { preset } => {
                self.panels.always_on_intent.busy = true;
                self.api.post_always_on_action(
                    "init",
                    "init_profile".to_string(),
                    serde_json::json!({
                        "preset": preset,
                        "dndCategories": ["game"],
                        "enableSensor": true
                    }),
                );
            }
            AlwaysOnIntentAction::ToggleSensor(enabled) => {
                self.panels.always_on_intent.busy = true;
                self.api.post_always_on_action(
                    "sensor",
                    "toggle_sensor".to_string(),
                    serde_json::json!({ "enabled": enabled }),
                );
            }
            AlwaysOnIntentAction::ToggleEmotion(enabled) => {
                self.panels.always_on_intent.busy = true;
                self.api.post_always_on_action(
                    "emotion/toggle",
                    "toggle_emotion".to_string(),
                    serde_json::json!({ "enabled": enabled }),
                );
            }
            AlwaysOnIntentAction::SetEmotionPreset(preset) => {
                self.panels.always_on_intent.busy = true;
                self.api.post_always_on_action(
                    "emotion/profile",
                    "set_emotion_preset".to_string(),
                    serde_json::json!({ "applyPreset": preset }),
                );
            }
            AlwaysOnIntentAction::RunCalibrate => {
                self.panels.always_on_intent.busy = true;
                self.panels.always_on_intent.calibration_busy = true;
                self.api.post_always_on_action(
                    "emotion/calibrate",
                    "calibrate".to_string(),
                    serde_json::json!({}),
                );
            }
            AlwaysOnIntentAction::TriggerDesktopSample | AlwaysOnIntentAction::ProbeDesktopNow => {
                self.panels.always_on_intent.busy = true;
                self.api.post_always_on_action(
                    "desktop-sample",
                    "desktop_sample".to_string(),
                    serde_json::json!({ "probeNow": true }),
                );
            }
            AlwaysOnIntentAction::ToggleRule { id, enabled } => {
                self.panels.always_on_intent.busy = true;
                self.api.post_always_on_action(
                    "rule/toggle",
                    "toggle_rule".to_string(),
                    serde_json::json!({ "id": id, "enabled": enabled }),
                );
            }
            AlwaysOnIntentAction::DeleteRule(id) => {
                self.panels.always_on_intent.busy = true;
                self.api.post_always_on_action(
                    "rule/delete",
                    "delete_rule".to_string(),
                    serde_json::json!({ "id": id }),
                );
            }
            AlwaysOnIntentAction::ToggleRuleLock { rule_id, locked } => {
                self.panels.always_on_intent.busy = true;
                self.api.post_always_on_action(
                    "emotion/rule-pool/toggle-lock",
                    "toggle_rule_lock".to_string(),
                    serde_json::json!({ "ruleId": rule_id, "locked": locked }),
                );
            }
            AlwaysOnIntentAction::ResetRulePool(rule_id) => {
                self.panels.always_on_intent.busy = true;
                self.api.post_always_on_action(
                    "emotion/rule-pool/reset",
                    "reset_rule_pool".to_string(),
                    serde_json::json!({ "ruleId": rule_id }),
                );
            }
        }
    }

    fn apply_and_persist_theme(&mut self, ctx: &egui::Context, target: ThemeId) {
        self.exit_lite_mode_for_explicit_theme();
        if target != ThemeId::TideLetterR2 && active_theme() == ThemeId::TideLetterR2 {
            self.pre_tide_restore = None;
            let _ = save_tide_arc_restore_pref(&self.prefs_dir, None);
        }
        self.prepare_shell_for_theme(target);
        let overrides = active_theme_overrides();
        let sync_avatar = overrides.sync_avatar_on_theme_change;
        if sync_avatar {
            self.avatar_custom_active = false;
        }
        self.begin_theme_crossfade(ctx, target, &overrides);
        self.tide_r2.set_view(if target == ThemeId::TideLetterR2 {
            tide_r2::TideR2View::Home
        } else {
            tide_r2::TideR2View::Workspace
        });
        if sync_avatar {
            self.live2d_state.sync_theme(target);
            self.live2d_bank.sync_theme(ctx, target);
            self.sync_stage_actor(target);
        }
        self.theme_center
            .sync_external_committed(target, overrides.clone());
        let _ = save_desktop_theme_key_pref(
            &self.prefs_dir,
            &theme_runtime_v11::ThemeKey::Builtin(target),
            target,
            None,
        );
        let _ = save_desktop_theme_overrides_in_dir(&self.prefs_dir, &overrides);
        let _ = save_desktop_explicit_theme_overrides_in_dir(
            &self.prefs_dir,
            &self.explicit_theme_overrides,
        );
        let _ = save_desktop_shell_mode_pref(&self.prefs_dir, self.shell_mode);
        let remote_ov = self
            .explicit_theme_overrides
            .to_remote_dto(sync_avatar);
        self.queue_core_theme_sync(target.as_str().to_string(), remote_ov);
        self.show_toast(format!("已切换至 {}", target.display_name()), true);
        if overrides.motion_mode != theme::MotionMode::Off {
            ctx.request_repaint();
        }
    }

    fn toggle_companion_mode(&mut self, ctx: &egui::Context) {
        if !self.companion_mode {
            let cur_size = ctx.screen_rect().size();
            if cur_size.x >= 900.0 && cur_size.y >= 600.0 {
                self.saved_normal_size = cur_size;
            }
            self.companion_mode = true;
            let _ = self.palette_state.cancel_and_restore_theme();
            ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(vec2(320.0, 440.0)));
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(vec2(380.0, 540.0)));
            ctx.send_viewport_cmd(ViewportCommand::WindowLevel(WindowLevel::AlwaysOnTop));
            self.show_toast("已进入迷你置顶伴随态", true);
        } else {
            self.companion_mode = false;
            ctx.send_viewport_cmd(ViewportCommand::WindowLevel(WindowLevel::Normal));
            ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(vec2(960.0, 620.0)));
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(self.saved_normal_size));
            self.show_toast("已展开完整工作台主窗", true);
        }
        ctx.request_repaint();
    }

    fn open_lingxi_launcher(&mut self) {
        self.palette_state.open_launcher();
    }

    /// 打开 AgentSoul 本体 5 步丝滑新手引导向导并刷新宿主/模型/索引实时状态。
    fn open_setup_wizard(&mut self) {
        if !self.setup_wizard.open {
            soul_gfx::bump_modal_rack_focus_epoch();
        }
        self.settings.wizard_open = false;
        self.setup_wizard
            .open_at(SetupWizardStep::Theme, active_theme());
        self.api.fetch_setup_status();
        self.api.fetch_harnesses();
        self.api.fetch_index_status();
        self.api.fetch_reranker_status(false);
        self.api.fetch_echo_embedder_status();
        self.api.fetch_autonomy();
    }

    /// 零打扰首次自动弹出判定：仅当本地偏好未完成、Core 已在线、且尚未配置可用模型 Key 时自动温和弹出。
    fn maybe_auto_open_setup_wizard(&mut self) {
        let Some(st) = self.latest_setup_status.as_ref() else {
            return;
        };
        if should_auto_open_setup_wizard(
            self.setup_wizard_completed_pref,
            self.online,
            st,
            self.setup_wizard_auto_prompted,
        ) {
            self.setup_wizard_auto_prompted = true;
            self.open_setup_wizard();
        }
    }

    /// 处理 AgentSoul 本体 5 步新手向导回传的高层动作。
    fn handle_setup_wizard_action(&mut self, ctx: &egui::Context, action: SetupWizardAction) {
        match action {
            SetupWizardAction::ApplyTheme(target) => {
                self.apply_and_persist_theme(ctx, target);
            }
            SetupWizardAction::ToggleLowPowerLiteMode(enable) => {
                self.set_low_power_lite_mode(ctx, enable, true);
            }
            SetupWizardAction::SaveAndProbeModel {
                provider,
                protocol,
                base_url,
                model,
                api_key,
                keyless,
            } => {
                let patch = build_wizard_config_patch(
                    &provider, &protocol, &base_url, &model, &api_key, keyless,
                );
                let setup_payload = build_wizard_setup_save_payload(
                    &provider, &protocol, &base_url, &model, &api_key, keyless,
                );
                if patch.as_object().is_some_and(|m| !m.is_empty()) {
                    self.api.save_config(patch);
                }
                self.api.save_setup(setup_payload);
                self.api.probe_models(base_url, api_key, protocol, provider);
            }
            SetupWizardAction::SelectProbedModel {
                provider,
                protocol,
                base_url,
                model,
                keyless,
            } => {
                let patch =
                    build_wizard_config_patch(&provider, &protocol, &base_url, &model, "", keyless);
                if patch.as_object().is_some_and(|m| !m.is_empty()) {
                    self.api.save_config(patch);
                }
                let setup_payload = build_wizard_setup_save_payload(
                    &provider, &protocol, &base_url, &model, "", keyless,
                );
                self.api.save_setup(setup_payload);
                self.show_toast(format!("已切换默认模型为 {model}"), true);
            }
            SetupWizardAction::RefreshHostsAndIndex => {
                self.api.fetch_harnesses();
                self.api.fetch_index_status();
                self.api.fetch_setup_status();
                self.api.fetch_reranker_status(false);
                self.api.fetch_echo_embedder_status();
            }
            SetupWizardAction::TriggerIndexSync => {
                self.api.trigger_index_sync();
                self.show_toast("已触发 ECHO 记忆索引建立与同步", true);
            }
            SetupWizardAction::RefreshRerankerStatus { force_refresh } => {
                self.api.fetch_reranker_status(force_refresh);
            }
            SetupWizardAction::InstallReranker { tier, use_mirror } => {
                self.api.install_reranker(tier, use_mirror);
            }
            SetupWizardAction::CancelRerankerDownload => {
                self.api.cancel_reranker();
            }
            SetupWizardAction::UninstallReranker { tier } => {
                self.api.uninstall_reranker(tier);
            }
            SetupWizardAction::InstallFlagshipEmbedder { use_mirror } => {
                self.api
                    .echo_embedder_install("qwen3-0.6b".to_string(), use_mirror);
            }
            SetupWizardAction::ConfigureElasticEmbedder { subtier, dimension } => {
                self.api
                    .echo_embedder_configure_elastic(subtier, dimension);
            }
            SetupWizardAction::ToggleAutonomy(enabled) => {
                self.api
                    .save_config(serde_json::json!({ "autonomy.enabled": enabled }));
                self.show_toast(
                    if enabled {
                        "已开启自主思考 (Autonomy)"
                    } else {
                        "已关闭自主思考（保持安静不打扰）"
                    },
                    true,
                );
            }
            SetupWizardAction::JumpToAurabotWizard => {
                self.setup_wizard.close();
                self.events.sub_tab = EventsSubTab::AurabotPanel;
                self.events.ensure_loaded(&self.api);
                self.events.aurabot_studio.open_wizard(0);
                self.switch_to_tab(WorkspaceTab::Events);
                self.show_toast("已为你直达 AuraBot 4 步 QQ 机器人新手向导", true);
            }
            SetupWizardAction::FinishOnly => {
                self.setup_wizard.close();
                self.setup_wizard_completed_pref = Some(true);
                let _ = save_setup_wizard_completed(&self.prefs_dir, true);
                self.api.complete_setup(None);
                self.switch_to_tab(WorkspaceTab::Chat);
                self.show_toast("新手引导已完成，欢迎开始使用 AgentSoul", true);
            }
            SetupWizardAction::FinishAndSendPrompt(prompt) => {
                let model_ready = self.setup_wizard.is_model_ready();
                self.setup_wizard.close();
                self.setup_wizard_completed_pref = Some(true);
                let _ = save_setup_wizard_completed(&self.prefs_dir, true);
                self.api.complete_setup(None);
                self.switch_to_tab(WorkspaceTab::Chat);
                if model_ready && self.online {
                    self.chat.quick_send_companion(&self.api, prompt);
                    self.live2d_state.set_action(Live2DAction::Think);
                    self.show_toast("已为你发起第一句体验对话", true);
                } else {
                    self.show_toast("已进入对话页；完成大模型配置后即可立刻发起对话", true);
                }
            }
            SetupWizardAction::DismissLater {
                remember_dont_auto_open,
            } => {
                self.setup_wizard.close();
                if remember_dont_auto_open {
                    self.setup_wizard_completed_pref = Some(true);
                    let _ = save_setup_wizard_completed(&self.prefs_dir, true);
                    self.show_toast("已记住不再自动弹出，随时可从底栏「新手向导」重新打开", true);
                }
            }
        }
        ctx.request_repaint();
    }

    fn toggle_floating_companion(&mut self, ctx: &egui::Context) {
        self.floating_companion_open = !self.floating_companion_open;
        if self.floating_companion_open {
            if let Ok(mut fsc) = self.floating_stage_ctrl.lock() {
                sync_stage_controller_for_theme(&mut fsc, &self.v22_assets, active_theme());
            }
            if let Ok(mut st) = self.floating_bridge.lock() {
                st.passthrough = false;
                st.pending_passthrough_sync = true;
                st.show_all_motions = false;
                st.hud_alpha = 0.85;
            }
            if self.soulrig.is_render_active() {
                let _ = self.soulrig.play_motion("wave_hello");
            }
            self.live2d_state
                .speak("透明悬浮桌宠已就位，拖我就能移动位置哦！", 4.0);
            self.show_toast("已唤出透明置顶悬浮桌宠 (Ctrl+Shift+C)", true);
        } else {
            self.floating_gl.schedule_release();
            if let Ok(mut fsc) = self.floating_stage_ctrl.lock() {
                fsc.clear_actor();
            }
            if let Ok(mut st) = self.floating_bridge.lock() {
                st.passthrough = false;
                st.pending_passthrough_sync = false;
                st.cmds.clear();
            }
            self.show_toast("已收起透明悬浮桌宠", true);
        }
        ctx.request_repaint();
    }

    fn is_floating_passthrough(&self) -> bool {
        self.floating_companion_open
            && self
                .floating_bridge
                .lock()
                .ok()
                .is_some_and(|st| st.passthrough)
    }

    /// Wave 10 P1 #17：单一原子桌宠恢复命令（解除穿透 + `interactive_override = true` + 解除老板键 +
    /// `Visible(true)` + `MousePassthrough(false)` + 召回至主监视器工作区安全可见范围），彻底杜绝离屏死锁！
    fn recover_floating_pet_window(&mut self, ctx: &egui::Context) {
        let now_ms = self.pet_now_ms();
        if self.pet_power.is_boss_key_hidden() {
            let _ = self.pet_power.toggle_boss_key(now_ms);
        }
        self.pet_hit_mask.restore_interactive();
        self.pet_power
            .wake(now_ms, pet_hit_mask::WakeReason::UserInput);
        if !self.floating_companion_open {
            self.floating_companion_open = true;
            if let Ok(mut fsc) = self.floating_stage_ctrl.lock() {
                sync_stage_controller_for_theme(&mut fsc, &self.v22_assets, active_theme());
            }
        }
        if let Ok(mut st) = self.floating_bridge.lock() {
            st.passthrough = false;
            st.interactive_override = true;
            st.boss_key_hidden = false;
            st.pending_passthrough_sync = true;
            st.pending_recover_position = true;
            st.hud_alpha = 1.0;
        }
        let vp_id = ViewportId::from_hash_of("agentsoul_floating_companion");
        let work_area = query_primary_work_area_logical(ctx.pixels_per_point());
        let safe_pos = compute_safe_pet_recovery_pos(work_area, vec2(320.0, 440.0), 28.0);
        ctx.send_viewport_cmd_to(vp_id, ViewportCommand::Visible(true));
        ctx.send_viewport_cmd_to(vp_id, ViewportCommand::MousePassthrough(false));
        ctx.send_viewport_cmd_to(vp_id, ViewportCommand::OuterPosition(safe_pos));
        ctx.request_repaint_of(vp_id);
        self.show_toast("已恢复悬浮桌宠交互并召回至主屏幕安全工作区", true);
        ctx.request_repaint();
    }

    fn unlock_floating_passthrough(&mut self, ctx: &egui::Context) {
        self.recover_floating_pet_window(ctx);
    }

    fn pet_now_ms(&self) -> u64 {
        self.pet_started_at.elapsed().as_millis() as u64
    }

    /// Wave 10 P1 #16 & P2 #7：先查 `matches_fingerprint(...)` 零临时分配；
    /// 仅在主题/模型/DPI 变更时重建掩码，并优先采样当前真实角色帧或立绘纹理的 Alpha 通道。
    fn rebuild_pet_hit_mask_if_needed(&mut self, dpi_scale: f32) {
        let rev = (active_theme().slot_index() as u64)
            .wrapping_add(1)
            .wrapping_mul(100)
            .wrapping_add(if self.soulrig.is_render_active() {
                1
            } else {
                0
            });
        let w = 160_u32;
        let h = 220_u32;
        let ds = 2_u32;
        let safe_dpi = if dpi_scale.is_finite() && dpi_scale > 0.1 {
            dpi_scale
        } else {
            1.0
        };
        if self
            .pet_hit_mask
            .matches_fingerprint(rev, w, h, safe_dpi, ds)
        {
            return;
        }

        // 优先级 1：从活跃 SoulRig 角色真实帧采样 RGBA（零 GPU 读回）
        let real_rgba = self
            .soulrig
            .sample_active_alpha_rgba(w, h)
            // 优先级 2：从当前主题立绘本地图片解码真实 Alpha 通道
            .or_else(|| {
                let path = self.live2d_bank.manifest.open.as_ref()?;
                let img = image::open(path).ok()?;
                let resized = img
                    .resize_exact(w, h, image::imageops::FilterType::Triangle)
                    .to_rgba8();
                Some((resized.into_raw(), w, h))
            });

        let (rgba, src_w, src_h) = real_rgba.unwrap_or_else(|| {
            // 优先级 3：无任何立绘文件时的轻量人物轮廓兜底
            let mut buf = vec![0u8; (w * h * 4) as usize];
            let cx = w as f32 * 0.5;
            let head_cy = h as f32 * 0.25;
            let head_rx = w as f32 * 0.24;
            let head_ry = h as f32 * 0.16;
            let body_cy = h as f32 * 0.62;
            let body_rx = w as f32 * 0.31;
            let body_ry = h as f32 * 0.30;
            for y in 0..h {
                let fy = y as f32;
                for x in 0..w {
                    let fx = x as f32;
                    let dh = ((fx - cx) / head_rx).powi(2) + ((fy - head_cy) / head_ry).powi(2);
                    let db = ((fx - cx) / body_rx).powi(2) + ((fy - body_cy) / body_ry).powi(2);
                    if dh <= 1.0 || db <= 1.0 {
                        let idx = ((y * w + x) * 4 + 3) as usize;
                        buf[idx] = 255;
                    }
                }
            }
            (buf, w, h)
        });

        if self
            .pet_hit_mask
            .try_rebuild_if_needed(rev, &rgba, src_w, src_h, safe_dpi, ds)
            .unwrap_or(false)
        {
            let mask_kb = ((self.pet_hit_mask.memory_bytes() as u64) + 1023) / 1024;
            let tex_kb = if self.low_power_lite_mode { 0 } else { 42_000 };
            let fbo_kb = if self.low_power_lite_mode { 0 } else { 18_000 };
            let dual_kb = if self.floating_companion_open {
                24_000
            } else {
                0
            };
            self.pet_vram
                .update_allocations(tex_kb, fbo_kb, mask_kb, dual_kb);
            let report = self.pet_vram.enforce_budget();
            self.pet_vram_last_note = report.degradation_reasons.last().cloned();
        }
    }

    /// Wave 10 P1 #18：将 Native 桌宠设置同步写入 Core `PUT /api/live2d/config`（带 `expectedRevision`）。
    fn push_live2d_config_to_core(&self) {
        let acc = self.pet_vram.accounting();
        let budget_mb = ((acc.budget_kb / 1024) as u32).clamp(64, 1024);
        let patch = build_live2d_config_patch(
            self.pet_pixel_passthrough_enabled,
            self.pet_fullscreen_policy,
            self.pet_power.tier(),
            self.pet_idle_sleep_sec,
            budget_mb,
            self.settings.pet_snapshot.vram_quality,
            self.pet_power.is_boss_key_hidden(),
            (self.pet_config_revision > 0).then_some(self.pet_config_revision),
        );
        self.api.save_live2d_config(patch);
    }

    /// Wave 10 P1 #18：消费来自 Core `/api/live2d/config` 的统一配置并同步到本地运行时。
    fn apply_remote_live2d_config(&mut self, cfg: &models::Live2dPetConfigDto) {
        let applied = apply_remote_live2d_config_to_engines(
            cfg,
            &mut self.pet_config_revision,
            &mut self.pet_pixel_passthrough_enabled,
            &mut self.pet_fullscreen_policy,
            &mut self.pet_idle_sleep_sec,
            &mut self.pet_power,
            &mut self.pet_vram,
            &mut self.pet_vram_last_note,
        );
        if applied {
            if let Ok(mut st) = self.floating_bridge.lock() {
                st.pixel_passthrough_enabled = self.pet_pixel_passthrough_enabled;
            }
        }
    }

    fn sync_pet_settings_snapshot(&mut self) {
        let now_ms = self.pet_now_ms();
        self.pet_bubbles.prune_expired(now_ms);
        // P1-2 零每帧堆分配：仅在设置页可见或悬浮桌宠开启时刷新快照，其他页面跳过堆分配
        if self.tab != WorkspaceTab::Settings && !self.floating_companion_open {
            return;
        }
        let mask_kb = ((self.pet_hit_mask.memory_bytes() as u64) + 1023) / 1024;
        let tex_kb = if self.low_power_lite_mode { 0 } else { 42_000 };
        let fbo_kb = if self.low_power_lite_mode { 0 } else { 18_000 };
        let dual_kb = if self.floating_companion_open {
            24_000
        } else {
            0
        };
        self.pet_vram
            .update_allocations(tex_kb, fbo_kb, mask_kb, dual_kb);
        let acc = self.pet_vram.accounting();
        let report = self.pet_vram.enforce_budget();
        let wake_zh = self.pet_power.last_wake_reason().map(|r| match r {
            pet_hit_mask::WakeReason::UserInput => "用户鼠标/点击交互".to_string(),
            pet_hit_mask::WakeReason::PresenceEvent => "灵犀外联事件到达".to_string(),
            pet_hit_mask::WakeReason::TtsAudioEnvelope => "TTS 语音播报包络".to_string(),
            pet_hit_mask::WakeReason::WakerAlert => "Waker 唤醒审批".to_string(),
            pet_hit_mask::WakeReason::TaskRunComplete => "任务运行完成通知".to_string(),
            pet_hit_mask::WakeReason::BossKeyRestore => "老板键恢复显示".to_string(),
        });
        self.settings.pet_snapshot = settings_panel::PetDesktopSettingsSnapshot {
            floating_open: self.floating_companion_open,
            pixel_passthrough_enabled: self.pet_pixel_passthrough_enabled,
            interactive_override: self.pet_hit_mask.is_interactive_override(),
            power_tier: self.pet_power.tier(),
            fullscreen_policy: self.pet_fullscreen_policy,
            idle_sleep_sec: self.pet_idle_sleep_sec,
            boss_key_hidden: self.pet_power.is_boss_key_hidden(),
            vram_used_kb: acc.total_kb,
            vram_budget_kb: acc.budget_kb,
            vram_quality: report.quality,
            secondary_fx_enabled: report.secondary_fx_enabled,
            vram_within_budget: report.within_budget,
            vram_degradation_note: self.pet_vram_last_note.clone(),
            bubble_queue_len: self.pet_bubbles.len(),
            bubble_queue_cap: self.pet_bubbles.capacity(),
            bubble_dropped_count: self.pet_bubbles.dropped_count(),
            hit_mask_rebuild_count: self.pet_hit_mask.rebuild_count(),
            last_wake_reason: wake_zh,
        };
    }

    fn handle_pet_settings_actions(&mut self, ctx: &egui::Context) {
        let actions = self.settings.drain_pet_actions();
        if actions.is_empty() {
            return;
        }
        let now_ms = self.pet_now_ms();
        for act in actions {
            match act {
                settings_panel::PetDesktopSettingsAction::ToggleFloating => {
                    self.toggle_floating_companion(ctx);
                }
                settings_panel::PetDesktopSettingsAction::SetPixelPassthrough(enabled) => {
                    self.pet_pixel_passthrough_enabled = enabled;
                    if let Ok(mut st) = self.floating_bridge.lock() {
                        st.pixel_passthrough_enabled = enabled;
                        if !enabled {
                            st.passthrough = false;
                            st.pending_passthrough_sync = true;
                        }
                    }
                    self.push_live2d_config_to_core();
                    self.show_toast(
                        if enabled {
                            "已启用桌宠逐像素透明穿透（透明区穿透，角色本体保持交互）"
                        } else {
                            "已关闭桌宠逐像素透明穿透"
                        },
                        true,
                    );
                }
                settings_panel::PetDesktopSettingsAction::SetInteractiveOverride(enabled) => {
                    self.pet_hit_mask.set_interactive_override(enabled);
                    if let Ok(mut st) = self.floating_bridge.lock() {
                        st.interactive_override = enabled;
                        if enabled {
                            st.passthrough = false;
                            st.pending_passthrough_sync = true;
                        }
                    }
                    if enabled {
                        ctx.send_viewport_cmd_to(
                            ViewportId::from_hash_of("agentsoul_floating_companion"),
                            ViewportCommand::MousePassthrough(false),
                        );
                    }
                    self.show_toast(
                        if enabled {
                            "已开启防误锁强制交互 (interactive_override)"
                        } else {
                            "已关闭防误锁强制交互，恢复按像素透明判定"
                        },
                        true,
                    );
                }
                settings_panel::PetDesktopSettingsAction::RestoreInteractiveNow => {
                    self.unlock_floating_passthrough(ctx);
                }
                settings_panel::PetDesktopSettingsAction::SetPowerTier(tier) => {
                    self.pet_power.set_tier(tier);
                    self.pet_power
                        .wake(now_ms, pet_hit_mask::WakeReason::UserInput);
                    self.push_live2d_config_to_core();
                    ctx.request_repaint_of(ViewportId::from_hash_of(
                        "agentsoul_floating_companion",
                    ));
                    self.show_toast(
                        format!("桌宠功耗档位已切至 {} fps", tier.active_fps()),
                        true,
                    );
                }
                settings_panel::PetDesktopSettingsAction::SetFullscreenPolicy(pol) => {
                    self.pet_fullscreen_policy = pol;
                    self.pet_power.set_fullscreen_policy(pol);
                    self.push_live2d_config_to_core();
                    self.show_toast("已更新全屏免打扰策略", true);
                }
                settings_panel::PetDesktopSettingsAction::SetIdleSleepSec(sec) => {
                    self.pet_idle_sleep_sec = sec;
                    self.pet_power.set_idle_sleep_ms(sec.saturating_mul(1000));
                    self.push_live2d_config_to_core();
                    self.show_toast(format!("已设置静止 {} 秒后进入 0fps 休眠", sec), true);
                }
                settings_panel::PetDesktopSettingsAction::ToggleBossKey => {
                    let hidden = self.pet_power.toggle_boss_key(now_ms);
                    if let Ok(mut st) = self.floating_bridge.lock() {
                        st.boss_key_hidden = hidden;
                    }
                    self.push_live2d_config_to_core();
                    ctx.request_repaint_of(ViewportId::from_hash_of(
                        "agentsoul_floating_companion",
                    ));
                    if hidden {
                        self.show_toast("老板键已激活：桌宠与气泡已静默隐藏", true);
                    } else {
                        self.show_toast("老板键已解除：桌宠已瞬间唤醒恢复", true);
                    }
                }
                settings_panel::PetDesktopSettingsAction::SetVramBudgetMb(mb) => {
                    self.pet_vram.set_budget_mb(mb);
                    let rep = self.pet_vram.enforce_budget();
                    self.pet_vram_last_note = rep.degradation_reasons.last().cloned();
                    self.push_live2d_config_to_core();
                    self.show_toast(
                        format!(
                            "显存预算上限已设为 {} MB (当前估算 {:.1} MB)",
                            mb,
                            rep.accounting.total_kb as f64 / 1024.0
                        ),
                        rep.within_budget,
                    );
                }
                settings_panel::PetDesktopSettingsAction::EnforceVramBudgetNow => {
                    let rep = self.pet_vram.enforce_budget();
                    self.pet_vram_last_note = rep.degradation_reasons.last().cloned();
                    self.show_toast(
                        format!(
                            "显存核算完成: {:.1} / {:.0} MB",
                            rep.accounting.total_kb as f64 / 1024.0,
                            rep.accounting.budget_kb as f64 / 1024.0
                        ),
                        rep.within_budget,
                    );
                }
                settings_panel::PetDesktopSettingsAction::PushTestBubble => {
                    self.pet_bubbles.push(
                        format!("test-{}", now_ms),
                        pet_hit_mask::BubbleSource::Presence,
                        "灵犀桌宠气泡通道就绪，随时接收唤醒与任务完成提醒。",
                        Some("pet_self_test".to_string()),
                        now_ms,
                        6_000,
                    );
                    self.pet_power
                        .wake(now_ms, pet_hit_mask::WakeReason::PresenceEvent);
                    ctx.request_repaint_of(ViewportId::from_hash_of(
                        "agentsoul_floating_companion",
                    ));
                    self.show_toast("已向有界气泡队列推送一条自测提醒", true);
                }
                settings_panel::PetDesktopSettingsAction::OpenWebLive2dPanel => {
                    let url = format!(
                        "{}/settings#sec-live2d-pet",
                        self.cfg.base_url.trim_end_matches('/')
                    );
                    match open_local_url_in_browser(&url) {
                        Ok(()) => {
                            self.show_toast(format!("已打开 Web 高级 Live2D 面板: {url}"), true)
                        }
                        Err(e) => {
                            self.show_toast(format!("打开 Web 高级 Live2D 面板失败: {e}"), false)
                        }
                    }
                }
            }
        }
        ctx.request_repaint();
    }

    /// 全局键盘快捷键：
    /// - 始终生效：`Ctrl+Shift+T` 循环切换视觉主题、`Ctrl+Shift+C` 切换无边框透明悬浮桌宠、`Ctrl+K` 指令板；
    /// - 非模态态：`F5` / `Ctrl+R` 刷新当前页面与 Core 遥测；
    /// - 非文本输入态：`Ctrl+1..9` 切换可见工作台、`Ctrl+N` 新建对话会话并直达对话台。
    fn handle_global_shortcuts(&mut self, ctx: &egui::Context) {
        if self.close_prompt_open && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
        {
            self.close_prompt_open = false;
            ctx.request_repaint();
            return;
        }
        if self.kernel_diag_open && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.kernel_diag_open = false;
            ctx.request_repaint();
            return;
        }
        let shift_ctrl = Modifiers::COMMAND | Modifiers::SHIFT;
        let cycle_theme = ctx.input_mut(|i| i.consume_key(shift_ctrl, Key::T));
        if cycle_theme {
            let next = active_theme().next();
            self.apply_and_persist_theme(ctx, next);
            return;
        }
        // v3.2.0 ✦ 一键纯赏壁纸模式：按 Esc 立即无损恢复原画面
        if self.pure_wallpaper_mode {
            let esc_pressed = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
            if handle_pure_wallpaper_escape(&mut self.pure_wallpaper_mode, esc_pressed) {
                ctx.request_repaint();
                return;
            }
        }

        let toggle_float = ctx.input_mut(|i| i.consume_key(shift_ctrl, Key::C));
        if toggle_float {
            self.toggle_floating_companion(ctx);
            return;
        }
        // Wave 10 P1 #17：全局快捷原子召回悬浮桌宠（解穿透 + 恢复可见 + 拉回主屏工作区）
        let recover_pet = ctx.input_mut(|i| i.consume_key(shift_ctrl, Key::R));
        if recover_pet {
            self.recover_floating_pet_window(ctx);
            return;
        }
        // 交互式聚光灯新手指引激活时屏蔽全局快捷键（Esc 由指引自身接管）
        if self.spotlight_tour.is_open() {
            return;
        }
        // v2.2 全局 Ctrl+K 唤起或取消 Command Palette（允许在任意输入焦点下秒开）
        let toggle_palette = ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::K));
        if toggle_palette {
            if self.palette_state.open {
                if let Some(restored) = self.palette_state.cancel_and_restore_theme() {
                    apply_theme_for(ctx, restored);
                    self.live2d_state.sync_theme(restored);
                    self.live2d_bank.sync_theme(ctx, restored);
                    self.sync_stage_actor(restored);
                }
            } else {
                self.palette_state.open_launcher();
            }
            ctx.request_repaint();
            return;
        }
        // v2.2 全局 Ctrl+\ 一键开关唯一右翼 Inspector
        let toggle_insp = ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Backslash));
        if toggle_insp && self.tab == WorkspaceTab::Chat {
            self.chat.toggle_inspector();
            ctx.request_repaint();
            return;
        }

        // v2.5 全局页面刷新：F5 / Ctrl+R（排除模态弹窗与指令板打开期间）
        if !self.palette_state.open
            && !self.settings.wizard_open
            && !self.setup_wizard.open
            && !self.close_prompt_open
            && !self.update_ui.modal_open
        {
            let f5_pressed = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F5));
            let ctrl_r_pressed = !ctx.wants_keyboard_input()
                && ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::R));
            if f5_pressed || ctrl_r_pressed {
                self.refresh_active_page(true);
                self.show_toast("已刷新当前页面 (F5 / Ctrl+R)", true);
                ctx.request_repaint();
                return;
            }
            // ION 04 全局 Alt+F 一键秒切「专注 / 陪伴」（跨全站页签即时生效并原子落盘）
            if ctx.input_mut(|i| i.consume_key(Modifiers::ALT, Key::F)) {
                let next = self.chat.active_ion_mode().toggle_together_focus();
                self.set_ion_window_mode_and_persist(ctx, next);
                let msg = match next {
                    ion::IonWindowMode::Focus => {
                        "ION 工作窗：已切入「专注」（纯色实底 · 0ms 零动画，Alt+F 恢复）"
                    }
                    ion::IonWindowMode::Together => "ION 工作窗：已切回「陪伴」",
                    ion::IonWindowMode::Home => "ION 工作窗：已切回「回家」",
                };
                self.show_toast(msg, true);
                return;
            }
        }

        if ctx.wants_keyboard_input()
            || self.palette_state.open
            || self.settings.wizard_open
            || self.setup_wizard.open
            || self.close_prompt_open
            || self.update_ui.modal_open
        {
            return;
        }

        let new_chat = ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::N));
        if new_chat {
            if self.companion_mode {
                self.toggle_companion_mode(ctx);
            }
            self.switch_to_tab(WorkspaceTab::Chat);
            self.chat.trigger_new_session(&self.api);
            self.show_toast("已创建新对话会话 (Ctrl+N)", true);
            return;
        }

        const NUM_KEYS: [Key; 9] = [
            Key::Num1,
            Key::Num2,
            Key::Num3,
            Key::Num4,
            Key::Num5,
            Key::Num6,
            Key::Num7,
            Key::Num8,
            Key::Num9,
        ];
        let mut target_idx: Option<usize> = None;
        ctx.input_mut(|i| {
            for (idx, key) in NUM_KEYS.into_iter().enumerate() {
                if i.consume_key(Modifiers::COMMAND, key) {
                    target_idx = Some(idx);
                    break;
                }
            }
        });
        if let Some(idx) = target_idx {
            let visible = self.visible_workspace_tabs();
            if let Some(&tab) = visible.get(idx) {
                if self.companion_mode {
                    self.toggle_companion_mode(ctx);
                }
                self.switch_to_tab(tab);
            }
        }
    }

    fn open_echo_ptr_and_switch(&mut self, ptr: String) {
        let trimmed = ptr.trim().to_string();
        if trimmed.is_empty() {
            return;
        }
        self.memory_view_tab = MemoryViewTab::Echo;
        self.tide_memory_hub_overview = false;
        self.panels.echo_sub_tab = EchoSubTab::Search;
        self.switch_to_tab(WorkspaceTab::Echo);
        self.panels.open_echo_evidence(&self.api, trimmed, None);
    }

    fn show_toast(&mut self, text: impl Into<String>, ok: bool) {
        self.toast = Some(Toast {
            text: text.into(),
            ok,
            until: Instant::now() + Duration::from_secs(4),
        });
    }

    fn set_focused_dim(&mut self, dim: Option<GalaxyDimension>) {
        if self.focused_dim != dim && dim.is_some() {
            soul_gfx::bump_modal_rack_focus_epoch();
        }
        self.focused_dim = dim;
        if let Some(d) = dim {
            self.last_drawer_dim = Some(d);
        }
    }

    /// 顶栏常驻 7 大正交主域（对话 / 灵境 / 记忆 / 团队 / AuraBot / 插件 / 设置），
    /// 彻底取消临时追加第 8 位隐藏 Tab 的混乱感。
    fn visible_workspace_tabs(&self) -> Vec<WorkspaceTab> {
        WorkspaceTab::ALL.to_vec()
    }

    fn fetch_stage_subtab(&self, sub: StageSubTab) {
        self.api.fetch_health();
        self.api.fetch_status();
        self.api.fetch_harnesses();
        match sub {
            StageSubTab::Live2D => {
                self.api.fetch_ledger_stats();
                self.api.fetch_hmm_state(None);
                if self.live2d_state.available_avatars.is_empty() {
                    self.api.fetch_avatars();
                }
            }
            StageSubTab::Vital => {
                self.api.fetch_vitals();
                match self.panels.vital_sub_tab {
                    VitalSubTab::Overview => {}
                    VitalSubTab::Huanqi => {
                        self.api.fetch_huanqi_panel();
                        let filter = self.panels.diagnose_session_filter.trim();
                        self.api.fetch_diagnose(if filter.is_empty() {
                            None
                        } else {
                            Some(filter.to_string())
                        });
                        self.api.fetch_cleanup();
                    }
                    VitalSubTab::Autonomy => {
                        self.api.fetch_autonomy();
                        self.api.fetch_organs();
                    }
                }
            }
        }
    }

    fn fetch_memory_view_subtab(&mut self, sub: MemoryViewTab) {
        match sub {
            MemoryViewTab::Echo => {
                self.api.fetch_ledger_stats();
                self.api.fetch_hmm_state(None);
                self.api.fetch_echo_last_turn_receipt();
                self.api.fetch_echo_topic_card(None);
                match self.panels.echo_sub_tab {
                    EchoSubTab::Search => {}
                    EchoSubTab::Ledger => {
                        self.api.fetch_ledger_list(
                            30,
                            self.panels.ledger_filter_type.clone(),
                            None,
                        );
                    }
                    EchoSubTab::Hmm => {
                        self.api.fetch_hmm_candidates();
                    }
                    EchoSubTab::IndexSync => {
                        self.api.fetch_echo_authority();
                        self.api.fetch_echo_live();
                        self.api.fetch_index_status();
                    }
                    EchoSubTab::Doctor => {
                        self.api.fetch_echo_doctor(false);
                        self.api.fetch_echo_sentinel(false);
                        self.api.fetch_storage_health();
                    }
                    EchoSubTab::Observatory => {
                        self.panels.echo_v3.loaded = true;
                        self.panels.echo_v3.loading = true;
                        self.api.fetch_echo_v3_observatory();
                    }
                    EchoSubTab::Diary => {
                        self.api.fetch_diary_list();
                    }
                    EchoSubTab::StarMap => {
                        self.api.fetch_graph_topology(None, None);
                    }
                }
            }
            MemoryViewTab::Cognitive => {
                self.panels.cognitive_loaded = true;
                self.api.fetch_cognitive_overview(None);
                self.api.fetch_cognitive_timeline(
                    None,
                    self.panels.cognitive_timeline_source.clone(),
                    50,
                );
                self.api.fetch_always_on_status();
                self.api.fetch_always_on_emotion();
            }
            MemoryViewTab::DejaVu => {
                self.panels.dejavu_loaded = true;
                self.api.fetch_dejavu_status();
                self.api.fetch_dejavu_cards();
                self.api.fetch_dejavu_continuity_status();
                self.api.fetch_dejavu_seeds();
                self.api.fetch_dejavu_events(80);
            }
        }
    }

    fn fetch_team_view_subtab(&mut self, sub: TeamViewTab) {
        match sub {
            TeamViewTab::Unified => {
                self.panels.team_loaded = true;
                self.panels.codex_deck.loaded = true;
                self.api.fetch_team_overview();
                self.api
                    .fetch_team_instances(self.panels.team_filter.as_param().map(str::to_string));
                self.api.fetch_codex_overview();
                if let Some((k, id)) = self.panels.team_selected.clone() {
                    self.api.fetch_team_detail(k, id);
                }
            }
            TeamViewTab::ChatRoom => {
                self.panels.chat_room.loaded = true;
                self.api.fetch_chat_rooms();
                if let Some(rid) = self.panels.chat_room.selected_room_id.clone() {
                    self.api.fetch_chat_room_detail(rid);
                }
            }
            TeamViewTab::Committee => {
                self.panels.committee_loaded = true;
                self.api.fetch_committee_overview();
                self.api.fetch_swarm_overview();
                if let Some(cid) = self.panels.committee_selected_id.clone() {
                    self.api.fetch_committee_graph(cid);
                }
            }
        }
    }

    fn fetch_plugins_hub_subtab(&self, sub: PluginsHubSubTab) {
        match sub {
            PluginsHubSubTab::Plugins => {
                self.api.fetch_plugins();
                self.api.fetch_plugin_snapshots();
            }
            PluginsHubSubTab::DualCore => {
                self.api.fetch_harness_status();
                self.api.fetch_dsh_turbo_status();
                self.api.fetch_dualcore_status();
                self.api.fetch_mcp_hub_status();
            }
            PluginsHubSubTab::Federation => {
                self.api.fetch_federation_peers();
                self.api.fetch_federation_messages();
                self.api
                    .fetch_federation_inbox(self.panels.fed_inbox_peer.clone());
                self.api.fetch_federation_workspaces();
                self.api.fetch_federation_jobs();
            }
            PluginsHubSubTab::SoulVm => {
                self.api.vm_refresh();
            }
        }
    }

    fn reload_avatar_textures_from_response(&mut self, resp: &AvatarsListResponse) {
        self.avatar_custom_active = true;
        self.live2d_bank.reset_avatar_textures();
        let active_id = if resp.active_id.trim().is_empty() {
            self.live2d_state.active_avatar_id.clone()
        } else {
            resp.active_id.clone()
        };
        let active_info = resp.avatars.iter().find(|a| a.id == active_id);
        // 纯程序化矢量角色且无贴图层时，清空纹理槽即可直接呈现原生程序化守护形态
        if let Some(info) = active_info {
            if info.kind == "procedural-rig" && info.layers.is_empty() {
                return;
            }
        }

        const POSE_SLOTS: [(&str, &[&str], &str); 9] = [
            ("open", &["base", "open", "eyesOpen"], "base.png"),
            ("blink", &["eyesClosed", "blink"], "eyesClosed.png"),
            ("talk", &["mouthOpen", "talk"], "mouthOpen.png"),
            ("alert", &["alert"], "alert.png"),
            ("happy", &["happy"], "happy.png"),
            ("think", &["think"], "think.png"),
            ("focus", &["focus"], "focus.png"),
            ("butterfly", &["butterfly"], "butterfly.png"),
            ("sleepy", &["sleepy"], "sleepy.png"),
        ];
        for (slot_key, layer_keys, default_file) in POSE_SLOTS {
            let resolved_file = active_info
                .and_then(|info| {
                    layer_keys.iter().find_map(|lk| {
                        info.layers
                            .get(*lk)
                            .and_then(|url| url.rsplit('/').next())
                            .filter(|f| !f.trim().is_empty())
                            .map(str::to_string)
                    })
                })
                .unwrap_or_else(|| default_file.to_string());
            self.api
                .fetch_avatar_asset_for(active_id.clone(), slot_key, resolved_file);
        }
    }

    /// 当前实际生效的 ION 04 三态（工作台三稿评选/Diff 审阅中自动切入 `Focus` 实底）。
    fn effective_ion_window_mode(&self) -> ion::IonWindowMode {
        if self.chat.review_mode_active {
            ion::IonWindowMode::Focus
        } else {
            self.chat.active_ion_mode()
        }
    }

    /// 切换 ION 04 三态并立即同步全局渲染管线 + 原子落盘至 `desktop-prefs.json`。
    fn set_ion_window_mode_and_persist(&mut self, ctx: &egui::Context, mode: ion::IonWindowMode) {
        self.chat.set_ion_window_mode(mode);
        theme::set_active_ion_window_mode(mode);
        let _ = save_desktop_ion_window_mode_pref(&self.prefs_dir, mode);
        ctx.request_repaint();
    }

    /// 当前所处的激进方案 B 中央灵动岛 3 大主域（灵境/设置返回 `None`）。
    fn active_primary_domain(&self) -> Option<PrimaryNavDomain> {
        if self.tools_governance_active {
            return Some(PrimaryNavDomain::Tools);
        }
        match self.tab {
            WorkspaceTab::Chat => Some(PrimaryNavDomain::Workspace),
            WorkspaceTab::Echo | WorkspaceTab::Cognitive | WorkspaceTab::DejaVu => {
                Some(PrimaryNavDomain::Memory)
            }
            WorkspaceTab::Events
            | WorkspaceTab::Team
            | WorkspaceTab::Committee
            | WorkspaceTab::PluginsHub => Some(PrimaryNavDomain::Tools),
            WorkspaceTab::Stage | WorkspaceTab::Vital | WorkspaceTab::Settings => None,
        }
    }

    /// 点击方案 B 中央灵动岛 3 大主域时的无损路由。
    fn select_primary_domain(&mut self, domain: PrimaryNavDomain) {
        match domain {
            PrimaryNavDomain::Workspace => {
                self.tools_governance_active = false;
                self.switch_to_tab(WorkspaceTab::Chat);
            }
            PrimaryNavDomain::Memory => {
                self.tools_governance_active = false;
                self.switch_to_tab(WorkspaceTab::Echo);
            }
            PrimaryNavDomain::Tools => {
                self.select_tools_sub_section(self.tools_sub_section);
            }
        }
    }

    /// 切换方案 B「工具」容器内部 4 个直觉子区（自动化 / 协作 / 扩展 / 治理）。
    fn select_tools_sub_section(&mut self, section: ToolsSubSection) {
        let prev_sec = self.tools_sub_section;
        let was_gov = self.tools_governance_active;
        self.tools_sub_section = section;
        match section {
            ToolsSubSection::Automation => {
                self.tools_governance_active = false;
                self.switch_to_tab(WorkspaceTab::Events);
            }
            ToolsSubSection::Collaboration => {
                self.tools_governance_active = false;
                self.switch_to_tab(WorkspaceTab::Team);
            }
            ToolsSubSection::Extensions => {
                self.tools_governance_active = false;
                self.switch_to_tab(WorkspaceTab::PluginsHub);
            }
            ToolsSubSection::Governance => {
                self.tools_governance_active = true;
                self.api.fetch_health();
            }
        }
        if prev_sec != section || was_gov != self.tools_governance_active {
            let mode = theme::active_motion_mode();
            let ion_focus = ion::is_focus_solid_canvas(self.effective_ion_window_mode());
            if !ion_focus && !self.low_power_lite_mode && mode != theme::MotionMode::Off {
                self.spring_pool.restart_channel(
                    "tab_enter_t",
                    0.0,
                    1.0,
                    ui_motion::SpringConfig::SNAPPY_TAB,
                    ui_motion::MotionChannel::OpacityOrColor,
                );
            } else {
                self.spring_pool.snap("tab_enter_t", 1.0);
            }
        }
    }

    /// 当前角色显示名称（优先读活体角色名，缺省回落精简默认名）。
    fn current_role_display_name(&self) -> String {
        let active_id = self.live2d_state.active_avatar_id.trim();
        if !active_id.is_empty() {
            if let Some(av) = self
                .live2d_state
                .available_avatars
                .iter()
                .find(|a| a.id == active_id)
            {
                let name = av.name.trim();
                if !name.is_empty() {
                    return name.chars().take(10).collect();
                }
            }
        }
        "灵伴".to_string()
    }

    fn switch_to_tab(&mut self, raw_tab: WorkspaceTab) {
        self.tools_governance_active = false;
        if self.shell_mode == DesktopShellMode::TideArc {
            self.tide_r2.set_view(tide_r2::TideR2View::Workspace);
        }
        // 旧扩展变体（Vital / Cognitive / DejaVu / Committee）无损路由到主域与方案 B 工具子区
        let tab = match raw_tab {
            WorkspaceTab::Vital => {
                self.stage_sub_tab = StageSubTab::Vital;
                WorkspaceTab::Stage
            }
            WorkspaceTab::Cognitive => {
                self.memory_view_tab = MemoryViewTab::Cognitive;
                WorkspaceTab::Echo
            }
            WorkspaceTab::DejaVu => {
                self.memory_view_tab = MemoryViewTab::DejaVu;
                WorkspaceTab::Echo
            }
            WorkspaceTab::Committee => {
                self.team_view_tab = TeamViewTab::Committee;
                self.tools_sub_section = ToolsSubSection::Collaboration;
                WorkspaceTab::Team
            }
            WorkspaceTab::Events => {
                self.tools_sub_section = ToolsSubSection::Automation;
                WorkspaceTab::Events
            }
            WorkspaceTab::Team => {
                self.tools_sub_section = ToolsSubSection::Collaboration;
                WorkspaceTab::Team
            }
            WorkspaceTab::PluginsHub => {
                self.tools_sub_section = ToolsSubSection::Extensions;
                WorkspaceTab::PluginsHub
            }
            other => other,
        };
        let prev = self.tab;
        if prev != tab {
            let mode = theme::active_motion_mode();
            let dir = (tab.nav_index() - prev.nav_index()).signum() as f32;
            self.tab_transition_dir = if dir == 0.0 { 1.0 } else { dir };

            // 提案 A：灵境 ↔ 对话右翼 Live2D 共享坐标镜头推移（0 帧黑屏、0 帧重影）
            let morph_dir = match (prev, tab) {
                (WorkspaceTab::Stage, WorkspaceTab::Chat)
                    if self.stage_sub_tab == StageSubTab::Live2D =>
                {
                    Some(HeroMorphDirection::StageToChat)
                }
                (WorkspaceTab::Chat, WorkspaceTab::Stage)
                    if self.stage_sub_tab == StageSubTab::Live2D =>
                {
                    Some(HeroMorphDirection::ChatToStage)
                }
                _ => None,
            };
            if let Some(mdir) = morph_dir {
                let predicted_wing =
                    HeroStageMorphState::predict_chat_wing_rect(self.last_panel_rect, &self.chat);
                let triggered = self.hero_morph.trigger(
                    mdir,
                    self.last_panel_rect,
                    self.live2d_state.last_registered_stage_rect,
                    self.live2d_state.last_registered_chat_wing_rect,
                    predicted_wing,
                    mode,
                );
                if triggered && mode == theme::MotionMode::Full {
                    // 推移启动瞬间向角色身体弹簧注入与移动方向相反的微弱惯性轻摇
                    let impulse_sign = match mdir {
                        HeroMorphDirection::StageToChat => -1.0_f32,
                        HeroMorphDirection::ChatToStage => 1.0_f32,
                    };
                    self.live2d_state.body_sway.vel += impulse_sign * 0.18;
                }
            } else {
                self.hero_morph.active = false;
                self.live2d_state.hero_morph_overlay_active = false;
            }

            // 方向性 SNAPPY_TAB 入场弹簧（Full: 180ms 淡入+微滑；Reduced: 90ms 纯淡入；Focus/Off: 0ms 瞬切）
            let ion_focus = ion::is_focus_solid_canvas(self.effective_ion_window_mode());
            if !ion_focus && !self.low_power_lite_mode && mode != theme::MotionMode::Off {
                self.spring_pool.restart_channel(
                    "tab_enter_t",
                    0.0,
                    1.0,
                    ui_motion::SpringConfig::SNAPPY_TAB,
                    ui_motion::MotionChannel::OpacityOrColor,
                );
            } else {
                self.spring_pool.snap("tab_enter_t", 1.0);
            }
            // 第 13 主题（终末纪元 × P3R）多阶段战术光幕切屏：Full=420ms 全华丽、Reduced=180ms 轻量淡入扫线、Off/低功耗=0ms 瞬切归零
            if active_theme() == ThemeId::EndfieldIndustrial {
                self.endfield_transition.trigger(
                    tab.endfield_sector_code(),
                    self.tab_transition_dir,
                    mode,
                    self.low_power_lite_mode,
                );
            } else {
                self.endfield_transition.reset();
            }
            self.spring_pool.snap("endfield_grid_wipe", 1.0);
        }
        self.tab = tab;
        match tab {
            WorkspaceTab::Stage => {
                self.fetch_stage_subtab(self.stage_sub_tab);
            }
            WorkspaceTab::Chat => {
                self.chat.ensure_loaded(&self.api);
                self.api.fetch_status();
            }
            WorkspaceTab::Team => {
                self.fetch_team_view_subtab(self.team_view_tab);
            }
            WorkspaceTab::Echo => {
                self.fetch_memory_view_subtab(self.memory_view_tab);
            }
            WorkspaceTab::Events => {
                self.events.ensure_loaded(&self.api);
            }
            WorkspaceTab::PluginsHub => {
                self.fetch_plugins_hub_subtab(self.plugins_hub_tab);
            }
            WorkspaceTab::Settings => {
                self.settings.ensure_loaded(&self.api);
                self.api.fetch_harnesses();
            }
            WorkspaceTab::Vital
            | WorkspaceTab::Cognitive
            | WorkspaceTab::DejaVu
            | WorkspaceTab::Committee => {}
        }
    }

    /// 清理各面板因 Core 冷启动或瞬时断连残留的旧错误提示（随后由新一轮真实请求回填）。
    fn clear_transient_panel_errors(&mut self) {
        self.chat.sessions_error = None;
        self.chat.frames_error = None;
        self.chat.models_error = None;
        self.chat.prompt_error = None;
        self.panels.search_error = None;
        self.panels.open_error = None;
        self.panels.graph_topology_error = None;
        self.panels.ledger_error = None;
        self.panels.hmm_error = None;
        self.panels.hmm_candidates_error = None;
        self.panels.index_error = None;
        self.panels.doctor_error = None;
        self.panels.storage_health_error = None;
        self.panels.diary_error = None;
        self.panels.huanqi_error = None;
        self.panels.autonomy_error = None;
        self.panels.plugins_error = None;
        self.panels.dualcore_error = None;
        self.panels.mcp_hub_error = None;
        self.panels.fed_error = None;
        self.panels.dejavu_error = None;
        self.panels.committee_error = None;
        self.panels.team_error = None;
        self.panels.cognitive_error = None;
        self.events.last_error = None;
        self.settings.last_error = None;
        self.settings.sync_error = None;
    }

    /// 触发平滑重启：放行关闭流程，待 `on_exit` 优雅回收托管 Core 且 `main()` 释放单实例锁后再拉起新实例。
    fn request_app_restart(&mut self, ctx: &egui::Context) {
        self.restart_after_exit.store(true, Ordering::SeqCst);
        self.close_prompt_open = false;
        self.allow_close = true;
        ctx.send_viewport_cmd(ViewportCommand::Close);
        ctx.request_repaint();
    }

    /// 全局页面刷新：清空瞬态报错并重拉 Core 遥测、插件清单、会话与当前激活工作台全部数据。
    fn refresh_active_page(&mut self, clear_errors: bool) {
        if clear_errors {
            self.clear_transient_panel_errors();
        }
        self.last_poll = Instant::now();
        self.api.fetch_health();
        self.api.fetch_status();
        self.api.fetch_harnesses();
        self.api.fetch_plugins();
        self.api.fetch_ledger_stats();
        self.api.fetch_hmm_state(None);
        match self.tab {
            WorkspaceTab::Stage => match self.stage_sub_tab {
                StageSubTab::Live2D => {
                    self.api.fetch_avatars();
                    self.api.fetch_setup_status();
                    self.api.fetch_federation_peers();
                }
                StageSubTab::Vital => {
                    self.fetch_stage_subtab(StageSubTab::Vital);
                }
            },
            WorkspaceTab::Chat => {
                self.chat.sessions_loading = true;
                if self.chat.show_archived {
                    self.api.fetch_archived_sessions();
                } else {
                    self.api.fetch_sessions();
                }
                self.api.fetch_questions();
                self.api.fetch_models();
                if !self.chat.streaming {
                    if let Some(sid) = self.chat.selected_session_id.clone() {
                        self.chat.frames_loading = true;
                        self.api.fetch_session_frames(sid, 300);
                    }
                }
            }
            WorkspaceTab::Team => {
                self.fetch_team_view_subtab(self.team_view_tab);
            }
            WorkspaceTab::Echo => {
                self.fetch_memory_view_subtab(self.memory_view_tab);
            }
            WorkspaceTab::Events => {
                self.events.refresh_all(&self.api);
            }
            WorkspaceTab::PluginsHub => {
                self.fetch_plugins_hub_subtab(self.plugins_hub_tab);
            }
            WorkspaceTab::Settings => {
                self.settings.refresh_all(&self.api);
            }
            WorkspaceTab::Vital => {
                self.fetch_stage_subtab(StageSubTab::Vital);
            }
            WorkspaceTab::Cognitive => {
                self.fetch_memory_view_subtab(MemoryViewTab::Cognitive);
            }
            WorkspaceTab::DejaVu => {
                self.fetch_memory_view_subtab(MemoryViewTab::DejaVu);
            }
            WorkspaceTab::Committee => {
                self.fetch_team_view_subtab(TeamViewTab::Committee);
            }
        }
    }

    fn sync_realtime_now(&mut self) {
        self.refresh_active_page(true);
    }

    /// 消费 `update_ui` 产出的全部副作用动作（HTTP 请求、跳过版本持久化、外链打开、优雅退出切换）。
    fn apply_update_ui_actions(&mut self, ctx: &egui::Context, actions: Vec<UpdateUiAction>) {
        for act in actions {
            match act {
                UpdateUiAction::CheckNow { force } => {
                    self.api.check_update(force);
                }
                UpdateUiAction::StartDownload {
                    version,
                    asset_kind,
                } => {
                    self.api.start_update_download(version, asset_kind);
                }
                UpdateUiAction::PollDownloadStatus => {
                    self.api.fetch_update_download_status();
                }
                UpdateUiAction::ApplyUpdate { mode, version } => {
                    self.api.apply_update(mode, version);
                }
                UpdateUiAction::SkipVersion(ver) => {
                    let _ = save_skipped_update_version(&self.prefs_dir, Some(&ver));
                    self.show_toast(format!("已跳过 v{ver}，下次启动不再自动提醒"), true);
                }
                UpdateUiAction::OpenExternalUrl(url) => {
                    if let Err(e) = open_external_url_in_browser(&url) {
                        self.show_toast(format!("打开发布页失败: {e}"), false);
                    }
                }
                UpdateUiAction::Toast { text, ok } => {
                    self.show_toast(text, ok);
                }
                UpdateUiAction::ExitDesktopForUpdate => {
                    let cur_prefs = self.chat.current_layout_prefs();
                    let _ = save_workspace_layout_pref(&self.prefs_dir, cur_prefs);
                    if self.wallpaper_mount.is_some() {
                        self.toggle_wallpaper_mount(false);
                    }
                    // F-16：更新退出时必须强制停止托管 Core，防止便携版更新脚本等待旧 Core 占锁超时 30s
                    self.force_stop_core_for_update = true;
                    self.floating_companion_open = false;
                    self.hidden_to_tray = false;
                    self.close_prompt_open = false;
                    self.allow_close = true;
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                    ctx.request_repaint();
                }
            }
        }
    }

    /// 消费 `updater_ui`（v4.3.2 双轨更新检测中心）产出的全部副作用动作。
    fn apply_dual_updater_actions(&mut self, actions: Vec<DualChannelUpdaterAction>) {
        for act in actions {
            match act {
                DualChannelUpdaterAction::LoadPrefs => {
                    self.api.fetch_dual_update_prefs();
                }
                DualChannelUpdaterAction::SavePrefs(prefs) => {
                    self.dual_updater.saving_prefs = true;
                    self.api.save_dual_update_prefs(prefs);
                }
                DualChannelUpdaterAction::CheckNow { force } => {
                    self.dual_updater.checking = true;
                    self.api.check_dual_channel_update(force);
                }
                DualChannelUpdaterAction::DismissVersion(ver) => {
                    self.api.dismiss_dual_update_version(ver);
                }
                DualChannelUpdaterAction::OpenReleaseUrl(url) => {
                    if let Err(e) = open_external_url_in_browser(&url) {
                        self.show_toast(format!("打开发布页失败: {e}"), false);
                    }
                }
                DualChannelUpdaterAction::Toast { text, ok } => {
                    self.show_toast(text, ok);
                }
            }
        }
    }

    /// 点右上角 `X` 时弹出的主题自适应关闭确认框：接入统一 `ModalPop` + 渐进景深暗幕。
    fn show_close_prompt(&mut self, ctx: &egui::Context) {
        let pop_t = ui_motion::animate_bool(
            ctx,
            Id::new("close_prompt_modal_pop"),
            self.close_prompt_open,
            if self.close_prompt_open { 0.17 } else { 0.12 },
        );
        if !self.close_prompt_open && pop_t <= 0.01 {
            return;
        }
        let ion_focus = ion::is_focus_solid_canvas(self.effective_ion_window_mode());
        let (modal_opacity, modal_scale, modal_dy) =
            ui_kit::modal_pop_anim_capped(pop_t, 0.0, ion_focus);
        let tp = active_palette();
        let screen = ctx.screen_rect();
        let base_w = 420.0_f32.min((screen.width() - 32.0).max(300.0));
        let modal_w = (base_w * modal_scale).max(280.0);
        let mut decision: Option<bool> = None; // Some(true)=彻底退出, Some(false)=隐藏到托盘
        let mut cancel = false;

        egui::Area::new(Id::new("close_prompt_backdrop"))
            .order(Order::Foreground)
            .fixed_pos(screen.min)
            .interactable(self.close_prompt_open)
            .show(ctx, |ui| {
                let (bg_r, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
                soul_gfx::paint_rack_focus_backdrop_alpha(ui.painter(), bg_r, &tp, modal_opacity);
                if resp.clicked() && self.close_prompt_open {
                    cancel = true;
                }
            });

        egui::Area::new(Id::new("close_prompt_card"))
            .order(Order::Tooltip)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, -8.0 + modal_dy))
            .constrain_to(screen)
            .interactable(self.close_prompt_open)
            .show(ctx, |ui| {
                ui.multiply_opacity(modal_opacity);
                ui.set_min_width(modal_w);
                ui.set_max_width(modal_w);
                let bg_slot = ui.painter().add(Shape::Noop);
                let inner = Frame::NONE
                    .inner_margin(Margin::same(20))
                    .show(ui, |ui| {
                        ui.set_max_width(modal_w - 40.0);
                        ui.label(crate::ui_kit::bold_text(
                            "关闭 AgentSoul 主窗口",
                            15.0,
                            tp.text_primary,
                        ));
                        ui.add_space(6.0);
                        ui.add(
                            egui::Label::new(
                                RichText::new(if self.lifecycle.stop_on_exit {
                                    "彻底退出会同时停止本端托管的 Core；隐藏到托盘后可随时点托盘图标或按 Alt+Space 秒唤回。"
                                } else {
                                    "隐藏到托盘后一切继续在后台运行，点系统托盘图标或按 Alt+Space 可随时唤回主窗。"
                                })
                                .size(11.5)
                                .color(tp.text_secondary),
                            )
                            .wrap(),
                        );
                        ui.add_space(10.0);
                        toggle_pill_switch(
                            ui,
                            &mut self.close_prompt_remember,
                            "记住此选择（下次点 X 直接执行）",
                            tp.accent_primary,
                        );
                        ui.add_space(14.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                            if action_pill_button(
                                ui,
                                Some(IconKind::Layers),
                                "隐藏到托盘",
                                tp.accent_primary,
                                true,
                                self.elapsed,
                            )
                            .clicked()
                            {
                                decision = Some(false);
                            }
                            if action_pill_button(
                                ui,
                                Some(IconKind::Close),
                                "彻底退出",
                                tp.semantic_warn,
                                false,
                                self.elapsed,
                            )
                            .clicked()
                            {
                                decision = Some(true);
                            }
                            if action_pill_button(
                                ui,
                                None,
                                "取消",
                                tp.text_secondary,
                                false,
                                self.elapsed,
                            )
                            .clicked()
                            {
                                cancel = true;
                            }
                        });
                    });

                let mut style = soul_gfx::SdfSurfaceStyle::from_theme(
                    &tp,
                    None,
                    Some(if ion_focus || self.low_power_lite_mode {
                        tp.bg_elevated
                    } else {
                        palette::with_alpha(tp.bg_elevated, if tp.is_light { 228 } else { 210 })
                    }),
                    Some(tp.accent_primary),
                    None,
                    !ion_focus && !self.low_power_lite_mode,
                    None,
                );
                if ion_focus || self.low_power_lite_mode {
                    style.blur_layer = soul_gfx::BlurSourceLayer::None;
                    style.refraction_strength = 0.0;
                } else {
                    style.blur_layer = soul_gfx::BlurSourceLayer::L2ModalRackFocus;
                    style.refraction_strength = tp
                        .glass_refraction
                        .max(if tp.is_light { 0.30 } else { 0.36 });
                    style.shimmer_strength = style.shimmer_strength.max(0.42);
                }
                soul_gfx::paint_sdf_surface_into_slot(
                    ui.painter(),
                    bg_slot,
                    inner.response.rect,
                    &style,
                );
            });

        if cancel {
            self.close_prompt_open = false;
            return;
        }
        if let Some(exit) = decision {
            self.close_prompt_open = false;
            if self.close_prompt_remember {
                self.close_behavior = if exit {
                    CloseWindowBehavior::Exit
                } else {
                    CloseWindowBehavior::HideToTray
                };
                let _ = save_close_window_behavior(&self.prefs_dir, self.close_behavior);
            }
            if exit {
                self.allow_close = true;
                ctx.send_viewport_cmd(ViewportCommand::Close);
            } else {
                self.hide_to_tray(ctx, false);
            }
        }
    }

    fn enter_dimension_workspace(&mut self, dim: GalaxyDimension) {
        match dim {
            GalaxyDimension::Echo => {
                self.memory_view_tab = MemoryViewTab::Echo;
                self.panels.echo_sub_tab = EchoSubTab::Search;
                self.switch_to_tab(WorkspaceTab::Echo);
            }
            GalaxyDimension::Vital => {
                self.stage_sub_tab = StageSubTab::Vital;
                self.switch_to_tab(WorkspaceTab::Stage);
            }
            GalaxyDimension::Capability => {
                self.plugins_hub_tab = PluginsHubSubTab::Plugins;
                self.switch_to_tab(WorkspaceTab::PluginsHub);
            }
            GalaxyDimension::Archive => {
                self.memory_view_tab = MemoryViewTab::Echo;
                self.panels.echo_sub_tab = EchoSubTab::Ledger;
                self.switch_to_tab(WorkspaceTab::Echo);
            }
            GalaxyDimension::Ops => {
                self.plugins_hub_tab = PluginsHubSubTab::DualCore;
                self.switch_to_tab(WorkspaceTab::PluginsHub);
            }
            GalaxyDimension::Events => self.switch_to_tab(WorkspaceTab::Events),
        }
    }

    fn extract_ledger_total(&self) -> Option<u64> {
        if let Some(st) = self.panels.ledger_stats.as_ref().filter(|s| s.ok) {
            return Some(st.total);
        }
        if self.panels.ledger_total > 0 {
            return Some(self.panels.ledger_total);
        }
        let status = self.status.as_ref()?;
        for key in ["archive", "echo"] {
            if let Some(layer) = status.layers.get(key) {
                for item in &layer.items {
                    if item.na {
                        continue;
                    }
                    let lb = item.label.to_ascii_lowercase();
                    if item.label.contains("手账")
                        || item.label.contains("档案")
                        || lb.contains("ledger")
                    {
                        if let Some(n) = item.value.as_u64() {
                            return Some(n);
                        }
                    }
                }
            }
        }
        None
    }

    fn extract_hmm_top_title(&self) -> Option<&str> {
        if let Some(pushed) = self
            .panels
            .hmm_last_observe
            .as_ref()
            .and_then(|o| o.pushed.as_ref())
        {
            if let Some(s) = pushed
                .snippet
                .as_deref()
                .or(pushed.ptr.as_deref())
                .filter(|s| !s.trim().is_empty())
            {
                return Some(s);
            }
        }
        if let Some(st) = self.panels.hmm_state.as_ref() {
            if let Some(pushed) = st.last_pushed.as_ref() {
                if let Some(s) = pushed
                    .snippet
                    .as_deref()
                    .or(pushed.ptr.as_deref())
                    .filter(|s| !s.trim().is_empty())
                {
                    return Some(s);
                }
            }
            for sess in &st.sessions {
                if let Some(ptr) = sess
                    .last_pushed_ptr
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                {
                    return Some(ptr);
                }
                if let Some(term) = sess
                    .active_topic_terms
                    .first()
                    .map(|s| s.as_str())
                    .filter(|s| !s.trim().is_empty())
                {
                    return Some(term);
                }
            }
        }
        self.status
            .as_ref()?
            .watermarks
            .as_ref()?
            .active
            .as_ref()?
            .top
            .as_ref()?
            .title
            .as_deref()
            .filter(|s| !s.trim().is_empty())
    }

    fn dimension_status_color(&self, dim: GalaxyDimension) -> Color32 {
        if !self.online {
            return active_palette().text_muted;
        }
        match self
            .status
            .as_ref()
            .and_then(|s| s.layers.get(dim.key()))
            .and_then(|l| l.level.as_deref())
        {
            Some("error") => crate::theme::active_palette().semantic_err,
            Some("warn") => crate::theme::active_palette().semantic_warn,
            Some("ok") => crate::theme::active_palette().semantic_ok,
            _ => dim.base_color(),
        }
    }

    fn handle_stage_shortcuts(&mut self, ctx: &egui::Context) {
        if self.tab != WorkspaceTab::Stage || ctx.wants_keyboard_input() {
            return;
        }
        let mut next_dim: Option<Option<GalaxyDimension>> = None;

        ctx.input_mut(|i| {
            if i.key_pressed(Key::Escape) || i.key_pressed(Key::Num0) {
                next_dim = Some(None);
            } else if i.key_pressed(Key::Num1) {
                next_dim = Some(Some(GalaxyDimension::Echo));
            } else if i.key_pressed(Key::Num2) {
                next_dim = Some(Some(GalaxyDimension::Vital));
            } else if i.key_pressed(Key::Num3) {
                next_dim = Some(Some(GalaxyDimension::Capability));
            } else if i.key_pressed(Key::Num4) {
                next_dim = Some(Some(GalaxyDimension::Archive));
            } else if i.key_pressed(Key::Num5) {
                next_dim = Some(Some(GalaxyDimension::Ops));
            } else if i.key_pressed(Key::Num6) {
                next_dim = Some(Some(GalaxyDimension::Events));
            }
        });

        if let Some(target) = next_dim {
            if target.is_some() && self.focused_dim == target {
                self.set_focused_dim(None);
            } else {
                self.set_focused_dim(target);
            }
        }
    }

    fn drain_api_events(&mut self, ctx: &egui::Context) {
        self.api.begin_repaint_batch();
        while let Some(ev) = self.api.try_recv() {
            let api_success = matches!(
                &ev,
                ApiEvent::Status(Ok(_))
                    | ApiEvent::Harnesses(Ok(_))
                    | ApiEvent::Search { result: Ok(_), .. }
                    | ApiEvent::EchoSearch { result: Ok(_), .. }
                    | ApiEvent::EchoGraph { result: Ok(_), .. }
                    | ApiEvent::EchoOpen { result: Ok(_), .. }
                    | ApiEvent::LedgerStats(Ok(_))
                    | ApiEvent::LedgerList(Ok(_))
                    | ApiEvent::LedgerAppend(Ok(_))
                    | ApiEvent::LedgerTrace { result: Ok(_), .. }
                    | ApiEvent::HmmState(Ok(_))
                    | ApiEvent::HmmObserve(Ok(_))
                    | ApiEvent::HmmAck(Ok(_))
                    | ApiEvent::HmmReset(Ok(_))
                    | ApiEvent::Plugins(Ok(_))
                    | ApiEvent::PluginSnapshots(Ok(_))
                    | ApiEvent::PluginAction { ok: true, .. }
                    | ApiEvent::HarnessStatus(Ok(_))
                    | ApiEvent::DshTurboStatus(Ok(_))
                    | ApiEvent::DshTurboAction { ok: true, .. }
                    | ApiEvent::DualCoreStatus(Ok(_))
                    | ApiEvent::DualCoreProbe { ok: true, .. }
                    | ApiEvent::FederationPeers(Ok(_))
                    | ApiEvent::FederationInbox { result: Ok(_), .. }
                    | ApiEvent::FederationMessages(Ok(_))
                    | ApiEvent::FederationSend { ok: true, .. }
                    | ApiEvent::AvatarAsset { .. }
                    | ApiEvent::RerankerStatus { result: Ok(_), .. }
                    | ApiEvent::RerankerInstall { result: Ok(_), .. }
                    | ApiEvent::RerankerCancel(Ok(_))
                    | ApiEvent::RerankerUninstall { result: Ok(_), .. }
                    | ApiEvent::EchoV3ObservatorySnapshot(Ok(_))
                    | ApiEvent::EchoV3Recall(Ok(_))
                    | ApiEvent::EchoV3Action(Ok(_))
                    | ApiEvent::GenesisReport(Ok(_))
                    | ApiEvent::GenesisResearch(Ok(_))
                    | ApiEvent::EchoV31Overview(Ok(_))
                    | ApiEvent::EchoV31HygieneScan(Ok(_))
                    | ApiEvent::EchoV31HygienePurify(Ok(_))
                    | ApiEvent::EchoV31HygieneRestore(Ok(_))
                    | ApiEvent::EchoV31SetCondition(Ok(_))
                    | ApiEvent::EchoV31ResolveBlindspot { result: Ok(_), .. }
                    | ApiEvent::EchoEmbedderStatus(Ok(_))
                    | ApiEvent::EchoEmbedderInstall { result: Ok(_), .. }
                    | ApiEvent::EchoEmbedderActivate { result: Ok(_), .. }
                    | ApiEvent::EchoEmbedderBuildWindows { result: Ok(_), .. }
                    | ApiEvent::EchoV4Governance(Ok(_))
                    | ApiEvent::EchoVaultRollback { result: Ok(_), .. }
                    | ApiEvent::CodexOverview(Ok(_))
                    | ApiEvent::CodexAction { result: Ok(_), .. }
                    | ApiEvent::CodexDiff { result: Ok(_), .. }
                    | ApiEvent::CodexSessions(Ok(_))
                    | ApiEvent::CodexReport(Ok(_))
                    | ApiEvent::SoulTeamSpawned(Ok(_))
                    | ApiEvent::DualBatchSpawned(Ok(_))
            );
            if api_success {
                let transition = self.recovery.on_any_api_success();
                self.online = self.recovery.is_online();
                if let HealthTransition::BecameOnline { cold_start } = transition {
                    self.refresh_active_page(true);
                    self.show_toast(reconnect_toast_text(cold_start), true);
                    ctx.request_repaint();
                }
            }
            match ev {
                ApiEvent::AvatarAsset { key, bytes } => {
                    if self.avatar_custom_active {
                        self.live2d_bank.replace_http_texture(ctx, key, &bytes);
                    } else {
                        self.live2d_bank.ingest_http_texture(ctx, key, &bytes);
                    }
                }
                ApiEvent::Health { result, latency_ms } => match result {
                    Ok(h) => {
                        let healthy = h.ok;
                        self.last_latency_ms = Some(latency_ms);
                        self.latency_history.push(latency_ms as f32);
                        if self.latency_history.len() > 24 {
                            let overflow = self.latency_history.len() - 24;
                            self.latency_history.drain(0..overflow);
                        }
                        self.health = Some(h);
                        let transition = self.recovery.on_health_probe(
                            if healthy {
                                HealthProbeOutcome::Healthy
                            } else {
                                HealthProbeOutcome::Disconnected
                            },
                            self.chat.streaming,
                            self.panels.search_busy || self.panels.echo_v3.loading,
                        );
                        self.online = self.recovery.is_online();
                        if healthy && self.cfg.token.is_none() {
                            if let Some(tok) = self.api.refresh_token() {
                                self.cfg.token = Some(tok);
                            }
                        }
                        if let HealthTransition::BecameOnline { cold_start } = transition {
                            if let Some(tok) = self.api.refresh_token() {
                                self.cfg.token = Some(tok);
                            }
                            self.refresh_active_page(true);
                            self.api.fetch_live2d_config();
                            self.api.fetch_themes();
                            if self.tab != WorkspaceTab::Chat {
                                self.api.fetch_sessions();
                            }
                            if !self.setup_wizard_auto_prompted {
                                if self.latest_setup_status.is_some() {
                                    self.maybe_auto_open_setup_wizard();
                                } else {
                                    self.api.fetch_setup_status();
                                }
                            }
                            self.show_toast(reconnect_toast_text(cold_start), true);
                            ctx.request_repaint();
                        }
                    }
                    Err(error) => {
                        let outcome = if error.to_ascii_lowercase().contains("timeout")
                            || error.to_ascii_lowercase().contains("timed out")
                            || error.contains("超时")
                        {
                            HealthProbeOutcome::TimeoutBusy
                        } else {
                            HealthProbeOutcome::Disconnected
                        };
                        let _ = self.recovery.on_health_probe(
                            outcome,
                            self.chat.streaming,
                            self.panels.search_busy || self.panels.echo_v3.loading,
                        );
                        self.online = self.recovery.is_online();
                    }
                },
                ApiEvent::Status(Ok(st)) => {
                    self.status = Some(st);
                }
                ApiEvent::Status(Err(_)) => {}
                ApiEvent::Harnesses(Ok(hr)) => {
                    self.harnesses = Some(hr);
                }
                ApiEvent::Harnesses(Err(_)) => {}
                ApiEvent::Search {
                    endpoint,
                    result,
                    client_ms,
                } => {
                    self.panels.search_busy = false;
                    self.panels.search_endpoint = endpoint;
                    self.panels.search_client_ms = Some(client_ms);
                    match result {
                        Ok(r) => {
                            self.panels.search_error = None;
                            self.panels.search_result = Some(r);
                        }
                        Err(e) => {
                            self.panels.search_error = Some(e);
                        }
                    }
                }
                ApiEvent::EchoSearch {
                    endpoint,
                    result,
                    client_ms,
                } => {
                    self.panels.search_busy = false;
                    self.panels.search_endpoint = endpoint;
                    self.panels.search_client_ms = Some(client_ms);
                    match result {
                        Ok(r) => {
                            self.panels.search_error = None;
                            self.panels.echo_search_result = Some(r);
                        }
                        Err(e) => {
                            self.panels.search_error = Some(e);
                        }
                    }
                }
                ApiEvent::EchoGraph {
                    endpoint,
                    result,
                    client_ms,
                } => {
                    self.panels.search_busy = false;
                    self.panels.search_endpoint = endpoint;
                    self.panels.search_client_ms = Some(client_ms);
                    match result {
                        Ok(r) => {
                            self.panels.search_error = None;
                            self.panels.echo_graph_result = Some(r);
                        }
                        Err(e) => {
                            self.panels.search_error = Some(e);
                        }
                    }
                }
                ApiEvent::EchoOpen {
                    ptr,
                    source_id,
                    result,
                } => {
                    if !self.panels.accepts_echo_reply(&ptr, source_id.as_deref()) {
                        continue;
                    }
                    self.panels.open_busy = false;
                    self.panels.open_ptr = Some(ptr);
                    match result {
                        Ok(r) => {
                            self.panels.open_error = None;
                            self.panels.open_result = Some(r);
                        }
                        Err(e) => {
                            self.panels.open_error = Some(e);
                        }
                    }
                }
                ApiEvent::LedgerStats(Ok(st)) => {
                    self.panels.ledger_total = st.total;
                    self.panels.ledger_readonly = st.readonly;
                    self.panels.ledger_stats = Some(st);
                }
                ApiEvent::LedgerStats(Err(_)) => {}
                ApiEvent::LedgerList(Ok(list)) => {
                    self.panels.ledger_loading = false;
                    self.panels.ledger_error = None;
                    self.panels.ledger_items = list.items;
                    self.panels.ledger_total = list.total;
                    self.panels.ledger_readonly = list.readonly;
                    if let Some(st) = list.stats {
                        self.panels.ledger_stats = Some(st);
                    }
                }
                ApiEvent::LedgerList(Err(e)) => {
                    self.panels.ledger_loading = false;
                    self.panels.ledger_error = Some(e);
                }
                ApiEvent::LedgerAppend(Ok(resp)) => {
                    self.panels.ledger_appending = false;
                    self.panels.ledger_append_error = None;
                    if resp.ok {
                        self.panels.ledger_new_text.clear();
                        self.panels.ledger_new_ref.clear();
                        self.panels.ledger_new_feel.clear();
                        let rid = resp
                            .effective_row_id()
                            .map(|id| format!("墨:{id}"))
                            .unwrap_or_else(|| "成功".to_string());
                        self.show_toast(format!("已记入《墨》SQLite ({rid})"), true);
                        self.api.fetch_ledger_stats();
                        self.api.fetch_ledger_list(
                            30,
                            self.panels.ledger_filter_type.clone(),
                            None,
                        );
                    } else {
                        let code = resp
                            .code
                            .as_deref()
                            .or(resp.sqlite_code.as_deref())
                            .unwrap_or("REJECTED");
                        self.show_toast(format!("《墨》写入被拒: {code}"), false);
                    }
                    self.panels.ledger_last_append = Some(resp);
                }
                ApiEvent::LedgerAppend(Err(e)) => {
                    self.panels.ledger_appending = false;
                    self.panels.ledger_append_error = Some(e.clone());
                    self.show_toast(e, false);
                }
                ApiEvent::LedgerTrace { row_id, result } => {
                    self.panels.ledger_trace_busy = false;
                    self.panels.ledger_trace_row_id = Some(row_id);
                    match result {
                        Ok(tr) => {
                            self.panels.ledger_trace_error = None;
                            self.panels.ledger_trace_result = Some(tr);
                        }
                        Err(e) => {
                            self.panels.ledger_trace_error = Some(e);
                        }
                    }
                }
                ApiEvent::HmmState(Ok(st)) => {
                    self.panels.hmm_state = Some(st);
                    self.panels.sync_hmm_windows();
                }
                ApiEvent::HmmState(Err(_)) => {}
                ApiEvent::HmmObserve(Ok(obs)) => {
                    self.panels.hmm_busy = false;
                    self.panels.hmm_error = None;
                    if obs.ok {
                        self.panels.record_hmm_observe(&obs);
                        if let Some(p) = &obs.pushed {
                            self.show_toast(
                                format!(
                                    "HMM 触发 Top-1 推送: {}",
                                    p.ptr.as_deref().unwrap_or(&p.node_id)
                                ),
                                true,
                            );
                            self.live2d_state.set_action(Live2DAction::Think);
                            let summary = p
                                .snippet
                                .clone()
                                .filter(|s| !s.trim().is_empty())
                                .or_else(|| p.ptr.clone())
                                .unwrap_or_else(|| p.node_id.clone());
                            self.live2d_state.trigger_proactive_memory(
                                "主动记忆联想",
                                summary,
                                p.ptr.clone(),
                            );
                        } else if obs.topic_shifted {
                            self.show_toast(
                                format!("HMM 检测到话题转移，已回收 {} 个旧节点", obs.reclaimed),
                                true,
                            );
                        }
                        self.api.fetch_hmm_state(None);
                    } else if let Some(err) = obs.error.as_deref() {
                        self.panels.hmm_error = Some(err.to_string());
                    }
                    self.panels.hmm_last_observe = Some(obs);
                }
                ApiEvent::HmmObserve(Err(e)) => {
                    self.panels.hmm_busy = false;
                    self.panels.hmm_error = Some(e.clone());
                    self.show_toast(e, false);
                }
                ApiEvent::HmmAck(Ok(act)) => {
                    self.panels.hmm_ack_busy = false;
                    if act.ok {
                        if let Some(obs) = self.panels.hmm_last_observe.as_mut() {
                            if let Some(p) = obs.pushed.as_mut() {
                                p.acknowledged = true;
                            }
                        }
                        self.show_toast("已显式采纳该记忆节点 (gn.calls + 1)", true);
                        self.live2d_state.set_action(Live2DAction::Happy);
                        self.api.fetch_hmm_state(None);
                    } else {
                        self.show_toast(
                            act.error
                                .clone()
                                .unwrap_or_else(|| "采纳操作被拒绝".to_string()),
                            false,
                        );
                    }
                    self.panels.hmm_last_action = Some(act);
                }
                ApiEvent::HmmAck(Err(e)) => {
                    self.panels.hmm_ack_busy = false;
                    self.show_toast(e, false);
                }
                ApiEvent::HmmReset(Ok(act)) => {
                    if act.ok {
                        self.panels.hmm_last_observe = None;
                        self.show_toast(
                            format!(
                                "已重置会话临时权重（回收 {} 个节点）",
                                act.reclaimed_count.unwrap_or(0)
                            ),
                            true,
                        );
                        self.api.fetch_hmm_state(None);
                    } else {
                        self.show_toast(
                            act.error.clone().unwrap_or_else(|| "重置失败".to_string()),
                            false,
                        );
                    }
                    self.panels.hmm_last_action = Some(act);
                }
                ApiEvent::HmmReset(Err(e)) => {
                    self.show_toast(e, false);
                }
                ApiEvent::Plugins(Ok(pv)) => {
                    self.panels.plugins_error = None;
                    if !pv.snapshots.is_empty() {
                        self.panels.snapshots = pv.snapshots.clone();
                    }
                    self.panels.plugins = Some(pv);
                }
                ApiEvent::Plugins(Err(e)) => {
                    self.panels.plugins_error = Some(e);
                }
                ApiEvent::PluginSnapshots(Ok(sn)) => {
                    self.panels.snapshots = sn.snapshots;
                }
                ApiEvent::PluginSnapshots(Err(_)) => {}
                ApiEvent::PluginAction { ok, message } => {
                    self.panels.plugin_busy = false;
                    self.show_toast(message, ok);
                    self.api.fetch_plugins();
                    self.api.fetch_plugin_snapshots();
                }
                ApiEvent::HarnessStatus(Ok(hs)) => {
                    self.panels.harness_status = Some(hs);
                }
                ApiEvent::HarnessStatus(Err(_)) => {}
                ApiEvent::DshTurboStatus(Ok(dt)) => {
                    if dt.listen_port > 0 {
                        self.panels.turbo_listen_port = dt.listen_port;
                    }
                    self.panels.dsh_turbo = Some(dt);
                }
                ApiEvent::DshTurboStatus(Err(_)) => {}
                ApiEvent::DshTurboAction { ok, message } => {
                    self.show_toast(message, ok);
                    self.api.fetch_dsh_turbo_status();
                }
                ApiEvent::DualCoreStatus(Ok(dc)) => {
                    self.panels.dualcore_error = None;
                    self.panels.dualcore = Some(dc);
                }
                ApiEvent::DualCoreStatus(Err(e)) => {
                    self.panels.dualcore_error = Some(e);
                }
                ApiEvent::DualCoreProbe {
                    ok,
                    latency_ms,
                    message,
                } => {
                    self.panels.dualcore_probing = false;
                    self.show_toast(format!("{message} ({latency_ms}ms)"), ok);
                    self.api.fetch_dualcore_status();
                }
                ApiEvent::FederationPeers(Ok(fp)) => {
                    self.panels.fed_error = None;
                    self.panels.fed_peers = fp.peers;
                }
                ApiEvent::FederationPeers(Err(e)) => {
                    self.panels.fed_error = Some(e);
                }
                ApiEvent::FederationInbox { peer, result } => {
                    if peer == self.panels.fed_inbox_peer {
                        if let Ok(r) = result {
                            self.panels.fed_inbox = r.messages;
                        }
                    }
                }
                ApiEvent::FederationMessages(Ok(r)) => {
                    self.panels.fed_messages = r.messages;
                }
                ApiEvent::FederationMessages(Err(_)) => {}
                ApiEvent::FederationSend { ok, message } => {
                    self.panels.fed_sending = false;
                    if ok {
                        self.panels.fed_title.clear();
                        self.panels.fed_body.clear();
                        // 在 Live2D 舞台触发蝶讯响应
                        self.live2d_state.set_action(Live2DAction::Butterfly);
                    }
                    self.show_toast(message, ok);
                    self.api.fetch_federation_peers();
                    self.api.fetch_federation_messages();
                    self.api
                        .fetch_federation_inbox(self.panels.fed_inbox_peer.clone());
                }
                ev @ (ApiEvent::RerankerStatus { .. }
                | ApiEvent::RerankerInstall { .. }
                | ApiEvent::RerankerCancel(_)
                | ApiEvent::RerankerUninstall { .. }) => {
                    if let ApiEvent::RerankerStatus {
                        result: Ok(ref st), ..
                    } = ev
                    {
                        if let Some(ref hw) = st.hardware {
                            self.sync_hardware_from_reranker(hw);
                        }
                    }
                    let should_refresh = matches!(
                        ev,
                        ApiEvent::RerankerInstall { .. }
                            | ApiEvent::RerankerCancel(_)
                            | ApiEvent::RerankerUninstall { .. }
                    );
                    if let Some((msg, ok)) = self.setup_wizard.apply_api_event(&ev) {
                        self.show_toast(msg, ok);
                    }
                    if should_refresh {
                        self.api.fetch_reranker_status(false);
                    }
                }
                ApiEvent::EchoV3ObservatorySnapshot(res) => {
                    self.panels.echo_v3.loading = false;
                    match res {
                        Ok(v) => {
                            self.panels.echo_v3.snapshot = Some(v);
                            self.panels.echo_v3.last_error = None;
                        }
                        Err(e) => {
                            self.panels.echo_v3.last_error = Some(e);
                        }
                    }
                }
                ApiEvent::PulseReview(res) => {
                    self.panels.pulse_review.receive(res);
                }
                ApiEvent::EchoV3Recall(res) => {
                    self.panels.echo_v3.recall_busy = false;
                    self.panels.echo_v3.recall_result = None;
                    match res {
                        Ok(v) => {
                            self.panels.echo_v3.recall_result = Some(v);
                            self.panels.echo_v3.last_error = None;
                            self.api.fetch_echo_v3_observatory();
                        }
                        Err(e) => {
                            self.panels.echo_v3.last_error = Some(e);
                        }
                    }
                }
                ApiEvent::GenesisResearch(res) => self.panels.echo_v3.research.receive(res),
                ApiEvent::GenesisReport(res) => {
                    let lab = &mut self.panels.echo_v3;
                    lab.genesis_busy = false;
                    lab.genesis_message = match res {
                        Ok(mut v) if v["ok"] == true && v["report"].is_object() => {
                            lab.genesis_report = Some(v["report"].take());
                            None
                        }
                        Ok(v) if v["ok"] == true && v["report"].is_null() => {
                            lab.genesis_report = None;
                            Some("暂无实验报告，请先运行一次对照。".into())
                        }
                        Ok(v) => Some(v["error"].as_str().unwrap_or("报告格式异常").to_owned()),
                        Err(err) => Some(err),
                    };
                }
                ApiEvent::EchoV3Action(res) => {
                    self.panels.echo_v3.action_busy = false;
                    match res {
                        Ok(v) => {
                            let ok = v.get("ok").and_then(|b| b.as_bool()).unwrap_or(true);
                            let msg = if let Some(err) = v.get("error").and_then(|s| s.as_str()) {
                                err.to_string()
                            } else if v.get("promoted").and_then(|b| b.as_bool()) == Some(true) {
                                let delta = v
                                    .get("objectiveDelta")
                                    .and_then(|x| x.as_f64())
                                    .unwrap_or(0.0);
                                format!("Darwin-ECHO 进化晋级成功！Objective Δ=+{delta:.2}")
                            } else {
                                "ECHO v3 操作已生效".to_string()
                            };
                            self.panels.echo_v3.action_message = Some(msg.clone());
                            self.show_toast(msg, ok);
                            self.api.fetch_echo_v3_observatory();
                        }
                        Err(e) => {
                            self.panels.echo_v3.last_error = Some(e.clone());
                            self.show_toast(format!("ECHO v3 操作失败：{e}"), false);
                        }
                    }
                }
                ApiEvent::EchoV31Overview(res) => {
                    self.panels.echo_v3.v31_loading = false;
                    match res {
                        Ok(ov) => {
                            if ov.ok {
                                self.panels.echo_v3.v31_error = None;
                            } else if let Some(err) = ov.error.clone() {
                                self.panels.echo_v3.v31_error = Some(err);
                            }
                            self.panels.echo_v3.v31_overview = Some(ov);
                        }
                        Err(e) => {
                            self.panels.echo_v3.v31_error = Some(e);
                        }
                    }
                }
                ApiEvent::EchoV31HygieneScan(res) => {
                    self.panels.echo_v3.v31_busy = false;
                    match res {
                        Ok(scan) => {
                            if scan.ok {
                                self.panels.echo_v3.v31_scan_samples = scan.samples.clone();
                                let hits = scan.findings.injection
                                    + scan.findings.secondhand_transcript
                                    + scan.findings.duplicate_mo;
                                let msg = format!(
                                    "脏库扫描完成：扫描 {} 行，检出疑似污染 {} 条",
                                    scan.scanned_rows, hits
                                );
                                self.panels.echo_v3.v31_message = Some(msg.clone());
                                self.panels.echo_v3.v31_error = None;
                                self.show_toast(msg, true);
                                self.panels.echo_v3.v31_loading = true;
                                self.api.fetch_echo_v31_overview();
                            } else {
                                let err = scan.error.unwrap_or_else(|| "扫描脏库失败".to_string());
                                self.panels.echo_v3.v31_error = Some(err.clone());
                                self.show_toast(format!("脏库扫描失败：{err}"), false);
                            }
                        }
                        Err(e) => {
                            self.panels.echo_v3.v31_error = Some(e.clone());
                            self.show_toast(format!("脏库扫描失败：{e}"), false);
                        }
                    }
                }
                ApiEvent::EchoV31HygienePurify(res) => {
                    self.panels.echo_v3.v31_busy = false;
                    match res {
                        Ok(pur) => {
                            if pur.ok {
                                let msg = format!(
                                    "可逆自净完成：新增隔离 {} 条，降权 {} 条（当前总隔离 {} 条）",
                                    pur.quarantined_added, pur.demoted_count, pur.total_quarantined
                                );
                                self.panels.echo_v3.v31_message = Some(msg.clone());
                                self.panels.echo_v3.v31_error = None;
                                self.show_toast(msg, true);
                                self.panels.echo_v3.v31_loading = true;
                                self.api.fetch_echo_v31_overview();
                            } else {
                                let err = pur.error.unwrap_or_else(|| "可逆自净失败".to_string());
                                self.panels.echo_v3.v31_error = Some(err.clone());
                                self.show_toast(format!("可逆自净失败：{err}"), false);
                            }
                        }
                        Err(e) => {
                            self.panels.echo_v3.v31_error = Some(e.clone());
                            self.show_toast(format!("可逆自净失败：{e}"), false);
                        }
                    }
                }
                ApiEvent::EchoV31HygieneRestore(res) => {
                    self.panels.echo_v3.v31_busy = false;
                    match res {
                        Ok(rst) => {
                            if rst.ok {
                                self.panels.echo_v3.v31_scan_samples.clear();
                                let msg = format!(
                                    "已恢复隔离条目 {} 条（剩余隔离 {} 条）",
                                    rst.restored_count, rst.total_quarantined
                                );
                                self.panels.echo_v3.v31_message = Some(msg.clone());
                                self.panels.echo_v3.v31_error = None;
                                self.show_toast(msg, true);
                                self.panels.echo_v3.v31_loading = true;
                                self.api.fetch_echo_v31_overview();
                            } else {
                                let err = rst.error.unwrap_or_else(|| "恢复隔离失败".to_string());
                                self.panels.echo_v3.v31_error = Some(err.clone());
                                self.show_toast(format!("恢复隔离失败：{err}"), false);
                            }
                        }
                        Err(e) => {
                            self.panels.echo_v3.v31_error = Some(e.clone());
                            self.show_toast(format!("恢复隔离失败：{e}"), false);
                        }
                    }
                }
                ApiEvent::EchoV31SetCondition(res) => {
                    self.panels.echo_v3.v31_busy = false;
                    match res {
                        Ok(cond) => {
                            if cond.ok {
                                let mo_id = cond.item.as_ref().map(|i| i.mo_id).unwrap_or(0);
                                self.panels.echo_v3.v31_cond_mo_id.clear();
                                self.panels.echo_v3.v31_cond_not_applicable.clear();
                                self.panels.echo_v3.v31_cond_note.clear();
                                let msg = format!("已为 moId #{mo_id} 挂载负路由条件");
                                self.panels.echo_v3.v31_message = Some(msg.clone());
                                self.panels.echo_v3.v31_error = None;
                                self.show_toast(msg, true);
                                self.panels.echo_v3.v31_loading = true;
                                self.api.fetch_echo_v31_overview();
                            } else {
                                let err =
                                    cond.error.unwrap_or_else(|| "挂载负路由失败".to_string());
                                self.panels.echo_v3.v31_error = Some(err.clone());
                                self.show_toast(format!("挂载负路由失败：{err}"), false);
                            }
                        }
                        Err(e) => {
                            self.panels.echo_v3.v31_error = Some(e.clone());
                            self.show_toast(format!("挂载负路由失败：{e}"), false);
                        }
                    }
                }
                ApiEvent::EchoV31ResolveBlindspot { topic, result } => {
                    self.panels.echo_v3.v31_busy = false;
                    match result {
                        Ok(resp) => {
                            if resp.ok && resp.is_resolved() {
                                let msg = format!("已将盲区「{topic}」标记为已补齐");
                                self.panels.echo_v3.v31_message = Some(msg.clone());
                                self.panels.echo_v3.v31_error = None;
                                self.show_toast(msg, true);
                                self.panels.echo_v3.v31_loading = true;
                                self.api.fetch_echo_v31_overview();
                            } else {
                                let err = resp.error.unwrap_or_else(|| "标记盲区失败".to_string());
                                self.panels.echo_v3.v31_error = Some(err.clone());
                                self.show_toast(format!("标记盲区失败：{err}"), false);
                            }
                        }
                        Err(e) => {
                            self.panels.echo_v3.v31_error = Some(e.clone());
                            self.show_toast(format!("标记盲区失败：{e}"), false);
                        }
                    }
                }
                ApiEvent::EchoEmbedderStatus(res) => {
                    self.panels.echo_v3.embedder_loading = false;
                    if let Some((msg, ok)) = self
                        .setup_wizard
                        .apply_api_event(&ApiEvent::EchoEmbedderStatus(res.clone()))
                    {
                        self.show_toast(msg, ok);
                    }
                    match res {
                        Ok(st) => {
                            if st.ok {
                                self.panels.echo_v3.embedder_error = None;
                            } else if let Some(err) = st.error.clone() {
                                self.panels.echo_v3.embedder_error = Some(err);
                            }
                            if st.download.state.eq_ignore_ascii_case("downloading")
                                || st.build_job.running
                            {
                                self.panels.echo_v3.last_embedder_poll = Instant::now();
                            }
                            self.panels.echo_v3.embedder_status = Some(st);
                        }
                        Err(e) => {
                            self.panels.echo_v3.embedder_error = Some(e);
                        }
                    }
                }
                ApiEvent::EchoEmbedderInstall {
                    tier,
                    use_mirror,
                    result,
                } => {
                    self.panels.echo_v3.embedder_busy = false;
                    if let Some((msg, ok)) =
                        self.setup_wizard
                            .apply_api_event(&ApiEvent::EchoEmbedderInstall {
                                tier: tier.clone(),
                                use_mirror,
                                result: result.clone(),
                            })
                    {
                        self.panels.echo_v3.embedder_message = Some(msg.clone());
                        if ok {
                            self.panels.echo_v3.embedder_error = None;
                        } else {
                            self.panels.echo_v3.embedder_error = Some(msg.clone());
                        }
                        self.show_toast(msg, ok);
                    }
                    if let Ok(ref r) = result {
                        if r.ok {
                            if let (Some(st), Some(dl)) = (
                                self.panels.echo_v3.embedder_status.as_mut(),
                                r.download.as_ref(),
                            ) {
                                st.download = dl.clone();
                            }
                            self.panels.echo_v3.last_embedder_poll = Instant::now();
                            self.api.fetch_echo_embedder_status();
                        }
                    }
                }
                ApiEvent::EchoEmbedderActivate { tier, result } => {
                    self.panels.echo_v3.embedder_busy = false;
                    match result {
                        Ok(resp) if resp.ok => {
                            let active = resp.active_tier.as_deref().unwrap_or(tier.as_str());
                            let eff = resp.effective_search_tier.as_deref().unwrap_or(active);
                            let suffix = if resp.build_started {
                                "，后台已自动开始增量建窗"
                            } else {
                                ""
                            };
                            let msg =
                                format!("已切换向量底座至 {active}（实际热检索: {eff}）{suffix}");
                            self.panels.echo_v3.embedder_message = Some(msg.clone());
                            self.panels.echo_v3.embedder_error = None;
                            self.show_toast(msg, true);
                            self.panels.echo_v3.embedder_loading = true;
                            self.api.fetch_echo_embedder_status();
                        }
                        Ok(resp) => {
                            let err = resp
                                .error
                                .unwrap_or_else(|| format!("切换向量底座 {tier} 失败"));
                            self.panels.echo_v3.embedder_error = Some(err.clone());
                            self.show_toast(format!("切换向量底座失败：{err}"), false);
                        }
                        Err(e) => {
                            self.panels.echo_v3.embedder_error = Some(e.clone());
                            self.show_toast(format!("切换向量底座失败：{e}"), false);
                        }
                    }
                }
                ApiEvent::EchoEmbedderBuildWindows { tier, result } => {
                    self.panels.echo_v3.embedder_busy = false;
                    match result {
                        Ok(resp) if resp.ok => {
                            let msg = resp
                                .message
                                .unwrap_or_else(|| format!("已启动 {tier} 后台增量建窗任务"));
                            self.panels.echo_v3.embedder_message = Some(msg.clone());
                            self.panels.echo_v3.embedder_error = None;
                            self.panels.echo_v3.last_embedder_poll = Instant::now();
                            self.show_toast(msg, true);
                            self.api.fetch_echo_embedder_status();
                        }
                        Ok(resp) => {
                            let err = resp
                                .error
                                .unwrap_or_else(|| format!("启动 {tier} 后台增量建窗失败"));
                            self.panels.echo_v3.embedder_error = Some(err.clone());
                            self.show_toast(format!("启动增量建窗失败：{err}"), false);
                        }
                        Err(e) => {
                            self.panels.echo_v3.embedder_error = Some(e.clone());
                            self.show_toast(format!("启动增量建窗失败：{e}"), false);
                        }
                    }
                }
                ApiEvent::EchoV4Governance(res) => {
                    self.panels.echo_v3.v4_gov_loading = false;
                    match res {
                        Ok(bundle) => {
                            if bundle.errors.is_empty() {
                                self.panels.echo_v3.v4_gov_error = None;
                            } else {
                                self.panels.echo_v3.v4_gov_error = Some(bundle.errors.join(" · "));
                            }
                            self.panels.echo_v3.v4_governance = Some(bundle);
                        }
                        Err(e) => {
                            self.panels.echo_v3.v4_gov_error = Some(e);
                        }
                    }
                }
                ApiEvent::EchoVaultRollback { version_id, result } => {
                    self.panels.echo_v3.v4_vault_busy = false;
                    match result {
                        Ok(resp) if resp.ok => {
                            let target = resp
                                .active_version_id
                                .as_deref()
                                .unwrap_or(version_id.as_str());
                            let epoch_note = resp
                                .activation_epoch
                                .map(|e| format!(" · Epoch #{e}"))
                                .unwrap_or_default();
                            let msg = format!("GeneVault 已回滚至版本 {target}{epoch_note}");
                            self.panels.echo_v3.v4_vault_message = Some(msg.clone());
                            self.panels.echo_v3.v4_gov_error = None;
                            self.show_toast(msg, true);
                            self.panels.echo_v3.v4_gov_loading = true;
                            self.api.fetch_echo_v4_governance();
                        }
                        Ok(resp) => {
                            let err = resp
                                .error
                                .or(resp.reason)
                                .unwrap_or_else(|| format!("回滚版本 {version_id} 失败"));
                            self.panels.echo_v3.v4_gov_error = Some(err.clone());
                            self.show_toast(format!("GeneVault 回滚失败：{err}"), false);
                        }
                        Err(e) => {
                            self.panels.echo_v3.v4_gov_error = Some(e.clone());
                            self.show_toast(format!("GeneVault 回滚失败：{e}"), false);
                        }
                    }
                }
                ApiEvent::CodexOverview(res) => {
                    self.panels.codex_deck.loaded = true;
                    match res {
                        Ok(ov) => {
                            self.panels.codex_deck.error = ov.error.clone();
                            if self.panels.codex_deck.selected_agent_id.is_none() {
                                if let Some(first) = ov
                                    .agents
                                    .iter()
                                    .find(|a| a.is_running())
                                    .or_else(|| ov.agents.first())
                                {
                                    self.panels.codex_deck.selected_agent_id =
                                        Some(first.id.clone());
                                }
                            }
                            self.panels.codex_deck.overview = Some(ov);
                        }
                        Err(e) => {
                            self.panels.codex_deck.error = Some(e);
                        }
                    }
                }
                ApiEvent::CodexAction { op, result } => {
                    self.panels.codex_deck.busy = false;
                    match result {
                        Ok(resp) if resp.ok => {
                            self.panels.codex_deck.error = None;
                            let next_pipeline_id = resp
                                .pipeline_id
                                .as_deref()
                                .filter(|s| !s.trim().is_empty())
                                .or_else(|| {
                                    resp.pipeline
                                        .as_ref()
                                        .map(|p| p.id.as_str())
                                        .filter(|s| !s.trim().is_empty())
                                });
                            let next_agent_id = resp
                                .agent_id
                                .as_deref()
                                .filter(|s| !s.trim().is_empty())
                                .or_else(|| {
                                    resp.agent
                                        .as_ref()
                                        .map(|a| a.id.as_str())
                                        .filter(|s| !s.trim().is_empty())
                                });
                            if let Some(cid) = resp
                                .council_id
                                .as_deref()
                                .filter(|s| !s.trim().is_empty())
                            {
                                self.panels.team_active_room =
                                    TeamRoomId::CodexCouncil(cid.to_string());
                            } else if let Some(pid) = next_pipeline_id {
                                self.panels.team_active_room =
                                    TeamRoomId::CodexPipeline(pid.to_string());
                            } else if let Some(aid) = next_agent_id {
                                self.panels.codex_deck.selected_agent_id = Some(aid.to_string());
                                if matches!(op.as_str(), "spawn" | "resume") {
                                    self.panels.team_active_room =
                                        TeamRoomId::CodexAgent(aid.to_string());
                                }
                            }
                            let default_msg = match op.as_str() {
                                "pool_update" => "已切换 Codex 三池路由模式",
                                "pool_clear_cooldown" => "已清除官方池冷却状态",
                                "spawn" => "已派发 Codex 专家入群",
                                "council" => "已拉起红蓝对抗议会",
                                "pipeline" => "已启动串联接力流水线",
                                "steer" => "已向 Codex 专家发送追问指令",
                                "switch_provider" => "已跨池热切算力池",
                                "stop" => "已停止 Codex 专家",
                                "clear" => "已清理结束的 Codex 专家记录",
                                "resume" => "已打捞并续跑历史 Codex 会话",
                                _ => "Codex 操作已执行",
                            };
                            let msg = resp
                                .message
                                .filter(|s| !s.trim().is_empty())
                                .unwrap_or_else(|| default_msg.to_string());
                            self.show_toast(msg, true);
                            self.api.fetch_codex_overview();
                            self.api.fetch_team_overview();
                            self.api.fetch_team_instances(
                                self.panels.team_filter.as_param().map(str::to_string),
                            );
                        }
                        Ok(resp) => {
                            let err = resp
                                .error
                                .or(resp.message)
                                .unwrap_or_else(|| format!("Codex 操作 ({op}) 未生效"));
                            self.panels.codex_deck.error = Some(err.clone());
                            self.show_toast(err, false);
                        }
                        Err(e) => {
                            self.panels.codex_deck.error = Some(e.clone());
                            self.show_toast(format!("Codex 操作 ({op}) 失败：{e}"), false);
                        }
                    }
                }
                ApiEvent::CodexDiff {
                    agent_id,
                    file,
                    result,
                } => {
                    self.panels.codex_deck.diff_loading = false;
                    match result {
                        Ok(resp) => {
                            self.panels.codex_deck.diff_agent_id = Some(agent_id);
                            if file.is_some() {
                                self.panels.codex_deck.diff_file_content = Some(resp);
                            } else {
                                self.panels.codex_deck.diff_summary = Some(resp);
                            }
                        }
                        Err(e) => {
                            self.show_toast(format!("加载源码 Diff 失败：{e}"), false);
                        }
                    }
                }
                ApiEvent::CodexSessions(res) => {
                    self.panels.codex_deck.sessions_loading = false;
                    match res {
                        Ok(resp) => {
                            self.panels.codex_deck.sessions = resp.sessions;
                            if let Some(err) = resp.error {
                                self.show_toast(format!("扫描历史会话提示：{err}"), false);
                            }
                        }
                        Err(e) => {
                            self.show_toast(format!("扫描历史 Codex 会话失败：{e}"), false);
                        }
                    }
                }
                ApiEvent::CodexReport(res) => match res {
                    Ok(resp) if resp.ok => {
                        let md = resp.effective_markdown().trim();
                        if md.is_empty() {
                            self.show_toast("当前暂无可导出的 Codex 战报内容", false);
                        } else {
                            ctx.copy_text(md.to_string());
                            self.show_toast("已复制 Codex 专家台 Markdown 战报至剪贴板", true);
                        }
                    }
                    Ok(resp) => {
                        let err = resp
                            .error
                            .unwrap_or_else(|| "导出 Codex 战报失败".to_string());
                        self.show_toast(err, false);
                    }
                    Err(e) => {
                        self.show_toast(format!("导出 Codex 战报失败：{e}"), false);
                    }
                },
                ApiEvent::SoulTeamSpawned(res) => {
                    self.panels.codex_deck.busy = false;
                    self.panels.team_action_busy = false;
                    match res {
                        Ok(resp) if resp.ok => {
                            self.panels.codex_deck.error = None;
                            self.panels.team_error = None;
                            let sid = resp.swarm_id.trim().to_string();
                            if !sid.is_empty() {
                                self.panels.team_active_room = TeamRoomId::Swarm(sid.clone());
                                self.panels.team_selected = Some(("swarm".to_string(), sid.clone()));
                                self.panels.team_steer_target = None;
                                self.panels.codex_deck.swarm_steer_codex_id = None;
                                self.panels.codex_deck.spawn_target_swarm_id = Some(sid.clone());
                                self.api.fetch_team_detail("swarm".to_string(), sid);
                            }
                            self.api.fetch_team_overview();
                            self.api.fetch_team_instances(
                                self.panels.team_filter.as_param().map(str::to_string),
                            );
                            let toast = resp
                                .message
                                .filter(|s| !s.trim().is_empty())
                                .unwrap_or_else(|| {
                                    if resp.member_name.trim().is_empty() {
                                        "已唤起 Soul 本体会话专家入群".to_string()
                                    } else {
                                        format!(
                                            "已唤起 Soul 本体会话专家 {} 入群",
                                            resp.member_name.trim()
                                        )
                                    }
                                });
                            self.show_toast(toast, true);
                        }
                        Ok(resp) => {
                            let err = resp
                                .error
                                .or(resp.message)
                                .unwrap_or_else(|| "唤起 Soul 本体会话专家失败".to_string());
                            self.panels.codex_deck.error = Some(err.clone());
                            self.show_toast(err, false);
                        }
                        Err(e) => {
                            self.panels.codex_deck.error = Some(e.clone());
                            self.show_toast(format!("唤起 Soul 本体会话专家失败：{e}"), false);
                        }
                    }
                }
                ApiEvent::DualBatchSpawned(res) => {
                    self.panels.codex_deck.busy = false;
                    self.panels.team_action_busy = false;
                    match res {
                        Ok(resp) if resp.ok => {
                            self.panels.codex_deck.error = None;
                            self.panels.team_error = None;
                            let sid = resp.swarm_id.trim().to_string();
                            if !sid.is_empty() {
                                self.panels.team_active_room = TeamRoomId::Swarm(sid.clone());
                                self.panels.team_selected = Some(("swarm".to_string(), sid.clone()));
                                self.panels.team_steer_target = None;
                                self.panels.codex_deck.swarm_steer_codex_id = None;
                                self.panels.codex_deck.spawn_target_swarm_id = Some(sid.clone());
                                self.api.fetch_team_detail("swarm".to_string(), sid);
                            }
                            self.api.fetch_team_overview();
                            self.api.fetch_codex_overview();
                            self.api.fetch_team_instances(
                                self.panels.team_filter.as_param().map(str::to_string),
                            );
                            let base_toast = if !resp.message.trim().is_empty() {
                                resp.message.trim().to_string()
                            } else {
                                format!(
                                    "已同时拉起 CLI ({}) + Soul ({}) 两批专家入群",
                                    resp.cli_count, resp.soul_count
                                )
                            };
                            let toast = if resp.errors.is_empty() {
                                base_toast
                            } else {
                                format!(
                                    "{base_toast}（部分失败 {}: {}）",
                                    resp.errors.len(),
                                    resp.errors[0]
                                )
                            };
                            self.show_toast(toast, true);
                        }
                        Ok(resp) => {
                            let err = resp
                                .error
                                .as_deref()
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .map(str::to_string)
                                .or_else(|| {
                                    if resp.errors.is_empty() {
                                        None
                                    } else {
                                        Some(resp.errors.join("; "))
                                    }
                                })
                                .or_else(|| {
                                    let m = resp.message.trim();
                                    if m.is_empty() {
                                        None
                                    } else {
                                        Some(m.to_string())
                                    }
                                })
                                .unwrap_or_else(|| "双引擎并发拉起专家失败".to_string());
                            self.panels.codex_deck.error = Some(err.clone());
                            self.show_toast(err, false);
                        }
                        Err(e) => {
                            self.panels.codex_deck.error = Some(e.clone());
                            self.show_toast(format!("双引擎并发拉起专家失败：{e}"), false);
                        }
                    }
                }
            }
        }

        // ── 全量扩展事件泵（真 SSE 对话 / 事件与 Aurabot / 设置与向导 / ECHO / Vital / Live2D） ──
        for ev in self.api.drain_ext_events() {
            let stream_event_ok = matches!(
                &ev,
                ApiExtEvent::TurnStream(te)
                    | ApiExtEvent::TurnStreamSession { event: te, .. }
                    if !matches!(te, TurnStreamEvent::Error { .. })
            );
            let ext_api_success = stream_event_ok
                || matches!(
                    &ev,
                    ApiExtEvent::SetupStatus(Ok(_))
                        | ApiExtEvent::Avatars(Ok(_))
                        | ApiExtEvent::AvatarSelected(Ok(_))
                        | ApiExtEvent::Sessions(Ok(_))
                        | ApiExtEvent::SessionsArchived(Ok(_))
                        | ApiExtEvent::SessionCreated(Ok(_))
                        | ApiExtEvent::HarnessEngine { result: Ok(_), .. }
                        | ApiExtEvent::GraphTopology(Ok(_))
                        | ApiExtEvent::GraphEnrich(Ok(_))
                        | ApiExtEvent::HmmCandidates(Ok(_))
                        | ApiExtEvent::StorageHealth(Ok(_))
                        | ApiExtEvent::DejaVuStatus(Ok(_))
                        | ApiExtEvent::DejaVuCards(Ok(_))
                        | ApiExtEvent::DejaVuRecall(Ok(_))
                        | ApiExtEvent::CommitteeOverview(Ok(_))
                        | ApiExtEvent::SwarmOverview(Ok(_))
                        | ApiExtEvent::CognitiveOverview(Ok(_))
                        | ApiExtEvent::CognitiveQuery(Ok(_))
                        | ApiExtEvent::ThemesCatalog(Ok(_))
                        | ApiExtEvent::EchoLastTurnReceipt(Ok(_))
                        | ApiExtEvent::EchoTopicCard(Ok(_))
                        | ApiExtEvent::ChatRoomsList(Ok(_))
                        | ApiExtEvent::ChatRoomDetail(Ok(_))
                        | ApiExtEvent::ThemeSynced {
                            result: Ok(_), ..
                        }
                );
            if ext_api_success {
                let transition = self.recovery.on_any_api_success();
                self.online = self.recovery.is_online();
                if let HealthTransition::BecameOnline { cold_start } = transition {
                    self.refresh_active_page(true);
                    self.show_toast(reconnect_toast_text(cold_start), true);
                    ctx.request_repaint();
                }
            }
            // 收到活跃 SSE 流式 chunk 说明本机 Core 正在输出，立即归零健康滞回失败计数
            if matches!(
                ev,
                ApiExtEvent::TurnStream(ref te) | ApiExtEvent::TurnStreamSession { event: ref te, .. }
                    if !matches!(te, TurnStreamEvent::Error { .. })
            ) {
                self.recovery.on_active_stream_activity();
            }
            if let Some((msg, ok)) = self.chat.apply_ext_event(&ev) {
                self.show_toast(msg, ok);
            }
            if let Some((msg, ok)) = self.events.apply_ext_event(&ev) {
                self.show_toast(msg, ok);
            }
            if let Some((msg, ok)) = self.settings.apply_ext_event(&ev) {
                self.show_toast(msg, ok);
            }
            if let Some((msg, ok)) = self.panels.apply_ext_event(&ev) {
                self.show_toast(msg, ok);
            }
            self.setup_wizard.apply_ext_event(&ev);

            match ev {
                ApiExtEvent::SetupStatus(Ok(st)) => {
                    self.latest_setup_status = Some(st);
                    self.maybe_auto_open_setup_wizard();
                }
                ApiExtEvent::Avatars(Ok(resp)) => {
                    self.live2d_state.apply_avatars_list(&resp);
                    if !self.initial_avatar_synced {
                        self.initial_avatar_synced = true;
                        let aid = resp.active_id.trim();
                        if !aid.is_empty()
                            && !matches!(aid, "default" | "yanqing-obsidian" | "deepseek-whale")
                        {
                            self.reload_avatar_textures_from_response(&resp);
                        }
                    }
                }
                ApiExtEvent::AvatarSelected(Ok(resp)) => {
                    self.live2d_state.apply_avatars_list(&resp);
                    if resp.ok {
                        let aid = resp.active_id.trim();
                        if aid == "yanqing-obsidian" {
                            self.apply_and_persist_theme(ctx, ThemeId::AstralLiquidGlass);
                        } else if aid == "deepseek-whale" {
                            self.apply_and_persist_theme(ctx, ThemeId::DeepSeekWhale);
                        } else {
                            self.reload_avatar_textures_from_response(&resp);
                        }
                        self.live2d_state.set_action(Live2DAction::Happy);
                    }
                }
                ApiExtEvent::TurnStream(TurnStreamEvent::End { .. })
                | ApiExtEvent::TurnStreamSession {
                    event: TurnStreamEvent::End { .. },
                    ..
                } => {
                    self.api.fetch_echo_last_turn_receipt();
                }
                ApiExtEvent::TurnStream(TurnStreamEvent::HmmPush { ptr, snippet, .. })
                | ApiExtEvent::TurnStreamSession {
                    event: TurnStreamEvent::HmmPush { ptr, snippet, .. },
                    ..
                } => {
                    let clean_ptr = ptr.trim().to_string();
                    let summary = if snippet.trim().is_empty() {
                        clean_ptr.clone()
                    } else {
                        snippet
                    };
                    self.live2d_state.trigger_proactive_memory(
                        "对话图脉冲线索",
                        summary,
                        if clean_ptr.is_empty() {
                            None
                        } else {
                            Some(clean_ptr)
                        },
                    );
                }
                ApiExtEvent::ConfigSaved(Ok(ref save)) if save.ok => {
                    self.api.fetch_health();
                    self.api.fetch_llm_providers();
                    self.api.fetch_models();
                }
                ApiExtEvent::CustomProviderSaved(Ok(ref v))
                | ApiExtEvent::ProviderModelsSaved(Ok(ref v))
                    if v.get("ok").and_then(|x| x.as_bool()) == Some(true) =>
                {
                    self.settings.flush_pending_requests(&self.api);
                    self.api.fetch_llm_providers();
                    self.api.fetch_models();
                    if !self.settings.selected_provider.trim().is_empty() {
                        self.api
                            .fetch_llm_models(Some(self.settings.selected_provider.clone()));
                    }
                }
                ApiExtEvent::SessionArchived {
                    result: Ok(ref v), ..
                }
                | ApiExtEvent::SessionRestored {
                    result: Ok(ref v), ..
                }
                | ApiExtEvent::SessionDeleted {
                    result: Ok(ref v), ..
                }
                | ApiExtEvent::SessionUpdated {
                    result: Ok(ref v), ..
                } if v.get("ok").and_then(|x| x.as_bool()) == Some(true) => {
                    self.api.fetch_sessions();
                    if self.chat.show_archived {
                        self.api.fetch_archived_sessions();
                    }
                }
                ApiExtEvent::LlmProviders(Ok(_)) => {
                    self.settings.flush_pending_requests(&self.api);
                }
                ApiExtEvent::DevEcosystem { .. } => {
                    self.settings.flush_pending_requests(&self.api);
                }
                ApiExtEvent::QqConnect(Ok(ref r)) if r.ok => {
                    self.events.flush_pending_refresh(&self.api);
                }
                ApiExtEvent::AurabotRustConfigSaved(Ok(_))
                | ApiExtEvent::AurabotRustPersonaSaved(Ok(_))
                | ApiExtEvent::AurabotAction { .. } => {
                    self.events.flush_pending_refresh(&self.api);
                }
                ApiExtEvent::SetupSaved(Ok(ref s)) if s.ok => {
                    self.api.fetch_health();
                }
                ApiExtEvent::SetupCompleted(Ok(ref s)) if s.ok => {
                    self.api.fetch_health();
                }
                ApiExtEvent::FederationDeliver(Ok(ref v)) if v.ok => {
                    self.live2d_state.set_action(Live2DAction::Butterfly);
                    self.api.fetch_federation_messages();
                }
                ApiExtEvent::WakerDecided {
                    result: Ok(ref r), ..
                } if r.ok => {
                    self.api.fetch_waker();
                }
                ApiExtEvent::QuestionAnswered {
                    result: Ok(ref r), ..
                } if r.ok => {
                    self.api.fetch_questions();
                }
                ApiExtEvent::McpHubAction {
                    result: Ok(ref r), ..
                } if r.ok => {
                    self.api.fetch_mcp_hub_status();
                }
                ApiExtEvent::DejaVuAction {
                    result: Ok(ref r), ..
                } if r.ok => {
                    self.api.fetch_dejavu_status();
                    self.api.fetch_dejavu_cards();
                    self.api.fetch_dejavu_continuity_status();
                    self.api.fetch_dejavu_seeds();
                    self.api.fetch_dejavu_events(80);
                }
                ApiExtEvent::TeamSteered {
                    kind,
                    id,
                    result: Ok(ref r),
                }
                | ApiExtEvent::TeamKilled {
                    kind,
                    id,
                    result: Ok(ref r),
                } if r.ok => {
                    let should_refresh_codex = kind.eq_ignore_ascii_case("swarm")
                        || matches!(self.panels.team_active_room, TeamRoomId::Swarm(_))
                        || self
                            .panels
                            .team_detail
                            .as_ref()
                            .is_some_and(|d| !d.linked_codex_agents.is_empty());
                    self.api.fetch_team_overview();
                    self.api.fetch_team_instances(
                        self.panels.team_filter.as_param().map(str::to_string),
                    );
                    self.api.fetch_team_detail(kind, id);
                    if should_refresh_codex {
                        self.api.fetch_codex_overview();
                    }
                }
                ApiExtEvent::CognitiveFeedback(Ok(ref r)) if r.ok => {
                    self.api.fetch_cognitive_overview(None);
                    self.api.fetch_cognitive_timeline(
                        None,
                        self.panels.cognitive_timeline_source.clone(),
                        50,
                    );
                }
                ApiExtEvent::Live2dConfigLoaded(Ok(resp)) => {
                    if resp.ok {
                        if let Some(ref cfg) = resp.config {
                            self.apply_remote_live2d_config(cfg);
                        }
                    }
                }
                ApiExtEvent::Live2dConfigSaved(Ok(resp)) => {
                    if resp.ok {
                        if let Some(ref cfg) = resp.config {
                            self.apply_remote_live2d_config(cfg);
                        }
                    } else {
                        // 若写入冲突（如 expectedRevision 过期），立即重新拉取最新权威配置
                        self.api.fetch_live2d_config();
                    }
                }
                ApiExtEvent::ThemesCatalog(res) => {
                    if let Ok(cat) = res {
                        if cat.ok {
                            let active_id = cat.state.as_ref().map(|s| s.active_theme_id.as_str());
                            self.theme_center
                                .update_remote_themes_from_values(&cat.themes, active_id);

                            // Wave 9 P1-16/P1-17：记录最新已知 revision 并缓存全部主题条目的真实 snapshot DTO
                            let mut snapshot_dto_opt = cat.snapshot.as_ref().and_then(|v| {
                                serde_json::from_value::<theme_runtime_v11::ThemeSnapshotRemoteDto>(
                                    v.clone(),
                                )
                                .ok()
                            });
                            let max_rev = cat
                                .revision
                                .max(cat.state.as_ref().map_or(0, |s| s.revision))
                                .max(snapshot_dto_opt.as_ref().map_or(0, |d| d.revision));
                            self.remote_theme_known_revision = Some(max_rev);
                            if let Some(dto) = snapshot_dto_opt.as_mut() {
                                if dto.revision == 0 && max_rev > 0 {
                                    dto.revision = max_rev;
                                }
                            }
                            for raw_entry in &cat.themes {
                                if let Some(tid) = raw_entry
                                    .get("id")
                                    .and_then(|v| v.as_str())
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty())
                                {
                                    if let Some(entry_dto) =
                                        extract_snapshot_dto_from_catalog_entry(tid, raw_entry)
                                    {
                                        self.remote_theme_snapshots
                                            .insert(tid.to_string(), entry_dto);
                                    } else if catalog_entry_audit_rejected(raw_entry) {
                                        self.remote_theme_snapshots.remove(tid);
                                    }
                                }
                            }
                            if let Some(ref dto) = snapshot_dto_opt {
                                let top_rejected = cat
                                    .snapshot
                                    .as_ref()
                                    .is_some_and(catalog_entry_audit_rejected);
                                if !top_rejected {
                                    self.remote_theme_snapshots
                                        .insert(dto.active_theme_id.clone(), dto.clone());
                                }
                            }

                            // Desktop <-> Web 双向热同步（Wave 9 P1-16/P1-17/P1-19）：
                            // 优先消费 `cat.snapshot`（`ThemeSnapshotRemoteDto`），按 `(revision, effective_digest)` 变化触发热应用，
                            // 确保同 ID 更新资产立即热刷新且绝不用本地默认值覆写 manifest。
                            if self.pending_core_theme_intent.is_some() {
                                let backoff_active = self
                                    .core_theme_sync_next_retry_at
                                    .is_some_and(|next_at| Instant::now() < next_at);
                                if !backoff_active {
                                    self.theme_center.remote_sync_status = Some((
                                        "本地已保存主题等待同步到 Core".to_string(),
                                        false,
                                    ));
                                    self.send_pending_core_theme_sync();
                                }
                            } else if !self.theme_center.is_previewing()
                                && !is_core_theme_revision_stale(
                                    self.confirmed_core_theme_revision,
                                    max_rev,
                                )
                            {
                                self.confirm_core_theme_revision(max_rev);
                                if let Some(dto) = snapshot_dto_opt {
                                    let rev_digest = (dto.revision, dto.effective_digest());
                                    if self.last_remote_theme_rev_digest.as_ref()
                                        != Some(&rev_digest)
                                    {
                                        if let Some(ref ts) = dto.updated_at {
                                            if !ts.trim().is_empty() {
                                                self.last_remote_theme_updated_at =
                                                    Some(ts.trim().to_string());
                                            }
                                        }
                                        if self
                                            .apply_remote_theme_snapshot_dto(ctx, &dto, None, true)
                                        {
                                            self.theme_center.remote_sync_status = Some((
                                                "已从 Core 热同步动态主题".to_string(),
                                                true,
                                            ));
                                        }
                                    }
                                } else if let Some(ref remote_state) = cat.state {
                                    let remote_id = remote_state.active_theme_id.trim();
                                    let rev = remote_state.revision.max(cat.revision);
                                    let dig = remote_state
                                        .digest
                                        .clone()
                                        .or_else(|| cat.digest.clone())
                                        .or_else(|| remote_state.updated_at.clone())
                                        .unwrap_or_default();
                                    let rev_digest = (rev, format!("{remote_id}:{dig}"));
                                    let changed = !remote_id.is_empty()
                                        && self.last_remote_theme_rev_digest.as_ref()
                                            != Some(&rev_digest);
                                    if changed {
                                        self.last_remote_theme_rev_digest = Some(rev_digest);
                                        if let Some(ts) = remote_state
                                            .updated_at
                                            .as_deref()
                                            .map(str::trim)
                                            .filter(|s| !s.is_empty())
                                        {
                                            self.last_remote_theme_updated_at =
                                                Some(ts.to_string());
                                        }
                                        let is_custom_v11 =
                                            theme_runtime_v11::ThemeKey::parse(remote_id)
                                                .map(|k| k.is_custom())
                                                .unwrap_or(false);
                                        if is_custom_v11 {
                                            let dto_opt = self
                                                .remote_theme_snapshots
                                                .get(remote_id)
                                                .cloned()
                                                .or_else(|| {
                                                    cat.active_theme.as_ref().and_then(|mf| {
                                                        extract_snapshot_dto_from_catalog_entry(
                                                            remote_id, mf,
                                                        )
                                                    })
                                                });
                                            if let Some(mut dto) = dto_opt {
                                                if dto.revision == 0 && rev > 0 {
                                                    dto.revision = rev;
                                                }
                                                if dto.updated_at.is_none() {
                                                    dto.updated_at =
                                                        remote_state.updated_at.clone();
                                                }
                                                if self.apply_remote_theme_snapshot_dto(
                                                    ctx, &dto, None, true,
                                                ) {
                                                    self.theme_center.remote_sync_status = Some((
                                                        "已从 Core 热同步动态主题".to_string(),
                                                        true,
                                                    ));
                                                }
                                            }
                                        } else {
                                            let cur_ov = active_theme_overrides();
                                            let merged_ov = remote_state
                                                .overrides
                                                .apply_to_local(&ThemeOverrides::default());
                                            let remote_theme = ThemeId::from_str_id(remote_id);
                                            if remote_theme != active_theme()
                                                || merged_ov != cur_ov
                                                || theme::active_custom_theme_id().is_some()
                                            {
                                                self.committed_custom_snapshot = None;
                                                self.apply_theme_live(
                                                    ctx,
                                                    remote_theme,
                                                    &merged_ov,
                                                );
                                                if remote_theme == ThemeId::TideLetterR2 {
                                                    self.prepare_shell_for_theme(remote_theme);
                                                }
                                                if merged_ov.sync_avatar_on_theme_change {
                                                    self.avatar_custom_active = false;
                                                }
                                                self.theme_center.sync_external_committed(
                                                    remote_theme,
                                                    merged_ov.clone(),
                                                );
                                                let _ = save_desktop_theme_pref(
                                                    &self.prefs_dir,
                                                    remote_theme,
                                                );
                                                let _ = save_desktop_theme_overrides_in_dir(
                                                    &self.prefs_dir,
                                                    &merged_ov,
                                                );
                                                self.theme_center.remote_sync_status =
                                                    Some(("已从 Core 热同步".to_string(), true));
                                                ctx.request_repaint();
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                ApiExtEvent::ThemeSynced { request_id, result } => {
                    self.handle_core_theme_sync_result(ctx, request_id, result);
                }
                ApiExtEvent::ThemePackaged(res) => {
                    self.theme_center.package_busy = false;
                    match res {
                        Ok(pkg) => {
                            let ok = pkg.ok;
                            let msg = if ok {
                                format!("已打包 .soultheme：{}", pkg.file_name)
                            } else {
                                pkg.error
                                    .clone()
                                    .unwrap_or_else(|| "打包 .soultheme 失败".to_string())
                            };
                            self.theme_center.last_package = Some(pkg);
                            self.theme_center
                                .set_feedback(msg.clone(), ok, self.elapsed);
                            self.show_toast(msg, ok);
                        }
                        Err(e) => {
                            let msg = format!("打包请求失败: {e}");
                            self.theme_center
                                .set_feedback(msg.clone(), false, self.elapsed);
                            self.show_toast(msg, false);
                        }
                    }
                }
                ApiExtEvent::ThemeImported(res) => match res {
                    Ok(imp) => {
                        let ok = imp.ok;
                        if ok && !imp.themes.is_empty() {
                            let active_id = imp.state.as_ref().map(|s| s.active_theme_id.as_str());
                            self.theme_center
                                .update_remote_themes_from_values(&imp.themes, active_id);
                        }
                        let msg = if ok {
                            format!("已导入社区主题「{}」到本地主题库", imp.id)
                        } else {
                            imp.error
                                .clone()
                                .unwrap_or_else(|| "导入主题失败".to_string())
                        };
                        self.theme_center
                            .set_feedback(msg.clone(), ok, self.elapsed);
                        self.show_toast(msg, ok);
                    }
                    Err(e) => {
                        let msg = format!("导入请求失败: {e}");
                        self.theme_center
                            .set_feedback(msg.clone(), false, self.elapsed);
                        self.show_toast(msg, false);
                    }
                },
                ApiExtEvent::ThemePrPrepared(res) => {
                    self.theme_center.pr_busy = false;
                    match res {
                        Ok(pr) => {
                            let ok = pr.ok;
                            let msg = if ok {
                                format!("社区 PR 投稿包已生成（{} 个文件）", pr.files.len())
                            } else {
                                pr.error
                                    .clone()
                                    .unwrap_or_else(|| "生成社区 PR 投稿包失败".to_string())
                            };
                            self.theme_center.last_pr = Some(pr);
                            self.theme_center
                                .set_feedback(msg.clone(), ok, self.elapsed);
                            self.show_toast(msg, ok);
                        }
                        Err(e) => {
                            let msg = format!("生成投稿包请求失败: {e}");
                            self.theme_center
                                .set_feedback(msg.clone(), false, self.elapsed);
                            self.show_toast(msg, false);
                        }
                    }
                }
                ApiExtEvent::MicroRigValidated(res) => {
                    self.theme_center.microrig_busy = false;
                    match res {
                        Ok(mr) => {
                            let ok = mr.ok && mr.crc_verified && mr.privacy_clean;
                            let msg = if ok {
                                format!(
                                    "MicroRig 校验通过：{} 姿态 / {} 过渡视频",
                                    mr.pose_count, mr.transition_clip_count
                                )
                            } else {
                                mr.error
                                    .clone()
                                    .unwrap_or_else(|| "MicroRig 校验未通过".to_string())
                            };
                            self.theme_center.last_microrig = Some(mr);
                            self.theme_center
                                .set_feedback(msg.clone(), ok, self.elapsed);
                            self.show_toast(msg, ok);
                        }
                        Err(e) => {
                            let msg = format!("MicroRig 校验请求失败: {e}");
                            self.theme_center
                                .set_feedback(msg.clone(), false, self.elapsed);
                            self.show_toast(msg, false);
                        }
                    }
                }
                ApiExtEvent::ThemeDeleted { id, result } => match result {
                    Ok(del) if del.ok => {
                        self.theme_center
                            .update_remote_themes_from_values(&del.themes, None);
                        let msg = format!("已删除社区主题「{id}」");
                        self.theme_center
                            .set_feedback(msg.clone(), true, self.elapsed);
                        self.show_toast(msg, true);
                    }
                    Ok(del) => {
                        let msg = del
                            .error
                            .unwrap_or_else(|| format!("删除社区主题「{id}」失败"));
                        self.theme_center
                            .set_feedback(msg.clone(), false, self.elapsed);
                        self.show_toast(msg, false);
                    }
                    Err(e) => {
                        let msg = format!("删除主题请求失败: {e}");
                        self.theme_center
                            .set_feedback(msg.clone(), false, self.elapsed);
                        self.show_toast(msg, false);
                    }
                },
                ApiExtEvent::UpdateChecked { force, result } => {
                    let acts = self.update_ui.on_check_result(force, result);
                    self.apply_update_ui_actions(ctx, acts);
                }
                ApiExtEvent::UpdateDownloadStarted(res)
                | ApiExtEvent::UpdateDownloadStatus(res) => {
                    let acts = self.update_ui.on_download_event(res);
                    self.apply_update_ui_actions(ctx, acts);
                }
                ApiExtEvent::UpdateApplied(res) => {
                    let acts = self.update_ui.on_apply_result(res);
                    self.apply_update_ui_actions(ctx, acts);
                }
                ApiExtEvent::DualUpdatePrefsLoaded(res) => {
                    self.dual_updater.on_prefs_loaded(res);
                }
                ApiExtEvent::DualUpdatePrefsSaved(res) => {
                    let err_opt = res.as_ref().err().cloned();
                    self.dual_updater.on_prefs_loaded(res);
                    if let Some(err) = err_opt {
                        self.show_toast(format!("保存更新偏好失败：{err}"), false);
                    }
                }
                ApiExtEvent::DualUpdateChecked { force, result } => {
                    let acts = self.dual_updater.on_check_result(force, result);
                    if !acts.is_empty() {
                        self.apply_dual_updater_actions(acts);
                    }
                }
                ApiExtEvent::DualUpdateDismissed(res) => match res {
                    Ok(ver) => {
                        let cleared = ver.is_none();
                        self.dual_updater.on_dismiss_completed(ver);
                        self.show_toast(
                            if cleared {
                                "已恢复更新版本提醒".to_string()
                            } else {
                                "已忽略该版本的更新提醒".to_string()
                            },
                            true,
                        );
                    }
                    Err(err) => {
                        self.show_toast(format!("更新忽略状态失败：{err}"), false);
                    }
                },
                ApiExtEvent::GithubStatus(res) => {
                    self.github_feedback.busy = false;
                    match res {
                        Ok(val) => self.github_feedback.apply_status_json(&val),
                        Err(e) => {
                            self.github_feedback.notice =
                                Some((format!("探测 GitHub CLI 失败: {e}"), false));
                        }
                    }
                }
                ApiExtEvent::GithubInstallHint(res) => {
                    self.github_feedback.busy = false;
                    if let Ok(val) = res {
                        self.github_feedback.apply_status_json(&val);
                    }
                }
                ApiExtEvent::GithubAuthLogin(res) => {
                    self.github_feedback.busy = false;
                    match res {
                        Ok(val) => {
                            self.github_feedback.apply_auth_login_json(&val);
                            self.api.fetch_github_status(true);
                        }
                        Err(e) => {
                            self.github_feedback.notice =
                                Some((format!("唤起 OAuth 登录失败: {e}"), false));
                        }
                    }
                }
                ApiExtEvent::GithubDiagnostics(res) => {
                    self.github_feedback.busy = false;
                    match res {
                        Ok(val) => self.github_feedback.apply_diagnostics_json(&val),
                        Err(e) => {
                            self.github_feedback.notice =
                                Some((format!("收集脱敏诊断包失败: {e}"), false));
                        }
                    }
                }
                ApiExtEvent::GithubIssueCreated(res) => {
                    let was_preview = self.github_feedback.previewing;
                    self.github_feedback.submitting = false;
                    self.github_feedback.previewing = false;
                    match res {
                        Ok(val) => {
                            let is_preview =
                                val.get("dryRun").and_then(|v| v.as_bool()).unwrap_or(false);
                            self.github_feedback.apply_issue_submit_json(&val);
                            let created = val.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
                            if created && !is_preview {
                                if let Some(url) = self.github_feedback.last_issue_url.clone() {
                                    self.show_toast(format!("Issue 已提交成功: {url}"), true);
                                }
                            }
                        }
                        Err(e) if was_preview => {
                            self.github_feedback.preview_request_fp = None;
                            self.github_feedback.notice =
                                Some((format!("生成预览失败: {e}"), false));
                        }
                        Err(e) => {
                            // 预览保留：同一份内容 10 分钟内再点确认，服务端按幂等返回上次结果，不会重复建 Issue
                            self.github_feedback.notice = Some((
                                format!("提交 Issue 失败: {e}。可直接再点一次确认，同一份内容不会重复创建。"),
                                false,
                            ));
                        }
                    }
                }
                ApiExtEvent::GithubThemePrCreated(res) => {
                    self.theme_center.gh_pr_busy = false;
                    match res {
                        Ok(val) => {
                            let ok = val.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
                            let url = val
                                .get("prUrl")
                                .or_else(|| val.get("webPrUrl"))
                                .or_else(|| val.get("url"))
                                .and_then(|v| v.as_str())
                                .map(str::to_string);
                            if let Some(u) = url.clone() {
                                self.theme_center.last_gh_pr_url = Some(u);
                            }
                            let msg = val
                                .get("message")
                                .or_else(|| val.get("error"))
                                .and_then(|v| v.as_str())
                                .map(str::to_string)
                                .unwrap_or_else(|| {
                                    if ok {
                                        "主题 PR 流程已完成".to_string()
                                    } else {
                                        "主题 PR 门禁未通过或提交失败".to_string()
                                    }
                                });
                            self.theme_center.last_gh_pr_msg = Some(msg.clone());
                            self.theme_center
                                .set_feedback(msg.clone(), ok, self.elapsed);
                            self.show_toast(msg, ok);
                        }
                        Err(e) => {
                            let msg = format!("通过 GitHub CLI 提 PR 失败: {e}");
                            self.theme_center.last_gh_pr_msg = Some(msg.clone());
                            self.theme_center
                                .set_feedback(msg.clone(), false, self.elapsed);
                            self.show_toast(msg, false);
                        }
                    }
                }
                ApiExtEvent::ThemeStoreCatalog(res) => {
                    self.theme_center.store_busy = false;
                    match res {
                        Ok(val) => {
                            self.theme_center.update_store_catalog_from_value(&val);
                        }
                        Err(e) => {
                            self.theme_center.store_loaded = true;
                            self.theme_center.store_error =
                                Some(format!("拉取在线主题商店失败: {e}"));
                        }
                    }
                }
                ApiExtEvent::ThemeStoreInstalled { id, result } => {
                    self.theme_center.store_installing_id = None;
                    match result {
                        Ok(val) => {
                            let ok = val.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
                            let msg = val
                                .get("error")
                                .and_then(|v| v.as_str())
                                .map(str::to_string)
                                .unwrap_or_else(|| {
                                    if ok {
                                        format!("已安装社区主题「{id}」")
                                    } else {
                                        format!("安装社区主题「{id}」失败")
                                    }
                                });
                            self.theme_center
                                .set_feedback(msg.clone(), ok, self.elapsed);
                            self.show_toast(msg, ok);
                            if ok {
                                self.api.fetch_themes();
                                self.api.fetch_theme_store(false);
                                // 安装成功后若 ID 对应 P3R 角色主题，则切换到该角色。
                                self.try_apply_p3r_cast_theme_by_id(ctx, &id);
                            }
                        }
                        Err(e) => {
                            let msg = format!("安装社区主题「{id}」失败: {e}");
                            self.theme_center
                                .set_feedback(msg.clone(), false, self.elapsed);
                            self.show_toast(msg, false);
                        }
                    }
                }
                ApiExtEvent::ThemeStoreUninstalled { id, result } => {
                    self.theme_center.store_installing_id = None;
                    match result {
                        Ok(val) => {
                            let ok = val.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
                            let msg = val
                                .get("error")
                                .and_then(|v| v.as_str())
                                .map(str::to_string)
                                .unwrap_or_else(|| {
                                    if ok {
                                        format!("已卸载社区主题「{id}」")
                                    } else {
                                        format!("卸载社区主题「{id}」失败")
                                    }
                                });
                            self.theme_center
                                .set_feedback(msg.clone(), ok, self.elapsed);
                            self.show_toast(msg, ok);
                            if ok {
                                self.api.fetch_themes();
                                self.api.fetch_theme_store(false);
                            }
                        }
                        Err(e) => {
                            let msg = format!("卸载社区主题「{id}」失败: {e}");
                            self.theme_center
                                .set_feedback(msg.clone(), false, self.elapsed);
                            self.show_toast(msg, false);
                        }
                    }
                }
                ApiExtEvent::ThemeStoreExternalAsset { theme_id, result } => {
                    self.theme_center.external_asset_busy_id = None;
                    match result {
                        Ok(val) => {
                            let ok = val.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
                            let msg = val
                                .get("error")
                                .and_then(|v| v.as_str())
                                .map(str::to_string)
                                .unwrap_or_else(|| {
                                    if ok {
                                        format!("已按需下载并校验「{theme_id}」4K 资源包")
                                    } else {
                                        format!("下载「{theme_id}」外置资源失败")
                                    }
                                });
                            if ok {
                                self.p3r_wallpapers = P3rWallpaperCatalog::discover();
                                self.v22_tex_cache.clear_p3r_wallpaper_full_cache();
                            }
                            self.theme_center
                                .set_feedback(msg.clone(), ok, self.elapsed);
                            self.show_toast(msg, ok);
                        }
                        Err(e) => {
                            let msg = format!("下载「{theme_id}」外置资源失败: {e}");
                            self.theme_center
                                .set_feedback(msg.clone(), false, self.elapsed);
                            self.show_toast(msg, false);
                        }
                    }
                }
                ApiExtEvent::AlwaysOnStatus(res) => {
                    self.panels.always_on_intent.busy = false;
                    self.panels.always_on_intent.calibration_busy = false;
                    match res {
                        Ok(val) => self.panels.always_on_intent.apply_status_json(&val),
                        Err(e) => self.panels.always_on_intent.mark_offline(e),
                    }
                }
                ApiExtEvent::AlwaysOnEmotion(res) => {
                    self.panels.always_on_intent.busy = false;
                    self.panels.always_on_intent.calibration_busy = false;
                    match res {
                        Ok(val) => self.panels.always_on_intent.apply_emotion_json(&val),
                        Err(e) => self.panels.always_on_intent.mark_offline(e),
                    }
                }
                ApiExtEvent::AlwaysOnAction { action, result } => {
                    self.panels.always_on_intent.busy = false;
                    self.panels.always_on_intent.calibration_busy = false;
                    match result {
                        Ok(val) => {
                            let ok = val
                                .get("ok")
                                .and_then(|v| v.as_bool())
                                .unwrap_or_else(|| val.get("error").is_none());
                            if !ok {
                                let err = val
                                    .get("error")
                                    .or_else(|| val.get("message"))
                                    .and_then(|v| v.as_str())
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty())
                                    .map(str::to_string)
                                    .unwrap_or_else(|| format!("执行 {action} 未成功"));
                                self.panels.always_on_intent.notice = Some((err.clone(), false));
                                self.show_toast(err, false);
                            } else {
                                let msg = val
                                    .get("message")
                                    .and_then(|v| v.as_str())
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty())
                                    .map(str::to_string)
                                    .unwrap_or_else(|| match action.as_str() {
                                        "init_profile" => "已完成冷启动初始化".to_string(),
                                        "toggle_sensor" => "桌面传感器状态已更新".to_string(),
                                        "toggle_emotion" => "情绪引擎开关已更新".to_string(),
                                        "set_emotion_preset" => "情绪气质预设已生效".to_string(),
                                        "calibrate" => "历史情绪校准已完成".to_string(),
                                        "desktop_sample" => "桌面传感器实时探测成功".to_string(),
                                        "toggle_rule" => "主动意图规则状态已更新".to_string(),
                                        "delete_rule" => "主动意图规则已删除".to_string(),
                                        "toggle_rule_lock" => {
                                            "规则情绪池锁定状态已更新".to_string()
                                        }
                                        "reset_rule_pool" => "规则情绪池已重置".to_string(),
                                        _ => format!("主动意图动作 ({action}) 已生效"),
                                    });
                                if val.get("emotion").is_some_and(serde_json::Value::is_object) {
                                    self.panels.always_on_intent.apply_emotion_json(&val);
                                }
                                self.panels.always_on_intent.notice = Some((msg.clone(), true));
                                self.show_toast(msg, true);
                                self.api.fetch_always_on_status();
                                self.api.fetch_always_on_emotion();
                            }
                        }
                        Err(e) => {
                            let err = format!("执行 {action} 失败: {e}");
                            self.panels.always_on_intent.notice = Some((err.clone(), false));
                            self.show_toast(err, false);
                        }
                    }
                }
                ApiExtEvent::ChatRoomDiscoveredAgents(res) => {
                    self.panels.chat_room.on_discovered_agents(res);
                }
                ApiExtEvent::ChatRoomsList(res) => {
                    self.panels.chat_room.on_rooms_list(res, &self.api);
                }
                ApiExtEvent::ChatRoomDetail(res) => {
                    self.panels.chat_room.on_room_detail(res);
                }
                ApiExtEvent::ChatRoomAction(label, res) => {
                    self.panels.chat_room.on_room_action(label, res, &self.api);
                }
                ApiExtEvent::EchoLastTurnReceipt(res) => {
                    self.panels.echo_last_turn_receipt = res.ok();
                }
                ApiExtEvent::EchoTopicCard(res) => {
                    self.panels.echo_topic_card = res.ok();
                }
                _ => {}
            }
        }
    }

    /// 当前是否在 Swarm 群聊频道且存在运行中的 Soul 成员（用于 2.5s 按需自动刷新群聊消息）。
    fn has_active_swarm_soul_working(&self) -> bool {
        let TeamRoomId::Swarm(ref sid) = self.panels.team_active_room else {
            return false;
        };
        let is_working = |status: &str| {
            matches!(
                status.trim().to_ascii_lowercase().as_str(),
                "working" | "running" | "active" | "thinking" | "starting"
            )
        };
        let is_soul_host = |host: Option<&str>| match host.map(str::trim) {
            None | Some("") => true,
            Some(h) => h.to_ascii_lowercase().contains("soul"),
        };

        if let Some(ref detail) = self.panels.team_detail {
            if detail.kind.eq_ignore_ascii_case("swarm") && detail.id == *sid {
                if detail.linked_codex_agents.iter().any(|a| a.is_active()) {
                    return true;
                }
                if detail
                    .workers
                    .iter()
                    .any(|w| !w.killed && is_working(&w.status) && is_soul_host(w.host.as_deref()))
                {
                    return true;
                }
            }
        }
        if let Some(inst) = self
            .panels
            .team_instances
            .iter()
            .find(|it| it.kind.eq_ignore_ascii_case("swarm") && it.id == *sid)
        {
            if inst
                .workers
                .iter()
                .any(|w| !w.killed && is_working(&w.status) && is_soul_host(w.host.as_deref()))
            {
                return true;
            }
            if inst.workers.is_empty() && inst.working_count > 0 {
                return true;
            }
        }
        false
    }

    fn poll_periodic(&mut self, sleeping: bool) {
        let interval = if sleeping && self.online {
            Duration::from_secs(15)
        } else {
            self.recovery.poll_interval()
        };
        if self.last_poll.elapsed() < interval {
            return;
        }
        self.last_poll = Instant::now();
        if !self.online || sleeping {
            // Core 健康探活由 API 后台任务负责，UI 线程只更新当前可见页的数据。
            return;
        }
        match self.tab {
            WorkspaceTab::Stage => match self.stage_sub_tab {
                StageSubTab::Live2D => {
                    self.api.fetch_status();
                    self.api.fetch_harnesses();
                    self.api.fetch_ledger_stats();
                    self.api.fetch_hmm_state(None);
                }
                StageSubTab::Vital => {
                    self.api.fetch_status();
                    self.api.fetch_harnesses();
                    self.api.fetch_vitals();
                }
            },
            WorkspaceTab::Chat => {
                self.api.fetch_status();
            }
            WorkspaceTab::Team => match self.team_view_tab {
                TeamViewTab::Unified => {
                    let swarm_soul_working = self.has_active_swarm_soul_working();
                    if self.panels.team_auto_refresh || swarm_soul_working {
                        self.api.fetch_team_overview();
                        self.api.fetch_team_instances(
                            self.panels.team_filter.as_param().map(str::to_string),
                        );
                        if let TeamRoomId::Swarm(ref sid) = self.panels.team_active_room {
                            self.api.fetch_team_detail("swarm".to_string(), sid.clone());
                        } else if let Some((k, id)) = self.panels.team_selected.clone() {
                            self.api.fetch_team_detail(k, id);
                        }
                    }
                    // 仅当存在运行中的 Codex 专家/流水线或联合作战群活跃时按需轮询，静止零空转
                    if self.panels.codex_deck.has_active_work() || swarm_soul_working {
                        self.api.fetch_codex_overview();
                    }
                }
                TeamViewTab::ChatRoom => {
                    if self.panels.team_auto_refresh || self.has_active_swarm_soul_working() {
                        self.api.fetch_team_overview();
                        self.api.fetch_team_instances(
                            self.panels.team_filter.as_param().map(str::to_string),
                        );
                    }
                }
                TeamViewTab::Committee => {
                    if self.panels.committee_auto_refresh {
                        self.api.fetch_committee_overview();
                        self.api.fetch_swarm_overview();
                        if let Some(cid) = self.panels.committee_selected_id.clone() {
                            self.api.fetch_committee_graph(cid);
                        }
                    }
                }
            },
            WorkspaceTab::Echo => match self.memory_view_tab {
                MemoryViewTab::Echo => {
                    self.api.fetch_ledger_stats();
                    self.api.fetch_hmm_state(None);
                    if self.panels.echo_sub_tab == EchoSubTab::IndexSync {
                        self.api.fetch_index_status();
                    }
                }
                MemoryViewTab::Cognitive => {
                    self.api.fetch_cognitive_overview(None);
                    self.api.fetch_cognitive_timeline(
                        None,
                        self.panels.cognitive_timeline_source.clone(),
                        50,
                    );
                    self.api.fetch_always_on_status();
                    self.api.fetch_always_on_emotion();
                }
                MemoryViewTab::DejaVu => {
                    self.api.fetch_dejavu_status();
                    self.api.fetch_dejavu_continuity_status();
                }
            },
            WorkspaceTab::Events => {
                // P0-6 轮询瘦身：5s 高频仅拉动态运行态（6 路），静态配置/人设/表情/模块改为 60s 低频同步
                self.api.fetch_presence_status();
                self.api.fetch_outbox();
                self.api.fetch_aurabot_rust_status();
                self.api.fetch_aurabot_rust_logs(80);
                self.api.fetch_waker();
                self.api.fetch_questions();
                let should_poll_static = self
                    .last_events_static_poll
                    .map(|t| t.elapsed() >= Duration::from_secs(60))
                    .unwrap_or(true);
                if should_poll_static {
                    self.last_events_static_poll = Some(Instant::now());
                    self.api.fetch_aurabot_status();
                    self.api.fetch_aurabot_rust_config();
                    self.api.fetch_aurabot_rust_personas();
                    self.api.fetch_aurabot_rust_usage();
                    self.api.fetch_aurabot_stickers();
                    self.api.fetch_aurabot_modules();
                    self.api.probe_qq_gateway();
                }
            }
            WorkspaceTab::PluginsHub => match self.plugins_hub_tab {
                PluginsHubSubTab::Plugins => {
                    self.api.fetch_plugins();
                    self.api.fetch_plugin_snapshots();
                }
                PluginsHubSubTab::DualCore => {
                    self.api.fetch_harness_status();
                    self.api.fetch_dsh_turbo_status();
                    self.api.fetch_dualcore_status();
                    self.api.fetch_mcp_hub_status();
                }
                PluginsHubSubTab::Federation => {
                    self.api.fetch_federation_peers();
                    self.api.fetch_federation_messages();
                    self.api.fetch_federation_jobs();
                }
                PluginsHubSubTab::SoulVm => {
                    self.vm_panel.trigger_refresh(&self.api);
                }
            },
            WorkspaceTab::Settings => {
                self.api.fetch_harnesses();
                self.api.fetch_pairing_status();
            }
            WorkspaceTab::Vital
            | WorkspaceTab::Cognitive
            | WorkspaceTab::DejaVu
            | WorkspaceTab::Committee => {}
        }
    }

    fn is_ion_reading_context(&self) -> bool {
        let overrides = theme::active_theme_overrides();
        if !overrides.reading_dim_backdrop {
            return false;
        }
        if self.tab == WorkspaceTab::Stage && self.stage_sub_tab == StageSubTab::Live2D {
            return false;
        }
        if self.tab == WorkspaceTab::Chat {
            !self.chat.messages.is_empty()
        } else {
            true
        }
    }

    fn current_ion_backdrop_scale(&self, mode: ion::IonWindowMode) -> f32 {
        if ion::is_focus_solid_canvas(mode) {
            0.0
        } else {
            let is_light = active_palette().is_light;
            let fallback = ion::backdrop_opacity_for_state(
                mode,
                self.is_ion_reading_context(),
                is_light,
            );
            self.spring_pool
                .get_or("ion_backdrop_scale", fallback)
                .clamp(0.0, 1.0)
        }
    }

    /// 渲染激进方案 B 极简 3 域无框光刃灵动岛顶栏：
    /// - 最左侧：角色圆角微头像与名称（点击弹出角色快调轻弹层，直达换角色/称呼/回应偏好/桌宠/全屏灵境舞台与系统体征）；
    /// - 正中央：44px HORIZON 无框光刃灵动岛，收敛为 3 大直觉主域（`工作台 / 记忆 / 工具`）+ Core 状态呼吸点与 G-059 版本角标；
    /// - 最右侧：精简 4 锚（`ION 三态胶囊` / `主题胶囊` / `设置入口` / `··· 更多菜单`）；
    /// - 全程响应 ION 04 三态（Home 100% / Together 72% / Focus 纯色 0ms）。
    fn render_top_chrome(&mut self, ctx: &egui::Context, _dt: f32) {
        let tp = active_palette();
        let cur_theme = active_theme();
        let effective_ion_mode = self.effective_ion_window_mode();
        let ion_focus_solid = ion::is_focus_solid_canvas(effective_ion_mode);
        let ion_backdrop_scale = self.current_ion_backdrop_scale(effective_ion_mode);
        let ion_surface_alpha = ion::panel_surface_alpha_for_mode(effective_ion_mode, !tp.is_light);
        let active_domain = self.active_primary_domain();
        let active_accent = active_domain
            .map(PrimaryNavDomain::accent)
            .unwrap_or_else(|| self.tab.accent());

        let mut switch_theme_to: Option<ThemeId> = None;
        let mut open_theme_center = false;
        let mut open_settings = false;
        let mut toggle_floating = false;
        let mut toggle_lite_mode: Option<bool> = None;
        let mut toggle_theater_centered = false;
        let mut unlock_passthrough = false;
        let mut open_kernel_diag = false;
        let mut toggle_role_popover = false;
        let mut set_ion_mode: Option<ion::IonWindowMode> = None;
        let mut pick_domain: Option<PrimaryNavDomain> = None;
        let mut toggle_core_mismatch = false;

        let lite_mode_on = self.low_power_lite_mode;
        let theater_centered_on = self.theater_centered;
        let floating_open = self.floating_companion_open;
        let floating_passthrough = self.is_floating_passthrough();
        let role_name = self.current_role_display_name();
        let mismatch_rel = if self.core_mismatch_dismissed {
            None
        } else {
            self.core_version_relation()
        };
        let has_core_mismatch = mismatch_rel.is_some();

        let is_horizon = matches!(cur_theme, ThemeId::HorizonVoid | ThemeId::HorizonPorcelain);
        let is_p3r = cur_theme == ThemeId::P3rReload;
        let is_astral_island = !lite_mode_on
            && (cur_theme == ThemeId::SpatialAstralStudy
                || tp.floating_island_chrome
                || is_p3r
                || is_horizon);
        let is_obsidian = cur_theme == ThemeId::ObsidianPrism;
        let is_paper_editorial = matches!(
            cur_theme,
            ThemeId::NeoCeladonEditorial
                | ThemeId::SunlitConservatory
                | ThemeId::WeaveLinenDay
                | ThemeId::WeaveIndigoNight
        );
        let is_astrolabe = cur_theme == ThemeId::AstrolabeLattice;

        let fscale = theme::font_scale();
        let base_top_h = if is_astral_island { 44.0 } else { 40.0 };
        let top_h = if fscale > 1.15 {
            (base_top_h + (fscale - 1.0) * 14.0).ceil()
        } else {
            base_top_h
        };
        let top_fill = if ion_focus_solid {
            ion::focus_solid_canvas_color(!tp.is_light)
        } else if is_astral_island {
            Color32::TRANSPARENT
        } else if is_obsidian || is_paper_editorial {
            tp.surface_0
        } else {
            tp.bg_chrome
        };

        let core_link_state = self.recovery.link_state();
        let core_badge_full = match core_link_state {
            CoreLinkState::Online => match self.last_latency_ms {
                Some(ms) => format!("在线 · {ms}ms"),
                None => "Core 在线".to_string(),
            },
            CoreLinkState::BusyHighLatency => "Core 繁忙 · 高延迟".to_string(),
            CoreLinkState::Offline => "Core 离线".to_string(),
        };
        let core_dot_col = match core_link_state {
            CoreLinkState::Online => tp.semantic_ok,
            CoreLinkState::BusyHighLatency => tp.semantic_warn,
            CoreLinkState::Offline => tp.semantic_err,
        };

        let top_overrides = active_theme_overrides();
        let top_bg_opacity = (top_overrides.backdrop_opacity.clamp(0.0, 1.0) * ion_backdrop_scale)
            .clamp(0.0, 1.0);
        let is_ion = cur_theme == ThemeId::IonTide;
        let (astral_bg_src, top_p3r_visual) = if is_astral_island
            && !ion_focus_solid
            && !is_horizon
            && !is_ion
            && top_overrides.backdrop_mode == BackdropMode::Image
            && top_bg_opacity > 0.01
        {
            if is_p3r {
                let p3r_entry = top_overrides
                    .p3r_wallpaper_slug
                    .as_deref()
                    .and_then(|slug| self.p3r_wallpapers.find_by_slug(slug))
                    .or_else(|| {
                        top_overrides
                            .p3r_cast_id
                            .as_deref()
                            .and_then(|cid| self.find_p3r_wallpaper_for_cast(cid))
                    })
                    .or_else(|| self.p3r_wallpapers.default_allout_or_first())
                    .cloned();
                let vis = p3r_entry
                    .as_ref()
                    .and_then(|e| self.v22_tex_cache.load_p3r_wallpaper_full_with_meta(ctx, e));
                let src = vis
                    .map(|v| (v.tex_id, v.size))
                    .or_else(|| {
                        self.v22_tex_cache.load_theme_backdrop_for_cast(
                            ctx,
                            &self.v22_assets,
                            cur_theme,
                            top_overrides.p3r_cast_id.as_deref(),
                        )
                    })
                    .or_else(|| {
                        self.live2d_bank
                            .backdrop_for_theme(cur_theme)
                            .map(|h| (h.id(), h.size()))
                    });
                (src, vis)
            } else {
                let src = self
                    .live2d_bank
                    .backdrop_for_theme(cur_theme)
                    .map(|h| (h.id(), h.size()))
                    .or_else(|| {
                        self.v22_tex_cache
                            .load_theme_backdrop(ctx, &self.v22_assets, cur_theme)
                    });
                (src, None)
            }
        } else {
            (None, None)
        };

        egui::TopBottomPanel::top("top_nav")
            .exact_height(top_h)
            .frame(
                Frame::NONE
                    .fill(top_fill)
                    .inner_margin(Margin::symmetric(12, if is_astral_island { 6 } else { 4 })),
            )
            .show(ctx, |ui| {
                let bar_rect = ui
                    .max_rect()
                    .expand2(vec2(12.0, if is_astral_island { 6.0 } else { 4.0 }));
                let screen_rect = ctx.screen_rect();

                // 背景铺底：ION Focus 100% 纯色实底；非 Focus 遵循主题与 ION 背景通透度
                if ion_focus_solid {
                    let p = ui.painter().with_clip_rect(bar_rect);
                    p.rect_filled(
                        bar_rect,
                        CornerRadius::ZERO,
                        ion::focus_solid_canvas_color(!tp.is_light),
                    );
                    let y_bot = bar_rect.bottom() - 0.5;
                    p.line_segment(
                        [pos2(bar_rect.left(), y_bot), pos2(bar_rect.right(), y_bot)],
                        Stroke::new(0.75_f32, palette::with_alpha(tp.hairline, 110)),
                    );
                } else if is_astral_island {
                    let p = ui.painter().with_clip_rect(bar_rect);
                    if is_horizon {
                        soul_gfx::aesthetics::paint_horizon_radial_backdrop_gradient(
                            &p,
                            screen_rect,
                            tp.is_light,
                        );
                    } else {
                        p.rect_filled(bar_rect, CornerRadius::ZERO, tp.bg_void);
                        if let Some((bg_id, bg_sz)) = astral_bg_src {
                            let is_portrait =
                                top_p3r_visual.is_some_and(|v| v.is_portrait) || bg_sz[1] > bg_sz[0];
                            if is_p3r && is_portrait {
                                let edge_col = top_p3r_visual
                                    .and_then(|v| v.edge_bg_color)
                                    .unwrap_or(tp.bg_void);
                                ui_assets::paint_negative_space_wallpaper(
                                    &p,
                                    screen_rect,
                                    bg_id,
                                    bg_sz,
                                    edge_col,
                                    ui_assets::NegativeSpaceScene::Workspace,
                                    top_bg_opacity,
                                );
                            } else {
                                let uv = ui_assets::compute_cover_uv(screen_rect, bg_sz, 0.5, 0.5);
                                let img_a =
                                    (255.0 * top_bg_opacity).round().clamp(0.0, 255.0) as u8;
                                p.image(
                                    bg_id,
                                    screen_rect,
                                    uv,
                                    Color32::from_rgba_unmultiplied(255, 255, 255, img_a),
                                );
                            }
                            let veil_a = if self.tab == WorkspaceTab::Stage {
                                20
                            } else if is_p3r {
                                74
                            } else {
                                128
                            };
                            p.rect_filled(
                                bar_rect,
                                CornerRadius::ZERO,
                                palette::with_alpha(tp.bg_void, veil_a),
                            );
                        }
                    }
                } else {
                    let p = ui.painter();
                    let y_bot = bar_rect.bottom() - 0.5;
                    if is_paper_editorial {
                        p.line_segment(
                            [pos2(bar_rect.left(), y_bot), pos2(bar_rect.right(), y_bot)],
                            Stroke::new(0.65_f32, tp.hairline),
                        );
                    } else if is_astrolabe {
                        p.line_segment(
                            [pos2(bar_rect.left(), y_bot), pos2(bar_rect.right(), y_bot)],
                            Stroke::new(0.75_f32, palette::with_alpha(tp.accent_primary, 138)),
                        );
                    } else {
                        p.line_segment(
                            [pos2(bar_rect.left(), y_bot), pos2(bar_rect.right(), y_bot)],
                            Stroke::new(
                                tp.border_width.max(0.5),
                                palette::with_alpha(tp.border_glass, 135),
                            ),
                        );
                    }
                }

                let full_content_rect = ui.max_rect();
                let dashboard_open = self.powertools.dashboard_open();

                // 无框窗口顶部空白区拖拽与双击最大化/还原
                let bar_drag_resp = ui.interact(
                    bar_rect,
                    ui.id().with("classic_top_nav_window_drag"),
                    Sense::click_and_drag(),
                );
                if bar_drag_resp.double_clicked_by(egui::PointerButton::Primary) {
                    let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                    ctx.send_viewport_cmd(ViewportCommand::Maximized(!is_max));
                } else if bar_drag_resp.drag_started_by(egui::PointerButton::Primary) {
                    ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                }

                // 右侧预留独立无框窗口控制槽（- □ ×，遵循 G-056 零键盘焦点）
                const WIN_CTRL_W: f32 = 90.0;
                const WIN_CTRL_GAP: f32 = 6.0;
                let content_rect = Rect::from_min_max(
                    full_content_rect.min,
                    pos2(
                        (full_content_rect.max.x - WIN_CTRL_W - WIN_CTRL_GAP)
                            .max(full_content_rect.min.x + 120.0),
                        full_content_rect.max.y,
                    ),
                );
                let win_ctrl_rect = Rect::from_min_max(
                    pos2(
                        (full_content_rect.max.x - WIN_CTRL_W).max(content_rect.max.x),
                        full_content_rect.min.y,
                    ),
                    full_content_rect.max,
                );

                // 统一按方案 B 测量左（头像角色）/ 中（3 域灵动岛 + Core）/ 右（4 锚）几何槽位
                let choice = select_topbar_density(content_rect, TOPBAR_MIN_GAP, |density| {
                    measure_astral_topbar_zones(
                        ui,
                        density,
                        cur_theme,
                        &role_name,
                        active_domain,
                        self.online,
                        self.cfg.port,
                        self.last_latency_ms,
                        has_core_mismatch,
                        effective_ion_mode,
                        self.tab == WorkspaceTab::Settings,
                    )
                });
                let density = choice.density;
                let slots = choice.slots;
                let nav_compact = density.nav_compact();
                let ultra_compact = density.is_ultra_compact();
                let astral_labels = build_astral_topbar_labels(
                    density,
                    self.online,
                    self.cfg.port,
                    self.last_latency_ms,
                    effective_ion_mode,
                );

                // ── 1. 左侧槽位：角色头像快调入口（直达角色快调轻弹层 / 全屏灵境舞台 / 系统体征） ──
                ui.allocate_new_ui(
                    egui::UiBuilder::new()
                        .max_rect(slots.left)
                        .layout(Layout::left_to_right(Align::Center)),
                    |ui| {
                        let left_clip = Rect::from_min_max(
                            pos2(slots.left.left(), bar_rect.top()),
                            pos2(slots.left.right(), bar_rect.bottom()),
                        )
                        .intersect(bar_rect);
                        ui.set_clip_rect(left_clip);
                        let avatar_active =
                            self.role_quick_popover_open || self.tab == WorkspaceTab::Stage;
                        let show_name = !ultra_compact;
                        let name_galley = if show_name {
                            Some(ui.painter().layout_no_wrap(
                                role_name.clone(),
                                FontId::new(
                                    theme::scaled_px(12.5),
                                    if avatar_active {
                                        theme::bold_family_for(ctx)
                                    } else {
                                        egui::FontFamily::Proportional
                                    },
                                ),
                                if avatar_active {
                                    tp.text_primary
                                } else {
                                    tp.text_secondary
                                },
                            ))
                        } else {
                            None
                        };
                        let btn_w = measure_role_avatar_entry_width(ui, &role_name, ultra_compact);
                        let (av_btn_r, av_resp) =
                            ui.allocate_exact_size(vec2(btn_w, 30.0), Sense::click());
                        if av_resp.hovered() {
                            ctx.set_cursor_icon(CursorIcon::PointingHand);
                        }
                        if ui.is_rect_visible(av_btn_r) {
                            let bg_a = if avatar_active {
                                if tp.is_light { 34 } else { 44 }
                            } else if av_resp.hovered() {
                                if tp.is_light { 22 } else { 28 }
                            } else {
                                0
                            };
                            if bg_a > 0 {
                                ui.painter().rect_filled(
                                    av_btn_r,
                                    CornerRadius::same(15),
                                    palette::with_alpha(tp.accent_primary, bg_a),
                                );
                            }
                            if avatar_active || av_resp.hovered() {
                                ui.painter().rect_stroke(
                                    av_btn_r,
                                    CornerRadius::same(15),
                                    Stroke::new(
                                        0.85_f32,
                                        palette::with_alpha(
                                            tp.accent_primary,
                                            if avatar_active { 145 } else { 78 },
                                        ),
                                    ),
                                    StrokeKind::Inside,
                                );
                            }
                            let icon_r = Rect::from_min_size(
                                pos2(av_btn_r.left() + 3.0, av_btn_r.center().y - 12.0),
                                vec2(24.0, 24.0),
                            );
                            if let Some(tex) = self
                                .live2d_bank
                                .texture_for_action(Live2DAction::Idle)
                                .map(|h| h.id())
                                .or_else(|| self.v22_tex_cache.load_brand_icon_64(ctx, &self.v22_assets))
                            {
                                ui_assets::paint_rounded_image(
                                    ui.painter(),
                                    icon_r,
                                    tex,
                                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                                    8.0,
                                    Color32::WHITE,
                                );
                            } else {
                                ui.painter().circle_filled(
                                    icon_r.center(),
                                    11.0,
                                    palette::with_alpha(tp.accent_primary, 48),
                                );
                                paint_icon(
                                    ui.painter(),
                                    icon_r.center(),
                                    13.0,
                                    IconKind::Galaxy,
                                    tp.accent_primary,
                                    self.elapsed,
                                );
                            }
                            let avatar_motion = theme::active_motion_mode();
                            let avatar_breathing = !ion_focus_solid
                                && !self.low_power_lite_mode
                                && avatar_motion != theme::MotionMode::Off
                                && (av_resp.hovered() || self.chat.streaming);
                            if avatar_breathing {
                                let breath = if avatar_motion == theme::MotionMode::Full {
                                    ctx.request_repaint();
                                    0.5 + 0.5 * (self.elapsed * 3.6).sin()
                                } else {
                                    0.65
                                };
                                let halo_a = ((28.0 + 38.0 * breath) as u8).clamp(20, 74);
                                ui.painter().rect_stroke(
                                    icon_r.expand(2.2),
                                    CornerRadius::same(10),
                                    Stroke::new(1.5_f32, palette::with_alpha(tp.accent_primary, halo_a)),
                                    StrokeKind::Outside,
                                );
                            }
                            ui.painter().rect_stroke(
                                icon_r,
                                CornerRadius::same(8),
                                Stroke::new(
                                    1.0_f32,
                                    palette::with_alpha(
                                        tp.accent_primary,
                                        if avatar_active || avatar_breathing { 220 } else { 115 },
                                    ),
                                ),
                                StrokeKind::Inside,
                            );
                            if let Some(g) = name_galley {
                                let text_x = icon_r.right() + 6.0;
                                ui.painter().galley(
                                    pos2(text_x, av_btn_r.center().y - g.size().y * 0.5),
                                    g,
                                    if avatar_active || av_resp.hovered() {
                                        tp.text_primary
                                    } else {
                                        tp.text_secondary
                                    },
                                );
                            }
                        }
                        self.last_avatar_anchor_rect = Some(av_btn_r);
                        self.spotlight_tour.anchors.avatar_btn = Some(av_btn_r);
                        self.spotlight_tour.anchors.tab_stage = Some(av_btn_r);
                        if av_resp
                            .on_hover_text("角色快调：换人设、称呼、回应偏好、桌宠与全屏灵境舞台")
                            .clicked()
                        {
                            toggle_role_popover = true;
                        }
                    },
                );

                // ── 2. 中央槽位：方案 B 极简 3 域无框光刃灵动岛（工作台 / 记忆 / 工具 + Core 状态点与版本微角标） ──
                ui.allocate_new_ui(
                    egui::UiBuilder::new()
                        .max_rect(slots.center)
                        .layout(Layout::left_to_right(Align::Center)),
                    |ui| {
                        let island_bg_clip = Rect::from_min_max(
                            pos2(
                                (slots.left.right() + 2.0).min(slots.center.left()),
                                bar_rect.top(),
                            ),
                            pos2(
                                (slots.right.left() - 2.0).max(slots.center.right()),
                                bar_rect.bottom(),
                            ),
                        )
                        .intersect(bar_rect);
                        let bg_painter = ui.painter().with_clip_rect(island_bg_clip);
                        let island_slot = bg_painter.add(Shape::Noop);
                        ui.set_clip_rect(slots.center);
                        let capsule_slot = ui.painter().add(Shape::Noop);
                        let mut active_tab_rect: Option<Rect> = None;

                        let island_inner = Frame::NONE
                            .inner_margin(Margin::symmetric(if nav_compact { 8 } else { 12 }, 2))
                            .show(ui, |ui| {
                                ui.horizontal_centered(|ui| {
                                    ui.spacing_mut().item_spacing.x =
                                        if nav_compact { 4.0 } else { 6.0 };

                                    // 3 大直觉主域：工作台 / 记忆 / 工具
                                    for domain in PrimaryNavDomain::ALL {
                                        let active = active_domain == Some(domain);
                                        let shortcut_hint = match domain {
                                            PrimaryNavDomain::Workspace => "工作台 (Ctrl+1)",
                                            PrimaryNavDomain::Memory => "记忆中枢 (Ctrl+3)",
                                            PrimaryNavDomain::Tools => {
                                                "工具聚合：自动化 / 协作 / 扩展 / 治理"
                                            }
                                        };
                                        let resp = nav_pill_button_in_tray(
                                            ui,
                                            domain.icon(),
                                            domain.label_zh(),
                                            active,
                                            domain.accent(),
                                            nav_compact,
                                            self.elapsed,
                                        )
                                        .on_hover_text(shortcut_hint);
                                        if active {
                                            active_tab_rect = Some(resp.rect);
                                        }
                                        spotlight_tour::TourAnchors::merge_rect(
                                            &mut self.spotlight_tour.anchors.top_nav,
                                            resp.rect,
                                        );
                                        match domain {
                                            PrimaryNavDomain::Workspace => {
                                                self.spotlight_tour.anchors.tab_chat =
                                                    Some(resp.rect);
                                            }
                                            PrimaryNavDomain::Memory => {
                                                self.spotlight_tour.anchors.tab_echo =
                                                    Some(resp.rect);
                                            }
                                            PrimaryNavDomain::Tools => {
                                                self.spotlight_tour.anchors.tab_tools =
                                                    Some(resp.rect);
                                            }
                                        }
                                        if resp.clicked() {
                                            pick_domain = Some(domain);
                                        }
                                    }

                                    paint_thin_vertical_sep(
                                        ui,
                                        16.0,
                                        palette::with_alpha(tp.border_glass, 115),
                                    );

                                    // Core 延迟呼吸点（点击开启 L2 双光轨内核诊断窗）
                                    let c_galley = ui.painter().layout_no_wrap(
                                        astral_labels.core_text.clone(),
                                        FontId::monospace(11.0),
                                        tp.text_primary,
                                    );
                                    let cw = island_core_width(
                                        ui,
                                        cur_theme,
                                        nav_compact,
                                        c_galley.size().x,
                                    );
                                    let (cr, cresp) =
                                        ui.allocate_exact_size(vec2(cw, 24.0), Sense::click());
                                    if cresp.hovered() {
                                        ctx.set_cursor_icon(CursorIcon::PointingHand);
                                        ui.painter().rect_filled(
                                            cr,
                                            CornerRadius::same(12),
                                            palette::with_alpha(core_dot_col, 32),
                                        );
                                    }
                                    let dc = pos2(cr.left() + 8.0, cr.center().y);
                                    let pulse = if is_ion || ion_focus_solid {
                                        0.32
                                    } else {
                                        0.5 + 0.5 * (self.elapsed * 2.8).sin()
                                    };
                                    if !ion_focus_solid {
                                        paint_radial_glow(
                                            ui.painter(),
                                            dc,
                                            6.5 + pulse * 2.0,
                                            core_dot_col,
                                            84,
                                        );
                                    }
                                    ui.painter().circle_filled(dc, 3.0, core_dot_col);
                                    ui.painter().galley(
                                        pos2(
                                            cr.left() + 16.0,
                                            cr.center().y - c_galley.size().y * 0.5,
                                        ),
                                        c_galley,
                                        if cresp.hovered() {
                                            tp.text_primary
                                        } else {
                                            tp.text_secondary
                                        },
                                    );
                                    if cresp
                                        .on_hover_text(format!(
                                            "{core_badge_full}\n点击开启 L2 内核诊断总览"
                                        ))
                                        .clicked()
                                    {
                                        open_kernel_diag = true;
                                    }

                                    // G-059：Core 版本不一致微角标（收敛在 Core 点旁，点击展开浮层，绝不压下整屏）
                                    if let Some(ref rel) = mismatch_rel {
                                        let (badge_txt, badge_col) = match rel {
                                            CoreVersionRelation::CoreOlder(_) => {
                                                ("v升级", tp.semantic_warn)
                                            }
                                            CoreVersionRelation::CoreNewer(_) => {
                                                ("新版本", tp.semantic_info)
                                            }
                                        };
                                        if ui_kit::interactive_chip(
                                            ui,
                                            &tp,
                                            badge_txt,
                                            self.core_mismatch_open,
                                            badge_col,
                                        )
                                        .on_hover_text("后台 Core 与桌面端版本不一致，点击查看详情")
                                        .clicked()
                                        {
                                            toggle_core_mismatch = true;
                                        }
                                    }
                                });
                            });

                        let island_rect = island_inner.response.rect;
                        if is_astral_island || ion_focus_solid {
                            let island_hover = if ion_focus_solid {
                                None
                            } else {
                                ctx.input(|i| i.pointer.hover_pos())
                                    .filter(|&m| island_rect.expand(44.0).contains(m))
                            };
                            let fill_alpha = if ion_focus_solid {
                                255
                            } else if is_p3r {
                                ion_surface_alpha.saturating_sub(54).max(142)
                            } else {
                                ion_surface_alpha.saturating_sub(48).max(148)
                            };
                            let fill_base = if ion_focus_solid {
                                tp.surface_1
                            } else {
                                tp.bg_glass_strong
                            };
                            let radius = (island_rect.height() * 0.5).clamp(14.0, 18.0);
                            let island_accent = Some(if is_p3r {
                                tp.accent_primary
                            } else {
                                active_accent
                            });
                            let island_style = if ion_focus_solid {
                                let mut st = soul_gfx::SdfSurfaceStyle::for_surface(
                                    &tp,
                                    soul_gfx::SurfaceRole::Solid,
                                    Some(radius),
                                    Some(palette::with_alpha(fill_base, fill_alpha)),
                                    island_accent,
                                    None,
                                );
                                st.shape = soul_gfx::ClipShape::RoundedRect { radius };
                                st.blur_layer = soul_gfx::BlurSourceLayer::None;
                                st.blur_mix = 0.0;
                                st.refraction_strength = 0.0;
                                st.glass_gloss = 0.0;
                                st.top_border_boost = 0.0;
                                st.shadow_blur = 0.0;
                                st.border_width = 0.85;
                                st.border_color = palette::with_alpha(tp.hairline, 110);
                                st
                            } else {
                                let mut st = soul_gfx::SdfSurfaceStyle::for_surface(
                                    &tp,
                                    soul_gfx::SurfaceRole::FloatingChrome,
                                    Some(radius),
                                    Some(palette::with_alpha(fill_base, fill_alpha)),
                                    island_accent,
                                    island_hover,
                                );
                                st.shape = soul_gfx::ClipShape::RoundedRect { radius };
                                st.blur_layer = soul_gfx::BlurSourceLayer::L1StageBackdrop;
                                st.blur_mix = if is_ion { 0.44 } else { 0.42 };
                                // ST-LG-1：折射严格限制在边缘透镜 <= 0.06，避免文字区水波畸变
                                st.refraction_strength = tp.glass_refraction.clamp(0.0, 0.06);
                                st.glass_gloss = 0.88;
                                st.top_border_boost = 1.0;
                                st.shimmer_strength = st.shimmer_strength.max(0.38);
                                // 柔和贴顶悬空影：在 6px 顶栏垂直留白内自然归零，杜绝矩形黑框裁剪
                                st.shadow_blur = 3.2;
                                st.shadow_offset = vec2(0.0, 1.0);
                                st.shadow_color = palette::with_alpha(
                                    tp.bg_deep,
                                    if tp.is_light { 22 } else { 40 },
                                );
                                st.border_width = 0.85;
                                st.border_color = palette::with_alpha(
                                    tp.specular_rim,
                                    if tp.is_light { 76 } else { 52 },
                                );
                                st
                            };
                            soul_gfx::paint_sdf_surface_into_slot(
                                &bg_painter,
                                island_slot,
                                island_rect,
                                &island_style,
                            );
                        } else if !is_obsidian && !is_paper_editorial && !is_astrolabe {
                            paint_pill_tray_into_slot(
                                &bg_painter,
                                island_slot,
                                island_rect,
                                (island_rect.height() * 0.5).clamp(12.0, 16.0),
                                active_accent,
                            );
                        }

                        if let Some(target) = active_tab_rect {
                            let (nav_x, nav_w) = if ion_focus_solid {
                                (target.left(), target.width().max(28.0))
                            } else {
                                (
                                    self.spring_pool.animate(
                                        "top_nav_island_capsule_x",
                                        target.left(),
                                        target.left(),
                                        ui_motion::SpringConfig::SNAPPY,
                                    ),
                                    self.spring_pool
                                        .animate(
                                            "top_nav_island_capsule_w",
                                            target.width(),
                                            target.width(),
                                            ui_motion::SpringConfig::SNAPPY,
                                        )
                                        .max(28.0),
                                )
                            };
                            let cap_rect = Rect::from_min_size(
                                pos2(nav_x, target.top()),
                                vec2(nav_w, target.height()),
                            );
                            paint_spring_nav_capsule_into_slot(
                                ui.painter(),
                                capsule_slot,
                                cap_rect,
                                active_accent,
                            );
                        }
                    },
                );

                // ── 3. 右侧槽位：精简 4 锚（ION 三态胶囊 / 主题胶囊 / 设置入口 / ··· 更多菜单） ──
                self.spotlight_tour.anchors.top_right_tools = Some(slots.right);
                ui.allocate_new_ui(
                    egui::UiBuilder::new()
                        .max_rect(slots.right)
                        .layout(Layout::right_to_left(Align::Center)),
                    |ui| {
                        let right_clip = Rect::from_min_max(
                            pos2(slots.right.left(), bar_rect.top()),
                            pos2(slots.right.right(), bar_rect.bottom()),
                        )
                        .intersect(bar_rect);
                        ui.set_clip_rect(right_clip);
                        ui.spacing_mut().item_spacing.x = density.astral_right_spacing();

                        // 锚 4：「···」更多菜单（居中↔全宽 1180px、悬浮桌宠、纯白极简低功耗、Powertools、F5 刷新、关窗偏好）
                        {
                            let cur_b = self.close_behavior;
                            let mut new_b: Option<CloseWindowBehavior> = None;
                            let mut refresh_clicked = false;
                            let mut toggle_dashboard_clicked = false;
                            let mut more_wizard_clicked = false;
                            let mut more_tour_clicked = false;
                            let mut more_feedback_clicked = false;

                            let more_btn = action_pill_button(
                                ui,
                                None,
                                "···",
                                if floating_passthrough || lite_mode_on {
                                    tp.semantic_warn
                                } else {
                                    tp.accent_secondary
                                },
                                floating_passthrough || dashboard_open,
                                self.elapsed,
                            )
                            .on_hover_text(
                                "更多菜单：居中/全宽 (1180px) · 悬浮桌宠 · 纯白极简低功耗 · Powertools · F5 刷新",
                            );

                            let popup_id = ui.make_persistent_id("top_more_menu_popup");
                            if more_btn.clicked() {
                                ui.memory_mut(|m| m.toggle_popup(popup_id));
                                ctx.request_repaint();
                            }

                            egui::popup::popup_below_widget(
                                ui,
                                popup_id,
                                &more_btn,
                                egui::popup::PopupCloseBehavior::CloseOnClickOutside,
                                |ui| {
                                    ui.set_min_width(232.0);
                                    ui.spacing_mut().item_spacing.y = 6.0;

                                    if !lite_mode_on {
                                        let theater_txt = if theater_centered_on {
                                            "居中平衡 (1180px) -> 切全宽"
                                        } else {
                                            "铺满全宽 -> 切居中平衡 (1180px)"
                                        };
                                        if action_pill_button(
                                            ui,
                                            Some(IconKind::Layers),
                                            theater_txt,
                                            tp.accent_primary,
                                            theater_centered_on,
                                            self.elapsed,
                                        )
                                        .clicked()
                                        {
                                            toggle_theater_centered = true;
                                            ui.memory_mut(|m| m.close_popup());
                                        }
                                    }

                                    if action_pill_button(
                                        ui,
                                        Some(IconKind::FloatingPet),
                                        if floating_open {
                                            "收起悬浮桌宠 (Ctrl+Shift+C)"
                                        } else {
                                            "唤出悬浮桌宠 (Ctrl+Shift+C)"
                                        },
                                        tp.accent_highlight,
                                        floating_open,
                                        self.elapsed,
                                    )
                                    .clicked()
                                    {
                                        toggle_floating = true;
                                        ui.memory_mut(|m| m.close_popup());
                                    }

                                    if floating_passthrough {
                                        if action_pill_button(
                                            ui,
                                            Some(IconKind::Lock),
                                            "解除悬浮桌宠点击穿透",
                                            tp.semantic_warn,
                                            true,
                                            self.elapsed,
                                        )
                                        .clicked()
                                        {
                                            unlock_passthrough = true;
                                            ui.memory_mut(|m| m.close_popup());
                                        }
                                    }

                                    if action_pill_button(
                                        ui,
                                        Some(IconKind::CeladonLeaf),
                                        if lite_mode_on {
                                            "退出纯白极简低功耗模式"
                                        } else {
                                            "开启纯白极简低功耗模式"
                                        },
                                        if lite_mode_on {
                                            tp.semantic_ok
                                        } else {
                                            tp.accent_secondary
                                        },
                                        lite_mode_on,
                                        self.elapsed,
                                    )
                                    .clicked()
                                    {
                                        toggle_lite_mode = Some(!lite_mode_on);
                                        ui.memory_mut(|m| m.close_popup());
                                    }

                                    if action_pill_button(
                                        ui,
                                        Some(IconKind::VitalPulse),
                                        if dashboard_open {
                                            "关闭 Powertools 仪表盘"
                                        } else {
                                            "打开 Powertools 仪表盘"
                                        },
                                        tp.accent_secondary,
                                        dashboard_open,
                                        self.elapsed,
                                    )
                                    .clicked()
                                    {
                                        toggle_dashboard_clicked = true;
                                        ui.memory_mut(|m| m.close_popup());
                                    }

                                    if action_pill_button(
                                        ui,
                                        Some(IconKind::RefreshSync),
                                        "刷新当前页面 (F5)",
                                        tp.accent_secondary,
                                        false,
                                        self.elapsed,
                                    )
                                    .clicked()
                                    {
                                        refresh_clicked = true;
                                        ui.memory_mut(|m| m.close_popup());
                                    }

                                    ui.add_space(4.0);
                                    ui.separator();
                                    ui.horizontal_wrapped(|ui| {
                                        ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                                        if ui_kit::interactive_chip(
                                            ui,
                                            &tp,
                                            "新手向导",
                                            false,
                                            tp.accent_highlight,
                                        )
                                        .clicked()
                                        {
                                            more_wizard_clicked = true;
                                            ui.memory_mut(|m| m.close_popup());
                                        }
                                        if ui_kit::interactive_chip(
                                            ui,
                                            &tp,
                                            "界面指引",
                                            false,
                                            tp.accent_primary,
                                        )
                                        .clicked()
                                        {
                                            more_tour_clicked = true;
                                            ui.memory_mut(|m| m.close_popup());
                                        }
                                        if ui_kit::interactive_chip(
                                            ui,
                                            &tp,
                                            "反馈 / 提 Issue",
                                            false,
                                            tp.accent_secondary,
                                        )
                                        .clicked()
                                        {
                                            more_feedback_clicked = true;
                                            ui.memory_mut(|m| m.close_popup());
                                        }
                                    });

                                    ui.add_space(4.0);
                                    ui.separator();
                                    ui.label(
                                        RichText::new("点关闭按钮（X）时")
                                            .size(11.5)
                                            .color(tp.text_muted),
                                    );
                                    ui.horizontal_wrapped(|ui| {
                                        ui.spacing_mut().item_spacing = vec2(5.0, 4.0);
                                        for (beh, lbl) in [
                                            (CloseWindowBehavior::HideToTray, "隐藏托盘"),
                                            (CloseWindowBehavior::Exit, "直接退出"),
                                            (CloseWindowBehavior::Ask, "每次询问"),
                                        ] {
                                            if ui_kit::interactive_chip(
                                                ui,
                                                &tp,
                                                lbl,
                                                cur_b == beh,
                                                tp.accent_primary,
                                            )
                                            .clicked()
                                            {
                                                new_b = Some(beh);
                                                ui.memory_mut(|m| m.close_popup());
                                            }
                                        }
                                    });
                                },
                            );

                            if toggle_dashboard_clicked {
                                self.powertools.toggle_dashboard();
                            }
                            if refresh_clicked {
                                self.refresh_active_page(true);
                                self.show_toast("已刷新当前页面", true);
                            }
                            if more_wizard_clicked {
                                self.open_setup_wizard();
                            }
                            if more_tour_clicked {
                                self.switch_to_tab(WorkspaceTab::Chat);
                                self.chat.left_rail_open = true;
                                self.chat.show_archived = false;
                                self.spotlight_tour.start_now();
                            }
                            if more_feedback_clicked {
                                if !self.github_feedback.open {
                                    soul_gfx::bump_modal_rack_focus_epoch();
                                }
                                self.github_feedback.open_modal();
                                self.github_feedback.busy = true;
                                self.api.fetch_github_status(false);
                            }
                            if let Some(b) = new_b {
                                self.close_behavior = b;
                                let _ = save_close_window_behavior(&self.prefs_dir, b);
                                let label = match b {
                                    CloseWindowBehavior::HideToTray => "已记住：隐藏到托盘",
                                    CloseWindowBehavior::Exit => "已记住：直接关闭",
                                    CloseWindowBehavior::Ask => "已改为：每次都询问",
                                };
                                self.show_toast(label, true);
                            }
                        }

                        // 锚 3：设置入口（直达 WorkspaceTab::Settings）
                        let settings_active =
                            self.tab == WorkspaceTab::Settings && !self.tools_governance_active;
                        let settings_resp = render_astral_micro_icon_btn(
                            ui,
                            IconKind::ArkShield,
                            astral_labels.settings_label,
                            if settings_active {
                                tp.accent_primary
                            } else {
                                tp.accent_secondary
                            },
                            settings_active,
                            self.elapsed,
                        )
                        .on_hover_text("系统设置（模型与核心 / 主题中心 / 灵魂方舟 · Ctrl+7）");
                        self.spotlight_tour.anchors.tab_settings = Some(settings_resp.rect);
                        if settings_resp.clicked() {
                            open_settings = true;
                        }

                        // 锚 2：主题胶囊（左键开设置→主题中心 / 右键快切肤）
                        let theme_center_active = self.tab == WorkspaceTab::Settings
                            && self.settings.sub_tab == SettingsSubTab::ThemeCenter;
                        let theme_resp = render_theme_capsule_btn(
                            ui,
                            cur_theme,
                            theme_center_active,
                            ultra_compact,
                            is_astral_island,
                        )
                        .on_hover_text(format!(
                            "当前主题：{}\n左键打开主题中心 · 右键快切主题 (Ctrl+Shift+T)",
                            cur_theme.display_name(),
                        ));
                        if theme_resp.secondary_clicked() {
                            switch_theme_to = Some(cur_theme.next());
                        } else if theme_resp.clicked() {
                            open_theme_center = true;
                        }

                        // 锚 1：ION 三态一键胶囊（回家 / 陪伴 / 专注，单击循环 / 右键直选 / Alt+F 秒切专注）
                        {
                            let ion_accent = match effective_ion_mode {
                                ion::IonWindowMode::Home => tp.accent_highlight,
                                ion::IonWindowMode::Together => tp.accent_primary,
                                ion::IonWindowMode::Focus => tp.accent_secondary,
                            };
                            let ion_icon = match effective_ion_mode {
                                ion::IonWindowMode::Home => IconKind::Galaxy,
                                ion::IonWindowMode::Together => IconKind::Sparkles,
                                ion::IonWindowMode::Focus => IconKind::EyeDejaVu,
                            };
                            let ion_resp = render_astral_micro_icon_btn(
                                ui,
                                ion_icon,
                                astral_labels.ion_label,
                                ion_accent,
                                effective_ion_mode == ion::IonWindowMode::Focus,
                                self.elapsed,
                            )
                            .on_hover_text(format!(
                                "ION 04 三态工作窗：当前「{}」\n左键循环切换（回家 / 陪伴 / 专注）· 右键直选 · 全局 Alt+F 秒切专注",
                                effective_ion_mode.label()
                            ));
                            self.spotlight_tour.anchors.ion_mode_btn = Some(ion_resp.rect);
                            let ion_popup_id = ui.make_persistent_id("top_ion_mode_popup");
                            if ion_resp.secondary_clicked() {
                                ui.memory_mut(|m| m.toggle_popup(ion_popup_id));
                                ctx.request_repaint();
                            } else if ion_resp.clicked() {
                                set_ion_mode = Some(effective_ion_mode.cycle_next());
                            }
                            egui::popup::popup_below_widget(
                                ui,
                                ion_popup_id,
                                &ion_resp,
                                egui::popup::PopupCloseBehavior::CloseOnClickOutside,
                                |ui| {
                                    ui.set_min_width(176.0);
                                    ui.spacing_mut().item_spacing.y = 5.0;
                                    ui.label(
                                        RichText::new("ION 04 三态工作窗 (Alt+F)")
                                            .size(11.5)
                                            .color(tp.text_muted),
                                    );
                                    for mode in ion::IonWindowMode::ALL {
                                        let desc = match mode {
                                            ion::IonWindowMode::Home => "回家 · 完整壁纸与高通透",
                                            ion::IonWindowMode::Together => "陪伴 · 72% 柔化背景",
                                            ion::IonWindowMode::Focus => "专注 · 纯色实底 0ms",
                                        };
                                        if ui_kit::interactive_chip(
                                            ui,
                                            &tp,
                                            desc,
                                            effective_ion_mode == mode,
                                            tp.accent_primary,
                                        )
                                        .clicked()
                                        {
                                            set_ion_mode = Some(mode);
                                            ui.memory_mut(|m| m.close_popup());
                                        }
                                    }
                                },
                            );
                        }
                    },
                );

                // 无框窗口右上角 `- □ ×` 控制按钮（G-056：绝不获取键盘焦点，仅主鼠标点击触发）
                ui.allocate_new_ui(
                    egui::UiBuilder::new()
                        .max_rect(win_ctrl_rect)
                        .layout(Layout::right_to_left(Align::Center)),
                    |ui| {
                        ui.set_clip_rect(win_ctrl_rect);
                        render_classic_window_controls(ui, ctx, &tp);
                    },
                );

                ui.advance_cursor_after_rect(full_content_rect);
            });

        if toggle_role_popover {
            self.role_quick_popover_open = !self.role_quick_popover_open;
            if self.role_quick_popover_open && self.live2d_state.available_avatars.is_empty() {
                self.api.fetch_avatars();
            }
            ctx.request_repaint();
        }
        if let Some(domain) = pick_domain {
            self.select_primary_domain(domain);
        }
        if toggle_core_mismatch {
            self.core_mismatch_open = !self.core_mismatch_open;
            ctx.request_repaint();
        }
        if let Some(mode) = set_ion_mode {
            self.set_ion_window_mode_and_persist(ctx, mode);
            let msg = match mode {
                ion::IonWindowMode::Home => "ION 工作窗：已切至「回家」（完整壁纸与高通透）",
                ion::IonWindowMode::Together => "ION 工作窗：已切至「陪伴」（72% 柔化背景）",
                ion::IonWindowMode::Focus => "ION 工作窗：已切至「专注」（纯色实底 · 0ms 零动画）",
            };
            self.show_toast(msg, true);
        }
        if open_kernel_diag {
            self.open_kernel_diagnostics();
        }
        if open_settings {
            self.switch_to_tab(WorkspaceTab::Settings);
        }
        if open_theme_center {
            self.open_theme_center();
        }
        if let Some(target) = switch_theme_to {
            self.apply_and_persist_theme(ctx, target);
        }
        if unlock_passthrough {
            self.unlock_floating_passthrough(ctx);
        }
        if toggle_floating {
            self.toggle_floating_companion(ctx);
        }
        if let Some(enable_lite) = toggle_lite_mode {
            self.set_low_power_lite_mode(ctx, enable_lite, true);
        }
        if toggle_theater_centered {
            self.theater_centered = !self.theater_centered;
            let _ = save_theater_centered_pref(&self.prefs_dir, self.theater_centered);
            let msg = if self.theater_centered {
                "已切换为「居中平衡」对称悬空液璃剧场 (1180px)"
            } else {
                "已切换为「铺满全宽」工作区"
            };
            self.show_toast(msg, true);
            ctx.request_repaint();
        }
    }

    /// 渲染方案 B 顶栏左侧「角色快调轻弹层」：
    /// 换角色/人设、调整称呼、回应方式偏好、声音/桌宠开关（仅作用于当前角色不改项目与权限），
    /// 并附醒目「进入全屏灵境舞台」与「系统体征」直达入口。
    fn render_role_quick_popover(&mut self, ctx: &egui::Context) {
        let ion_mode = self.effective_ion_window_mode();
        let ion_focus = ion::is_focus_solid_canvas(ion_mode);
        let pop_t = if ion_focus || self.low_power_lite_mode {
            if self.role_quick_popover_open { 1.0 } else { 0.0 }
        } else {
            ui_motion::animate_bool(
                ctx,
                Id::new("plan_b_role_quick_pop"),
                self.role_quick_popover_open,
                if self.role_quick_popover_open { 0.17 } else { 0.11 },
            )
        };
        if !self.role_quick_popover_open && pop_t <= 0.01 {
            return;
        }
        if self.role_quick_popover_open && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.role_quick_popover_open = false;
            return;
        }
        let (pop_opacity, pop_scale, pop_dy) =
            ui_kit::modal_pop_anim_capped(pop_t, 0.0, ion_focus || self.low_power_lite_mode);
        let tp = active_palette();
        let screen = ctx.screen_rect();
        let anchor_rect = self
            .last_avatar_anchor_rect
            .unwrap_or_else(|| Rect::from_min_size(pos2(12.0, 4.0), vec2(96.0, 34.0)));
        let base_pop_w = 324.0_f32.min((screen.width() - 24.0).max(260.0));
        let pop_w = (base_pop_w * pop_scale).max(250.0);
        let pop_x = anchor_rect
            .left()
            .clamp(screen.left() + 10.0, (screen.right() - pop_w - 10.0).max(screen.left() + 10.0));
        let pop_y = (anchor_rect.bottom() + 6.0 + pop_dy)
            .clamp(44.0, (screen.bottom() - 260.0).max(44.0));

        let mut close_popover = false;
        let mut pick_avatar: Option<String> = None;
        let mut enter_stage = false;
        let mut enter_vital = false;
        let mut toggle_floating = false;
        let mut trigger_voice_test = false;
        let mut prefs_dirty = false;

        let card_alpha = if ion_focus || self.low_power_lite_mode {
            255
        } else if tp.is_light {
            218
        } else {
            194
        };
        let card_bg = palette::with_alpha(tp.surface_1, card_alpha);

        let area_resp = egui::Area::new(Id::new("plan_b_role_quick_popover"))
            .order(Order::Tooltip)
            .fixed_pos(pos2(pop_x, pop_y))
            .interactable(self.role_quick_popover_open)
            .show(ctx, |ui| {
                ui.multiply_opacity(pop_opacity);
                let bg_slot = ui.painter().add(Shape::Noop);
                let inner = Frame::NONE
                    .inner_margin(Margin::same(14))
                    .show(ui, |ui| {
                        ui.set_width(pop_w - 28.0);

                        // 头部：当前角色头像 + 名称 + 作用范围声明 + 关闭按钮
                        ui.horizontal(|ui| {
                            let (av_r, _) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::hover());
                            if let Some(tex) = self
                                .live2d_bank
                                .texture_for_action(Live2DAction::Idle)
                                .map(|h| h.id())
                                .or_else(|| self.v22_tex_cache.load_brand_icon_64(ctx, &self.v22_assets))
                            {
                                ui_assets::paint_rounded_image(
                                    ui.painter(),
                                    av_r,
                                    tex,
                                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                                    10.0,
                                    Color32::WHITE,
                                );
                            } else {
                                ui.painter().circle_filled(
                                    av_r.center(),
                                    14.0,
                                    palette::with_alpha(tp.accent_primary, 48),
                                );
                                paint_icon(
                                    ui.painter(),
                                    av_r.center(),
                                    15.0,
                                    IconKind::Galaxy,
                                    tp.accent_primary,
                                    self.elapsed,
                                );
                            }
                            ui.painter().rect_stroke(
                                av_r,
                                CornerRadius::same(10),
                                Stroke::new(1.0_f32, palette::with_alpha(tp.accent_primary, 155)),
                                StrokeKind::Inside,
                            );
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                ui.label(ui_kit::bold_text(
                                    self.current_role_display_name(),
                                    14.0,
                                    tp.text_primary,
                                ));
                                ui.label(
                                    RichText::new("仅作用于当前角色 · 不改项目与权限")
                                        .size(theme::scaled_px(11.5))
                                        .color(tp.text_muted),
                                );
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui_kit::interactive_chip(ui, &tp, "收起", false, tp.text_secondary)
                                    .clicked()
                                {
                                    close_popover = true;
                                }
                            });
                        });

                        ui.add_space(10.0);
                        paint_fading_hairline(
                            ui.painter(),
                            ui.max_rect().left(),
                            ui.max_rect().right(),
                            ui.cursor().top(),
                            0.8,
                            palette::with_alpha(tp.hairline, 140),
                        );
                        ui.add_space(8.0);

                        // 1. 换角色 / 人设
                        ui.label(ui_kit::bold_text("角色与人设", 12.5, tp.text_primary));
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(6.0, 5.0);
                            if self.live2d_state.available_avatars.is_empty() {
                                ui.label(
                                    RichText::new("当前使用默认守护形象（可进灵境舞台管理全部形象）")
                                        .size(theme::scaled_px(12.0))
                                        .color(tp.text_secondary),
                                );
                            } else {
                                let active_id = self.live2d_state.active_avatar_id.clone();
                                for av in self.live2d_state.available_avatars.iter().take(6) {
                                    let is_cur = av.id == active_id;
                                    let lbl = if av.name.trim().is_empty() {
                                        av.id.as_str()
                                    } else {
                                        av.name.as_str()
                                    };
                                    if ui_kit::interactive_chip(
                                        ui,
                                        &tp,
                                        lbl,
                                        is_cur,
                                        tp.accent_primary,
                                    )
                                    .clicked()
                                    {
                                        pick_avatar = Some(av.id.clone());
                                    }
                                }
                            }
                        });

                        ui.add_space(10.0);

                        // 2. 调整称呼
                        ui.label(ui_kit::bold_text("怎么称呼你", 12.5, tp.text_primary));
                        ui.add_space(4.0);
                        let call_resp = ui.add(
                            egui::TextEdit::singleline(&mut self.role_quick_prefs.call_me)
                                .hint_text("例如：叫我船长 / 老师 / 老板")
                                .desired_width(ui.available_width()),
                        );
                        if call_resp.changed() {
                            prefs_dirty = true;
                        }

                        ui.add_space(10.0);

                        // 3. 回应方式偏好
                        ui.label(ui_kit::bold_text("回应方式偏好", 12.5, tp.text_primary));
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                            for (key, label) in [
                                ("concise", "简洁直接"),
                                ("warm", "温暖陪伴"),
                                ("thorough", "细致严谨"),
                            ] {
                                let selected = self.role_quick_prefs.response_style == key;
                                if ui_kit::interactive_chip(
                                    ui,
                                    &tp,
                                    label,
                                    selected,
                                    tp.accent_secondary,
                                )
                                .clicked()
                                {
                                    self.role_quick_prefs.response_style = key.to_string();
                                    prefs_dirty = true;
                                }
                            }
                        });

                        ui.add_space(10.0);

                        // 4. 声音 / 桌宠开关
                        ui.horizontal(|ui| {
                            let mut sound_on = self.role_quick_prefs.sound_enabled;
                            if ui_kit::toggle_pill_switch(
                                ui,
                                &mut sound_on,
                                "声音与播报",
                                tp.accent_primary,
                            )
                            .changed()
                            {
                                self.role_quick_prefs.sound_enabled = sound_on;
                                prefs_dirty = true;
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui_kit::interactive_chip(
                                    ui,
                                    &tp,
                                    "试声",
                                    false,
                                    tp.accent_secondary,
                                )
                                .on_hover_text("试听当前角色语音播报")
                                .clicked()
                                {
                                    trigger_voice_test = true;
                                }
                            });
                        });
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            let mut pet_on = self.floating_companion_open;
                            if ui_kit::toggle_pill_switch(
                                ui,
                                &mut pet_on,
                                "桌面悬浮桌宠",
                                tp.accent_highlight,
                            )
                            .changed()
                            {
                                toggle_floating = true;
                            }
                        });

                        ui.add_space(12.0);
                        paint_fading_hairline(
                            ui.painter(),
                            ui.max_rect().left(),
                            ui.max_rect().right(),
                            ui.cursor().top(),
                            0.8,
                            palette::with_alpha(tp.hairline, 140),
                        );
                        ui.add_space(10.0);

                        // 5. 醒目直达入口：进入全屏灵境舞台 & 系统体征
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                            if action_pill_button(
                                ui,
                                Some(IconKind::Galaxy),
                                "进入全屏灵境舞台",
                                tp.accent_primary,
                                true,
                                self.elapsed,
                            )
                            .clicked()
                            {
                                enter_stage = true;
                                close_popover = true;
                            }
                            if action_pill_button(
                                ui,
                                Some(IconKind::VitalPulse),
                                "系统体征",
                                tp.accent_secondary,
                                false,
                                self.elapsed,
                            )
                            .clicked()
                            {
                                enter_vital = true;
                                close_popover = true;
                            }
                        });
                    });
                let pop_rect = inner.response.rect;
                let hover_pos = ctx
                    .input(|i| i.pointer.hover_pos())
                    .filter(|&m| pop_rect.expand(36.0).contains(m));
                let mut pop_st = soul_gfx::SdfSurfaceStyle::from_theme(
                    &tp,
                    Some(if tp.use_chamfer { 4.0 } else { 14.0 }),
                    Some(card_bg),
                    Some(tp.accent_primary),
                    None,
                    !ion_focus && !self.low_power_lite_mode,
                    hover_pos,
                );
                if ion_focus || self.low_power_lite_mode {
                    pop_st.blur_layer = soul_gfx::BlurSourceLayer::None;
                    pop_st.refraction_strength = 0.0;
                    pop_st.shadow_blur = 0.0;
                } else {
                    pop_st.blur_layer = soul_gfx::BlurSourceLayer::L1StageBackdrop;
                    pop_st.refraction_strength = tp
                        .glass_refraction
                        .max(if tp.is_light { 0.28 } else { 0.38 });
                    pop_st.shimmer_strength = pop_st.shimmer_strength.max(0.46);
                    pop_st.shadow_blur = 18.0;
                }
                pop_st.border_width = 0.9;
                pop_st.border_color =
                    palette::with_alpha(tp.border_glass, if tp.is_light { 156 } else { 112 });
                soul_gfx::paint_sdf_surface_into_slot(ui.painter(), bg_slot, pop_rect, &pop_st);
            });

        // 点击弹层与头像触发区之外自动收起
        let clicked_outside = ctx.input(|i| {
            i.pointer.any_pressed()
                && i.pointer.interact_pos().is_some_and(|p| {
                    !area_resp.response.rect.expand(2.0).contains(p)
                        && !anchor_rect.expand(4.0).contains(p)
                })
        });
        if clicked_outside || close_popover {
            self.role_quick_popover_open = false;
        }
        if let Some(av_id) = pick_avatar {
            self.live2d_state.active_avatar_id = av_id.clone();
            self.api.select_avatar(av_id, None);
            self.show_toast("已切换当前角色形象", true);
        }
        if prefs_dirty {
            let _ = save_desktop_role_quick_prefs(&self.prefs_dir, &self.role_quick_prefs);
        }
        if trigger_voice_test {
            if let Err(err) = self.soulrig.start_voice_test(None) {
                self.show_toast(format!("试声暂不可用：{err}"), false);
            }
        }
        if toggle_floating {
            self.toggle_floating_companion(ctx);
        }
        if enter_stage {
            self.stage_sub_tab = StageSubTab::Live2D;
            self.switch_to_tab(WorkspaceTab::Stage);
        } else if enter_vital {
            self.stage_sub_tab = StageSubTab::Vital;
            self.switch_to_tab(WorkspaceTab::Stage);
        }
    }

    /// 方案 B「工具」统一聚合容器：
    /// 宽屏左侧 `180px` 紧凑导航轨（窄屏自动降级顶部单行光刃条）承载 4 大直觉子区：
    /// `自动化`（原 Events/AuraBot/QQ）、`协作`（原 Team/Swarm v2/委员会/聊天室）、
    /// `扩展`（原 PluginsHub/插件工坊/MCP/联邦）、`治理`（JOUSKA 四大运维台账）。
    fn render_tools_workspace(&mut self, ctx: &egui::Context, ui: &mut Ui) {
        let tp = active_palette();
        let active_sec = if self.tools_governance_active {
            ToolsSubSection::Governance
        } else {
            match self.tab {
                WorkspaceTab::Events => ToolsSubSection::Automation,
                WorkspaceTab::Team | WorkspaceTab::Committee => ToolsSubSection::Collaboration,
                WorkspaceTab::PluginsHub => ToolsSubSection::Extensions,
                _ => self.tools_sub_section,
            }
        };
        let avail = ui.available_rect_before_wrap();
        let mut pick_sec: Option<ToolsSubSection> = None;

        if avail.width() >= 780.0 {
            // 协作区自带左栏群聊列或视口偏窄（< 1280pt）时，工具左轨自动收为 64px 紧凑图标轨，立省 116px 横向呼吸空间
            let compact_tools_rail =
                active_sec == ToolsSubSection::Collaboration || avail.width() < 1280.0;
            let rail_w: f32 = if compact_tools_rail { 64.0 } else { 180.0 };
            let gap: f32 = if compact_tools_rail { 8.0 } else { 12.0 };
            let rail_rect =
                Rect::from_min_size(avail.min, vec2(rail_w, avail.height().max(120.0)));
            let body_rect = Rect::from_min_max(
                pos2(rail_rect.right() + gap, avail.top()),
                avail.max,
            );
            spotlight_tour::record_module_subtab_rect(ctx, rail_rect);

            let ion_mode = self.effective_ion_window_mode();
            let ion_focus = ion::is_focus_solid_canvas(ion_mode);
            let rail_alpha = if ion_focus || self.low_power_lite_mode {
                255
            } else if tp.is_light {
                214
            } else {
                182
            };
            ui.allocate_new_ui(
                egui::UiBuilder::new()
                    .max_rect(rail_rect)
                    .layout(Layout::top_down(Align::Min)),
                |ui| {
                    let rail_bg_slot = ui.painter().add(Shape::Noop);
                    let rail_ind_slot = ui.painter().add(Shape::Noop);
                    let mut active_row_rect: Option<(Rect, Color32)> = None;
                    let rail_inner = Frame::NONE
                        .inner_margin(if compact_tools_rail {
                            Margin::symmetric(5, 10)
                        } else {
                            Margin::symmetric(10, 12)
                        })
                        .show(ui, |ui| {
                            ui.set_min_height((rail_rect.height() - 24.0).max(80.0));
                            if compact_tools_rail {
                                ui.vertical_centered(|ui| {
                                    ui.label(ui_kit::bold_text("工具", 12.5, tp.text_primary));
                                });
                                ui.add_space(8.0);
                            } else {
                                ui.label(ui_kit::bold_text("工具", 15.0, tp.text_primary));
                                ui.add_space(2.0);
                                ui.label(
                                    RichText::new("自动化 · 协作 · 扩展 · 治理")
                                        .size(theme::scaled_px(12.0))
                                        .color(tp.text_muted),
                                );
                                ui.add_space(10.0);
                            }
                            for sec in ToolsSubSection::ALL {
                                let is_cur = active_sec == sec;
                                let accent = sec.accent();
                                let row_w = ui.available_width();
                                let (r, resp) =
                                    ui.allocate_exact_size(vec2(row_w, 48.0), Sense::click());
                                if resp.hovered() {
                                    ctx.set_cursor_icon(CursorIcon::PointingHand);
                                }
                                if is_cur {
                                    active_row_rect = Some((r, accent));
                                }
                                if ui.is_rect_visible(r) {
                                    if !is_cur && resp.hovered() {
                                        let hover_a = if tp.is_light { 14 } else { 22 };
                                        ui.painter().rect_filled(
                                            r,
                                            CornerRadius::same(if tp.use_chamfer { 3 } else { 9 }),
                                            palette::with_alpha(accent, hover_a),
                                        );
                                    }
                                    if compact_tools_rail {
                                        paint_icon(
                                            ui.painter(),
                                            pos2(r.center().x, r.top() + 17.0),
                                            15.5,
                                            sec.icon(),
                                            if is_cur { accent } else { tp.text_secondary },
                                            self.elapsed,
                                        );
                                        ui.painter().text(
                                            pos2(r.center().x, r.top() + 36.0),
                                            Align2::CENTER_CENTER,
                                            sec.label_zh(),
                                            FontId::new(
                                                theme::scaled_px(12.0),
                                                if is_cur {
                                                    theme::bold_family_for(ctx)
                                                } else {
                                                    egui::FontFamily::Proportional
                                                },
                                            ),
                                            if is_cur { tp.text_primary } else { tp.text_secondary },
                                        );
                                    } else {
                                        let icon_c = pos2(r.left() + 20.0, r.center().y);
                                        paint_icon(
                                            ui.painter(),
                                            icon_c,
                                            15.5,
                                            sec.icon(),
                                            if is_cur { accent } else { tp.text_secondary },
                                            self.elapsed,
                                        );
                                        let tx = r.left() + 34.0;
                                        ui.painter().text(
                                            pos2(tx, r.top() + 16.0),
                                            Align2::LEFT_CENTER,
                                            sec.label_zh(),
                                            FontId::new(
                                                theme::scaled_px(13.5),
                                                if is_cur {
                                                    theme::bold_family_for(ctx)
                                                } else {
                                                    egui::FontFamily::Proportional
                                                },
                                            ),
                                            if is_cur { tp.text_primary } else { tp.text_secondary },
                                        );
                                        ui.painter().text(
                                            pos2(tx, r.top() + 33.5),
                                            Align2::LEFT_CENTER,
                                            sec.subtitle_zh(),
                                            FontId::proportional(theme::scaled_px(12.0)),
                                            tp.text_muted,
                                        );
                                    }
                                }
                                let resp = if compact_tools_rail {
                                    resp.on_hover_text(format!(
                                        "{} — {}",
                                        sec.label_zh(),
                                        sec.subtitle_zh()
                                    ))
                                } else {
                                    resp
                                };
                                match sec {
                                    ToolsSubSection::Automation => {
                                        self.spotlight_tour.anchors.tab_events = Some(r);
                                    }
                                    ToolsSubSection::Collaboration => {
                                        self.spotlight_tour.anchors.tab_team = Some(r);
                                    }
                                    ToolsSubSection::Extensions => {
                                        self.spotlight_tour.anchors.tab_plugins = Some(r);
                                    }
                                    ToolsSubSection::Governance => {}
                                }
                                if resp.clicked() && !is_cur {
                                    pick_sec = Some(sec);
                                }
                                ui.add_space(4.0);
                            }
                        });
                    // 145ms SpringPool(SNAPPY_TAB) 滑动光刃与轻底雾指示器（Focus/Off 0ms 瞬切）
                    if let Some((target_r, accent)) = active_row_rect {
                        let motion = theme::active_motion_mode();
                        let (ind_y, ind_h) = if ion_focus
                            || self.low_power_lite_mode
                            || motion != theme::MotionMode::Full
                        {
                            self.spring_pool.snap("tools_rail_ind_y", target_r.top());
                            self.spring_pool.snap("tools_rail_ind_h", target_r.height());
                            (target_r.top(), target_r.height())
                        } else {
                            (
                                self.spring_pool.animate_channel(
                                    "tools_rail_ind_y",
                                    target_r.top(),
                                    target_r.top(),
                                    ui_motion::SpringConfig::SNAPPY_TAB,
                                    ui_motion::MotionChannel::SpatialGeometry,
                                ),
                                self.spring_pool.animate_channel(
                                    "tools_rail_ind_h",
                                    target_r.height(),
                                    target_r.height(),
                                    ui_motion::SpringConfig::SNAPPY_TAB,
                                    ui_motion::MotionChannel::SpatialGeometry,
                                ),
                            )
                        };
                        let ind_rect = Rect::from_min_size(
                            pos2(target_r.left(), ind_y),
                            vec2(target_r.width(), ind_h.max(24.0)),
                        );
                        let bg_a = if tp.is_light { 26 } else { 36 };
                        let blade = Rect::from_min_max(
                            pos2(ind_rect.left() + 2.0, ind_rect.top() + 9.0),
                            pos2(ind_rect.left() + 5.0, ind_rect.bottom() - 9.0),
                        );
                        ui.painter().set(
                            rail_ind_slot,
                            Shape::Vec(vec![
                                Shape::rect_filled(
                                    ind_rect,
                                    CornerRadius::same(if tp.use_chamfer { 3 } else { 9 }),
                                    palette::with_alpha(accent, bg_a),
                                ),
                                Shape::rect_filled(blade, CornerRadius::same(2), accent),
                            ]),
                        );
                    }
                    let mut rail_st = soul_gfx::SdfSurfaceStyle::from_theme(
                        &tp,
                        Some(if tp.use_chamfer { 4.0 } else { 12.0 }),
                        Some(palette::with_alpha(tp.surface_0, rail_alpha)),
                        Some(tp.accent_primary),
                        None,
                        !ion_focus && !self.low_power_lite_mode,
                        None,
                    );
                    if ion_focus || self.low_power_lite_mode {
                        rail_st.blur_layer = soul_gfx::BlurSourceLayer::None;
                        rail_st.refraction_strength = 0.0;
                    } else {
                        rail_st.blur_layer = soul_gfx::BlurSourceLayer::L1StageBackdrop;
                        rail_st.refraction_strength = tp
                            .glass_refraction
                            .max(if tp.is_light { 0.24 } else { 0.34 });
                        rail_st.shimmer_strength = rail_st.shimmer_strength.max(0.36);
                    }
                    rail_st.border_width = 0.85;
                    rail_st.border_color =
                        palette::with_alpha(tp.hairline, if tp.is_light { 112 } else { 72 });
                    soul_gfx::paint_sdf_surface_into_slot(
                        ui.painter(),
                        rail_bg_slot,
                        rail_inner.response.rect,
                        &rail_st,
                    );
                },
            );

            ui.allocate_new_ui(
                egui::UiBuilder::new()
                    .max_rect(body_rect)
                    .layout(Layout::top_down(Align::Min)),
                |ui| {
                    self.render_tools_sub_section_body(ctx, ui, active_sec);
                },
            );
            ui.advance_cursor_after_rect(avail);
        } else {
            // 窄窗自适应：顶部单行无框光刃 4 子区切换条
            if let Some(sub) = render_frameless_subtab_bar(
                ui,
                &ToolsSubSection::ALL,
                active_sec,
                ToolsSubSection::icon,
                ToolsSubSection::label_zh,
                ToolsSubSection::accent,
                self.elapsed,
            ) {
                pick_sec = Some(sub);
            }
            ui.add_space(8.0);
            self.render_tools_sub_section_body(ctx, ui, active_sec);
        }

        if let Some(next_sec) = pick_sec {
            self.select_tools_sub_section(next_sec);
        }
    }

    fn render_tools_sub_section_body(
        &mut self,
        ctx: &egui::Context,
        ui: &mut Ui,
        active_sec: ToolsSubSection,
    ) {
        let tp = active_palette();
        match active_sec {
            ToolsSubSection::Automation => {
                render_events_panel(ui, &self.api, &mut self.events, self.elapsed);
            }
            ToolsSubSection::Collaboration => match self.team_view_tab {
                TeamViewTab::Unified => {
                    render_team_panel(ui, &self.api, &mut self.panels, self.elapsed)
                }
                TeamViewTab::ChatRoom => panels::render_chat_room_panel(
                    ui,
                    &self.api,
                    &mut self.panels.chat_room,
                    self.elapsed,
                ),
                TeamViewTab::Committee => {
                    ui.horizontal(|ui| {
                        if action_pill_button(
                            ui,
                            Some(IconKind::FederationMesh),
                            "<- 返回团队群聊",
                            tp.accent_primary,
                            true,
                            self.elapsed,
                        )
                        .clicked()
                        {
                            self.team_view_tab = TeamViewTab::Unified;
                            self.fetch_team_view_subtab(TeamViewTab::Unified);
                        }
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new("委员会 14 态矢量状态机与任务 DAG 详图")
                                .size(theme::scaled_px(theme::type_scale::CAPTION))
                                .color(tp.text_secondary),
                        );
                    });
                    ui.add_space(8.0);
                    render_committee_panel(ui, &self.api, &mut self.panels, self.elapsed);
                }
            },
            ToolsSubSection::Extensions => self.render_plugins_hub_workspace(ctx, ui),
            ToolsSubSection::Governance => {
                render_governance_panel(
                    ui,
                    &mut self.governance_panel,
                    self.health.as_ref(),
                    self.elapsed,
                );
            }
        }
    }

    /// 渲染 JOUSKA v3.2 左侧 01–09 旗舰大模型换魂色环 + 攻/立双画风速切 + `✦` 一键纯赏壁纸悬浮液璃竖岛。
    /// 仅在 P3R Reload 主题且非低功耗/非纯赏/非 Zen/非 ION Focus 模式下显现，零 GPU 浪费。
    fn render_p3r_soul_dock(&mut self, ctx: &egui::Context) {
        if self.low_power_lite_mode
            || self.pure_wallpaper_mode
            || self.role_quick_popover_open
            || self.wallpaper_mount.is_some()
            || ion::is_focus_solid_canvas(self.effective_ion_window_mode())
            || active_theme() != ThemeId::P3rReload
        {
            return;
        }
        let tp = active_palette();
        let (active_cast, active_style) = self.current_p3r_cast_and_style();
        let screen = ctx.screen_rect();
        let dock_h = 420.0_f32;
        let dock_y = ((screen.height() - dock_h) * 0.52)
            .clamp(62.0, (screen.height() - dock_h - 36.0).max(62.0));
        // TideArc 存在 248px 左侧蓝图侧边栏（记忆档案 / 系统校准手册）时，将 P3R 换魂色环自动停靠至右侧边缘，
        // 避免遮挡侧边栏序号与导航文字（遵守 JOUSKA LG-003 零遮挡红线）。
        let has_left_arc_sidebar = self.shell_mode == DesktopShellMode::TideArc
            && self.tide_r2.view == tide_r2::TideR2View::Workspace
            && matches!(self.tab, WorkspaceTab::Echo | WorkspaceTab::Settings);
        let dock_x = p3r_soul_dock_pos_x(screen, has_left_arc_sidebar);

        let mut pick_cast: Option<&'static str> = None;
        let mut toggle_style = false;
        let mut enter_pure = false;

        egui::Area::new(Id::new("jouska_p3r_soul_dock"))
            .order(Order::Foreground)
            .fixed_pos(pos2(dock_x, dock_y))
            .show(ctx, |ui| {
                let bg_slot = ui.painter().add(Shape::Noop);
                let inner = Frame::NONE
                    .inner_margin(Margin::symmetric(5, 8))
                    .show(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.spacing_mut().item_spacing.y = 3.0;

                            // 01–09 旗舰大模型紧凑垂直色环
                            for spec in &ui_assets::P3R_CHARACTER_SPECS {
                                let norm_spec =
                                    theme::normalize_p3r_cast_id(spec.id).unwrap_or(spec.id);
                                let is_active = norm_spec.eq_ignore_ascii_case(&active_cast);
                                let col = Color32::from_rgb(
                                    spec.accent_rgb[0],
                                    spec.accent_rgb[1],
                                    spec.accent_rgb[2],
                                );
                                let (r, resp) =
                                    ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click());
                                if resp.hovered() {
                                    ctx.set_cursor_icon(CursorIcon::PointingHand);
                                }
                                let c = r.center();
                                if is_active {
                                    let pulse = 0.5 + 0.5 * (self.elapsed * 2.8).sin();
                                    paint_radial_glow(ui.painter(), c, 11.0 + pulse * 2.0, col, 96);
                                    ui.painter()
                                        .circle_stroke(c, 8.4, Stroke::new(1.7_f32, col));
                                    ui.painter().circle_filled(c, 5.2, col);
                                    ui.painter().circle_filled(
                                        c,
                                        2.0,
                                        Color32::from_rgba_unmultiplied(248, 253, 255, 225),
                                    );
                                } else {
                                    let rad = if resp.hovered() { 6.2 } else { 4.8 };
                                    if resp.hovered() {
                                        ui.painter().circle_stroke(
                                            c,
                                            8.0,
                                            Stroke::new(1.2_f32, palette::with_alpha(col, 210)),
                                        );
                                    }
                                    ui.painter().circle_filled(
                                        c,
                                        rad,
                                        palette::with_alpha(
                                            col,
                                            if resp.hovered() { 245 } else { 190 },
                                        ),
                                    );
                                }
                                let tip = format!(
                                    "{:02} {} · {}",
                                    spec.order,
                                    spec.display_name_zh,
                                    if is_active {
                                        "当前激活角色"
                                    } else {
                                        "点击一键换魂"
                                    }
                                );
                                if resp.on_hover_text(tip).clicked() {
                                    pick_cast = Some(spec.id);
                                }
                            }

                            // 细分隔线
                            let (sep_r, _) =
                                ui.allocate_exact_size(vec2(18.0, 4.0), Sense::hover());
                            ui.painter().line_segment(
                                [
                                    pos2(sep_r.left(), sep_r.center().y),
                                    pos2(sep_r.right(), sep_r.center().y),
                                ],
                                Stroke::new(1.0_f32, palette::with_alpha(tp.border_glass, 145)),
                            );

                            // 「攻 / 立」双画风一键速切按钮
                            let is_allout = active_style == ui_assets::P3rWallpaperStyle::AllOut;
                            let style_char = if is_allout { "攻" } else { "立" };
                            let style_col = if is_allout {
                                tp.accent_primary
                            } else {
                                tp.accent_highlight
                            };
                            let (sr, sresp) =
                                ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click());
                            if sresp.hovered() {
                                ctx.set_cursor_icon(CursorIcon::PointingHand);
                            }
                            ui.painter().rect_filled(
                                sr,
                                CornerRadius::same(8),
                                palette::with_alpha(
                                    style_col,
                                    if sresp.hovered() { 44 } else { 18 },
                                ),
                            );
                            ui.painter().rect_stroke(
                                sr,
                                CornerRadius::same(8),
                                Stroke::new(
                                    0.85_f32,
                                    palette::with_alpha(
                                        style_col,
                                        if sresp.hovered() { 132 } else { 52 },
                                    ),
                                ),
                                StrokeKind::Inside,
                            );
                            ui.painter().text(
                                sr.center(),
                                Align2::CENTER_CENTER,
                                style_char,
                                FontId::proportional(13.0),
                                tp.text_primary,
                            );
                            let style_tip = if is_allout {
                                "当前画风：16:9 总攻击 (攻)
点击速切至「负空间立绘 (立)」"
                            } else {
                                "当前画风：负空间立绘 (立)
点击速切至「16:9 总攻击 (攻)」"
                            };
                            if sresp.on_hover_text(style_tip).clicked() {
                                toggle_style = true;
                            }

                            // ✦ 一键纯赏壁纸按钮
                            let (pr, presp) =
                                ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click());
                            if presp.hovered() {
                                ctx.set_cursor_icon(CursorIcon::PointingHand);
                            }
                            let star_col = tp.accent_highlight;
                            if presp.hovered() {
                                ui.painter().rect_filled(
                                    pr,
                                    CornerRadius::same(7),
                                    palette::with_alpha(star_col, 48),
                                );
                            }
                            if presp.hovered() {
                                ui.painter().rect_stroke(
                                    pr,
                                    CornerRadius::same(9),
                                    Stroke::new(1.0_f32, palette::with_alpha(star_col, 145)),
                                    StrokeKind::Inside,
                                );
                            }
                            paint_four_star_vec(
                                ui.painter(),
                                pr.center(),
                                5.8,
                                if presp.hovered() {
                                    tp.text_primary
                                } else {
                                    star_col
                                },
                            );
                            if presp
                                .on_hover_text(
                                    "一键纯赏高清壁纸（隐藏前景面板，按 Esc 或点击右下角恢复）",
                                )
                                .clicked()
                            {
                                enter_pure = true;
                            }
                        });
                    });

                let dock_rect = inner.response.rect;
                let mut dst = soul_gfx::SdfSurfaceStyle::from_theme(
                    &tp,
                    Some(16.0),
                    Some(palette::with_alpha(tp.bg_glass_strong, 156)),
                    Some(tp.accent_primary),
                    None,
                    true,
                    ctx.input(|i| i.pointer.hover_pos())
                        .filter(|&m| dock_rect.expand(24.0).contains(m)),
                );
                dst.shape = soul_gfx::ClipShape::RoundedRect { radius: 16.0 };
                dst.blur_layer = soul_gfx::BlurSourceLayer::L1StageBackdrop;
                dst.refraction_strength = tp.glass_refraction.max(0.36);
                dst.shimmer_strength = dst.shimmer_strength.max(0.40);
                dst.border_width = 0.75;
                dst.border_color = palette::with_alpha(tp.border_glass, 78);
                dst.shadow_blur = 12.0;
                soul_gfx::paint_sdf_surface_into_slot(ui.painter(), bg_slot, dock_rect, &dst);
            });

        if let Some(cid) = pick_cast {
            self.switch_p3r_soul_cast(ctx, cid, None);
        } else if toggle_style {
            self.toggle_p3r_wallpaper_style(ctx);
        } else if enter_pure {
            self.pure_wallpaper_mode = true;
            ctx.request_repaint();
        }
    }

    /// ✦ 纯赏壁纸模式右下角极简半透明恢复胶囊（按 Esc 或点击立即恢复原画面）。
    fn render_pure_wallpaper_exit_pill(&mut self, ctx: &egui::Context) {
        if !self.pure_wallpaper_mode {
            return;
        }
        let tp = active_palette();
        let mut exit_clicked = false;

        egui::Area::new(Id::new("pure_wallpaper_exit_capsule"))
            .order(Order::Foreground)
            .anchor(Align2::RIGHT_BOTTOM, vec2(-18.0, -18.0))
            .show(ctx, |ui| {
                let bg_slot = ui.painter().add(Shape::Noop);
                let inner = Frame::NONE
                    .inner_margin(Margin::symmetric(14, 7))
                    .show(ui, |ui| {
                        ui.horizontal_centered(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let (star_r, _) =
                                ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                            paint_four_star_vec(
                                ui.painter(),
                                star_r.center(),
                                5.2,
                                tp.accent_primary,
                            );
                            ui.label(
                                RichText::new("纯赏壁纸 · 按 Esc 或点击恢复")
                                    .font(FontId::proportional(11.5))
                                    .color(tp.text_primary),
                            );
                        });
                    });
                let pill_rect = inner.response.rect;
                let resp = ui.interact(
                    pill_rect,
                    Id::new("pure_wallpaper_exit_capsule_click"),
                    Sense::click(),
                );
                if resp.hovered() {
                    ctx.set_cursor_icon(CursorIcon::PointingHand);
                }
                if resp.clicked() {
                    exit_clicked = true;
                }
                let hovered = resp.hovered();
                let mut st = soul_gfx::SdfSurfaceStyle::from_theme(
                    &tp,
                    Some((pill_rect.height() * 0.5).clamp(12.0, 18.0)),
                    Some(palette::with_alpha(
                        tp.bg_glass_strong,
                        if hovered { 212 } else { 154 },
                    )),
                    Some(tp.accent_primary),
                    None,
                    hovered,
                    None,
                );
                st.shape = soul_gfx::ClipShape::RoundedRect {
                    radius: (pill_rect.height() * 0.5).clamp(12.0, 18.0),
                };
                st.blur_layer = soul_gfx::BlurSourceLayer::L1StageBackdrop;
                st.refraction_strength = tp.glass_refraction.max(0.34);
                st.shimmer_strength = st.shimmer_strength.max(0.38);
                st.shadow_blur = 12.0;
                soul_gfx::paint_sdf_surface_into_slot(ui.painter(), bg_slot, pill_rect, &st);
            });

        if exit_clicked {
            self.pure_wallpaper_mode = false;
            ctx.request_repaint();
        }
    }

    /// 渲染底部七曜变形状态栏：
    /// - `01 ObsidianPrism`：碳黑战术底栏 + 翡翠棱镜微标 + 等宽 `SYSTEM ONLINE` / `CORE UPTIME` + 右下 16 段斜线 `LOAD` 指示条（末段信号橙）；
    /// - `03 NeoCeladonEditorial` & `08 SunlitConservatory`：纯净宣纸/奶油纸底 + `0.65px` 乌丝栏细线 + 清爽无框文字轻触热区；
    /// - `09 AstrolabeLattice`：香槟金 0.75px 顶线 + 矢量菱形刻度；
    /// - 全主题均保留 Web 面板与 `Ctrl+K` 指令板直达入口与实时 Toast。
    fn render_bottom_chrome(&mut self, ctx: &egui::Context) {
        let tp = active_palette();
        let cur_theme = active_theme();
        let is_obsidian = cur_theme == ThemeId::ObsidianPrism;
        let is_paper = matches!(
            cur_theme,
            ThemeId::NeoCeladonEditorial
                | ThemeId::SunlitConservatory
                | ThemeId::WeaveLinenDay
                | ThemeId::WeaveIndigoNight
        );
        let is_astrolabe = cur_theme == ThemeId::AstrolabeLattice;

        let mut open_web_clicked = false;
        let mut open_lingxi_clicked = false;
        let mut open_setup_wizard_clicked = false;
        let mut open_spotlight_tour_clicked = false;
        let mut open_feedback_clicked = false;
        let mut toggle_lite_mode_clicked: Option<bool> = None;
        let mut update_pill_clicked: Option<UpdatePillClick> = None;
        let lite_mode_on = self.low_power_lite_mode;
        let global_hk = self.hotkey_service.is_registered();

        let bottom_fill = if is_obsidian || is_paper {
            tp.surface_0
        } else {
            tp.bg_chrome
        };

        egui::TopBottomPanel::bottom("bottom_status")
            .exact_height(if crate::ion::active(&tp) { 31.0 } else { 26.0 })
            .frame(
                Frame::NONE
                    .fill(bottom_fill)
                    .inner_margin(Margin::symmetric(12, 2)),
            )
            .show(ctx, |ui| {
                let bar_rect = ui.max_rect().expand2(vec2(12.0, 2.0));
                self.spotlight_tour.anchors.bottom_status = Some(bar_rect);
                let top_line_col = if is_paper {
                    tp.hairline
                } else if is_astrolabe {
                    palette::with_alpha(tp.accent_primary, 132)
                } else {
                    palette::with_alpha(tp.hairline, 155)
                };
                let top_line_w = if is_paper {
                    0.65_f32
                } else if is_astrolabe {
                    0.75_f32
                } else {
                    tp.border_width.max(0.5)
                };
                ui.painter().line_segment(
                    [
                        pos2(bar_rect.left(), bar_rect.top() + 0.5),
                        pos2(bar_rect.right(), bar_rect.top() + 0.5),
                    ],
                    Stroke::new(top_line_w, top_line_col),
                );

                let narrow_bar = bar_rect.width() < 1160.0;
                let compact_bar = bar_rect.width() < 920.0;
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = if compact_bar {
                        5.0
                    } else if narrow_bar {
                        6.0
                    } else {
                        8.0
                    };

                    if is_obsidian {
                        // 01 玄曜终末战术左下状态列
                        let (pr, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                        paint_emerald_prism_logo(ui.painter(), pr.center(), 6.0, tp.accent_primary);
                        let sys_txt = if compact_bar {
                            if self.online {
                                "ONLINE".to_string()
                            } else {
                                "STANDBY".to_string()
                            }
                        } else if self.online {
                            format!("SYSTEM ONLINE · STABLE v{APP_VERSION}")
                        } else {
                            format!("SYSTEM STANDBY · v{APP_VERSION}")
                        };
                        ui.label(
                            RichText::new(sys_txt)
                                .font(FontId::monospace(11.0))
                                .color(tp.text_secondary),
                        );
                        if !narrow_bar {
                            paint_thin_vertical_sep(ui, 12.0, palette::with_alpha(tp.hairline, 125));
                            let uptime_txt = self
                                .status
                                .as_ref()
                                .and_then(|s| s.core.as_ref())
                                .and_then(|c| c.uptime_sec)
                                .map(|sec| {
                                    let h = sec / 3600;
                                    let m = (sec % 3600) / 60;
                                    let s = sec % 60;
                                    format!("CORE UPTIME: {h:02}:{m:02}:{s:02}")
                                })
                                .unwrap_or_else(|| self.lifecycle.status_label());
                            ui.label(
                                RichText::new(uptime_txt)
                                    .font(FontId::monospace(11.0))
                                    .color(tp.text_muted),
                            );
                        }
                    } else {
                        if is_astrolabe {
                            let (dr, _) = ui.allocate_exact_size(vec2(10.0, 14.0), Sense::hover());
                            paint_diamond_outline_vec(
                                ui.painter(),
                                dr.center(),
                                3.6,
                                tp.accent_primary,
                                0.9,
                            );
                        }
                        render_micro_badge(
                            ui,
                            Some(theme_icon_for(cur_theme)),
                            cur_theme.short_label_zh(),
                            tp.accent_primary,
                            self.elapsed,
                        );
                        if !narrow_bar {
                            render_micro_dot(ui);
                            render_micro_badge(
                                ui,
                                Some(IconKind::Layers),
                                &self.lifecycle.status_label(),
                                tp.text_secondary,
                                self.elapsed,
                            );
                            if self.lifecycle.is_spawned_by_self() {
                                render_micro_dot(ui);
                                let stop_resp = toggle_pill_switch(
                                    ui,
                                    &mut self.lifecycle.stop_on_exit,
                                    "关窗停 Core",
                                    tp.semantic_ok,
                                )
                                .on_hover_text("关闭窗口时自动停止本客户端托管启动的 Core 进程");
                                if stop_resp.changed() {
                                    let prefs_dir = lifecycle::resolve_desktop_prefs_dir(
                                        self.cfg.app_root.as_deref(),
                                    );
                                    let _ = lifecycle::save_stop_core_on_exit_pref(
                                        &prefs_dir,
                                        self.lifecycle.stop_on_exit,
                                    );
                                }
                            }
                            render_micro_dot(ui);
                            let token_ok = self.cfg.token.is_some();
                            render_micro_badge(
                                ui,
                                Some(IconKind::Lock),
                                if token_ok { "鉴权就绪" } else { "访客只读" },
                                if token_ok {
                                    tp.semantic_ok
                                } else {
                                    tp.semantic_warn
                                },
                                self.elapsed,
                            );
                        }
                    }

                    render_micro_dot(ui);
                    if render_bottom_link_pill(
                        ui,
                        IconKind::FederationMesh,
                        "Web 面板",
                        tp.accent_secondary,
                        self.elapsed,
                    )
                    .on_hover_text(format!("在系统默认浏览器中打开 {}", self.cfg.base_url))
                    .clicked()
                    {
                        open_web_clicked = true;
                    }
                    render_micro_dot(ui);
                    let hk_tip = if global_hk {
                        "全局热键 Alt+Space 已就绪：任何窗口按 Alt+Space 即可唤起灵犀命令浮层"
                    } else {
                        "应用内按 Alt+Space 或点击此处唤起灵犀极速命令浮层"
                    };
                    if render_bottom_link_pill(
                        ui,
                        IconKind::SearchEcho,
                        if compact_bar { "指令板" } else { "指令板 Ctrl+K" },
                        tp.accent_primary,
                        self.elapsed,
                    )
                    .on_hover_text(hk_tip)
                    .clicked()
                    {
                        open_lingxi_clicked = true;
                    }
                    if !compact_bar {
                        render_micro_dot(ui);
                        if render_bottom_link_pill(
                            ui,
                            IconKind::Sparkles,
                            "新手向导",
                            tp.accent_highlight,
                            self.elapsed,
                        )
                        .on_hover_text("随时打开 AgentSoul 5 步新手向导（换肤、配大模型、建记忆索引与 QQ 联动）")
                        .clicked()
                        {
                            open_setup_wizard_clicked = true;
                        }
                        render_micro_dot(ui);
                        let tour_pill_resp = render_bottom_link_pill(
                            ui,
                            IconKind::Sparkles,
                            "界面指引",
                            tp.accent_primary,
                            self.elapsed,
                        )
                        .on_hover_text("启动聚光灯交互式界面指引，快速认识各核心功能区");
                        self.spotlight_tour.anchors.bottom_tour_btn = Some(tour_pill_resp.rect);
                        if tour_pill_resp.clicked() {
                            open_spotlight_tour_clicked = true;
                        }
                        render_micro_dot(ui);
                        if render_bottom_link_pill(
                            ui,
                            IconKind::CeladonLeaf,
                            if lite_mode_on { "极简省电: 开" } else { "极简低功耗" },
                            if lite_mode_on {
                                tp.semantic_ok
                            } else if self.hardware_rec.recommend_lite_mode {
                                tp.semantic_warn
                            } else {
                                tp.accent_secondary
                            },
                            self.elapsed,
                        )
                        .on_hover_text(if lite_mode_on {
                            "纯白极简低功耗模式已开启（零活体/零壁纸/零模糊，已释放显存）\n点击一键切回华丽活体主题"
                        } else {
                            "一键开启纯白极简低功耗模式：释放 .microrig 与 2K/4K 壁纸显存、关闭粒子与模糊着色器（预计节省 > 800 MB 显存）"
                        })
                        .clicked()
                        {
                            toggle_lite_mode_clicked = Some(!lite_mode_on);
                        }
                    }

                    let parallel_tools = self
                        .chat
                        .tool_trace
                        .iter()
                        .filter(|t| t.parallel)
                        .count();
                    if parallel_tools > 0 {
                        render_micro_dot(ui);
                        render_micro_badge(
                            ui,
                            Some(IconKind::Sparkles),
                            &format!("并行工具 {parallel_tools}"),
                            tp.accent_highlight,
                            self.elapsed,
                        );
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;

                        // 01 玄曜棱镜右下原图同款：斜线分段式负载指示条（LOAD + 16 段 45° 微斜杠，末段点亮信号橙！）
                        if is_obsidian {
                            let wm_pct = self
                                .status
                                .as_ref()
                                .and_then(|s| s.watermarks.as_ref())
                                .and_then(|w| w.lead.as_ref())
                                .and_then(|l| l.pct)
                                .map(|p| (p as f32 / 100.0).clamp(0.0, 1.0));
                            let load_ratio = wm_pct.unwrap_or_else(|| {
                                if self.online {
                                    let lat_k = self
                                        .last_latency_ms
                                        .map(|m| (m as f32 / 80.0).clamp(0.18, 0.72))
                                        .unwrap_or(0.35);
                                    (0.35 + lat_k * 0.45 + if self.chat.streaming { 0.18 } else { 0.0 })
                                        .clamp(0.25, 0.88)
                                } else {
                                    0.12
                                }
                            });
                            render_obsidian_slanted_load_meter(ui, load_ratio, &tp);
                        }

                        // v2.5 底栏常驻版本与无痛更新胶囊（v2.4.3 · 检查更新 / v2.4.3 → v2.5.0 / 更新中 42%）
                        if let Some(click) =
                            render_update_status_pill(ui, &self.update_ui, self.elapsed)
                        {
                            update_pill_clicked = Some(click);
                        }

                        // v2.6.0 底栏常驻「反馈 / 提 Issue」社区协作胶囊（窄屏 < 920pt 收进顶栏「···」避免挤裁 v4.5.0）
                        if !compact_bar {
                            let fb_col = tp.accent_secondary;
                            let fb_resp = ui.add(
                                egui::Button::new(
                                    RichText::new("反馈 / 提 Issue")
                                        .font(FontId::proportional(11.0))
                                        .color(tp.text_primary),
                                )
                                .fill(palette::mix_color(tp.surface_2, fb_col, 0.14, 215))
                                .stroke(Stroke::new(0.85_f32, palette::with_alpha(fb_col, 130)))
                                .corner_radius(CornerRadius::same(if tp.use_chamfer { 3 } else { 8 }))
                                .min_size(vec2(96.0, 20.0)),
                            );
                            if fb_resp.hovered() {
                                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                            }
                            if fb_resp
                                .on_hover_text("一键脱敏收集诊断并提交 GitHub Issue（支持 gh CLI 与浏览器降级）")
                                .clicked()
                            {
                                open_feedback_clicked = true;
                            }
                        }


                        if let Some(toast) = &self.toast {
                            let col = if toast.ok {
                                tp.semantic_ok
                            } else {
                                tp.semantic_err
                            };
                            let kind = if toast.ok {
                                IconKind::Check
                            } else {
                                IconKind::Error
                            };
                            render_toast_pill(ui, kind, &toast.text, col, self.elapsed);
                        }
                    });
                });
            });

        if open_web_clicked {
            match open_local_url_in_browser(&self.cfg.base_url) {
                Ok(()) => {
                    self.show_toast(format!("已在默认浏览器打开 {}", self.cfg.base_url), true)
                }
                Err(e) => self.show_toast(format!("打开 Web 面板失败: {e}"), false),
            }
        }
        if open_lingxi_clicked {
            self.open_lingxi_launcher();
        }
        if open_setup_wizard_clicked {
            self.open_setup_wizard();
        }
        if open_spotlight_tour_clicked {
            self.switch_to_tab(WorkspaceTab::Chat);
            self.chat.left_rail_open = true;
            self.chat.show_archived = false;
            self.spotlight_tour.start_now();
        }
        if let Some(enable_lite) = toggle_lite_mode_clicked {
            self.set_low_power_lite_mode(ctx, enable_lite, true);
        }
        if open_feedback_clicked {
            if !self.github_feedback.open {
                soul_gfx::bump_modal_rack_focus_epoch();
            }
            self.github_feedback.open_modal();
            self.github_feedback.busy = true;
            self.api.fetch_github_status(false);
        }
        if let Some(click) = update_pill_clicked {
            match click {
                UpdatePillClick::OpenModal => {
                    self.update_ui.open_modal();
                }
                UpdatePillClick::TriggerForceCheck => {
                    let act = self.update_ui.request_force_check();
                    self.apply_update_ui_actions(ctx, vec![act]);
                    self.show_toast("正在检查最新版本…", true);
                }
            }
        }
    }

    /// 渲染迷你桌面伴随态（380×540 AlwaysOnTop）：精简顶栏 + 全尺寸 Live2D 舞台 + 一行速聊直连 Harness
    fn render_companion_mode_ui(&mut self, ctx: &egui::Context, dt: f32) {
        let tp = active_palette();
        let cur_theme = active_theme();
        let mut exit_companion = false;
        let mut switch_theme_to: Option<ThemeId> = None;
        let mut unlock_passthrough = false;
        let mut jump_to_chat = false;
        let mut send_msg: Option<String> = None;
        let floating_passthrough = self.is_floating_passthrough();

        // 1. 顶部精简伴随控制条
        egui::TopBottomPanel::top("companion_top_bar")
            .exact_height(40.0)
            .frame(
                Frame::NONE
                    .fill(tp.bg_chrome)
                    .inner_margin(Margin::symmetric(10, 6)),
            )
            .show(ctx, |ui| {
                let bar_rect = ui.max_rect().expand2(vec2(10.0, 6.0));
                ui.painter().line_segment(
                    [
                        pos2(bar_rect.left(), bar_rect.bottom() - 0.5),
                        pos2(bar_rect.right(), bar_rect.bottom() - 0.5),
                    ],
                    Stroke::new(1.0_f32, palette::with_alpha(tp.border_glass, 145)),
                );
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let (dot_r, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                    let status_col = if self.online {
                        crate::theme::active_palette().semantic_ok
                    } else {
                        crate::theme::active_palette().semantic_err
                    };
                    ui.painter().circle_filled(dot_r.center(), 4.2, status_col);
                    ui.label(crate::ui_kit::bold_text(
                        cur_theme.display_name(),
                        12.5,
                        tp.text_primary,
                    ));

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 5.0;
                        if action_pill_button(
                            ui,
                            Some(IconKind::ChevronRight),
                            "展开主窗",
                            tp.accent_highlight,
                            true,
                            self.elapsed,
                        )
                        .on_hover_text("退出伴随态并恢复完整主工作台窗口")
                        .clicked()
                        {
                            exit_companion = true;
                        }
                        let t_icon = theme_icon_for(cur_theme);
                        let t_col = tp.accent_highlight;
                        if action_pill_button(ui, Some(t_icon), "", t_col, false, self.elapsed)
                            .on_hover_text(format!(
                                "一键切换至 {}",
                                cur_theme.next().display_name()
                            ))
                            .clicked()
                        {
                            switch_theme_to = Some(cur_theme.next());
                        }
                        if floating_passthrough {
                            if action_pill_button(
                                ui,
                                Some(IconKind::Lock),
                                "解穿透",
                                crate::theme::active_palette().semantic_warn,
                                true,
                                self.elapsed,
                            )
                            .on_hover_text("解除悬浮桌宠鼠标点击穿透")
                            .clicked()
                            {
                                unlock_passthrough = true;
                            }
                        }
                    });
                });
            });

        // 2. 底部一行速聊暗玻璃条
        let latest_reply: Option<(String, bool)> =
            self.chat
                .messages
                .iter()
                .rev()
                .find_map(|entry| match entry {
                    ChatEntry::Assistant {
                        text, streaming, ..
                    } if !text.trim().is_empty() || *streaming => {
                        let clean = text.replace('\n', " ");
                        let clipped: String = clean.chars().take(46).collect();
                        let label = if clean.chars().count() > 46 {
                            format!("{clipped}...")
                        } else if clipped.trim().is_empty() {
                            "正在思考并流式回复中...".to_string()
                        } else {
                            clipped
                        };
                        Some((label, *streaming))
                    }
                    _ => None,
                });

        egui::TopBottomPanel::bottom("companion_quick_chat")
            .exact_height(92.0)
            .frame(
                Frame::NONE
                    .fill(tp.bg_chrome)
                    .inner_margin(Margin::symmetric(10, 8)),
            )
            .show(ctx, |ui| {
                let bar_rect = ui.max_rect().expand2(vec2(10.0, 8.0));
                ui.painter().line_segment(
                    [
                        pos2(bar_rect.left(), bar_rect.top() + 0.5),
                        pos2(bar_rect.right(), bar_rect.top() + 0.5),
                    ],
                    Stroke::new(1.0_f32, palette::with_alpha(tp.border_glass, 145)),
                );

                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;

                    // 最新回复摘要（点击展开主窗对话台）
                    let (summary_text, is_stream) = latest_reply.unwrap_or_else(|| {
                        ("随时说一句话，直接对话 Harness 引擎".to_string(), false)
                    });
                    let summary_col = if is_stream {
                        tp.accent_highlight
                    } else {
                        tp.text_secondary
                    };
                    let sum_resp = ui
                        .add(
                            egui::Label::new(
                                RichText::new(summary_text).size(11.0).color(summary_col),
                            )
                            .truncate()
                            .sense(Sense::click()),
                        )
                        .on_hover_text("点击展开完整主窗并进入对话工作台");
                    if sum_resp.hovered() {
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                    }
                    if sum_resp.clicked() {
                        jump_to_chat = true;
                    }

                    // 速聊输入框 + 发送按钮
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let input_w = (ui.available_width() - 68.0).max(120.0);
                        let resp = ui.add_sized(
                            vec2(input_w, 30.0),
                            egui::TextEdit::singleline(&mut self.companion_input)
                                .hint_text("输入速聊消息 (Enter 发送)...")
                                .margin(Margin::symmetric(10, 6)),
                        );
                        let enter_hit =
                            resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                        let send_clicked = action_pill_button(
                            ui,
                            Some(IconKind::Sparkles),
                            "发送",
                            tp.accent_primary,
                            true,
                            self.elapsed,
                        )
                        .clicked();

                        if enter_hit || send_clicked {
                            let clean = self.companion_input.trim().to_string();
                            if !clean.is_empty() {
                                send_msg = Some(clean);
                                self.companion_input.clear();
                            }
                        }
                    });
                });
            });

        // 3. 中央 Live2D 全舞台（带 SoulRig 60fps 骨骼活体 / 双世界立绘、流式口型与主动记忆轻语气泡）
        egui::CentralPanel::default()
            .frame(Frame::NONE.fill(tp.bg_void).inner_margin(Margin::same(0)))
            .show(ctx, |ui| {
                self.floating_gl
                    .paint_drain_pending_destroy(ui.painter(), ui.max_rect());
                self.live2d_bank.ensure_loaded(ctx);
                let comp_frame_id = (ctx.cumulative_pass_nr()).max(1);
                if let Some(act) = render_live2d_stage_full(
                    ui,
                    &mut self.live2d_state,
                    &mut self.live2d_bank,
                    self.elapsed,
                    dt,
                    None,
                    Some(&mut self.soulrig),
                    Some(&mut self.stage_ctrl),
                    comp_frame_id,
                    self.online,
                    self.last_latency_ms,
                    self.chat.sessions.len(),
                ) {
                    if self.live2d_state.action != act {
                        self.live2d_state.set_action(act);
                    }
                }
            });

        if let Some(target) = switch_theme_to {
            self.apply_and_persist_theme(ctx, target);
        }
        if unlock_passthrough {
            self.unlock_floating_passthrough(ctx);
        }
        if let Some(msg) = send_msg {
            self.chat.quick_send_companion(&self.api, msg);
            self.live2d_state.set_action(Live2DAction::Think);
        }
        if jump_to_chat {
            self.toggle_companion_mode(ctx);
            self.switch_to_tab(WorkspaceTab::Chat);
        } else if exit_companion {
            self.toggle_companion_mode(ctx);
        }
    }

    /// 提案 A：灵境 ↔ 对话右翼 Live2D 共享坐标镜头推移置顶渲染层（`Order::Middle, interactable(false)`）。
    /// 复用同一套活体状态（`SoulRig` > `StageController` > `Live2DTextureBank`），0 帧黑屏、0 帧重影。
    fn render_hero_stage_morph_overlay(&mut self, ctx: &egui::Context, dt: f32, frame_id: u64) {
        let mode = theme::active_motion_mode();
        let alpha = self.hero_morph.overlay_alpha(mode);
        if alpha <= 0.01 {
            return;
        }
        let clip_rect = self.last_panel_rect;
        let cur_rect = self.hero_morph.rect_spring.current_rect();
        if !clip_rect.is_finite()
            || !cur_rect.is_finite()
            || cur_rect.width() < 24.0
            || cur_rect.height() < 24.0
        {
            return;
        }
        let tp = active_palette();
        self.live2d_bank.ensure_loaded(ctx);

        egui::Area::new(Id::new("hero_stage_morph_overlay"))
            .order(Order::Middle)
            .fixed_pos(clip_rect.min)
            .interactable(false)
            .show(ctx, |ui| {
                ui.set_min_size(clip_rect.size());
                ui.multiply_opacity(alpha);
                let painter = ui.painter().with_clip_rect(clip_rect);

                // 优先级 1：SoulRig 3D 骨骼活体
                let mut painted = false;
                if self.soulrig.is_render_active() {
                    painted = self.soulrig.paint_gl_pip(
                        &painter,
                        frame_id,
                        clip_rect,
                        cur_rect,
                        &self.live2d_state,
                        dt,
                    );
                }

                // 优先级 2：StageController (.microrig / .avloop / SinglePortraitMicro)
                if !painted {
                    let mut aff_input = stage::StageAffectiveInput::from_live2d(
                        frame_id.max(1),
                        dt,
                        &self.live2d_state,
                        self.chat.affective.current_state(),
                        self.chat.affective.current_modulation(),
                        self.chat.zen_mode,
                        &tp,
                        stage::BottomFeather::NONE,
                    );
                    aff_input.ambient.opacity = alpha;
                    let sway_x = self.live2d_state.body_sway.pos * 3.5;
                    let draw_rect = self.stage_ctrl.compute_grounded_draw_rect(cur_rect, sway_x);
                    let vp = stage::StageRenderViewport {
                        clip_rect,
                        draw_rect,
                        is_pip: false,
                    };
                    painted = self.stage_ctrl.paint_stage(&painter, vp, &aff_input);
                }

                // 优先级 3：Live2D 纹理贴底回退
                if !painted {
                    if let Some(tex) = self
                        .live2d_bank
                        .texture_for_action(self.live2d_state.action)
                    {
                        let sz = tex.size();
                        let contain = stage::compute_grounded_contain_rect(
                            cur_rect,
                            sz[0].max(1) as u32,
                            sz[1].max(1) as u32,
                            0.0,
                            0.0,
                        );
                        painter.image(
                            tex.id(),
                            contain,
                            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                            Color32::from_rgba_unmultiplied(
                                255,
                                255,
                                255,
                                (255.0 * alpha).round() as u8,
                            ),
                        );
                    }
                }
            });
    }

    /// 渲染全局 / 应用内 `Ctrl+K` / `Alt+Space` Command Palette（融合升级灵犀极速唤起）：
    /// - 居中 `620px` Liquid Glass 液态玻璃浮窗 + Raycast `kbd_chip` 键帽
    /// - 全键盘 `Up/Down/Enter/Tab/Esc` 模糊检索（会话 / Slash 命令 / 八曜主题 / 工作台 / ECHO / 3D 动作）
    /// - 八曜主题实时无闪预览，`Esc` 或点击外部无痕还原原主题
    fn render_lingxi_launcher_overlay(&mut self, ctx: &egui::Context) {
        let echo_hits = self
            .panels
            .echo_search_result
            .as_ref()
            .map(|r| r.results.as_slice())
            .unwrap_or(&[]);

        let pal_ctx = command_palette::PaletteContext {
            sessions: &self.chat.sessions,
            active_session_id: self.chat.selected_session_id.as_deref(),
            echo_hits,
            floating_open: self.floating_companion_open,
            companion_mode: self.companion_mode,
            inspector_open: self.chat.inspector.open,
            zen_mode: self.chat.zen_mode,
            elapsed: self.elapsed,
        };

        let out = command_palette::render_command_palette(ctx, &mut self.palette_state, &pal_ctx);

        // 四界旗舰主题无闪实时预览 / Esc 回退还原
        if let Some(preview_theme) = out.preview_theme_changed {
            apply_theme_for(ctx, preview_theme);
            self.live2d_state.sync_theme(preview_theme);
            self.live2d_bank.sync_theme(ctx, preview_theme);
            self.sync_stage_actor(preview_theme);
            ctx.request_repaint();
        }

        if let Some(cmd) = out.executed {
            match cmd {
                command_palette::PaletteCommand::SelectSession(sid) => {
                    if self.companion_mode {
                        self.toggle_companion_mode(ctx);
                    }
                    self.switch_to_tab(WorkspaceTab::Chat);
                    self.chat.select_session(&self.api, sid);
                }
                command_palette::PaletteCommand::RunSlash(slash) => {
                    if self.companion_mode {
                        self.toggle_companion_mode(ctx);
                    }
                    self.switch_to_tab(WorkspaceTab::Chat);
                    self.chat.execute_slash_command(&self.api, &slash);
                }
                command_palette::PaletteCommand::CommitTheme(target) => {
                    self.apply_and_persist_theme(ctx, target);
                }
                command_palette::PaletteCommand::JumpTab(tab) => {
                    if self.companion_mode {
                        self.toggle_companion_mode(ctx);
                    }
                    self.switch_to_tab(tab);
                }
                command_palette::PaletteCommand::SearchEcho(q) => {
                    self.panels.search_busy = true;
                    self.panels.search_error = None;
                    self.api.search_echo_fts(q, EchoSurface::Both, 8);
                    // 保持指令板开启，等待 ECHO 命中实时回填供方向键直达
                    self.palette_state.open = true;
                }
                command_palette::PaletteCommand::OpenEchoPtr(ptr) => {
                    if self.companion_mode {
                        self.toggle_companion_mode(ctx);
                    }
                    self.open_echo_ptr_and_switch(ptr);
                }
                command_palette::PaletteCommand::ToggleInspector => {
                    if self.companion_mode {
                        self.toggle_companion_mode(ctx);
                    }
                    self.switch_to_tab(WorkspaceTab::Chat);
                    self.chat.inspector.toggle();
                }
                command_palette::PaletteCommand::ToggleZenMode => {
                    if self.companion_mode {
                        self.toggle_companion_mode(ctx);
                    }
                    self.switch_to_tab(WorkspaceTab::Chat);
                    self.chat.zen_mode = !self.chat.zen_mode;
                    self.chat.affective.set_zen_mode(self.chat.zen_mode);
                    if self.chat.zen_mode {
                        self.chat.left_rail_open = false;
                        self.chat.inspector.open = false;
                        self.show_toast("已进入 Zen 静谧阅读模式（Ctrl+K 可随时退出）", true);
                    } else {
                        self.chat.left_rail_open = true;
                        self.show_toast("已退出 Zen 静谧模式", true);
                    }
                }
                command_palette::PaletteCommand::ToggleFloatingCompanion => {
                    self.toggle_floating_companion(ctx);
                }
                command_palette::PaletteCommand::ToggleMiniCompanion => {
                    self.toggle_companion_mode(ctx);
                }
                command_palette::PaletteCommand::NewChat => {
                    if self.companion_mode {
                        self.toggle_companion_mode(ctx);
                    }
                    self.switch_to_tab(WorkspaceTab::Chat);
                    self.chat.trigger_new_session(&self.api);
                }
                command_palette::PaletteCommand::OpenThemeCenter => {
                    if self.companion_mode {
                        self.toggle_companion_mode(ctx);
                    }
                    self.open_theme_center();
                }
                command_palette::PaletteCommand::OpenSoulArk => {
                    if self.companion_mode {
                        self.toggle_companion_mode(ctx);
                    }
                    self.settings.sub_tab = SettingsSubTab::SoulArk;
                    self.switch_to_tab(WorkspaceTab::Settings);
                }
                command_palette::PaletteCommand::SyncTelemetry => {
                    self.refresh_active_page(true);
                    self.show_toast("已通过灵犀指令板刷新当前页面", true);
                }
                command_palette::PaletteCommand::CheckUpdate => {
                    let act = self.update_ui.request_force_check();
                    self.apply_update_ui_actions(ctx, vec![act]);
                    self.show_toast("正在检查最新版本…", true);
                }
                command_palette::PaletteCommand::RestartApp => {
                    self.request_app_restart(ctx);
                }
                command_palette::PaletteCommand::PlayMotion(mid) => {
                    if self.soulrig.play_motion(mid) {
                        let lbl = find_motion_spec(mid).map(|s| s.full_zh).unwrap_or(mid);
                        self.live2d_state.speak(format!("为你演示「{lbl}」！"), 3.0);
                        self.show_toast(format!("已触发 3D 动作：{lbl}"), true);
                    }
                }
            }
        }
    }

    /// 消费来自透明悬浮桌宠独立视口的交互命令队列（全部在主线程安全执行）。
    fn drain_floating_companion_cmds(&mut self, ctx: &egui::Context) {
        let cmds: Vec<FloatingCmd> = self
            .floating_bridge
            .lock()
            .ok()
            .map(|mut st| std::mem::take(&mut st.cmds))
            .unwrap_or_default();

        let now_ms = self.pet_now_ms();
        for cmd in cmds {
            match cmd {
                FloatingCmd::SetLook(nx, ny) => {
                    self.live2d_state.target_look_x = nx.clamp(-1.0, 1.0);
                    self.live2d_state.target_look_y = ny.clamp(-1.0, 1.0);
                    self.pet_power
                        .wake(now_ms, pet_hit_mask::WakeReason::UserInput);
                }
                FloatingCmd::InteractNormalized(nx, ny) => {
                    self.pet_power
                        .wake(now_ms, pet_hit_mask::WakeReason::UserInput);
                    if self.soulrig.is_render_active() {
                        if let Some(outcome) = self.soulrig.interact_manifest_at(nx, ny) {
                            self.live2d_state.speak(outcome.whisper, 3.8);
                        } else {
                            let _ = self.soulrig.play_motion("wave_hello");
                            self.live2d_state.speak("在呢，随时听候差遣。", 3.2);
                        }
                    } else {
                        let hit_opt = self
                            .floating_stage_ctrl
                            .lock()
                            .ok()
                            .and_then(|mut fsc| fsc.hit_test_and_interact(nx, ny));
                        if let Some(hit) = hit_opt {
                            if matches!(hit.region_id.as_str(), "head_pat" | "cheek_poke") {
                                self.live2d_state.blush_alpha = 1.0;
                            }
                            self.live2d_state.bounce_vel += 0.72;
                            self.live2d_state.speak(
                                hit.whisper
                                    .unwrap_or_else(|| "收到轻触互动，随时听候差遣。".to_string()),
                                3.6,
                            );
                        } else {
                            self.live2d_state.blush_alpha = 0.85;
                            self.live2d_state.speak("在呢，随时听候差遣。", 3.2);
                        }
                    }
                }
                FloatingCmd::PlayMotion(mid) => {
                    if self.soulrig.is_render_active() {
                        if self.soulrig.play_motion(mid) {
                            let lbl = find_motion_spec(mid).map(|s| s.full_zh).unwrap_or(mid);
                            self.live2d_state.speak(format!("演示「{lbl}」中！"), 3.0);
                        }
                    } else if let Ok(mut fsc) = self.floating_stage_ctrl.lock() {
                        if fsc.trigger_motion(mid) {
                            let lbl = find_motion_spec(mid).map(|s| s.full_zh).unwrap_or(mid);
                            self.live2d_state.speak(format!("演示「{lbl}」中！"), 3.0);
                        }
                    }
                }
                FloatingCmd::StopMotion => {
                    self.soulrig.stop_gesture_motion();
                }
                FloatingCmd::SendQuickChat(msg) => {
                    let clean = msg.trim().to_string();
                    if !clean.is_empty() {
                        self.chat.quick_send_companion(&self.api, clean);
                        self.live2d_state
                            .show_bubble_silent("收到，正在为你处理…", 3.2);
                        ctx.request_repaint();
                    }
                }
                FloatingCmd::FocusMain => {
                    ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(ViewportCommand::Focus);
                    ctx.request_repaint();
                }
                FloatingCmd::TogglePassthrough => {
                    let now_pass = if let Ok(mut st) = self.floating_bridge.lock() {
                        st.passthrough = !st.passthrough;
                        st.pixel_passthrough_enabled = st.passthrough;
                        if st.passthrough {
                            st.interactive_override = false;
                            self.pet_hit_mask.set_interactive_override(false);
                        }
                        st.pending_passthrough_sync = true;
                        st.passthrough
                    } else {
                        false
                    };
                    self.pet_pixel_passthrough_enabled = now_pass;
                    self.push_live2d_config_to_core();
                    if now_pass {
                        self.show_toast(
                            "悬浮桌宠已开启点击穿透，可点主窗「解穿透」或按 Ctrl+Shift+C 恢复",
                            true,
                        );
                    } else {
                        self.show_toast("悬浮桌宠已恢复触控与拖拽交互", true);
                    }
                }
                FloatingCmd::RestoreInteractive => {
                    self.unlock_floating_passthrough(ctx);
                }
                FloatingCmd::ToggleBossKey => {
                    let hidden = self.pet_power.toggle_boss_key(now_ms);
                    if let Ok(mut st) = self.floating_bridge.lock() {
                        st.boss_key_hidden = hidden;
                    }
                    self.push_live2d_config_to_core();
                    self.show_toast(
                        if hidden {
                            "老板键已隐藏悬浮桌宠"
                        } else {
                            "老板键已恢复悬浮桌宠"
                        },
                        true,
                    );
                }
                FloatingCmd::CycleCorner => {
                    if let Ok(mut st) = self.floating_bridge.lock() {
                        st.corner_idx = (st.corner_idx + 1) % 4;
                        st.pending_corner_snap = true;
                    }
                }
                FloatingCmd::CloseFloating => {
                    self.floating_companion_open = false;
                    self.floating_gl.schedule_release();
                    if let Ok(mut fsc) = self.floating_stage_ctrl.lock() {
                        fsc.clear_actor();
                    }
                }
            }
        }
    }

    /// 渲染独立无边框透明置顶悬浮桌宠视口（默认接入 `StageController` 2026-12-03 正版 `.microrig` 活体，
    /// 彻底告别旧版 80 层 A-Pose 占位模型；透明底零黑框 + 鼠标实时追视 + 点击摸头脸红微笑与蝶翼微颤！）
    fn render_floating_companion_viewport(
        &mut self,
        ctx: &egui::Context,
        dt: f32,
        stage_evaluated_this_frame: bool,
    ) {
        if !self.floating_companion_open {
            return;
        }

        let now_ms = self.pet_now_ms();
        self.rebuild_pet_hit_mask_if_needed(ctx.pixels_per_point());

        let use_soulrig = self.soulrig.is_render_active();
        let voice_energy_pre = self
            .chat
            .streaming_speech_energy()
            .max(self.soulrig.lip_level())
            .clamp(0.0, 1.0);
        if voice_energy_pre > 0.05 || self.soulrig.is_voice_playing() {
            self.pet_power
                .wake(now_ms, pet_hit_mask::WakeReason::TtsAudioEnvelope);
        }

        let has_active_anim_pre = (use_soulrig && self.soulrig.needs_floating_60fps())
            || (!use_soulrig && self.stage_ctrl.needs_continuous_60fps())
            || self.chat.streaming
            || self.soulrig.is_voice_playing()
            || self.live2d_state.blush_alpha > 0.05;
        let power_decision = self.pet_power.evaluate(now_ms, has_active_anim_pre);
        if matches!(
            power_decision,
            pet_hit_mask::FrameDecision::HiddenByBossKey
                | pet_hit_mask::FrameDecision::HiddenByFullscreen
        ) {
            ctx.send_viewport_cmd_to(
                ViewportId::from_hash_of("agentsoul_floating_companion"),
                ViewportCommand::Visible(false),
            );
            return;
        } else {
            ctx.send_viewport_cmd_to(
                ViewportId::from_hash_of("agentsoul_floating_companion"),
                ViewportCommand::Visible(true),
            );
        }

        // Wave 10 P2 #9：通过 `pop_next_active` 依次消费有界队列气泡，防止队首卡死直到过期
        let active_bubble_text = if self.pet_power.should_suppress_bubbles() {
            None
        } else {
            let keep_existing = self
                .pet_active_bubble
                .as_ref()
                .is_some_and(|(_, exp)| *exp > now_ms);
            if !keep_existing {
                self.pet_active_bubble = self
                    .pet_bubbles
                    .pop_next_active(now_ms)
                    .map(|b| (b.text, b.expires_at_ms));
            }
            self.pet_active_bubble.as_ref().map(|(t, _)| t.clone())
        };
        let (power_interval_ms, power_sleep_zero_fps) = match power_decision {
            pet_hit_mask::FrameDecision::Render { interval_ms, .. } => (Some(interval_ms), false),
            pet_hit_mask::FrameDecision::SleepZeroFps => (None, true),
            pet_hit_mask::FrameDecision::HiddenByBossKey
            | pet_hit_mask::FrameDecision::HiddenByFullscreen => (None, true),
        };
        let vram_report = self.pet_vram.enforce_budget();
        let vram_secondary_fx_enabled = vram_report.secondary_fx_enabled;
        let vram_quality_pct = vram_report.quality.scale_factor_pct();
        let frame_pair = if use_soulrig {
            if stage_evaluated_this_frame {
                self.soulrig.latest_evaluated_frame().or_else(|| {
                    self.soulrig.evaluate_frame_shared(
                        ctx.cumulative_pass_nr(),
                        &self.live2d_state,
                        dt,
                    )
                })
            } else {
                self.soulrig
                    .evaluate_frame_shared(ctx.cumulative_pass_nr(), &self.live2d_state, dt)
            }
        } else {
            None
        };

        let tp_now = active_palette();
        let mut aff_mod = self.chat.affective.current_modulation();
        aff_mod.blush_boost = aff_mod
            .blush_boost
            .max(self.live2d_state.blush_alpha.clamp(0.0, 1.0));
        if matches!(
            self.live2d_state.action,
            Live2DAction::Happy | Live2DAction::Butterfly
        ) {
            aff_mod.smile_boost = aff_mod.smile_boost.max(0.85);
        }
        let stage_input_now = stage::StageAffectiveInput::from_live2d(
            ctx.cumulative_pass_nr().max(1),
            dt,
            &self.live2d_state,
            self.chat.affective.current_state(),
            aff_mod,
            self.chat.zen_mode,
            &tp_now,
            stage::BottomFeather::NONE,
        );

        let voice_energy = self
            .chat
            .streaming_speech_energy()
            .max(self.soulrig.lip_level())
            .clamp(0.0, 1.0);
        let active_whisper = self
            .live2d_state
            .speech
            .as_ref()
            .filter(|(txt, exp)| self.live2d_state.elapsed < *exp && !txt.trim().is_empty())
            .map(|(txt, _)| txt.trim().to_string());
        let active_motion_id = self.soulrig.active_motion_id().map(str::to_string);
        let rig_needs_60fps = (use_soulrig && self.soulrig.needs_floating_60fps())
            || (!use_soulrig && self.stage_ctrl.needs_continuous_60fps())
            || self.chat.streaming
            || self.soulrig.is_voice_playing()
            || self.live2d_state.blush_alpha > 0.05;

        if let Ok(mut st) = self.floating_bridge.lock() {
            st.use_soulrig = use_soulrig;
            st.stage_input = stage_input_now;
            match frame_pair {
                Some((doc, eval)) => {
                    st.doc = Some(doc);
                    st.eval = Some(eval);
                }
                None => {
                    st.doc = None;
                    st.eval = None;
                }
            }
            st.theme = active_theme();
            st.voice_energy = voice_energy;
            st.bounce = self.live2d_state.bounce;
            st.whisper = active_whisper.or(active_bubble_text);
            st.active_motion_id = active_motion_id;
            st.rig_needs_60fps = rig_needs_60fps;
            st.pixel_passthrough_enabled = self.pet_pixel_passthrough_enabled;
            st.interactive_override = self.pet_hit_mask.is_interactive_override();
            st.boss_key_hidden = self.pet_power.is_boss_key_hidden();
            st.power_interval_ms = power_interval_ms;
            st.power_sleep_zero_fps = power_sleep_zero_fps;
            st.vram_secondary_fx_enabled = vram_secondary_fx_enabled;
            st.vram_quality_pct = vram_quality_pct;
            let cur_mask_rev = self.pet_hit_mask.rebuild_count();
            if st.hit_mask_sync_rev != cur_mask_rev {
                st.hit_mask_snapshot = self.pet_hit_mask.clone();
                st.hit_mask_sync_rev = cur_mask_rev;
            }
            st.elapsed = self.elapsed;
        }

        let bridge = Arc::clone(&self.floating_bridge);
        let gl_slot = self.floating_gl.clone();
        let floating_stage = Arc::clone(&self.floating_stage_ctrl);
        let frame_scheduler = Arc::clone(&self.frame_scheduler);
        let vp_id = ViewportId::from_hash_of("agentsoul_floating_companion");
        let builder = ViewportBuilder::default()
            .with_title("AgentSoul 悬浮桌宠")
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_inner_size(vec2(320.0, 440.0))
            .with_min_inner_size(vec2(240.0, 320.0))
            .with_resizable(true)
            .with_taskbar(false);

        ctx.show_viewport_deferred(vp_id, builder, move |vp_ctx, _class| {
            let vp_dt = vp_ctx.input(|i| i.stable_dt).clamp(0.001, 0.05);
            if vp_ctx.input(|i| i.viewport().close_requested()) {
                if let Ok(mut st) = bridge.lock() {
                    st.cmds.push(FloatingCmd::CloseFloating);
                }
                return;
            }

            let (
                use_sr,
                mut stage_input,
                doc_opt,
                eval_opt,
                theme,
                v_energy,
                bounce,
                whisper,
                active_mid,
                passthrough,
                show_all,
                quick_chat_open,
                rig_needs_60,
                hovered,
                elapsed,
                hud_alpha,
                hud_animating,
            ) = {
                let Ok(mut st) = bridge.lock() else {
                    return;
                };
                if st.pending_recover_position {
                    st.pending_recover_position = false;
                    let dpi = vp_ctx.pixels_per_point();
                    let win_sz = vp_ctx.screen_rect().size();
                    let work_area = query_primary_work_area_logical(dpi);
                    let safe_pos = compute_safe_pet_recovery_pos(work_area, win_sz, 28.0);
                    vp_ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                    vp_ctx.send_viewport_cmd(ViewportCommand::MousePassthrough(false));
                    vp_ctx.send_viewport_cmd(ViewportCommand::OuterPosition(safe_pos));
                }
                if st.pending_passthrough_sync {
                    st.pending_passthrough_sync = false;
                    vp_ctx.send_viewport_cmd(ViewportCommand::MousePassthrough(
                        st.passthrough && !st.interactive_override,
                    ));
                } else if st.pixel_passthrough_enabled && !st.interactive_override {
                    // Wave 10 P1 #16：基于真实绘制矩形 `hit_test_in_rect` + 系统光标坐标（穿透后仍能感知鼠标回落不透明区自动恢复交互）
                    let dpi = vp_ctx.pixels_per_point().max(0.1);
                    let screen = vp_ctx.screen_rect();
                    let draw_rect = [
                        screen.left() + 6.0,
                        screen.top() + 34.0,
                        (screen.width() - 12.0).max(1.0),
                        (screen.height() - 76.0).max(1.0),
                    ];
                    let local_cursor = vp_ctx.input(|i| i.pointer.hover_pos()).or_else(|| {
                        let (phys_x, phys_y) = query_os_cursor_screen_pos()?;
                        let outer = vp_ctx.input(|i| i.viewport().outer_rect)?;
                        Some(pos2(
                            phys_x / dpi - outer.left(),
                            phys_y / dpi - outer.top(),
                        ))
                    });
                    if let Some(pos) = local_cursor {
                        let hit = st.hit_mask_snapshot.hit_test_in_rect(
                            pet_hit_mask::ScreenPoint::new(pos.x, pos.y),
                            draw_rect,
                            dpi,
                            16,
                        );
                        let want_pass = !hit;
                        if want_pass != st.passthrough {
                            st.passthrough = want_pass;
                            vp_ctx.send_viewport_cmd(ViewportCommand::MousePassthrough(want_pass));
                        }
                    }
                }
                if st.pending_corner_snap {
                    st.pending_corner_snap = false;
                    let win_sz = vp_ctx.screen_rect().size();
                    let mon_sz = vp_ctx
                        .input(|i| i.viewport().monitor_size)
                        .unwrap_or(vec2(1920.0, 1080.0));
                    let pad = 28.0_f32;
                    let target_pos = match st.corner_idx % 4 {
                        0 => pos2(
                            (mon_sz.x - win_sz.x - pad).max(pad),
                            (mon_sz.y - win_sz.y - pad - 44.0).max(pad),
                        ),
                        1 => pos2(pad, (mon_sz.y - win_sz.y - pad - 44.0).max(pad)),
                        2 => pos2((mon_sz.x - win_sz.x - pad).max(pad), pad + 18.0),
                        _ => pos2(pad, pad + 18.0),
                    };
                    vp_ctx.send_viewport_cmd(ViewportCommand::OuterPosition(target_pos));
                }

                let hovered = vp_ctx.input(|i| i.pointer.has_pointer()) && !st.passthrough;
                let target_alpha = if hovered || st.show_all_motions || st.quick_chat_open {
                    1.0
                } else {
                    0.0
                };
                let prev_alpha = st.hud_alpha;
                st.hud_alpha += (target_alpha - st.hud_alpha) * (vp_dt * 8.5).min(1.0);
                if st.hud_alpha < 0.01 && target_alpha == 0.0 {
                    st.hud_alpha = 0.0;
                }
                let hud_animating = (st.hud_alpha - prev_alpha).abs() > 0.002
                    || (st.hud_alpha - target_alpha).abs() > 0.015;

                (
                    st.use_soulrig,
                    st.stage_input.clone(),
                    st.doc.clone(),
                    st.eval.clone(),
                    st.theme,
                    st.voice_energy,
                    st.bounce,
                    st.whisper.clone(),
                    st.active_motion_id.clone(),
                    st.passthrough,
                    st.show_all_motions,
                    st.quick_chat_open,
                    st.rig_needs_60fps,
                    hovered,
                    st.elapsed,
                    st.hud_alpha,
                    hud_animating,
                )
            };

            let tp = theme.palette();
            egui::CentralPanel::default()
                .frame(Frame::NONE.fill(Color32::TRANSPARENT))
                .show(vp_ctx, |ui| {
                    let full = ui.max_rect();

                    // 1. 透明画布角色交互区（拖拽移动窗口 / 双击唤主窗 / 悬停眼珠追视 / 单击摸头脸红闭眼微笑）
                    let char_rect = Rect::from_min_max(
                        pos2(full.left() + 6.0, full.top() + 34.0),
                        pos2(full.right() - 6.0, full.bottom() - 42.0),
                    );
                    let char_resp = ui.allocate_rect(char_rect, Sense::click_and_drag());
                    if let Some(pos) = char_resp.hover_pos() {
                        let nx = ((pos.x - char_rect.center().x) / (char_rect.width() * 0.5))
                            .clamp(-1.0, 1.0);
                        let ny = ((pos.y - char_rect.center().y) / (char_rect.height() * 0.5))
                            .clamp(-1.0, 1.0);
                        stage_input.gaze_xy = [nx, (-ny).clamp(-1.0, 1.0)];
                        if let Ok(mut st) = bridge.lock() {
                            st.cmds.push(FloatingCmd::SetLook(nx, ny));
                        }
                    }
                    if char_resp.drag_started() {
                        vp_ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                    } else if char_resp.double_clicked() {
                        if let Ok(mut st) = bridge.lock() {
                            st.cmds.push(FloatingCmd::FocusMain);
                        }
                    } else if char_resp.clicked() {
                        if let Some(pos) = char_resp.interact_pointer_pos() {
                            let nx = ((pos.x - char_rect.left()) / char_rect.width().max(1.0))
                                .clamp(0.0, 1.0);
                            let ny = ((pos.y - char_rect.top()) / char_rect.height().max(1.0))
                                .clamp(0.0, 1.0);
                            if let Ok(mut st) = bridge.lock() {
                                st.cmds.push(FloatingCmd::InteractNormalized(nx, ny));
                            }
                        }
                    }

                    char_resp.context_menu(|ui| {
                        if ui.button("恢复交互 (解除穿透)").clicked() {
                            if let Ok(mut st) = bridge.lock() {
                                st.cmds.push(FloatingCmd::RestoreInteractive);
                            }
                            ui.close_menu();
                        }
                        if ui.button("切换老板键隐藏").clicked() {
                            if let Ok(mut st) = bridge.lock() {
                                st.cmds.push(FloatingCmd::ToggleBossKey);
                            }
                            ui.close_menu();
                        }
                        if ui.button("显示主工作台窗口").clicked() {
                            if let Ok(mut st) = bridge.lock() {
                                st.cmds.push(FloatingCmd::FocusMain);
                            }
                            ui.close_menu();
                        }
                    });
                    let p = ui.painter();

                    // 2. 极轻柔透明月晕光环（受 PetVramBudgeter secondary_fx_enabled 与纹理质量档位真实控制）
                    let (vram_fx_on, vram_q_scale) = bridge
                        .lock()
                        .ok()
                        .map(|st| {
                            (
                                st.vram_secondary_fx_enabled,
                                (st.vram_quality_pct as f32 / 100.0).clamp(0.35, 1.0),
                            )
                        })
                        .unwrap_or((true, 1.0));
                    if vram_fx_on {
                        let aura_center =
                            pos2(full.center().x, full.center().y + full.height() * 0.14);
                        let breath = 0.5 + 0.5 * (elapsed * 1.8).sin();
                        let aura_r = (full.width().min(full.height()) * 0.36)
                            * (1.0 + 0.10 * v_energy)
                            * (0.75 + 0.25 * vram_q_scale);
                        paint_radial_glow(
                            p,
                            aura_center,
                            aura_r * 1.18,
                            tp.accent_primary,
                            ((18.0 + 30.0 * v_energy + 8.0 * breath) * vram_q_scale) as u8,
                        );
                        if v_energy > 0.05 {
                            p.circle_stroke(
                                aura_center,
                                aura_r * (0.78 + 0.14 * v_energy),
                                Stroke::new(
                                    1.5_f32 + 1.0_f32 * v_energy,
                                    palette::with_alpha(
                                        tp.accent_highlight,
                                        ((55.0 + 135.0 * v_energy) * vram_q_scale).min(215.0) as u8,
                                    ),
                                ),
                            );
                        }
                    }

                    // 3. 优先渲染 StageController 正版 `.microrig` 活体（仅显式开启 SoulRig 骨骼态时才走 gl_slot）
                    let mut painted_gl = false;
                    if !use_sr {
                        stage_input.frame_id = vp_ctx.cumulative_pass_nr().max(1);
                        stage_input.dt = vp_dt;
                        stage_input.ambient = stage::StageAmbientTint::from_palette(&tp);
                        stage_input.bottom_feather = stage::BottomFeather::NONE;
                        if let Ok(mut fsc) = floating_stage.lock() {
                            painted_gl = fsc.paint_floating_transparent(p, char_rect, &stage_input);
                        }
                    } else if let (Some(doc), Some(eval)) = (doc_opt, eval_opt) {
                        let float_ambient = ambient_light_for_palette(&tp, false);
                        painted_gl = gl_slot.paint_transparent(
                            p,
                            full,
                            char_rect,
                            doc,
                            eval,
                            bounce,
                            float_ambient,
                        );
                    }
                    if !painted_gl {
                        let orb_c = char_rect.center();
                        paint_radial_glow(p, orb_c, 62.0, tp.accent_highlight, 56);
                        paint_icon(
                            p,
                            orb_c,
                            52.0,
                            theme_icon_for(theme),
                            tp.accent_highlight,
                            elapsed,
                        );
                    }

                    // 4. 头顶半透明琉璃轻语气泡（支持柔和多行折行，告别 28 字单行硬截断！）
                    if let Some(ref line) = whisper {
                        let max_chars = 120usize;
                        let clipped: String = line.chars().take(max_chars).collect();
                        let display = if line.chars().count() > max_chars {
                            format!("{clipped}…")
                        } else {
                            clipped
                        };
                        let max_text_w = (full.width() - 44.0).clamp(150.0, 268.0);
                        let galley = p.layout(
                            display,
                            FontId::proportional(11.5),
                            tp.text_primary,
                            max_text_w,
                        );
                        let bw = (galley.size().x + 24.0).clamp(64.0, full.width() - 20.0);
                        let bh = (galley.size().y + 14.0).clamp(28.0, 96.0);
                        let bubble_y = if hud_alpha > 0.25 {
                            full.top() + 38.0
                        } else {
                            full.top() + 10.0
                        };
                        let bubble_rect = Rect::from_center_size(
                            pos2(full.center().x, bubble_y + bh * 0.5),
                            vec2(bw, bh),
                        );
                        p.rect_filled(
                            bubble_rect,
                            CornerRadius::same(12),
                            palette::with_alpha(tp.bg_glass_strong, 222),
                        );
                        p.rect_stroke(
                            bubble_rect,
                            CornerRadius::same(12),
                            Stroke::new(1.0_f32, palette::with_alpha(tp.accent_highlight, 155)),
                            StrokeKind::Inside,
                        );
                        let text_clip = bubble_rect.shrink2(vec2(10.0, 6.0));
                        let clipped_p = p.with_clip_rect(text_clip);
                        let text_x = bubble_rect.center().x - galley.size().x * 0.5;
                        let text_y =
                            (bubble_rect.center().y - galley.size().y * 0.5).max(text_clip.top());
                        clipped_p.galley(pos2(text_x, text_y), galley, tp.text_primary);
                    }

                    // 5. 自动淡隐极简琉璃 HUD（移出窗口后平滑淡至 0.0，桌面仅留灵动活体！）
                    if hud_alpha > 0.02 {
                        let a_bg = (196.0 * hud_alpha) as u8;
                        let a_bd = (145.0 * hud_alpha) as u8;
                        let a_txt = (255.0 * hud_alpha) as u8;

                        // 顶部微控制条：拖拽 / 穿透 / 贴角 / 主窗 / 关闭
                        egui::Area::new(Id::new("floating_companion_top_hud"))
                            .order(Order::Foreground)
                            .anchor(Align2::CENTER_TOP, vec2(0.0, 6.0))
                            .interactable(hud_alpha > 0.2)
                            .show(vp_ctx, |ui| {
                                Frame::NONE
                                    .fill(palette::with_alpha(tp.bg_chrome, a_bg))
                                    .stroke(Stroke::new(
                                        1.0_f32,
                                        palette::with_alpha(tp.border_glass, a_bd),
                                    ))
                                    .corner_radius(CornerRadius::same(14))
                                    .inner_margin(Margin::symmetric(8, 3))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 5.0;
                                            let drag_resp = ui
                                                .add(
                                                    egui::Label::new(
                                                        RichText::new("拖动").size(11.0).color(
                                                            palette::with_alpha(
                                                                tp.accent_secondary,
                                                                a_txt,
                                                            ),
                                                        ),
                                                    )
                                                    .sense(Sense::drag()),
                                                )
                                                .on_hover_text("按住此处或人物身体即可自由拖动");
                                            if drag_resp.drag_started() {
                                                vp_ctx
                                                    .send_viewport_cmd(ViewportCommand::StartDrag);
                                            }
                                            if floating_hud_chip(
                                                ui,
                                                "穿透",
                                                passthrough,
                                                crate::theme::active_palette().semantic_warn,
                                                hud_alpha,
                                            )
                                            .on_hover_text(
                                                "开启鼠标点击穿透（主窗或 Ctrl+Shift+C 恢复）",
                                            )
                                            .clicked()
                                            {
                                                if let Ok(mut st) = bridge.lock() {
                                                    st.cmds.push(FloatingCmd::TogglePassthrough);
                                                }
                                            }
                                            if floating_hud_chip(
                                                ui,
                                                "贴角",
                                                false,
                                                tp.accent_secondary,
                                                hud_alpha,
                                            )
                                            .on_hover_text("在屏幕四角之间快速停靠吸附")
                                            .clicked()
                                            {
                                                if let Ok(mut st) = bridge.lock() {
                                                    st.cmds.push(FloatingCmd::CycleCorner);
                                                }
                                            }
                                            if floating_hud_chip(
                                                ui,
                                                "主窗",
                                                false,
                                                tp.accent_highlight,
                                                hud_alpha,
                                            )
                                            .on_hover_text("显示并聚焦主工作台窗口")
                                            .clicked()
                                            {
                                                if let Ok(mut st) = bridge.lock() {
                                                    st.cmds.push(FloatingCmd::FocusMain);
                                                }
                                            }
                                            if floating_hud_chip(
                                                ui,
                                                "关闭",
                                                false,
                                                crate::theme::active_palette().semantic_err,
                                                hud_alpha,
                                            )
                                            .on_hover_text("收起透明悬浮桌宠")
                                            .clicked()
                                            {
                                                if let Ok(mut st) = bridge.lock() {
                                                    st.cmds.push(FloatingCmd::CloseFloating);
                                                }
                                            }
                                        });
                                    });
                            });

                        // 底部微控制条：一键速聊输入条 + 5 快捷 3D 动作 + 可展开全部 13 动作抽屉
                        egui::Area::new(Id::new("floating_companion_bottom_hud"))
                            .order(Order::Foreground)
                            .anchor(Align2::CENTER_BOTTOM, vec2(0.0, -6.0))
                            .interactable(hud_alpha > 0.2)
                            .show(vp_ctx, |ui| {
                                Frame::NONE
                                    .fill(palette::with_alpha(tp.bg_chrome, a_bg))
                                    .stroke(Stroke::new(
                                        1.0_f32,
                                        palette::with_alpha(tp.border_glass, a_bd),
                                    ))
                                    .corner_radius(CornerRadius::same(14))
                                    .inner_margin(Margin::symmetric(8, 5))
                                    .show(ui, |ui| {
                                        ui.vertical_centered(|ui| {
                                            ui.spacing_mut().item_spacing.y = 4.0;
                                            if quick_chat_open {
                                                let mut draft = String::new();
                                                let mut need_focus = false;
                                                if let Ok(mut st) = bridge.lock() {
                                                    draft = st.quick_chat_input.clone();
                                                    need_focus = st.quick_chat_focus_req;
                                                    st.quick_chat_focus_req = false;
                                                }
                                                let mut send_now = false;
                                                let mut close_now = false;
                                                ui.horizontal(|ui| {
                                                    ui.spacing_mut().item_spacing.x = 4.0;
                                                    let input_w =
                                                        (full.width() - 92.0).clamp(138.0, 230.0);
                                                    let resp = ui.add_sized(
                                                        vec2(input_w, 24.0),
                                                        egui::TextEdit::singleline(&mut draft)
                                                            .hint_text(
                                                                "说一句话直达对话 (Enter)...",
                                                            )
                                                            .font(FontId::proportional(11.5))
                                                            .margin(Margin::symmetric(8, 4)),
                                                    );
                                                    if need_focus {
                                                        resp.request_focus();
                                                    }
                                                    if resp.lost_focus()
                                                        && ui.input(|i| i.key_pressed(Key::Enter))
                                                    {
                                                        send_now = true;
                                                    }
                                                    if ui.input(|i| i.key_pressed(Key::Escape)) {
                                                        close_now = true;
                                                    }
                                                    if floating_hud_chip(
                                                        ui,
                                                        "发",
                                                        true,
                                                        tp.accent_primary,
                                                        hud_alpha,
                                                    )
                                                    .on_hover_text("立即发送至主对话会话")
                                                    .clicked()
                                                    {
                                                        send_now = true;
                                                    }
                                                    if floating_hud_chip(
                                                        ui,
                                                        "收",
                                                        false,
                                                        tp.text_muted,
                                                        hud_alpha,
                                                    )
                                                    .on_hover_text("收起速聊输入条")
                                                    .clicked()
                                                    {
                                                        close_now = true;
                                                    }
                                                });
                                                if let Ok(mut st) = bridge.lock() {
                                                    if send_now {
                                                        let clean = draft.trim().to_string();
                                                        if !clean.is_empty() {
                                                            st.cmds.push(
                                                                FloatingCmd::SendQuickChat(clean),
                                                            );
                                                            st.quick_chat_input.clear();
                                                            st.quick_chat_open = false;
                                                        } else {
                                                            st.quick_chat_input = draft;
                                                        }
                                                    } else if close_now {
                                                        st.quick_chat_input = draft;
                                                        st.quick_chat_open = false;
                                                    } else {
                                                        st.quick_chat_input = draft;
                                                    }
                                                }
                                            }
                                            if show_all {
                                                ui.horizontal_wrapped(|ui| {
                                                    ui.set_max_width(288.0);
                                                    ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                                                    for spec in BUILTIN_MOTION_SPECS {
                                                        let active =
                                                            active_mid.as_deref() == Some(spec.id);
                                                        if floating_hud_chip(
                                                            ui,
                                                            spec.short_zh,
                                                            active,
                                                            tp.accent_primary,
                                                            hud_alpha,
                                                        )
                                                        .on_hover_text(spec.full_zh)
                                                        .clicked()
                                                        {
                                                            if let Ok(mut st) = bridge.lock() {
                                                                if active && spec.id != "free_idle"
                                                                {
                                                                    st.cmds.push(
                                                                        FloatingCmd::StopMotion,
                                                                    );
                                                                } else {
                                                                    st.cmds.push(
                                                                        FloatingCmd::PlayMotion(
                                                                            spec.id,
                                                                        ),
                                                                    );
                                                                }
                                                            }
                                                        }
                                                    }
                                                });
                                            }
                                            ui.horizontal(|ui| {
                                                ui.spacing_mut().item_spacing.x = 4.0;
                                                if floating_hud_chip(
                                                    ui,
                                                    "速聊",
                                                    quick_chat_open,
                                                    tp.accent_highlight,
                                                    hud_alpha,
                                                )
                                                .on_hover_text(
                                                    "一键呼出透明速聊输入条，直达主对话会话",
                                                )
                                                .clicked()
                                                {
                                                    if let Ok(mut st) = bridge.lock() {
                                                        st.quick_chat_open = !st.quick_chat_open;
                                                        if st.quick_chat_open {
                                                            st.quick_chat_focus_req = true;
                                                        }
                                                    }
                                                }
                                                for mid in QUICK_COMPANION_MOTION_IDS {
                                                    let spec = find_motion_spec(mid);
                                                    let lbl =
                                                        spec.map(|s| s.short_zh).unwrap_or(mid);
                                                    let active = active_mid.as_deref() == Some(mid);
                                                    if floating_hud_chip(
                                                        ui,
                                                        lbl,
                                                        active,
                                                        tp.accent_primary,
                                                        hud_alpha,
                                                    )
                                                    .on_hover_text(
                                                        spec.map(|s| s.full_zh).unwrap_or(mid),
                                                    )
                                                    .clicked()
                                                    {
                                                        if let Ok(mut st) = bridge.lock() {
                                                            if active {
                                                                st.cmds
                                                                    .push(FloatingCmd::StopMotion);
                                                            } else {
                                                                st.cmds.push(
                                                                    FloatingCmd::PlayMotion(mid),
                                                                );
                                                            }
                                                        }
                                                    }
                                                }
                                                if floating_hud_chip(
                                                    ui,
                                                    if show_all { "收起" } else { "全13" },
                                                    show_all,
                                                    tp.accent_secondary,
                                                    hud_alpha,
                                                )
                                                .on_hover_text("展开或收起全部 13 项 3D 动作编舞")
                                                .clicked()
                                                {
                                                    if let Ok(mut st) = bridge.lock() {
                                                        st.show_all_motions = !st.show_all_motions;
                                                    }
                                                }
                                            });
                                        });
                                    });
                            });
                    }
                });

            // Wave 10 P2 #8：SleepZeroFps 真正零自唤醒休眠（不发 500ms 定时自唤醒；仅穿透轮询或活跃渲染才调度下次重绘）
            let mut scheduler = frame_scheduler.lock().unwrap_or_else(|error| {
                eprintln!("桌宠帧调度器锁已损坏，继续使用内部状态: {error}");
                error.into_inner()
            });
            let next_repaint_opt = if let Ok(mut st) = bridge.lock() {
                let sleeping_idle = st.power_sleep_zero_fps
                    && !hovered
                    && !hud_animating
                    && !quick_chat_open
                    && !show_all
                    && !rig_needs_60
                    && v_energy <= 0.02
                    && whisper.is_none();
                if sleeping_idle && !st.passthrough {
                    st.last_active_60fps = false;
                    scheduler.set_active(
                        frame_scheduler::FLOATING_VIEWPORT_KEY,
                        frame_scheduler::ActivityReason::Live2d,
                        false,
                    );
                    scheduler.set_deadline(frame_scheduler::FLOATING_VIEWPORT_KEY, None);
                    scheduler
                        .on_frame(frame_scheduler::FLOATING_VIEWPORT_KEY, Instant::now())
                } else if sleeping_idle
                    && st.passthrough
                    && st.pixel_passthrough_enabled
                    && !st.interactive_override
                {
                    // 穿透态下保持低频 120ms 系统光标检测，确保鼠标回到角色不透明区可瞬间恢复交互
                    st.last_active_60fps = false;
                    scheduler.set_active(
                        frame_scheduler::FLOATING_VIEWPORT_KEY,
                        frame_scheduler::ActivityReason::Live2d,
                        false,
                    );
                    scheduler.set_deadline(
                        frame_scheduler::FLOATING_VIEWPORT_KEY,
                        Some(Instant::now() + Duration::from_millis(120)),
                    );
                    scheduler
                        .on_frame(frame_scheduler::FLOATING_VIEWPORT_KEY, Instant::now())
                } else {
                    let animated = hovered
                        || hud_animating
                        || quick_chat_open
                        || show_all
                        || rig_needs_60
                        || v_energy > 0.02
                        || whisper.is_some()
                        || !st.power_sleep_zero_fps;
                    st.last_active_60fps = animated;
                    if animated {
                        let power_delay = st
                            .power_interval_ms
                            .map(Duration::from_millis)
                            .filter(|delay| *delay > frame_scheduler::TARGET_FRAME_PERIOD);
                        scheduler.set_active(
                            frame_scheduler::FLOATING_VIEWPORT_KEY,
                            frame_scheduler::ActivityReason::Live2d,
                            power_delay.is_none(),
                        );
                        scheduler.set_deadline(
                            frame_scheduler::FLOATING_VIEWPORT_KEY,
                            power_delay.map(|delay| Instant::now() + delay),
                        );
                        scheduler
                            .on_frame(frame_scheduler::FLOATING_VIEWPORT_KEY, Instant::now())
                    } else {
                        scheduler.set_active(
                            frame_scheduler::FLOATING_VIEWPORT_KEY,
                            frame_scheduler::ActivityReason::Live2d,
                            false,
                        );
                        scheduler.set_deadline(
                            frame_scheduler::FLOATING_VIEWPORT_KEY,
                            sleeping_idle.then(|| Instant::now() + Duration::from_millis(120)),
                        );
                        scheduler
                            .on_frame(frame_scheduler::FLOATING_VIEWPORT_KEY, Instant::now())
                    }
                }
            } else {
                Some(frame_scheduler::TARGET_FRAME_PERIOD)
            };
            drop(scheduler);
            if let Some(delay) = next_repaint_opt {
                vp_ctx.request_repaint_after(delay);
            }
        });
    }

    /// 渲染灵境左上角悬浮控制条：「六层星轨」展开胶囊（支持 `1..6 / 0 / Esc`）+ 迁入的「同步遥测」一键刷新按钮。
    /// 彻底撤出右侧 55% 角色落地裙摆区，绝不遮挡人物！
    fn render_floating_layer_dock(&mut self, ctx: &egui::Context, stage_rect: Rect) -> f32 {
        let tp = active_palette();
        let cur_theme = active_theme();
        let dock_accent = self
            .focused_dim
            .map(|d| d.themed_color(cur_theme))
            .unwrap_or(tp.accent_highlight);

        let mut expanded = self.live2d_layer_dock_expanded;
        let mut sync_clicked = false;
        egui::Area::new(Id::new("soul_six_layer_live2d_trigger"))
            .order(Order::Foreground)
            .fixed_pos(pos2(stage_rect.left() + 28.0, stage_rect.top() + 14.0))
            .interactable(true)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let lbl = if expanded {
                        "收起星轨"
                    } else {
                        "六层星轨"
                    };
                    if action_pill_button(
                        ui,
                        Some(IconKind::Layers),
                        lbl,
                        dock_accent,
                        expanded || self.focused_dim.is_some(),
                        self.elapsed,
                    )
                    .on_hover_text("展开/收起 Soul 六层快速观测条（也支持键盘 1-6 / Esc 直达）")
                    .clicked()
                    {
                        expanded = !expanded;
                    }

                    if action_pill_button(
                        ui,
                        Some(IconKind::RefreshSync),
                        "同步遥测",
                        tp.accent_secondary,
                        false,
                        self.elapsed,
                    )
                    .on_hover_text(
                        "立即向 Core 同步最新六层遥测、宿主、联邦与 Kernel 索引状态 (F5 / Ctrl+R)",
                    )
                    .clicked()
                    {
                        sync_clicked = true;
                    }

                    if expanded {
                        let bg_slot = ui.painter().add(Shape::Noop);
                        let inner =
                            Frame::NONE
                                .inner_margin(Margin::symmetric(6, 4))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 3.0;
                                        for (idx, dim) in
                                            GalaxyDimension::ALL.into_iter().enumerate()
                                        {
                                            let status_col = self.dimension_status_color(dim);
                                            let active = self.focused_dim == Some(dim);
                                            let tip =
                                                format!("{} (快捷键 {})", dim.label(), idx + 1);
                                            if layer_dock_pill(
                                                ui,
                                                dim.short_zh(),
                                                status_col,
                                                active,
                                                dim.themed_color(cur_theme),
                                                self.elapsed,
                                            )
                                            .on_hover_text(tip)
                                            .clicked()
                                            {
                                                if active {
                                                    self.set_focused_dim(None);
                                                } else {
                                                    self.set_focused_dim(Some(dim));
                                                }
                                            }
                                        }
                                    });
                                });
                        let st = soul_gfx::SdfSurfaceStyle::from_theme(
                            &tp,
                            None,
                            Some(tp.bg_glass_strong),
                            Some(dock_accent),
                            None,
                            !tp.is_light,
                            None,
                        );
                        soul_gfx::paint_sdf_surface_into_slot(
                            ui.painter(),
                            bg_slot,
                            inner.response.rect,
                            &st,
                        );
                    }
                });
            });
        self.live2d_layer_dock_expanded = expanded;
        if sync_clicked {
            self.refresh_active_page(true);
            self.show_toast("已同步灵境与 Core 实时遥测", true);
        }
        14.0
    }

    /// 压轴大招：Cinema Rack Focus 双光轨内核诊断总览弹窗（1:1 对标 `ui_page_01_obsidian_kernel_modal`）：
    /// - 全屏背景走 `soul_gfx::paint_rack_focus_backdrop`（L2 一次性景深模糊快照 + 电影暗角）；
    /// - 主窗 `600×456` 走 `soul_gfx::paint_sdf_surface_into_slot`（01 玄曜启用红↔翡翠青双光轨 45° 斜切外框！）；
    /// - 5 大内核真实子系统遥测色柱行 + `EXT-01 // MOONLIGHT GOVERNOR & CORE` + 底部主题变形操作键。
    fn render_kernel_diagnostics_modal(&mut self, ctx: &egui::Context) {
        let pop_t = ui_motion::animate_bool(
            ctx,
            Id::new("kernel_diag_modal_pop"),
            self.kernel_diag_open,
            if self.kernel_diag_open { 0.17 } else { 0.12 },
        );
        if !self.kernel_diag_open && pop_t <= 0.01 {
            return;
        }
        let ion_focus = ion::is_focus_solid_canvas(self.effective_ion_window_mode());
        let (modal_opacity, modal_scale, modal_dy) =
            ui_kit::modal_pop_anim_capped(pop_t, 0.0, ion_focus || !self.online);
        let tp = active_palette();
        let cur_theme = active_theme();
        let screen = ctx.screen_rect();
        let base_w = 600.0_f32.min((screen.width() - 36.0).max(340.0));
        let modal_w = (base_w * modal_scale).max(320.0);
        let fscale = theme::font_scale();

        // 实时评估 5 大内核子系统真实遥测状态
        let vital_lvl = self
            .status
            .as_ref()
            .and_then(|s| s.layers.get("vital"))
            .and_then(|l| l.level.as_deref());
        let autonomy_state = if !self.online {
            (false, "OFFLINE", tp.semantic_err)
        } else if vital_lvl == Some("warn") {
            (true, "WARN", tp.semantic_warn)
        } else if vital_lvl == Some("error") {
            (false, "ERROR", tp.semantic_err)
        } else {
            (true, "ONLINE", tp.semantic_ok)
        };
        let uptime_note = self
            .status
            .as_ref()
            .and_then(|s| s.core.as_ref())
            .and_then(|c| c.uptime_sec)
            .map(format_uptime)
            .unwrap_or_else(|| "实时心跳守望".to_string());

        let llm_ok = self
            .health
            .as_ref()
            .and_then(|h| h.llm_usable.or(h.llm_ready))
            .unwrap_or(self.online);
        let router_state = if !self.online {
            (false, "OFFLINE", tp.semantic_err)
        } else if llm_ok {
            (true, "ONLINE", tp.semantic_ok)
        } else {
            (false, "WARN", tp.semantic_warn)
        };
        let model_note = self
            .health
            .as_ref()
            .and_then(|h| h.model.as_deref())
            .filter(|s| !s.trim().is_empty())
            .map(|m| {
                if let Some(cache) = self.chat.sampled_cache_snapshot() {
                    let hit = cache.cache_hit_ratio.unwrap_or(cache.prefix_match_ratio) * 100.0;
                    format!("{m} · 缓存 {hit:.0}%")
                } else {
                    m.to_string()
                }
            })
            .unwrap_or_else(|| "模型路由待配置".to_string());

        let kernel_h = self.health.as_ref().and_then(|h| h.kernel.as_ref());
        let echo_ready = kernel_h.is_some_and(|k| k.ready);
        let echo_building = kernel_h.and_then(|k| k.building) == Some(true);
        let echo_state = if !self.online {
            (false, "OFFLINE", tp.semantic_err)
        } else if echo_ready {
            (true, "ONLINE", tp.semantic_ok)
        } else if echo_building {
            (true, "SYNC", tp.semantic_warn)
        } else {
            (false, "WARN", tp.semantic_warn)
        };
        let ledger_cnt = self.extract_ledger_total().unwrap_or(0);
        let echo_note = match (kernel_h.and_then(|k| k.rows), ledger_cnt) {
            (Some(rows), l) if l > 0 => format!("FTS5 {rows} 行 · 《墨》{l} 条"),
            (Some(rows), _) => format!("FTS5 {rows} 行"),
            (None, l) if l > 0 => format!("《墨》{l} 条"),
            _ => "SQLite 图记忆".to_string(),
        };

        let aurabot_ok = self
            .health
            .as_ref()
            .and_then(|h| h.aurabot.as_ref())
            .and_then(|a| a.ready)
            .unwrap_or(self.online);
        let sensors_state = if !self.online {
            (false, "OFFLINE", tp.semantic_err)
        } else if aurabot_ok {
            (true, "ONLINE", tp.semantic_ok)
        } else {
            (true, "STANDBY", tp.semantic_warn)
        };
        let sensors_note = if self.soulrig.is_voice_playing() {
            "语音对口型活跃中".to_string()
        } else if let Some(ctrl) = self.health.as_ref().and_then(|h| h.control.as_ref()) {
            format!("宿主控制 {} · 声画通道就绪", ctrl.host_count)
        } else {
            "视觉听觉与语音通道".to_string()
        };

        let stage_gl_ok = soul_gfx::is_gl_available() || self.stage_ctrl.active_kind().is_some();
        let stage_state = if stage_gl_ok {
            (true, "ONLINE", tp.semantic_ok)
        } else {
            (false, "FALLBACK", tp.semantic_warn)
        };
        let stage_note = self
            .stage_ctrl
            .active_kind()
            .map(|k| format!("{} · OpenGL 3.3", k.label_zh()))
            .unwrap_or_else(|| "OpenGL 3.3 活体舞台".to_string());

        let subsystems: [(&str, Color32, &str, (bool, &str, Color32)); 5] = [
            (
                "01 // AUTONOMY",
                tp.accent_warm,
                &uptime_note,
                autonomy_state,
            ),
            (
                "02 // BRAIN ROUTER",
                tp.accent_primary,
                &model_note,
                router_state,
            ),
            (
                "03 // ECHO MEMORY",
                tp.accent_secondary,
                &echo_note,
                echo_state,
            ),
            (
                "04 // SENSORS & VOICE",
                tp.semantic_ok,
                &sensors_note,
                sensors_state,
            ),
            (
                "05 // LIVE STAGE",
                tp.semantic_info,
                &stage_note,
                stage_state,
            ),
        ];
        let ok_count = subsystems
            .iter()
            .filter(|(_, _, _, (ok, _, _))| *ok)
            .count();
        let latency_badge = match (self.online, self.last_latency_ms) {
            (true, Some(ms)) => format!("{ok_count}/5 IN-SYNC · {ms}MS"),
            (true, None) => format!("{ok_count}/5 IN-SYNC · LIVE"),
            (false, _) => format!("{ok_count}/5 OFFLINE · --MS"),
        };
        let badge_col = if !self.online {
            tp.semantic_err
        } else if ok_count == 5 {
            tp.semantic_ok
        } else {
            tp.semantic_warn
        };

        let mut close_clicked = false;
        let mut refresh_clicked = false;
        let mut open_powertools_clicked = false;
        let mut restart_core_clicked = false;

        // 1. L2 Cinema Rack Focus 渐进景深模糊暗角背景（点击外部空白即收起）
        egui::Area::new(Id::new("kernel_diag_rack_backdrop"))
            .order(Order::Foreground)
            .fixed_pos(screen.min)
            .interactable(self.kernel_diag_open)
            .show(ctx, |ui| {
                let (bg_r, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
                soul_gfx::paint_rack_focus_backdrop_alpha(ui.painter(), bg_r, &tp, modal_opacity);
                if resp.clicked() && self.kernel_diag_open {
                    close_clicked = true;
                }
            });

        // 2. 中央双光轨内核诊断主窗（接入 ModalPop 弹簧与全主题对比度自适应）
        let mouse_pos = ctx.input(|i| i.pointer.hover_pos());
        egui::Area::new(Id::new("kernel_diag_main_modal"))
            .order(Order::Tooltip)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, -6.0 + modal_dy))
            .interactable(self.kernel_diag_open)
            .show(ctx, |ui| {
                ui.multiply_opacity(modal_opacity);
                ui.set_width(modal_w);
                let bg_slot = ui.painter().add(Shape::Noop);
                let inner = Frame::NONE
                    .inner_margin(Margin::symmetric(22, 18))
                    .show(ui, |ui| {
                        ui.set_width((modal_w - 44.0).max(260.0));

                        // ── 顶部标题行：双斜杠标 + SYS // KERNEL POWER DIAGNOSTICS + 右侧 × 关窗键 ──
                        ui.horizontal(|ui| {
                            let slash_col = if cur_theme == ThemeId::ObsidianPrism || tp.is_light {
                                tp.seal_red
                            } else {
                                tp.accent_primary
                            };
                            let (sl_r, _) =
                                ui.allocate_exact_size(vec2(22.0, 18.0), Sense::hover());
                            paint_dual_slash_badge(ui.painter(), sl_r, slash_col);
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new("SYS // KERNEL POWER DIAGNOSTICS")
                                    .font(FontId::new(
                                        theme::scaled_px(15.5),
                                        theme::bold_family_for(ctx),
                                    ))
                                    .color(tp.text_primary)
                                    .extra_letter_spacing(0.8),
                            );

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let (xr, xresp) =
                                    ui.allocate_exact_size(vec2(26.0, 26.0), Sense::click());
                                if xresp.hovered() {
                                    ctx.set_cursor_icon(CursorIcon::PointingHand);
                                    ui.painter().rect_filled(
                                        xr,
                                        CornerRadius::same(4),
                                        palette::with_alpha(tp.semantic_err, 42),
                                    );
                                }
                                let xc = xr.center();
                                let d = 5.5_f32;
                                let xcol = if xresp.hovered() {
                                    tp.semantic_err
                                } else {
                                    tp.text_secondary
                                };
                                ui.painter().line_segment(
                                    [pos2(xc.x - d, xc.y - d), pos2(xc.x + d, xc.y + d)],
                                    Stroke::new(1.5_f32, xcol),
                                );
                                ui.painter().line_segment(
                                    [pos2(xc.x + d, xc.y - d), pos2(xc.x - d, xc.y + d)],
                                    Stroke::new(1.5_f32, xcol),
                                );
                                if xresp.on_hover_text("关闭诊断窗口 (Esc)").clicked() {
                                    close_clicked = true;
                                }
                            });
                        });

                        ui.add_space(10.0);

                        // ── 次行状态徽章：5/5 IN-SYNC · 9MS ──
                        ui.horizontal(|ui| {
                            let b_galley = ui.painter().layout_no_wrap(
                                latency_badge.clone(),
                                FontId::monospace(theme::scaled_px(12.0)),
                                badge_col,
                            );
                            let bw = (28.0 + b_galley.size().x + 16.0).ceil();
                            let bh = (b_galley.size().y + 12.0).max(28.0 * fscale).ceil();
                            let (br, _) = ui.allocate_exact_size(vec2(bw, bh), Sense::hover());
                            let b_fill = palette::mix_color(
                                tp.surface_1,
                                badge_col,
                                if tp.is_light { 0.08 } else { 0.14 },
                                if tp.is_light { 242 } else { 216 },
                            );
                            let mut bst = soul_gfx::SdfSurfaceStyle::from_theme(
                                &tp,
                                None,
                                Some(b_fill),
                                Some(badge_col),
                                None,
                                false,
                                None,
                            );
                            bst.border_color = palette::with_alpha(badge_col, 210);
                            bst.border_width = 1.1;
                            bst.shadow_blur = 0.0;
                            bst.shadow_color = Color32::TRANSPARENT;
                            bst.refraction_strength = 0.0;
                            bst.blur_layer = soul_gfx::BlurSourceLayer::None;
                            soul_gfx::paint_sdf_surface(ui.painter(), br, &bst);

                            let dc = pos2(br.left() + 14.0, br.center().y);
                            let pulse = ui_motion::motion_pulse(self.elapsed as f64, 3.0);
                            paint_radial_glow(ui.painter(), dc, 7.5 + pulse * 2.0, badge_col, 92);
                            ui.painter().circle_filled(dc, 3.8, badge_col);
                            ui.painter().galley(
                                pos2(br.left() + 25.0, br.center().y - b_galley.size().y * 0.5),
                                b_galley,
                                if tp.is_light {
                                    tp.text_primary
                                } else {
                                    badge_col
                                },
                            );

                            if cur_theme == ThemeId::ObsidianPrism {
                                ui.add_space(6.0);
                                let (deco_r, _) =
                                    ui.allocate_exact_size(vec2(34.0, 22.0), Sense::hover());
                                paint_obsidian_tactical_ticks(
                                    ui.painter(),
                                    deco_r,
                                    palette::with_alpha(badge_col, 130),
                                );
                            }
                        });

                        ui.add_space(12.0);

                        // ── 中部 5 大内核子系统真实遥测行（行高随 font_scale 自适应防 1.30x 截断） ──
                        let row_h = (36.0 * fscale).clamp(32.0, 48.0);
                        for (idx, (title, bar_col, note, (is_ok, status_txt, status_col))) in
                            subsystems.iter().enumerate()
                        {
                            let row_w = ui.available_width();
                            let (rr, _) =
                                ui.allocate_exact_size(vec2(row_w, row_h), Sense::hover());
                            let p = ui.painter();
                            let row_bg = if idx % 2 == 0 {
                                palette::with_alpha(
                                    tp.surface_1,
                                    if tp.is_light { 215 } else { 158 },
                                )
                            } else {
                                palette::with_alpha(
                                    tp.surface_2,
                                    if tp.is_light { 188 } else { 132 },
                                )
                            };
                            p.rect_filled(rr, CornerRadius::same(tp.badge_radius()), row_bg);
                            // 左侧 4px 高亮语义色柱（顶部微斜切感）
                            let bar_r = Rect::from_min_max(
                                pos2(rr.left() + 2.0, rr.top() + 4.0),
                                pos2(rr.left() + 6.0, rr.bottom() - 4.0),
                            );
                            p.rect_filled(bar_r, CornerRadius::same(1), *bar_col);
                            // 底部极细分隔线
                            p.line_segment(
                                [
                                    pos2(rr.left() + 12.0, rr.bottom() - 0.5),
                                    pos2(rr.right() - 8.0, rr.bottom() - 0.5),
                                ],
                                Stroke::new(0.7_f32, palette::with_alpha(tp.hairline, 115)),
                            );

                            p.text(
                                pos2(rr.left() + 18.0, rr.center().y),
                                Align2::LEFT_CENTER,
                                *title,
                                FontId::monospace(theme::scaled_px(12.5)),
                                tp.text_primary,
                            );

                            let note_clipped: String = note.chars().take(24).collect();
                            p.text(
                                pos2(rr.right() - 96.0, rr.center().y),
                                Align2::RIGHT_CENTER,
                                note_clipped,
                                FontId::proportional(theme::scaled_px(11.0)),
                                tp.text_muted,
                            );

                            let dot_c = pos2(rr.right() - 74.0, rr.center().y);
                            if *is_ok {
                                let ph = ui_motion::motion_pulse(
                                    self.elapsed as f64 + idx as f64 * 0.27,
                                    2.6,
                                );
                                paint_radial_glow(p, dot_c, 6.2 + ph * 1.6, *status_col, 86);
                            }
                            p.circle_filled(dot_c, 3.6, *status_col);
                            p.text(
                                pos2(rr.right() - 63.0, rr.center().y),
                                Align2::LEFT_CENTER,
                                *status_txt,
                                FontId::monospace(theme::scaled_px(11.5)),
                                *status_col,
                            );
                            ui.add_space(4.0);
                        }

                        ui.add_space(6.0);
                        // 细分隔线
                        let sep_y = ui.cursor().min.y;
                        ui.painter().line_segment(
                            [
                                pos2(ui.max_rect().left(), sep_y),
                                pos2(ui.max_rect().right(), sep_y),
                            ],
                            Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 175)),
                        );
                        ui.add_space(8.0);

                        // ── 扩展在轨行：EXT-01 // MOONLIGHT GOVERNOR & CORE（全主题语义色柱） ──
                        let ext_w = ui.available_width();
                        let ext_h = (40.0 * fscale).clamp(38.0, 54.0);
                        let (ext_r, ext_resp) =
                            ui.allocate_exact_size(vec2(ext_w, ext_h), Sense::click());
                        if ext_resp.hovered() {
                            ctx.set_cursor_icon(CursorIcon::PointingHand);
                        }
                        {
                            let p = ui.painter();
                            let ext_bg = if ext_resp.hovered() {
                                palette::mix_color(
                                    tp.surface_2,
                                    tp.accent_secondary,
                                    0.12,
                                    if tp.is_light { 235 } else { 192 },
                                )
                            } else {
                                palette::with_alpha(
                                    tp.surface_1,
                                    if tp.is_light { 218 } else { 165 },
                                )
                            };
                            p.rect_filled(ext_r, CornerRadius::same(tp.badge_radius()), ext_bg);
                            let bar_top = Rect::from_min_max(
                                pos2(ext_r.left() + 2.0, ext_r.top() + 5.0),
                                pos2(ext_r.left() + 6.0, ext_r.center().y),
                            );
                            let bar_bot = Rect::from_min_max(
                                pos2(ext_r.left() + 2.0, ext_r.center().y),
                                pos2(ext_r.left() + 6.0, ext_r.bottom() - 5.0),
                            );
                            p.rect_filled(bar_top, CornerRadius::ZERO, tp.accent_secondary);
                            p.rect_filled(bar_bot, CornerRadius::ZERO, tp.semantic_info);

                            p.text(
                                pos2(ext_r.left() + 18.0, ext_r.top() + ext_h * 0.30),
                                Align2::LEFT_CENTER,
                                "EXT-01 // MOONLIGHT GOVERNOR & CORE",
                                FontId::monospace(theme::scaled_px(12.0)),
                                tp.text_primary,
                            );
                            let gov_sub = format!(
                                "{} · 会话 {} · 点击开启 Powertools 仪表盘",
                                self.lifecycle.status_label(),
                                self.chat.sessions.len()
                            );
                            p.text(
                                pos2(ext_r.left() + 18.0, ext_r.bottom() - ext_h * 0.27),
                                Align2::LEFT_CENTER,
                                gov_sub,
                                FontId::proportional(theme::scaled_px(11.0)),
                                tp.text_muted,
                            );

                            let ext_dot_col = if self.online {
                                tp.accent_secondary
                            } else {
                                tp.semantic_warn
                            };
                            let edc = pos2(ext_r.right() - 74.0, ext_r.center().y);
                            paint_radial_glow(p, edc, 7.0, ext_dot_col, 88);
                            p.circle_filled(edc, 3.8, ext_dot_col);
                            p.text(
                                pos2(ext_r.right() - 63.0, ext_r.center().y),
                                Align2::LEFT_CENTER,
                                if self.online { "ONLINE" } else { "STANDBY" },
                                FontId::monospace(theme::scaled_px(11.5)),
                                ext_dot_col,
                            );
                        }
                        if ext_resp.clicked() {
                            open_powertools_clicked = true;
                        }

                        ui.add_space(16.0);

                        // ── 底部主题变形操作按钮行：关闭 / 刷新遥测 / 完整仪表盘 / 高亮警示 重启 Core ──
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 10.0;
                            let avail = ui.available_width();
                            let w_close = 84.0_f32;
                            let w_refresh = 104.0_f32;
                            let w_dash = 114.0_f32;
                            let w_restart =
                                (avail - w_close - w_refresh - w_dash - 30.0).max(126.0);
                            let h_btn = 34.0_f32;

                            if render_kernel_modal_action_btn(
                                ui,
                                "关闭",
                                None,
                                vec2(w_close, h_btn),
                                ControlRole::Standard,
                                tp.text_secondary,
                                self.elapsed,
                            )
                            .clicked()
                            {
                                close_clicked = true;
                            }

                            if render_kernel_modal_action_btn(
                                ui,
                                "刷新遥测",
                                Some(IconKind::RefreshSync),
                                vec2(w_refresh, h_btn),
                                ControlRole::Standard,
                                tp.accent_secondary,
                                self.elapsed,
                            )
                            .clicked()
                            {
                                refresh_clicked = true;
                            }

                            if render_kernel_modal_action_btn(
                                ui,
                                "完整仪表盘",
                                Some(IconKind::VitalPulse),
                                vec2(w_dash, h_btn),
                                ControlRole::PrimaryCta,
                                tp.accent_primary,
                                self.elapsed,
                            )
                            .clicked()
                            {
                                open_powertools_clicked = true;
                            }

                            if render_kernel_modal_action_btn(
                                ui,
                                "重启 Core",
                                Some(IconKind::RefreshSync),
                                vec2(w_restart, h_btn),
                                ControlRole::DangerCta,
                                tp.seal_red,
                                self.elapsed,
                            )
                            .clicked()
                            {
                                restart_core_clicked = true;
                            }
                        });
                    });

                let modal_rect = inner.response.rect;
                let hover_pos = mouse_pos.filter(|&m| modal_rect.expand(56.0).contains(m));
                let modal_fill = if ion_focus || self.low_power_lite_mode {
                    tp.bg_glass_strong
                } else {
                    palette::with_alpha(tp.bg_glass_strong, if tp.is_light { 228 } else { 206 })
                };
                let mut modal_style = soul_gfx::SdfSurfaceStyle::from_theme(
                    &tp,
                    None,
                    Some(modal_fill),
                    Some(tp.accent_primary),
                    None,
                    !ion_focus && !self.low_power_lite_mode,
                    hover_pos,
                );
                if ion_focus || self.low_power_lite_mode {
                    modal_style.refraction_strength = 0.0;
                    modal_style.blur_layer = soul_gfx::BlurSourceLayer::None;
                } else {
                    modal_style.blur_layer = soul_gfx::BlurSourceLayer::L2ModalRackFocus;
                    modal_style.refraction_strength = tp
                        .glass_refraction
                        .max(if tp.is_light { 0.30 } else { 0.36 });
                    modal_style.shimmer_strength = modal_style.shimmer_strength.max(0.42);
                }
                modal_style.border_width = if cur_theme == ThemeId::ObsidianPrism && !tp.is_light {
                    1.65
                } else {
                    tp.border_width.max(1.0)
                };

                // 按八曜主题与当前色板极性配置双光轨（形状语法唯一来源：仅当 tp.use_chamfer 为真时切角，严禁按 ThemeId 硬编码）
                if !tp.is_light {
                    if tp.use_chamfer {
                        modal_style.shape = soul_gfx::ClipShape::Chamfer45 {
                            corners: if cur_theme == ThemeId::ObsidianPrism {
                                [14.0, 14.0, 14.0, 14.0]
                            } else {
                                [0.0, 14.0, 0.0, 14.0]
                            },
                        };
                    }
                    match cur_theme {
                        ThemeId::ObsidianPrism => {
                            modal_style.border_color = tp.accent_primary;
                            modal_style = modal_style.with_dual_rail(tp.seal_red, 0.85);
                        }
                        ThemeId::SpatialAstralStudy | ThemeId::IonTide => {
                            modal_style = modal_style.with_dual_rail(tp.accent_secondary, 0.42);
                        }
                        ThemeId::AbyssalBiolume => {
                            modal_style = modal_style.with_dual_rail(tp.accent_warm, 0.42);
                        }
                        ThemeId::AstrolabeLattice => {
                            modal_style = modal_style.with_dual_rail(tp.accent_secondary, 0.38);
                        }
                        ThemeId::GoldenDuskStudy => {
                            modal_style = modal_style.with_dual_rail(tp.accent_secondary, 0.40);
                        }
                        ThemeId::GeminiStarcat => {
                            modal_style = modal_style.with_dual_rail(tp.accent_secondary, 0.52);
                        }
                        ThemeId::P3rReload => {
                            modal_style.border_color = tp.accent_primary;
                            modal_style = modal_style.with_dual_rail(tp.seal_red, 0.72);
                        }
                        ThemeId::HorizonVoid => {
                            modal_style = modal_style.with_dual_rail(tp.accent_secondary, 0.48);
                        }
                        ThemeId::EndfieldIndustrial => {
                            modal_style.border_color = tp.border_glass;
                            modal_style.border_width = 1.15;
                            modal_style.blur_layer = soul_gfx::BlurSourceLayer::None;
                        }
                        ThemeId::WeaveIndigoNight => {
                            modal_style = modal_style.with_dual_rail(tp.accent_secondary, 0.36);
                        }
                        ThemeId::NeoCeladonEditorial
                        | ThemeId::SunlitConservatory
                        | ThemeId::HorizonPorcelain
                        | ThemeId::TideLetterR2
                        | ThemeId::WeaveLinenDay => {}
                    }
                }

                soul_gfx::paint_sdf_surface_into_slot(
                    ui.painter(),
                    bg_slot,
                    modal_rect,
                    &modal_style,
                );
            });

        if close_clicked {
            self.kernel_diag_open = false;
        }
        if refresh_clicked {
            self.sync_realtime_now();
            self.show_toast("已刷新 5 大内核子系统实时遥测", true);
        }
        if open_powertools_clicked {
            self.kernel_diag_open = false;
            if !self.powertools.dashboard_open() {
                self.powertools.toggle_dashboard();
            }
        }
        if restart_core_clicked {
            self.restart_or_probe_core();
        }
    }

    /// 渲染居中 Cinema Rack Focus 六层详情模态窗（彻底取代旧右侧空黑框抽屉，高度紧凑自适应）
    fn render_focused_layer_modal(&mut self, ctx: &egui::Context, stage_rect: Rect) {
        let pop_t = self.spring_pool.get_or("focused_layer_pop", 0.0);
        if pop_t <= 0.015 && self.focused_dim.is_none() {
            return;
        }
        let Some(dim) = self.focused_dim.or(self.last_drawer_dim) else {
            return;
        };
        let (modal_opacity, modal_scale, modal_dy) = ui_kit::modal_pop_anim_values(pop_t);

        let tp = active_palette();
        let screen = ctx.screen_rect();
        let base_w = (screen.width() * 0.72)
            .clamp(480.0, 740.0)
            .min((screen.width() - 32.0).max(320.0));
        let modal_w = (base_w * modal_scale).max(300.0);
        let content_w = (modal_w - 32.0).max(240.0);
        let max_scroll_h = (stage_rect.height() * 0.42).clamp(150.0, 320.0);

        let accent = dim.themed_color(active_theme());
        let layer_opt: Option<StatusLayer> = self
            .status
            .as_ref()
            .and_then(|s| s.layers.get(dim.key()))
            .cloned();
        let (health_ratio, health_val_txt, level_label, level_col) =
            compute_layer_health(self.online, layer_opt.as_ref());

        let mut close_clicked = false;
        let mut enter_clicked = false;

        // 1. L2 Cinema Rack Focus 渐进景深暗角背景（点击外部空白即收起返回总览）
        egui::Area::new(Id::new("soul_layer_modal_backdrop"))
            .order(Order::Foreground)
            .fixed_pos(screen.min)
            .interactable(self.focused_dim.is_some())
            .show(ctx, |ui| {
                let (bg_r, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
                soul_gfx::paint_rack_focus_backdrop_alpha(ui.painter(), bg_r, &tp, modal_opacity);
                if resp.clicked() && self.focused_dim.is_some() {
                    close_clicked = true;
                }
            });

        // 2. 居中紧凑高定 SDF 详情卡片（接入 ModalPop 弹簧入场/退场）
        let mouse_pos = ctx.input(|i| i.pointer.hover_pos());
        egui::Area::new(Id::new("soul_layer_detail_modal"))
            .order(Order::Tooltip)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, -14.0 + modal_dy))
            .constrain_to(screen)
            .interactable(self.focused_dim.is_some())
            .show(ctx, |ui| {
                ui.multiply_opacity(modal_opacity);
                ui.set_min_width(modal_w);
                ui.set_max_width(modal_w);
                let bg_slot = ui.painter().add(Shape::Noop);
                let inner = Frame::NONE.inner_margin(Margin::same(16)).show(ui, |ui| {
                    ui.set_min_width(content_w);
                    ui.set_max_width(content_w);

                    // 顶部标题行 + 高清徽章 + 关闭按钮
                    ui.horizontal(|ui| {
                        let (ic_r, _) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::hover());
                        ui.painter().circle_filled(
                            ic_r.center(),
                            13.5,
                            palette::with_alpha(accent, 34),
                        );
                        ui.painter().circle_stroke(
                            ic_r.center(),
                            13.5,
                            Stroke::new(1.0_f32, palette::with_alpha(accent, 130)),
                        );
                        let dim_icon = dimension_icon(dim);
                        let drew_badge = dim_icon.canonical_badge_id().is_some_and(|bid| {
                            ui_assets::paint_context_atlas_badge(
                                ui.ctx(),
                                ui.painter(),
                                ic_r.shrink(3.5),
                                bid,
                                4.0,
                                Color32::WHITE,
                            )
                        });
                        if !drew_badge {
                            paint_icon(
                                ui.painter(),
                                ic_r.center(),
                                14.5,
                                dim_icon,
                                accent,
                                self.elapsed,
                            );
                        }

                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 1.0;
                            ui.label(crate::ui_kit::bold_text(
                                dim.short_zh(),
                                15.0,
                                tp.text_primary,
                            ));
                            ui.label(RichText::new(dim.label()).size(11.0).color(tp.text_muted));
                        });

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if action_pill_button(
                                ui,
                                Some(IconKind::Close),
                                "",
                                tp.text_secondary,
                                false,
                                self.elapsed,
                            )
                            .on_hover_text("收起详情回到总览 (Esc)")
                            .clicked()
                            {
                                close_clicked = true;
                            }
                            render_kbd_chip(ui, "Esc");
                        });
                    });

                    ui.add_space(10.0);

                    // 健康度环形仪表 + 状态摘要卡片
                    let summary_slot = ui.painter().add(Shape::Noop);
                    let summary_resp = Frame::NONE.inner_margin(Margin::same(10)).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (ring_r, _) =
                                ui.allocate_exact_size(vec2(72.0, 72.0), Sense::hover());
                            paint_metric_ring(
                                ui.painter(),
                                ring_r.center(),
                                30.0,
                                health_ratio,
                                level_col,
                                5.0,
                                "健康度",
                                &health_val_txt,
                            );
                            ui.add_space(8.0);
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 5.0;
                                status_beacon(
                                    ui,
                                    level_label,
                                    level_col,
                                    self.online
                                        && level_col == crate::theme::active_palette().semantic_ok,
                                    self.elapsed,
                                );
                                let ms_text = layer_opt
                                    .as_ref()
                                    .and_then(|l| l.ms)
                                    .or(self.last_latency_ms)
                                    .map(|m| format!("采样耗时: {m} ms"))
                                    .unwrap_or_else(|| "采样耗时: 等待遥测".to_string());
                                ui.label(
                                    RichText::new(ms_text).size(11.0).color(tp.text_secondary),
                                );
                                let note = layer_opt
                                    .as_ref()
                                    .and_then(|l| l.note.as_deref().or(l.title.as_deref()))
                                    .filter(|s| !s.trim().is_empty())
                                    .unwrap_or(dimension_summary_hint(dim));
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(note).size(11.0).color(tp.text_muted),
                                    )
                                    .wrap(),
                                );
                            });
                        });
                    });
                    paint_glass_panel_into_slot(
                        ui.painter(),
                        summary_slot,
                        summary_resp.response.rect,
                        12.0,
                        palette::mix_color(tp.bg_card, accent, 0.06, 214),
                        accent,
                        false,
                    );

                    // 真实延迟微折线图
                    if self.latency_history.len() >= 2 {
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Core 往返延迟曲线")
                                    .size(11.0)
                                    .color(tp.text_muted),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if let Some(ms) = self.last_latency_ms {
                                    ui.label(crate::ui_kit::bold_text(
                                        format!("{ms} ms"),
                                        11.0,
                                        accent,
                                    ));
                                }
                            });
                        });
                        let (sp_rect, _) = ui
                            .allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
                        paint_sparkline(ui.painter(), sp_rect, &self.latency_history, accent);
                    }

                    ui.add_space(10.0);

                    // 真实层指标明细（强制 max_width 护栏，杜绝超长文本撑爆居中弹窗导致黑屏）
                    ScrollArea::vertical()
                        .id_salt(("modal_layer_metrics", dim.key()))
                        .max_width(content_w)
                        .max_height(max_scroll_h)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.set_max_width(content_w);
                            ui.spacing_mut().item_spacing.y = 6.0;
                            let mut row_idx = 0usize;
                            if let Some(layer) = &layer_opt {
                                for item in &layer.items {
                                    render_drawer_metric_row(
                                        ui,
                                        row_idx,
                                        &item.label,
                                        &item.display_value(),
                                        item.sub.as_deref().or(item.why.as_deref()),
                                        if item.na {
                                            crate::theme::active_palette().semantic_warn
                                        } else {
                                            tp.text_primary
                                        },
                                        accent,
                                    );
                                    row_idx += 1;
                                }
                            }

                            let extra_rows = self.build_dimension_extra_rows(dim);
                            for (k, v, sub) in extra_rows {
                                render_drawer_metric_row(
                                    ui,
                                    row_idx,
                                    &k,
                                    &v,
                                    sub.as_deref(),
                                    accent,
                                    accent,
                                );
                                row_idx += 1;
                            }

                            if row_idx == 0 && !self.online {
                                ui.label(
                                    RichText::new("Core 当前离线，等待连接后自动同步真实指标。")
                                        .size(11.0)
                                        .color(tp.text_muted),
                                );
                            }
                        });

                    ui.add_space(8.0);
                    let sep_y = ui.cursor().min.y;
                    paint_fading_hairline(
                        ui.painter(),
                        ui.max_rect().left() + 4.0,
                        ui.max_rect().right() - 4.0,
                        sep_y,
                        1.0,
                        palette::mix_color(tp.border_glass, accent, 0.35, 118),
                    );
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if action_pill_button(
                            ui,
                            Some(IconKind::ChevronRight),
                            "进入工作台",
                            accent,
                            true,
                            self.elapsed,
                        )
                        .clicked()
                        {
                            enter_clicked = true;
                        }
                        if action_pill_button(
                            ui,
                            None,
                            "返回灵境",
                            tp.text_secondary,
                            false,
                            self.elapsed,
                        )
                        .clicked()
                        {
                            close_clicked = true;
                        }
                    });
                });

                let modal_rect = inner.response.rect;
                let hover_pos = mouse_pos.filter(|&m| modal_rect.expand(56.0).contains(m));
                let mut modal_style = soul_gfx::SdfSurfaceStyle::from_theme(
                    &tp,
                    None,
                    None,
                    Some(accent),
                    Some(accent),
                    true,
                    hover_pos,
                );
                modal_style.refraction_strength = 0.0;
                modal_style.blur_layer = soul_gfx::BlurSourceLayer::None;
                soul_gfx::paint_sdf_surface_into_slot(
                    ui.painter(),
                    bg_slot,
                    modal_rect,
                    &modal_style,
                );
            });

        if close_clicked {
            self.set_focused_dim(None);
        }
        if enter_clicked {
            self.enter_dimension_workspace(dim);
        }
    }

    fn build_dimension_extra_rows(
        &self,
        dim: GalaxyDimension,
    ) -> Vec<(String, String, Option<String>)> {
        let mut rows = Vec::new();
        let h = self.health.as_ref();
        match dim {
            GalaxyDimension::Echo => {
                if let Some(k) = h.and_then(|x| x.kernel.as_ref()) {
                    let err_opt = k
                        .last_error
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty());
                    let state_str = if k.building == Some(true) {
                        "构建索引中…".to_string()
                    } else if k.built == Some(false) {
                        "未完成建库".to_string()
                    } else if k.ready {
                        if err_opt.is_some() {
                            "就绪 (有异常)".to_string()
                        } else {
                            "就绪".to_string()
                        }
                    } else if err_opt.is_some() {
                        "异常未就绪".to_string()
                    } else {
                        "未就绪".to_string()
                    };
                    let detail = match (k.rows, err_opt) {
                        (Some(r), Some(err)) => {
                            let brief: String = err.chars().take(24).collect();
                            let suffix = if err.chars().count() > 24 { "..." } else { "" };
                            Some(format!("索引 {r} 行 · {brief}{suffix}"))
                        }
                        (Some(r), None) => Some(format!("索引 {r} 行")),
                        (None, Some(err)) => {
                            let brief: String = err.chars().take(28).collect();
                            let suffix = if err.chars().count() > 28 { "..." } else { "" };
                            Some(format!("{brief}{suffix}"))
                        }
                        (None, None) => None,
                    };
                    rows.push(("Rust Native Kernel".to_string(), state_str, detail));
                }
                if let Some(sess) = h.and_then(|x| x.sessions) {
                    rows.push(("活跃会话容器".to_string(), format!("{sess} 个"), None));
                }
            }
            GalaxyDimension::Vital => {
                if let Some(hr) = &self.harnesses {
                    rows.push((
                        "多宿主控制通道".to_string(),
                        format!("{} 已接入", hr.connected_count),
                        Some(format!("本地已安装 {}/{}", hr.installed_count, hr.total)),
                    ));
                }
                if let Some(lead) = self
                    .status
                    .as_ref()
                    .and_then(|s| s.watermarks.as_ref())
                    .and_then(|w| w.lead.as_ref())
                {
                    let val = lead
                        .pct
                        .map(|p| format!("{p:.1}%"))
                        .unwrap_or_else(|| "无读数".to_string());
                    rows.push(("Lead 上下文水位".to_string(), val, lead.source.clone()));
                }
            }
            GalaxyDimension::Capability => {
                if let Some(pv) = &self.panels.plugins {
                    rows.push((
                        "热插拔微内核插件".to_string(),
                        format!("{} / {} 活跃", pv.active, pv.total),
                        Some(format!(
                            "动态工具 {} · 路由 {}",
                            pv.dynamic_tools, pv.dynamic_routes
                        )),
                    ));
                }
                if let Some(model) = h.and_then(|x| x.model.as_deref()).filter(|s| !s.is_empty()) {
                    rows.push((
                        "LLM 模型".to_string(),
                        model.to_string(),
                        h.and_then(|x| x.protocol.clone()),
                    ));
                }
            }
            GalaxyDimension::Archive => {
                if let Some(tail) = h.and_then(|x| x.data_dir_tail.as_deref()) {
                    rows.push(("数据归档锚点".to_string(), tail.to_string(), None));
                }
                if let Some(top) = self.extract_hmm_top_title() {
                    rows.push(("当前活跃线索".to_string(), top.to_string(), None));
                }
                rows.push((
                    "灵境立绘纹理槽".to_string(),
                    format!("{} 态已装载", self.live2d_bank.loaded_count()),
                    None,
                ));
            }
            GalaxyDimension::Ops => {
                if let Some(core) = self.status.as_ref().and_then(|s| s.core.as_ref()) {
                    if let Some(rss) = core.rss_mb {
                        rows.push((
                            "Core 进程内存".to_string(),
                            format!("{rss:.1} MB"),
                            core.pid.map(|p| format!("PID {p}")),
                        ));
                    }
                    if let Some(up) = core.uptime_sec {
                        rows.push(("持续运行时长".to_string(), format_uptime(up), None));
                    }
                }
                if let Some(turbo) = h.and_then(|x| x.dsh_turbo.as_ref()) {
                    rows.push((
                        "DSH Turbo 内核".to_string(),
                        if turbo.kernel_ready {
                            "已就绪".to_string()
                        } else {
                            "待启动".to_string()
                        },
                        None,
                    ));
                }
            }
            GalaxyDimension::Events => {
                if let Some(fed) = h.and_then(|x| x.federation.as_ref()) {
                    rows.push((
                        "跨平台联邦星网".to_string(),
                        format!("{} 在线 / {} 节点", fed.online, fed.peers),
                        None,
                    ));
                }
                rows.push((
                    "最近联邦消息".to_string(),
                    format!("{} 条", self.panels.fed_messages.len()),
                    None,
                ));
            }
        }
        rows
    }
    /// 渲染「插件·双核」三态暗玻璃分段器 + 对应工作台
    fn render_plugins_hub_workspace(&mut self, _ctx: &egui::Context, ui: &mut Ui) {
        if matches!(
            self.plugins_hub_tab,
            PluginsHubSubTab::Plugins | PluginsHubSubTab::DualCore
        ) {
            // 绝不在打开插件页时于 UI 线程同步加载 Live2D 纹理（防止 150MB 内存飙升与 2s 掉帧）
            let is_light = active_palette().is_light;
            let bg_opt = if is_light {
                self.live2d_bank.backdrop_for_theme(active_theme())
            } else {
                self.live2d_bank.workshop_bg.as_ref()
            };
            if let Some(bg) = bg_opt {
                let rect = ui.max_rect();
                ui.painter().image(
                    bg.id(),
                    rect,
                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                    Color32::from_rgba_unmultiplied(255, 255, 255, if is_light { 34 } else { 58 }),
                );
            }
        }

        // LG-002：无框轻底雾 + 底部 2px 细光刃子页签条（彻底拆除“外轨套描边胶囊”框中框）
        if let Some(sub) = render_frameless_subtab_bar(
            ui,
            &PluginsHubSubTab::ALL,
            self.plugins_hub_tab,
            PluginsHubSubTab::icon,
            PluginsHubSubTab::label_zh,
            PluginsHubSubTab::accent,
            self.elapsed,
        ) {
            self.plugins_hub_tab = sub;
            self.fetch_plugins_hub_subtab(sub);
        }

        ui.add_space(10.0);

        match self.plugins_hub_tab {
            PluginsHubSubTab::Plugins => {
                render_plugins_panel(ui, &self.api, &mut self.panels, self.elapsed);
            }
            PluginsHubSubTab::DualCore => {
                render_dualcore_panel(ui, &self.api, &mut self.panels, self.elapsed);
            }
            PluginsHubSubTab::Federation => {
                render_federation_panel(ui, &self.api, &mut self.panels, self.elapsed);
            }
            PluginsHubSubTab::SoulVm => {
                self.vm_panel.render_embedded(ui, &self.api, self.elapsed);
            }
        }
    }

    /// Wave C1: 仅当 4 项扩展高频偏好发生变化时原子落盘 `desktop-prefs.json`（确定性回归模式下零写盘）。
    fn sync_desktop_ui_prefs_if_changed(&mut self) {
        if std::env::var("AGENT_SOUL_NO_SINGLE_INSTANCE")
            .ok()
            .as_deref()
            == Some("1")
        {
            return;
        }
        let echo_key = match self.panels.search_mode {
            api::SearchMode::EchoFts => "hybrid",
            api::SearchMode::EchoGraph => "graph",
            api::SearchMode::SessionFrames => "frames",
            api::SearchMode::RustKernel => "rust",
        };
        let team_key = match self.team_view_tab {
            TeamViewTab::Unified => "swarm",
            TeamViewTab::ChatRoom => "chat_room",
            TeamViewTab::Committee => "committee",
        };
        let current = config::DesktopUiPrefs {
            ion_window_mode: self.chat.active_ion_mode(),
            right_inspector_open: self.chat.inspector.open,
            left_rail_collapsed: !self.chat.left_rail_open,
            echo_search_mode: echo_key.to_string(),
            team_default_view: team_key.to_string(),
        };
        if current != self.saved_ui_prefs {
            if config::save_desktop_ui_prefs(&self.prefs_dir, &current).is_ok() {
                self.saved_ui_prefs = current;
            }
        }
    }
}

impl eframe::App for AgentSoulApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        // 允许独立无边框透明悬浮桌宠视口清屏为全透明；主工作台面板均显式填充实色背景，不受影响
        [0.0, 0.0, 0.0, 0.0]
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let profile_start = self.frame_profiler.begin_frame();
        let dt = ctx.input(|i| i.stable_dt).clamp(0.001, 0.05);
        self.elapsed += dt;
        self.spotlight_tour.anchors.reset_frame();
        spotlight_tour::reset_ctx_anchors(ctx);
        self.v22_tex_cache.begin_frame();
        if !self.low_power_lite_mode {
            self.v22_tex_cache.poll_async_uploads(ctx);
        }
        self.drain_api_events(ctx);
        // 消费工作台触发的角色快调轻弹层联动，并同步本帧 ION 04 三态到全局渲染/动效门控
        if self.chat.pending_open_role_popover {
            self.chat.pending_open_role_popover = false;
            self.role_quick_popover_open = true;
            if self.live2d_state.available_avatars.is_empty() {
                self.api.fetch_avatars();
            }
        }
        let effective_ion_mode = self.effective_ion_window_mode();
        theme::set_active_ion_window_mode(effective_ion_mode);
        let ion_focus_solid = ion::is_focus_solid_canvas(effective_ion_mode);
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F8)) {
            if self.low_power_lite_mode {
                self.show_toast("请先退出低功耗模式，再按 F8 切换界面", false);
            } else {
                let mode = toggle_f8_shell(self.shell_mode);
                // P1-9 闭环：试穿期间按 F8 仅更新草稿壳快照，非试穿期同步提交主题中心草稿与持久化壳态
                if self.theme_center.is_previewing() {
                    self.theme_center.preview_shell_mode(mode);
                    self.set_desktop_shell_mode_preview(mode);
                } else {
                    self.set_desktop_shell_mode(mode);
                }
                self.tide_r2.set_view(if mode == DesktopShellMode::TideArc {
                    tide_r2::TideR2View::Home
                } else {
                    tide_r2::TideR2View::Workspace
                });
                self.show_toast(
                    if mode == DesktopShellMode::TideArc {
                        "已切换到 Tide Arc 重构界面，当前主题配色保持不变"
                    } else {
                        "已切换到经典工作台，当前主题配色保持不变"
                    },
                    true,
                );
            }
        }
        if let Some((msg, ok)) = self.soulrig.poll(&mut self.live2d_state) {
            self.show_toast(msg, ok);
        }
        // P0-2 托管退出码 75 自动拉起（AGENT_SOUL_SUPERVISED=1 下 Core 通过 /api/system/restart-core 退出后由桌面端统一接管）
        if self.lifecycle.poll_supervised_restart_exit() {
            let _ = CoreLifecycle::wait_for_core_release(&self.cfg, Duration::from_secs(3));
            self.lifecycle = CoreLifecycle::spawn_managed(&self.cfg);
            self.recovery.mark_restarting();
            self.online = false;
            self.api.fetch_health();
            self.api.fetch_status();
            self.show_toast("检测到 Core 请求重启，正在重新拉起托管实例…", true);
        }
        self.drain_floating_companion_cmds(ctx);
        self.sync_pet_settings_snapshot();
        self.handle_pet_settings_actions(ctx);

        // 1. 消费全局 Alt+Space 热键 / 应用内 Alt+Space / 关闭拦截 / 系统托盘左键与原生右键菜单 / 全局快捷键
        if self.hotkey_service.take_triggered() {
            self.open_lingxi_launcher();
            self.restore_from_tray(ctx);
        }
        // 拦截点击窗口右上角 X：按持久化偏好选择每次询问、直接隐藏到托盘或放行彻底退出
        if ctx.input(|i| i.viewport().close_requested()) {
            if self.allow_close {
                // 明确放行（确认退出 / 托盘退出 / 重启 / 更新自动退出）
            } else {
                match self.close_behavior {
                    CloseWindowBehavior::Exit => {
                        self.allow_close = true;
                    }
                    CloseWindowBehavior::HideToTray => {
                        ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                        self.hide_to_tray(ctx, false);
                    }
                    CloseWindowBehavior::Ask => {
                        ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                        self.close_prompt_remember = false;
                        if !self.close_prompt_open {
                            soul_gfx::bump_modal_rack_focus_epoch();
                        }
                        self.close_prompt_open = true;
                        ctx.request_repaint();
                    }
                }
            }
        }
        // 灵犀命令面板热键统一收敛于 Ctrl+K，避免与 Windows 系统菜单 Alt+Space 冲突
        if self.tray_icon.take_activate_requested() {
            self.restore_from_tray(ctx);
        }
        let main_focused_now = ctx.input(|i| i.focused);
        let minimized_now = ctx.input(|i| i.viewport().minimized.unwrap_or(false));
        for tray_action in self.tray_icon.drain_actions() {
            match tray_action {
                TrayAction::ToggleMainWindow => {
                    // ★ FIX(tray-click-always-show)：托盘左键点击的语义就是「我要看到窗口」，
                    //   原实现是 toggle —— 依赖 hidden_to_tray / minimized / focused 三个状态，
                    //   但窗口被 ViewportCommand::Visible(false) 隐藏后，egui 侧拿到的
                    //   focused / minimized 会滞后，很容易被判成「已经在前台」，
                    //   于是点一下反而走了 hide_to_tray，表现就是点击没反应。
                    //   这里改成无条件唤起：点托盘 = 显示并置顶主窗。
                    //   （要收进托盘仍可用 X 按钮、右上角 ··· 菜单或托盘右键菜单，能力不丢。）
                    let _ = (minimized_now, main_focused_now);
                    self.restore_from_tray(ctx);
                }
                TrayAction::FocusMainWindow => {
                    self.restore_from_tray(ctx);
                }
                TrayAction::HideToTray => {
                    self.hide_to_tray(ctx, true);
                }
                TrayAction::ToggleFloatingCompanion => {
                    self.toggle_floating_companion(ctx);
                }
                TrayAction::RecoverFloatingPet => {
                    self.recover_floating_pet_window(ctx);
                }
                TrayAction::ToggleWallpaperMode => {
                    let next_enable = self.wallpaper_mount.is_none();
                    self.toggle_wallpaper_mount(next_enable);
                    if !next_enable {
                        self.restore_from_tray(ctx);
                    }
                }
                TrayAction::OpenChat => {
                    self.restore_from_tray(ctx);
                    self.switch_to_tab(WorkspaceTab::Chat);
                }
                TrayAction::OpenStage => {
                    self.restore_from_tray(ctx);
                    self.switch_to_tab(WorkspaceTab::Stage);
                }
                TrayAction::OpenAurabot => {
                    self.restore_from_tray(ctx);
                    self.switch_to_tab(WorkspaceTab::Events);
                }
                TrayAction::OpenThemeCenter => {
                    self.restore_from_tray(ctx);
                    self.open_theme_center();
                }
                TrayAction::CheckUpdate => {
                    self.restore_from_tray(ctx);
                    let act = self.update_ui.request_force_check();
                    self.apply_update_ui_actions(ctx, vec![act]);
                }
                TrayAction::CycleTheme => {
                    let next = active_theme().next();
                    self.apply_and_persist_theme(ctx, next);
                }
                TrayAction::RestartCore => {
                    self.upgrade_restart_core();
                }
                TrayAction::RestartApp => {
                    self.request_app_restart(ctx);
                }
                TrayAction::ExitApp => {
                    self.close_prompt_open = false;
                    self.allow_close = true;
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            }
        }

        // 1b. 检测托盘隐藏/最小化休眠态：15s 低功耗心跳 + 挂起主窗 UI 与 Live2D/粒子渲染
        let main_sleeping =
            self.hidden_to_tray || ctx.input(|i| i.viewport().minimized.unwrap_or(false));
        self.api.set_background_sleeping(main_sleeping);
        self.api.set_genesis_tray(main_sleeping);
        if self.was_sleeping_in_tray && !main_sleeping {
            self.was_sleeping_in_tray = false;
            self.sync_realtime_now();
        } else {
            self.was_sleeping_in_tray = main_sleeping;
        }
        if main_sleeping || self.last_poll.elapsed() >= self.recovery.poll_interval() {
            self.poll_periodic(main_sleeping);
        }
        self.sync_tray_tooltip();

        // v2.5 无痛更新心跳：启动 5s 后静默检测一次 + 下载期间 400ms 轮询进度
        let upd_tick_actions = self.update_ui.tick(self.online);
        if !upd_tick_actions.is_empty() {
            self.apply_update_ui_actions(ctx, upd_tick_actions);
        }

        // v4.3.2 Wave 11 双轨更新检测：Core 首次健康在线时自动拉取偏好并静默检测一次
        if self.online && !self.dual_updater_boot_triggered {
            self.dual_updater_boot_triggered = true;
            self.apply_dual_updater_actions(vec![
                DualChannelUpdaterAction::LoadPrefs,
                DualChannelUpdaterAction::CheckNow { force: false },
            ]);
        }

        let motion_mode = theme::active_motion_mode();
        if main_sleeping {
            // 主窗口隐藏到托盘或最小化时进入真正零能耗休眠：
            // 仅在悬浮桌宠仍开启时驱动悬浮视口，主窗口跳过全部 UI/Live2D/粒子更新与绘制
            let floating_active_60fps = if self.floating_companion_open {
                self.render_floating_companion_viewport(ctx, dt, false);
                self.floating_bridge
                    .lock()
                    .ok()
                    .is_some_and(|st| st.last_active_60fps)
            } else {
                false
            };
            let interval_ms = compute_idle_repaint_interval_ms(RepaintBudgetInput {
                hidden_or_minimized: true,
                low_power_lite_mode: self.low_power_lite_mode,
                wallpaper_mounted: false,
                floating_companion_open: self.floating_companion_open,
                floating_active_60fps,
                focused: false,
                motion_mode,
                springs_or_morph_active: false,
                is_stage_tab: false,
                chat_rig_visible: false,
                active_rig_motion: false,
                speaking: self.chat.is_streaming_output(),
                voice_playing: self.soulrig.is_voice_playing(),
                online: self.online,
                update_downloading: self.update_ui.is_downloading_or_verifying(),
                auto_check_pending: !self.update_ui.auto_check_dispatched,
                toast_active: false,
            });
            if let Some(ms) = interval_ms {
                if ms == 0 {
                    ctx.request_repaint();
                } else {
                    ctx.request_repaint_after(Duration::from_millis(ms));
                }
            }
            self.frame_profiler.end_frame(profile_start, true);
            return;
        }

        // 1b. v2.6.0 Win32 WorkerW 动态壁纸模式：当任意全屏/最大化窗口遮挡桌面时自动进入 0% GPU 休眠
        if let Some(ref wp_st) = self.wallpaper_mount {
            if wallpaper::is_desktop_occluded_for(wp_st.hwnd) {
                self.api.set_background_sleeping(true);
                self.poll_periodic(true);
                // ★ 和上面托盘休眠分支一样，悬浮桌宠的子视口每帧都要「用到」一次：
                //   egui 会在帧末删掉本帧没被调用的视口，直接 return 会把桌宠窗口销毁，遮挡结束后位置复位、GL 资源重建。
                if self.floating_companion_open {
                    self.render_floating_companion_viewport(ctx, dt, false);
                }
                ctx.request_repaint_after(Duration::from_millis(500));
                self.frame_profiler.end_frame(profile_start, true);
                return;
            }
        }

        // 1c. 若开启绕边情绪流光，每 25 秒低功耗静默同步一次 Always-On 主导情绪态
        if self.online
            && active_theme_overrides().mood_border_beam
            && self.last_always_on_poll.elapsed() >= Duration::from_secs(25)
        {
            self.last_always_on_poll = Instant::now();
            self.api.fetch_always_on_emotion();
        }

        self.handle_global_shortcuts(ctx);
        if let Some(new_theme) = self.settings.take_pending_theme_change() {
            self.apply_and_persist_theme(ctx, new_theme);
        }

        // 2. 按需驱动 Live2D / SoulRig 流式口型能量与 AffectiveDirector（纯白极简低功耗模式与纯静态管理页完全跳过离屏骨骼/粒子步进）
        let speaking = self.chat.is_streaming_output();
        let voice_playing = self.soulrig.is_voice_playing();
        let chat_rig_visible = !self.low_power_lite_mode
            && self.tab == WorkspaceTab::Chat
            && self.chat.inspector_is_visible()
            && self.chat.inspector.active_tab == workspace::right_inspector::InspectorTab::SoulRig
            && (self.soulrig.is_render_active() || self.stage_ctrl.active_actor().is_some());
        let avatar_or_stage_active = !self.low_power_lite_mode
            && (self.tab == WorkspaceTab::Stage
                || self.companion_mode
                || self.floating_companion_open
                || self.hero_morph.active
                || chat_rig_visible
                || speaking
                || voice_playing);

        if avatar_or_stage_active {
            self.chat.tick_speech_energy(dt);
            let speech_energy = self.chat.streaming_speech_energy();
            self.live2d_state
                .drive_streaming_lip_sync(speaking, speech_energy, dt);
            self.chat.affective.set_zen_mode(self.chat.zen_mode);
            self.chat.affective.on_tts_speaking(voice_playing);
            self.chat.affective.advance(dt);
            if let Some(dir) = self.chat.affective.take_directive() {
                self.live2d_state.set_action(dir.action);
                if let Some(motion_id) = dir.motion_id {
                    let _ = self.soulrig.play_motion(motion_id);
                }
                if let Some(w) = dir.whisper {
                    if !voice_playing {
                        self.live2d_state.show_bubble_silent(w, 4.4);
                    }
                }
            }
            self.soulrig
                .set_affective_modulation(self.chat.affective.current_modulation());
            // 同步最新口型与声画情绪至 StageController，供 Chat 右翼活体舞台无缝继承
            {
                let tp_sync = active_palette();
                let mut sync_mod = self.chat.affective.current_modulation();
                sync_mod.blush_boost = sync_mod
                    .blush_boost
                    .max(self.live2d_state.blush_alpha.clamp(0.0, 1.0));
                if matches!(
                    self.live2d_state.action,
                    Live2DAction::Happy | Live2DAction::Butterfly
                ) {
                    sync_mod.smile_boost = sync_mod.smile_boost.max(0.85);
                }
                let sync_in = stage::StageAffectiveInput::from_live2d(
                    ctx.cumulative_pass_nr().max(1),
                    dt,
                    &self.live2d_state,
                    self.chat.affective.current_state(),
                    sync_mod,
                    self.chat.zen_mode,
                    &tp_sync,
                    stage::BottomFeather::NONE,
                );
                self.stage_ctrl.sync_companion_input(&sync_in);
            }
        }
        if let Some(whisper) = self.chat.take_pending_companion_whisper() {
            if !voice_playing {
                self.live2d_state.show_bubble_silent(whisper, 5.2);
            }
        }
        if self.chat.take_pending_open_floating_companion() {
            self.toggle_floating_companion(ctx);
        }
        if self
            .chat
            .take_pending_companion_toast()
            .is_some_and(|(msg, ok)| {
                self.show_toast(msg, ok);
                true
            })
        {}
        if let Some(cue) = self.live2d_state.take_clicked_proactive_cue() {
            if self.companion_mode {
                self.toggle_companion_mode(ctx);
            }
            if let Some(ptr) = cue.ptr.filter(|s| !s.trim().is_empty()) {
                self.open_echo_ptr_and_switch(ptr);
            } else {
                self.switch_to_tab(WorkspaceTab::Echo);
            }
        }

        if !self.palette_state.open && !self.companion_mode {
            self.handle_stage_shortcuts(ctx);
        }

        // ── 一镜到底统一弹簧引擎单次步进（消灭每帧重复 tick 导致的 2x 物理失真与多余算力消耗） ──
        let target_layer_pop = if self.focused_dim.is_some() { 1.0 } else { 0.0 };
        let layer_cfg = if self.focused_dim.is_some() {
            ui_motion::SpringConfig::MODAL_POP
        } else {
            ui_motion::SpringConfig::MODAL_CLOSE
        };
        let _ = self.spring_pool.animate_channel(
            "focused_layer_pop",
            target_layer_pop,
            0.0,
            layer_cfg,
            ui_motion::MotionChannel::OpacityOrColor,
        );
        // ION v2.0 三态单源壁纸通透度插值：Home(0.95) <-> Together(非读 0.58 / 阅读 0.31 暗 / 0.25 亮)；进出 Focus 严守 0ms 瞬切
        let target_ion_backdrop = ion::backdrop_opacity_for_state(
            effective_ion_mode,
            self.is_ion_reading_context(),
            active_palette().is_light,
        );
        let prev_ion_backdrop = self
            .spring_pool
            .get_or("ion_backdrop_scale", target_ion_backdrop);
        if ion_focus_solid
            || prev_ion_backdrop <= 0.01
            || theme::active_motion_mode() == theme::MotionMode::Off
        {
            self.spring_pool
                .snap("ion_backdrop_scale", target_ion_backdrop);
        } else {
            let _ = self.spring_pool.animate_channel(
                "ion_backdrop_scale",
                target_ion_backdrop,
                prev_ion_backdrop,
                ui_motion::SpringConfig::SNAPPY_TAB,
                ui_motion::MotionChannel::OpacityOrColor,
            );
        }
        let springs_active = self.spring_pool.tick(dt);
        let ion_backdrop_scale = self.current_ion_backdrop_scale(effective_ion_mode);

        // 240ms 主题切换色彩插值（节流刷新 set_visuals，收敛帧清除覆写并触发一次 L1 Blur）
        if self.theme_xfade.active {
            let t = self.spring_pool.get_or("theme_xfade", 1.0).clamp(0.0, 1.0);
            let settled = !self
                .spring_pool
                .state("theme_xfade")
                .is_some_and(|s| s.is_active())
                || t >= 0.995;
            if settled {
                self.theme_xfade.active = false;
                self.theme_xfade.last_visuals_t = 1.0;
                theme::set_render_palette_override(None);
                ctx.set_visuals(theme::build_visuals_for_palette(
                    self.theme_xfade.to_palette,
                ));
            } else {
                let blended = theme::ThemePalette::lerp(
                    &self.theme_xfade.from_palette,
                    &self.theme_xfade.to_palette,
                    t,
                );
                theme::set_render_palette_override(Some(blended));
                if (t - self.theme_xfade.last_visuals_t).abs() >= 0.06 {
                    self.theme_xfade.last_visuals_t = t;
                    ctx.set_visuals(theme::build_visuals_for_palette(blended));
                }
            }
        }

        // 提案 A 共享坐标镜头推移步进
        let hero_morph_active = self.hero_morph.step(dt, motion_mode);
        self.live2d_state.hero_morph_overlay_active =
            hero_morph_active && motion_mode == theme::MotionMode::Full;

        if let Some(t) = &self.toast {
            if Instant::now() > t.until {
                self.toast = None;
            }
        }

        let floating_active_60fps = self.floating_companion_open
            && self
                .floating_bridge
                .lock()
                .ok()
                .is_some_and(|st| st.last_active_60fps);
        let active_rig_motion = !self.low_power_lite_mode
            && (floating_active_60fps
                || voice_playing
                || speaking
                || self.stage_ctrl.needs_continuous_60fps());
        let now = Instant::now();
        // 主题同步退避到期自动触发一次重发（绝不 0ms 紧循环）
        if self.pending_core_theme_intent.is_some()
            && self.core_theme_sync_in_flight.is_none()
            && self
                .core_theme_sync_next_retry_at
                .is_some_and(|retry_at| now >= retry_at)
        {
            self.core_theme_sync_next_retry_at = None;
            self.send_pending_core_theme_sync();
        }
        let pointer_drag = ctx.input(|input| input.pointer.any_down());
        let star_map_active = self.tab == WorkspaceTab::Echo
            && self.panels.echo_sub_tab == panels::EchoSubTab::StarMap
            && motion_mode == theme::MotionMode::Full
            && !self.low_power_lite_mode
            && (self.panels.star_map.auto_rotate
                || self.panels.star_map.vel_yaw.abs() > 0.002
                || self.panels.star_map.vel_pitch.abs() > 0.002);
        let mut scheduler = self.frame_scheduler.lock().unwrap_or_else(|error| {
            eprintln!("帧调度器锁已损坏，继续使用内部状态: {error}");
            error.into_inner()
        });
        scheduler.set_active(
            frame_scheduler::MAIN_VIEWPORT_KEY,
            frame_scheduler::ActivityReason::PointerDrag,
            pointer_drag,
        );
        scheduler.set_active(
            frame_scheduler::MAIN_VIEWPORT_KEY,
            frame_scheduler::ActivityReason::Spring,
            springs_active || hero_morph_active,
        );
        scheduler.set_active(
            frame_scheduler::MAIN_VIEWPORT_KEY,
            frame_scheduler::ActivityReason::SseStream,
            self.chat.is_streaming_output(),
        );
        scheduler.set_active(
            frame_scheduler::MAIN_VIEWPORT_KEY,
            frame_scheduler::ActivityReason::Live2d,
            active_rig_motion || speaking || voice_playing,
        );
        scheduler.set_active(
            frame_scheduler::MAIN_VIEWPORT_KEY,
            frame_scheduler::ActivityReason::StarMap,
            star_map_active,
        );
        scheduler.set_active(
            frame_scheduler::MAIN_VIEWPORT_KEY,
            frame_scheduler::ActivityReason::AutoRotate,
            star_map_active && self.panels.star_map.auto_rotate,
        );
        scheduler.set_active(
            frame_scheduler::MAIN_VIEWPORT_KEY,
            frame_scheduler::ActivityReason::ThemeTransition,
            self.theme_xfade.active,
        );
        scheduler.set_active(
            frame_scheduler::MAIN_VIEWPORT_KEY,
            frame_scheduler::ActivityReason::FloatingCompanion,
            floating_active_60fps,
        );
        scheduler.set_active(
            frame_scheduler::MAIN_VIEWPORT_KEY,
            frame_scheduler::ActivityReason::Wallpaper,
            self.wallpaper_mount.is_some() && motion_mode != theme::MotionMode::Off,
        );

        let mut deadline = self.toast.as_ref().map(|toast| toast.until);
        if !self.update_ui.auto_check_dispatched {
            let update_deadline = now + Duration::from_millis(500);
            deadline = Some(deadline.map_or(update_deadline, |current| current.min(update_deadline)));
        }
        if !self.online {
            let health_deadline = self.last_poll + self.recovery.poll_interval();
            deadline = Some(deadline.map_or(health_deadline, |current| current.min(health_deadline)));
        }
        if self.online && active_theme_overrides().mood_border_beam {
            let mood_deadline = self.last_always_on_poll + Duration::from_secs(25);
            deadline = Some(deadline.map_or(mood_deadline, |current| current.min(mood_deadline)));
        }
        if let Some(retry_at) = self.core_theme_sync_next_retry_at {
            if self.pending_core_theme_intent.is_some() {
                deadline = Some(deadline.map_or(retry_at, |current| current.min(retry_at)));
            }
        }
        // 在团队作战群聊页且存在运行中的 Codex 专家/流水线，或当前在 Swarm 群且存在 working 状态的 Soul 成员时，
        // 设 2.5s 周期唤醒以确保不移动鼠标也能自动刷新群聊消息与进度
        if self.online
            && self.tab == WorkspaceTab::Team
            && (self.panels.codex_deck.has_active_work() || self.has_active_swarm_soul_working())
        {
            let codex_deadline = now + Duration::from_millis(2500);
            deadline = Some(deadline.map_or(codex_deadline, |current| current.min(codex_deadline)));
        }
        scheduler.set_deadline(frame_scheduler::MAIN_VIEWPORT_KEY, deadline);
        let repaint_delay = scheduler.on_frame(frame_scheduler::MAIN_VIEWPORT_KEY, now);
        let static_frame = !scheduler
            .has_activity_or_deadline(frame_scheduler::MAIN_VIEWPORT_KEY, now);
        drop(scheduler);
        if let Some(delay) = repaint_delay {
            ctx.request_repaint_after(delay);
        }

        // ── 迷你桌面伴随态分支（AlwaysOnTop 精简 Live2D + 一行速聊） ────────
        if self.companion_mode {
            self.render_companion_mode_ui(ctx, dt);
            if let Some(avatar_id) = self.live2d_state.take_pending_avatar_select() {
                self.api.select_avatar(avatar_id, None);
            }
            if self.palette_state.open {
                self.render_lingxi_launcher_overlay(ctx);
            }
            notify::panel::render_notify_toasts(ctx);
            self.render_floating_companion_viewport(ctx, dt, true);
            self.frame_profiler.end_frame(profile_start, static_frame);
            return;
        }

        // ── 顶部琉璃导航栏（方案 B 3 域灵动岛 · 专注态保留顶栏供随时切回；Zen / 纯壁纸模式下隐去）& 底部极简状态栏 ──
        let wallpaper_zen = self.wallpaper_mount.is_some() || self.pure_wallpaper_mode;
        let zen_active = self.tab == WorkspaceTab::Chat && self.chat.zen_mode && !ion_focus_solid;
        if !zen_active && !wallpaper_zen && self.shell_mode == DesktopShellMode::Classic {
            self.render_top_chrome(ctx, dt);
            self.render_core_version_mismatch_banner(ctx);
            self.render_bottom_chrome(ctx);
        }

        // ★ v2.2 彻底消灭 Chat 页双右栏叠罗汉：原 Powertools 概览已优雅融入唯一右翼 Inspector 的「引擎遥测」Tab！

        // ── 主工作区 ────────────────────────────────────────────────────────
        let tp = active_palette();
        if self.tab != WorkspaceTab::Settings
            || self.settings.sub_tab != SettingsSubTab::ThemeCenter
        {
            self.tide_r2.assets.release_preview();
        }
        let tide_core_status = match self.recovery.link_state() {
            CoreLinkState::Online => tide_r2::CoreStatus {
                label: self
                    .last_latency_ms
                    .map(|ms| format!("在线 · {ms}ms"))
                    .unwrap_or_else(|| "Core 在线".to_string()),
                color: tp.semantic_ok,
            },
            CoreLinkState::BusyHighLatency => tide_r2::CoreStatus {
                label: "Core 繁忙 · 高延迟".to_string(),
                color: tp.semantic_warn,
            },
            CoreLinkState::Offline => tide_r2::CoreStatus {
                label: "Core 离线".to_string(),
                color: tp.semantic_err,
            },
        };
        let tide_arc_home = self.shell_mode == DesktopShellMode::TideArc
            && self.tide_r2.view == tide_r2::TideR2View::Home;
        let arc_home_backdrop = if tide_arc_home
            && !self.low_power_lite_mode
            && !matches!(
                active_theme(),
                ThemeId::TideLetterR2 | ThemeId::HorizonVoid | ThemeId::HorizonPorcelain
            ) {
            let cur_theme = active_theme();
            let overrides = active_theme_overrides();
            if cur_theme == ThemeId::P3rReload {
                let p3r_entry = overrides
                    .p3r_wallpaper_slug
                    .as_deref()
                    .and_then(|slug| self.p3r_wallpapers.find_by_slug(slug))
                    .or_else(|| {
                        overrides
                            .p3r_cast_id
                            .as_deref()
                            .and_then(|cast| self.find_p3r_wallpaper_for_cast(cast))
                    })
                    .or_else(|| self.p3r_wallpapers.default_allout_or_first())
                    .cloned();
                p3r_entry
                    .as_ref()
                    .and_then(|entry| {
                        self.v22_tex_cache
                            .load_p3r_wallpaper_full_with_meta(ctx, entry)
                    })
                    .map(|visual| (visual.tex_id, visual.size))
                    .or_else(|| {
                        self.v22_tex_cache.load_theme_backdrop_for_cast(
                            ctx,
                            &self.v22_assets,
                            cur_theme,
                            overrides.p3r_cast_id.as_deref(),
                        )
                    })
            } else {
                self.v22_tex_cache
                    .load_theme_backdrop(ctx, &self.v22_assets, cur_theme)
            }
        } else {
            None
        };
        let inner_margin = if wallpaper_zen {
            Margin::same(0)
        } else if self.shell_mode == DesktopShellMode::TideArc
            && self.tide_r2.view != tide_r2::TideR2View::Workspace
        {
            Margin::same(0)
        } else if self.shell_mode == DesktopShellMode::TideArc {
            Margin {
                left: if matches!(self.tab, WorkspaceTab::Echo | WorkspaceTab::Settings) {
                    12
                } else {
                    12
                },
                right: 12,
                top: 54,
                bottom: 10,
            }
        } else {
            match self.tab {
                WorkspaceTab::Stage if self.stage_sub_tab == StageSubTab::Live2D => Margin::same(0),
                WorkspaceTab::Chat => Margin::symmetric(12, 10),
                _ => Margin::symmetric(14, 10),
            }
        };
        let mut stage_bounds: Option<Rect> = None;
        let mut stage_evaluated_this_frame = false;
        let frame_id = ctx.cumulative_pass_nr();

        let mut pending_stage_deck_action: Option<StageDeckAction> = None;
        let mut pending_theme_center_action: Option<ThemeCenterAction> = None;
        let mut pending_dual_updater_actions: Vec<DualChannelUpdaterAction> = Vec::new();
        let mut pending_always_on_action: Option<AlwaysOnIntentAction> = None;
        let mut pending_exit_lite_mode = false;
        let mut tide_entry_open: Option<tide_r2::EntryDestination> = None;
        let mut tide_stage_subtab: Option<usize> = None;
        let p3r_home_cast_before = self.theme_center.p3r_selected_idx;
        let p3r_home_style_before = self.theme_center.p3r_style_filter;
        const PAGE_NAMES: [&str; 7] = ["对话", "灵境", "记忆", "团队", "灵犀", "插件", "设置"];
        const MEMORY_ITEMS: [&str; 3] = ["记忆中枢", "认知与情绪", "既视感"];
        const SETTINGS_ITEMS: [&str; 7] = [
            "模型与核心",
            "主题中心",
            "平台与工作区",
            "手机配对",
            "灵魂方舟",
            "声音与播报",
            "开发者",
        ];
        let sidebar_spec = match (self.shell_mode, self.tide_r2.view, self.tab) {
            (DesktopShellMode::TideArc, tide_r2::TideR2View::Workspace, WorkspaceTab::Echo) => {
                Some((
                    "03 / MEMORY · 记忆档案",
                    &MEMORY_ITEMS[..],
                    match self.memory_view_tab {
                        MemoryViewTab::Echo => 0,
                        MemoryViewTab::Cognitive => 1,
                        MemoryViewTab::DejaVu => 2,
                    },
                ))
            }
            (DesktopShellMode::TideArc, tide_r2::TideR2View::Workspace, WorkspaceTab::Settings) => {
                Some((
                    "07 / SYSTEM · 校准手册",
                    &SETTINGS_ITEMS[..],
                    match self.settings.sub_tab {
                        SettingsSubTab::ModelAndCore => 0,
                        SettingsSubTab::ThemeCenter => 1,
                        SettingsSubTab::HostsAndWorkspaces => 2,
                        SettingsSubTab::MobilePairing => 3,
                        SettingsSubTab::SoulArk => 4,
                        SettingsSubTab::Notify => 5,
                        SettingsSubTab::DeveloperEcosystem => 6,
                    },
                ))
            }
            _ => None,
        };
        let arc_ui_layout = tide_r2::UiPresetLayout::from_value(
            &self.theme_center.draft_ui_preset_layout,
        );
        let mut sidebar_action = None;
        if let Some((title, items, selected)) = sidebar_spec {
            egui::SidePanel::left("tide_arc_archive_sidebar")
                .exact_width(248.0)
                .resizable(false)
                .frame(Frame::NONE.fill(tp.bg_chrome))
                .show(ctx, |ui| {
                    sidebar_action = tide_r2::render_arc_sidebar(
                        ui,
                        title,
                        items,
                        selected,
                        &arc_ui_layout,
                    );
                });
        }

        let central_canvas_fill = if ion_focus_solid {
            ion::focus_solid_canvas_color(!tp.is_light)
        } else {
            tp.bg_void
        };
        egui::CentralPanel::default()
            .frame(Frame::NONE.fill(central_canvas_fill).inner_margin(inner_margin))
            .show(ctx, |ui| {
                // 在主视口共享 GL 上下文中及时销毁已关闭悬浮桌宠、已卸载 `.microrig` 活体与离屏模糊金字塔的 GPU 显存
                self.floating_gl
                    .paint_drain_pending_destroy(ui.painter(), ui.max_rect());
                if self.stage_ctrl.pending_cleanup_count() > 0 {
                    self.stage_ctrl
                        .flush_pending_gl_cleanups(ui.painter(), ui.max_rect());
                }
                if self.pending_gl_blur_purge {
                    self.pending_gl_blur_purge = false;
                    soul_gfx::purge_gl_blur_caches_on_next_frame(ui.painter(), ui.max_rect());
                }
                if self.shell_mode == DesktopShellMode::TideArc {
                    match self.tide_r2.view {
                        tide_r2::TideR2View::Home => {
                            tide_entry_open = tide_r2::render_arc_home(
                                ui,
                                &mut self.tide_r2.assets,
                                active_theme(),
                                arc_home_backdrop,
                                &arc_ui_layout,
                                &tide_core_status,
                                &mut self.tide_r2.selected_route,
                                !self.low_power_lite_mode,
                                &mut self.theme_center.p3r_selected_idx,
                                &mut self.theme_center.p3r_style_filter,
                            );
                            return;
                        }
                        tide_r2::TideR2View::CharacterArchive
                            if active_theme() == ThemeId::TideLetterR2 =>
                        {
                            tide_stage_subtab = tide_r2::render_character_archive(
                                ui,
                                &mut self.tide_r2.assets,
                                &mut self.tide_r2.selected_profile,
                            );
                            return;
                        }
                        tide_r2::TideR2View::CharacterArchive => {
                            self.tide_r2.set_view(tide_r2::TideR2View::Workspace);
                        }
                        tide_r2::TideR2View::Workspace => {}
                    }
                }
                let panel_full_rect = ui.max_rect().expand2(vec2(
                    inner_margin.left as f32,
                    inner_margin.top as f32,
                ));
                self.last_panel_rect = panel_full_rect;
                let screen_rect = ctx.screen_rect();
                let cur_theme = active_theme();
                let overrides = active_theme_overrides();
                let (theme_bg_src, p3r_bg_visual) = if self.low_power_lite_mode || ion_focus_solid {
                    // 纯白极简低功耗模式 / ION Focus 纯色实底态：物理隐藏一切壁纸与环境动效
                    (None, None)
                } else if let Some((_, ref custom_tex, custom_sz)) = self.custom_scene_home_tex {
                    // Wave 9 P1-21：优先渲染当前主题受控目录中声明的 `sceneSlots.home.asset` 真实插画纹理
                    (Some((custom_tex.id(), custom_sz)), None)
                } else if matches!(
                    cur_theme,
                    ThemeId::HorizonVoid | ThemeId::HorizonPorcelain
                ) {
                    // HORIZON 系列严禁叠加任何古风/回退照片底图，仅渲染纯正宇宙径向渐变 + V8 真黑洞引力奇点
                    (None, None)
                } else if cur_theme == ThemeId::P3rReload {
                    let p3r_entry = overrides
                        .p3r_wallpaper_slug
                        .as_deref()
                        .and_then(|slug| self.p3r_wallpapers.find_by_slug(slug))
                        .or_else(|| {
                            overrides
                                .p3r_cast_id
                                .as_deref()
                                .and_then(|cid| self.find_p3r_wallpaper_for_cast(cid))
                        })
                        .or_else(|| self.p3r_wallpapers.default_allout_or_first())
                        .cloned();
                    let p3r_vis = p3r_entry.as_ref().and_then(|e| {
                        self.v22_tex_cache.load_p3r_wallpaper_full_with_meta(ctx, e)
                    });
                    let src = p3r_vis
                        .map(|v| (v.tex_id, v.size))
                        .or_else(|| {
                            self.v22_tex_cache
                                .load_theme_backdrop_for_cast(
                                    ctx,
                                    &self.v22_assets,
                                    cur_theme,
                                    overrides.p3r_cast_id.as_deref(),
                                )
                        })
                        .or_else(|| {
                            self.live2d_bank
                                .backdrop_for_theme(cur_theme)
                                .map(|h| (h.id(), h.size()))
                        });
                    (src, p3r_vis)
                } else if cur_theme == ThemeId::IonTide {
                    // Never draw the cover portrait on a surface that already
                    // owns an actor, including the temporary camera transition.
                    let actor_visible = self.tab==WorkspaceTab::Stage || self.companion_mode
                        || self.hero_morph.active || self.floating_companion_open
                        || (self.tab==WorkspaceTab::Chat && self.chat.inspector_is_visible()
                            && self.chat.inspector.active_tab==workspace::right_inspector::InspectorTab::SoulRig);
                    let src=if actor_visible {
                        self.live2d_bank.ion_scenery(ctx,true).map(|h|(h.id(),h.size()))
                    } else {
                        self.v22_tex_cache.load_theme_backdrop(ctx, &self.v22_assets, cur_theme)
                    };
                    (src,None)
                } else if cur_theme == ThemeId::EndfieldIndustrial {
                    // 第 13 旗舰主题优先走终末纪元 · P3R 专属壁纸（assets/v22/endfield-p3r.jpg -> wallpapers/p3r-4k/style2/endfield_p3r.jpg），
                    // 避免被 live2d_bank 通用 nebula_bg 抢先拦截；缺失时优雅回退程序化工业坐标网底板，零 panic
                    let src = self
                        .v22_tex_cache
                        .load_theme_backdrop(ctx, &self.v22_assets, cur_theme)
                        .or_else(|| {
                            self.live2d_bank
                                .backdrop_for_theme(cur_theme)
                                .map(|h| (h.id(), h.size()))
                        });
                    (src, None)
                } else {
                    let src = self
                        .live2d_bank
                        .backdrop_for_theme(cur_theme)
                        .map(|h| (h.id(), h.size()))
                        .or_else(|| {
                            self.v22_tex_cache
                                .load_theme_backdrop(ctx, &self.v22_assets, cur_theme)
                        });
                    (src, None)
                };
                let p3r_bg_is_portrait = p3r_bg_visual.is_some_and(|v| v.is_portrait);
                let xfade_prev_bg_src = if self.theme_xfade.active
                    && self.theme_xfade.from_theme != cur_theme
                {
                    let pt = self.theme_xfade.from_theme;
                    if pt == ThemeId::IonTide {
                        self.live2d_bank.ion_scenery(ctx,true).map(|h|(h.id(),h.size()))
                    } else {
                        self.live2d_bank.backdrop_for_theme(pt)
                            .map(|h| (h.id(), h.size()))
                            .or_else(|| self.v22_tex_cache.load_theme_backdrop(ctx, &self.v22_assets, pt))
                    }
                } else {
                    None
                };
                let xfade_t = if self.theme_xfade.active {
                    self.spring_pool.get_or("theme_xfade", 1.0).clamp(0.0, 1.0)
                } else {
                    1.0
                };

                let is_reading_surface = !(self.tab == WorkspaceTab::Stage
                    && self.stage_sub_tab == StageSubTab::Live2D);
                let is_ion_reading_ctx = self.is_ion_reading_context();
                let is_dense_ledger_or_form = matches!(
                    self.tab,
                    WorkspaceTab::Settings
                        | WorkspaceTab::Echo
                        | WorkspaceTab::Events
                        | WorkspaceTab::PluginsHub
                ) || self.tools_governance_active;
                // 单源透明度：禁止与 `effective_backdrop_opacity(true)` 二次相乘导致过暗！
                let bg_opacity = (overrides.effective_backdrop_opacity(false)
                    * ion_backdrop_scale)
                    .clamp(0.0, 1.0);
                let use_bg_image =
                    !ion_focus_solid && overrides.backdrop_mode == BackdropMode::Image && bg_opacity > 0.01;
                // Only the right-hand live stage owns the moonlit photograph.
                // Quiet reflected light keeps the conversation and its orbit legible.
                let ion_reading = cur_theme == ThemeId::IonTide && self.tab == WorkspaceTab::Chat
                    && self.chat.inspector_is_visible()
                    && self.chat.inspector.active_tab == workspace::right_inspector::InspectorTab::SoulRig
                    && !self.chat.zen_mode && !wallpaper_zen && !self.hero_morph.active;
                let effective_bg_src = if use_bg_image && !ion_reading { theme_bg_src } else { None };

                // L1 脏区缓存 Dual-Kawase 舞台背景预模糊（低功耗模式与 ION Focus 实底态物理跳过）：
                // 1) 默认模糊偏移提升至 2.5（IonTide 2.7），等效 ~22px 高级奶油磨砂散景；
                // 2) IonTide 展开右翼舞台时仍保留壁纸作为 L1 模糊源；动态/无壁纸主题（Horizon / Endfield 等）
                //    注入程序化多色柔光渐变纹理，彻底杜绝 L1 退化成死单色块！
                if !self.low_power_lite_mode
                    && !ion_focus_solid
                    && overrides.glass_blur_px != Some(0)
                    && !self.theme_xfade.active
                {
                    let l1_blur_src = if use_bg_image && theme_bg_src.is_some() {
                        theme_bg_src
                    } else {
                        Some(ensure_procedural_l1_ambient_tex(
                            ctx,
                            &tp,
                        ))
                    };
                    let veil = palette::with_alpha(tp.bg_void, if tp.is_light { 36 } else { 48 });
                    let blur_radius = overrides
                        .glass_blur_px
                        .map(|px| (px as f32 / 10.0).clamp(0.45, 3.4))
                        .unwrap_or(if tp.id == ThemeId::IonTide { 2.7 } else { 2.5 });
                    soul_gfx::ensure_l1_stage_backdrop_blur(
                        ui.painter(),
                        screen_rect,
                        cur_theme,
                        l1_blur_src.map(|(id, _)| id),
                        l1_blur_src.map(|(_, sz)| sz),
                        veil,
                        blur_radius,
                    );
                }

                // 纯壁纸禅意视图：挂载至桌面壁纸层时全屏纯净渲染当前主题动态视界 / P3R 高清壁纸 / 主题 2K 舞台光影，零面板遮挡
                if wallpaper_zen {
                    let wp_painter = ui.painter().with_clip_rect(panel_full_rect);
                    match cur_theme {
                        ThemeId::HorizonVoid | ThemeId::HorizonPorcelain => {
                            soul_gfx::aesthetics::paint_horizon_radial_backdrop_gradient(
                                &wp_painter,
                                panel_full_rect,
                                tp.is_light,
                            );
                            let mood_shift = if cur_theme == ThemeId::HorizonVoid {
                                match self.panels.current_mood_label() {
                                    "focused" => 0.08,
                                    "curious" => 0.22,
                                    "delighted" => -0.14,
                                    "alert" => 0.42,
                                    "fatigued" => -0.28,
                                    _ => 0.0,
                                }
                            } else {
                                0.0
                            };
                            soul_gfx::aesthetics::paint_horizon_event_horizon_backdrop(
                                &wp_painter,
                                panel_full_rect,
                                &tp,
                                mood_shift,
                                self.elapsed,
                                motion_mode,
                            );
                        }
                        ThemeId::EndfieldIndustrial => {
                            soul_gfx::paint_endfield_industrial_backdrop(
                                &wp_painter,
                                panel_full_rect,
                                &tp,
                                false,
                                false,
                            );
                            if let Some((bg_id, bg_sz)) = theme_bg_src {
                                if bg_sz[1] > bg_sz[0] {
                                    ui_assets::paint_negative_space_wallpaper(
                                        &wp_painter,
                                        screen_rect,
                                        bg_id,
                                        bg_sz,
                                        tp.bg_void,
                                        ui_assets::NegativeSpaceScene::ZenWallpaper,
                                        1.0,
                                    );
                                } else {
                                    // 人物脸部黄金避让构图（focus_y = 0.16 绝不裁头）
                                    let uv = ui_assets::compute_cover_uv(
                                        screen_rect,
                                        bg_sz,
                                        0.56,
                                        0.16,
                                    );
                                    wp_painter.image(bg_id, screen_rect, uv, Color32::WHITE);
                                }
                            }
                        }
                        _ => {
                            wp_painter.rect_filled(panel_full_rect, CornerRadius::ZERO, tp.bg_void);
                            if let Some((bg_id, bg_sz)) = theme_bg_src {
                                if p3r_bg_is_portrait || bg_sz[1] > bg_sz[0] {
                                    let edge_col = p3r_bg_visual
                                        .and_then(|v| v.edge_bg_color)
                                        .unwrap_or(tp.bg_void);
                                    if let Some(home_slot) = self
                                        .theme_runtime_v11
                                        .active()
                                        .scenes
                                        .get(&theme_runtime_v11::SceneSlotKind::Home)
                                    {
                                        // Wave 9 P1-21：优先走 v1.1 竖图负空间构图计算，严格保护角色头部不被宽屏裁切
                                        let framing = theme::compute_portrait_scene_framing(
                                            screen_rect,
                                            [bg_sz[0].max(1) as u32, bg_sz[1].max(1) as u32],
                                            Some(home_slot),
                                            edge_col,
                                        );
                                        wp_painter.rect_filled(
                                            screen_rect,
                                            CornerRadius::ZERO,
                                            framing.fill_color,
                                        );
                                        wp_painter.image(
                                            bg_id,
                                            framing.draw_rect,
                                            framing.uv_rect,
                                            Color32::WHITE,
                                        );
                                    } else {
                                        ui_assets::paint_negative_space_wallpaper(
                                            &wp_painter,
                                            screen_rect,
                                            bg_id,
                                            bg_sz,
                                            edge_col,
                                            ui_assets::NegativeSpaceScene::ZenWallpaper,
                                            1.0,
                                        );
                                    }
                                } else {
                                    let uv = if cur_theme==ThemeId::IonTide {
                                        ui_assets::compute_cover_uv(screen_rect, bg_sz, 0.72, 0.03)
                                    } else {
                                        ui_assets::compute_backdrop_cover_uv(screen_rect, bg_sz, false)
                                    };
                                    wp_painter.image(bg_id, screen_rect, uv, Color32::WHITE);
                                }
                            } else {
                                crate::ui_kit::paint_ambient_panel_backdrop(
                                    &wp_painter,
                                    panel_full_rect,
                                    tp.accent_primary,
                                    self.elapsed,
                                );
                            }
                        }
                    }
                    return;
                }

                // 非纯灵境舞台页全站铺设主题差异化柔化 2K 背景层（ION Focus 100% 纯色实底 / 低功耗纯白单矩形）
                if !(self.tab == WorkspaceTab::Stage && self.stage_sub_tab == StageSubTab::Live2D) {
                    let bg_painter = ui.painter().with_clip_rect(panel_full_rect);
                    if ion_focus_solid {
                        bg_painter.rect_filled(
                            panel_full_rect,
                            CornerRadius::ZERO,
                            ion::focus_solid_canvas_color(!tp.is_light),
                        );
                    } else if self.low_power_lite_mode {
                        bg_painter.rect_filled(panel_full_rect, CornerRadius::ZERO, tp.surface_0);
                    } else {
                    let micro_tex_id = self
                        .v22_tex_cache
                        .load_theme_micro_texture(ctx, &self.v22_assets, cur_theme);
                    let repeat_x = (panel_full_rect.width() / 512.0).max(1.0);
                    let repeat_y = (panel_full_rect.height() / 512.0).max(1.0);
                    let tile_uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(repeat_x, repeat_y));
                    let is_horizon =
                        matches!(cur_theme, ThemeId::HorizonVoid | ThemeId::HorizonPorcelain);

                    if overrides.backdrop_mode == BackdropMode::None {
                        if is_horizon {
                            soul_gfx::aesthetics::paint_horizon_radial_backdrop_gradient(
                                &bg_painter,
                                panel_full_rect,
                                tp.is_light,
                            );
                        } else {
                            bg_painter.rect_filled(panel_full_rect, CornerRadius::ZERO, tp.bg_void);
                        }
                    } else if overrides.backdrop_mode == BackdropMode::Minimal {
                        if is_horizon {
                            soul_gfx::aesthetics::paint_horizon_radial_backdrop_gradient(
                                &bg_painter,
                                panel_full_rect,
                                tp.is_light,
                            );
                        } else {
                            bg_painter.rect_filled(panel_full_rect, CornerRadius::ZERO, tp.bg_void);
                        }
                        bg_painter.image(
                            micro_tex_id,
                            panel_full_rect,
                            tile_uv,
                            Color32::from_rgba_unmultiplied(255, 255, 255, 4),
                        );
                    } else if overrides.backdrop_mode == BackdropMode::Ambient && !is_horizon {
                        bg_painter.rect_filled(panel_full_rect, CornerRadius::ZERO, tp.bg_void);
                        crate::ui_kit::paint_ambient_panel_backdrop(
                            &bg_painter,
                            panel_full_rect,
                            tp.accent_primary,
                            self.elapsed,
                        );
                        bg_painter.image(
                            micro_tex_id,
                            panel_full_rect,
                            tile_uv,
                            Color32::from_rgba_unmultiplied(255, 255, 255, 4),
                        );
                    } else {
                        match cur_theme {
                            ThemeId::HorizonVoid => {
                                // 事件视界 · HORIZON V8（同时覆盖 Image 与 Ambient 模式，严禁 Ambient 短路吞黑洞）
                                soul_gfx::aesthetics::paint_horizon_radial_backdrop_gradient(
                                    &bg_painter,
                                    panel_full_rect,
                                    false,
                                );
                                let mood_shift = match self.panels.current_mood_label() {
                                    "focused" => 0.08,
                                    "curious" => 0.22,
                                    "delighted" => -0.14,
                                    "alert" => 0.42,
                                    "fatigued" => -0.28,
                                    _ => 0.0,
                                };
                                let horizon_intensity = (if is_reading_surface
                                    && overrides.reading_dim_backdrop
                                {
                                    0.48_f32
                                } else {
                                    1.0_f32
                                }) * ion_backdrop_scale;
                                soul_gfx::aesthetics::paint_horizon_event_horizon_backdrop_scaled(
                                    &bg_painter,
                                    panel_full_rect,
                                    &tp,
                                    mood_shift,
                                    self.elapsed,
                                    motion_mode,
                                    horizon_intensity,
                                );
                            }
                            ThemeId::HorizonPorcelain => {
                                // 视界瓷白 · HORIZON Porcelain（同时覆盖 Image 与 Ambient 模式）
                                soul_gfx::aesthetics::paint_horizon_radial_backdrop_gradient(
                                    &bg_painter,
                                    panel_full_rect,
                                    true,
                                );
                                let horizon_intensity = (if is_reading_surface
                                    && overrides.reading_dim_backdrop
                                {
                                    0.56_f32
                                } else {
                                    1.0_f32
                                }) * ion_backdrop_scale;
                                soul_gfx::aesthetics::paint_horizon_event_horizon_backdrop_scaled(
                                    &bg_painter,
                                    panel_full_rect,
                                    &tp,
                                    0.0,
                                    self.elapsed,
                                    motion_mode,
                                    horizon_intensity,
                                );
                            }
                            ThemeId::SpatialAstralStudy
                            | ThemeId::IonTide
                            | ThemeId::AbyssalBiolume
                            | ThemeId::AstrolabeLattice
                            | ThemeId::GoldenDuskStudy
                            | ThemeId::GeminiStarcat
                            | ThemeId::P3rReload
                            | ThemeId::TideLetterR2 => {
                                bg_painter.rect_filled(panel_full_rect, CornerRadius::ZERO, tp.bg_void);
                                if let Some((prev_id, prev_sz)) = xfade_prev_bg_src {
                                    if use_bg_image && xfade_t < 0.995 {
                                        let uv = ui_assets::compute_backdrop_cover_uv(
                                            screen_rect,
                                            prev_sz,
                                            false,
                                        );
                                        let prev_a = (255.0 * bg_opacity * (1.0 - xfade_t))
                                            .round()
                                            .clamp(0.0, 255.0) as u8;
                                        if prev_a > 1 {
                                            bg_painter.image(
                                                prev_id,
                                                screen_rect,
                                                uv,
                                                Color32::from_rgba_unmultiplied(255, 255, 255, prev_a),
                                            );
                                        }
                                    }
                                }
                                if let Some((bg_id, bg_sz)) = effective_bg_src {
                                    if p3r_bg_is_portrait || bg_sz[1] > bg_sz[0] {
                                        let edge_col = p3r_bg_visual
                                            .and_then(|v| v.edge_bg_color)
                                            .unwrap_or(tp.bg_void);
                                        let alpha_u8 = (255.0 * (bg_opacity * xfade_t))
                                            .round()
                                            .clamp(0.0, 255.0) as u8;
                                        if let Some(home_slot) = self
                                            .theme_runtime_v11
                                            .active()
                                            .scenes
                                            .get(&theme_runtime_v11::SceneSlotKind::Home)
                                        {
                                            let framing = theme::compute_portrait_scene_framing(
                                                screen_rect,
                                                [bg_sz[0].max(1) as u32, bg_sz[1].max(1) as u32],
                                                Some(home_slot),
                                                edge_col,
                                            );
                                            bg_painter.rect_filled(
                                                screen_rect,
                                                CornerRadius::ZERO,
                                                framing.fill_color,
                                            );
                                            bg_painter.image(
                                                bg_id,
                                                framing.draw_rect,
                                                framing.uv_rect,
                                                Color32::from_rgba_unmultiplied(
                                                    255, 255, 255, alpha_u8,
                                                ),
                                            );
                                        } else {
                                            ui_assets::paint_negative_space_wallpaper(
                                                &bg_painter,
                                                screen_rect,
                                                bg_id,
                                                bg_sz,
                                                edge_col,
                                                ui_assets::NegativeSpaceScene::Workspace,
                                                bg_opacity * xfade_t,
                                            );
                                        }
                                    } else {
                                        let uv = if cur_theme==ThemeId::IonTide {
                                            ui_assets::compute_cover_uv(screen_rect, bg_sz, 0.81, 0.35)
                                        } else {
                                            ui_assets::compute_backdrop_cover_uv(screen_rect, bg_sz, false)
                                        };
                                        let img_a = (255.0 * bg_opacity * xfade_t)
                                            .round()
                                            .clamp(0.0, 255.0)
                                            as u8;
                                        bg_painter.image(
                                            bg_id,
                                            screen_rect,
                                            uv,
                                            Color32::from_rgba_unmultiplied(255, 255, 255, img_a),
                                        );
                                    }
                                }
                                if cur_theme == ThemeId::IonTide {
                                    if !ion_reading {
                                        ion::paint_three_state_vignette(
                                            &bg_painter,
                                            panel_full_rect,
                                            effective_ion_mode,
                                            is_ion_reading_ctx,
                                            &tp,
                                        );
                                    }
                                } else {
                                let dense_together_boost = if effective_ion_mode
                                    == ion::IonWindowMode::Together
                                    && is_dense_ledger_or_form
                                {
                                    58.0_f32
                                } else {
                                    0.0_f32
                                };
                                let base_veil = match cur_theme {
                                    ThemeId::SpatialAstralStudy => (128.0_f32 + dense_together_boost * 0.5).min(198.0),
                                    ThemeId::IonTide => 24.0_f32,
                                    ThemeId::GeminiStarcat => (126.0_f32 + dense_together_boost * 0.5).min(198.0),
                                    ThemeId::GoldenDuskStudy => (136.0_f32 + dense_together_boost * 0.5).min(204.0),
                                    ThemeId::AbyssalBiolume => (142.0_f32 + dense_together_boost * 0.5).min(206.0),
                                    ThemeId::P3rReload => {
                                        let raw = if p3r_bg_is_portrait {
                                            let edge_col = p3r_bg_visual
                                                .and_then(|v| v.edge_bg_color)
                                                .unwrap_or(tp.bg_void);
                                            let lum = ui_assets::relative_luminance_srgb(edge_col);
                                            (62.0 + lum * 92.0).clamp(62.0, 154.0)
                                        } else if effective_ion_mode == ion::IonWindowMode::Together {
                                            84.0_f32
                                        } else {
                                            68.0_f32
                                        };
                                        (raw + dense_together_boost).min(182.0)
                                    }
                                    _ => (148.0_f32 + dense_together_boost * 0.5).min(206.0),
                                };
                                // 提案 A 共享背景暗纱平滑插值：Stage(22) <---> Chat(base_veil)
                                let veil_alpha = if self.hero_morph.active
                                    && self.tab == WorkspaceTab::Chat
                                    && motion_mode == theme::MotionMode::Full
                                {
                                    let p = self.hero_morph.blend_t.clamp(0.0, 1.0);
                                    (22.0 + (base_veil - 22.0) * p).round() as u8
                                } else {
                                    base_veil as u8
                                };
                                bg_painter.rect_filled(
                                    panel_full_rect,
                                    CornerRadius::ZERO,
                                    palette::with_alpha(tp.bg_void, veil_alpha),
                                );
                                }
                                if ion_reading && use_bg_image {
                                    crate::ion::tide_light(&bg_painter, panel_full_rect, &tp, bg_opacity * xfade_t);
                                }
                                if cur_theme != ThemeId::IonTide {
                                    bg_painter.image(
                                        micro_tex_id,
                                        panel_full_rect,
                                        tile_uv,
                                        Color32::from_rgba_unmultiplied(255, 255, 255, 5),
                                    );
                                }
                            }
                            ThemeId::ObsidianPrism => {
                                // 01 玄曜：全面跟随 tp.surface_0（兼容 5 轴 palette_theme_id 混搭）+ 低透 2K 底图 + 45° 战术暗纹
                                bg_painter.rect_filled(panel_full_rect, CornerRadius::ZERO, tp.surface_0);
                                if let Some((bg_id, bg_sz)) = effective_bg_src {
                                    let uv = ui_assets::compute_cover_uv(screen_rect, bg_sz, 0.5, 0.5);
                                    let img_a = (44.0 * bg_opacity * xfade_t)
                                        .round()
                                        .clamp(0.0, 255.0) as u8;
                                    bg_painter.image(
                                        bg_id,
                                        screen_rect,
                                        uv,
                                        Color32::from_rgba_unmultiplied(255, 255, 255, img_a),
                                    );
                                }
                                let step = 42.0_f32;
                                let h = panel_full_rect.height();
                                let w = panel_full_rect.width();
                                let diag_col = palette::with_alpha(tp.accent_primary, 7);
                                let mut x = panel_full_rect.left() - h;
                                while x < panel_full_rect.right() + step {
                                    bg_painter.line_segment(
                                        [
                                            pos2(x, panel_full_rect.bottom()),
                                            pos2(x + h, panel_full_rect.top()),
                                        ],
                                        Stroke::new(0.8_f32, diag_col),
                                    );
                                    x += step;
                                }
                                let _ = w;
                                bg_painter.image(
                                    micro_tex_id,
                                    panel_full_rect,
                                    tile_uv,
                                    Color32::from_rgba_unmultiplied(255, 255, 255, 4),
                                );
                            }
                            ThemeId::EndfieldIndustrial => {
                                // 16 终末纪元 · Endfield：程序化高精工业坐标网底板 + 终末纪元 · P3R 专属海报壁纸（人物脸部黄金避让不裁头 + 高可读性战术暗角框架，严格 0Hz）
                                soul_gfx::paint_endfield_industrial_backdrop(
                                    &bg_painter,
                                    panel_full_rect,
                                    &tp,
                                    is_reading_surface,
                                    overrides.reading_dim_backdrop,
                                );
                                if let Some((bg_id, bg_sz)) = effective_bg_src {
                                    let wp_vis = if is_reading_surface && overrides.reading_dim_backdrop
                                    {
                                        0.58_f32
                                    } else if is_reading_surface {
                                        0.72_f32
                                    } else {
                                        0.88_f32
                                    };
                                    if bg_sz[1] > bg_sz[0] {
                                        ui_assets::paint_negative_space_wallpaper(
                                            &bg_painter,
                                            screen_rect,
                                            bg_id,
                                            bg_sz,
                                            tp.bg_void,
                                            ui_assets::NegativeSpaceScene::Workspace,
                                            (wp_vis * bg_opacity * xfade_t).clamp(0.0, 1.0),
                                        );
                                    } else {
                                        // 人物脸部黄金避让构图（偏右 0.56 避让左侧栏，偏上 0.16 绝不裁头）
                                        let uv = ui_assets::compute_cover_uv(
                                            screen_rect,
                                            bg_sz,
                                            0.56,
                                            0.16,
                                        );
                                        let img_a = (255.0 * wp_vis * bg_opacity * xfade_t)
                                            .round()
                                            .clamp(0.0, 255.0)
                                            as u8;
                                        bg_painter.image(
                                            bg_id,
                                            screen_rect,
                                            uv,
                                            Color32::from_rgba_unmultiplied(255, 255, 255, img_a),
                                        );
                                    }
                                    soul_gfx::paint_endfield_wallpaper_tactical_frame(
                                        &bg_painter,
                                        panel_full_rect,
                                        &tp,
                                        is_reading_surface,
                                        overrides.reading_dim_backdrop,
                                    );
                                }
                                bg_painter.image(
                                    micro_tex_id,
                                    panel_full_rect,
                                    tile_uv,
                                    Color32::from_rgba_unmultiplied(255, 255, 255, 4),
                                );
                            }
                            ThemeId::WeaveLinenDay | ThemeId::WeaveIndigoNight => {
                                // 18 暖亚麻昼织 / 19 深海靛夜织：纯净织纸实底 + 极轻纸纹肌理，严保 AAA 阅读对比度
                                bg_painter.rect_filled(
                                    panel_full_rect,
                                    CornerRadius::ZERO,
                                    tp.surface_0,
                                );
                                bg_painter.image(
                                    micro_tex_id,
                                    panel_full_rect,
                                    tile_uv,
                                    Color32::from_rgba_unmultiplied(
                                        255,
                                        255,
                                        255,
                                        if tp.is_light { 4 } else { 3 },
                                    ),
                                );
                            }
                            ThemeId::NeoCeladonEditorial | ThemeId::SunlitConservatory => {
                                // 03 暖宣纸 / 08 奶油纸：全面跟随 tp.surface_0（兼容 5 轴混搭）
                                bg_painter.rect_filled(panel_full_rect, CornerRadius::ZERO, tp.surface_0);
                                if let Some((bg_id, bg_sz)) = effective_bg_src {
                                    let uv = ui_assets::compute_cover_uv(screen_rect, bg_sz, 0.5, 0.5);
                                    let img_a = (46.0 * bg_opacity * xfade_t)
                                        .round()
                                        .clamp(0.0, 255.0) as u8;
                                    bg_painter.image(
                                        bg_id,
                                        screen_rect,
                                        uv,
                                        Color32::from_rgba_unmultiplied(255, 255, 255, img_a),
                                    );
                                }
                                bg_painter.image(
                                    micro_tex_id,
                                    panel_full_rect,
                                    tile_uv,
                                    Color32::from_rgba_unmultiplied(255, 255, 255, 18),
                                );
                            }
                        }
                    }
                    }
                }

                // 方向性 SNAPPY_TAB 轻盈入场（Full: 180ms 淡入 + 6px 临界阻尼微滑；Reduced: 90ms 纯淡入 0px 位移；Focus/Off: 0ms 瞬切）
                let tab_t = if ion_focus_solid {
                    1.0
                } else {
                    self.spring_pool.get_or("tab_enter_t", 1.0).clamp(0.0, 1.0)
                };
                let apply_tab_fade = tab_t < 0.995
                    && !self.hero_morph.active
                    && !ion_focus_solid
                    && !self.low_power_lite_mode
                    && motion_mode != theme::MotionMode::Off;
                let apply_dir_slide = apply_tab_fade && motion_mode == theme::MotionMode::Full;
                let slide_dx = if apply_dir_slide {
                    self.tab_transition_dir * 6.0 * (1.0 - tab_t)
                } else {
                    0.0
                };
                let slide_dy = if apply_dir_slide { 6.0 * (1.0 - tab_t) } else { 0.0 };
                let content_opacity = if apply_tab_fade {
                    tab_t.clamp(0.12, 1.0)
                } else if self.hero_morph.active && motion_mode == theme::MotionMode::Reduced {
                    self.hero_morph.blend_t.clamp(0.08, 1.0)
                } else {
                    1.0
                };
                let use_theater_centered = self.theater_centered
                    && !self.low_power_lite_mode
                    && !wallpaper_zen
                    && !(self.tab == WorkspaceTab::Stage
                        && self.stage_sub_tab == StageSubTab::Live2D);
                let base_content_rect = ui.max_rect();
                let reserve_p3r_dock = !self.low_power_lite_mode
                    && !ion_focus_solid
                    && !wallpaper_zen
                    && !zen_active
                    && cur_theme == ThemeId::P3rReload
                    && !(self.tab == WorkspaceTab::Stage
                        && self.stage_sub_tab == StageSubTab::Live2D)
                    && base_content_rect.width() > 640.0;
                let theater_rect = compute_p3r_safe_theater_rect(
                    base_content_rect,
                    use_theater_centered,
                    reserve_p3r_dock,
                );
                let content_rect = theater_rect.translate(vec2(slide_dx, slide_dy));
                if use_theater_centered
                    && !ion_focus_solid
                    && theater_rect.width() + 8.0 < base_content_rect.width()
                {
                    // 全站统一对称悬空液璃剧场轻轮廓（圆角严格跟随 tp.use_chamfer，不与内部切角冲突）
                    let frame_rect = content_rect.expand(4.0);
                    ui.painter().rect_stroke(
                        frame_rect,
                        CornerRadius::same(if tp.use_chamfer { 4 } else { 14 }),
                        Stroke::new(1.0_f32, palette::with_alpha(tp.border_glass, 56)),
                        StrokeKind::Outside,
                    );
                }
                let mut content_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(content_rect)
                        .layout(*ui.layout()),
                );
                if content_opacity < 0.999 {
                    content_ui.multiply_opacity(content_opacity);
                }
                let ui = &mut content_ui;

                if self.tools_governance_active {
                    self.render_tools_workspace(ctx, ui);
                } else {
                match self.tab {
                    WorkspaceTab::Stage if self.stage_sub_tab == StageSubTab::Vital => {
                        if let Some(sub) = render_frameless_subtab_bar(
                            ui,
                            &StageSubTab::ALL,
                            self.stage_sub_tab,
                            StageSubTab::icon,
                            StageSubTab::label_zh,
                            StageSubTab::accent,
                            self.elapsed,
                        ) {
                            self.stage_sub_tab = sub;
                            self.fetch_stage_subtab(sub);
                        }
                        ui.add_space(10.0);
                        render_vital_panel_with_state(
                            ui,
                            &self.api,
                            &mut self.panels,
                            self.online,
                            self.last_latency_ms,
                            &self.latency_history,
                            self.health.as_ref(),
                            self.status.as_ref(),
                            self.harnesses.as_ref(),
                            self.elapsed,
                        );
                    }
                    WorkspaceTab::Stage => {
                        if self.low_power_lite_mode {
                            // 纯白极简低功耗模式：物理禁止加载 .microrig 活体与 2K 壁纸，呈现清爽极简状态总览卡片
                            Frame::NONE
                                .fill(tp.surface_0)
                                .inner_margin(Margin::same(28))
                                .show(ui, |ui| {
                                    ui.vertical_centered(|ui| {
                                        ui.add_space(36.0);
                                        Frame::NONE
                                            .fill(tp.surface_1)
                                            .stroke(Stroke::new(1.0_f32, tp.border_glass))
                                            .corner_radius(CornerRadius::same(12))
                                            .inner_margin(Margin::symmetric(28, 24))
                                            .show(ui, |ui| {
                                                ui.set_max_width(560.0);
                                                ui.label(
                                                    RichText::new("纯白极简低功耗模式已开启")
                                                        .font(FontId::new(
                                                            theme::scaled_px(theme::type_scale::TITLE),
                                                            theme::bold_family_for(ctx),
                                                        ))
                                                        .color(tp.text_primary),
                                                );
                                                ui.add_space(8.0);
                                                ui.label(
                                                    RichText::new(
                                                        "已物理禁用 .microrig 活体模型、2K/4K 大背景壁纸、GLSL 模糊着色器与粒子动效，并释放全部舞台显存，确保核显/轻薄本长时间流畅省电运行。",
                                                    )
                                                    .size(theme::scaled_px(theme::type_scale::BODY))
                                                    .color(tp.text_secondary),
                                                );
                                                ui.add_space(10.0);
                                                ui.label(
                                                    RichText::new(format!(
                                                        "本机硬件：{}  |  Core 状态：{}  |  会话数：{}",
                                                        self.local_hardware.summary_zh(),
                                                        if self.online { "在线" } else { "离线" },
                                                        self.chat.sessions.len()
                                                    ))
                                                    .size(theme::scaled_px(theme::type_scale::CAPTION))
                                                    .color(tp.text_muted),
                                                );
                                                ui.add_space(16.0);
                                                ui.horizontal_wrapped(|ui| {
                                                    ui.spacing_mut().item_spacing = vec2(10.0, 8.0);
                                                    if action_pill_button(
                                                        ui,
                                                        Some(IconKind::Sparkles),
                                                        "一键切回华丽活体舞台",
                                                        tp.accent_primary,
                                                        true,
                                                        self.elapsed,
                                                    )
                                                    .clicked()
                                                    {
                                                        pending_exit_lite_mode = true;
                                                    }
                                                    if action_pill_button(
                                                        ui,
                                                        Some(IconKind::Butterfly),
                                                        "前往对话工作台",
                                                        tp.accent_secondary,
                                                        false,
                                                        self.elapsed,
                                                    )
                                                    .clicked()
                                                    {
                                                        self.switch_to_tab(WorkspaceTab::Chat);
                                                    }
                                                });
                                            });
                                    });
                                });
                        } else {
                        let stage_rect = ui.available_rect_before_wrap();
                        stage_bounds = Some(stage_rect);
                        self.ensure_stage_assets_loaded(ctx);

                        // v2.5 彻底退役星系双舞台，灵境唯一主舞台直接承接全部高价值遥测
                        stage_evaluated_this_frame = true;
                        let memory_entries = self.extract_ledger_total().unwrap_or(0);
                        let watermark_pct = self
                            .status
                            .as_ref()
                            .and_then(|s| s.watermarks.as_ref())
                            .and_then(|w| w.lead.as_ref())
                            .and_then(|l| l.pct)
                            .map(|p| p as f32);
                        let cache_hit_pct = self.chat.sampled_cache_snapshot().map(|c| {
                            (c.cache_hit_ratio.unwrap_or(c.prefix_match_ratio) * 100.0) as f32
                        });
                        let active_swarms = self
                            .panels
                            .team_instances
                            .iter()
                            .filter(|it| it.status.eq_ignore_ascii_case("running"))
                            .count();
                        let (federation_online, federation_peers) = self
                            .health
                            .as_ref()
                            .and_then(|h| h.federation.as_ref())
                            .map(|f| (f.online, f.peers))
                            .unwrap_or_else(|| {
                                let online = self
                                    .panels
                                    .fed_peers
                                    .iter()
                                    .filter(|p| p.status.eq_ignore_ascii_case("online"))
                                    .count() as u64;
                                (online, self.panels.fed_peers.len() as u64)
                            });
                        let kernel_ready = self
                            .health
                            .as_ref()
                            .and_then(|h| h.kernel.as_ref())
                            .is_some_and(|k| k.ready);
                        let kernel_rows = self
                            .health
                            .as_ref()
                            .and_then(|h| h.kernel.as_ref())
                            .and_then(|k| k.rows)
                            .unwrap_or(0);
                        let is_raw_ptr_str = |s: &str| {
                            let t = s.trim();
                            t.is_empty()
                                || t.starts_with("v4log:")
                                || t.starts_with("log:")
                                || t.starts_with("sess:")
                                || t.starts_with("Created At:")
                                || t.starts_with("Completed At:")
                                || t.starts_with("[结果]")
                                || t.contains("#seq=")
                        };
                        let hmm_top_owned: Option<String> = self
                            .extract_hmm_top_title()
                            .filter(|t| !is_raw_ptr_str(t))
                            .map(|s| s.to_string());
                        let latest_note_owned: Option<String> = self
                            .panels
                            .ledger_items
                            .iter()
                            .map(|it| it.text.trim())
                            .find(|t| !is_raw_ptr_str(t))
                            .map(|t| t.to_string())
                            .or_else(|| hmm_top_owned.clone());
                        let active_session_title = self
                            .chat
                            .selected_session_id
                            .as_deref()
                            .and_then(|sid| {
                                self.chat
                                    .sessions
                                    .iter()
                                    .find(|s| s.id == sid)
                                    .and_then(|s| s.title.as_deref())
                            });
                        let telem = StageTelemetryContext {
                            core_online: self.online,
                            latency_ms: self.last_latency_ms,
                            session_count: self.chat.sessions.len(),
                            memory_entries,
                            active_swarms,
                            watermark_pct,
                            cache_hit_pct,
                            health: self.health.as_ref(),
                            status: self.status.as_ref(),
                            harnesses: self.harnesses.as_ref(),
                            federation_online,
                            federation_peers,
                            kernel_ready,
                            kernel_rows,
                            hmm_top_title: hmm_top_owned.as_deref(),
                            latest_note_preview: latest_note_owned.as_deref(),
                            active_session_title,
                        };
                        let (act_opt, deck_act) = render_live2d_stage_v24(
                            ui,
                            &mut self.live2d_state,
                            &mut self.live2d_bank,
                            self.elapsed,
                            dt,
                            self.focused_dim,
                            Some(&mut self.soulrig),
                            Some(&mut self.stage_ctrl),
                            frame_id,
                            &telem,
                            if cur_theme == ThemeId::P3rReload {
                                p3r_bg_visual.or_else(|| {
                                    theme_bg_src.map(|(tex_id, size)| {
                                        ui_assets::P3rWallpaperVisual {
                                            tex_id,
                                            size,
                                            edge_bg_color: None,
                                            is_portrait: size[1] > size[0],
                                        }
                                    })
                                })
                            } else {
                                None
                            },
                        );
                        if let Some(act) = act_opt {
                            if self.live2d_state.action != act {
                                self.live2d_state.set_action(act);
                            }
                        }
                        if deck_act.is_some() {
                            pending_stage_deck_action = deck_act;
                        }
                        }
                    }
                    WorkspaceTab::Chat => {
                        // 懒加载优化：仅当非低功耗模式且右翼 SoulRig 舞台实际可见时才按需解码活体与背景纹理
                        let need_chat_stage = !self.low_power_lite_mode
                            && self.chat.inspector_is_visible()
                            && self.chat.inspector.active_tab
                                == workspace::right_inspector::InspectorTab::SoulRig;
                        if need_chat_stage {
                            self.ensure_stage_assets_loaded(ctx);
                        }
                        self.live2d_state.elapsed = self.elapsed;
                        if self.chat.companion_pip_expanded {
                            stage_evaluated_this_frame = true;
                        }
                        let comp = ChatCompanionContext {
                            live2d: &mut self.live2d_state,
                            live2d_bank: &self.live2d_bank,
                            soulrig: &mut self.soulrig,
                            stage_ctrl: Some(&mut self.stage_ctrl),
                            powertools: Some(&mut self.powertools),
                            frame_id,
                            dt,
                            floating_open: self.floating_companion_open,
                        };
                        render_chat_panel_with_companion(
                            ui,
                            &self.api,
                            &mut self.chat,
                            self.health.as_ref(),
                            self.status.as_ref(),
                            self.elapsed,
                            Some(comp),
                        );
                        // 仅在松手且布局发生变化时持久化左右栏宽与显隐至 desktop-prefs.json
                        if !ctx.input(|i| i.pointer.any_down()) {
                            let cur_prefs = self.chat.current_layout_prefs();
                            if cur_prefs != self.saved_layout_prefs {
                                self.saved_layout_prefs = cur_prefs;
                                let _ = save_workspace_layout_pref(&self.prefs_dir, cur_prefs);
                            }
                        }
                    }
                    WorkspaceTab::Team => self.render_tools_workspace(ctx, ui),
                    WorkspaceTab::Echo => {
                        self.panels.echo_v3.research.set_current_session(self.chat.selected_session_id.as_deref());
                        let is_tide_arc = self.shell_mode == DesktopShellMode::TideArc;
                        ctx.data_mut(|d| {
                            d.insert_temp(
                                egui::Id::new("tide_arc_memory_shell_active"),
                                is_tide_arc,
                            );
                        });
                        if is_tide_arc {
                            if self.memory_view_tab == MemoryViewTab::Echo
                                && self.tide_memory_hub_overview
                            {
                                // TideArc 记忆中枢概览态：顶部快速检索 + 全幅蓝图波形与 6 个可点击六角拓扑节点
                                egui::ScrollArea::vertical()
                                    .id_salt("tide_memory_hub_overview_scroll")
                                    .auto_shrink([false; 2])
                                    .show(ui, |ui| {
                                        Frame::NONE
                                            .fill(palette::with_alpha(tp.surface_1, 236))
                                            .stroke(Stroke::new(
                                                1.0_f32,
                                                palette::with_alpha(tp.hairline, 165),
                                            ))
                                            .corner_radius(CornerRadius::same(2))
                                            .inner_margin(Margin::symmetric(12, 8))
                                            .show(ui, |ui| {
                                                ui.horizontal(|ui| {
                                                    ui.label(
                                                        RichText::new("01 / 记忆中枢")
                                                            .font(FontId::monospace(11.5))
                                                            .color(tp.accent_primary),
                                                    );
                                                    ui.add_space(6.0);
                                                    let resp = ui.add(
                                                        egui::TextEdit::singleline(
                                                            &mut self.panels.search_query,
                                                        )
                                                        .hint_text(
                                                            "快速检索记忆关键词、实体或片段（回车直达检索工作区）…",
                                                        )
                                                        .desired_width(
                                                            (ui.available_width() - 108.0).max(160.0),
                                                        ),
                                                    );
                                                    let enter = resp.lost_focus()
                                                        && ui.input(|i| i.key_pressed(Key::Enter));
                                                    let go_click = action_pill_button(
                                                        ui,
                                                        Some(IconKind::SearchEcho),
                                                        "检索",
                                                        tp.accent_primary,
                                                        true,
                                                        self.elapsed,
                                                    )
                                                    .clicked();
                                                    if enter || go_click {
                                                        self.panels.echo_sub_tab =
                                                            EchoSubTab::Search;
                                                        self.tide_memory_hub_overview = false;
                                                        let q = self.panels.search_query.trim().to_string();
                                                        if !q.is_empty() && !self.panels.search_busy {
                                                            self.panels.search_busy = true;
                                                            self.api.search_unified(
                                                                q,
                                                                self.panels.search_mode,
                                                                self.panels.echo_surface,
                                                                self.panels.search_limit,
                                                                if self.panels.hmm_session_id.trim().is_empty() {
                                                                    None
                                                                } else {
                                                                    Some(self.panels.hmm_session_id.trim().to_string())
                                                                },
                                                            );
                                                        }
                                                        ctx.request_repaint();
                                                    }
                                                });
                                            });
                                        ui.add_space(10.0);
                                        if let Some(sub) = tide_r2::render_arc_echo_topology(
                                            ui,
                                            self.panels.echo_sub_tab,
                                            &mut self.tide_r2.wave_mesh_scratch,
                                        ) {
                                            self.panels.echo_sub_tab = sub;
                                            self.tide_memory_hub_overview = false;
                                            match sub {
                                                EchoSubTab::StarMap => {
                                                    self.panels.graph_topology_busy = true;
                                                    self.panels.graph_topology_loaded = true;
                                                    self.panels.graph_topology_error = None;
                                                    self.api.fetch_graph_topology(
                                                        None,
                                                        Some(self.panels.star_map.limit_nodes),
                                                    );
                                                }
                                                EchoSubTab::Ledger => {
                                                    self.panels.ledger_loading = true;
                                                    self.api.fetch_ledger_stats();
                                                    self.api.fetch_ledger_list(
                                                        30,
                                                        self.panels.ledger_filter_type.clone(),
                                                        None,
                                                    );
                                                }
                                                EchoSubTab::Hmm => {
                                                    self.panels.hmm_candidates_busy = true;
                                                    self.panels.hmm_candidates_loaded = true;
                                                    self.api.fetch_hmm_state(None);
                                                    self.api.fetch_hmm_candidates();
                                                }
                                                EchoSubTab::IndexSync => {
                                                    self.api.fetch_echo_authority();
                                                    self.api.fetch_echo_live();
                                                    self.api.fetch_index_status();
                                                }
                                                EchoSubTab::Doctor => {
                                                    self.panels.doctor_busy = true;
                                                    self.panels.sentinel_busy = true;
                                                    self.panels.storage_health_busy = true;
                                                    self.panels.storage_health_loaded = true;
                                                    self.api.fetch_echo_doctor(false);
                                                    self.api.fetch_echo_sentinel(false);
                                                    self.api.fetch_storage_health();
                                                }
                                                EchoSubTab::Observatory => {
                                                    self.panels.echo_v3.loading = true;
                                                    self.panels.echo_v3.v31_loading = true;
                                                    self.panels.echo_v3.embedder_loading = true;
                                                    self.panels.echo_v3.v4_gov_loading = true;
                                                    self.api.fetch_echo_v3_observatory();
                                                    self.api.fetch_echo_v31_overview();
                                                    self.api.fetch_echo_embedder_status();
                                                    self.api.fetch_echo_v4_governance();
                                                }
                                                EchoSubTab::Diary => {
                                                    self.panels.diary_loading = true;
                                                    self.api.fetch_diary_list();
                                                }
                                                EchoSubTab::Search => {}
                                            }
                                            ctx.request_repaint();
                                        }
                                    });
                            } else {
                                // TideArc 记忆内容工作区：顶部固定 36px 精致通栏返回与定位条，下方 >92% 视口全高自由滚动
                                // 注意：严禁在垂直 CentralPanel 内使用 `ui.horizontal_centered`，egui 0.31 会将其交叉轴撑满 100% 屏高，
                                // 导致下方 `render_echo_panel` / `render_cognitive_panel` / `render_dejavu_panel` 全部被挤出视口！
                                let current_label = match self.memory_view_tab {
                                    MemoryViewTab::Echo => self.panels.echo_sub_tab.label_zh(),
                                    MemoryViewTab::Cognitive => "认知与情绪",
                                    MemoryViewTab::DejaVu => "既视感",
                                };
                                let back_bar_clicked = render_tide_memory_subpage_topbar(
                                    ui,
                                    &tp,
                                    current_label,
                                    self.elapsed,
                                );
                                if back_bar_clicked {
                                    self.memory_view_tab = MemoryViewTab::Echo;
                                    self.tide_memory_hub_overview = true;
                                    ctx.request_repaint();
                                }
                                ui.add_space(6.0);
                                match self.memory_view_tab {
                                    MemoryViewTab::Echo => {
                                        render_echo_panel(ui, &self.api, &mut self.panels, self.elapsed)
                                    }
                                    MemoryViewTab::Cognitive => {
                                        pending_always_on_action = render_cognitive_panel_with_actions(
                                            ui,
                                            &self.api,
                                            &mut self.panels,
                                            self.elapsed,
                                        );
                                    }
                                    MemoryViewTab::DejaVu => {
                                        render_dejavu_panel(ui, &self.api, &mut self.panels, self.elapsed)
                                    }
                                }
                            }
                        } else {
                            if let Some(sub) = render_frameless_subtab_bar(
                                ui,
                                &MemoryViewTab::ALL,
                                self.memory_view_tab,
                                MemoryViewTab::icon,
                                MemoryViewTab::label_zh,
                                MemoryViewTab::accent,
                                self.elapsed,
                            ) {
                                self.memory_view_tab = sub;
                                self.fetch_memory_view_subtab(sub);
                            }
                            ui.add_space(10.0);
                            match self.memory_view_tab {
                                MemoryViewTab::Echo => {
                                    render_echo_panel(ui, &self.api, &mut self.panels, self.elapsed)
                                }
                                MemoryViewTab::Cognitive => {
                                    pending_always_on_action = render_cognitive_panel_with_actions(
                                        ui,
                                        &self.api,
                                        &mut self.panels,
                                        self.elapsed,
                                    );
                                }
                                MemoryViewTab::DejaVu => {
                                    render_dejavu_panel(ui, &self.api, &mut self.panels, self.elapsed)
                                }
                            }
                        }
                    }
                    WorkspaceTab::Events | WorkspaceTab::PluginsHub => {
                        self.render_tools_workspace(ctx, ui);
                    }
                    WorkspaceTab::Cognitive => {
                        pending_always_on_action = render_cognitive_panel_with_actions(
                            ui,
                            &self.api,
                            &mut self.panels,
                            self.elapsed,
                        );
                    }
                    WorkspaceTab::Vital => render_vital_panel_with_state(
                        ui,
                        &self.api,
                        &mut self.panels,
                        self.online,
                        self.last_latency_ms,
                        &self.latency_history,
                        self.health.as_ref(),
                        self.status.as_ref(),
                        self.harnesses.as_ref(),
                        self.elapsed,
                    ),
                    WorkspaceTab::DejaVu => {
                        render_dejavu_panel(ui, &self.api, &mut self.panels, self.elapsed)
                    }
                    WorkspaceTab::Committee => {
                        render_committee_panel(ui, &self.api, &mut self.panels, self.elapsed)
                    }
                    WorkspaceTab::Settings => {
                        if self.settings.sub_tab == SettingsSubTab::ThemeCenter
                            && !self.theme_center.remote_themes_loaded
                        {
                            self.theme_center.remote_themes_loaded = true;
                            self.api.fetch_themes();
                        }
                        if self.settings.sub_tab == SettingsSubTab::ThemeCenter
                            && self.theme_center.active_tab == ThemeCenterTab::OnlineStore
                            && !self.theme_center.store_loaded
                            && !self.theme_center.store_busy
                        {
                            self.theme_center.store_busy = true;
                            self.api.fetch_theme_store(false);
                        }
                        self.theme_center.low_power_lite_mode = self.low_power_lite_mode;
                        let (tc_act, du_acts) = render_settings_panel_with_addons(
                            ui,
                            &self.api,
                            &mut self.settings,
                            self.harnesses.as_ref(),
                            &mut self.theme_center,
                            Some(ThemeCenterAssets {
                                v22_assets: &self.v22_assets,
                                tex_cache: &mut self.v22_tex_cache,
                                live2d_bank: &self.live2d_bank,
                                p3r_catalog: Some(&self.p3r_wallpapers),
                                tide_r2_assets: &mut self.tide_r2.assets,
                            }),
                            Some(&mut self.dual_updater),
                            self.elapsed,
                        );
                        pending_theme_center_action = tc_act;
                        pending_dual_updater_actions.extend(du_acts);
                    }
                }
                }
            });

        if self.shell_mode == DesktopShellMode::TideArc
            && self.tide_r2.view == tide_r2::TideR2View::Home
            && active_theme() == ThemeId::P3rReload
            && (self.theme_center.p3r_selected_idx != p3r_home_cast_before
                || self.theme_center.p3r_style_filter != p3r_home_style_before)
        {
            let cast_id = theme::P3R_CAST_THEMES
                .get(self.theme_center.p3r_selected_idx)
                .map(|cast| cast.id)
                .unwrap_or("deepseek");
            let style = (self.theme_center.p3r_style_filter != p3r_home_style_before)
                .then_some(self.theme_center.p3r_style_filter);
            self.switch_p3r_soul_cast(ctx, cast_id, style);
        }

        if let Some(index) = tide_stage_subtab {
            self.stage_sub_tab = if index == 1 {
                StageSubTab::Live2D
            } else {
                StageSubTab::Vital
            };
            self.switch_to_tab(WorkspaceTab::Stage);
            ctx.request_repaint();
        }

        if tide_r2::take_return_classic(ctx) {
            self.set_desktop_shell_mode(DesktopShellMode::Classic);
            self.tide_r2.set_view(tide_r2::TideR2View::Workspace);
            ctx.request_repaint();
        }

        if self.shell_mode == DesktopShellMode::TideArc
            && self.tide_r2.view != tide_r2::TideR2View::Home
        {
            if let Some(index) = sidebar_action {
                match self.tab {
                    WorkspaceTab::Echo => {
                        let next_tab = MemoryViewTab::ALL
                            .get(index)
                            .copied()
                            .unwrap_or(MemoryViewTab::Echo);
                        self.memory_view_tab = next_tab;
                        self.tide_memory_hub_overview = next_tab == MemoryViewTab::Echo;
                        if next_tab != MemoryViewTab::Echo {
                            self.fetch_memory_view_subtab(next_tab);
                        }
                    }
                    WorkspaceTab::Settings => {
                        let next_sub = match index {
                            0 => SettingsSubTab::ModelAndCore,
                            1 => SettingsSubTab::ThemeCenter,
                            2 => SettingsSubTab::HostsAndWorkspaces,
                            3 => SettingsSubTab::MobilePairing,
                            4 => SettingsSubTab::SoulArk,
                            5 => SettingsSubTab::Notify,
                            _ => SettingsSubTab::DeveloperEcosystem,
                        };
                        settings_panel::select_settings_subtab(
                            &self.api,
                            &mut self.settings,
                            next_sub,
                        );
                    }
                    _ => {}
                }
                ctx.request_repaint();
            }
            if let Some(action) = tide_r2::render_arc_workspace_chrome(
                ctx,
                &PAGE_NAMES,
                self.tab.nav_index().clamp(0, 6) as usize,
                &tide_core_status,
                self.tab == WorkspaceTab::Chat,
                &arc_ui_layout,
            ) {
                match action {
                    tide_r2::ArcChromeAction::Home => {
                        self.tide_r2.set_view(tide_r2::TideR2View::Home);
                    }
                    tide_r2::ArcChromeAction::SelectTab(index) => {
                        if let Some(tab) = WorkspaceTab::ALL.get(index).copied() {
                            self.switch_to_tab(tab);
                            if tab == WorkspaceTab::Stage && active_theme() == ThemeId::TideLetterR2
                            {
                                self.tide_r2.set_view(tide_r2::TideR2View::CharacterArchive);
                            }
                        }
                    }
                    tide_r2::ArcChromeAction::SetClassic => {
                        self.set_desktop_shell_mode(DesktopShellMode::Classic);
                    }
                    tide_r2::ArcChromeAction::RestoreOriginal => {
                        self.restore_original_interface(ctx);
                    }
                    tide_r2::ArcChromeAction::OpenThemeCenter => {
                        self.open_theme_center();
                        self.tide_r2.set_view(tide_r2::TideR2View::Workspace);
                    }
                    tide_r2::ArcChromeAction::ToggleSessionHistory => {
                        self.chat.toggle_left_rail();
                    }
                    tide_r2::ArcChromeAction::OpenCommandPalette => {
                        self.open_lingxi_launcher();
                    }
                }
                ctx.request_repaint();
            }
        }

        if let Some(destination) = tide_entry_open {
            let target = crate::workspace::tide_r2_workspace_tab(destination);
            self.switch_to_tab(target);
            if destination == tide_r2::EntryDestination::Stage
                && active_theme() == ThemeId::TideLetterR2
                && self.shell_mode == DesktopShellMode::TideArc
            {
                self.tide_r2.set_view(tide_r2::TideR2View::CharacterArchive);
            }
            ctx.request_repaint();
        }

        // ── 提案 A：灵境 ↔ 对话右翼 Live2D 共享坐标镜头推移置顶层（Order::Middle, interactable(false)） ──
        if self.hero_morph.active {
            // 推移期间每帧用目标页最新真实注册矩形动态纠偏，保证落位交接误差 < 0.25px
            match self.tab {
                WorkspaceTab::Chat if !self.hero_morph.target_wing_hidden => {
                    if let Some(real_wing) = self.live2d_state.last_registered_chat_wing_rect {
                        self.hero_morph.sync_target_rect(real_wing, motion_mode);
                    }
                }
                WorkspaceTab::Stage => {
                    if let Some(real_stage) = self.live2d_state.last_registered_stage_rect {
                        self.hero_morph.sync_target_rect(real_stage, motion_mode);
                    }
                }
                _ => {}
            }
            if motion_mode == theme::MotionMode::Full {
                self.render_hero_stage_morph_overlay(ctx, dt, frame_id);
                stage_evaluated_this_frame = true;
            }
        } else {
            self.live2d_state.hero_morph_overlay_active = false;
        }

        // 每帧消费原生主题中心产出的实时试穿 / 持久化保存 / Esc 还原 / 前往灵境舞台动作
        if pending_exit_lite_mode {
            self.set_low_power_lite_mode(ctx, false, true);
        }
        if !pending_dual_updater_actions.is_empty() {
            self.apply_dual_updater_actions(pending_dual_updater_actions);
        }
        if let Some(tc_action) = pending_theme_center_action {
            self.handle_theme_center_action(ctx, tc_action);
        }

        // 每帧消费 Live2D 原生形象切换器选中的待切换角色 ID
        if let Some(avatar_id) = self.live2d_state.take_pending_avatar_select() {
            self.api.select_avatar(avatar_id, None);
        }

        // 每帧消费插件工作台卡片触发的「打开面板 / Web 面板」跳转请求（全量原生映射 + 本机同源面板）
        if let Some(target) = self.panels.pending_open_tab.take() {
            match target.trim().to_ascii_lowercase().as_str() {
                "dejavu" => {
                    self.memory_view_tab = MemoryViewTab::DejaVu;
                    self.switch_to_tab(WorkspaceTab::Echo);
                }
                "cognitive" => {
                    self.memory_view_tab = MemoryViewTab::Cognitive;
                    self.panels.cognitive_sub_tab = CognitiveSubTab::Sentinel;
                    self.switch_to_tab(WorkspaceTab::Echo);
                }
                "always-on-intent" | "always_on_intent" => {
                    self.memory_view_tab = MemoryViewTab::Cognitive;
                    self.panels.cognitive_sub_tab = CognitiveSubTab::AlwaysOnIntent;
                    self.switch_to_tab(WorkspaceTab::Echo);
                }
                "committee" => {
                    self.team_view_tab = TeamViewTab::Committee;
                    self.switch_to_tab(WorkspaceTab::Team);
                }
                "team" | "codex" | "codex_deck" | "codex-deck" => {
                    self.team_view_tab = TeamViewTab::Unified;
                    self.switch_to_tab(WorkspaceTab::Team);
                }
                "aurabot" | "events" => {
                    self.events.sub_tab = EventsSubTab::AurabotPanel;
                    self.switch_to_tab(WorkspaceTab::Events);
                }
                "dualcore" => {
                    self.plugins_hub_tab = PluginsHubSubTab::DualCore;
                    self.switch_to_tab(WorkspaceTab::PluginsHub);
                }
                "federation" => {
                    self.plugins_hub_tab = PluginsHubSubTab::Federation;
                    self.switch_to_tab(WorkspaceTab::PluginsHub);
                }
                "echo" => {
                    self.memory_view_tab = MemoryViewTab::Echo;
                    self.switch_to_tab(WorkspaceTab::Echo);
                }
                "vital" => {
                    self.stage_sub_tab = StageSubTab::Vital;
                    self.switch_to_tab(WorkspaceTab::Stage);
                }
                _ => {}
            }
        }
        if let Some(rel_url) = self.panels.pending_open_url.take() {
            let trimmed = rel_url.trim();
            let full = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
                trimmed.to_string()
            } else {
                let rel = if trimmed.starts_with('/') {
                    trimmed.to_string()
                } else {
                    format!("/{trimmed}")
                };
                format!("http://127.0.0.1:{}{rel}", self.cfg.port)
            };
            self.open_trusted_external_url(&full);
        }

        // 消费 Slash 跨页跳转、Powertools 设置跳转与未配置模型设置直达
        if let Some(nav) = self.chat.take_pending_cross_nav() {
            match nav {
                WorkspaceCrossNav::OpenTabKey(key) => match key.as_str() {
                    "themes" => self.open_theme_center(),
                    "team" | "codex" | "codex_deck" | "codex-deck" => {
                        self.team_view_tab = TeamViewTab::Unified;
                        self.switch_to_tab(WorkspaceTab::Team);
                    }
                    "committee" => {
                        self.team_view_tab = TeamViewTab::Committee;
                        self.switch_to_tab(WorkspaceTab::Team);
                    }
                    "cognitive" => {
                        self.memory_view_tab = MemoryViewTab::Cognitive;
                        self.switch_to_tab(WorkspaceTab::Echo);
                    }
                    "dejavu" => {
                        self.memory_view_tab = MemoryViewTab::DejaVu;
                        self.switch_to_tab(WorkspaceTab::Echo);
                    }
                    "vital" => {
                        self.stage_sub_tab = StageSubTab::Vital;
                        self.switch_to_tab(WorkspaceTab::Stage);
                    }
                    "events" | "aurabot" => {
                        self.events.sub_tab = EventsSubTab::AurabotPanel;
                        self.switch_to_tab(WorkspaceTab::Events);
                    }
                    "plugins" => {
                        self.plugins_hub_tab = PluginsHubSubTab::Plugins;
                        self.switch_to_tab(WorkspaceTab::PluginsHub);
                    }
                    "dualcore" => {
                        self.plugins_hub_tab = PluginsHubSubTab::DualCore;
                        self.switch_to_tab(WorkspaceTab::PluginsHub);
                    }
                    "federation" => {
                        self.plugins_hub_tab = PluginsHubSubTab::Federation;
                        self.switch_to_tab(WorkspaceTab::PluginsHub);
                    }
                    _ => {}
                },
                WorkspaceCrossNav::OpenSettings(provider_opt, msg) => {
                    self.show_toast(msg, false);
                    self.settings.sub_tab = SettingsSubTab::ModelAndCore;
                    self.switch_to_tab(WorkspaceTab::Settings);
                    if let Some(pid) = provider_opt {
                        self.settings.preselect_provider_by_id(&pid, &self.api);
                    }
                }
                WorkspaceCrossNav::OpenEchoObservatory => {
                    self.memory_view_tab = MemoryViewTab::Echo;
                    self.tide_memory_hub_overview = false;
                    self.panels.echo_sub_tab = EchoSubTab::Observatory;
                    self.switch_to_tab(WorkspaceTab::Echo);
                }
                WorkspaceCrossNav::OpenKernelDiagnostics => self.open_kernel_diagnostics(),
                WorkspaceCrossNav::OpenTeamDualSpawn => {
                    self.team_view_tab = TeamViewTab::Unified;
                    self.panels.codex_deck.open_dual_spawn_workshop(None);
                    self.switch_to_tab(WorkspaceTab::Team);
                }
            }
        }
        if let Some(powertools::PowertoolsNav::Settings) = self.chat.take_pending_powertools_nav() {
            self.switch_to_tab(WorkspaceTab::Settings);
        }
        if let Some((provider_opt, msg)) = self.chat.take_pending_open_settings() {
            self.show_toast(msg, false);
            self.settings.sub_tab = SettingsSubTab::ModelAndCore;
            self.switch_to_tab(WorkspaceTab::Settings);
            if let Some(pid) = provider_opt {
                self.settings.preselect_provider_by_id(&pid, &self.api);
            }
        }

        // 消费灵境左侧七曜甲板点击动作（点击 CORE PRISM 开双光轨内核诊断窗 / 跳转工作台 / 试声）
        if let Some(deck_act) = pending_stage_deck_action {
            match deck_act {
                StageDeckAction::OpenKernelDiag => {
                    self.open_kernel_diagnostics();
                }
                StageDeckAction::GoTab(target) => {
                    let dst = match target {
                        StageDeckTabTarget::Chat => WorkspaceTab::Chat,
                        StageDeckTabTarget::Team => WorkspaceTab::Team,
                        StageDeckTabTarget::Echo => WorkspaceTab::Echo,
                    };
                    if target == StageDeckTabTarget::Echo && active_theme() == ThemeId::IonTide {
                        self.memory_view_tab = MemoryViewTab::Echo;
                        self.tide_memory_hub_overview = false;
                        self.panels.echo_sub_tab = EchoSubTab::Observatory;
                    }
                    self.switch_to_tab(dst);
                }
                StageDeckAction::TriggerVoiceTest => {
                    if self.soulrig.is_voice_playing() {
                        self.soulrig.stop_audio();
                        self.show_toast("已停止试声播报", true);
                    } else if let Err(err) = self.soulrig.start_voice_test(None) {
                        self.show_toast(format!("试声启动失败：{err}"), false);
                    }
                }
            }
        }

        // ── 灵境悬浮控制条、顶部双轻切换胶囊（灵境舞台 | 系统体征）与六层详情模态窗 ──
        if let Some(rect) = stage_bounds {
            if !wallpaper_zen {
                let mut switch_stage_sub: Option<StageSubTab> = None;
                let pill_w = 198.0_f32;
                let pill_x = (rect.center().x - pill_w * 0.5).max(rect.left() + 12.0);
                let pill_y = rect.top() + 10.0;
                egui::Area::new(Id::new("stage_mode_switch_overlay"))
                    .order(Order::Foreground)
                    .fixed_pos(pos2(pill_x, pill_y))
                    .show(ctx, |ui| {
                        if let Some(sub) = render_frameless_subtab_bar(
                            ui,
                            &StageSubTab::ALL,
                            self.stage_sub_tab,
                            StageSubTab::icon,
                            StageSubTab::label_zh,
                            StageSubTab::accent,
                            self.elapsed,
                        ) {
                            switch_stage_sub = Some(sub);
                        }
                    });
                if let Some(sub) = switch_stage_sub {
                    self.stage_sub_tab = sub;
                    self.fetch_stage_subtab(sub);
                }
            }
            let _dock_bottom_pad = self.render_floating_layer_dock(ctx, rect);
            self.render_focused_layer_modal(ctx, rect);
        }

        // ── 压轴 L2 Cinema Rack Focus 双光轨内核诊断总览弹窗 & 方案 B 角色快调轻弹层 ──
        self.render_kernel_diagnostics_modal(ctx);
        if !zen_active && !wallpaper_zen && self.shell_mode == DesktopShellMode::Classic {
            self.render_role_quick_popover(ctx);
        }

        if let Some(ao_act) = pending_always_on_action {
            self.handle_always_on_intent_action(ao_act);
        }

        // ── v3.2.0 JOUSKA 左侧 01-09 换魂色环 + 攻/立双画风速切 + ✦ 一键纯赏壁纸 ──
        if !zen_active && !wallpaper_zen {
            self.render_p3r_soul_dock(ctx);
        } else if self.pure_wallpaper_mode {
            self.render_pure_wallpaper_exit_pill(ctx);
        }

        // ── v2.6.0 / v3.2.0 实时情绪流光边框（MoodBorderBeam）& 320ms 棱镜虹光斜扫换魂转场 ──
        if !wallpaper_zen && !self.low_power_lite_mode && !ion_focus_solid {
            let ov = active_theme_overrides();
            let cur_theme_fg = active_theme();
            let any_modal_open = self.kernel_diag_open
                || self.github_feedback.open
                || self.close_prompt_open
                || self.palette_state.open
                || self.settings.wizard_open
                || self.update_ui.modal_open
                || self.spotlight_tour.is_open()
                || self.focused_dim.is_some();
            let is_paper_theme = matches!(
                cur_theme_fg,
                ThemeId::NeoCeladonEditorial
                    | ThemeId::SunlitConservatory
                    | ThemeId::WeaveLinenDay
                    | ThemeId::WeaveIndigoNight
            );
            if ov.mood_border_beam && !any_modal_open && !is_paper_theme {
                let mood_label = self.panels.current_mood_label();
                let beam_state = soul_gfx::aesthetics::MoodBeamState::from_str_loose(mood_label);
                let eff_beam_motion = if beam_state == soul_gfx::aesthetics::MoodBeamState::Calm {
                    theme::MotionMode::Off
                } else {
                    motion_mode
                };
                let fg_painter = ctx.layer_painter(egui::LayerId::new(
                    Order::Foreground,
                    Id::new("mood_border_beam_layer"),
                ));
                let screen = ctx.screen_rect();
                liquid_glass::paint_mood_border_beam(
                    &fg_painter,
                    screen.shrink(1.0),
                    if tp.use_chamfer { 3.0 } else { 10.0 },
                    beam_state,
                    self.elapsed,
                    eff_beam_motion,
                );
            }
            if self.p3r_wipe_progress < 1.0 {
                if motion_mode != theme::MotionMode::Full || self.low_power_lite_mode {
                    self.p3r_wipe_progress = 1.0;
                } else {
                    // 精确 320ms (1.0 / 0.32 = 3.125) 棱镜虹光斜扫转场
                    self.p3r_wipe_progress = (self.p3r_wipe_progress + dt * 3.125).min(1.0);
                    let wipe_painter = ctx.layer_painter(egui::LayerId::new(
                        Order::Foreground,
                        Id::new("p3r_diagonal_wipe_layer"),
                    ));
                    liquid_glass::paint_p3r_prism_wipe(
                        &wipe_painter,
                        ctx.screen_rect(),
                        self.p3r_wipe_progress,
                        self.p3r_wipe_from_color,
                        self.p3r_wipe_to_color,
                        tp.decor_seal,
                    );
                    ctx.request_repaint();
                }
            }
            if cur_theme_fg != ThemeId::EndfieldIndustrial {
                if self.endfield_transition.is_active() {
                    self.endfield_transition.reset();
                }
            } else if self.endfield_transition.advance(
                dt,
                motion_mode,
                self.low_power_lite_mode,
            ) {
                let wipe_painter = ctx.layer_painter(egui::LayerId::new(
                    Order::Foreground,
                    Id::new("endfield_tactical_grid_wipe_layer"),
                ));
                soul_gfx::paint_endfield_tactical_curtain_transition(
                    &wipe_painter,
                    ctx.screen_rect(),
                    &self.endfield_transition,
                    &tp,
                );
                ctx.request_repaint_after(crate::frame_scheduler::TARGET_FRAME_PERIOD);
            }
        }

        // ── v2.5 非侵入式更新提醒与双模式应用卡（内部 ModalPop 自控进退场） ──
        if !wallpaper_zen {
            let upd_acts = render_update_modal(ctx, &mut self.update_ui, self.elapsed);
            if !upd_acts.is_empty() {
                self.apply_update_ui_actions(ctx, upd_acts);
            }
            let dual_acts =
                render_dual_channel_update_popup(ctx, &mut self.dual_updater, self.elapsed);
            if !dual_acts.is_empty() {
                self.apply_dual_updater_actions(dual_acts);
            }
        }

        // ── v2.6.0 GitHub 反馈 / 一键脱敏提 Issue 模态窗（内部自带 ModalPop 进退场与单层 Rack-Focus 景深遮罩） ──
        if !wallpaper_zen {
            if let Some(fb_act) =
                render_github_feedback_modal(ctx, &mut self.github_feedback, self.elapsed)
            {
                self.handle_github_feedback_action(fb_act);
            }
        }

        // ── 关闭窗口 X 确认弹框（内部 ModalPop 自控进退场） ──
        self.show_close_prompt(ctx);

        // ── Powertools 仪表盘浮窗（任意工作台可开，关闭时零开销） ──────────
        self.powertools.show_dashboard(ctx);

        // 提示音角落提示：放在所有面板之后，只占面板之外区域的右下角（不压右侧概览侧栏与底部状态栏）
        notify::panel::render_notify_toasts(ctx);

        // ── 全局 Ctrl+K / Alt+Space 灵犀指令板 (Command Palette，内部 ModalPop 自控进退场) ──
        self.render_lingxi_launcher_overlay(ctx);

        // ── 首启 3 步无脑引导暗玻璃模态覆盖层（仅保留设置页手动入口兼容） ──
        if !self.setup_wizard.open {
            render_setup_wizard_overlay(
                ctx,
                &self.api,
                &mut self.settings,
                self.harnesses.as_ref(),
                self.elapsed,
            );
        }

        // ── AgentSoul 本体 5 步丝滑新手引导向导（含主题 / 模型 / 建索引 / AuraBot QQ 直达 / 首句体验） ──
        if !wallpaper_zen {
            if self.setup_wizard.should_poll_index_status() {
                self.api.fetch_index_status();
            }
            if self.setup_wizard.should_poll_reranker_status() {
                self.api.fetch_reranker_status(false);
            }
            if self.setup_wizard.should_poll_embedder_status()
                || self.panels.echo_v3.should_poll_embedder_status()
            {
                self.api.fetch_echo_embedder_status();
            }
            if (self.setup_wizard.open
                && (self.setup_wizard.is_reranker_downloading()
                    || self.setup_wizard.is_embedder_downloading()))
                || self.panels.echo_v3.is_embedder_job_active()
            {
                ctx.request_repaint_after(Duration::from_millis(500));
            }
            if let Some(wiz_act) = render_setup_wizard_modal(
                ctx,
                &mut self.setup_wizard,
                self.harnesses.as_ref(),
                self.elapsed,
            ) {
                self.handle_setup_wizard_action(ctx, wiz_act);
            }

            // ── 交互式聚光灯新手指引（首次使用时询问，确认后手把手高亮实操 + 箭头说明 + 拦截暗区点击） ──
            if self.tab == WorkspaceTab::Chat {
                self.spotlight_tour.anchors.left_rail = self.chat.last_left_rail_rect;
                self.spotlight_tour.anchors.composer = self.chat.last_composer_rect;
                self.spotlight_tour.anchors.chat_header_bar = self.chat.last_chat_header_rect;
                self.spotlight_tour.anchors.chat_center_area = self.chat.last_chat_center_rect;
                self.spotlight_tour.anchors.new_session_btn =
                    self.chat.left_rail_ui.last_new_session_rect;
                self.spotlight_tour.anchors.workspace_toolbar =
                    self.chat.left_rail_ui.last_workspace_toolbar_rect;
            }
            let other_modal_open = self.setup_wizard.open
                || self.settings.wizard_open
                || self.update_ui.modal_open
                || self.github_feedback.open
                || self.close_prompt_open
                || self.palette_state.open
                || self.kernel_diag_open;
            self.spotlight_tour.maybe_prompt_first_time(other_modal_open);
            let observed = spotlight_tour::TourObserved {
                active_tab: match self.tab {
                    WorkspaceTab::Chat => spotlight_tour::TourTabId::Chat,
                    WorkspaceTab::Stage | WorkspaceTab::Vital => spotlight_tour::TourTabId::Stage,
                    WorkspaceTab::Echo | WorkspaceTab::Cognitive | WorkspaceTab::DejaVu => {
                        spotlight_tour::TourTabId::Echo
                    }
                    WorkspaceTab::Team | WorkspaceTab::Committee => spotlight_tour::TourTabId::Team,
                    WorkspaceTab::Events => spotlight_tour::TourTabId::Events,
                    WorkspaceTab::PluginsHub => spotlight_tour::TourTabId::PluginsHub,
                    WorkspaceTab::Settings => spotlight_tour::TourTabId::Settings,
                },
            };
            match spotlight_tour::render_spotlight_tour(
                ctx,
                &mut self.spotlight_tour,
                observed,
                self.elapsed,
            ) {
                spotlight_tour::SpotlightAction::MarkCompleted => {
                    let _ = save_spotlight_tour_completed(&self.prefs_dir, true);
                }
                spotlight_tour::SpotlightAction::EnsureChatWorkspace => {
                    self.switch_to_tab(WorkspaceTab::Chat);
                    self.chat.left_rail_open = true;
                    self.chat.show_archived = false;
                }
                spotlight_tour::SpotlightAction::SyncView { tab, sub_view } => {
                    let target_ws_tab = match tab {
                        spotlight_tour::TourTabId::Chat => WorkspaceTab::Chat,
                        spotlight_tour::TourTabId::Stage => WorkspaceTab::Stage,
                        spotlight_tour::TourTabId::Echo => WorkspaceTab::Echo,
                        spotlight_tour::TourTabId::Team => WorkspaceTab::Team,
                        spotlight_tour::TourTabId::Events => WorkspaceTab::Events,
                        spotlight_tour::TourTabId::PluginsHub => WorkspaceTab::PluginsHub,
                        spotlight_tour::TourTabId::Settings => WorkspaceTab::Settings,
                    };
                    self.switch_to_tab(target_ws_tab);
                    if target_ws_tab == WorkspaceTab::Chat {
                        self.chat.left_rail_open = true;
                    }
                    match sub_view {
                        spotlight_tour::TourSubView::None => {}
                        spotlight_tour::TourSubView::StageLive2D => {
                            self.stage_sub_tab = StageSubTab::Live2D;
                        }
                        spotlight_tour::TourSubView::StageVital => {
                            self.stage_sub_tab = StageSubTab::Vital;
                        }
                        spotlight_tour::TourSubView::EchoHub => {
                            self.memory_view_tab = MemoryViewTab::Echo;
                        }
                        spotlight_tour::TourSubView::EchoCognitive => {
                            self.memory_view_tab = MemoryViewTab::Cognitive;
                        }
                        spotlight_tour::TourSubView::EchoDejaVu => {
                            self.memory_view_tab = MemoryViewTab::DejaVu;
                        }
                        spotlight_tour::TourSubView::EventsAurabotQq => {
                            self.events.sub_tab = EventsSubTab::AurabotQq;
                        }
                        spotlight_tour::TourSubView::EventsWaker => {
                            self.events.sub_tab = EventsSubTab::Waker;
                        }
                        spotlight_tour::TourSubView::EventsQuestions => {
                            self.events.sub_tab = EventsSubTab::Questions;
                        }
                        spotlight_tour::TourSubView::PluginsWorkshop => {
                            self.plugins_hub_tab = PluginsHubSubTab::Plugins;
                        }
                        spotlight_tour::TourSubView::PluginsDualCore => {
                            self.plugins_hub_tab = PluginsHubSubTab::DualCore;
                        }
                        spotlight_tour::TourSubView::PluginsFederation => {
                            self.plugins_hub_tab = PluginsHubSubTab::Federation;
                        }
                        spotlight_tour::TourSubView::SettingsModel => {
                            self.settings.sub_tab = settings_panel::SettingsSubTab::ModelAndCore;
                        }
                        spotlight_tour::TourSubView::SettingsTheme => {
                            self.settings.sub_tab = settings_panel::SettingsSubTab::ThemeCenter;
                        }
                        spotlight_tour::TourSubView::SettingsMobile => {
                            self.settings.sub_tab = settings_panel::SettingsSubTab::MobilePairing;
                        }
                        spotlight_tour::TourSubView::SettingsSoulArk => {
                            self.settings.sub_tab = settings_panel::SettingsSubTab::SoulArk;
                        }
                    }
                }
                spotlight_tour::SpotlightAction::None => {}
            }
        }

        // ── 独立无边框透明置顶悬浮桌宠视口（与主工作台无缝共存） ───────────
        self.render_floating_companion_viewport(ctx, dt, stage_evaluated_this_frame);

        // ── TideArc 独立前景 Toast 浮层（遵循 G-059：0px 布局占用，绝不引起整页跳动） ──
        if self.shell_mode == DesktopShellMode::TideArc {
            if let Some(toast) = &self.toast {
                tide_r2::render_overlay_toast_pill(ctx, &toast.text, toast.ok);
            }
        }

        // ── 无框窗口四边与四角 6px 隐形缩放热区（非最大化、非伴随、非壁纸挂载态生效） ──
        if !self.companion_mode && self.wallpaper_mount.is_none() {
            render_frameless_resize_handles(ctx);
        }

        self.sync_desktop_ui_prefs_if_changed();
        // ── 可选自动化真机 OpenGL 视觉巡检抓屏（仅当显式设置 AGENT_SOUL_VERIFY_SCREENSHOTS_DIR 时激活） ──
        self.tick_automated_visual_verify(ctx);
        self.frame_profiler.end_frame(profile_start, static_frame);
    }

    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        // 若主窗口正挂载在桌面动态壁纸层，退出前安全清理 WorkerW 句柄避免桌面残影
        if let Some(mut wp_st) = self.wallpaper_mount.take() {
            wallpaper::cleanup_wallpaper_on_exit(wp_st.hwnd);
            wp_st.mark_cleaned_up();
        }
        // 提示音：断开事件流、停掉后台线程与正在放的声音（最多等 1.5 秒）
        notify::shutdown();
        self.soulrig.stop_audio();
        if let Some(gl_ctx) = gl {
            soul_gfx::destroy_gl_resources(gl_ctx);
            liquid_glass::destroy_gl_resources(gl_ctx);
            self.floating_gl.destroy_gl(gl_ctx);
            self.soulrig.destroy_gl(gl_ctx);
            self.stage_ctrl.destroy_gl(gl_ctx);
            if let Ok(mut fsc) = self.floating_stage_ctrl.lock() {
                fsc.destroy_gl(gl_ctx);
            }
        } else {
            self.floating_gl.schedule_release();
        }
        if self.lifecycle.is_spawned_by_self() {
            if self.lifecycle.stop_on_exit || self.force_stop_core_for_update {
                self.api.request_graceful_shutdown_blocking();
                self.lifecycle.shutdown_if_managed();
            } else {
                let _ = self.lifecycle.detach_on_exit();
            }
        }
    }
}

/// LG-002：无框轻底雾 + 底部 2px 细光刃子页签条（彻底替代“外轨套描边胶囊”框中框）。
fn render_frameless_subtab_bar<T: Copy + Eq>(
    ui: &mut Ui,
    items: &[T],
    current: T,
    icon_of: impl Fn(T) -> IconKind,
    label_of: impl Fn(T) -> &'static str,
    accent_of: impl Fn(T) -> Color32,
    elapsed: f32,
) -> Option<T> {
    let tp = active_palette();
    let active_accent = accent_of(current);
    let bg_slot = ui.painter().add(Shape::Noop);
    let mut clicked: Option<T> = None;
    let inner = Frame::NONE
        .inner_margin(Margin::symmetric(6, 4))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                let fsize = theme::scaled_px(12.0);
                for &item in items {
                    let active = item == current;
                    let accent = accent_of(item);
                    let font = if active {
                        FontId::new(fsize, theme::font_family_bold())
                    } else {
                        FontId::proportional(fsize)
                    };
                    let galley = ui.painter().layout_no_wrap(
                        label_of(item).to_string(),
                        font,
                        tp.text_primary,
                    );
                    let bw = (galley.size().x + 34.0).max(76.0).ceil();
                    let bh = (galley.size().y + 12.0).max(28.0).ceil();
                    let (rect, resp) = ui.allocate_exact_size(vec2(bw, bh), Sense::click());
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                    }
                    if ui.is_rect_visible(rect) {
                        let cr = CornerRadius::same(if tp.use_chamfer { 4 } else { 8 });
                        if active {
                            ui.painter().rect_filled(
                                rect,
                                cr,
                                palette::with_alpha(accent, if tp.is_light { 24 } else { 30 }),
                            );
                            let blade_w = (rect.width() * 0.68).clamp(22.0, rect.width() - 12.0);
                            let blade_rect = Rect::from_min_size(
                                pos2(rect.center().x - blade_w * 0.5, rect.bottom() - 2.0),
                                vec2(blade_w, 2.0),
                            );
                            ui.painter()
                                .rect_filled(blade_rect, CornerRadius::same(1), accent);
                        } else if resp.hovered() {
                            ui.painter().rect_filled(
                                rect,
                                cr,
                                palette::with_alpha(
                                    tp.text_primary,
                                    if tp.is_light { 14 } else { 18 },
                                ),
                            );
                        }
                        let icon_col = if active || resp.hovered() {
                            accent
                        } else {
                            tp.text_muted
                        };
                        paint_icon(
                            ui.painter(),
                            pos2(rect.left() + 14.0, rect.center().y),
                            13.0,
                            icon_of(item),
                            icon_col,
                            elapsed,
                        );
                        let text_col = if active {
                            if tp.is_light {
                                accent
                            } else {
                                tp.text_primary
                            }
                        } else if resp.hovered() {
                            tp.text_primary
                        } else {
                            tp.text_secondary
                        };
                        ui.painter().galley(
                            pos2(rect.left() + 26.0, rect.center().y - galley.size().y * 0.5),
                            galley,
                            text_col,
                        );
                    }
                    if resp.clicked() && !active {
                        clicked = Some(item);
                    }
                }
            });
        });

    let bar_rect = inner.response.rect;
    spotlight_tour::record_module_subtab_rect(ui.ctx(), bar_rect);
    let bar_cr = CornerRadius::same(if tp.use_chamfer { 4 } else { 10 });
    ui.painter().set(
        bg_slot,
        Shape::rect_filled(
            bar_rect,
            bar_cr,
            palette::with_alpha(
                if tp.is_light {
                    tp.surface_1
                } else {
                    tp.bg_glass_strong
                },
                if tp.is_light { 216 } else { 148 },
            ),
        ),
    );
    paint_fading_hairline(
        ui.painter(),
        bar_rect.left() + 8.0,
        bar_rect.right() - 8.0,
        bar_rect.bottom() - 0.5,
        1.2,
        palette::with_alpha(active_accent, if tp.is_light { 120 } else { 100 }),
    );
    clicked
}

/// 独立无边框透明悬浮桌宠的自动淡隐玻璃小胶囊按钮。
fn floating_hud_chip(
    ui: &mut Ui,
    label: &str,
    active: bool,
    accent: Color32,
    alpha: f32,
) -> egui::Response {
    let tp = active_palette();
    let a = alpha.clamp(0.0, 1.0);
    let galley = ui.painter().layout_no_wrap(
        label.to_string(),
        FontId::proportional(11.0),
        palette::with_alpha(
            if active { accent } else { tp.text_primary },
            (255.0 * a) as u8,
        ),
    );
    let (rect, resp) = ui.allocate_exact_size(galley.size() + vec2(10.0, 5.0), Sense::click());
    if resp.hovered() && a > 0.2 {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let cr = CornerRadius::same(8);
        let fill = if active {
            palette::mix_color(tp.bg_elevated, accent, 0.26, (224.0 * a) as u8)
        } else if resp.hovered() {
            palette::mix_color(tp.bg_card, accent, 0.16, (206.0 * a) as u8)
        } else {
            palette::with_alpha(tp.bg_input, (150.0 * a) as u8)
        };
        let bd = if active {
            palette::with_alpha(accent, (195.0 * a) as u8)
        } else {
            palette::with_alpha(tp.border_glass, (112.0 * a) as u8)
        };
        p.rect_filled(rect, cr, fill);
        p.rect_stroke(rect, cr, Stroke::new(1.0_f32, bd), StrokeKind::Inside);
        p.galley(
            pos2(
                rect.center().x - galley.size().x * 0.5,
                rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            palette::with_alpha(tp.text_primary, (255.0 * a) as u8),
        );
    }
    resp
}

// ── Chrome 与抽屉精致视觉小件 ──────────────────────────────────────────────

#[allow(dead_code)]
fn render_version_chip(ui: &mut Ui, version: &str) {
    let tp = active_palette();
    let txt = format!("v{version}");
    let galley = ui.painter().layout_no_wrap(
        txt,
        FontId::proportional(theme::scaled_px(11.0)),
        tp.accent_secondary,
    );
    let (rect, _) = ui.allocate_exact_size(galley.size() + vec2(12.0, 5.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let cr = CornerRadius::same(tp.badge_radius());
        p.rect_filled(
            rect,
            cr,
            palette::mix_color(tp.bg_card, tp.accent_secondary, 0.14, 210),
        );
        p.rect_stroke(
            rect,
            cr,
            Stroke::new(1.0_f32, palette::with_alpha(tp.accent_secondary, 90)),
            StrokeKind::Inside,
        );
        p.galley(
            pos2(
                rect.center().x - galley.size().x * 0.5,
                rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            tp.accent_secondary,
        );
    }
}

fn render_kbd_chip(ui: &mut Ui, key_label: &str) {
    let tp = active_palette();
    ui_kit::kbd_chip(ui, &tp, key_label);
}

fn render_micro_badge(
    ui: &mut Ui,
    icon: Option<IconKind>,
    text: &str,
    color: Color32,
    elapsed: f32,
) {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), FontId::proportional(11.0), color);
    let ic_w = if icon.is_some() { 13.0 } else { 0.0 };
    let gap = if icon.is_some() { 5.0 } else { 0.0 };
    let (rect, _) = ui.allocate_exact_size(
        vec2((ic_w + gap + galley.size().x).ceil(), 18.0),
        Sense::hover(),
    );
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let mut x = rect.left();
        if let Some(kind) = icon {
            paint_icon(
                p,
                pos2(x + 6.0, rect.center().y),
                11.5,
                kind,
                color,
                elapsed,
            );
            x += ic_w + gap;
        }
        p.galley(
            pos2(x, rect.center().y - galley.size().y * 0.5),
            galley,
            color,
        );
    }
}

fn render_micro_dot(ui: &mut Ui) {
    let tp = active_palette();
    let (rect, _) = ui.allocate_exact_size(vec2(6.0, 18.0), Sense::hover());
    ui.painter()
        .circle_filled(rect.center(), 1.3, palette::with_alpha(tp.text_muted, 110));
}

fn render_bottom_link_pill(
    ui: &mut Ui,
    icon: IconKind,
    label: &str,
    accent: Color32,
    elapsed: f32,
) -> egui::Response {
    let tp = active_palette();
    let is_paper = matches!(
        tp.id,
        ThemeId::NeoCeladonEditorial
            | ThemeId::SunlitConservatory
            | ThemeId::WeaveLinenDay
            | ThemeId::WeaveIndigoNight
    );
    let galley = ui.painter().layout_no_wrap(
        label.to_string(),
        FontId::proportional(11.0),
        tp.text_secondary,
    );
    let pad_l = if is_paper { 4.0 } else { 8.0 };
    let pad_r = if is_paper { 5.0 } else { 9.0 };
    let w = (pad_l + 11.5 + 4.5 + galley.size().x + pad_r).ceil();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 20.0), Sense::click());
    let hovered = resp.hovered();
    if hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        if is_paper {
            // 03 天青 / 08 温室：去厚重圆角边框，纯宣纸文字+图标轻触热区
            if hovered {
                p.rect_filled(rect, CornerRadius::same(3), palette::with_alpha(accent, 22));
                p.line_segment(
                    [
                        pos2(rect.left() + 3.0, rect.bottom() - 1.0),
                        pos2(rect.right() - 3.0, rect.bottom() - 1.0),
                    ],
                    Stroke::new(1.0_f32, accent),
                );
            }
        } else {
            paint_themed_control_surface(
                p,
                rect,
                &tp,
                ControlRole::Standard,
                accent,
                false,
                hovered,
                if tp.use_chamfer { None } else { Some(7.0) },
            );
        }
        let txt_col = if hovered {
            if is_paper {
                accent
            } else {
                tp.text_primary
            }
        } else {
            tp.text_secondary
        };
        paint_icon(
            p,
            pos2(rect.left() + pad_l + 5.5, rect.center().y),
            11.0,
            icon,
            if hovered {
                accent
            } else {
                palette::with_alpha(accent, 195)
            },
            elapsed,
        );
        let draw_galley =
            ui.painter()
                .layout_no_wrap(label.to_string(), FontId::proportional(11.0), txt_col);
        p.galley(
            pos2(
                rect.left() + pad_l + 15.5,
                rect.center().y - draw_galley.size().y * 0.5,
            ),
            draw_galley,
            txt_col,
        );
    }
    resp
}

/// 01 玄曜棱镜品牌标志：手绘尖顶六边形翡翠棱镜标（纯矢量，零豆腐块风险）。
fn paint_emerald_prism_logo(painter: &egui::Painter, center: egui::Pos2, r: f32, color: Color32) {
    let mut hex = Vec::with_capacity(6);
    for i in 0..6 {
        let a = -std::f32::consts::FRAC_PI_2 + i as f32 * (std::f32::consts::TAU / 6.0);
        hex.push(pos2(center.x + a.cos() * r, center.y + a.sin() * r));
    }
    painter.add(Shape::convex_polygon(
        hex,
        palette::with_alpha(color, 34),
        Stroke::new(1.25_f32, color),
    ));
    let diamond = vec![
        pos2(center.x, center.y - r * 0.62),
        pos2(center.x + r * 0.44, center.y),
        pos2(center.x, center.y + r * 0.62),
        pos2(center.x - r * 0.44, center.y),
    ];
    painter.add(Shape::convex_polygon(
        diamond,
        palette::with_alpha(color, 195),
        Stroke::NONE,
    ));
}

/// 02 星穹灵动岛品牌四角星标（纯矢量交叉窄菱形）。
fn paint_four_star_vec(painter: &egui::Painter, center: egui::Pos2, r: f32, color: Color32) {
    let w = r * 0.28;
    let v_pts = vec![
        pos2(center.x, center.y - r),
        pos2(center.x + w, center.y),
        pos2(center.x, center.y + r),
        pos2(center.x - w, center.y),
    ];
    let h_pts = vec![
        pos2(center.x - r, center.y),
        pos2(center.x, center.y - w),
        pos2(center.x + r, center.y),
        pos2(center.x, center.y + w),
    ];
    painter.add(Shape::convex_polygon(v_pts, color, Stroke::NONE));
    painter.add(Shape::convex_polygon(h_pts, color, Stroke::NONE));
}

/// 09 星象仪轨 3px/6px 纯矢量空心香槟金菱形（替代任何高风险 Unicode 符号，100% 零豆腐块）。
fn paint_diamond_outline_vec(
    painter: &egui::Painter,
    center: egui::Pos2,
    r: f32,
    color: Color32,
    stroke_w: f32,
) {
    let pts = vec![
        pos2(center.x, center.y - r),
        pos2(center.x + r, center.y),
        pos2(center.x, center.y + r),
        pos2(center.x - r, center.y),
        pos2(center.x, center.y - r),
    ];
    painter.add(Shape::line(pts, Stroke::new(stroke_w, color)));
}

const TOPBAR_MIN_GAP: f32 = 10.0;
const THEME_CAPSULE_MAX_TEXT_W: f32 = 76.0;

/// 顶栏 4 档响应式密度（实测驱动，按 Wide → Medium → Compact → UltraCompact 自动降级）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TopBarDensity {
    Wide,
    Medium,
    Compact,
    UltraCompact,
}

impl TopBarDensity {
    const ALL: [TopBarDensity; 4] = [
        TopBarDensity::Wide,
        TopBarDensity::Medium,
        TopBarDensity::Compact,
        TopBarDensity::UltraCompact,
    ];

    #[inline]
    fn nav_compact(self) -> bool {
        matches!(self, TopBarDensity::Compact | TopBarDensity::UltraCompact)
    }

    #[inline]
    fn is_ultra_compact(self) -> bool {
        self == TopBarDensity::UltraCompact
    }

    #[inline]
    fn astral_right_spacing(self) -> f32 {
        if self.is_ultra_compact() {
            3.5
        } else {
            4.5
        }
    }
}

/// 顶栏三区（左品牌 / 中导航或灵动岛 / 右工具栏）纯几何隔离槽位。
#[derive(Debug, Clone, Copy, PartialEq)]
struct TopBarSlots {
    left: Rect,
    center: Rect,
    right: Rect,
}

/// 密度选择结果（含实测三区宽与最终分配槽位）。
#[derive(Debug, Clone, Copy, PartialEq)]
struct TopBarDensityChoice {
    density: TopBarDensity,
    left_w: f32,
    center_w: f32,
    right_w: f32,
    slots: TopBarSlots,
}

/// 纯几何三区槽位分配：
/// - `right` 严格右对齐；`left` 严格左对齐；
/// - `center` 在 `[left.right() + gap, right.left() - gap]` 安全通道内尝试相对 `bar` 视觉居中并 clamp；
/// - 保证零负宽、零溢出、`left.right() <= center.left()` 且（当 `bar` 足够容纳 `right + gap` 时）`center.right() + min_gap <= right.left()`。
fn compute_topbar_slots(
    bar: Rect,
    left_w: f32,
    center_w: f32,
    right_w: f32,
    min_gap: f32,
) -> TopBarSlots {
    let gap = min_gap.max(0.0);
    let total_w = bar.width().max(0.0);
    let top = bar.top();
    let bottom = bar.bottom();

    let right_w_clamped = right_w.max(0.0).min(total_w);
    let right_left = (bar.right() - right_w_clamped).max(bar.left());
    let right = Rect::from_min_max(pos2(right_left, top), pos2(bar.right(), bottom));

    let center_max_right = (right.left() - gap).max(bar.left());

    let left_w_req = left_w.max(0.0);
    let left_w_clamped = if left_w_req <= 0.0 {
        0.0
    } else {
        left_w_req.min((center_max_right - bar.left()).max(0.0))
    };
    let left_right = bar.left() + left_w_clamped;
    let left = Rect::from_min_max(pos2(bar.left(), top), pos2(left_right, bottom));

    let left_gap = if left_w_clamped > 0.0 { gap } else { 0.0 };
    let chan_left = (left.right() + left_gap).min(center_max_right);
    let chan_right = center_max_right;
    let chan_w = (chan_right - chan_left).max(0.0);

    let center_w_clamped = center_w.max(0.0).min(chan_w);
    let ideal_center_left = bar.center().x - center_w_clamped * 0.5;
    let max_center_left = (chan_right - center_w_clamped).max(chan_left);
    let center_left = ideal_center_left.clamp(chan_left, max_center_left);
    let center_right = (center_left + center_w_clamped).min(chan_right);
    let center = Rect::from_min_max(pos2(center_left, top), pos2(center_right, bottom));

    TopBarSlots {
        left,
        center,
        right,
    }
}

/// 逐档实测 `[Wide, Medium, Compact, UltraCompact]`，选出首个完全放得下的最舒展档位；
/// 若窗口极窄连 `UltraCompact` 也超出，则稳定回落至 `UltraCompact`（仍受 `compute_topbar_slots` 几何零穿透保护）。
fn select_topbar_density(
    bar: Rect,
    min_gap: f32,
    mut measure: impl FnMut(TopBarDensity) -> (f32, f32, f32),
) -> TopBarDensityChoice {
    let gap = min_gap.max(0.0);
    let mut fallback: Option<TopBarDensityChoice> = None;
    for density in TopBarDensity::ALL {
        let (left_w, center_w, right_w) = measure(density);
        let gap_count = if left_w > 0.0 { 2.0 } else { 1.0 };
        let needed = left_w + center_w + right_w + gap_count * gap;
        let slots = compute_topbar_slots(bar, left_w, center_w, right_w, gap);
        let choice = TopBarDensityChoice {
            density,
            left_w,
            center_w,
            right_w,
            slots,
        };
        if needed <= bar.width() + 0.5 {
            return choice;
        }
        fallback = Some(choice);
    }
    fallback.expect("TopBarDensity::ALL is non-empty")
}

struct AstralTopBarLabels {
    core_text: String,
    ion_label: &'static str,
    settings_label: &'static str,
}

fn build_astral_topbar_labels(
    density: TopBarDensity,
    online: bool,
    port: u16,
    last_latency_ms: Option<u64>,
    ion_mode: ion::IonWindowMode,
) -> AstralTopBarLabels {
    let nav_compact = density.nav_compact();
    let core_text = if online {
        match last_latency_ms {
            Some(ms) if !nav_compact => format!("{port} · {ms}MS"),
            Some(ms) => format!("{ms}ms"),
            None if !nav_compact => "ONLINE".to_string(),
            None => "在线".to_string(),
        }
    } else if !nav_compact {
        "OFFLINE".to_string()
    } else {
        "离线".to_string()
    };
    let ion_label = if density.is_ultra_compact() {
        ""
    } else {
        ion_mode.label()
    };
    let settings_label = match density {
        TopBarDensity::Wide | TopBarDensity::Medium => "设置",
        TopBarDensity::Compact | TopBarDensity::UltraCompact => "",
    };
    AstralTopBarLabels {
        core_text,
        ion_label,
        settings_label,
    }
}

fn measure_role_avatar_entry_width(ui: &Ui, role_name: &str, ultra_compact: bool) -> f32 {
    if ultra_compact || role_name.trim().is_empty() {
        return 30.0_f32;
    }
    let g = ui.painter().layout_no_wrap(
        role_name.to_string(),
        FontId::new(theme::scaled_px(12.5), theme::font_family_bold()),
        Color32::WHITE,
    );
    (3.0 + 24.0 + 6.0 + g.size().x + 10.0).ceil().min(138.0)
}

#[allow(dead_code)]
fn measure_version_chip_width(ui: &Ui, version: &str) -> f32 {
    let txt = format!("v{version}");
    let galley = ui.painter().layout_no_wrap(
        txt,
        FontId::proportional(theme::scaled_px(11.0)),
        Color32::WHITE,
    );
    (galley.size().x + 12.0).ceil()
}

fn measure_astral_micro_icon_btn_width(ui: &Ui, label: &str) -> f32 {
    if label.is_empty() {
        return 28.0_f32;
    }
    let galley = ui.painter().layout_no_wrap(
        label.to_string(),
        FontId::proportional(11.0),
        Color32::WHITE,
    );
    (8.0 + 13.0 + 5.0 + galley.size().x + 9.0).ceil()
}

// Reserve enough space to keep navigation targets still between latency polls.
fn island_core_width(ui: &Ui, theme: ThemeId, compact: bool, actual: f32) -> f32 {
    let width = if theme == ThemeId::IonTide {
        let sample = if compact { "8888ms" } else { "88888 · 8888MS" };
        actual.max(
            ui.painter()
                .layout_no_wrap(sample.into(), FontId::monospace(11.), Color32::WHITE)
                .size()
                .x,
        )
    } else {
        actual
    };
    (24. + width).ceil()
}

/// 实测方案 B 极简 3 域灵动岛顶栏三区真实宽度 `(left_avatar_w, island_center_w, right_4_anchors_w)`。
#[allow(clippy::too_many_arguments)]
fn measure_astral_topbar_zones(
    ui: &Ui,
    density: TopBarDensity,
    cur_theme: ThemeId,
    role_name: &str,
    active_domain: Option<PrimaryNavDomain>,
    online: bool,
    port: u16,
    last_latency_ms: Option<u64>,
    has_core_mismatch: bool,
    ion_mode: ion::IonWindowMode,
    _settings_active: bool,
) -> (f32, f32, f32) {
    let nav_compact = density.nav_compact();
    let ultra_compact = density.is_ultra_compact();
    let labels = build_astral_topbar_labels(density, online, port, last_latency_ms, ion_mode);

    let left_w = measure_role_avatar_entry_width(ui, role_name, ultra_compact);

    let pad_x = if nav_compact { 8.0_f32 } else { 12.0_f32 };
    let gap = if nav_compact { 4.0_f32 } else { 6.0_f32 };
    let mut item_count = 0usize;
    let mut inner_w = 0.0_f32;

    // 3 大直觉主域：工作台 / 记忆 / 工具
    for domain in PrimaryNavDomain::ALL {
        inner_w += measure_nav_pill_in_tray_width(
            ui,
            domain.label_zh(),
            active_domain == Some(domain),
            nav_compact,
        );
        item_count += 1;
    }

    // 右侧分隔线
    inner_w += 1.0;
    item_count += 1;

    // 岛内 Core 延迟呼吸点
    let core_g =
        ui.painter()
            .layout_no_wrap(labels.core_text, FontId::monospace(11.0), Color32::WHITE);
    inner_w += island_core_width(ui, cur_theme, nav_compact, core_g.size().x);
    item_count += 1;

    // G-059：版本不一致微角标
    if has_core_mismatch {
        inner_w += 54.0;
        item_count += 1;
    }

    let center_w =
        (pad_x * 2.0 + inner_w + gap * item_count.saturating_sub(1) as f32 + 4.0).ceil();

    // 右侧 4 锚：··· / 设置 / 主题胶囊 / ION 三态胶囊
    let right_gap = density.astral_right_spacing();
    let right_items = [
        measure_action_pill_width(ui, false, "···", false),
        measure_astral_micro_icon_btn_width(ui, labels.settings_label),
        measure_theme_capsule_width(ui, cur_theme, ultra_compact),
        measure_astral_micro_icon_btn_width(ui, labels.ion_label),
    ];

    let right_w = (right_items.iter().sum::<f32>()
        + right_gap * right_items.len().saturating_sub(1) as f32
        + 2.0)
        .ceil();

    (left_w, center_w, right_w)
}

fn paint_thin_vertical_sep(ui: &mut Ui, height: f32, color: Color32) {
    let (r, _) = ui.allocate_exact_size(vec2(1.0, height), Sense::hover());
    ui.painter().line_segment(
        [r.center_top(), r.center_bottom()],
        Stroke::new(1.0_f32, color),
    );
}

fn layout_theme_capsule_galley(
    ui: &Ui,
    label: &str,
    color: Color32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::single_section(
        label.to_string(),
        egui::TextFormat {
            font_id: FontId::proportional(theme::scaled_px(11.5)),
            color,
            ..Default::default()
        },
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(THEME_CAPSULE_MAX_TEXT_W);
    ui.painter().layout_job(job)
}

/// 精确测量顶栏右侧「当前主题胶囊」真实宽度（与 `render_theme_capsule_btn` 同源，受 `max_text_w = 76.0` 上限硬保护）。
fn measure_theme_capsule_width(ui: &Ui, cur_theme: ThemeId, ultra_compact: bool) -> f32 {
    if ultra_compact {
        return 28.0_f32;
    }
    let label = cur_theme.short_label_zh();
    if label.is_empty() {
        return 28.0_f32;
    }
    let g = layout_theme_capsule_galley(ui, label, Color32::WHITE);
    let text_w = g.size().x.min(THEME_CAPSULE_MAX_TEXT_W);
    (10.0 + 8.0 + 6.0 + text_w + 10.0).ceil()
}

/// 顶栏右侧精致「当前主题胶囊」：显示主题主色圆点 + 主题短名（左键开主题中心，右键快切肤）。
/// 强制施加 `max_text_w = 76.0` 截断上限（`ultra_compact` 下收为纯色点圆钮），绝不被长主题名撑破。
fn render_theme_capsule_btn(
    ui: &mut Ui,
    cur_theme: ThemeId,
    active: bool,
    ultra_compact: bool,
    astral_mode: bool,
) -> egui::Response {
    let tp = active_palette();
    let theme_pal = cur_theme.palette();
    let dot_col = theme_pal.accent_highlight;
    let label = if ultra_compact {
        ""
    } else {
        cur_theme.short_label_zh()
    };
    let galley = if !label.is_empty() {
        Some(layout_theme_capsule_galley(ui, label, tp.text_primary))
    } else {
        None
    };
    let w = if let Some(ref g) = galley {
        let text_w = g.size().x.min(THEME_CAPSULE_MAX_TEXT_W);
        (10.0 + 8.0 + 6.0 + text_w + 10.0).ceil()
    } else {
        28.0_f32
    };
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 26.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let radius = if astral_mode {
            13
        } else if tp.use_chamfer {
            4
        } else if tp.is_light {
            8
        } else {
            13
        };
        let fill = if active {
            palette::mix_color(
                tp.bg_elevated,
                tp.accent_primary,
                0.24,
                if astral_mode { 196 } else { 236 },
            )
        } else if resp.hovered() {
            palette::mix_color(
                tp.bg_elevated,
                dot_col,
                0.16,
                if astral_mode { 166 } else { 224 },
            )
        } else if astral_mode {
            palette::with_alpha(tp.bg_glass, 98)
        } else {
            palette::with_alpha(tp.bg_elevated, if tp.is_light { 224 } else { 192 })
        };
        let bd = if active {
            palette::with_alpha(tp.accent_primary, 215)
        } else if resp.hovered() {
            palette::with_alpha(dot_col, 190)
        } else {
            palette::with_alpha(tp.border_glass, if astral_mode { 104 } else { 155 })
        };
        p.rect_filled(rect, CornerRadius::same(radius), fill);
        p.rect_stroke(
            rect,
            CornerRadius::same(radius),
            Stroke::new(0.9_f32, bd),
            StrokeKind::Inside,
        );

        let dot_center = if galley.is_some() {
            pos2(rect.left() + 13.0, rect.center().y)
        } else {
            rect.center()
        };
        p.circle_filled(dot_center, 6.0, palette::with_alpha(dot_col, 56));
        p.circle_filled(dot_center, 3.8, dot_col);
        p.circle_stroke(
            dot_center,
            4.2,
            Stroke::new(0.8_f32, palette::with_alpha(tp.text_primary, 96)),
        );

        if let Some(g) = galley {
            let text_clip = Rect::from_min_max(
                pos2(rect.left() + 22.0, rect.top()),
                pos2((rect.right() - 6.0).max(rect.left() + 22.0), rect.bottom()),
            );
            p.with_clip_rect(text_clip).galley(
                pos2(rect.left() + 23.0, rect.center().y - g.size().y * 0.5),
                g,
                if active || resp.hovered() {
                    tp.text_primary
                } else {
                    tp.text_secondary
                },
            );
        }
    }
    resp
}

/// 02 星穹液璃右侧轻量半透微钮（融入星夜背景，悬停微亮）。
fn render_astral_micro_icon_btn(
    ui: &mut Ui,
    icon: IconKind,
    label: &str,
    accent: Color32,
    active: bool,
    elapsed: f32,
) -> egui::Response {
    let tp = active_palette();
    let has_lbl = !label.is_empty();
    let galley = if has_lbl {
        Some(ui.painter().layout_no_wrap(
            label.to_string(),
            FontId::proportional(11.0),
            tp.text_primary,
        ))
    } else {
        None
    };
    let w = if let Some(ref g) = galley {
        (8.0 + 13.0 + 5.0 + g.size().x + 9.0).ceil()
    } else {
        28.0_f32
    };
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 26.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let fill = if active {
            palette::mix_color(tp.bg_glass_strong, accent, 0.24, 178)
        } else if resp.hovered() {
            palette::mix_color(tp.bg_glass_strong, accent, 0.14, 152)
        } else {
            palette::with_alpha(tp.bg_glass, 92)
        };
        let bd = if active || resp.hovered() {
            palette::with_alpha(accent, 185)
        } else {
            palette::with_alpha(tp.border_glass, 92)
        };
        p.rect_filled(rect, CornerRadius::same(13), fill);
        p.rect_stroke(
            rect,
            CornerRadius::same(13),
            Stroke::new(0.85_f32, bd),
            StrokeKind::Inside,
        );
        let ic_col = if active || resp.hovered() {
            accent
        } else {
            tp.text_secondary
        };
        if let Some(g) = galley {
            paint_icon(
                p,
                pos2(rect.left() + 14.5, rect.center().y),
                12.5,
                icon,
                ic_col,
                elapsed,
            );
            p.galley(
                pos2(rect.left() + 25.0, rect.center().y - g.size().y * 0.5),
                g,
                if active || resp.hovered() {
                    tp.text_primary
                } else {
                    tp.text_secondary
                },
            );
        } else {
            paint_icon(p, rect.center(), 13.0, icon, ic_col, elapsed);
        }
    }
    resp
}

/// 01 玄曜棱镜底栏右下原图同款：斜线分段式负载指示条（`LOAD` + 16 段 45° 斜杠，末段点亮信号橙）。
fn render_obsidian_slanted_load_meter(ui: &mut Ui, ratio: f32, tp: &theme::ThemePalette) {
    let segs = 16usize;
    let active_segs = ((ratio.clamp(0.05, 1.0) * segs as f32).round() as usize).clamp(1, segs);
    let seg_w = 4.2_f32;
    let seg_gap = 2.6_f32;
    let skew = 3.2_f32;
    let meter_w = segs as f32 * (seg_w + seg_gap) + skew + 4.0;
    let (mr, _) = ui.allocate_exact_size(vec2(meter_w, 16.0), Sense::hover());
    let p = ui.painter();
    let y_top = mr.top() + 3.0;
    let y_bot = mr.bottom() - 3.0;
    let orange = tp.accent_warm;
    for i in 0..segs {
        let x0 = mr.left() + i as f32 * (seg_w + seg_gap);
        let pts = vec![
            pos2(x0 + skew, y_top),
            pos2(x0 + skew + seg_w, y_top),
            pos2(x0 + seg_w, y_bot),
            pos2(x0, y_bot),
        ];
        let col = if i < active_segs {
            if i + 3 >= active_segs {
                orange
            } else {
                palette::mix_color(tp.text_muted, tp.accent_primary, 0.35, 175)
            }
        } else {
            palette::with_alpha(tp.hairline, 88)
        };
        p.add(Shape::convex_polygon(pts, col, Stroke::NONE));
    }
    ui.label(
        RichText::new("LOAD")
            .font(FontId::monospace(11.0))
            .color(tp.text_muted),
    );
}

/// L2 双光轨内核诊断弹窗标题左侧：双平行四边形绯红斜杠徽标。
fn paint_dual_slash_badge(painter: &egui::Painter, rect: Rect, color: Color32) {
    let h = rect.height();
    let skew = h * 0.32;
    for i in 0..2 {
        let x = rect.left() + i as f32 * 9.5;
        let w = 5.4_f32;
        let pts = vec![
            pos2(x + skew, rect.top() + 1.0),
            pos2(x + skew + w, rect.top() + 1.0),
            pos2(x + w, rect.bottom() - 1.0),
            pos2(x, rect.bottom() - 1.0),
        ];
        painter.add(Shape::convex_polygon(pts, color, Stroke::NONE));
    }
}

/// 01 玄曜内核弹窗次行右侧 3 道微斜战术刻度纹。
fn paint_obsidian_tactical_ticks(painter: &egui::Painter, rect: Rect, color: Color32) {
    for i in 0..3 {
        let x = rect.left() + i as f32 * 8.0;
        let pts = vec![
            pos2(x + 4.0, rect.top() + 3.0),
            pos2(x + 8.0, rect.top() + 3.0),
            pos2(x + 4.0, rect.bottom() - 3.0),
            pos2(x, rect.bottom() - 3.0),
        ];
        painter.add(Shape::convex_polygon(pts, color, Stroke::NONE));
    }
}

/// 内核诊断弹窗底部主题变形操作按钮（在 01 玄曜下呈 45° 斜切战术按键，重启 Core 为绯红实心高亮）。
fn render_kernel_modal_action_btn(
    ui: &mut Ui,
    label: &str,
    icon: Option<IconKind>,
    size: Vec2,
    role: ControlRole,
    accent: Color32,
    elapsed: f32,
) -> egui::Response {
    let tp = active_palette();
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let is_danger = role == ControlRole::DangerCta;
        let is_primary = role == ControlRole::PrimaryCta;
        if is_danger && tp.id == ThemeId::ObsidianPrism && !tp.is_light {
            // 01 玄曜压轴斜切实心高亮重启键（全面走 tp.seal_red 与 theme::contrast_on，零硬编码）
            let cut = 8.0_f32;
            let fill = if resp.hovered() {
                tp.seal_red
            } else {
                palette::shift_rgb(tp.seal_red, -22, -16, -12, 255)
            };
            let mut st = soul_gfx::SdfSurfaceStyle::from_theme(
                &tp,
                None,
                Some(fill),
                Some(accent),
                None,
                true,
                None,
            );
            st.shape = soul_gfx::ClipShape::Chamfer45 {
                corners: [cut, 2.0, cut, 2.0],
            };
            st.border_color = palette::shift_rgb(tp.seal_red, 28, 36, 42, 255);
            st.border_width = 1.1;
            st.dual_rail_glow = if resp.hovered() { 0.45 } else { 0.25 };
            st.shadow_blur = 0.0;
            st.shadow_color = Color32::TRANSPARENT;
            st.refraction_strength = 0.0;
            st.blur_layer = soul_gfx::BlurSourceLayer::None;
            soul_gfx::paint_sdf_surface(p, rect, &st);
        } else {
            paint_themed_control_surface(
                p,
                rect,
                &tp,
                role,
                accent,
                is_primary || is_danger,
                resp.hovered(),
                None,
            );
        }

        let txt_col = if is_danger && tp.id == ThemeId::ObsidianPrism && !tp.is_light {
            let fill = if resp.hovered() {
                tp.seal_red
            } else {
                palette::shift_rgb(tp.seal_red, -22, -16, -12, 255)
            };
            theme::contrast_on(fill)
        } else if (is_primary || is_danger) && tp.is_light {
            accent
        } else if is_primary || is_danger || resp.hovered() {
            tp.text_primary
        } else {
            tp.text_secondary
        };
        let font = if is_primary || is_danger {
            FontId::new(12.5, theme::bold_family_for(ui.ctx()))
        } else {
            FontId::proportional(12.5)
        };
        let galley = p.layout_no_wrap(label.to_string(), font, txt_col);
        let ic_w = if icon.is_some() { 14.0 } else { 0.0 };
        let gap = if icon.is_some() { 6.0 } else { 0.0 };
        let content_w = ic_w + gap + galley.size().x;
        let mut cx = rect.center().x - content_w * 0.5;
        if let Some(kind) = icon {
            paint_icon(
                p,
                pos2(cx + 6.5, rect.center().y),
                13.0,
                kind,
                txt_col,
                elapsed,
            );
            cx += ic_w + gap;
        }
        p.galley(
            pos2(cx, rect.center().y - galley.size().y * 0.5),
            galley,
            txt_col,
        );
    }
    resp
}

impl AgentSoulApp {
    fn tick_automated_visual_verify(&mut self, ctx: &egui::Context) {
        use std::sync::OnceLock;
        static VERIFY_DIR: OnceLock<Option<PathBuf>> = OnceLock::new();
        let Some(out_dir) = VERIFY_DIR
            .get_or_init(|| {
                std::env::var("AGENT_SOUL_VERIFY_SCREENSHOTS_DIR")
                    .ok()
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .map(PathBuf::from)
            })
            .as_ref()
        else {
            return;
        };

        const SHOTS: &[(&str, WorkspaceTab, ThemeId, bool)] = &[
            (
                "ion-onboarding.png",
                WorkspaceTab::Chat,
                ThemeId::IonTide,
                false,
            ),
            ("ion-chat.png", WorkspaceTab::Chat, ThemeId::IonTide, false),
            (
                "ion-stage.png",
                WorkspaceTab::Stage,
                ThemeId::IonTide,
                false,
            ),
            (
                "ion-memory.png",
                WorkspaceTab::Echo,
                ThemeId::IonTide,
                false,
            ),
            (
                "ion-themes.png",
                WorkspaceTab::Settings,
                ThemeId::IonTide,
                false,
            ),
            (
                "00_chat_01_obsidian.png",
                WorkspaceTab::Chat,
                ThemeId::ObsidianPrism,
                false,
            ),
            (
                "01_chat_02_astral.png",
                WorkspaceTab::Chat,
                ThemeId::SpatialAstralStudy,
                false,
            ),
            (
                "02_chat_03_celadon.png",
                WorkspaceTab::Chat,
                ThemeId::NeoCeladonEditorial,
                false,
            ),
            (
                "03_chat_04_abyssal.png",
                WorkspaceTab::Chat,
                ThemeId::AbyssalBiolume,
                false,
            ),
            (
                "04_stage_04_abyssal.png",
                WorkspaceTab::Stage,
                ThemeId::AbyssalBiolume,
                false,
            ),
            (
                "05_stage_01_obsidian.png",
                WorkspaceTab::Stage,
                ThemeId::ObsidianPrism,
                false,
            ),
            (
                "06_stage_02_astral.png",
                WorkspaceTab::Stage,
                ThemeId::SpatialAstralStudy,
                false,
            ),
            (
                "07_stage_03_celadon.png",
                WorkspaceTab::Stage,
                ThemeId::NeoCeladonEditorial,
                false,
            ),
            (
                "08_stage_08_sunlit.png",
                WorkspaceTab::Stage,
                ThemeId::SunlitConservatory,
                false,
            ),
            (
                "09_stage_09_astrolabe.png",
                WorkspaceTab::Stage,
                ThemeId::AstrolabeLattice,
                false,
            ),
            (
                "10_stage_10_golden_dusk.png",
                WorkspaceTab::Stage,
                ThemeId::GoldenDuskStudy,
                false,
            ),
            (
                "11_modal_01_kernel_diag.png",
                WorkspaceTab::Stage,
                ThemeId::ObsidianPrism,
                true,
            ),
            (
                "12_team_01_obsidian.png",
                WorkspaceTab::Team,
                ThemeId::ObsidianPrism,
                false,
            ),
            (
                "13_cognition_02_astral.png",
                WorkspaceTab::Cognitive,
                ThemeId::SpatialAstralStudy,
                false,
            ),
            (
                "14_memory_09_astrolabe.png",
                WorkspaceTab::Echo,
                ThemeId::AstrolabeLattice,
                false,
            ),
            (
                "15_settings_01_obsidian.png",
                WorkspaceTab::Settings,
                ThemeId::ObsidianPrism,
                false,
            ),
        ];

        let shots = if std::env::var_os("AGENT_SOUL_VERIFY_ION_ONLY").is_some() {
            &SHOTS[..5]
        } else {
            SHOTS
        };
        let state_id = Id::new("as_v24_auto_visual_verify_step");
        let (mut idx, mut wait_frames, mut requested): (usize, u32, bool) =
            ctx.data(|d| d.get_temp(state_id)).unwrap_or((0, 0, false));

        // 消费上一帧 OpenGL 读回的真实硬件帧缓冲图像
        let captured_img = ctx.input(|i| {
            for ev in &i.events {
                if let egui::Event::Screenshot { image, .. } = ev {
                    return Some(Arc::clone(image));
                }
            }
            None
        });

        if let Some(img) = captured_img {
            if let Some((fname, _, _, _)) = shots.get(idx) {
                let _ = std::fs::create_dir_all(out_dir);
                let w = img.width() as u32;
                let h = img.height() as u32;
                let mut raw = Vec::with_capacity((w * h * 4) as usize);
                for px in &img.pixels {
                    let [r, g, b, a] = px.to_srgba_unmultiplied();
                    raw.extend_from_slice(&[r, g, b, a]);
                }
                if let Some(rgba) = image::RgbaImage::from_raw(w, h, raw) {
                    let _ = rgba.save(out_dir.join(fname));
                }
            }
            idx += 1;
            wait_frames = 0;
            requested = false;
        }

        let Some(&(filename, target_tab, target_theme, open_kernel_modal)) = shots.get(idx) else {
            self.allow_close = true;
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        };

        if wait_frames == 0 {
            self.settings.wizard_open = false;
            self.setup_wizard_auto_prompted = true;
            self.setup_wizard.open = false;
            if filename == "ion-onboarding.png" {
                self.setup_wizard
                    .open_at(SetupWizardStep::Theme, target_theme);
            }
            self.palette_state.open = false;
            self.focused_dim = None;
            self.kernel_diag_open = false;
            self.live2d_layer_dock_expanded = false;
            if active_theme() != target_theme {
                self.apply_and_persist_theme(ctx, target_theme);
            }
            self.live2d_state.theme_transition = 1.0;
            self.tab = target_tab;
            self.spring_pool.snap("tab_enter_t", 1.0);
            self.hero_morph.active = false;
            self.live2d_state.hero_morph_overlay_active = false;
            if target_tab == WorkspaceTab::Settings {
                self.settings.sub_tab = if target_theme == ThemeId::IonTide {
                    SettingsSubTab::ThemeCenter
                } else {
                    SettingsSubTab::ModelAndCore
                };
            }
            if target_tab == WorkspaceTab::Echo && target_theme == ThemeId::IonTide {
                self.memory_view_tab = MemoryViewTab::Echo;
                self.tide_memory_hub_overview = false;
                let review = std::env::var_os("AGENT_SOUL_VERIFY_PULSE_REVIEW").is_some();
                self.panels.echo_sub_tab = if review { EchoSubTab::Hmm } else { EchoSubTab::Observatory };
                if !review {
                    if let Ok(query) = std::env::var("AGENT_SOUL_VERIFY_ECHO_QUERY") {
                        if !query.trim().is_empty() {
                            self.panels.echo_v3.recall_query = query.clone();
                            self.panels.echo_v3.recall_busy = true;
                            self.api
                                .run_echo_v3_recall(query, "auto".into(), "adaptive".into());
                        }
                    }
                }
            }
        }
        // 对于 L2 双光轨内核诊断弹窗抓屏：先让底图舞台稳渲 4 帧，第 5 帧再 bump L2 epoch 弹出弹窗，确保景深快照清晰真实
        if open_kernel_modal && wait_frames == 5 {
            self.open_kernel_diagnostics();
        }

        wait_frames += 1;
        let ready_frames = if target_theme == ThemeId::IonTide {
            90
        } else {
            14
        };
        let mut ready = wait_frames >= ready_frames;
        if target_tab == WorkspaceTab::Echo && self.panels.echo_v3.recall_busy && wait_frames < 600
        {
            ready = false;
        }
        if ready && !requested {
            requested = true;
            ctx.send_viewport_cmd(ViewportCommand::Screenshot(egui::UserData::default()));
        }

        ctx.data_mut(|d| d.insert_temp(state_id, (idx, wait_frames, requested)));
        ctx.request_repaint();
    }
}

/// 按当前主题将对应的 `.microrig` / `.avloop` 或零白边高定舞台主立绘装载进 `StageController`。
/// 纯白极简低功耗模式下物理禁止加载并立即卸载当前演员释放显存。
fn sync_stage_controller_for_theme(
    stage_ctrl: &mut stage::StageController,
    locator: &ui_assets::V22AssetLocator,
    theme: ThemeId,
) {
    if theme::is_low_power_lite_mode() {
        stage_ctrl.clear_actor();
        return;
    }
    let slug = theme.as_str();
    let roots = locator.collect_stage_roots_for_theme(theme);
    // 1. 优先尝试主题专属 `.microrig` 分层微动、`.avloop` 透明循环视频或 `.soulrig` 多层骨骼活体
    for root in &roots {
        for cand in [
            root.join("microrig").join(format!("{slug}.microrig")),
            root.join(format!("{slug}.microrig")),
            root.join("avloop").join(format!("{slug}.avloop")),
            root.join("avloop").join(format!("{slug}.avloop.mp4")),
            root.join("soulrig").join(format!("{slug}.soulrig")),
            root.join(format!("{slug}.soulrig")),
        ] {
            if cand.exists() && stage_ctrl.load_from_path(&cand).is_ok() {
                return;
            }
        }
    }
    // 2. 装载七曜专属零白边高定立绘（04 为正版蓝发鲸尾美少女，其余 6 套为正版长卷发专属姿态立绘）
    if let Some((mascot_path, _)) = locator.resolve_theme_stage_mascot(theme) {
        if stage_ctrl.load_from_path(&mascot_path).is_ok() {
            return;
        }
    }
    let _ = stage_ctrl.load_for_theme_slug(slug, &roots);
}

fn open_local_url_in_browser(raw_url: &str) -> Result<(), String> {
    let safe_url = validate_target_url(raw_url)?;
    launch_browser_url(&safe_url)
}

/// 打开外部发布页链接（仅允许合法 `https://` 或 `http://` URL，禁止控制字符与命令注入）。
fn open_external_url_in_browser(raw_url: &str) -> Result<(), String> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("无效的外部链接".into());
    }
    let parsed = url::Url::parse(trimmed).map_err(|e| format!("URL 解析失败: {e}"))?;
    if !matches!(parsed.scheme(), "https" | "http") {
        return Err(format!(
            "仅允许 http/https 链接（拒绝 {}）",
            parsed.scheme()
        ));
    }
    launch_browser_url(parsed.as_str())
}

fn launch_browser_url(safe_url: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        Command::new("rundll32.exe")
            .args(["url.dll,FileProtocolHandler", safe_url])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        Command::new("xdg-open")
            .arg(safe_url)
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

fn render_toast_pill(ui: &mut Ui, icon: IconKind, text: &str, color: Color32, elapsed: f32) {
    let tp = active_palette();
    let max_pill_w = 240.0_f32;
    let max_text_w = (max_pill_w - 35.0).max(80.0);
    let mut display_text = text.to_string();
    let mut truncated = false;
    let mut galley = ui.painter().layout_no_wrap(
        display_text.clone(),
        FontId::proportional(11.0),
        tp.text_primary,
    );
    if galley.size().x > max_text_w {
        let chars: Vec<char> = text.chars().collect();
        let mut lo = 0usize;
        let mut hi = chars.len();
        while lo < hi {
            let mid = (lo + hi + 1) / 2;
            let cand: String = chars[..mid].iter().collect::<String>() + "…";
            let g = ui
                .painter()
                .layout_no_wrap(cand, FontId::proportional(11.0), tp.text_primary);
            if g.size().x <= max_text_w {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        display_text = chars[..lo].iter().collect::<String>() + "…";
        truncated = true;
        galley =
            ui.painter()
                .layout_no_wrap(display_text, FontId::proportional(11.0), tp.text_primary);
    }
    let w = (8.0 + 12.0 + 5.0 + galley.size().x + 10.0)
        .ceil()
        .min(max_pill_w);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 20.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        let p = ui.painter().with_clip_rect(rect);
        p.rect_filled(
            rect,
            CornerRadius::same(10),
            palette::mix_color(tp.bg_card, color, 0.16, 228),
        );
        p.rect_stroke(
            rect,
            CornerRadius::same(10),
            Stroke::new(1.0_f32, palette::with_alpha(color, 130)),
            StrokeKind::Inside,
        );
        paint_icon(
            &p,
            pos2(rect.left() + 13.0, rect.center().y),
            11.5,
            icon,
            color,
            elapsed,
        );
        p.galley(
            pos2(rect.left() + 24.0, rect.center().y - galley.size().y * 0.5),
            galley,
            tp.text_primary,
        );
    }
    if truncated {
        resp.on_hover_text(text);
    }
}

/// 对指标值做 UTF-8 安全截断，用于长值展示与悬停全文提示（绝不在多字节中文处 panic）。
fn summarize_metric_value_for_row(value: &str, max_chars: usize) -> (String, bool) {
    let total = value.chars().count();
    if total <= max_chars {
        (value.to_string(), false)
    } else {
        let head: String = value.chars().take(max_chars).collect();
        (format!("{head}… (共 {total} 字，悬停查看完整内容)"), true)
    }
}

fn render_drawer_metric_row(
    ui: &mut Ui,
    row_idx: usize,
    label: &str,
    value: &str,
    sub: Option<&str>,
    value_color: Color32,
    accent: Color32,
) {
    let tp = active_palette();
    let is_alt = row_idx % 2 == 1;
    let fill = if is_alt {
        palette::mix_color(tp.bg_card, accent, 0.055, 206)
    } else {
        palette::with_alpha(tp.bg_input, 188)
    };
    let border = if is_alt {
        palette::mix_color(tp.border_glass, accent, 0.20, 108)
    } else {
        palette::with_alpha(tp.border_glass, 96)
    };
    let outer_w = ui.available_width().max(180.0);
    let inner_w = (outer_w - 22.0).max(160.0);
    let val_chars = value.chars().count();
    let is_long_value = val_chars > 26 || value.contains('\n');
    let (display_val, truncated) = summarize_metric_value_for_row(value, 240);

    Frame::NONE
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(11, 8))
        .show(ui, |ui| {
            ui.set_min_width(inner_w);
            ui.set_max_width(inner_w);
            ui.horizontal(|ui| {
                ui.set_max_width(inner_w);
                // 左侧极细发光极光短柱
                let (bar_r, _) = ui.allocate_exact_size(vec2(3.0, 14.0), Sense::hover());
                ui.painter().rect_filled(
                    bar_r.expand2(vec2(1.2, 1.0)),
                    CornerRadius::same(3),
                    palette::with_alpha(accent, 42),
                );
                ui.painter().rect_filled(
                    bar_r,
                    CornerRadius::same(2),
                    palette::with_alpha(accent, if is_alt { 215 } else { 155 }),
                );
                ui.add(
                    egui::Label::new(RichText::new(label).size(11.0).color(tp.text_secondary))
                        .truncate(),
                );
                if !is_long_value {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let resp = ui.add(
                            egui::Label::new(crate::ui_kit::bold_text(value, 12.5, value_color))
                                .truncate(),
                        );
                        if val_chars > 14 {
                            resp.on_hover_text(value);
                        }
                    });
                }
            });
            if is_long_value {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.set_max_width(inner_w);
                    ui.add_space(9.0);
                    let wrap_w = (inner_w - 12.0).max(120.0);
                    ui.vertical(|ui| {
                        ui.set_max_width(wrap_w);
                        let resp = ui.add(
                            egui::Label::new(crate::ui_kit::bold_text(
                                &display_val,
                                12.0,
                                value_color,
                            ))
                            .wrap(),
                        );
                        if truncated || val_chars > 40 {
                            let tooltip: String = value.chars().take(1600).collect();
                            resp.on_hover_text(tooltip);
                        }
                    });
                });
            }
            if let Some(note) = sub.filter(|s| !s.trim().is_empty()) {
                ui.add_space(3.0);
                ui.horizontal(|ui| {
                    ui.set_max_width(inner_w);
                    ui.add_space(9.0);
                    ui.vertical(|ui| {
                        ui.set_max_width((inner_w - 12.0).max(120.0));
                        ui.add(
                            egui::Label::new(RichText::new(note).size(11.0).color(tp.text_muted))
                                .wrap(),
                        );
                    });
                });
            }
        });
}

fn dimension_icon(dim: GalaxyDimension) -> IconKind {
    match dim {
        GalaxyDimension::Echo => IconKind::SearchEcho,
        GalaxyDimension::Vital => IconKind::VitalPulse,
        GalaxyDimension::Capability => IconKind::PluginCube,
        GalaxyDimension::Archive => IconKind::InkLedger,
        GalaxyDimension::Ops => IconKind::DualCoreShield,
        GalaxyDimension::Events => IconKind::FederationMesh,
    }
}

fn dimension_summary_hint(dim: GalaxyDimension) -> &'static str {
    match dim {
        GalaxyDimension::Echo => "ECHO 图记忆与 Rust 会话检索层",
        GalaxyDimension::Vital => "体征水位与多宿主控制通道监测",
        GalaxyDimension::Capability => "微内核热插拔能力与工具总线",
        GalaxyDimension::Archive => "手账归档、记忆镜像与灵境状态",
        GalaxyDimension::Ops => "Core 运行时运维、双核看护与加速",
        GalaxyDimension::Events => "跨平台联邦星图与实时事件流",
    }
}

fn compute_layer_health(
    online: bool,
    layer: Option<&StatusLayer>,
) -> (f32, String, &'static str, Color32) {
    if !online {
        return (
            0.0,
            "离线".to_string(),
            "Core 未连接",
            crate::theme::active_palette().semantic_err,
        );
    }
    let Some(l) = layer else {
        return (
            0.0,
            "待同步".to_string(),
            "等待 /api/status",
            active_palette().text_muted,
        );
    };

    let lvl = l.level.as_deref().unwrap_or("ok");
    let non_na_ratio = if l.items.is_empty() {
        1.0_f32
    } else {
        let valid = l.items.iter().filter(|it| !it.na).count();
        valid as f32 / l.items.len() as f32
    };

    match lvl {
        "error" => (
            (0.28 * non_na_ratio).max(0.18),
            "异常".to_string(),
            "存在异常告警",
            crate::theme::active_palette().semantic_err,
        ),
        "warn" => (
            (0.68 * (0.5 + 0.5 * non_na_ratio)).clamp(0.45, 0.78),
            format!("{}%", (68.0 * (0.5 + 0.5 * non_na_ratio)).round() as u32),
            "轻度告警",
            crate::theme::active_palette().semantic_warn,
        ),
        _ => {
            let score = (0.70 + 0.30 * non_na_ratio).clamp(0.70, 1.0);
            (
                score,
                format!("{}%", (score * 100.0).round() as u32),
                "运行健康",
                crate::theme::active_palette().semantic_ok,
            )
        }
    }
}

fn format_uptime(sec: u64) -> String {
    if sec < 60 {
        format!("{sec} 秒")
    } else if sec < 3600 {
        format!("{} 分 {} 秒", sec / 60, sec % 60)
    } else {
        format!("{} 小时 {} 分", sec / 3600, (sec % 3600) / 60)
    }
}

#[cfg(windows)]
fn attach_parent_console_if_needed() {
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::System::Console::{
        AttachConsole, GetStdHandle, ATTACH_PARENT_PROCESS, STD_OUTPUT_HANDLE,
    };
    unsafe {
        let h = GetStdHandle(STD_OUTPUT_HANDLE);
        if h.is_null() || h == INVALID_HANDLE_VALUE {
            let _ = AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}

fn main() {
    let cfg = match LaunchConfig::from_args_and_env() {
        Ok(c) => c,
        Err(e) => {
            #[cfg(windows)]
            attach_parent_console_if_needed();
            eprintln!("{{\"ok\":false,\"error\":{}}}", serde_json::json!(e));
            std::process::exit(2);
        }
    };

    // 无头自检模式（不弹窗口，直接打印 JSON 并退出）
    if cfg.self_check {
        #[cfg(windows)]
        attach_parent_console_if_needed();
        let report = self_check::run_self_check(&cfg);
        let json = serde_json::to_string_pretty(&report)
            .unwrap_or_else(|_| "{\"ok\":false,\"error\":\"serialize\"}".to_string());
        let _ = std::io::Write::write_all(
            &mut std::io::stdout(),
            format!(
                "{json}
"
            )
            .as_bytes(),
        );
        let _ = std::io::Write::flush(&mut std::io::stdout());
        std::process::exit(if report.ok { 0 } else { 1 });
    }

    // Win32 单实例锁：若已有同会话主窗口在运行，已将其唤起至前台，此处静默退出
    let _instance_guard = match SingleInstanceGuard::acquire(cfg.self_check) {
        SingleInstanceOutcome::Acquired(guard) => guard,
        SingleInstanceOutcome::AlreadyRunning { .. } => {
            return;
        }
    };

    let api = match ApiHub::new_with_app_root(
        cfg.base_url.clone(),
        cfg.token.clone(),
        cfg.app_root.clone(),
    ) {
        Ok(a) => a,
        Err(e) => {
            #[cfg(windows)]
            attach_parent_console_if_needed();
            eprintln!("初始化 HTTP 客户端失败: {e}");
            std::process::exit(3);
        }
    };

    // 自动发现：先探活已有 Core，若在线则无感接管不抢端口；若离线且允许自启，后台无黑窗拉起并绑定 JobObject
    let initial_health_online = api.probe_health_blocking(700).is_some();
    api.set_initial_health_online(initial_health_online);
    let lifecycle = if initial_health_online {
        CoreLifecycle::attached_existing()
    } else if cfg.auto_start_core {
        CoreLifecycle::spawn_managed(&cfg)
    } else {
        CoreLifecycle::offline("已禁用自动拉起 (--no-autostart)")
    };

    let inspecting =
        std::env::var("AGENT_SOUL_VERIFY_SCREENSHOTS_DIR").is_ok_and(|s| !s.trim().is_empty());
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(format!("AgentSoul v{APP_VERSION}"))
        .with_inner_size(Vec2::new(1360.0, 860.0))
        .with_min_inner_size(Vec2::new(960.0, 620.0))
        .with_resizable(true)
        .with_decorations(false)
        .with_transparent(false);
    if inspecting {
        viewport = viewport
            .with_active(false)
            .with_taskbar(false)
            .with_position(egui::pos2(-4096., 0.));
        if let Some((w, h)) = std::env::var("AGENT_SOUL_VERIFY_SIZE")
            .ok()
            .and_then(|size| {
                let (a, b) = size.split_once('x')?;
                Some((a.parse::<u32>().ok()?, b.parse::<u32>().ok()?))
            })
        {
            viewport = viewport
                .with_inner_size(vec2(w.clamp(960, 2560) as f32, h.clamp(620, 1440) as f32));
        }
    }
    if let Some(icon) = load_runtime_app_icon(cfg.app_root.as_deref()) {
        viewport = viewport.with_icon(icon);
    }

    let options = eframe::NativeOptions {
        viewport,
        multisampling: 4,
        stencil_buffer: 8,
        vsync: true,
        ..Default::default()
    };

    let hotkey_service = GlobalHotkeyService::start(cfg.self_check || inspecting);
    let tray_icon = SystemTrayIcon::start(cfg.self_check || inspecting);
    let restart_after_exit = Arc::new(AtomicBool::new(false));
    let relaunch_cfg = cfg.clone();

    let restart_flag = Arc::clone(&restart_after_exit);
    let run_res = eframe::run_native(
        "AgentSoulNative",
        options,
        Box::new(move |cc| {
            Ok(Box::new(AgentSoulApp::new(
                cc,
                cfg,
                api,
                lifecycle,
                hotkey_service,
                tray_icon,
                restart_flag,
            )))
        }),
    );
    drop(_instance_guard);
    if restart_after_exit.load(Ordering::SeqCst) {
        if let Err(e) = spawn_relaunch_self(&relaunch_cfg) {
            #[cfg(windows)]
            attach_parent_console_if_needed();
            eprintln!("重启 AgentSoul 失败: {e}");
            std::process::exit(5);
        }
    }
    if let Err(e) = run_res {
        #[cfg(windows)]
        attach_parent_console_if_needed();
        eprintln!("启动原生 GPU 窗口失败: {e}");
        std::process::exit(4);
    }
}

/// Wave 9 P1-21：解析受控的社区主题本地目录（`<dataDir>/themes/<themeId>` 或 `<appRoot>/themes/<themeId>`），
/// 严格要求 `theme_id` 通过安全 slug 校验，绝不接受路径穿越。
pub(crate) fn resolve_controlled_theme_dir(
    prefs_dir: &std::path::Path,
    app_root: Option<&std::path::Path>,
    theme_id: &str,
) -> Option<PathBuf> {
    if !theme_runtime_v11::is_valid_theme_id(theme_id) {
        return None;
    }
    let primary = prefs_dir.join("themes").join(theme_id);
    if primary.is_dir() {
        return Some(primary);
    }
    if let Some(root) = app_root {
        let secondary = root.join("themes").join(theme_id);
        if secondary.is_dir() {
            return Some(secondary);
        }
    }
    None
}

/// Wave 9 P1-21：从当前主题受控目录解析并收集全部已声明的合法 SVG 图标覆盖。
pub(crate) fn collect_theme_icon_svgs_from_dir(
    runtime: &mut theme_runtime_v11::DynamicThemeRuntime,
    theme_dir: Option<&std::path::Path>,
) -> std::collections::HashMap<ui_kit::IconKind, String> {
    let mut out = std::collections::HashMap::new();
    for kind in ui_kit::IconKind::ALL {
        if let Some(svg) = runtime.resolve_icon_svg_from_dir(kind, theme_dir) {
            out.insert(kind, svg);
        }
    }
    out
}

/// Wave 9 P1-17：计算主题 Home 场景纹理缓存 key。
/// 优先使用 `asset_digest`，缺失时退回文件 `len + mtime_ns` 指纹，确保同 ID 同路径替换插画必然失效重解码。
pub(crate) fn compute_scene_texture_cache_key(
    theme_id: &str,
    asset_digest: Option<&str>,
    scene_path: &std::path::Path,
) -> String {
    let clean_digest = asset_digest.map(str::trim).filter(|s| !s.is_empty());
    let fs_fp = std::fs::metadata(scene_path)
        .map(|m| {
            let mtime_ns = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            format!("fs:{}:{}", m.len(), mtime_ns)
        })
        .unwrap_or_else(|_| "fs:0:0".to_string());
    match clean_digest {
        Some(dig) => format!("{}::{}::{}::{}", theme_id, dig, fs_fp, scene_path.display()),
        None => format!("{}::{}::{}", theme_id, fs_fp, scene_path.display()),
    }
}

/// Wave 9 P1-21：安全加载受控主题目录内的 `sceneSlots.home.asset` 图像纹理（上限 24 MiB）。
fn load_theme_scene_texture(
    ctx: &egui::Context,
    theme_id: &str,
    scene_path: &std::path::Path,
    cache_key: String,
) -> Option<(String, egui::TextureHandle, [usize; 2])> {
    const MAX_SCENE_IMAGE_BYTES: u64 = 24 * 1024 * 1024;
    let meta = std::fs::metadata(scene_path).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_SCENE_IMAGE_BYTES {
        return None;
    }
    let img = image::open(scene_path).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 || w > 8192 || h > 8192 {
        return None;
    }
    let size = [w as usize, h as usize];
    let color_img = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
    let handle = ctx.load_texture(
        format!("theme_scene_home_{theme_id}_{}", cache_key.len()),
        color_img,
        egui::TextureOptions::LINEAR,
    );
    Some((cache_key, handle, size))
}

/// Wave 9 P1-16：判定目录条目或快照是否显式标记未通过安全审核（`auditOk == false`）。
pub(crate) fn catalog_entry_audit_rejected(raw_entry: &serde_json::Value) -> bool {
    raw_entry.get("auditOk") == Some(&serde_json::Value::Bool(false))
        || raw_entry.pointer("/audit/ok") == Some(&serde_json::Value::Bool(false))
        || raw_entry.pointer("/snapshot/auditOk") == Some(&serde_json::Value::Bool(false))
        || raw_entry.pointer("/snapshot/audit/ok") == Some(&serde_json::Value::Bool(false))
}

/// Wave 9 P1-19：仅当远程主题真正提交应用成功时才清空预览撤销快照；
/// 审核被拒或应用失败时完整保留快照，确保后续 `RevertPreview` 仍可无损还原进入预览前的显式覆盖。
pub(crate) fn finalize_preview_snapshot_after_remote_activate(
    preview_snapshot: &mut Option<models::ExplicitUserThemeOverrides>,
    committed: bool,
) {
    if committed {
        *preview_snapshot = None;
    }
}

/// Wave 9 P1-16 & P2-12：严格仅从 `/api/themes` 目录条目的真实嵌套 `entry.snapshot` 提取经审核 `ThemeSnapshotRemoteDto`。
/// 强制校验三者 ID 完全一致：`theme_id == dto.active_theme_id == dto.manifest["id"]`，
/// 且条目未标记 `auditOk == false`、具备有效 `manifest` 对象与非空摘要；任一不满足直接返回 `None`！
pub(crate) fn extract_snapshot_dto_from_catalog_entry(
    theme_id: &str,
    raw_entry: &serde_json::Value,
) -> Option<theme_runtime_v11::ThemeSnapshotRemoteDto> {
    let expected_id = theme_id.trim();
    if expected_id.is_empty() || catalog_entry_audit_rejected(raw_entry) {
        return None;
    }
    let snap_val = raw_entry.get("snapshot").filter(|v| v.is_object())?;
    let dto = serde_json::from_value::<theme_runtime_v11::ThemeSnapshotRemoteDto>(snap_val.clone())
        .ok()?;
    if !dto.manifest.is_object() {
        return None;
    }
    // P2-12：严格核验 snapshot.activeThemeId 与 snapshot.manifest.id 均与目录条目 theme_id 完全一致，绝不静默补写
    if dto.active_theme_id.trim() != expected_id {
        return None;
    }
    let manifest_id = dto
        .manifest
        .get("id")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    if manifest_id != expected_id {
        return None;
    }
    let has_digest = dto.digest.as_deref().is_some_and(|s| !s.trim().is_empty())
        || dto
            .manifest_digest
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty());
    if !has_digest {
        return None;
    }
    Some(dto)
}

/// Source controlled Tide R2 runtime snapshot. Its only font hint is the local user-owned
/// `AGENT_SOUL_DISPLAY_FONT` path. No font bytes or third-party artwork ship with the app.
fn tide_r2_local_snapshot() -> theme_runtime_v11::ThemeSnapshotRemoteDto {
    theme_runtime_v11::ThemeSnapshotRemoteDto {
        schema: Some("agentsoul.theme-snapshot/v1".to_string()),
        // Local builtin snapshots do not participate in the Core remote revision counter.
        revision: 0,
        digest: Some("builtin:tide-r2-v1".to_string()),
        manifest_digest: None,
        asset_digest: None,
        active_theme_id: "tide-r2".to_string(),
        manifest: serde_json::json!({
            "id": "tide-r2",
            "schema": "agentsoul.theme/v1.1",
            "name": "潮汐来信 · Tide R2",
            "colorScheme": "light",
            "tokens": {
                "surface": { "canvas": "#F3F7FD", "card": "#FBFDFF", "input": "#EAF0FA" },
                "text": { "primary": "#0B1E46", "secondary": "#234170", "muted": "#3D5B88" },
                "accent": { "primary": "#14566C", "secondary": "#2E5F83" }
            },
            "surface": {
                "style": "liquid-glass",
                "radiusPx": 16.0,
                "glassBlurPx": 12.0,
                "borderWidthPx": 1.0,
                "doubleRimInsetPx": 1.25,
                "noiseAmount": 0.008,
                "floatingIsland": true
            },
            "typography": {
                "scale": 1.0,
                "localFontHints": [{
                    "role": "display",
                    "envVar": "AGENT_SOUL_DISPLAY_FONT",
                    "fallbackStack": ["system-ui", "sans-serif"],
                    "licenseNotice": "用户自行提供的本地展示字体，不随应用分发。",
                    "commercialAllowed": false
                }]
            },
            "motion": { "defaultMode": "full", "reducedMotionMode": "reduced" }
        }),
        overrides: None,
        updated_at: None,
    }
}

/// Wave 9 P1-19：根据「显式用户覆盖」+「远端可空 overrides」+「目标主题 manifest 默认值」合成最终渲染覆写。
/// 彻底不读取上一主题的 `active_theme_overrides()`，确保未指定字段严格按目标主题 manifest 生效，绝不跨主题污染。
pub(crate) fn resolve_theme_switch_overrides(
    explicit: &models::ExplicitUserThemeOverrides,
    remote_ov: Option<&theme_runtime_v11::ThemeOverridesRemoteDto>,
    manifest_font_scale: f32,
    manifest_motion: theme::MotionMode,
) -> ThemeOverrides {
    let base = explicit.resolve_for_manifest(manifest_font_scale, manifest_motion);
    if let Some(rov) = remote_ov {
        rov.into_local_overrides(&base)
    } else {
        base
    }
}

/// Wave 10 P1 #18：构造发往 Core `PUT /api/live2d/config` 的标准 patch（含 `expectedRevision` 与交互/功耗全字段）。
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_live2d_config_patch(
    pixel_click_through: bool,
    fullscreen_policy: pet_hit_mask::FullscreenPolicy,
    power_tier: pet_hit_mask::PowerTier,
    idle_sleep_sec: u64,
    vram_budget_mb: u32,
    texture_quality: pet_hit_mask::TextureQuality,
    boss_key_hidden: bool,
    expected_revision: Option<u64>,
) -> serde_json::Value {
    let tier_str = match power_tier {
        pet_hit_mask::PowerTier::Flagship60 => "flagship_60",
        pet_hit_mask::PowerTier::Balanced30 => "balanced_30",
        pet_hit_mask::PowerTier::Eco15 => "eco_15",
    };
    let policy_str = match fullscreen_policy {
        pet_hit_mask::FullscreenPolicy::AutoHide => "auto_hide",
        pet_hit_mask::FullscreenPolicy::DndBubbleOnly => "dnd_bubble_only",
        pet_hit_mask::FullscreenPolicy::KeepVisible => "keep_visible",
    };
    let quality_str = match texture_quality {
        pet_hit_mask::TextureQuality::High => "high",
        pet_hit_mask::TextureQuality::Medium => "medium",
        pet_hit_mask::TextureQuality::Low => "low",
    };
    let mut obj = serde_json::Map::new();
    if let Some(rev) = expected_revision.filter(|&r| r > 0) {
        obj.insert("expectedRevision".to_string(), serde_json::json!(rev));
    }
    obj.insert(
        "interaction".to_string(),
        serde_json::json!({
            "pixelClickThrough": pixel_click_through,
            "fullscreenAutoHide": fullscreen_policy == pet_hit_mask::FullscreenPolicy::AutoHide,
            "fullscreenPolicy": policy_str,
            "bossKeyEnabled": !boss_key_hidden,
        }),
    );
    obj.insert(
        "power".to_string(),
        serde_json::json!({
            "tier": tier_str,
            "idleSleepSec": idle_sleep_sec.clamp(5, 600),
            "vramBudgetMb": vram_budget_mb.clamp(64, 1024),
            "textureQuality": quality_str,
        }),
    );
    serde_json::Value::Object(obj)
}

/// Wave 10 P1 #18：将 Core `GET/PUT /api/live2d/config` 返回的 DTO 同步写入本地桌宠调度与显存预算引擎。
#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_remote_live2d_config_to_engines(
    cfg: &models::Live2dPetConfigDto,
    pet_config_revision: &mut u64,
    pet_pixel_passthrough_enabled: &mut bool,
    pet_fullscreen_policy: &mut pet_hit_mask::FullscreenPolicy,
    pet_idle_sleep_sec: &mut u64,
    pet_power: &mut pet_hit_mask::PetPowerScheduler,
    pet_vram: &mut pet_hit_mask::PetVramBudgeter,
    pet_vram_last_note: &mut Option<String>,
) -> bool {
    if cfg.revision > 0 && cfg.revision < *pet_config_revision {
        return false;
    }
    if cfg.revision > 0 {
        *pet_config_revision = cfg.revision;
    }
    if let Some(pct) = cfg.interaction.pixel_click_through {
        *pet_pixel_passthrough_enabled = pct;
    }
    if let Some(ref pol) = cfg.interaction.fullscreen_policy {
        let parsed = match pol.trim() {
            "dnd_bubble_only" => pet_hit_mask::FullscreenPolicy::DndBubbleOnly,
            "keep_visible" => pet_hit_mask::FullscreenPolicy::KeepVisible,
            _ => pet_hit_mask::FullscreenPolicy::AutoHide,
        };
        *pet_fullscreen_policy = parsed;
        pet_power.set_fullscreen_policy(parsed);
    } else if let Some(auto_hide) = cfg.interaction.fullscreen_auto_hide {
        let parsed = if auto_hide {
            pet_hit_mask::FullscreenPolicy::AutoHide
        } else {
            pet_hit_mask::FullscreenPolicy::KeepVisible
        };
        *pet_fullscreen_policy = parsed;
        pet_power.set_fullscreen_policy(parsed);
    }
    if let Some(ref tier) = cfg.power.tier {
        let parsed = match tier.trim() {
            "flagship_60" => pet_hit_mask::PowerTier::Flagship60,
            "eco_15" => pet_hit_mask::PowerTier::Eco15,
            _ => pet_hit_mask::PowerTier::Balanced30,
        };
        pet_power.set_tier(parsed);
    }
    if let Some(sec) = cfg.power.idle_sleep_sec {
        let clamped = sec.clamp(5, 600);
        *pet_idle_sleep_sec = clamped;
        pet_power.set_idle_sleep_ms(clamped.saturating_mul(1000));
    }
    if let Some(ref q) = cfg.power.texture_quality {
        let parsed = match q.trim().to_ascii_lowercase().as_str() {
            "medium" | "half" => pet_hit_mask::TextureQuality::Medium,
            "low" | "quarter" => pet_hit_mask::TextureQuality::Low,
            _ => pet_hit_mask::TextureQuality::High,
        };
        pet_vram.set_quality(parsed);
    }
    if let Some(mb) = cfg.power.vram_budget_mb {
        pet_vram.set_budget_mb(mb);
        let rep = pet_vram.enforce_budget();
        *pet_vram_last_note = rep.degradation_reasons.last().cloned();
    }
    true
}

#[cfg(test)]
mod v25_modal_guard_tests {
    use super::*;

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
        // 1. 隐藏到托盘且无悬浮桌宠：进入 >= 1000ms 零能耗休眠档
        let tray_sleep = compute_idle_repaint_interval_ms(RepaintBudgetInput {
            hidden_or_minimized: true,
            online: true,
            ..Default::default()
        });
        assert!(tray_sleep.is_some_and(|ms| ms >= 1000));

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

/// Core 与桌面端严格 SemVer 对比关系。
#[derive(Debug, Clone, PartialEq, Eq)]
enum CoreVersionRelation {
    /// Core 版本严格旧于桌面端（需提示平滑重启 Core 升级）。
    CoreOlder(String),
    /// Core 版本严格新于桌面端（提示检查桌面端更新，绝不允许降级 Core）。
    CoreNewer(String),
}

/// 基于严格 SemVer 分类 Core 与桌面端版本关系（相等或空串返回 `None`）。
fn classify_core_version_relation(core_raw: &str, app_raw: &str) -> Option<CoreVersionRelation> {
    let core_norm = core_raw.trim().trim_start_matches(['v', 'V']).trim();
    let app_norm = app_raw.trim().trim_start_matches(['v', 'V']).trim();
    if core_norm.is_empty() || app_norm.is_empty() {
        return None;
    }
    match config::compare_semver(core_norm, app_norm) {
        std::cmp::Ordering::Equal => None,
        std::cmp::Ordering::Less => Some(CoreVersionRelation::CoreOlder(core_norm.to_string())),
        std::cmp::Ordering::Greater => Some(CoreVersionRelation::CoreNewer(core_norm.to_string())),
    }
}

/// 计算全站对称悬空液璃剧场内容矩形（居中平衡最大宽度 1180px，全宽原样返回）。
fn compute_theater_content_rect(avail: Rect, centered: bool) -> Rect {
    const THEATER_MAX_WIDTH: f32 = 1180.0;
    if !centered || avail.width() <= THEATER_MAX_WIDTH + 24.0 {
        return avail;
    }
    let pad_x = (avail.width() - THEATER_MAX_WIDTH) * 0.5;
    Rect::from_min_max(
        pos2(avail.left() + pad_x, avail.top()),
        pos2(avail.right() - pad_x, avail.bottom()),
    )
}

/// P3R 左侧 `68px` 换魂色环安全区与全站 `1180px` 居中剧场对称计算：
/// - 居中模式且视口足够宽：直接以真视口中心居中，左右自然避让 `68px`，中心零偏移；
/// - 居中模式但中等视口：左右对称扣除 `68px` 安全区后再居中，彻底消除旧版单边扣除导致的向右偏 34px；
/// - 铺满全宽模式：仅左侧预留 `68px` 避让色环。
fn compute_p3r_safe_theater_rect(avail: Rect, centered: bool, reserve_left_dock: bool) -> Rect {
    const LEFT_DOCK_SAFE_PX: f32 = 68.0;
    if !reserve_left_dock {
        return compute_theater_content_rect(avail, centered);
    }
    if centered {
        let ideal = compute_theater_content_rect(avail, true);
        if ideal.left() >= avail.left() + LEFT_DOCK_SAFE_PX {
            return ideal;
        }
        let sym = Rect::from_min_max(
            pos2(avail.left() + LEFT_DOCK_SAFE_PX, avail.top()),
            pos2(
                (avail.right() - LEFT_DOCK_SAFE_PX).max(avail.left() + LEFT_DOCK_SAFE_PX + 120.0),
                avail.bottom(),
            ),
        );
        compute_theater_content_rect(sym, true)
    } else {
        Rect::from_min_max(
            pos2(avail.left() + LEFT_DOCK_SAFE_PX, avail.top()),
            avail.max,
        )
    }
}

/// 纯赏壁纸模式按 `Esc` 恢复辅助函数（返回 `true` 表示本次消费了 Esc 并已退出纯赏模式）。
fn handle_pure_wallpaper_escape(pure_mode: &mut bool, esc_pressed: bool) -> bool {
    if *pure_mode && esc_pressed {
        *pure_mode = false;
        true
    } else {
        false
    }
}

/// 解析当前 P3R 激活角色与画风（攻 = `AllOut/_s2`，立 = `Portrait/_s1`）。
fn resolve_p3r_cast_and_style(
    cast_id: Option<&str>,
    slug: Option<&str>,
    fallback_style: ui_assets::P3rWallpaperStyle,
) -> (String, ui_assets::P3rWallpaperStyle) {
    let slug_low = slug.unwrap_or("").trim().to_ascii_lowercase();
    let style = if slug_low.ends_with("_s1") || slug_low.ends_with("-s1") {
        ui_assets::P3rWallpaperStyle::Portrait
    } else if slug_low.ends_with("_s2") || slug_low.ends_with("-s2") {
        ui_assets::P3rWallpaperStyle::AllOut
    } else {
        fallback_style
    };
    let cast = cast_id
        .and_then(theme::normalize_p3r_cast_id)
        .or_else(|| {
            let prefix = slug_low.split(['_', '-']).next().unwrap_or("");
            theme::normalize_p3r_cast_id(prefix)
        })
        .unwrap_or("deepseek")
        .to_string();
    (cast, style)
}

/// 为指定 01-09 角色与画风解析规范壁纸 slug（优先匹配已发现目录，无本地图时回退规范 slug）。
#[cfg(test)]
fn resolve_p3r_target_slug(
    catalog: &P3rWallpaperCatalog,
    norm_cast: &str,
    style: ui_assets::P3rWallpaperStyle,
) -> String {
    let matches_char = |e: &ui_assets::P3rWallpaperEntry| -> bool {
        e.character_id.eq_ignore_ascii_case(norm_cast)
            || (norm_cast == "gpt" && e.character_id.eq_ignore_ascii_case("chatgpt"))
            || theme::normalize_p3r_cast_id(e.character_id) == Some(norm_cast)
    };
    if let Some(found) = catalog
        .entries()
        .iter()
        .find(|e| matches_char(e) && e.style == style)
        .or_else(|| catalog.entries().iter().find(|e| matches_char(e)))
    {
        return found.slug.clone();
    }
    let char_slug = if norm_cast == "gpt" {
        "chatgpt"
    } else {
        norm_cast
    };
    format!("{}_{}", char_slug, style.slug_suffix())
}

/// 动态托盘悬停 Tooltip 格式化（纯简体中文、零 Emoji/豆腐块）。
fn format_tray_tooltip(
    online: bool,
    latency_ms: Option<u64>,
    sleeping_in_tray: bool,
    available_update_ver: Option<&str>,
) -> String {
    if let Some(ver) = available_update_ver
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return format!("AgentSoul v{APP_VERSION} · 发现新版本 v{ver}");
    }
    if !online {
        return format!("AgentSoul v{APP_VERSION} · 连接中");
    }
    if sleeping_in_tray {
        if let Some(ms) = latency_ms {
            format!("AgentSoul v{APP_VERSION} · 后台待命 (延迟 {ms}ms)")
        } else {
            format!("AgentSoul v{APP_VERSION} · 后台待命")
        }
    } else if let Some(ms) = latency_ms {
        format!("AgentSoul v{APP_VERSION} · 在线 (延迟 {ms}ms)")
    } else {
        format!("AgentSoul v{APP_VERSION} · 在线")
    }
}

/// 分级动态帧率门控输入快照（纯数据，便于跨工况单元测试锁定节能回归）。
#[derive(Debug, Clone, Copy, Default)]
struct RepaintBudgetInput {
    hidden_or_minimized: bool,
    low_power_lite_mode: bool,
    wallpaper_mounted: bool,
    floating_companion_open: bool,
    floating_active_60fps: bool,
    focused: bool,
    motion_mode: theme::MotionMode,
    springs_or_morph_active: bool,
    is_stage_tab: bool,
    chat_rig_visible: bool,
    active_rig_motion: bool,
    speaking: bool,
    voice_playing: bool,
    online: bool,
    update_downloading: bool,
    auto_check_pending: bool,
    toast_active: bool,
}

/// Hidden and legacy power paths retain coarse millisecond budgets. Normal foreground cadence is owned by `FrameScheduler`.
fn compute_idle_repaint_interval_ms(i: RepaintBudgetInput) -> Option<u64> {
    // 0. 纯白极简低功耗模式：彻底消灭空闲高频 60fps/30fps 重绘！
    //    最小化/隐藏托盘时完全事件驱动（返回 None），前台空闲仅保留 >= 2000ms 极低频心跳。
    if i.low_power_lite_mode {
        if i.hidden_or_minimized {
            if !i.online || i.update_downloading {
                return Some(2500);
            }
            return None;
        }
        if i.speaking || i.voice_playing {
            return Some(120);
        }
        if !i.online || i.update_downloading {
            return Some(1000);
        }
        if i.toast_active || i.auto_check_pending {
            return Some(1500);
        }
        return Some(if i.focused { 2000 } else { 3000 });
    }

    if i.hidden_or_minimized {
        if i.floating_companion_open {
            return None;
        }
        return Some(5000);
    }

    if i.springs_or_morph_active && i.motion_mode != theme::MotionMode::Off {
        return Some(7);
    }

    // 动态壁纸挂载态（未遮挡进入主循环时）：稳定 30fps/12.5fps/1fps 丝滑驱动，杜绝失焦跌成 1~4fps 幻灯片
    if i.wallpaper_mounted {
        return match i.motion_mode {
            theme::MotionMode::Full | theme::MotionMode::Reduced => Some(7),
            theme::MotionMode::Off => None,
        };
    }

    let rig_surface = i.is_stage_tab || i.chat_rig_visible;
    if i.floating_active_60fps && i.motion_mode != theme::MotionMode::Off {
        return Some(7);
    }

    if i.focused {
        if rig_surface {
            if i.motion_mode == theme::MotionMode::Off {
                if i.speaking || i.voice_playing {
                    return Some(7);
                }
                return None;
            }
            if i.active_rig_motion {
                return Some(7);
            }
            return None;
        }
        if i.floating_companion_open && i.motion_mode != theme::MotionMode::Off {
            return Some(7);
        }
        if i.speaking || i.voice_playing {
            return Some(7);
        }
        if !i.online || i.update_downloading {
            return Some(400);
        }
        if i.auto_check_pending || i.toast_active {
            return Some(1000);
        }
        return None;
    }

    // 窗口失焦降频节电档
    if i.speaking || i.voice_playing {
        return Some(7);
    }
    if i.floating_companion_open && i.motion_mode != theme::MotionMode::Off {
        return Some(7);
    }
    if rig_surface && i.active_rig_motion && i.motion_mode != theme::MotionMode::Off {
        return Some(7);
    }
    if !i.online || i.update_downloading {
        return Some(800);
    }
    None
}

#[cfg(test)]
pub(crate) fn compute_floating_repaint_interval_us(
    hovered: bool,
    hud_animating: bool,
    quick_chat_open: bool,
    show_all_motions: bool,
    rig_active: bool,
    voice_energy: f32,
    has_whisper: bool,
    passthrough: bool,
) -> u64 {
    if hovered
        || hud_animating
        || quick_chat_open
        || show_all_motions
        || rig_active
        || voice_energy > 0.02
        || has_whisper
    {
        frame_scheduler::TARGET_FRAME_PERIOD.as_micros() as u64
    } else if passthrough {
        120_000
    } else {
        0
    }
}

#[cfg(test)]
mod topbar_layout_tests {
    use super::*;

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
    use super::*;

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

/// 桌面端独占主题 ID 判定（Web Core 未必注册，禁止参与 Core 同步或充当 Core `paletteThemeId`）。
pub(crate) fn is_desktop_only_theme_id(raw_id: &str) -> bool {
    matches!(
        raw_id.trim().to_ascii_lowercase().as_str(),
        "tide-letter-r2" | "tide-r2"
    )
}

/// 过滤发往 Core `POST /api/themes/active` 的 overrides 中 Core 不认识的桌面端独占 `paletteThemeId`。
/// 返回 `true` 表示确实清理了字段。
pub(crate) fn sanitize_overrides_for_core_sync(
    overrides: &mut models::ThemeOverridesRemoteDto,
) -> bool {
    let invalid_palette = overrides
        .palette_theme_id
        .as_deref()
        .is_some_and(is_desktop_only_theme_id);
    if invalid_palette {
        overrides.palette_theme_id = None;
        true
    } else {
        false
    }
}

/// 判定 Core `POST /api/themes/active` 错误是否属于永久客户端错误（绝不重试、绝不拉取目录）。
pub(crate) fn is_permanent_theme_sync_error(status_code: u16, error_msg: Option<&str>) -> bool {
    if matches!(status_code, 400 | 404 | 422) {
        return true;
    }
    error_msg.is_some_and(|raw| {
        let lower = raw.to_ascii_lowercase();
        raw.contains("不存在") || lower.contains("not found") || lower.contains("invalid")
    })
}

/// 临时冲突（409）/ 网络 / 5xx 错误的指数退避曲线：2s -> 5s -> 15s，最多重试 3 次。
pub(crate) fn theme_sync_retry_backoff(retry_count: u8) -> Option<Duration> {
    match retry_count {
        0 => Some(Duration::from_secs(2)),
        1 => Some(Duration::from_secs(5)),
        2 => Some(Duration::from_secs(15)),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CoreThemeSyncFailureDecision {
    /// 永久客户端错误：立即清除 pending intent（并在色板相关时清除无效 paletteThemeId），绝不重试。
    DropPermanent { purge_palette: bool },
    /// 临时错误：在退避间隔后重试（1..=3）。
    RetryAfter {
        next_retry_count: u8,
        delay: Duration,
    },
    /// 已达 3 次退避重试上限：放弃并清除 pending intent。
    GiveUpExhausted,
}

pub(crate) fn decide_core_theme_sync_failure(
    status_code: u16,
    conflict: bool,
    error_msg: Option<&str>,
    current_retry_count: u8,
) -> CoreThemeSyncFailureDecision {
    if !conflict && is_permanent_theme_sync_error(status_code, error_msg) {
        let purge_palette = status_code == 404
            || status_code == 400
            || status_code == 422
            || error_msg.is_some_and(|m| {
                let l = m.to_ascii_lowercase();
                m.contains("色板") || l.contains("palette")
            });
        return CoreThemeSyncFailureDecision::DropPermanent { purge_palette };
    }
    match theme_sync_retry_backoff(current_retry_count) {
        Some(delay) => CoreThemeSyncFailureDecision::RetryAfter {
            next_retry_count: current_retry_count.saturating_add(1),
            delay,
        },
        None => CoreThemeSyncFailureDecision::GiveUpExhausted,
    }
}

/// 无框窗口边缘 6px 隐形缩放热区（仅在非最大化时生效，通过 `ViewportCommand::BeginResize` 交给系统原生缩放）。
fn render_frameless_resize_handles(ctx: &egui::Context) {
    if ctx.input(|i| i.viewport().maximized.unwrap_or(false)) || ctx.is_using_pointer() {
        return;
    }
    let screen = ctx.screen_rect();
    if screen.width() < 200.0 || screen.height() < 200.0 {
        return;
    }
    let (hover_pos, primary_pressed) =
        ctx.input(|i| (i.pointer.hover_pos(), i.pointer.primary_pressed()));
    let Some(p) = hover_pos else {
        return;
    };
    const EDGE: f32 = 6.0;
    let left = p.x <= screen.left() + EDGE;
    let right = p.x >= screen.right() - EDGE;
    let top = p.y <= screen.top() + EDGE;
    let bottom = p.y >= screen.bottom() - EDGE;
    let hit = match (left, right, top, bottom) {
        (true, false, true, false) => Some((egui::ResizeDirection::NorthWest, CursorIcon::ResizeNwSe)),
        (false, true, true, false) => Some((egui::ResizeDirection::NorthEast, CursorIcon::ResizeNeSw)),
        (true, false, false, true) => Some((egui::ResizeDirection::SouthWest, CursorIcon::ResizeNeSw)),
        (false, true, false, true) => Some((egui::ResizeDirection::SouthEast, CursorIcon::ResizeNwSe)),
        (true, false, false, false) => Some((egui::ResizeDirection::West, CursorIcon::ResizeHorizontal)),
        (false, true, false, false) => Some((egui::ResizeDirection::East, CursorIcon::ResizeHorizontal)),
        (false, false, true, false) => Some((egui::ResizeDirection::North, CursorIcon::ResizeVertical)),
        (false, false, false, true) => Some((egui::ResizeDirection::South, CursorIcon::ResizeVertical)),
        _ => None,
    };
    if let Some((dir, cursor)) = hit {
        ctx.set_cursor_icon(cursor);
        if primary_pressed {
            ctx.send_viewport_cmd(ViewportCommand::BeginResize(dir));
        }
    }
}

/// 经典顶栏右上角无框窗口控制按钮（`- □ ×`）。
/// 严格遵循 JOUSKA `G-056`：纯指针点击响应，绝不获取键盘焦点，防止方向键+回车误触关闭。
fn render_classic_window_controls(ui: &mut Ui, ctx: &egui::Context, tp: &theme::ThemePalette) {
    ui.spacing_mut().item_spacing.x = 2.0;
    let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
    let btn_size = vec2(28.0, 24.0);
    let cr = CornerRadius::same(if tp.use_chamfer { 3 } else { 6 });

    // 从右到左布局：× -> □ -> -
    // 1. 关闭 ×
    let (close_r, close_resp) = ui.allocate_exact_size(btn_size, Sense::click());
    if close_resp.hovered() {
        ctx.set_cursor_icon(CursorIcon::PointingHand);
        ui.painter()
            .rect_filled(close_r, cr, palette::with_alpha(tp.semantic_err, 215));
    }
    let close_col = if close_resp.hovered() {
        Color32::WHITE
    } else {
        tp.text_secondary
    };
    let cc = close_r.center();
    let d = 4.2_f32;
    ui.painter().line_segment(
        [pos2(cc.x - d, cc.y - d), pos2(cc.x + d, cc.y + d)],
        Stroke::new(1.3_f32, close_col),
    );
    ui.painter().line_segment(
        [pos2(cc.x + d, cc.y - d), pos2(cc.x - d, cc.y + d)],
        Stroke::new(1.3_f32, close_col),
    );
    if close_resp
        .on_hover_text("关闭窗口")
        .clicked_by(egui::PointerButton::Primary)
    {
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }

    // 2. 最大化 / 还原 □
    let (max_r, max_resp) = ui.allocate_exact_size(btn_size, Sense::click());
    if max_resp.hovered() {
        ctx.set_cursor_icon(CursorIcon::PointingHand);
        ui.painter()
            .rect_filled(max_r, cr, palette::with_alpha(tp.text_primary, 24));
    }
    let max_col = if max_resp.hovered() {
        tp.text_primary
    } else {
        tp.text_secondary
    };
    let mc = max_r.center();
    if is_max {
        let front = Rect::from_center_size(pos2(mc.x - 1.2, mc.y + 1.2), vec2(7.5, 7.5));
        ui.painter().rect_stroke(
            front,
            CornerRadius::same(1),
            Stroke::new(1.2_f32, max_col),
            StrokeKind::Inside,
        );
        ui.painter().line_segment(
            [
                pos2(front.left() + 2.0, front.top() - 2.2),
                pos2(front.right() + 2.2, front.top() - 2.2),
            ],
            Stroke::new(1.1_f32, max_col),
        );
        ui.painter().line_segment(
            [
                pos2(front.right() + 2.2, front.top() - 2.2),
                pos2(front.right() + 2.2, front.bottom() - 2.0),
            ],
            Stroke::new(1.1_f32, max_col),
        );
    } else {
        let box_r = Rect::from_center_size(mc, vec2(8.6, 8.6));
        ui.painter().rect_stroke(
            box_r,
            CornerRadius::same(1),
            Stroke::new(1.2_f32, max_col),
            StrokeKind::Inside,
        );
    }
    if max_resp
        .on_hover_text(if is_max { "还原窗口" } else { "最大化窗口" })
        .clicked_by(egui::PointerButton::Primary)
    {
        ctx.send_viewport_cmd(ViewportCommand::Maximized(!is_max));
    }

    // 3. 最小化 -
    let (min_r, min_resp) = ui.allocate_exact_size(btn_size, Sense::click());
    if min_resp.hovered() {
        ctx.set_cursor_icon(CursorIcon::PointingHand);
        ui.painter()
            .rect_filled(min_r, cr, palette::with_alpha(tp.text_primary, 24));
    }
    let min_col = if min_resp.hovered() {
        tp.text_primary
    } else {
        tp.text_secondary
    };
    let nc = min_r.center();
    ui.painter().line_segment(
        [pos2(nc.x - 4.8, nc.y + 0.5), pos2(nc.x + 4.8, nc.y + 0.5)],
        Stroke::new(1.3_f32, min_col),
    );
    if min_resp
        .on_hover_text("最小化窗口")
        .clicked_by(egui::PointerButton::Primary)
    {
        ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
    }
}

#[cfg(test)]
mod p0_theme_sync_state_machine_tests {
    use super::*;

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

/// 计算 P3R 悬浮换魂色环的水平停靠坐标：
/// - 无左侧 248px 蓝图侧边栏时停靠屏幕左缘 `8.0`；
/// - 存在左侧 248px 蓝图侧边栏（记忆档案 / 系统校准手册）时停靠屏幕右缘，确保零遮挡。
pub(crate) fn p3r_soul_dock_pos_x(screen: Rect, has_left_arc_sidebar: bool) -> f32 {
    if has_left_arc_sidebar {
        (screen.right() - 52.0).max(256.0)
    } else {
        8.0
    }
}

/// 渲染 TideArc 记忆子页（3D 记忆星图 / 认知与情绪 / 既视感 / 日记等）顶部固定 36px 通栏返回条。
/// 严禁使用 `ui.horizontal_centered`，以固定高度 `allocate_ui_with_layout` 保证下方 >92% 视口留给子页正文。
pub(crate) fn render_tide_memory_subpage_topbar(
    ui: &mut Ui,
    tp: &theme::ThemePalette,
    current_label: &str,
    elapsed: f32,
) -> bool {
    let mut back_clicked = false;
    let bar_w = ui.available_width().max(240.0);
    Frame::NONE
        .fill(palette::with_alpha(tp.surface_1, 236))
        .stroke(Stroke::new(
            1.0_f32,
            palette::with_alpha(tp.hairline, 155),
        ))
        .corner_radius(CornerRadius::same(2))
        .inner_margin(Margin::symmetric(10, 4))
        .show(ui, |ui| {
            ui.allocate_ui_with_layout(
                vec2((bar_w - 20.0).max(120.0), 28.0),
                Layout::left_to_right(Align::Center),
                |ui| {
                    let (arrow_r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                    let c = arrow_r.center();
                    ui.painter().add(Shape::line(
                        vec![
                            pos2(c.x + 2.6, c.y - 4.2),
                            pos2(c.x - 2.4, c.y),
                            pos2(c.x + 2.6, c.y + 4.2),
                        ],
                        Stroke::new(1.5_f32, tp.accent_primary),
                    ));
                    if action_pill_button(
                        ui,
                        None,
                        "返回记忆中枢",
                        tp.accent_primary,
                        false,
                        elapsed,
                    )
                    .clicked()
                    {
                        back_clicked = true;
                    }
                    ui.label(RichText::new("·").size(12.5).color(tp.text_muted));
                    ui.label(ui_kit::bold_text(current_label, 12.5, tp.text_primary));
                },
            );
        });
    back_clicked
}
