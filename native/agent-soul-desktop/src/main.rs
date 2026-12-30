#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![recursion_limit = "256"]

#[cfg(windows)]
#[used]
#[no_mangle]
pub static NvOptimusEnablement: u32 = 0x00000001;
#[cfg(windows)]
#[used]
#[no_mangle]
pub static AmdPowerXpressRequestHighPerformance: i32 = 1;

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
mod ion_oneshot;
mod ui_preset;
mod ui_preset_data;
use ui_preset::UiPreset;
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
mod app_background;
mod workspace;
// Powertools 设计稿融合：Onyx Token + 嵌入遥测 + 仪表盘浮窗
mod onyx;
mod powertools;
mod app;
#[allow(unused_imports)]
pub(crate) use app::chrome_widgets::*;
#[allow(unused_imports)]
pub(crate) use app::stage_helpers::*;
#[allow(unused_imports)]
pub(crate) use app::topbar_layout::*;
#[allow(unused_imports)]
pub(crate) use app::viewport_math::*;

pub(crate) use api::{ApiEvent, ApiExtEvent, ApiHub, EchoSurface};
pub(crate) use chat_panel::{
    render_chat_panel_with_companion, ChatCompanionContext, ChatEntry, ChatPanelState,
    WorkspaceCrossNav,
};
pub(crate) use command_palette::CommandPaletteState;
pub(crate) use config::{load_runtime_app_icon, validate_target_url, LaunchConfig, APP_VERSION};
pub(crate) use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Id, Key, Layout,
    Margin, Modifiers, Order, Rect, RichText, ScrollArea, Sense, Shape, Stroke, StrokeKind, Ui,
    Vec2, ViewportBuilder, ViewportCommand, ViewportId, WindowLevel,
};
pub(crate) use events_panel::{render_events_panel, EventsPanelState, EventsSubTab};
pub(crate) use galaxy::GalaxyDimension;
pub(crate) use github_feedback_ui::{render_github_feedback_modal, GithubFeedbackAction, GithubFeedbackState};
pub(crate) use lifecycle::{
    has_saved_desktop_prefs, load_close_window_behavior, load_desktop_custom_theme_snapshot,
    load_core_theme_revision, load_pending_core_theme_intent,
    load_desktop_explicit_theme_overrides_in_dir, load_desktop_role_quick_prefs,
    load_desktop_theme_key_pref, load_desktop_theme_overrides_in_dir, load_desktop_theme_pref,
    load_low_power_lite_prefs, load_setup_wizard_completed, load_skipped_update_version,
    load_spotlight_tour_completed, load_theater_centered_pref, load_tide_arc_restore_pref,
    load_workspace_layout_pref, resolve_desktop_prefs_dir, save_close_window_behavior,
    save_desktop_explicit_theme_overrides_in_dir, save_desktop_ion_window_mode_pref,
    save_desktop_role_quick_prefs,
    save_desktop_theme_key_pref, save_desktop_theme_overrides_in_dir, save_desktop_theme_pref,
    save_core_theme_revision, save_pending_core_theme_intent,
    save_low_power_lite_prefs, save_setup_wizard_completed, save_skipped_update_version,
    save_spotlight_tour_completed, save_theater_centered_pref, save_tide_arc_restore_pref,
    save_workspace_layout_pref,
    spawn_relaunch_self, CloseWindowBehavior, CoreLifecycle, CoreOwnership, GlobalHotkeyService,
    LowPowerLitePrefs, PendingCoreThemeIntent, RoleQuickPrefs, SingleInstanceGuard,
    SingleInstanceOutcome, SystemTrayIcon, TrayAction, WorkspaceLayoutPrefs,
};
pub(crate) use live2d::{
    render_live2d_stage_full, render_live2d_stage_v24, Live2DAction, Live2DState,
    Live2DTextureBank, StageDeckAction, StageDeckTabTarget, StageTelemetryContext,
};
pub(crate) use models::{
    AvatarsListResponse, HarnessesResponse, HealthResponse, StatusLayer, StatusResponse,
    TurnStreamEvent,
};
pub(crate) use panels::{
    governance_panel::{render_governance_panel, GovernancePanelState},
    render_cognitive_panel_with_actions, render_committee_panel, render_dejavu_panel,
    render_dualcore_panel, render_echo_panel, render_federation_panel, render_plugins_panel,
    render_team_panel, render_vital_panel_with_state, AlwaysOnIntentAction, CognitiveSubTab,
    EchoSubTab, PanelsState, TeamRoomId, VitalSubTab,
};
pub(crate) use settings_panel::{
    render_settings_panel_with_addons, render_setup_wizard_overlay, SettingsPanelState,
    SettingsSubTab,
};
pub(crate) use setup_wizard::{
    build_wizard_config_patch, build_wizard_setup_save_payload, render_setup_wizard_modal,
    should_auto_open_setup_wizard, SetupWizardAction, SetupWizardState, SetupWizardStep,
};
pub(crate) use soulrig_stage::{
    ambient_light_for_palette, find_motion_spec, FloatingRigGlSlot, SoulRigStageController,
    BUILTIN_MOTION_SPECS, QUICK_COMPANION_MOTION_IDS,
};
pub(crate) use std::path::PathBuf;
pub(crate) use std::process::Command;
pub(crate) use std::sync::atomic::{AtomicBool, Ordering};
pub(crate) use std::sync::{Arc, Mutex};
pub(crate) use std::time::{Duration, Instant};
#[cfg(test)]
pub(crate) use theme::install_cjk_fonts;
pub(crate) use theme::{
    active_palette, active_theme, active_theme_overrides, apply_theme_for,
    apply_theme_with_overrides, palette, BackdropMode,
    DesktopShellMode, FontLoadReport, ThemeId, ThemeOverrides,
};
pub(crate) use theme_center::{ThemeCenterAction, ThemeCenterAssets, ThemeCenterState, ThemeCenterTab};
pub(crate) use updater_ui::{
    render_dual_channel_update_popup, DualChannelUpdaterAction, DualChannelUpdaterState,
};
pub(crate) use ui_assets::P3rWallpaperCatalog;
pub(crate) use ui_kit::{
    action_pill_button, layer_dock_pill, measure_action_pill_width, measure_nav_pill_in_tray_width,
    nav_pill_button_in_tray, paint_fading_hairline, paint_glass_panel_into_slot, paint_icon,
    paint_metric_ring, paint_pill_tray_into_slot, paint_radial_glow, paint_sparkline,
    paint_spring_nav_capsule_into_slot, paint_themed_control_surface, status_beacon,
    toggle_pill_switch, ControlRole, IconKind,
};
pub(crate) use ui_recovery::{
    reconnect_toast_text, CoreLinkState, CoreRecoveryTracker, HealthProbeOutcome, HealthTransition,
};

fn toggle_f8_shell(shell_mode: DesktopShellMode) -> DesktopShellMode {
    match shell_mode {
        DesktopShellMode::Classic => DesktopShellMode::TideArc,
        DesktopShellMode::TideArc => DesktopShellMode::Classic,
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

pub(crate) use update_ui::{
    render_update_modal, render_update_status_pill, UpdatePillClick, UpdateUiAction, UpdateUiState,
};
pub(crate) use wallpaper::WallpaperMountState;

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
#[derive(Debug, Clone, Copy)]
struct IonFluidDroplet {
    #[allow(dead_code)]
    anchor: [f32; 2],
    pos: [f32; 2],
    vel: [f32; 2],
    radius: f32,
    phase: f32,
}

#[derive(Debug, Clone, Copy)]
struct IonOrbPhys {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    r: f32,
    base_r: f32,
    orbit: f32,
    angle: f32,
    spd: f32,
    tint: f32,
}

#[derive(Debug, Clone, Copy)]
struct IonRipplePhys {
    x: f32,
    y: f32,
    age: f32,
    strength: f32,
}

#[derive(Debug, Clone, Copy)]
struct IonFluidTracker {
    mouse_uv: Option<[f32; 2]>,
    mouse_vel: [f32; 2],
    pointer_aspect: [f32; 2],
    click_uv: Option<[f32; 2]>,
    click_time: Option<f32>,
    last_ripple_t: f32,
    ripple_idx: usize,
    holding: bool,
    surge: f32,
    transition_t: f32,
    transition_origin: [f32; 2],
    orbs: [IonOrbPhys; soul_gfx::ION_MAX_ORBS],
    ripples: [IonRipplePhys; soul_gfx::ION_MAX_RIPPLES],
    droplets: [IonFluidDroplet; 6],
}

impl Default for IonFluidTracker {
    fn default() -> Self {
        let mut orbs = [IonOrbPhys {
            x: 0.0,
            y: 0.0,
            vx: 0.0,
            vy: 0.0,
            r: 0.04,
            base_r: 0.04,
            orbit: 0.2,
            angle: 0.0,
            spd: 0.3,
            tint: 0.0,
        }; soul_gfx::ION_MAX_ORBS];
        // Seed orbs[0..16] directly on the sculpted Crystal Butterfly so frame 1 opens cleanly!
        const INIT_BFLY: [[f32; 4]; 16] = [
            [-0.38, 0.08, 0.022, 1.0],
            [-0.38, 0.01, 0.026, 1.0],
            [-0.38, -0.06, 0.020, 1.0],
            [-0.45, 0.09, 0.048, 0.0],
            [-0.53, 0.15, 0.052, 0.0],
            [-0.58, 0.22, 0.036, 0.0],
            [-0.31, 0.09, 0.048, 0.0],
            [-0.23, 0.15, 0.052, 0.0],
            [-0.18, 0.22, 0.036, 0.0],
            [-0.44, -0.05, 0.042, 0.0],
            [-0.49, -0.14, 0.030, 1.0],
            [-0.32, -0.05, 0.042, 0.0],
            [-0.27, -0.14, 0.030, 1.0],
            [-0.42, 0.19, 0.012, 1.0],
            [-0.34, 0.19, 0.012, 1.0],
            [-0.65, 0.02, 0.017, 0.0],
        ];
        for i in 0..soul_gfx::ION_MAX_ORBS {
            let a = (i as f32 / (soul_gfx::ION_MAX_ORBS - 1) as f32) * std::f32::consts::TAU;
            let is_hero = i < 3;
            let rad = if is_hero {
                0.072 + (i % 2) as f32 * 0.020
            } else if i == soul_gfx::ION_MAX_ORBS - 1 {
                0.072
            } else {
                0.028 + (i % 4) as f32 * 0.011
            };
            let orbit = if is_hero {
                0.13 + i as f32 * 0.075
            } else {
                0.25 + (i % 4) as f32 * 0.095
            };
            let (ix, iy, ir, itint) = if i < 16 {
                let b = INIT_BFLY[i];
                (b[0], b[1], b[2], b[3])
            } else {
                (-0.38, 0.0, 0.0, 1.0)
            };
            orbs[i] = IonOrbPhys {
                x: ix,
                y: iy,
                vx: 0.0,
                vy: 0.0,
                r: ir,
                base_r: rad,
                orbit,
                angle: a,
                spd: if i % 2 == 0 { 1.0 } else { -1.0 } * (0.34 + (i % 5) as f32 * 0.10),
                tint: itint,
            };
        }
        let mut ripples = [IonRipplePhys {
            x: 0.0,
            y: 0.0,
            age: 99.0,
            strength: 0.0,
        }; soul_gfx::ION_MAX_RIPPLES];
        ripples[0] = IonRipplePhys { x: -0.18, y: 0.14, age: 0.28, strength: 0.75 };
        ripples[1] = IonRipplePhys { x: 0.12, y: -0.08, age: 0.44, strength: 0.65 };

        let specs: [([f32; 2], f32, f32); 6] = [
            ([0.92, 0.16], 0.056, 0.0),
            ([0.90, 0.50], 0.042, 1.1),
            ([0.93, 0.84], 0.050, 2.4),
            ([0.48, 0.22], 0.044, 0.7),
            ([0.08, 0.84], 0.043, 3.2),
            ([0.55, 0.88], 0.036, 4.0),
        ];
        let droplets = specs.map(|(a, r, ph)| IonFluidDroplet {
            anchor: a,
            pos: a,
            vel: [0.0, 0.0],
            radius: r,
            phase: ph,
        });
        Self {
            mouse_uv: None,
            mouse_vel: [0.0, 0.0],
            pointer_aspect: [-0.08, 0.04],
            click_uv: None,
            click_time: None,
            last_ripple_t: 0.0,
            ripple_idx: 2,
            holding: false,
            surge: 0.30,
            transition_t: 1.0,
            transition_origin: [0.5, 0.5],
            orbs,
            ripples,
            droplets,
        }
    }
}

impl IonFluidTracker {
    fn spawn_ripple(&mut self, x: f32, y: f32, strength: f32) {
        let idx = self.ripple_idx % soul_gfx::ION_MAX_RIPPLES;
        self.ripples[idx] = IonRipplePhys {
            x,
            y,
            age: 0.0,
            strength: strength.clamp(0.1, 2.0),
        };
        self.ripple_idx = (idx + 1) % soul_gfx::ION_MAX_RIPPLES;
    }

    fn trigger_burst(&mut self, cx: f32, cy: f32, str_amp: f32) {
        let s = str_amp.clamp(0.25, 2.2);
        self.surge = (self.surge + s * 0.75).min(2.2);
        self.spawn_ripple(cx, cy, s.min(1.8));
        for i in 0..(soul_gfx::ION_MAX_ORBS - 1) {
            let o = &mut self.orbs[i];
            let dx = o.x - cx;
            let dy = o.y - cy;
            let len = dx.hypot(dy).max(0.08);
            let jitter = 0.92 + ((i as f32 * 1.618).fract()) * 0.42;
            o.vx += (dx / len) * jitter * s;
            o.vy += (dy / len) * jitter * s;
        }
    }

    fn update(&mut self, ctx: &egui::Context, elapsed: f32, dt: f32) {
        let screen = ctx.screen_rect();
        let w = if screen.width().is_finite() {
            screen.width().max(1.0)
        } else {
            1280.0
        };
        let h = if screen.height().is_finite() {
            screen.height().max(1.0)
        } else {
            720.0
        };
        let aspect = w / h;
        let step = dt.clamp(0.004, 0.045);
        let mut optics = ion::active_ion_optics_config();

        let wants_ptr = ctx.is_pointer_over_area() || ctx.wants_pointer_input();
        let (hover_pos, clicked_pos, dbl_clicked, down_now) = ctx.input(|i| {
            let click = if i.pointer.primary_clicked() {
                i.pointer.interact_pos().or_else(|| i.pointer.hover_pos())
            } else {
                None
            };
            (
                i.pointer.hover_pos(),
                click,
                i.pointer.button_double_clicked(egui::PointerButton::Primary),
                i.pointer.primary_down(),
            )
        });
        let inv_dt = (1.0 / step).min(120.0);
        if let Some(pos) = hover_pos {
            let target = [
                ((pos.x - screen.left()) / w).clamp(0.0, 1.0),
                ((pos.y - screen.top()) / h).clamp(0.0, 1.0),
            ];
            let ap = [(target[0] - 0.5) * aspect, 0.5 - target[1]];
            self.pointer_aspect = ap;
            if let Some(prev) = self.mouse_uv {
                let raw_vx = (target[0] - prev[0]) * inv_dt;
                let raw_vy = (target[1] - prev[1]) * inv_dt;
                let k = (step * 14.0).clamp(0.10, 0.48);
                self.mouse_uv = Some([
                    prev[0] + (target[0] - prev[0]) * k,
                    prev[1] + (target[1] - prev[1]) * k,
                ]);
                self.mouse_vel = [
                    self.mouse_vel[0] * 0.78 + raw_vx * 0.22,
                    self.mouse_vel[1] * 0.78 + raw_vy * 0.22,
                ];
                if raw_vx.hypot(raw_vy) > 0.08 && (elapsed - self.last_ripple_t) > 0.095 {
                    self.spawn_ripple(ap[0], ap[1], if self.holding { 1.15 } else { 0.62 });
                    self.last_ripple_t = elapsed;
                }
            } else {
                self.mouse_uv = Some(target);
            }
        } else {
            self.mouse_vel[0] *= 0.85;
            self.mouse_vel[1] *= 0.85;
            if self.mouse_vel[0].abs() < 0.0005 && self.mouse_vel[1].abs() < 0.0005 {
                self.mouse_vel = [0.0, 0.0];
            }
        }

        // 长按空白舞台聚核成巨型凸透镜，松手裂变飞溅爆发
        let was_holding = self.holding;
        self.holding = down_now && !wants_ptr;
        if self.holding && !was_holding {
            self.spawn_ripple(self.pointer_aspect[0], self.pointer_aspect[1], 1.25);
        } else if !self.holding && was_holding {
            self.trigger_burst(self.pointer_aspect[0], self.pointer_aspect[1], 1.35);
        }

        if let Some(pos) = clicked_pos {
            let cuv = [
                ((pos.x - screen.left()) / w).clamp(0.0, 1.0),
                ((pos.y - screen.top()) / h).clamp(0.0, 1.0),
            ];
            self.click_uv = Some(cuv);
            self.click_time = Some(elapsed);
            let ap = [(cuv[0] - 0.5) * aspect, 0.5 - cuv[1]];
            self.spawn_ripple(ap[0], ap[1], 0.95);
        }
        if dbl_clicked && !wants_ptr {
            self.trigger_burst(self.pointer_aspect[0], self.pointer_aspect[1], 1.55);
        }
        if ion::take_ion_singularity_burst_requests() > 0 {
            self.trigger_burst(-0.06, 0.02, 1.48);
        }
        if let Some((uv, str_amp)) = ion::drain_ion_ui_fission_burst() {
            let ap = [(uv[0] - 0.5) * aspect, 0.5 - uv[1]];
            self.click_uv = Some(uv);
            self.click_time = Some(elapsed);
            self.trigger_burst(ap[0], ap[1], str_amp * 0.72);
        }
        if let Some(origin_uv) = ion::drain_ion_tab_transition() {
            self.transition_t = 0.0;
            self.transition_origin = origin_uv;
            let ap = [(origin_uv[0] - 0.5) * aspect, 0.5 - origin_uv[1]];
            self.spawn_ripple(ap[0], ap[1], 1.35);
            self.surge = (self.surge + 0.85).min(2.2);
        }

        // 界面切换融核→裂变阶段推进（380ms：0..0.40 向心融合，0.40..1.00 径向裂变爆散）
        let prev_trans = self.transition_t;
        if self.transition_t < 1.0 {
            self.transition_t = (self.transition_t + step * 2.63).min(1.0);
            if prev_trans < 0.40 && self.transition_t >= 0.40 {
                let ap = [(self.transition_origin[0] - 0.5) * aspect, 0.5 - self.transition_origin[1]];
                self.trigger_burst(ap[0], ap[1], 1.25);
            }
        }
        let coalescing = self.transition_t < 0.40;
        if coalescing {
            optics.viscosity = (optics.viscosity + 0.038).min(0.18);
        }

        self.surge = (self.surge - step * 0.72).max(0.0);

        let (mode_pull, mode_rad, mode_spd, mode_x_mul) = match optics.mode {
            ion::IonOpticsMode::Orbit => (0.070, 1.08, 1.0, 1.05),
            ion::IonOpticsMode::Singularity => (0.140, 0.48, 1.0, 1.05),
            ion::IonOpticsMode::Fission => (0.025, 1.38, 1.0, 1.05),
            ion::IonOpticsMode::Overdrive => (0.070, 1.02, 1.18, 1.25),
            ion::IonOpticsMode::Butterfly => (0.110, 1.0, 1.0, 1.0),
        };
        let pull_factor = if self.holding {
            0.22
        } else if coalescing {
            0.19
        } else {
            mode_pull
        };
        let rad_scale = if self.holding {
            0.36
        } else if coalescing {
            0.40
        } else {
            mode_rad
        };
        let anchor_x = if self.holding {
            self.pointer_aspect[0]
        } else if coalescing {
            (self.transition_origin[0] - 0.5) * aspect
        } else {
            -0.36
        };
        let anchor_y = if self.holding {
            self.pointer_aspect[1]
        } else if coalescing {
            0.5 - self.transition_origin[1]
        } else {
            0.03
        };
        // Sculpted 16-orb Crystal Butterfly strictly inside left-center safe zone (x <= -0.06)
        const BFLY: [[f32; 4]; 16] = [
            [-0.38, 0.08, 0.022, 1.0],
            [-0.38, 0.01, 0.026, 1.0],
            [-0.38, -0.06, 0.020, 1.0],
            [-0.45, 0.09, 0.048, 0.0],
            [-0.53, 0.15, 0.052, 0.0],
            [-0.58, 0.22, 0.036, 0.0],
            [-0.31, 0.09, 0.048, 0.0],
            [-0.23, 0.15, 0.052, 0.0],
            [-0.18, 0.22, 0.036, 0.0],
            [-0.44, -0.05, 0.042, 0.0],
            [-0.49, -0.14, 0.030, 1.0],
            [-0.32, -0.05, 0.042, 0.0],
            [-0.27, -0.14, 0.030, 1.0],
            [-0.42, 0.19, 0.012, 1.0],
            [-0.34, 0.19, 0.012, 1.0],
            [-0.65, 0.02, 0.017, 0.0],
        ];
        let damp = 0.14_f32.powf(step);
        let bound_x = aspect * 0.48;
        for i in 0..(soul_gfx::ION_MAX_ORBS - 1) {
            let o = &mut self.orbs[i];
            let (tx, ty, tr) = if optics.mode == ion::IonOpticsMode::Butterfly && !self.holding && !coalescing {
                let b = BFLY[i];
                let flap = 0.88 + 0.13 * (elapsed * 2.1).sin();
                o.tint = b[3];
                (-0.38 + (b[0] + 0.38) * flap, b[1] + (elapsed * 1.3).sin() * 0.015, b[2])
            } else {
                let ang = o.angle + elapsed * o.spd * mode_spd;
                let breath = (elapsed * 1.45 + i as f32 * 0.92).sin() * 0.075;
                let rr = (o.orbit + breath).max(0.05) * rad_scale;
                let x = (anchor_x + ang.cos() * rr * mode_x_mul).min(-0.06);
                let y = anchor_y + (ang * 1.15).sin() * rr * 0.82;
                let r = o.base_r * (1.0 + (elapsed * 2.1 + i as f32).sin() * 0.08 + if optics.mode == ion::IonOpticsMode::Overdrive { 0.06 } else { 0.0 });
                (x, y, r)
            };
            o.vx = (o.vx + (tx - o.x) * pull_factor * 22.0 * step) * damp;
            o.vy = (o.vy + (ty - o.y) * pull_factor * 22.0 * step) * damp;
            o.x += o.vx * step;
            o.y += o.vy * step;
            if o.x > bound_x { o.x = bound_x; o.vx *= -0.7; }
            if o.x < -bound_x { o.x = -bound_x; o.vx *= -0.7; }
            if o.y > 0.46 { o.y = 0.46; o.vy *= -0.7; }
            if o.y < -0.46 { o.y = -0.46; o.vy *= -0.7; }
            o.r = tr;
        }
        // Index 16 = 光标引力磁吸水珠
        let p_k = (step * 10.0).min(1.0);
        let last = &mut self.orbs[soul_gfx::ION_MAX_ORBS - 1];
        last.x += (self.pointer_aspect[0] - last.x) * p_k;
        last.y += (self.pointer_aspect[1] - last.y) * p_k;
        last.r = if self.holding { 0.125 } else { 0.072 };

        let rip_damp = 0.28_f32.powf(step);
        for rp in &mut self.ripples {
            rp.age += step;
            rp.strength *= rip_damp;
            if rp.strength < 0.002 {
                rp.strength = 0.0;
            }
        }

        // 同步前 6 颗兼容快照供 CPU fallback 使用
        for i in 0..6 {
            let o = self.orbs[i];
            self.droplets[i].pos = [
                (o.x / aspect.max(0.2) + 0.5).clamp(0.02, 0.98),
                (0.5 - o.y).clamp(0.04, 0.96),
            ];
            self.droplets[i].vel = [o.vx, o.vy];
            self.droplets[i].radius = o.r;
        }

        let age = self.click_age(elapsed);
        let active_click = (0.0..1.65).contains(&age);
        soul_gfx::update_ion_fluid_frame(soul_gfx::IonFluidFrameState {
            elapsed,
            mouse_uv: self.mouse_uv.unwrap_or([0.5, 0.5]),
            mouse_vel: self.mouse_vel,
            has_mouse: self.mouse_uv.is_some(),
            click_uv: self.click_uv.unwrap_or([0.5, 0.5]),
            click_age: if active_click { age } else { -1.0 },
            droplets: self.droplets.map(|d| [d.pos[0], d.pos[1], d.radius, d.phase]),
            orbs: self.orbs.map(|o| [o.x, o.y, o.r, o.tint]),
            ripples: self.ripples.map(|r| [r.x, r.y, r.age, r.strength]),
            surge: self.surge,
            transition_t: self.transition_t,
            transition_origin: self.transition_origin,
            oneshot_active: false,
            depth_z: 0.0,
            dim_bg: 0.14,
            drop_gain: 1.0,
            dive_rings: [[0.0; 4]; soul_gfx::ION_MAX_DIVE_RINGS],
            morph_orbs: [[0.0; 4]; soul_gfx::ION_MAX_MORPH_ORBS],
            morph_alpha: 0.0,
            bridge_seg: [0.0; 4],
            bridge_meta: [0.0, 0.016],
            flight_orb: [0.0; 4],
            wp_wave: [0.0; 4],
            cur_wp_tex: None,
            cur_wp_cover_uv: [0.0, 0.0, 1.0, 1.0],
            prev_wp_tex: None,
            prev_wp_cover_uv: [0.0, 0.0, 1.0, 1.0],
            optics,
        });
    }

    fn click_age(&self, elapsed: f32) -> f32 {
        self.click_time
            .map(|t0| (elapsed - t0).max(0.0))
            .unwrap_or(-1.0)
    }

    fn is_ripple_active(&self, elapsed: f32) -> bool {
        let click_live = self.click_uv.is_some() && {
            let age = self.click_age(elapsed);
            (0.0..1.65).contains(&age)
        };
        let vel_mag = self.mouse_vel[0].hypot(self.mouse_vel[1]);
        let drops_moving = self
            .orbs
            .iter()
            .take(6)
            .any(|d| d.vx.hypot(d.vy) > 0.025);
        click_live || vel_mag > 0.020 || drops_moving || self.surge > 0.02 || self.transition_t < 1.0 || self.holding
    }

    fn to_input(&self, elapsed: f32, intensity: f32, reading_mask: f32, motion_mode: theme::MotionMode) -> soul_gfx::IonStarTideInput {
        let age = self.click_age(elapsed);
        let active_click = if (0.0..1.65).contains(&age) {
            self.click_uv
        } else {
            None
        };
        soul_gfx::IonStarTideInput {
            elapsed,
            intensity,
            reading_mask,
            mouse_uv: self.mouse_uv,
            mouse_vel: self.mouse_vel,
            click_uv: active_click,
            click_age: if active_click.is_some() { age } else { -1.0 },
            motion_mode,
        }
    }
}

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
    /// `v4.5.2` ECHO <-> Governance 双向台账视图同步游标
    last_synced_ledger_view: panels::GovernanceLedgerView,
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
    last_workspace_preset: UiPreset,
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
    /// v4.6.4 ION 星潮 × 终末地物理光学交互流体轨迹（零堆分配）
    ion_fluid: IonFluidTracker,
    /// v6.2 ION 深海一镜到底 4 层可打断物理 OS 状态
    ion_oneshot: ion_oneshot::IonOneShotState,
    ion_optics_saved_epoch: u64,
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
        let layout_prefs = lifecycle::load_layout_prefs(&prefs_dir);
        let mut saved_shell_mode = layout_prefs.host.unwrap_or_default();
        let saved_ion_optics = lifecycle::load_desktop_ion_optics_in_dir(&prefs_dir);
        ion::set_active_ion_optics_config(saved_ion_optics);
        let ion_optics_saved_epoch = ion::ion_optics_dirty_epoch();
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
        let hint = active_runtime_theme.ui_preset.as_ref().map(|p| p.id.as_str())
            .or(active_runtime_theme.shell_profile.as_deref());
        let saved_preset = UiPreset::resolve(
            layout_prefs.preset.as_deref(), layout_prefs.host, hint, saved_theme,
        );
        saved_shell_mode = saved_preset.profile().host;
        let last_workspace_preset = if saved_preset == UiPreset::Classic {
            layout_prefs.last_workspace.unwrap_or(UiPreset::TideArc)
        } else {
            saved_preset
        };
        theme::set_active_ui_preset(saved_preset);
        theme::sync_component_metrics(&cc.egui_ctx);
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
        theme_center.wallpapers = lifecycle::load_wallpapers(&prefs_dir);
        let saved_layout = layout_prefs.layout.or_else(|| {
            active_runtime_theme.ui_preset.as_ref()
                .filter(|p| UiPreset::parse(&p.id) == Some(saved_preset))
                .map(|p| p.layout.clone())
        });
        theme_center.commit_ui_preset_with_layout(
            saved_preset.profile().id, saved_shell_mode, saved_layout.unwrap_or(serde_json::Value::Null),
        );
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
            last_synced_ledger_view: panels::GovernanceLedgerView::Constraints,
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
            last_workspace_preset,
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
            ion_fluid: IonFluidTracker::default(),
            ion_oneshot: ion_oneshot::IonOneShotState::default(),
            ion_optics_saved_epoch,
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
        if is_automated_capture_mode() {
            app.spotlight_tour.completed = true;
            app.spotlight_tour.prompted_this_launch = true;
            app.setup_wizard_auto_prompted = true;
            app.setup_wizard.open = false;
            app.settings.wizard_open = false;
        }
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
            self.restore_low_power_shell_preset(restore_shell_mode);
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
        frame_scheduler::set_main_window_hidden(true);
        ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        self.sync_tray_tooltip();
        if !silent {
            self.show_toast("已最小化到系统托盘（点托盘图标或 Alt+Space 唤回）", true);
        }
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
        frame_scheduler::set_main_window_hidden(false);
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
        frame_scheduler::request_repaint_if_visible(ctx);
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

}
impl AgentSoulApp {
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
        if is_automated_capture_mode() {
            self.setup_wizard_auto_prompted = true;
            return;
        }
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

}
impl AgentSoulApp {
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
        let text = text.into();
        let text = if text.contains("missing-or-bad-token") {
            "?? Core ?????????????????? Core".to_string()
        } else { text };
        self.toast = Some(Toast {
            text,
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
                if ion::active(&active_palette()) && mode == theme::MotionMode::Full {
                    ion::emit_ion_tab_transition([0.5, 0.5]);
                }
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

    /// Plugin actions and slash commands use one route, including ION.
    /// switch_to_tab also requests the data required by the destination.
    fn open_workspace_key(&mut self, target: &str) {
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
            "echo" | "memory" => {
                self.memory_view_tab = MemoryViewTab::Echo;
                self.switch_to_tab(WorkspaceTab::Echo);
            }
            "vital" => {
                self.stage_sub_tab = StageSubTab::Vital;
                self.switch_to_tab(WorkspaceTab::Stage);
            }
            "onechat" => {
                self.switch_to_tab(WorkspaceTab::Chat);
                self.chat.open_onechat();
            }
            "themes" | "theme-center" => self.open_theme_center(),
            "chat" => self.switch_to_tab(WorkspaceTab::Chat),
            "stage" => self.switch_to_tab(WorkspaceTab::Stage),
            "settings" => self.switch_to_tab(WorkspaceTab::Settings),
            "plugins" => {
                self.plugins_hub_tab = PluginsHubSubTab::Plugins;
                self.switch_to_tab(WorkspaceTab::PluginsHub);
            }
            _ => self.show_toast("未识别的工作区入口", false),
        }
    }

    fn consume_workspace_actions(&mut self) {
        // 每帧消费 Live2D 原生形象切换器选中的待切换角色 ID
        if let Some(avatar_id) = self.live2d_state.take_pending_avatar_select() {
            self.api.select_avatar(avatar_id, None);
        }

        // 每帧消费插件工作台卡片触发的「打开面板 / Web 面板」跳转请求（全量原生映射 + 本机同源面板）
        if let Some(target) = self.panels.pending_open_tab.take() {
            self.open_workspace_key(&target);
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
                WorkspaceCrossNav::OpenTabKey(key) => self.open_workspace_key(&key),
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

            // 方向性家族分化入场弹簧（EditorialPaper=220ms 纯透明度水墨渐显 0 位移；Endfield=INSTRUMENT_SNAP 零过冲；IonFrameless=DRAWER_SLIDE；AtmosphericGlass=THEME_CROSSFADE；P3R=SNAPPY_TAB + 钴蓝斜扫）
            let cur_pal = active_palette();
            let cur_arch = cur_pal.archetype();
            let ion_focus = ion::is_focus_solid_canvas(self.effective_ion_window_mode());
            if !ion_focus && !self.low_power_lite_mode && mode != theme::MotionMode::Off {
                let tab_spring = match cur_arch {
                    theme::ThemeArchetype::EditorialPaper => ui_motion::SpringConfig {
                        stiffness: 180.0,
                        damping_ratio: 1.08,
                    },
                    theme::ThemeArchetype::CharacterTactical => {
                        if cur_pal.uses_24px_microgrid() {
                            ui_motion::SpringConfig::INSTRUMENT_SNAP
                        } else {
                            ui_motion::SpringConfig::SNAPPY_TAB
                        }
                    }
                    theme::ThemeArchetype::IonFrameless => ui_motion::SpringConfig::DRAWER_SLIDE,
                    theme::ThemeArchetype::AtmosphericGlass => {
                        ui_motion::SpringConfig::THEME_CROSSFADE
                    }
                };
                self.spring_pool.restart_channel(
                    "tab_enter_t",
                    0.0,
                    1.0,
                    tab_spring,
                    ui_motion::MotionChannel::OpacityOrColor,
                );
                if cur_pal.uses_cobalt_wipe() && mode == theme::MotionMode::Full {
                    self.p3r_wipe_progress = 0.0;
                    self.p3r_wipe_from_color = cur_pal.surface_layer_stroke(0);
                    self.p3r_wipe_to_color = cur_pal.accent_primary;
                } else if ion::active(&cur_pal) && mode == theme::MotionMode::Full {
                    ion::emit_ion_tab_transition([0.5, 0.48]);
                }
            } else {
                self.spring_pool.snap("tab_enter_t", 1.0);
            }
            // 终末纪元多阶段战术光幕切屏：Full=420ms 全华丽、Reduced=180ms 轻量淡入扫线、Off/低功耗=0ms 瞬切归零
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
        if self.is_ion_oneshot_active() {
            self.sync_ion_oneshot_from_tab(tab);
        }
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
                enforce_sdf_archetype_optical_budget(
                    &mut style,
                    &tp,
                    soul_gfx::BlurSourceLayer::L2ModalRackFocus,
                    ion_focus || self.low_power_lite_mode,
                );
                if style.blur_layer != soul_gfx::BlurSourceLayer::None {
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

}
impl AgentSoulApp {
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
        if !theme::with_active_theme_overrides(|ov| ov.reading_dim_backdrop) {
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
                let next = theme::active_ui_preset().alternative(self.last_workspace_preset);
                debug_assert_eq!(next.profile().host, toggle_f8_shell(self.shell_mode));
                if self.set_desktop_ui_preset(next.profile().id) {
                    self.tide_r2.set_view(tide_r2::TideR2View::Workspace);
                    self.show_toast(format!("已切换到{}，配色保持不变", next.profile().name), true);
                }
            }
        }
        theme::sync_component_metrics(ctx);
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
        #[cfg(windows)]
        if frame_scheduler::main_window_hwnd() == 0 {
            let hwnd = lifecycle::find_main_window_hwnd();
            if hwnd != 0 {
                frame_scheduler::set_main_window_hwnd(hwnd);
            }
        }
        let main_sleeping =
            self.hidden_to_tray || ctx.input(|i| i.viewport().minimized.unwrap_or(false));
        frame_scheduler::set_main_window_hidden(self.hidden_to_tray);
        self.api.set_background_sleeping(main_sleeping);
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
                    frame_scheduler::request_repaint_if_visible(ctx);
                } else {
                    frame_scheduler::request_repaint_after_if_visible(ctx, Duration::from_millis(ms));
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
                frame_scheduler::request_repaint_after_if_visible(ctx, Duration::from_millis(500));
                self.frame_profiler.end_frame(profile_start, true);
                return;
            }
        }

        // 1c. 若开启绕边情绪流光，每 25 秒低功耗静默同步一次 Always-On 主导情绪态
        if self.online
            && theme::with_active_theme_overrides(|ov| ov.mood_border_beam)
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
        let graph_visible = if self.is_ion_oneshot_active() {
            self.ion_oneshot.depth == ion::IonDepth::MemoryAbyss &&
                (self.ion_oneshot.memory_view == ion_oneshot::IonMemoryView::Constellation ||
                    (self.ion_oneshot.memory_view == ion_oneshot::IonMemoryView::EchoHub &&
                     self.panels.echo_sub_tab == panels::EchoSubTab::StarMap))
        } else {
            self.tab == WorkspaceTab::Echo && self.panels.echo_sub_tab == panels::EchoSubTab::StarMap
        };
        let star_map_active = graph_visible
            && motion_mode == theme::MotionMode::Full
            && !self.low_power_lite_mode
            && (self.panels.star_map.auto_rotate
                || self.panels.star_map.vel_yaw.abs() > 0.002
                || self.panels.star_map.vel_pitch.abs() > 0.002);
        // Preference IO stays outside the frame scheduler lock.
        if let Some(index)=ion::take_gallery_selection(){
            if let Some(item)=ion::ION_WALLPAPER_GALLERY.get(index){
                self.commit_wallpaper(app_background::Wallpaper::Ion(item.slug.into()));
            }
        }
        let dirty_ep = ion::ion_optics_dirty_epoch();
        if dirty_ep != self.ion_optics_saved_epoch {
            self.ion_optics_saved_epoch = dirty_ep;
            let cfg_now = ion::active_ion_optics_config();
            if let Err(err) = lifecycle::save_desktop_ion_optics_in_dir(&self.prefs_dir, &cfg_now) {
                eprintln!("[ion-optics] save failed: {err}");
            }
        }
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
        let ion_mode_now = self.effective_ion_window_mode();
        let ion_focus_now = ion::is_focus_solid_canvas(ion_mode_now);
        let cur_pal_ion = active_palette();
        let ion_active_any = ion::active(&cur_pal_ion);
        let ion_tide_live = ion_active_any
            && !ion_focus_now
            && !self.low_power_lite_mode
            && motion_mode == theme::MotionMode::Full;
        if ion_tide_live {
            let ion_dt = if ion::active_ion_optics_config().slow_mo {
                dt * 0.35
            } else {
                dt
            };
            self.ion_fluid.update(ctx, self.elapsed, ion_dt);
        } else {
            // Drain queued burst/transition events while degraded so they never replay stale motion on resume.
            let _ = ion::take_ion_singularity_burst_requests();
            let _ = ion::drain_ion_ui_fission_burst();
            let _ = ion::drain_ion_tab_transition();
            self.ion_fluid.transition_t = 1.0;
            self.ion_fluid.surge = 0.0;
            let mut ff = soul_gfx::current_ion_fluid_frame();
            if ff.oneshot_active {
                ff.oneshot_active = false;
                soul_gfx::update_ion_fluid_frame(ff);
            }
        }
        let ion_ripple_60hz = ion_tide_live && self.ion_fluid.is_ripple_active(self.elapsed);
        let ion_ambient_30hz = ion_tide_live && !self.is_ion_oneshot_active()
            && (self.tab == WorkspaceTab::Stage || self.wallpaper_mount.is_some());

        scheduler.set_active(
            frame_scheduler::MAIN_VIEWPORT_KEY,
            frame_scheduler::ActivityReason::ThemeTransition,
            self.theme_xfade.active || ion_ripple_60hz,
        );
        scheduler.set_active(
            frame_scheduler::MAIN_VIEWPORT_KEY,
            frame_scheduler::ActivityReason::FloatingCompanion,
            floating_active_60fps,
        );
        scheduler.set_active(
            frame_scheduler::MAIN_VIEWPORT_KEY,
            frame_scheduler::ActivityReason::Wallpaper,
            (self.wallpaper_mount.is_some() && motion_mode != theme::MotionMode::Off)
                || ion_ambient_30hz,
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
        if self.online && theme::with_active_theme_overrides(|ov| ov.mood_border_beam) {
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
            frame_scheduler::request_repaint_after_if_visible(ctx, delay);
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

        // ── ION v6.3 深海一镜到底全屏接管（零顶栏零侧栏 · 零压暗 · 全站 5 层 UI 完整重排）──
        if self.is_ion_oneshot_active() {
            self.render_ion_oneshot_shell(ctx, dt);
            self.render_kernel_diagnostics_modal(ctx);
            self.render_role_quick_popover(ctx);
            let upd_acts = render_update_modal(ctx, &mut self.update_ui, self.elapsed);
            if !upd_acts.is_empty() {
                self.apply_update_ui_actions(ctx, upd_acts);
            }
            let dual_acts =
                render_dual_channel_update_popup(ctx, &mut self.dual_updater, self.elapsed);
            if !dual_acts.is_empty() {
                self.apply_dual_updater_actions(dual_acts);
            }
            if let Some(fb_act) =
                render_github_feedback_modal(ctx, &mut self.github_feedback, self.elapsed)
            {
                self.handle_github_feedback_action(fb_act);
            }
            self.show_close_prompt(ctx);
            self.powertools.show_dashboard(ctx);
            if self.palette_state.open {
                self.render_lingxi_launcher_overlay(ctx);
            }
            self.render_floating_companion_viewport(ctx, dt, true);
            notify::panel::render_notify_toasts(ctx);
            if let Some(toast) = &self.toast {
                tide_r2::render_overlay_toast_pill(ctx, &toast.text, toast.ok);
            }
            if !self.companion_mode && self.wallpaper_mount.is_none() {
                render_frameless_resize_handles(ctx);
            }
            self.sync_desktop_ui_prefs_if_changed();
            self.tick_automated_visual_verify(ctx);
            self.frame_profiler.end_frame(profile_start, static_frame);
            return;
        }
        let was_oneshot = ctx
            .data(|d| d.get_temp::<bool>(Id::new("ion_oneshot_shell_active")))
            .unwrap_or(false);
        ctx.data_mut(|d| d.insert_temp(Id::new("ion_oneshot_shell_active"), false));
        if was_oneshot {
            self.ion_oneshot.last_visuals = None;
            ctx.set_visuals(theme::build_visuals_for_palette(active_palette()));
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
        let pinned_home = if tide_arc_home && !self.low_power_lite_mode {
            self.pinned_background(ctx, false)
        } else { None };
        let arc_home_backdrop = if let Some(pinned) = pinned_home {
            pinned
        } else if tide_arc_home
            && !self.low_power_lite_mode
            && !matches!(
                active_theme(),
                ThemeId::TideLetterR2 | ThemeId::HorizonVoid | ThemeId::HorizonPorcelain
            ) {
            let cur_theme = active_theme();
            if cur_theme == ThemeId::P3rReload {
                let (slug_opt, cast_opt) = theme::with_active_theme_overrides(|ov| {
                    (ov.p3r_wallpaper_slug.clone(), ov.p3r_cast_id.clone())
                });
                let p3r_entry = slug_opt
                    .as_deref()
                    .and_then(|slug| self.p3r_wallpapers.find_by_slug(slug))
                    .or_else(|| {
                        cast_opt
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
                            cast_opt.as_deref(),
                        )
                    })
            } else if cur_theme == ThemeId::IonTide {
                self.v22_tex_cache.load_ion_gallery_backdrop(
                    ctx,
                    &self.v22_assets,
                    if self.theme_center.wallpapers.is_empty(){ion::active_ion_optics_config().wallpaper_index}else{0},
                )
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
                let (
                    backdrop_opacity_raw,
                    backdrop_mode,
                    glass_blur_px,
                    reading_dim_backdrop,
                ) = theme::with_active_theme_overrides(|ov| {
                    (
                        ov.effective_backdrop_opacity(false),
                        ov.backdrop_mode,
                        ov.glass_blur_px,
                        ov.reading_dim_backdrop,
                    )
                });
                let actor_visible = self.tab==WorkspaceTab::Stage || self.companion_mode
                    || self.hero_morph.active || self.floating_companion_open
                    || (self.tab==WorkspaceTab::Chat && self.chat.inspector_is_visible()
                        && self.chat.inspector.active_tab==workspace::right_inspector::InspectorTab::SoulRig);
                let override_bg=if self.low_power_lite_mode||ion_focus_solid {None}
                    else {self.pinned_background(ctx,actor_visible)};
                let (theme_bg_src, p3r_bg_visual) = if let Some(image)=override_bg {
                    (image,None)
                } else if self.low_power_lite_mode || ion_focus_solid {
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
                    let (slug_opt, cast_opt) = theme::with_active_theme_overrides(|ov| {
                        (ov.p3r_wallpaper_slug.clone(), ov.p3r_cast_id.clone())
                    });
                    let p3r_entry = slug_opt
                        .as_deref()
                        .and_then(|slug| self.p3r_wallpapers.find_by_slug(slug))
                        .or_else(|| {
                            cast_opt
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
                                    cast_opt.as_deref(),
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
                    let src=if actor_visible {
                        self.live2d_bank.ion_scenery(ctx,true).map(|h|(h.id(),h.size()))
                    } else {
                        self.v22_tex_cache.load_ion_gallery_backdrop(
                            ctx,
                            &self.v22_assets,
                            if self.theme_center.wallpapers.is_empty(){ion::active_ion_optics_config().wallpaper_index}else{0},
                        )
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
                let xfade_prev_bg_src = if override_bg.is_none() && self.theme_xfade.active
                    && self.theme_xfade.from_theme != cur_theme
                {
                    let pt = self.theme_xfade.from_theme;
                    if pt == ThemeId::IonTide {
                        self.live2d_bank.ion_scenery(ctx,true).map(|h|(h.id(),h.size()))
                    } else if pt == ThemeId::P3rReload {
                        self.last_p3r_slug.as_deref().and_then(|slug| self.p3r_wallpapers.find_by_slug(slug))
                            .and_then(|entry| self.v22_tex_cache.load_p3r_wallpaper_full_with_meta(ctx, entry))
                            .map(|v| (v.tex_id, v.size))
                            .or_else(|| self.live2d_bank.backdrop_for_theme(pt).map(|h|(h.id(),h.size())))
                    } else if pt == ThemeId::EndfieldIndustrial {
                        self.v22_tex_cache.load_theme_backdrop(ctx, &self.v22_assets, pt)
                            .or_else(|| self.live2d_bank.backdrop_for_theme(pt).map(|h|(h.id(),h.size())))
                    } else {
                        self.live2d_bank.backdrop_for_theme(pt).map(|h| (h.id(), h.size()))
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
                let bg_opacity = (if override_bg.is_some() {backdrop_opacity_raw.max(0.28)}else{backdrop_opacity_raw} * ion_backdrop_scale)
                    .clamp(0.0, 1.0);
                let use_bg_image =
                    !ion_focus_solid && (override_bg.is_some() || backdrop_mode == BackdropMode::Image) && bg_opacity > 0.01;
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
                    && glass_blur_px != Some(0)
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
                    let blur_radius = glass_blur_px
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
                            if ion::is_ion_preset_active()
                                && !self.low_power_lite_mode
                                && !ion_focus_solid
                                && motion_mode != theme::MotionMode::Off
                            {
                                soul_gfx::paint_ion_star_tide_backdrop(
                                    &wp_painter,
                                    panel_full_rect,
                                    &tp,
                                    self.ion_fluid.to_input(self.elapsed, 1.0, 0.0, motion_mode),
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
                    let micro_tex_id = if backdrop_mode != BackdropMode::None
                        && matches!(cur_theme, ThemeId::NeoCeladonEditorial | ThemeId::SunlitConservatory | ThemeId::WeaveLinenDay | ThemeId::WeaveIndigoNight) {
                        self.v22_tex_cache.load_theme_micro_texture(ctx, &self.v22_assets, cur_theme)
                    } else { None };
                    let repeat_x = (panel_full_rect.width() / 512.0).max(1.0);
                    let repeat_y = (panel_full_rect.height() / 512.0).max(1.0);
                    let tile_uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(repeat_x, repeat_y));
                    let is_horizon =
                        matches!(cur_theme, ThemeId::HorizonVoid | ThemeId::HorizonPorcelain);

                    if backdrop_mode == BackdropMode::None {
                        if is_horizon {
                            soul_gfx::aesthetics::paint_horizon_radial_backdrop_gradient(
                                &bg_painter,
                                panel_full_rect,
                                tp.is_light,
                            );
                        } else {
                            bg_painter.rect_filled(panel_full_rect, CornerRadius::ZERO, tp.bg_void);
                        }
                    } else if backdrop_mode == BackdropMode::Minimal {
                        if is_horizon {
                            soul_gfx::aesthetics::paint_horizon_radial_backdrop_gradient(
                                &bg_painter,
                                panel_full_rect,
                                tp.is_light,
                            );
                        } else {
                            bg_painter.rect_filled(panel_full_rect, CornerRadius::ZERO, tp.bg_void);
                        }
                    } else if backdrop_mode == BackdropMode::Ambient && !is_horizon {
                        bg_painter.rect_filled(panel_full_rect, CornerRadius::ZERO, tp.bg_void);
                        crate::ui_kit::paint_ambient_panel_backdrop(
                            &bg_painter,
                            panel_full_rect,
                            tp.accent_primary,
                            self.elapsed,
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
                                    && reading_dim_backdrop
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
                                    && reading_dim_backdrop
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
                                if ion::is_ion_preset_active() {
                                    if !self.low_power_lite_mode
                                        && !ion_focus_solid
                                        && motion_mode != theme::MotionMode::Off
                                    {
                                        let is_home_calm = effective_ion_mode == ion::IonWindowMode::Home
                                            && !is_dense_ledger_or_form;
                                        let tide_intensity = if is_home_calm {
                                            0.92 * ion_backdrop_scale.max(0.45)
                                        } else {
                                            0.52 * ion_backdrop_scale.max(0.42)
                                        };
                                        let read_mask = if is_home_calm {
                                            if is_ion_reading_ctx { 0.55 } else { 0.25 }
                                        } else {
                                            0.80
                                        };
                                        soul_gfx::paint_ion_star_tide_backdrop(
                                            &bg_painter,
                                            panel_full_rect,
                                            &tp,
                                            self.ion_fluid.to_input(
                                                self.elapsed,
                                                tide_intensity,
                                                read_mask,
                                                motion_mode,
                                            ),
                                        );
                                    }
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
                                        let is_light_p3r = tp.is_light;
                                        if is_light_p3r {
                                            let raw = if effective_ion_mode
                                                == ion::IonWindowMode::Together
                                            {
                                                12.0_f32
                                            } else {
                                                8.0_f32
                                            };
                                            (raw + dense_together_boost * 0.55).min(48.0)
                                        } else {
                                            let raw = if p3r_bg_is_portrait {
                                                58.0_f32
                                            } else if effective_ion_mode
                                                == ion::IonWindowMode::Together
                                            {
                                                78.0_f32
                                            } else {
                                                64.0_f32
                                            };
                                            (raw + dense_together_boost).min(150.0)
                                        }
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
                                if cur_theme == ThemeId::P3rReload
                                    && self.tab == WorkspaceTab::Chat
                                    && self.chat.messages.is_empty()
                                    && effective_bg_src.is_some()
                                {
                                    // 5-stop 水平护字渐变纱（左护字右零遮挡，零全屏模糊，右侧人像 100% 锐利）
                                    let stops: [(f32, f32); 5] = if tp.is_light {
                                        [(0.0, 152.0), (0.28, 96.0), (0.46, 36.0), (0.60, 0.0), (1.0, 0.0)]
                                    } else {
                                        [(0.0, 196.0), (0.28, 132.0), (0.46, 48.0), (0.60, 0.0), (1.0, 0.0)]
                                    };
                                    let mut mesh = egui::Mesh::default();
                                    let w = panel_full_rect.width();
                                    let x0 = panel_full_rect.left();
                                    let y0 = panel_full_rect.top();
                                    let y1 = panel_full_rect.bottom();
                                    for (t, a) in stops {
                                        let x = x0 + w * t;
                                        let c = palette::with_alpha(tp.bg_void, a.round() as u8);
                                        mesh.colored_vertex(pos2(x, y0), c);
                                        mesh.colored_vertex(pos2(x, y1), c);
                                    }
                                    for i in 0..4u32 {
                                        let b = i * 2;
                                        mesh.add_triangle(b, b + 1, b + 2);
                                        mesh.add_triangle(b + 1, b + 3, b + 2);
                                    }
                                    bg_painter.add(egui::Shape::mesh(mesh));
                                }
                                }
                                if ion_reading && use_bg_image {
                                    crate::ion::tide_light(&bg_painter, panel_full_rect, &tp, bg_opacity * xfade_t);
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
                                // ION Style v3.0: 24px 工业微栅格与十字准星刻度
                                paint_24px_endfield_microgrid(&bg_painter, panel_full_rect, &tp);

                            }
                            ThemeId::EndfieldIndustrial => {
                                // 16 终末纪元 · Endfield：程序化高精工业坐标网底板 + 终末纪元 · P3R 专属海报壁纸（人物脸部黄金避让不裁头 + 高可读性战术暗角框架，严格 0Hz）
                                soul_gfx::paint_endfield_industrial_backdrop(
                                    &bg_painter,
                                    panel_full_rect,
                                    &tp,
                                    is_reading_surface,
                                    reading_dim_backdrop,
                                );
                                if let Some((bg_id, bg_sz)) = effective_bg_src {
                                    let wp_vis = if is_reading_surface && reading_dim_backdrop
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
                                            0.74,
                                            0.14,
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
                                        reading_dim_backdrop,
                                    );
                                }
                                // ION Style v3.0: 24px 工业微栅格与十字准星刻度
                                paint_24px_endfield_microgrid(&bg_painter, panel_full_rect, &tp);

                            }
                            ThemeId::WeaveLinenDay | ThemeId::WeaveIndigoNight => {
                                // 18 暖亚麻昼织 / 19 深海靛夜织：纯净织纸实底 + 极轻纸纹肌理，严保 AAA 阅读对比度
                                bg_painter.rect_filled(
                                    panel_full_rect,
                                    CornerRadius::ZERO,
                                    tp.surface_0,
                                );
                                if let Some(tex_id) = micro_tex_id {
                                    bg_painter.image(tex_id, panel_full_rect, tile_uv, Color32::from_rgba_unmultiplied(255, 255, 255, if tp.is_light { 4 } else { 3 }));
                                }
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
                                if let Some(tex_id) = micro_tex_id {
                                    bg_painter.image(tex_id, panel_full_rect, tile_uv, Color32::from_rgba_unmultiplied(255, 255, 255, 5));
                                }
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
                let apply_dir_slide = apply_tab_fade
                    && motion_mode == theme::MotionMode::Full
                    && !tp.archetype().uses_opacity_only_transition();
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
                        sync_v452_cross_module_links(
                            &mut self.panels,
                            &mut self.chat.inspector,
                            &mut self.governance_panel,
                            &mut self.last_synced_ledger_view,
                        );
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
                                        self.panels.refresh_memory_receipt();
                                        render_echo_panel(ui, &self.api, &mut self.panels, self.elapsed);
                                        sync_v452_cross_module_links(
                                            &mut self.panels,
                                            &mut self.chat.inspector,
                                            &mut self.governance_panel,
                                            &mut self.last_synced_ledger_view,
                                        );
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
                                    self.panels.refresh_memory_receipt();
                                    render_echo_panel(ui, &self.api, &mut self.panels, self.elapsed);
                                    sync_v452_cross_module_links(
                                        &mut self.panels,
                                        &mut self.chat.inspector,
                                        &mut self.governance_panel,
                                        &mut self.last_synced_ledger_view,
                                    );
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

        self.consume_workspace_actions();

        // 消费灵境左侧十六旗舰甲板点击动作（点击 CORE PRISM 开双光轨内核诊断窗 / 跳转工作台 / 试声）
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
            self.render_ion_gallery_dock(ctx);
        } else if self.pure_wallpaper_mode {
            self.render_pure_wallpaper_exit_pill(ctx);
        }

        // ── v2.6.0 / v3.2.0 实时情绪流光边框（MoodBorderBeam）& 320ms 棱镜虹光斜扫换魂转场 ──
        if !wallpaper_zen && !self.low_power_lite_mode && !ion_focus_solid {
            let mood_border_beam =
                theme::with_active_theme_overrides(|ov| ov.mood_border_beam);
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
            if mood_border_beam && !any_modal_open && !is_paper_theme {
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
            if self.ion_fluid.transition_t < 1.0
                && ion::active(&tp)
                && motion_mode == theme::MotionMode::Full
                && !self.low_power_lite_mode
                && !ion::is_focus_solid_canvas(self.effective_ion_window_mode())
            {
                let ion_tr_painter = ctx.layer_painter(egui::LayerId::new(
                    Order::Foreground,
                    Id::new("ion_droplet_transition_layer"),
                ));
                soul_gfx::aesthetics::paint_ion_droplet_transition_overlay(
                    &ion_tr_painter,
                    ctx.screen_rect(),
                    &tp,
                    self.ion_fluid.transition_t,
                    self.ion_fluid.transition_origin,
                );
                ctx.request_repaint();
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
                frame_scheduler::request_repaint_after_if_visible(ctx, Duration::from_millis(500));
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
            let other_modal_open = is_automated_capture_mode()
                || self.setup_wizard.open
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

/// `v4.5.2` 跨模块状态桥接：
/// 1) 刷新 `PanelsState::refresh_memory_receipt()` 并同步至 `RightInspectorState::sync_v452_snapshot`；
/// 2) 双向同步 `PanelsState::governance_ledger_view` <-> `GovernancePanelState::active_ledger_view`。
pub(crate) fn sync_v452_cross_module_links(
    panels: &mut panels::PanelsState,
    inspector: &mut workspace::right_inspector::RightInspectorState,
    governance: &mut GovernancePanelState,
    last_synced: &mut panels::GovernanceLedgerView,
) {
    panels.refresh_memory_receipt();
    let (echo_pulse_status, redacted_count, one_hop_active, one_hop_withdrawn) =
        panels.v452_inspector_snapshot();
    inspector.sync_v452_snapshot(
        echo_pulse_status,
        redacted_count,
        one_hop_active,
        one_hop_withdrawn,
    );

    let p_view = panels.governance_ledger_view;
    let g_view = governance.active_ledger_view;
    if p_view != *last_synced {
        governance.set_ledger_view(p_view);
        *last_synced = p_view;
    } else if g_view != *last_synced {
        panels.governance_ledger_view = g_view;
        *last_synced = g_view;
    }
}

pub(crate) fn is_automated_capture_mode_value(val: Option<&str>) -> bool {
    val.is_some_and(|s| !s.trim().is_empty())
}

pub(crate) fn is_automated_capture_mode() -> bool {
    is_automated_capture_mode_value(
        std::env::var("AGENT_SOUL_VERIFY_SCREENSHOTS_DIR")
            .ok()
            .as_deref(),
    )
}

const CRASH_LOG_MAX_BYTES: u64 = 2 * 1024 * 1024;

fn resolve_crash_log_path(exe: Option<&std::path::Path>, local_app_data: Option<&std::path::Path>) -> Option<PathBuf> {
    if let Some(path) = exe.and_then(std::path::Path::parent).map(|p| p.join("data").join("logs").join("desktop-crash.log")) { return Some(path); }
    local_app_data.map(|p| p.join("AgentSoul").join("desktop-crash.log"))
}

fn crash_log_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok();
    let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    resolve_crash_log_path(exe.as_deref(), local.as_deref())
}

fn append_crash_log(message: &str) {
    use std::io::Write;
    let Some(path) = crash_log_path() else { return; };
    let Some(parent) = path.parent() else { return; };
    if std::fs::create_dir_all(parent).is_err() { return; }
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > CRASH_LOG_MAX_BYTES) {
        let old = path.with_extension("log.old");
        let _ = std::fs::remove_file(&old);
        if std::fs::rename(&path, old).is_err() { let _ = std::fs::write(&path, b""); }
    }
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) { let _ = writeln!(file, "{message}"); }
}

fn install_crash_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let payload = info.payload().downcast_ref::<&str>().copied().or_else(|| info.payload().downcast_ref::<String>().map(String::as_str)).unwrap_or("non-string panic payload");
        let location = info.location().map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column())).unwrap_or_else(|| "unknown".to_owned());
        let thread = std::thread::current();
        let record = format!("
[panic] unix={:?} version={} thread={} location={} payload={}
backtrace:
{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default(), APP_VERSION, thread.name().unwrap_or("unnamed"), location, payload, std::backtrace::Backtrace::force_capture());
        append_crash_log(&record);
        previous(info);
    }));
}

#[cfg(test)]
mod crash_log_path_tests {
    use super::resolve_crash_log_path;
    #[test]
    fn executable_directory_path_is_preferred() {
        assert_eq!(resolve_crash_log_path(Some(std::path::Path::new("C:/app/desktop.exe")), Some(std::path::Path::new("C:/local-fallback"))), Some(std::path::PathBuf::from("C:/app/data/logs/desktop-crash.log")));
    }
    #[test]
    fn local_app_data_is_fallback() {
        assert_eq!(resolve_crash_log_path(None, Some(std::path::Path::new("C:/local"))), Some(std::path::PathBuf::from("C:/local/AgentSoul/desktop-crash.log")));
    }
}

fn main() {
    install_crash_panic_hook();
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

    let inspecting = is_automated_capture_mode();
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
        append_crash_log(&format!("[run_native error] unix={:?} version={} error={e}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default(), APP_VERSION));
        #[cfg(windows)]
        attach_parent_console_if_needed();
        eprintln!("启动原生 GPU 窗口失败: {e}");
        std::process::exit(4);
    }
}

