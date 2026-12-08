#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod affective;
mod api;
mod chat_panel;
mod command_palette;
mod config;
mod events_panel;
mod galaxy;
mod lifecycle;
mod liquid_glass;
mod live2d;
mod models;
mod notify;
mod panels;
mod self_check;
mod settings_panel;
mod soul_gfx;
mod soulrig_stage;
mod stage;
mod theme;
mod theme_center;
mod ui_assets;
mod ui_kit;
mod ui_motion;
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
use events_panel::{render_events_panel, EventsPanelAction, EventsPanelState};
use galaxy::{render_galaxy_stage, GalaxyDimension, GalaxyTelemetry};
use lifecycle::{
    load_desktop_theme_overrides_in_dir, load_desktop_theme_pref, load_workspace_layout_pref,
    resolve_desktop_prefs_dir, save_desktop_theme_overrides_in_dir, save_desktop_theme_pref,
    save_workspace_layout_pref, CoreLifecycle, GlobalHotkeyService, SingleInstanceGuard,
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
    render_cognitive_panel, render_committee_panel, render_dejavu_panel, render_dualcore_panel,
    render_echo_panel, render_federation_panel, render_plugins_panel, render_team_panel,
    render_vital_panel_with_state, EchoSubTab, PanelsState, VitalSubTab,
};
use settings_panel::{
    render_settings_panel_with_theme_center, render_setup_wizard_overlay, SettingsPanelState,
    SettingsSubTab,
};
use soulrig_stage::{
    ambient_light_for_palette, find_motion_spec, FloatingRigGlSlot, SoulRigStageController,
    BUILTIN_MOTION_SPECS, QUICK_COMPANION_MOTION_IDS,
};
use std::f32::consts::PI;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use theme::{
    active_palette, active_theme, active_theme_overrides, apply_theme_for,
    apply_theme_with_overrides, install_cjk_fonts, palette, set_active_theme,
    set_active_theme_overrides, BackdropMode, FontLoadReport, ThemeId, ThemeOverrides,
};
use theme_center::{ThemeCenterAction, ThemeCenterAssets, ThemeCenterState};
use ui_kit::{
    action_pill_button, layer_dock_pill, nav_pill_button, nav_pill_button_in_tray,
    paint_fading_hairline, paint_glass_panel_into_slot, paint_icon, paint_metric_ring,
    paint_pill_tray_into_slot, paint_radial_glow, paint_sparkline,
    paint_spring_nav_capsule_into_slot, paint_themed_control_surface, status_beacon,
    status_beacon_button, toggle_pill_switch, ControlRole, IconKind,
};

/// 供自检审计的全局固定 Chrome 文案清单（严禁出现任何易乱码 Unicode/Emoji 符号）
#[allow(dead_code)]
pub(crate) const CHROME_UI_LABELS: &[&str] = &[
    "AgentSoul",
    "星系·灵境",
    "灵境",
    "对话",
    "团队",
    "认知",
    "记忆",
    "体征",
    "ECHO",
    "既视感",
    "事件",
    "委员会",
    "插件·双核",
    "设置",
    "主题中心",
    "指令板 Ctrl+K",
    "微内核插件工坊",
    "Harness · 双核自愈 & MCP Hub",
    "跨平台联邦星图 & 自愈直投",
    "星系观测",
    "灵境 Live2D",
    "同步遥测",
    "同步",
    "关窗停 Core",
    "0 核球总览",
    "进入工作台",
    "返回核球总览",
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
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WorkspaceTab {
    Chat,       // ① 原生真 SSE 流式对话 & Antigravity 三栏超级工作台
    Stage,      // ② 星系·灵境双舞台
    Team,       // ③ 原生融合智能体团队指挥台 (Swarm x Committee)
    Cognitive,  // ④ 原生融合认知哨兵 (DejaVu 3.0 x HMM)
    Echo,       // ⑤ ECHO 记忆中枢 / 3D 星图 / 《墨》 / 索引 / 体检 / 日记
    Settings,   // ⑥ 13+ LLM DPAPI 配置 / 四界主题 / 手机配对 / 灵魂方舟
    // ── 通过左栏底部 Hub、Ctrl+K、星系舞台直达的扩展空间（零功能丢失） ──
    Vital,      // 体征全景 / 换气自愈 / 自主运行
    DejaVu,     // 既视感 3.0 插件详情台
    Events,     // Aurabot QQ / 唤醒台账 / 向你提问 / 事件出站
    Committee,  // 委员会插件详情台
    PluginsHub, // 插件工坊 / 双核自愈 & MCP Hub / 跨平台联邦星图
}

impl WorkspaceTab {
    /// 顶栏收口为 7 大核心空间（对话 / 灵境 / 团队 / 认知 / 记忆 / 事件 / 设置），
    /// 保留「事件（内置 Aurabot 控制面板 + QQ 打通）」直达入口，且在 1366/1440 屏下零截断。
    pub(crate) const ALL: [Self; 7] = [
        Self::Chat,
        Self::Stage,
        Self::Team,
        Self::Cognitive,
        Self::Echo,
        Self::Events,
        Self::Settings,
    ];

    pub(crate) const PLUGIN_TABS: [Self; 4] = [
        Self::Vital,
        Self::PluginsHub,
        Self::DejaVu,
        Self::Committee,
    ];

    pub(crate) fn label_zh(self) -> &'static str {
        match self {
            Self::Chat => "对话",
            Self::Stage => "灵境",
            Self::Team => "团队",
            Self::Cognitive => "认知",
            Self::Echo => "记忆",
            Self::Settings => "设置",
            Self::Vital => "体征",
            Self::DejaVu => "既视感",
            Self::Events => "事件",
            Self::Committee => "委员会",
            Self::PluginsHub => "插件·双核",
        }
    }

    pub(crate) fn icon(self) -> IconKind {
        match self {
            Self::Stage => IconKind::Galaxy,
            Self::Chat => IconKind::Sparkles,
            Self::Team => IconKind::FederationMesh,
            Self::Cognitive => IconKind::EyeDejaVu,
            Self::Vital => IconKind::VitalPulse,
            Self::Echo => IconKind::SearchEcho,
            Self::DejaVu => IconKind::EyeDejaVu,
            Self::Events => IconKind::CommitteeGroup,
            Self::Committee => IconKind::InkLedger,
            Self::PluginsHub => IconKind::PluginCube,
            Self::Settings => IconKind::ArkShield,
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
        match self {
            Self::Stage => crate::theme::active_palette().semantic_ok,
            Self::Chat => crate::theme::active_palette().semantic_info,
            Self::Team => crate::theme::active_palette().seal_red,
            Self::Cognitive => crate::theme::active_palette().semantic_ok,
            Self::Vital => crate::theme::active_palette().accent_highlight,
            Self::Echo => crate::theme::active_palette().accent_secondary,
            Self::DejaVu => crate::theme::active_palette().semantic_ok,
            Self::Events => crate::theme::active_palette().semantic_warn,
            Self::Committee => crate::theme::active_palette().seal_red,
            Self::PluginsHub => crate::theme::active_palette().seal_red,
            Self::Settings => crate::theme::active_palette().semantic_info,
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
            Self::Events => palette::mix_color(crate::theme::active_palette().semantic_warn, tp.accent_primary, 0.42, 255),
            Self::Committee => palette::mix_color(crate::theme::active_palette().seal_red, tp.accent_primary, 0.42, 255),
            Self::PluginsHub => {
                palette::mix_color(crate::theme::active_palette().accent_highlight, tp.accent_primary, 0.46, 255)
            }
            Self::Settings => palette::mix_color(tp.text_primary, tp.accent_secondary, 0.58, 255),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PluginsHubSubTab {
    Plugins,
    DualCore,
    Federation,
}

impl PluginsHubSubTab {
    pub(crate) const ALL: [Self; 3] = [Self::Plugins, Self::DualCore, Self::Federation];

    pub(crate) fn label_zh(self) -> &'static str {
        match self {
            Self::Plugins => "微内核插件工坊",
            Self::DualCore => "Harness · 双核自愈 & MCP Hub",
            Self::Federation => "跨平台联邦星图 & 自愈直投",
        }
    }

    fn icon(self) -> IconKind {
        match self {
            Self::Plugins => IconKind::PluginCube,
            Self::DualCore => IconKind::DualCoreShield,
            Self::Federation => IconKind::FederationMesh,
        }
    }

    fn accent(self) -> Color32 {
        match self {
            Self::Plugins => crate::theme::active_palette().accent_secondary,
            Self::DualCore => crate::theme::active_palette().semantic_warn,
            Self::Federation => crate::theme::active_palette().seal_red,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StageMode {
    Galaxy,
    Live2D,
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
    pending_passthrough_sync: bool,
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
            pending_passthrough_sync: false,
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

/// 悬浮桌宠按活跃度自适应帧率（毫秒）：
/// - 鼠标悬停 / HUD 淡隐过渡 / 速聊展开 / 动作抽屉展开 / 3D 动作与手势活跃 / 口型或轻语消息 → 16ms (60fps)；
/// - 穿透且纯微呼吸静默 → 100ms (~10fps)；普通微呼吸静默 → 66ms (~15fps)，告别无条件 GPU 空转！
pub(crate) fn compute_floating_repaint_interval_ms(
    hovered: bool,
    hud_animating: bool,
    quick_chat_open: bool,
    show_all_motions: bool,
    rig_needs_60fps: bool,
    voice_energy: f32,
    has_whisper: bool,
    passthrough: bool,
) -> u64 {
    if hovered
        || hud_animating
        || quick_chat_open
        || show_all_motions
        || rig_needs_60fps
        || voice_energy > 0.02
        || has_whisper
    {
        16
    } else if passthrough {
        100
    } else {
        66
    }
}

fn theme_icon_for(theme: ThemeId) -> IconKind {
    match theme {
        ThemeId::AbyssalBiolume => IconKind::Whale,
        ThemeId::ObsidianPrism => IconKind::Layers,
        ThemeId::SpatialAstralStudy => IconKind::MoonGlass,
        ThemeId::NeoCeladonEditorial => IconKind::CeladonLeaf,
        ThemeId::SunlitConservatory => IconKind::VitalPulse,
        ThemeId::AstrolabeLattice => IconKind::Galaxy,
        ThemeId::GoldenDuskStudy => IconKind::VoiceWave,
        ThemeId::GeminiStarcat => IconKind::Sparkles,
    }
}

struct AgentSoulApp {
    cfg: LaunchConfig,
    prefs_dir: PathBuf,
    api: ApiHub,
    lifecycle: CoreLifecycle,
    hotkey_service: GlobalHotkeyService,
    tray_icon: SystemTrayIcon,
    #[allow(dead_code)]
    font_report: FontLoadReport,
    spring_pool: ui_motion::SpringPool,
    saved_layout_prefs: WorkspaceLayoutPrefs,
    tab: WorkspaceTab,
    tab_fade_anim: f32, // 0.0 -> 1.0 (160ms ease-out 切页丝滑淡入)
    plugins_hub_tab: PluginsHubSubTab,
    stage_mode: StageMode,
    stage_transition: f32, // 0.0 = Galaxy, 1.0 = Live2D 一镜到底平滑过渡系数

    // 一镜到底六层聚焦与右侧毛玻璃抽屉动画状态
    focused_dim: Option<GalaxyDimension>,
    last_drawer_dim: Option<GalaxyDimension>,
    camera_zoom: f32,      // 0.0 总览 -> 1.0 聚焦平滑插值
    drawer_open_anim: f32, // 0.0 收起 -> 1.0 滑出展开

    // v2.0.0 迷你伴随态、独立无边框透明悬浮桌宠与全局 Alt+Space 灵犀极速唤起浮层状态
    companion_mode: bool,
    saved_normal_size: Vec2,
    companion_input: String,
    floating_companion_open: bool,
    floating_bridge: Arc<Mutex<FloatingCompanionState>>,
    floating_gl: FloatingRigGlSlot,
    floating_stage_ctrl: Arc<Mutex<stage::StageController>>,
    // v2.4 Cinema Rack Focus 双光轨内核诊断弹窗 & Live2D 模式下收敛六层星轨展开态
    kernel_diag_open: bool,
    live2d_layer_dock_expanded: bool,
    // v2.2 全局 Ctrl+K / Alt+Space 灵犀指令板 & 公私双轨美术资产缓存
    palette_state: CommandPaletteState,
    v22_assets: ui_assets::V22AssetLocator,
    v22_tex_cache: ui_assets::TextureLruCache,

    // 实时遥测状态（全部来自真实 HTTP API）
    online: bool,
    last_latency_ms: Option<u64>,
    latency_history: Vec<f32>,
    health: Option<HealthResponse>,
    status: Option<StatusResponse>,
    harnesses: Option<HarnessesResponse>,
    smooth_sessions: f32,
    elapsed: f32,
    last_poll: Instant,

    // 首启与形象同步一次性标志（防重复弹出或重复刷新）
    setup_wizard_auto_prompted: bool,
    initial_avatar_synced: bool,
    avatar_custom_active: bool,

    live2d_state: Live2DState,
    live2d_bank: Live2DTextureBank,
    soulrig: SoulRigStageController,
    stage_ctrl: stage::StageController,
    panels: PanelsState,
    chat: ChatPanelState,
    events: EventsPanelState,
    settings: SettingsPanelState,
    theme_center: ThemeCenterState,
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
    ) -> Self {
        // 1. 启动即加载持久化主题偏好与 5 轴定制覆写并同步 Visuals + Live2D 舞台
        let prefs_dir = resolve_desktop_prefs_dir(cfg.app_root.as_deref());
        let saved_theme = load_desktop_theme_pref(&prefs_dir);
        let saved_overrides = load_desktop_theme_overrides_in_dir(&prefs_dir);
        apply_theme_with_overrides(&cc.egui_ctx, saved_theme, &saved_overrides);

        let font_report = install_cjk_fonts(&cc.egui_ctx);
        // 第一时间绑定 egui::Context，确保真 SSE Token、全局热键与托盘激活 60FPS 即时重绘
        api.attach_egui_ctx(cc.egui_ctx.clone());
        hotkey_service.attach_egui_ctx(cc.egui_ctx.clone());
        tray_icon.attach_egui_ctx(cc.egui_ctx.clone());
        // 提示音与语音播报：后台订阅内核事件流（断线退避重连，连不上时轮询兜底）
        notify::init(&cfg.base_url, cfg.token.clone(), cc.egui_ctx.clone());

        let mut live2d_state = Live2DState::default();
        live2d_state.sync_theme(saved_theme);
        let mut live2d_bank = Live2DTextureBank::new(cfg.app_root.as_deref());
        live2d_bank.sync_theme(&cc.egui_ctx, saved_theme);

        // 初始化 Phase 3 原生实时 SoulRig 骨骼活体控制器与 soul_gfx OpenGL 3.3 图形内核
        let has_gl = cc.gl.is_some();
        soul_gfx::enable_gl_if_present(cc);
        liquid_glass::enable_gl_if_present(cc);
        let mut soulrig = SoulRigStageController::new(
            cfg.app_root.as_deref(),
            Some(&prefs_dir),
            has_gl,
        );
        // 默认主舞台优先呈现七曜专属 12 月正版高定微动立绘/视频（用户可在「切换形象」中随时一键开启 SoulRig 3D 骨骼实验态）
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
        // 启动即探一次已装插件清单，以便动态点亮「既视感」「委员会」等已激活插件工作台
        api.fetch_plugins();

        // 若本地目录缺某张立绘 PNG，异步走 /api/avatars/asset/default/<name>.png 优雅补齐
        let fallback_pairs: [(&'static str, &'static str, bool); 9] = [
            ("open", "base.png", live2d_bank.manifest.open.is_none()),
            ("blink", "eyesClosed.png", live2d_bank.manifest.blink.is_none()),
            ("talk", "mouthOpen.png", live2d_bank.manifest.talk.is_none()),
            ("alert", "alert.png", live2d_bank.manifest.alert.is_none()),
            ("happy", "happy.png", live2d_bank.manifest.happy.is_none()),
            ("think", "think.png", live2d_bank.manifest.think.is_none()),
            ("focus", "focus.png", live2d_bank.manifest.focus.is_none()),
            ("butterfly", "butterfly.png", live2d_bank.manifest.butterfly.is_none()),
            ("sleepy", "sleepy.png", live2d_bank.manifest.sleepy.is_none()),
        ];
        for (key, fname, missing) in fallback_pairs {
            if missing {
                api.fetch_avatar_asset_fallback(key, fname);
            }
        }

        let powertools =
            powertools::PowertoolsUi::new(&cfg.base_url, cfg.token.clone(), &prefs_dir);
        let v22_assets = ui_assets::V22AssetLocator::discover(cfg.app_root.as_deref());
        let mut stage_ctrl = stage::StageController::new(has_gl);
        sync_stage_controller_for_theme(&mut stage_ctrl, &v22_assets, saved_theme);
        let floating_stage_ctrl = Arc::new(Mutex::new(stage::StageController::new(has_gl)));
        let saved_layout_prefs = load_workspace_layout_pref(&prefs_dir);
        let mut chat = ChatPanelState::default();
        chat.configure_assets(cfg.app_root.as_deref(), None);
        chat.apply_layout_prefs(saved_layout_prefs);

        let theme_center = ThemeCenterState::new(saved_theme, saved_overrides.clone());
        Self {
            cfg,
            prefs_dir,
            api,
            lifecycle,
            hotkey_service,
            tray_icon,
            font_report,
            spring_pool: ui_motion::SpringPool::new(),
            saved_layout_prefs,
            tab: WorkspaceTab::Chat,
            tab_fade_anim: 1.0,
            plugins_hub_tab: PluginsHubSubTab::Plugins,
            stage_mode: StageMode::Galaxy,
            stage_transition: 0.0,
            focused_dim: None,
            last_drawer_dim: None,
            camera_zoom: 0.0,
            drawer_open_anim: 0.0,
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
            kernel_diag_open: false,
            live2d_layer_dock_expanded: false,
            palette_state: CommandPaletteState::default(),
            v22_assets,
            v22_tex_cache: ui_assets::TextureLruCache::new(),
            online: false,
            last_latency_ms: None,
            latency_history: Vec::with_capacity(24),
            health: None,
            status: None,
            harnesses: None,
            smooth_sessions: 0.0,
            elapsed: 0.0,
            last_poll: Instant::now(),
            setup_wizard_auto_prompted: false,
            initial_avatar_synced: false,
            avatar_custom_active: false,
            live2d_state,
            live2d_bank,
            soulrig,
            stage_ctrl,
            panels: PanelsState::default(),
            chat,
            events: EventsPanelState::default(),
            settings: SettingsPanelState::default(),
            theme_center,
            toast: None,
            powertools,
        }
    }

    fn sync_stage_actor(&mut self, target: ThemeId) {
        sync_stage_controller_for_theme(&mut self.stage_ctrl, &self.v22_assets, target);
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

    fn restart_or_probe_core(&mut self) {
        if self.lifecycle.is_spawned_by_self() {
            self.api.request_graceful_shutdown_blocking();
            self.lifecycle.shutdown_if_managed();
            self.lifecycle = CoreLifecycle::spawn_managed(&self.cfg);
            self.online = false;
            self.api.fetch_health();
            self.api.fetch_status();
            self.show_toast("已重新拉起托管 Core 进程，正在恢复连接…", true);
        } else {
            self.sync_realtime_now();
            self.show_toast(
                "当前为外部独立 Core（未由本窗托管），已触发全量重探与遥测刷新",
                true,
            );
        }
    }

    fn open_theme_center(&mut self) {
        self.settings.open_theme_center();
        self.switch_to_tab(WorkspaceTab::Settings);
    }

    fn apply_theme_live(&mut self, ctx: &egui::Context, target: ThemeId, overrides: &ThemeOverrides) {
        let clean = overrides.clone().sanitized();
        set_active_theme(target);
        set_active_theme_overrides(clean.clone());
        apply_theme_with_overrides(ctx, target, &clean);
        if clean.sync_avatar_on_theme_change {
            self.live2d_state.sync_theme(target);
            self.live2d_bank.sync_theme(ctx, target);
            self.sync_stage_actor(target);
        }
        ctx.request_repaint();
    }

    fn handle_theme_center_action(&mut self, ctx: &egui::Context, action: ThemeCenterAction) {
        match action {
            ThemeCenterAction::Preview { theme, overrides } => {
                self.apply_theme_live(ctx, theme, &overrides);
            }
            ThemeCenterAction::ApplyAndSave { theme, overrides } => {
                let clean = overrides.sanitized();
                if clean.sync_avatar_on_theme_change {
                    self.avatar_custom_active = false;
                }
                self.apply_theme_live(ctx, theme, &clean);
                let _ = save_desktop_theme_pref(&self.prefs_dir, theme);
                let _ = save_desktop_theme_overrides_in_dir(&self.prefs_dir, &clean);
                self.api.set_active_theme_remote(theme, &clean);
                self.show_toast(format!("已应用并保存 {}", theme.display_name()), true);
            }
            ThemeCenterAction::RevertPreview { theme, overrides } => {
                let clean = overrides.sanitized();
                self.apply_theme_live(ctx, theme, &clean);
                self.live2d_state.sync_theme(theme);
                self.live2d_bank.sync_theme(ctx, theme);
                self.sync_stage_actor(theme);
                self.show_toast(format!("已取消试穿并还原至 {}", theme.display_name()), true);
            }
            ThemeCenterAction::OpenStage => {
                self.stage_mode = StageMode::Live2D;
                self.switch_to_tab(WorkspaceTab::Stage);
            }
        }
    }

    fn apply_and_persist_theme(&mut self, ctx: &egui::Context, target: ThemeId) {
        let overrides = active_theme_overrides();
        let sync_avatar = overrides.sync_avatar_on_theme_change;
        if sync_avatar {
            self.avatar_custom_active = false;
        }
        set_active_theme(target);
        apply_theme_for(ctx, target);
        if sync_avatar {
            self.live2d_state.sync_theme(target);
            self.live2d_bank.sync_theme(ctx, target);
            self.sync_stage_actor(target);
        }
        self.theme_center
            .sync_external_committed(target, overrides.clone());
        let _ = save_desktop_theme_pref(&self.prefs_dir, target);
        self.api.set_active_theme_remote(target, &overrides);
        self.show_toast(format!("已切换至 {}", target.display_name()), true);
        ctx.request_repaint();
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
            ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(vec2(1024.0, 680.0)));
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(self.saved_normal_size));
            self.show_toast("已展开完整工作台主窗", true);
        }
        ctx.request_repaint();
    }

    fn open_lingxi_launcher(&mut self) {
        self.palette_state.open_launcher();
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

    fn unlock_floating_passthrough(&mut self, ctx: &egui::Context) {
        if let Ok(mut st) = self.floating_bridge.lock() {
            st.passthrough = false;
            st.pending_passthrough_sync = true;
            st.hud_alpha = 1.0;
        }
        ctx.send_viewport_cmd_to(
            ViewportId::from_hash_of("agentsoul_floating_companion"),
            ViewportCommand::MousePassthrough(false),
        );
        self.show_toast("已解除悬浮桌宠鼠标穿透，可继续互动拖拽", true);
        ctx.request_repaint();
    }

    /// 全局键盘快捷键：
    /// - 始终生效：`Ctrl+Shift+T` 循环切换 4 套视觉主题、`Ctrl+Shift+C` 切换无边框透明悬浮桌宠；
    /// - 非文本输入态：`Ctrl+1..9` 切换可见工作台、`Ctrl+N` 新建对话会话并直达对话台。
    fn handle_global_shortcuts(&mut self, ctx: &egui::Context) {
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
        let toggle_float = ctx.input_mut(|i| i.consume_key(shift_ctrl, Key::C));
        if toggle_float {
            self.toggle_floating_companion(ctx);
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

        if ctx.wants_keyboard_input() || self.palette_state.open || self.settings.wizard_open {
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
        self.panels.echo_sub_tab = EchoSubTab::Search;
        self.panels.open_busy = true;
        self.panels.open_ptr = Some(trimmed.clone());
        self.panels.open_error = None;
        self.switch_to_tab(WorkspaceTab::Echo);
        self.api.open_echo_ptr(trimmed);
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

    /// 顶栏收口为 6 大核心空间（对话 / 灵境 / 团队 / 认知 / 记忆 / 设置），
    /// 彻底消灭 1366/1440 屏下的挤压截断；经 Hub 进入扩展空间时临时温和显示当前扩展页以保返回路径。
    fn visible_workspace_tabs(&self) -> Vec<WorkspaceTab> {
        let mut tabs = WorkspaceTab::ALL.to_vec();
        if !tabs.contains(&self.tab) {
            tabs.push(self.tab);
        }
        tabs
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

    fn switch_to_tab(&mut self, tab: WorkspaceTab) {
        if self.tab != tab {
            self.tab_fade_anim = 0.0;
        }
        self.tab = tab;
        match tab {
            WorkspaceTab::Stage => {
                self.api.fetch_health();
                self.api.fetch_status();
                self.api.fetch_harnesses();
                self.api.fetch_ledger_stats();
                self.api.fetch_hmm_state(None);
                if self.live2d_state.available_avatars.is_empty() {
                    self.api.fetch_avatars();
                }
            }
            WorkspaceTab::Chat => {
                self.chat.ensure_loaded(&self.api);
                self.api.fetch_status();
            }
            WorkspaceTab::Team => {
                self.panels.team_loaded = true;
                self.api.fetch_team_overview();
                self.api.fetch_team_instances(
                    self.panels.team_filter.as_param().map(str::to_string),
                );
                if let Some((k, id)) = self.panels.team_selected.clone() {
                    self.api.fetch_team_detail(k, id);
                }
            }
            WorkspaceTab::Cognitive => {
                self.panels.cognitive_loaded = true;
                self.api.fetch_cognitive_overview(None);
                self.api.fetch_cognitive_timeline(
                    None,
                    self.panels.cognitive_timeline_source.clone(),
                    50,
                );
            }
            WorkspaceTab::Vital => {
                self.api.fetch_health();
                self.api.fetch_status();
                self.api.fetch_harnesses();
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
            WorkspaceTab::Echo => {
                self.api.fetch_ledger_stats();
                self.api.fetch_hmm_state(None);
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
                    EchoSubTab::Diary => {
                        self.api.fetch_diary_list();
                    }
                    EchoSubTab::StarMap => {
                        self.api.fetch_graph_topology(None, None);
                    }
                }
            }
            WorkspaceTab::DejaVu => {
                self.panels.dejavu_loaded = true;
                self.api.fetch_dejavu_status();
                self.api.fetch_dejavu_cards();
                self.api.fetch_dejavu_continuity_status();
                self.api.fetch_dejavu_seeds();
                self.api.fetch_dejavu_events(80);
            }
            WorkspaceTab::Events => {
                self.events.ensure_loaded(&self.api);
            }
            WorkspaceTab::Committee => {
                self.panels.committee_loaded = true;
                self.api.fetch_committee_overview();
                self.api.fetch_swarm_overview();
                if let Some(cid) = self.panels.committee_selected_id.clone() {
                    self.api.fetch_committee_graph(cid);
                }
            }
            WorkspaceTab::PluginsHub => {
                self.fetch_plugins_hub_subtab(self.plugins_hub_tab);
            }
            WorkspaceTab::Settings => {
                self.settings.ensure_loaded(&self.api);
                self.api.fetch_harnesses();
            }
        }
    }

    fn sync_realtime_now(&mut self) {
        self.api.fetch_health();
        self.api.fetch_status();
        self.api.fetch_harnesses();
        self.api.fetch_ledger_stats();
        self.api.fetch_hmm_state(None);
        match self.tab {
            WorkspaceTab::Stage => {
                self.api.fetch_avatars();
            }
            WorkspaceTab::Chat => {
                self.api.fetch_sessions();
                self.api.fetch_questions();
            }
            WorkspaceTab::Team => {
                self.api.fetch_team_overview();
                self.api.fetch_team_instances(
                    self.panels.team_filter.as_param().map(str::to_string),
                );
                if let Some((k, id)) = self.panels.team_selected.clone() {
                    self.api.fetch_team_detail(k, id);
                }
            }
            WorkspaceTab::Cognitive => {
                self.api.fetch_cognitive_overview(None);
                self.api.fetch_cognitive_timeline(
                    None,
                    self.panels.cognitive_timeline_source.clone(),
                    50,
                );
            }
            WorkspaceTab::Vital => {
                self.api.fetch_vitals();
                match self.panels.vital_sub_tab {
                    VitalSubTab::Overview => {}
                    VitalSubTab::Huanqi => {
                        self.api.fetch_huanqi_panel();
                        self.api.fetch_diagnose(None);
                        self.api.fetch_cleanup();
                    }
                    VitalSubTab::Autonomy => {
                        self.api.fetch_autonomy();
                        self.api.fetch_organs();
                    }
                }
            }
            WorkspaceTab::Echo => match self.panels.echo_sub_tab {
                EchoSubTab::Search => {}
                EchoSubTab::Hmm => {
                    self.api.fetch_hmm_candidates();
                }
                EchoSubTab::Ledger => {
                    self.api.fetch_ledger_list(
                        30,
                        self.panels.ledger_filter_type.clone(),
                        None,
                    );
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
                EchoSubTab::Diary => {
                    self.api.fetch_diary_list();
                }
                EchoSubTab::StarMap => {
                    self.api.fetch_graph_topology(None, None);
                }
            },
            WorkspaceTab::DejaVu => {
                self.api.fetch_dejavu_status();
                self.api.fetch_dejavu_cards();
                self.api.fetch_dejavu_continuity_status();
                self.api.fetch_dejavu_seeds();
                self.api.fetch_dejavu_events(80);
            }
            WorkspaceTab::Events => {
                self.events.refresh_all(&self.api);
            }
            WorkspaceTab::Committee => {
                self.api.fetch_committee_overview();
                self.api.fetch_swarm_overview();
                if let Some(cid) = self.panels.committee_selected_id.clone() {
                    self.api.fetch_committee_graph(cid);
                }
            }
            WorkspaceTab::PluginsHub => {
                self.fetch_plugins_hub_subtab(self.plugins_hub_tab);
            }
            WorkspaceTab::Settings => {
                self.settings.refresh_all(&self.api);
            }
        }
    }

    fn enter_dimension_workspace(&mut self, dim: GalaxyDimension) {
        match dim {
            GalaxyDimension::Echo => {
                self.panels.echo_sub_tab = EchoSubTab::Search;
                self.switch_to_tab(WorkspaceTab::Echo);
            }
            GalaxyDimension::Vital => self.switch_to_tab(WorkspaceTab::Vital),
            GalaxyDimension::Capability => {
                self.plugins_hub_tab = PluginsHubSubTab::Plugins;
                self.switch_to_tab(WorkspaceTab::PluginsHub);
            }
            GalaxyDimension::Archive => {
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
        let mut toggle_stage = false;

        ctx.input_mut(|i| {
            if i.consume_key(egui::Modifiers::NONE, Key::Tab) {
                toggle_stage = true;
            }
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

        if toggle_stage {
            self.stage_mode = match self.stage_mode {
                StageMode::Galaxy => StageMode::Live2D,
                StageMode::Live2D => StageMode::Galaxy,
            };
        }
        if let Some(target) = next_dim {
            if target.is_some() && self.focused_dim == target {
                self.set_focused_dim(None);
            } else {
                self.set_focused_dim(target);
            }
        }
    }

    fn drain_api_events(&mut self, ctx: &egui::Context) {
        while let Some(ev) = self.api.try_recv() {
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
                        self.online = h.ok;
                        self.last_latency_ms = Some(latency_ms);
                        self.latency_history.push(latency_ms as f32);
                        if self.latency_history.len() > 24 {
                            let overflow = self.latency_history.len() - 24;
                            self.latency_history.drain(0..overflow);
                        }
                        self.health = Some(h);
                    }
                    Err(_) => {
                        self.online = false;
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
                ApiEvent::EchoOpen { ptr, result } => {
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
                            act.error.clone().unwrap_or_else(|| "采纳操作被拒绝".to_string()),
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
            }
        }

        // ── 全量扩展事件泵（真 SSE 对话 / 事件与 Aurabot / 设置与向导 / ECHO / Vital / Live2D） ──
        while let Some(ev) = self.api.try_recv_ext() {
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

            match ev {
                ApiExtEvent::SetupStatus(Ok(st)) => {
                    if !st.completed && !self.setup_wizard_auto_prompted {
                        self.setup_wizard_auto_prompted = true;
                        self.settings.wizard_open = true;
                        self.api.fetch_llm_providers();
                        self.api.fetch_llm_models(None);
                    }
                }
                ApiExtEvent::Avatars(Ok(resp)) => {
                    self.live2d_state.apply_avatars_list(&resp);
                    if !self.initial_avatar_synced {
                        self.initial_avatar_synced = true;
                        let aid = resp.active_id.trim();
                        if !aid.is_empty()
                            && !matches!(
                                aid,
                                "default" | "yanqing-obsidian" | "deepseek-whale"
                            )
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
                ApiExtEvent::TurnStream(TurnStreamEvent::HmmPush {
                    ptr, snippet, ..
                })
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
                } if v.get("ok").and_then(|x| x.as_bool()) == Some(true) => {
                    self.api.fetch_sessions();
                    if self.chat.show_archived {
                        self.api.fetch_archived_sessions();
                    }
                }
                ApiExtEvent::LlmProviders(Ok(_)) => {
                    self.settings.flush_pending_requests(&self.api);
                }
                ApiExtEvent::QqConnect(Ok(ref r)) if r.ok => {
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
                    self.api.fetch_team_overview();
                    self.api.fetch_team_instances(
                        self.panels.team_filter.as_param().map(str::to_string),
                    );
                    self.api.fetch_team_detail(kind, id);
                }
                ApiExtEvent::CognitiveFeedback(Ok(ref r)) if r.ok => {
                    self.api.fetch_cognitive_overview(None);
                    self.api.fetch_cognitive_timeline(
                        None,
                        self.panels.cognitive_timeline_source.clone(),
                        50,
                    );
                }
                ApiExtEvent::ThemeSynced(res) => match res {
                    Ok(r) if r.ok => {
                        self.theme_center.remote_sync_status =
                            Some(("已同步 Core".to_string(), true));
                    }
                    _ => {
                        self.theme_center.remote_sync_status =
                            Some(("离线 · 仅本地持久化".to_string(), true));
                    }
                },
                _ => {}
            }
        }
    }

    fn poll_periodic(&mut self) {
        if self.last_poll.elapsed() < Duration::from_secs(5) {
            return;
        }
        self.last_poll = Instant::now();
        self.api.fetch_health();
        match self.tab {
            WorkspaceTab::Stage => {
                self.api.fetch_status();
                self.api.fetch_harnesses();
                self.api.fetch_ledger_stats();
                self.api.fetch_hmm_state(None);
            }
            WorkspaceTab::Chat => {
                self.api.fetch_status();
            }
            WorkspaceTab::Team => {
                if self.panels.team_auto_refresh {
                    self.api.fetch_team_overview();
                    self.api.fetch_team_instances(
                        self.panels.team_filter.as_param().map(str::to_string),
                    );
                    if let Some((k, id)) = self.panels.team_selected.clone() {
                        self.api.fetch_team_detail(k, id);
                    }
                }
            }
            WorkspaceTab::Cognitive => {
                self.api.fetch_cognitive_overview(None);
                self.api.fetch_cognitive_timeline(
                    None,
                    self.panels.cognitive_timeline_source.clone(),
                    50,
                );
            }
            WorkspaceTab::Vital => {
                self.api.fetch_status();
                self.api.fetch_harnesses();
                self.api.fetch_vitals();
            }
            WorkspaceTab::Echo => {
                self.api.fetch_ledger_stats();
                self.api.fetch_hmm_state(None);
                if self.panels.echo_sub_tab == EchoSubTab::IndexSync {
                    self.api.fetch_index_status();
                }
            }
            WorkspaceTab::DejaVu => {
                self.api.fetch_dejavu_status();
                self.api.fetch_dejavu_continuity_status();
            }
            WorkspaceTab::Events => {
                self.api.fetch_aurabot_status();
                self.api.fetch_aurabot_panel_state();
                self.api.fetch_waker();
                self.api.fetch_questions();
            }
            WorkspaceTab::Committee => {
                if self.panels.committee_auto_refresh {
                    self.api.fetch_committee_overview();
                    self.api.fetch_swarm_overview();
                    if let Some(cid) = self.panels.committee_selected_id.clone() {
                        self.api.fetch_committee_graph(cid);
                    }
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
                }
            },
            WorkspaceTab::Settings => {
                self.api.fetch_harnesses();
                self.api.fetch_pairing_status();
            }
        }
    }

    /// 渲染顶部七曜「一母多相」变形导航栏：
    /// - `02 SpatialAstralStudy`：完全透明无横条背景 + 正中央一枚 L1 Dual-Kawase 真毛玻璃大圆角悬浮灵动岛；
    /// - `01 ObsidianPrism`：碳黑终末战术顶栏 + 矢量翡翠棱镜标 + `AGENTSOUL // V4` + 无胖胶囊锐利底光条；
    /// - `03 NeoCeladonEditorial` & `08 SunlitConservatory`：暖宣纸/奶油纸顶栏 + `0.65px` 乌丝栏细线 + 衬线品牌字；
    /// - `09 AstrolabeLattice`：皇家深靛天文台 + 页签间 3px 纯矢量香槟菱形 + 6px 对称菱形香槟描边；
    /// - 全主题 Core 状态灯均可点击唤起 L2 Cinema Rack Focus 双光轨内核诊断总览弹窗！
    fn render_top_chrome(&mut self, ctx: &egui::Context, dt: f32) {
        let tp = active_palette();
        let cur_theme = active_theme();
        let active_accent = self.tab.accent();
        let mut switch_theme_to: Option<ThemeId> = None;
        let mut open_theme_center = false;
        let mut toggle_floating = false;
        let mut unlock_passthrough = false;
        let mut open_kernel_diag = false;
        let floating_open = self.floating_companion_open;
        let floating_passthrough = self.is_floating_passthrough();

        let is_astral_island = cur_theme == ThemeId::SpatialAstralStudy || tp.floating_island_chrome;
        let is_obsidian = cur_theme == ThemeId::ObsidianPrism;
        let is_paper_editorial = matches!(
            cur_theme,
            ThemeId::NeoCeladonEditorial | ThemeId::SunlitConservatory
        );
        let is_astrolabe = cur_theme == ThemeId::AstrolabeLattice;

        let top_h = if is_astral_island { 46.0 } else { 38.0 };
        let top_fill = if is_astral_island {
            Color32::TRANSPARENT
        } else if is_obsidian {
            Color32::from_rgb(0x09, 0x0C, 0x0E)
        } else if is_paper_editorial {
            tp.surface_0
        } else {
            tp.bg_chrome
        };

        let core_badge_full = if self.online {
            match self.last_latency_ms {
                Some(ms) => format!("Core :{} · {ms}ms", self.cfg.port),
                None => format!("Core :{} · 在线", self.cfg.port),
            }
        } else {
            "Core 离线".to_string()
        };
        let core_dot_col = if self.online {
            tp.semantic_ok
        } else {
            tp.semantic_err
        };

        // 02 星穹液璃：预取 2K 星夜背景供透明顶条做全屏坐标系无缝衔接
        let astral_bg_src = if is_astral_island {
            self.live2d_bank
                .backdrop_for_theme(cur_theme)
                .map(|h| (h.id(), h.size()))
                .or_else(|| {
                    self.v22_tex_cache
                        .load_theme_backdrop(ctx, &self.v22_assets, cur_theme)
                })
        } else {
            None
        };

        egui::TopBottomPanel::top("top_nav")
            .exact_height(top_h)
            .frame(
                Frame::NONE
                    .fill(top_fill)
                    .inner_margin(Margin::symmetric(12, if is_astral_island { 6 } else { 3 })),
            )
            .show(ctx, |ui| {
                let bar_rect = ui
                    .max_rect()
                    .expand2(vec2(12.0, if is_astral_island { 6.0 } else { 3.0 }));
                let screen_rect = ctx.screen_rect();

                // 02 星穹液璃：顶栏不画任何暗色通栏背景，无缝透出与工作区同源对齐的 2K 星夜背景
                if is_astral_island {
                    let p = ui.painter().with_clip_rect(bar_rect);
                    p.rect_filled(bar_rect, CornerRadius::ZERO, tp.bg_void);
                    if let Some((bg_id, bg_sz)) = astral_bg_src {
                        let uv = ui_assets::compute_cover_uv(screen_rect, bg_sz, 0.5, 0.5);
                        p.image(bg_id, screen_rect, uv, Color32::WHITE);
                        let veil_a = if self.tab == WorkspaceTab::Stage { 22 } else { 128 };
                        p.rect_filled(
                            bar_rect,
                            CornerRadius::ZERO,
                            palette::with_alpha(tp.bg_void, veil_a),
                        );
                    }
                } else {
                    let p = ui.painter();
                    let y_bot = bar_rect.bottom() - 0.5;
                    if is_paper_editorial {
                        // 03 / 08：纯净 0.65px 乌丝栏细墨线，零霓虹发光横条
                        p.line_segment(
                            [pos2(bar_rect.left(), y_bot), pos2(bar_rect.right(), y_bot)],
                            Stroke::new(0.65_f32, tp.hairline),
                        );
                    } else if is_astrolabe {
                        // 09 星象仪轨：0.75px 香槟金天文台细线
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
                        let glow_span = (bar_rect.width() * 0.52).clamp(200.0, 660.0);
                        paint_fading_hairline(
                            p,
                            bar_rect.center().x - glow_span * 0.5,
                            bar_rect.center().x + glow_span * 0.5,
                            y_bot,
                            1.15,
                            palette::mix_color(tp.accent_primary, active_accent, 0.45, 135),
                        );
                    }
                }

                let visible_tabs = self.visible_workspace_tabs();
                let tab_cnt = visible_tabs.len();
                let avail_w = ui.available_width();
                let compact = avail_w < 1380.0 || (tab_cnt > 7 && avail_w < 1520.0);
                let nav_compact = avail_w < 1260.0 || (tab_cnt > 7 && avail_w < 1420.0);
                let ultra_compact = avail_w < 1180.0 || (tab_cnt > 7 && avail_w < 1280.0);
                let show_seven_theme_pills =
                    !is_astral_island && avail_w >= 1420.0 && (tab_cnt <= 7 || avail_w >= 1560.0);

                // ── 02 星穹液璃专属：全透明顶条 + 正中央真毛玻璃大圆角灵动岛 + 右侧轻量微钮 ──
                if is_astral_island {
                    let est_island_w = (108.0
                        + tab_cnt as f32 * if nav_compact { 58.0 } else { 72.0 }
                        + if ultra_compact { 78.0 } else { 112.0 })
                    .min(avail_w - 190.0)
                    .max(420.0);
                    let est_right_w = if ultra_compact { 168.0 } else { 236.0 };
                    let ideal_left = ((avail_w - est_island_w) * 0.5).max(0.0);
                    let max_left = (avail_w - est_island_w - est_right_w).max(0.0);
                    let left_pad = ideal_left.min(max_left);

                    ui.horizontal_centered(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        if left_pad > 2.0 {
                            ui.add_space(left_pad);
                        }

                        // 正中央一枚 L1 Dual-Kawase 真毛玻璃大圆角灵动岛（含星标 + 7 页签 + Core 延迟点）
                        let island_slot = ui.painter().add(Shape::Noop);
                        let capsule_slot = ui.painter().add(Shape::Noop);
                        let mut active_tab_rect: Option<Rect> = None;

                        let island_inner = Frame::NONE
                            .inner_margin(Margin::symmetric(if nav_compact { 8 } else { 12 }, 3))
                            .show(ui, |ui| {
                                ui.horizontal_centered(|ui| {
                                    ui.spacing_mut().item_spacing.x =
                                        if nav_compact { 3.0 } else { 5.0 };

                                    // 岛内左端：星芒标 + AGENTSOUL（点击回灵境舞台）
                                    let (star_r, star_resp) =
                                        ui.allocate_exact_size(vec2(18.0, 20.0), Sense::click());
                                    if star_resp.hovered() {
                                        ctx.set_cursor_icon(CursorIcon::PointingHand);
                                    }
                                    paint_four_star_vec(
                                        ui.painter(),
                                        star_r.center(),
                                        6.5,
                                        tp.accent_highlight,
                                    );
                                    if star_resp
                                        .on_hover_text(format!("AgentSoul v{APP_VERSION} · 返回灵境舞台"))
                                        .clicked()
                                    {
                                        self.switch_to_tab(WorkspaceTab::Stage);
                                        self.set_focused_dim(None);
                                    }
                                    if !ultra_compact {
                                        let brand_resp = ui.add(
                                            egui::Label::new(
                                                ui_kit::bold_text("AGENTSOUL", 12.0, tp.text_primary)
                                                    .extra_letter_spacing(0.7),
                                            )
                                            .sense(Sense::click()),
                                        );
                                        if brand_resp.hovered() {
                                            ctx.set_cursor_icon(CursorIcon::PointingHand);
                                        }
                                        if brand_resp.clicked() {
                                            self.switch_to_tab(WorkspaceTab::Stage);
                                            self.set_focused_dim(None);
                                        }
                                    }
                                    paint_thin_vertical_sep(
                                        ui,
                                        16.0,
                                        palette::with_alpha(tp.border_glass, 115),
                                    );

                                    // 岛内中间：7 个导航页签
                                    for (idx, &tab) in visible_tabs.iter().enumerate() {
                                        let active = self.tab == tab;
                                        let resp = nav_pill_button_in_tray(
                                            ui,
                                            tab.icon(),
                                            tab.label_zh(),
                                            active,
                                            tab.accent(),
                                            nav_compact,
                                            self.elapsed,
                                        )
                                        .on_hover_text(format!(
                                            "{} (Ctrl+{})",
                                            tab.label_zh(),
                                            idx + 1
                                        ));
                                        if active {
                                            active_tab_rect = Some(resp.rect);
                                        }
                                        if resp.clicked() {
                                            self.switch_to_tab(tab);
                                        }
                                    }

                                    paint_thin_vertical_sep(
                                        ui,
                                        16.0,
                                        palette::with_alpha(tp.border_glass, 115),
                                    );

                                    // 岛内右端：可点击 Core 延迟呼吸点（点击开启 L2 双光轨诊断窗！）
                                    let island_core_txt = if self.online {
                                        match self.last_latency_ms {
                                            Some(ms) if !nav_compact => {
                                                format!("{} · {ms}MS", self.cfg.port)
                                            }
                                            Some(ms) => format!("{ms}ms"),
                                            None => "ONLINE".to_string(),
                                        }
                                    } else {
                                        "OFFLINE".to_string()
                                    };
                                    let c_galley = ui.painter().layout_no_wrap(
                                        island_core_txt,
                                        FontId::monospace(11.0),
                                        tp.text_primary,
                                    );
                                    let cw = (16.0 + c_galley.size().x + 8.0).ceil();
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
                                    let pulse = 0.5 + 0.5 * (self.elapsed * 2.8).sin();
                                    paint_radial_glow(
                                        ui.painter(),
                                        dc,
                                        6.5 + pulse * 2.0,
                                        core_dot_col,
                                        84,
                                    );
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
                                });
                            });

                        let island_rect = island_inner.response.rect;
                        let island_hover = ctx
                            .input(|i| i.pointer.hover_pos())
                            .filter(|&m| island_rect.expand(44.0).contains(m));
                        let mut island_style = soul_gfx::SdfSurfaceStyle::from_theme(
                            &tp,
                            Some((island_rect.height() * 0.5).clamp(14.0, 18.0)),
                            Some(palette::with_alpha(tp.bg_glass_strong, 174)),
                            Some(active_accent),
                            None,
                            true,
                            island_hover,
                        );
                        island_style.blur_layer = soul_gfx::BlurSourceLayer::L1StageBackdrop;
                        island_style.refraction_strength = 0.54;
                        island_style.shadow_blur = 14.0;
                        soul_gfx::paint_sdf_surface_into_slot(
                            ui.painter(),
                            island_slot,
                            island_rect,
                            &island_style,
                        );

                        if let Some(target) = active_tab_rect {
                            let nav_x = self.spring_pool.animate(
                                "top_nav_island_capsule_x",
                                target.left(),
                                target.left(),
                                ui_motion::SpringConfig::SNAPPY,
                            );
                            let nav_w = self
                                .spring_pool
                                .animate(
                                    "top_nav_island_capsule_w",
                                    target.width(),
                                    target.width(),
                                    ui_motion::SpringConfig::SNAPPY,
                                )
                                .max(28.0);
                            self.spring_pool
                                .tick_and_request_repaint(ctx, dt.clamp(0.001, 0.033));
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

                        // 右侧功能区：轻量半透液璃微钮（不喧宾夺主）
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 4.5;

                            if render_astral_micro_icon_btn(
                                ui,
                                IconKind::RefreshSync,
                                "",
                                tp.accent_secondary,
                                false,
                                self.elapsed,
                            )
                            .on_hover_text("同步：立即向 Core 拉取最新实时遥测")
                            .clicked()
                            {
                                self.sync_realtime_now();
                                self.show_toast("已触发实时遥测同步", true);
                            }

                            if render_astral_micro_icon_btn(
                                ui,
                                IconKind::VitalPulse,
                                "",
                                tp.accent_secondary,
                                self.powertools.dashboard_open(),
                                self.elapsed,
                            )
                            .on_hover_text("Powertools 仪表盘：请求遥测、用量热力图、模型健康与价格")
                            .clicked()
                            {
                                self.powertools.toggle_dashboard();
                            }

                            if floating_passthrough {
                                if render_astral_micro_icon_btn(
                                    ui,
                                    IconKind::Lock,
                                    "解穿透",
                                    tp.semantic_warn,
                                    true,
                                    self.elapsed,
                                )
                                .on_hover_text("解除悬浮桌宠鼠标点击穿透")
                                .clicked()
                                {
                                    unlock_passthrough = true;
                                }
                            }

                            if render_astral_micro_icon_btn(
                                ui,
                                IconKind::FloatingPet,
                                "",
                                if floating_open {
                                    tp.accent_highlight
                                } else {
                                    tp.accent_secondary
                                },
                                floating_open,
                                self.elapsed,
                            )
                            .on_hover_text("唤出/收起无边框透明置顶悬浮桌宠 (Ctrl+Shift+C)")
                            .clicked()
                            {
                                toggle_floating = true;
                            }

                            let next_theme = cur_theme.next();
                            if render_astral_micro_icon_btn(
                                ui,
                                IconKind::Sparkles,
                                "",
                                tp.accent_primary,
                                self.tab == WorkspaceTab::Settings
                                    && self.settings.sub_tab == SettingsSubTab::ThemeCenter,
                                self.elapsed,
                            )
                            .on_hover_text("主题中心：八曜旗舰画廊、实时试穿与五维混搭")
                            .clicked()
                            {
                                open_theme_center = true;
                            }

                            if render_astral_micro_icon_btn(
                                ui,
                                theme_icon_for(cur_theme),
                                if ultra_compact { "" } else { cur_theme.short_label_zh() },
                                tp.accent_highlight,
                                false,
                                self.elapsed,
                            )
                            .on_hover_text(format!(
                                "当前主题：{}\n点击或按 Ctrl+Shift+T 切换至「{}」",
                                cur_theme.display_name(),
                                next_theme.display_name()
                            ))
                            .clicked()
                            {
                                switch_theme_to = Some(next_theme);
                            }
                        });
                    });
                } else {
                    // ── 其余 6 套主题（01 玄曜 / 03 天青 / 08 温室 / 09 星象 / 04 鲸歌 / 10 暖暮）──
                    let est_brand_w = if ultra_compact {
                        116.0_f32
                    } else if compact {
                        164.0_f32
                    } else if is_obsidian || is_paper_editorial || is_astrolabe {
                        216.0_f32
                    } else {
                        178.0_f32
                    };
                    let per_tab_w = if nav_compact { 58.0_f32 } else { 74.0_f32 };
                    let est_nav_w = (tab_cnt as f32) * per_tab_w + 24.0;
                    let est_right_w = if ultra_compact {
                        if self.lifecycle.is_spawned_by_self() {
                            246.0_f32
                        } else {
                            198.0_f32
                        }
                    } else if compact {
                        if self.lifecycle.is_spawned_by_self() {
                            384.0_f32
                        } else {
                            304.0_f32
                        }
                    } else if self.lifecycle.is_spawned_by_self() {
                        616.0_f32
                    } else {
                        528.0_f32
                    };
                    let max_safe_gap = (avail_w - est_brand_w - est_nav_w - est_right_w).max(0.0);
                    let ideal_left_gap = ((avail_w - est_nav_w) * 0.5 - est_brand_w).max(0.0);
                    let lead_gap = ideal_left_gap.min(max_safe_gap).clamp(0.0, 140.0);

                    ui.horizontal_centered(|ui| {
                        ui.spacing_mut().item_spacing.x = if ultra_compact {
                            3.0
                        } else if compact {
                            4.0
                        } else {
                            6.0
                        };

                        // ── 左上角七曜差异化品牌区 ──
                        if is_obsidian {
                            // 01 玄曜棱镜：精致矢量翡翠棱镜标 + 等宽 AGENTSOUL // V4
                            let (pr, presp) =
                                ui.allocate_exact_size(vec2(22.0, 22.0), Sense::click());
                            if presp.hovered() {
                                ctx.set_cursor_icon(CursorIcon::PointingHand);
                            }
                            paint_emerald_prism_logo(ui.painter(), pr.center(), 9.0, tp.accent_primary);
                            if presp
                                .on_hover_text(format!("AgentSoul v{APP_VERSION} · 返回灵境舞台"))
                                .clicked()
                            {
                                self.switch_to_tab(WorkspaceTab::Stage);
                                self.set_focused_dim(None);
                            }
                            let lbl_txt = if ultra_compact {
                                "AGENTSOUL"
                            } else {
                                "AGENTSOUL // V4"
                            };
                            let lresp = ui.add(
                                egui::Label::new(
                                    RichText::new(lbl_txt)
                                        .font(FontId::monospace(if ultra_compact { 12.0 } else { 13.0 }))
                                        .color(tp.text_primary),
                                )
                                .sense(Sense::click()),
                            );
                            if lresp.hovered() {
                                ctx.set_cursor_icon(CursorIcon::PointingHand);
                            }
                            if lresp.clicked() {
                                self.switch_to_tab(WorkspaceTab::Stage);
                                self.set_focused_dim(None);
                            }
                        } else if cur_theme == ThemeId::NeoCeladonEditorial {
                            // 03 天青宋韵：迷你朱砂篆印标 + 衬线 AGENTSOUL · CELADON
                            let (sr, sresp) =
                                ui.allocate_exact_size(vec2(18.0, 18.0), Sense::click());
                            if sresp.hovered() {
                                ctx.set_cursor_icon(CursorIcon::PointingHand);
                            }
                            soul_gfx::stage_widgets::paint_cinnabar_seal_stamp(
                                ui.painter(),
                                sr.center(),
                                15.0,
                                tp.decor_seal,
                            );
                            if sresp
                                .on_hover_text(format!("AgentSoul v{APP_VERSION} · 返回灵境舞台"))
                                .clicked()
                            {
                                self.switch_to_tab(WorkspaceTab::Stage);
                                self.set_focused_dim(None);
                            }
                            let title = if ultra_compact {
                                "AGENTSOUL"
                            } else {
                                "AGENTSOUL · CELADON"
                            };
                            let lresp = ui.add(
                                egui::Label::new(
                                    RichText::new(title)
                                        .font(FontId::new(
                                            if ultra_compact { 13.0 } else { 14.5 },
                                            theme::serif_family_for(ctx),
                                        ))
                                        .color(tp.text_primary),
                                )
                                .sense(Sense::click()),
                            );
                            if lresp.hovered() {
                                ctx.set_cursor_icon(CursorIcon::PointingHand);
                            }
                            if lresp.clicked() {
                                self.switch_to_tab(WorkspaceTab::Stage);
                                self.set_focused_dim(None);
                            }
                        } else if cur_theme == ThemeId::SunlitConservatory {
                            // 08 白昼温室：鼠尾草清风标 + 衬线 AgentSoul · Conservatory
                            let (lr, lresp) =
                                ui.allocate_exact_size(vec2(20.0, 20.0), Sense::click());
                            if lresp.hovered() {
                                ctx.set_cursor_icon(CursorIcon::PointingHand);
                            }
                            paint_icon(
                                ui.painter(),
                                lr.center(),
                                15.0,
                                IconKind::CeladonLeaf,
                                tp.accent_primary,
                                self.elapsed,
                            );
                            if lresp.clicked() {
                                self.switch_to_tab(WorkspaceTab::Stage);
                                self.set_focused_dim(None);
                            }
                            let title = if ultra_compact {
                                "AgentSoul"
                            } else {
                                "AgentSoul · Conservatory"
                            };
                            let tresp = ui.add(
                                egui::Label::new(
                                    RichText::new(title)
                                        .font(FontId::new(
                                            if ultra_compact { 13.0 } else { 14.5 },
                                            theme::serif_family_for(ctx),
                                        ))
                                        .color(tp.text_primary),
                                )
                                .sense(Sense::click()),
                            );
                            if tresp.hovered() {
                                ctx.set_cursor_icon(CursorIcon::PointingHand);
                            }
                            if tresp.clicked() {
                                self.switch_to_tab(WorkspaceTab::Stage);
                                self.set_focused_dim(None);
                            }
                        } else if is_astrolabe {
                            // 09 星象仪轨：香槟菱形星标 + 天文台标题
                            let (ar, aresp) =
                                ui.allocate_exact_size(vec2(20.0, 20.0), Sense::click());
                            if aresp.hovered() {
                                ctx.set_cursor_icon(CursorIcon::PointingHand);
                            }
                            paint_diamond_outline_vec(
                                ui.painter(),
                                ar.center(),
                                6.8,
                                tp.accent_primary,
                                1.2,
                            );
                            ui.painter().circle_filled(ar.center(), 2.0, tp.accent_primary);
                            if aresp.clicked() {
                                self.switch_to_tab(WorkspaceTab::Stage);
                                self.set_focused_dim(None);
                            }
                            let title = if ultra_compact {
                                "AGENTSOUL"
                            } else {
                                "AGENTSOUL OBSERVATORY"
                            };
                            let tresp = ui.add(
                                egui::Label::new(
                                    RichText::new(title)
                                        .font(FontId::monospace(if ultra_compact { 11.5 } else { 12.0 }))
                                        .color(tp.accent_primary),
                                )
                                .sense(Sense::click()),
                            );
                            if tresp.hovered() {
                                ctx.set_cursor_icon(CursorIcon::PointingHand);
                            }
                            if tresp.clicked() {
                                self.switch_to_tab(WorkspaceTab::Stage);
                                self.set_focused_dim(None);
                            }
                        } else {
                            // 04 深海鲸歌 / 10 暖暮书斋：高定品牌图标 + AgentSoul + 版本微标
                            let (orb_rect, orb_resp) =
                                ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
                            if orb_resp.hovered() {
                                ctx.set_cursor_icon(CursorIcon::PointingHand);
                            }
                            let orb_hov = ctx.animate_bool_with_time(
                                orb_resp.id.with("brand_orb_hov"),
                                orb_resp.hovered(),
                                0.15,
                            );
                            let orb_breath = 0.5 + 0.5 * (self.elapsed * 1.9).sin();
                            let brand_col = tp.accent_highlight;
                            paint_radial_glow(
                                ui.painter(),
                                orb_rect.center(),
                                13.5 + orb_breath * 3.5 + orb_hov * 3.0,
                                brand_col,
                                (28.0 + 16.0 * orb_breath + 22.0 * orb_hov) as u8,
                            );
                            let brand_icon_rect =
                                Rect::from_center_size(orb_rect.center(), vec2(22.0, 22.0));
                            if let Some(brand_tex) =
                                self.v22_tex_cache.load_brand_icon_64(ctx, &self.v22_assets)
                            {
                                ui_assets::paint_rounded_image(
                                    ui.painter(),
                                    brand_icon_rect,
                                    brand_tex,
                                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                                    5.0,
                                    Color32::WHITE,
                                );
                            } else {
                                paint_icon(
                                    ui.painter(),
                                    orb_rect.center(),
                                    18.0,
                                    theme_icon_for(cur_theme),
                                    brand_col,
                                    self.elapsed,
                                );
                            }
                            if orb_resp
                                .on_hover_text(format!("AgentSoul v{APP_VERSION} · 返回灵境舞台"))
                                .clicked()
                            {
                                self.switch_to_tab(WorkspaceTab::Stage);
                                self.set_focused_dim(None);
                            }
                            ui.label(
                                ui_kit::bold_text(
                                    "AgentSoul",
                                    if ultra_compact { 13.0 } else { 14.5 },
                                    tp.text_primary,
                                )
                                .extra_letter_spacing(if ultra_compact { 0.1 } else { 0.4 }),
                            );
                            if !compact {
                                render_version_chip(ui, APP_VERSION);
                            }
                        }

                        ui.add_space(lead_gap);

                        // ── 中间主工作台导航区（01/03/08/09 彻底去胖胶囊托盘！） ──
                        let use_tray_shell = !is_obsidian && !is_paper_editorial && !is_astrolabe;
                        let tray_slot = ui.painter().add(Shape::Noop);
                        let capsule_slot = ui.painter().add(Shape::Noop);
                        let mut active_tab_rect: Option<Rect> = None;

                        let tray_inner = Frame::NONE
                            .inner_margin(Margin::symmetric(
                                if use_tray_shell {
                                    if nav_compact { 3 } else { 4 }
                                } else {
                                    0
                                },
                                if use_tray_shell { 2 } else { 0 },
                            ))
                            .show(ui, |ui| {
                                ui.horizontal_centered(|ui| {
                                    ui.spacing_mut().item_spacing.x =
                                        if nav_compact { 2.0 } else { 3.5 };
                                    for (idx, &tab) in visible_tabs.iter().enumerate() {
                                        if idx > 0 && is_astrolabe {
                                            // 09 星象仪轨：页签间手绘 3px 纯矢量香槟金菱形（零豆腐块！）
                                            let (dr, _) = ui.allocate_exact_size(
                                                vec2(8.0, 18.0),
                                                Sense::hover(),
                                            );
                                            paint_diamond_outline_vec(
                                                ui.painter(),
                                                dr.center(),
                                                3.0,
                                                palette::with_alpha(tp.accent_primary, 168),
                                                0.85,
                                            );
                                        } else if idx > 0 && is_obsidian && !nav_compact {
                                            paint_thin_vertical_sep(
                                                ui,
                                                12.0,
                                                palette::with_alpha(tp.hairline, 120),
                                            );
                                        }

                                        let active = self.tab == tab;
                                        let resp = nav_pill_button_in_tray(
                                            ui,
                                            tab.icon(),
                                            tab.label_zh(),
                                            active,
                                            tab.accent(),
                                            nav_compact,
                                            self.elapsed,
                                        )
                                        .on_hover_text(format!(
                                            "{} (Ctrl+{})",
                                            tab.label_zh(),
                                            idx + 1
                                        ));
                                        if active {
                                            active_tab_rect = Some(resp.rect);
                                        }
                                        if resp.clicked() {
                                            self.switch_to_tab(tab);
                                        }
                                    }
                                });
                            });

                        if use_tray_shell {
                            paint_pill_tray_into_slot(
                                ui.painter(),
                                tray_slot,
                                tray_inner.response.rect,
                                12.0,
                                active_accent,
                            );
                        }

                        if let Some(target) = active_tab_rect {
                            let nav_x = self.spring_pool.animate(
                                "top_nav_island_capsule_x",
                                target.left(),
                                target.left(),
                                ui_motion::SpringConfig::SNAPPY,
                            );
                            let nav_w = self
                                .spring_pool
                                .animate(
                                    "top_nav_island_capsule_w",
                                    target.width(),
                                    target.width(),
                                    ui_motion::SpringConfig::SNAPPY,
                                )
                                .max(28.0);
                            self.spring_pool
                                .tick_and_request_repaint(ctx, dt.clamp(0.001, 0.033));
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

                        // ── 右侧功能区（Core 状态灯升级为可点击 status_beacon_button 唤起 L2 诊断弹窗！） ──
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = if ultra_compact {
                                3.5
                            } else if compact {
                                4.5
                            } else {
                                6.5
                            };

                            if action_pill_button(
                                ui,
                                Some(IconKind::RefreshSync),
                                if compact { "" } else { "同步" },
                                tp.accent_secondary,
                                false,
                                self.elapsed,
                            )
                            .on_hover_text("同步：立即向 Core 拉取最新实时遥测")
                            .clicked()
                            {
                                self.sync_realtime_now();
                                self.show_toast("已触发实时遥测同步", true);
                            }

                            if action_pill_button(
                                ui,
                                Some(IconKind::VitalPulse),
                                if ultra_compact { "" } else { "仪表盘" },
                                tp.accent_secondary,
                                self.powertools.dashboard_open(),
                                self.elapsed,
                            )
                            .on_hover_text("Powertools 仪表盘：请求遥测、用量热力图、模型健康与价格")
                            .clicked()
                            {
                                self.powertools.toggle_dashboard();
                            }

                            let core_badge = if is_obsidian && !compact {
                                if self.online {
                                    match self.last_latency_ms {
                                        Some(ms) => format!("ACTIVE · {ms}MS"),
                                        None => "ACTIVE".to_string(),
                                    }
                                } else {
                                    "OFFLINE".to_string()
                                }
                            } else if compact {
                                if self.online {
                                    match self.last_latency_ms {
                                        Some(ms) => format!("{ms}ms"),
                                        None => "在线".to_string(),
                                    }
                                } else {
                                    "离线".to_string()
                                }
                            } else {
                                core_badge_full.clone()
                            };
                            if status_beacon_button(
                                ui,
                                &core_badge,
                                core_dot_col,
                                self.online,
                                self.elapsed,
                            )
                            .on_hover_text(format!(
                                "{core_badge_full}\n点击打开 L2 Cinema Rack Focus 内核诊断总览"
                            ))
                            .clicked()
                            {
                                open_kernel_diag = true;
                            }

                            if floating_passthrough {
                                if action_pill_button(
                                    ui,
                                    Some(IconKind::Lock),
                                    if ultra_compact { "" } else { "解穿透" },
                                    tp.semantic_warn,
                                    true,
                                    self.elapsed,
                                )
                                .on_hover_text("悬浮桌宠当前为点击穿透态，点击立即恢复拖拽与触控交互")
                                .clicked()
                                {
                                    unlock_passthrough = true;
                                }
                            }

                            let float_label = if ultra_compact {
                                ""
                            } else if compact {
                                "桌宠"
                            } else {
                                "悬浮桌宠"
                            };
                            if action_pill_button(
                                ui,
                                Some(IconKind::FloatingPet),
                                float_label,
                                if floating_open {
                                    tp.accent_highlight
                                } else {
                                    tp.accent_secondary
                                },
                                floating_open,
                                self.elapsed,
                            )
                            .on_hover_text(format!(
                                "唤出/收起无边框透明置顶悬浮桌宠 (Ctrl+Shift+C)\n与主工作台并存 · 拖曳人物即可移动位置\n{core_badge_full}"
                            ))
                            .clicked()
                            {
                                toggle_floating = true;
                            }

                            if action_pill_button(
                                ui,
                                Some(IconKind::Sparkles),
                                if compact { "" } else { "主题中心" },
                                tp.accent_primary,
                                self.tab == WorkspaceTab::Settings
                                    && self.settings.sub_tab == SettingsSubTab::ThemeCenter,
                                self.elapsed,
                            )
                            .on_hover_text("主题中心：八曜旗舰画廊、实时试穿与五维混搭")
                            .clicked()
                            {
                                open_theme_center = true;
                            }

                            if show_seven_theme_pills {
                                let pill_slot = ui.painter().add(Shape::Noop);
                                let pill_inner = Frame::NONE
                                    .inner_margin(Margin::symmetric(3, 2))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 1.5;
                                            for theme in ThemeId::ALL {
                                                let is_cur = cur_theme == theme;
                                                let t_pal = theme.palette();
                                                let (r, resp) = ui.allocate_exact_size(
                                                    vec2(20.0, 20.0),
                                                    Sense::click(),
                                                );
                                                if resp.hovered() {
                                                    ctx.set_cursor_icon(CursorIcon::PointingHand);
                                                }
                                                let hov = ctx.animate_bool_with_time(
                                                    resp.id.with("theme_dot_hov"),
                                                    resp.hovered(),
                                                    0.12,
                                                );
                                                if ui.is_rect_visible(r) {
                                                    let pt = ui.painter();
                                                    let cr = CornerRadius::same(if tp.is_light {
                                                        4
                                                    } else if tp.use_chamfer {
                                                        2
                                                    } else {
                                                        10
                                                    });
                                                    if is_cur {
                                                        pt.rect_filled(
                                                            r,
                                                            cr,
                                                            palette::mix_color(
                                                                tp.bg_elevated,
                                                                t_pal.accent_highlight,
                                                                0.28,
                                                                236,
                                                            ),
                                                        );
                                                        pt.rect_stroke(
                                                            r,
                                                            cr,
                                                            Stroke::new(
                                                                1.1_f32,
                                                                palette::with_alpha(
                                                                    t_pal.accent_highlight,
                                                                    215,
                                                                ),
                                                            ),
                                                            StrokeKind::Inside,
                                                        );
                                                    } else if hov > 0.02 {
                                                        pt.rect_filled(
                                                            r,
                                                            cr,
                                                            palette::with_alpha(
                                                                t_pal.accent_primary,
                                                                (44.0 * hov) as u8,
                                                            ),
                                                        );
                                                    }
                                                    let drew_badge =
                                                        ui_assets::paint_context_atlas_badge(
                                                            ui.ctx(),
                                                            pt,
                                                            r.shrink(2.5),
                                                            theme.badge_id(),
                                                            4.0,
                                                            Color32::WHITE,
                                                        );
                                                    if !drew_badge {
                                                        let ic_col = if is_cur {
                                                            t_pal.accent_highlight
                                                        } else {
                                                            palette::mix_color(
                                                                tp.text_secondary,
                                                                t_pal.accent_highlight,
                                                                0.45 + 0.55 * hov,
                                                                255,
                                                            )
                                                        };
                                                        paint_icon(
                                                            pt,
                                                            r.center(),
                                                            12.0,
                                                            theme_icon_for(theme),
                                                            ic_col,
                                                            self.elapsed,
                                                        );
                                                    }
                                                }
                                                if resp
                                                    .on_hover_text(format!(
                                                        "{} (Ctrl+Shift+T 循环切换)",
                                                        theme.display_name()
                                                    ))
                                                    .clicked()
                                                    && !is_cur
                                                {
                                                    switch_theme_to = Some(theme);
                                                }
                                            }
                                        });
                                    });
                                paint_pill_tray_into_slot(
                                    ui.painter(),
                                    pill_slot,
                                    pill_inner.response.rect,
                                    12.0,
                                    tp.accent_highlight,
                                );
                            } else {
                                let next_theme = cur_theme.next();
                                let theme_tip = format!(
                                    "当前主题：{}\n点击或按 Ctrl+Shift+T 切换至「{}」",
                                    cur_theme.display_name(),
                                    next_theme.display_name()
                                );
                                if action_pill_button(
                                    ui,
                                    Some(theme_icon_for(cur_theme)),
                                    if ultra_compact {
                                        ""
                                    } else {
                                        cur_theme.short_label_zh()
                                    },
                                    tp.accent_highlight,
                                    true,
                                    self.elapsed,
                                )
                                .on_hover_text(theme_tip)
                                .clicked()
                                {
                                    switch_theme_to = Some(next_theme);
                                }
                            }

                            if self.lifecycle.is_spawned_by_self() {
                                let stop_lbl = if ultra_compact {
                                    ""
                                } else {
                                    "关窗停 Core"
                                };
                                toggle_pill_switch(
                                    ui,
                                    &mut self.lifecycle.stop_on_exit,
                                    stop_lbl,
                                    tp.semantic_ok,
                                )
                                .on_hover_text("关闭窗口时自动停止本客户端托管启动的 Core 进程");
                            }
                        });
                    });
                }
            });

        if open_kernel_diag {
            self.open_kernel_diagnostics();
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
            ThemeId::NeoCeladonEditorial | ThemeId::SunlitConservatory
        );
        let is_astrolabe = cur_theme == ThemeId::AstrolabeLattice;

        let mut open_web_clicked = false;
        let mut open_lingxi_clicked = false;
        let global_hk = self.hotkey_service.is_registered();

        let bottom_fill = if is_obsidian {
            Color32::from_rgb(0x09, 0x0C, 0x0E)
        } else if is_paper {
            tp.surface_0
        } else {
            tp.bg_chrome
        };

        egui::TopBottomPanel::bottom("bottom_status")
            .exact_height(26.0)
            .frame(
                Frame::NONE
                    .fill(bottom_fill)
                    .inner_margin(Margin::symmetric(12, 2)),
            )
            .show(ctx, |ui| {
                let bar_rect = ui.max_rect().expand2(vec2(12.0, 2.0));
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

                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;

                    if is_obsidian {
                        // 01 玄曜终末战术左下状态列
                        let (pr, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                        paint_emerald_prism_logo(ui.painter(), pr.center(), 6.0, tp.accent_primary);
                        let sys_txt = if self.online {
                            format!("SYSTEM ONLINE · STABLE v{APP_VERSION}")
                        } else {
                            format!("SYSTEM STANDBY · v{APP_VERSION}")
                        };
                        ui.label(
                            RichText::new(sys_txt)
                                .font(FontId::monospace(11.0))
                                .color(tp.text_secondary),
                        );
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
                        render_micro_dot(ui);
                        render_micro_badge(
                            ui,
                            Some(IconKind::Layers),
                            &self.lifecycle.status_label(),
                            tp.text_secondary,
                            self.elapsed,
                        );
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
                        "指令板 Ctrl+K",
                        tp.accent_primary,
                        self.elapsed,
                    )
                    .on_hover_text(hk_tip)
                    .clicked()
                    {
                        open_lingxi_clicked = true;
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
                Ok(()) => self.show_toast(format!("已在默认浏览器打开 {}", self.cfg.base_url), true),
                Err(e) => self.show_toast(format!("打开 Web 面板失败: {e}"), false),
            }
        }
        if open_lingxi_clicked {
            self.open_lingxi_launcher();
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
                    ui.painter()
                        .circle_filled(dot_r.center(), 4.2, status_col);
                    ui.label(
                        crate::ui_kit::bold_text(cur_theme.display_name(), 12.5, tp.text_primary),
                    );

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
                        if action_pill_button(
                            ui,
                            Some(t_icon),
                            "",
                            t_col,
                            false,
                            self.elapsed,
                        )
                        .on_hover_text(format!("一键切换至 {}", cur_theme.next().display_name()))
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
        let latest_reply: Option<(String, bool)> = self
            .chat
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
                        let enter_hit = resp.lost_focus()
                            && ui.input(|i| i.key_pressed(Key::Enter));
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

    /// 渲染全局 / 应用内 `Ctrl+K` / `Alt+Space` Command Palette（融合升级灵犀极速唤起）：
    /// - 居中 `620px` Liquid Glass 液态玻璃浮窗 + Raycast `kbd_chip` 键帽
    /// - 全键盘 `Up/Down/Enter/Tab/Esc` 模糊检索（会话 / Slash 命令 / 四界主题 / 工作台 / ECHO / 3D 动作）
    /// - 四界主题实时无闪预览，`Esc` 或点击外部无痕还原原主题
    fn render_lingxi_launcher_overlay(&mut self, ctx: &egui::Context) {
        if !self.palette_state.open {
            return;
        }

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
                    self.sync_realtime_now();
                    self.show_toast("已通过灵犀指令板触发全站实时同步", true);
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

        for cmd in cmds {
            match cmd {
                FloatingCmd::SetLook(nx, ny) => {
                    self.live2d_state.target_look_x = nx.clamp(-1.0, 1.0);
                    self.live2d_state.target_look_y = ny.clamp(-1.0, 1.0);
                }
                FloatingCmd::InteractNormalized(nx, ny) => {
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
                        self.live2d_state.show_bubble_silent("收到，正在为你处理…", 3.2);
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
                        st.pending_passthrough_sync = true;
                        st.passthrough
                    } else {
                        false
                    };
                    if now_pass {
                        self.show_toast(
                            "悬浮桌宠已开启点击穿透，可点主窗「解穿透」或按 Ctrl+Shift+C 恢复",
                            true,
                        );
                    } else {
                        self.show_toast("悬浮桌宠已恢复触控与拖拽交互", true);
                    }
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

        let use_soulrig = self.soulrig.is_render_active();
        let frame_pair = if use_soulrig {
            if stage_evaluated_this_frame {
                self.soulrig.latest_evaluated_frame().or_else(|| {
                    self.soulrig
                        .evaluate_frame_shared(ctx.cumulative_pass_nr(), &self.live2d_state, dt)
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
        aff_mod.blush_boost = aff_mod.blush_boost.max(self.live2d_state.blush_alpha.clamp(0.0, 1.0));
        if matches!(self.live2d_state.action, Live2DAction::Happy | Live2DAction::Butterfly) {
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
            st.whisper = active_whisper;
            st.active_motion_id = active_motion_id;
            st.rig_needs_60fps = rig_needs_60fps;
            st.elapsed = self.elapsed;
        }

        let bridge = Arc::clone(&self.floating_bridge);
        let gl_slot = self.floating_gl.clone();
        let floating_stage = Arc::clone(&self.floating_stage_ctrl);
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
                if st.pending_passthrough_sync {
                    st.pending_passthrough_sync = false;
                    vp_ctx.send_viewport_cmd(ViewportCommand::MousePassthrough(st.passthrough));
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

                    let p = ui.painter();

                    // 2. 极轻柔透明月晕光环（绝无不透明黑色矩形底）
                    let aura_center = pos2(full.center().x, full.center().y + full.height() * 0.14);
                    let breath = 0.5 + 0.5 * (elapsed * 1.8).sin();
                    let aura_r = (full.width().min(full.height()) * 0.36) * (1.0 + 0.10 * v_energy);
                    paint_radial_glow(
                        p,
                        aura_center,
                        aura_r * 1.18,
                        tp.accent_primary,
                        (18.0 + 30.0 * v_energy + 8.0 * breath) as u8,
                    );
                    if v_energy > 0.05 {
                        p.circle_stroke(
                            aura_center,
                            aura_r * (0.78 + 0.14 * v_energy),
                            Stroke::new(
                                1.5_f32 + 1.0_f32 * v_energy,
                                palette::with_alpha(
                                    tp.accent_highlight,
                                    (55.0 + 135.0 * v_energy).min(215.0) as u8,
                                ),
                            ),
                        );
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
                            Stroke::new(
                                1.0_f32,
                                palette::with_alpha(tp.accent_highlight, 155),
                            ),
                            StrokeKind::Inside,
                        );
                        let text_clip = bubble_rect.shrink2(vec2(10.0, 6.0));
                        let clipped_p = p.with_clip_rect(text_clip);
                        let text_x = bubble_rect.center().x - galley.size().x * 0.5;
                        let text_y = (bubble_rect.center().y - galley.size().y * 0.5)
                            .max(text_clip.top());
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
                                                        RichText::new("拖动")
                                                            .size(11.0)
                                                            .color(palette::with_alpha(
                                                                tp.accent_secondary,
                                                                a_txt,
                                                            )),
                                                    )
                                                    .sense(Sense::drag()),
                                                )
                                                .on_hover_text("按住此处或人物身体即可自由拖动");
                                            if drag_resp.drag_started() {
                                                vp_ctx.send_viewport_cmd(
                                                    ViewportCommand::StartDrag,
                                                );
                                            }
                                            if floating_hud_chip(
                                                ui,
                                                "穿透",
                                                passthrough,
                                                crate::theme::active_palette().semantic_warn,
                                                hud_alpha,
                                            )
                                            .on_hover_text("开启鼠标点击穿透（主窗或 Ctrl+Shift+C 恢复）")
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
                                                    let input_w = (full.width() - 92.0).clamp(138.0, 230.0);
                                                    let resp = ui.add_sized(
                                                        vec2(input_w, 24.0),
                                                        egui::TextEdit::singleline(&mut draft)
                                                            .hint_text("说一句话直达对话 (Enter)...")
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
                                                            st.cmds.push(FloatingCmd::SendQuickChat(clean));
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
                                                        let active = active_mid.as_deref()
                                                            == Some(spec.id);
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
                                                                if active && spec.id != "free_idle" {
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
                                                .on_hover_text("一键呼出透明速聊输入条，直达主对话会话")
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
                                                                st.cmds.push(
                                                                    FloatingCmd::StopMotion,
                                                                );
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

            // 悬浮桌宠按活跃度自适应帧率（静止/微呼吸降频节电，悬停/速聊/动作/口型/气泡 60fps）
            let interval_ms = compute_floating_repaint_interval_ms(
                hovered,
                hud_animating,
                quick_chat_open,
                show_all,
                rig_needs_60,
                v_energy,
                whisper.is_some(),
                passthrough,
            );
            if let Ok(mut st) = bridge.lock() {
                st.last_active_60fps = interval_ms <= 16;
            }
            vp_ctx.request_repaint_after(Duration::from_millis(interval_ms));
        });
    }

    /// 渲染舞台顶部悬浮双舞台切换胶囊（「星系观测」↔「灵境 Live2D」+ Tab 提示 + 暗玻璃同步按钮）
    fn render_floating_stage_switcher(&mut self, ctx: &egui::Context, stage_rect: Rect) {
        let accent = match self.stage_mode {
            StageMode::Galaxy => crate::theme::active_palette().semantic_ok,
            StageMode::Live2D => crate::theme::active_palette().accent_secondary,
        };
        egui::Area::new(Id::new("stage_mode_floating_bar"))
            .order(Order::Foreground)
            .anchor(
                Align2::CENTER_TOP,
                vec2(0.0, stage_rect.top() + 12.0),
            )
            .interactable(true)
            .show(ctx, |ui| {
                let bg_slot = ui.painter().add(Shape::Noop);
                let inner = Frame::NONE
                    .inner_margin(Margin::symmetric(8, 5))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;

                            let g_active = self.stage_mode == StageMode::Galaxy;
                            if nav_pill_button(
                                ui,
                                IconKind::Galaxy,
                                "星系观测",
                                g_active,
                                crate::theme::active_palette().semantic_ok,
                                self.elapsed,
                            )
                            .clicked()
                            {
                                self.stage_mode = StageMode::Galaxy;
                            }

                            let l_active = self.stage_mode == StageMode::Live2D;
                            if nav_pill_button(
                                ui,
                                IconKind::Butterfly,
                                "灵境 Live2D",
                                l_active,
                                crate::theme::active_palette().accent_secondary,
                                self.elapsed,
                            )
                            .clicked()
                            {
                                self.stage_mode = StageMode::Live2D;
                            }

                            render_kbd_chip(ui, "Tab");

                            let tp = active_palette();
                            let (sep, _) = ui.allocate_exact_size(vec2(1.0, 18.0), Sense::hover());
                            ui.painter().line_segment(
                                [sep.center_top(), sep.center_bottom()],
                                Stroke::new(1.0_f32, palette::with_alpha(tp.border_glass, 96)),
                            );

                            if action_pill_button(
                                ui,
                                Some(IconKind::RefreshSync),
                                "同步遥测",
                                tp.accent_secondary,
                                false,
                                self.elapsed,
                            )
                            .clicked()
                            {
                                self.sync_realtime_now();
                                self.show_toast("已同步星系与 Core 实时遥测", true);
                            }
                        });
                    });
                let tp_sw = active_palette();
                let sw_style = soul_gfx::SdfSurfaceStyle::from_theme(
                    &tp_sw,
                    None,
                    Some(tp_sw.bg_glass_strong),
                    Some(accent),
                    None,
                    !tp_sw.is_light,
                    ctx.input(|i| i.pointer.hover_pos())
                        .filter(|&m| inner.response.rect.expand(42.0).contains(m)),
                );
                soul_gfx::paint_sdf_surface_into_slot(
                    ui.painter(),
                    bg_slot,
                    inner.response.rect,
                    &sw_style,
                );
            });
    }

    /// 渲染底部悬浮 Soul 六层一镜到底快捷胶囊条：
    /// - `StageMode::Galaxy`（星系观测）模式下常驻底中，支持 `0..6 / Esc`；
    /// - `StageMode::Live2D`（灵境 Live2D）模式下自动收敛为左下安全区轻量触发钮，绝不横切右侧 55% 角色裙摆！
    fn render_floating_layer_dock(&mut self, ctx: &egui::Context, stage_rect: Rect) -> f32 {
        let tp = active_palette();
        let dock_accent = self
            .focused_dim
            .map(|d| d.base_color())
            .unwrap_or(tp.accent_highlight);

        // Live2D 模式下默认收敛为左上角（双舞台切换条左侧）极简「六层星轨」展开钮，彻底撤出右侧角色裙摆区！
        if self.stage_mode == StageMode::Live2D && self.stage_transition >= 0.5 {
            let mut expanded = self.live2d_layer_dock_expanded;
            egui::Area::new(Id::new("soul_six_layer_live2d_trigger"))
                .order(Order::Foreground)
                .fixed_pos(pos2(stage_rect.left() + 28.0, stage_rect.top() + 14.0))
                .interactable(true)
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let lbl = if expanded { "收起星轨" } else { "六层星轨" };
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
                        if expanded {
                            let bg_slot = ui.painter().add(Shape::Noop);
                            let inner = Frame::NONE
                                .inner_margin(Margin::symmetric(6, 4))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 3.0;
                                        for (idx, dim) in GalaxyDimension::ALL.into_iter().enumerate() {
                                            let status_col = self.dimension_status_color(dim);
                                            let active = self.focused_dim == Some(dim);
                                            let tip = format!("{} (快捷键 {})", dim.label(), idx + 1);
                                            if layer_dock_pill(
                                                ui,
                                                dim.short_zh(),
                                                status_col,
                                                active,
                                                dim.base_color(),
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
            return 14.0;
        }

        let galaxy_pad = if self.extract_hmm_top_title().is_some() {
            54.0_f32
        } else {
            14.0_f32
        };
        let bottom_offset = (ctx.screen_rect().bottom() - stage_rect.bottom()) + galaxy_pad;

        egui::Area::new(Id::new("soul_six_layer_dock"))
            .order(Order::Foreground)
            .anchor(Align2::CENTER_BOTTOM, vec2(0.0, -bottom_offset))
            .interactable(true)
            .show(ctx, |ui| {
                let bg_slot = ui.painter().add(Shape::Noop);
                let inner = Frame::NONE
                    .inner_margin(Margin::symmetric(8, 5))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;

                            let overview_col = if self.online {
                                tp.semantic_ok
                            } else {
                                tp.semantic_err
                            };
                            if layer_dock_pill(
                                ui,
                                "0 核球总览",
                                overview_col,
                                self.focused_dim.is_none(),
                                tp.accent_highlight,
                                self.elapsed,
                            )
                            .on_hover_text("回到核球总览 (快捷键 0 / Esc)")
                            .clicked()
                            {
                                self.set_focused_dim(None);
                            }

                            paint_thin_vertical_sep(
                                ui,
                                16.0,
                                palette::with_alpha(tp.border_glass, 96),
                            );

                            for (idx, dim) in GalaxyDimension::ALL.into_iter().enumerate() {
                                let status_col = self.dimension_status_color(dim);
                                let active = self.focused_dim == Some(dim);
                                let tip = format!("{} (快捷键 {})", dim.label(), idx + 1);
                                if layer_dock_pill(
                                    ui,
                                    dim.short_zh(),
                                    status_col,
                                    active,
                                    dim.base_color(),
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
                let dock_style = soul_gfx::SdfSurfaceStyle::from_theme(
                    &tp,
                    None,
                    Some(tp.bg_glass_strong),
                    Some(dock_accent),
                    None,
                    !tp.is_light,
                    ctx.input(|i| i.pointer.hover_pos())
                        .filter(|&m| inner.response.rect.expand(42.0).contains(m)),
                );
                soul_gfx::paint_sdf_surface_into_slot(
                    ui.painter(),
                    bg_slot,
                    inner.response.rect,
                    &dock_style,
                );
            });

        galaxy_pad
    }

    /// 压轴大招：Cinema Rack Focus 双光轨内核诊断总览弹窗（1:1 对标 `ui_page_01_obsidian_kernel_modal`）：
    /// - 全屏背景走 `soul_gfx::paint_rack_focus_backdrop`（L2 一次性景深模糊快照 + 电影暗角）；
    /// - 主窗 `600×456` 走 `soul_gfx::paint_sdf_surface_into_slot`（01 玄曜启用红↔翡翠青双光轨 45° 斜切外框！）；
    /// - 5 大内核真实子系统遥测色柱行 + `EXT-01 // MOONLIGHT GOVERNOR & CORE` + 底部主题变形操作键。
    fn render_kernel_diagnostics_modal(&mut self, ctx: &egui::Context) {
        if !self.kernel_diag_open {
            return;
        }
        let tp = active_palette();
        let cur_theme = active_theme();
        let screen = ctx.screen_rect();
        let modal_w = 600.0_f32.min((screen.width() - 36.0).max(340.0));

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
                Color32::from_rgb(0xF5, 0x9E, 0x3D),
                &uptime_note,
                autonomy_state,
            ),
            (
                "02 // BRAIN ROUTER",
                Color32::from_rgb(0x1C, 0xE5, 0xA8),
                &model_note,
                router_state,
            ),
            (
                "03 // ECHO MEMORY",
                Color32::from_rgb(0xA8, 0x55, 0xF7),
                &echo_note,
                echo_state,
            ),
            (
                "04 // SENSORS & VOICE",
                Color32::from_rgb(0x22, 0xC5, 0x5E),
                &sensors_note,
                sensors_state,
            ),
            (
                "05 // LIVE STAGE",
                Color32::from_rgb(0x38, 0xBD, 0xF8),
                &stage_note,
                stage_state,
            ),
        ];
        let ok_count = subsystems.iter().filter(|(_, _, _, (ok, _, _))| *ok).count();
        let latency_badge = match (self.online, self.last_latency_ms) {
            (true, Some(ms)) => format!("{ok_count}/5 IN-SYNC · {ms}MS"),
            (true, None) => format!("{ok_count}/5 IN-SYNC · LIVE"),
            (false, _) => format!("{ok_count}/5 OFFLINE · --MS"),
        };
        let badge_col = if !self.online {
            tp.semantic_err
        } else if ok_count == 5 {
            Color32::from_rgb(0x1C, 0xE5, 0xA8)
        } else {
            tp.semantic_warn
        };

        let mut close_clicked = false;
        let mut refresh_clicked = false;
        let mut open_powertools_clicked = false;
        let mut restart_core_clicked = false;

        // 1. L2 Cinema Rack Focus 全屏景深模糊暗角背景（点击外部空白即收起）
        egui::Area::new(Id::new("kernel_diag_rack_backdrop"))
            .order(Order::Foreground)
            .fixed_pos(screen.min)
            .interactable(true)
            .show(ctx, |ui| {
                let (bg_r, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
                soul_gfx::paint_rack_focus_backdrop(ui.painter(), bg_r, &tp);
                if resp.clicked() {
                    close_clicked = true;
                }
            });

        // 2. 中央 600×456 双光轨内核诊断主窗
        let mouse_pos = ctx.input(|i| i.pointer.hover_pos());
        egui::Area::new(Id::new("kernel_diag_main_modal"))
            .order(Order::Tooltip)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, -6.0))
            .interactable(true)
            .show(ctx, |ui| {
                ui.set_width(modal_w);
                let bg_slot = ui.painter().add(Shape::Noop);
                let inner = Frame::NONE
                    .inner_margin(Margin::symmetric(22, 18))
                    .show(ui, |ui| {
                        ui.set_width(modal_w - 44.0);

                        // ── 顶部标题行：双斜杠红标 + SYS // KERNEL POWER DIAGNOSTICS + 右侧 × 关窗键 ──
                        ui.horizontal(|ui| {
                            let slash_col = if cur_theme == ThemeId::ObsidianPrism {
                                Color32::from_rgb(0xF2, 0x35, 0x52)
                            } else {
                                tp.accent_primary
                            };
                            let (sl_r, _) =
                                ui.allocate_exact_size(vec2(22.0, 18.0), Sense::hover());
                            paint_dual_slash_badge(ui.painter(), sl_r, slash_col);
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new("SYS // KERNEL POWER DIAGNOSTICS")
                                    .font(FontId::new(15.5, theme::bold_family_for(ctx)))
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
                                FontId::monospace(12.0),
                                badge_col,
                            );
                            let bw = (28.0 + b_galley.size().x + 16.0).ceil();
                            let (br, _) = ui.allocate_exact_size(vec2(bw, 28.0), Sense::hover());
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
                            let pulse = 0.5 + 0.5 * (self.elapsed * 3.0).sin();
                            paint_radial_glow(ui.painter(), dc, 7.5 + pulse * 2.0, badge_col, 92);
                            ui.painter().circle_filled(dc, 3.8, badge_col);
                            ui.painter().galley(
                                pos2(br.left() + 25.0, br.center().y - b_galley.size().y * 0.5),
                                b_galley,
                                if tp.is_light { tp.text_primary } else { badge_col },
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

                        // ── 中部 5 大内核子系统真实遥测行（4px 左侧高亮色柱 + 右侧呼吸灯状态） ──
                        for (idx, (title, bar_col, note, (is_ok, status_txt, status_col))) in
                            subsystems.iter().enumerate()
                        {
                            let row_w = ui.available_width();
                            let (rr, _) =
                                ui.allocate_exact_size(vec2(row_w, 36.0), Sense::hover());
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
                            p.rect_filled(rr, CornerRadius::same(if tp.use_chamfer { 2 } else { 6 }), row_bg);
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
                                FontId::monospace(12.5),
                                tp.text_primary,
                            );

                            let note_clipped: String = note.chars().take(24).collect();
                            p.text(
                                pos2(rr.right() - 96.0, rr.center().y),
                                Align2::RIGHT_CENTER,
                                note_clipped,
                                FontId::proportional(11.0),
                                tp.text_muted,
                            );

                            let dot_c = pos2(rr.right() - 74.0, rr.center().y);
                            if *is_ok {
                                let ph = 0.5 + 0.5 * (self.elapsed * 2.6 + idx as f32 * 0.7).sin();
                                paint_radial_glow(p, dot_c, 6.2 + ph * 1.6, *status_col, 86);
                            }
                            p.circle_filled(dot_c, 3.6, *status_col);
                            p.text(
                                pos2(rr.right() - 63.0, rr.center().y),
                                Align2::LEFT_CENTER,
                                *status_txt,
                                FontId::monospace(11.5),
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

                        // ── 扩展在轨行：EXT-01 // MOONLIGHT GOVERNOR & CORE（蓝紫渐变色柱） ──
                        let ext_w = ui.available_width();
                        let (ext_r, ext_resp) =
                            ui.allocate_exact_size(vec2(ext_w, 40.0), Sense::click());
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
                            p.rect_filled(
                                ext_r,
                                CornerRadius::same(if tp.use_chamfer { 2 } else { 6 }),
                                ext_bg,
                            );
                            // 蓝紫双色渐变左柱
                            let bar_top = Rect::from_min_max(
                                pos2(ext_r.left() + 2.0, ext_r.top() + 5.0),
                                pos2(ext_r.left() + 6.0, ext_r.center().y),
                            );
                            let bar_bot = Rect::from_min_max(
                                pos2(ext_r.left() + 2.0, ext_r.center().y),
                                pos2(ext_r.left() + 6.0, ext_r.bottom() - 5.0),
                            );
                            p.rect_filled(bar_top, CornerRadius::ZERO, Color32::from_rgb(0xA8, 0x55, 0xF7));
                            p.rect_filled(bar_bot, CornerRadius::ZERO, Color32::from_rgb(0x38, 0xBD, 0xF8));

                            p.text(
                                pos2(ext_r.left() + 18.0, ext_r.top() + 12.0),
                                Align2::LEFT_CENTER,
                                "EXT-01 // MOONLIGHT GOVERNOR & CORE",
                                FontId::monospace(12.0),
                                tp.text_primary,
                            );
                            let gov_sub = format!(
                                "{} · 会话 {} · 点击开启 Powertools 仪表盘",
                                self.lifecycle.status_label(),
                                self.chat.sessions.len()
                            );
                            p.text(
                                pos2(ext_r.left() + 18.0, ext_r.bottom() - 11.0),
                                Align2::LEFT_CENTER,
                                gov_sub,
                                FontId::proportional(11.0),
                                tp.text_muted,
                            );

                            let ext_dot_col = if self.online {
                                Color32::from_rgb(0xA8, 0x55, 0xF7)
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
                                FontId::monospace(11.5),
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
                            let w_restart = (avail - w_close - w_refresh - w_dash - 30.0).max(126.0);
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
                                Color32::from_rgb(0xF2, 0x35, 0x52),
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
                let modal_fill = if cur_theme == ThemeId::ObsidianPrism {
                    Color32::from_rgba_unmultiplied(10, 15, 19, 232)
                } else {
                    tp.bg_glass_strong
                };
                let mut modal_style = soul_gfx::SdfSurfaceStyle::from_theme(
                    &tp,
                    None,
                    Some(modal_fill),
                    Some(tp.accent_primary),
                    None,
                    !tp.is_light,
                    hover_pos,
                );
                modal_style.blur_layer = soul_gfx::BlurSourceLayer::L2ModalRackFocus;
                modal_style.refraction_strength = if tp.is_light { 0.22 } else { 0.36 };
                modal_style.border_width = if cur_theme == ThemeId::ObsidianPrism {
                    1.65
                } else {
                    tp.border_width.max(1.0)
                };

                // 按七曜主题配置专属双光轨（01 玄曜红↔翡翠青 45° 对角双光轨霓虹外框！）
                match cur_theme {
                    ThemeId::ObsidianPrism => {
                        modal_style.shape = soul_gfx::ClipShape::Chamfer45 {
                            corners: [14.0, 14.0, 14.0, 14.0],
                        };
                        modal_style.border_color = Color32::from_rgb(0x1C, 0xE5, 0xA8);
                        modal_style = modal_style
                            .with_dual_rail(Color32::from_rgb(0xF2, 0x35, 0x52), 0.85);
                    }
                    ThemeId::SpatialAstralStudy => {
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
                    ThemeId::NeoCeladonEditorial | ThemeId::SunlitConservatory => {}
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
        if self.drawer_open_anim <= 0.02 && self.focused_dim.is_none() {
            return;
        }
        let Some(dim) = self.focused_dim.or(self.last_drawer_dim) else {
            return;
        };

        let tp = active_palette();
        let screen = ctx.screen_rect();
        let modal_w = 468.0_f32.min((stage_rect.width() - 40.0).max(300.0));
        let max_scroll_h = (stage_rect.height() * 0.36).clamp(130.0, 280.0);

        let accent = dim.base_color();
        let layer_opt: Option<StatusLayer> = self
            .status
            .as_ref()
            .and_then(|s| s.layers.get(dim.key()))
            .cloned();
        let (health_ratio, health_val_txt, level_label, level_col) =
            compute_layer_health(self.online, layer_opt.as_ref());

        let mut close_clicked = false;
        let mut enter_clicked = false;

        // 1. L2 Cinema Rack Focus 景深暗角背景（点击外部空白即收起返回核球总览）
        egui::Area::new(Id::new("soul_layer_modal_backdrop"))
            .order(Order::Foreground)
            .fixed_pos(screen.min)
            .interactable(self.focused_dim.is_some())
            .show(ctx, |ui| {
                let (bg_r, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
                soul_gfx::paint_rack_focus_backdrop(ui.painter(), bg_r, &tp);
                if resp.clicked() {
                    close_clicked = true;
                }
            });

        // 2. 居中紧凑高定 SDF 详情卡片（高度随真实指标内容自动收缩，绝无纯黑空框留白）
        let mouse_pos = ctx.input(|i| i.pointer.hover_pos());
        egui::Area::new(Id::new("soul_layer_detail_modal"))
            .order(Order::Tooltip)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, -14.0))
            .interactable(self.focused_dim.is_some())
            .show(ctx, |ui| {
                ui.set_width(modal_w);
                let bg_slot = ui.painter().add(Shape::Noop);
                let inner = Frame::NONE
                    .inner_margin(Margin::same(16))
                    .show(ui, |ui| {
                        ui.set_width(modal_w - 32.0);

                        // 顶部标题行 + 高清徽章 + 关闭按钮
                        ui.horizontal(|ui| {
                            let (ic_r, _) =
                                ui.allocate_exact_size(vec2(28.0, 28.0), Sense::hover());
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
                            let drew_badge =
                                dim_icon.canonical_badge_id().is_some_and(|bid| {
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
                                ui.label(
                                    RichText::new(dim.label()).size(11.0).color(tp.text_muted),
                                );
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
                        let summary_resp = Frame::NONE
                            .inner_margin(Margin::same(10))
                            .show(ui, |ui| {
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
                                                && level_col
                                                    == crate::theme::active_palette().semantic_ok,
                                            self.elapsed,
                                        );
                                        let ms_text = layer_opt
                                            .as_ref()
                                            .and_then(|l| l.ms)
                                            .or(self.last_latency_ms)
                                            .map(|m| format!("采样耗时: {m} ms"))
                                            .unwrap_or_else(|| "采样耗时: 等待遥测".to_string());
                                        ui.label(
                                            RichText::new(ms_text)
                                                .size(11.0)
                                                .color(tp.text_secondary),
                                        );
                                        let note = layer_opt
                                            .as_ref()
                                            .and_then(|l| {
                                                l.note.as_deref().or(l.title.as_deref())
                                            })
                                            .filter(|s| !s.trim().is_empty())
                                            .unwrap_or(dimension_summary_hint(dim));
                                        ui.label(
                                            RichText::new(note).size(11.0).color(tp.text_muted),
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
                            let (sp_rect, _) = ui.allocate_exact_size(
                                vec2(ui.available_width(), 28.0),
                                Sense::hover(),
                            );
                            paint_sparkline(ui.painter(), sp_rect, &self.latency_history, accent);
                        }

                        ui.add_space(10.0);

                        // 真实层指标明细（auto_shrink 自适应真实行数，零多余空黑框）
                        ScrollArea::vertical()
                            .id_salt(("modal_layer_metrics", dim.key()))
                            .max_height(max_scroll_h)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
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
                                "返回核球总览",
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
                modal_style.blur_layer = soul_gfx::BlurSourceLayer::L2ModalRackFocus;
                modal_style.refraction_strength = modal_style.refraction_strength.max(0.28);
                soul_gfx::paint_sdf_surface_into_slot(ui.painter(), bg_slot, modal_rect, &modal_style);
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
                        Some(format!("动态工具 {} · 路由 {}", pv.dynamic_tools, pv.dynamic_routes)),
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
    fn render_plugins_hub_workspace(&mut self, ctx: &egui::Context, ui: &mut Ui) {
        if matches!(
            self.plugins_hub_tab,
            PluginsHubSubTab::Plugins | PluginsHubSubTab::DualCore
        ) {
            self.live2d_bank.ensure_loaded(ctx);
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

        // 顶部 3 态暗玻璃深空凹槽托盘分段器
        let accent = self.plugins_hub_tab.accent();
        let bg_slot = ui.painter().add(Shape::Noop);
        let seg_inner = Frame::NONE
            .inner_margin(Margin::symmetric(6, 5))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(5.0, 4.0);
                    for sub in PluginsHubSubTab::ALL {
                        let active = self.plugins_hub_tab == sub;
                        if nav_pill_button(
                            ui,
                            sub.icon(),
                            sub.label_zh(),
                            active,
                            sub.accent(),
                            self.elapsed,
                        )
                        .clicked()
                        {
                            self.plugins_hub_tab = sub;
                            self.fetch_plugins_hub_subtab(sub);
                        }
                    }
                });
            });
        paint_pill_tray_into_slot(
            ui.painter(),
            bg_slot,
            seg_inner.response.rect,
            13.0,
            accent,
        );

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
        }
    }
}

impl eframe::App for AgentSoulApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        // 允许独立无边框透明悬浮桌宠视口清屏为全透明；主工作台面板均显式填充实色背景，不受影响
        [0.0, 0.0, 0.0, 0.0]
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let dt = ctx.input(|i| i.stable_dt).clamp(0.001, 0.05);
        self.elapsed += dt;
        self.spring_pool.tick_and_request_repaint(ctx, dt);
        self.drain_api_events(ctx);
        if let Some((msg, ok)) = self.soulrig.poll(&mut self.live2d_state) {
            self.show_toast(msg, ok);
        }
        self.drain_floating_companion_cmds(ctx);
        self.poll_periodic();

        // 1. 消费全局 Alt+Space 热键 / 应用内 Alt+Space / 系统托盘左键与原生右键菜单 / 全局快捷键 / 设置主题切换
        if self.hotkey_service.take_triggered() {
            self.open_lingxi_launcher();
            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(ViewportCommand::Focus);
            ctx.request_repaint();
        }
        let alt_space = ctx.input_mut(|i| i.consume_key(Modifiers::ALT, Key::Space));
        if alt_space {
            if self.palette_state.open {
                if let Some(restored) = self.palette_state.cancel_and_restore_theme() {
                    apply_theme_for(ctx, restored);
                    self.live2d_state.sync_theme(restored);
                    self.live2d_bank.sync_theme(ctx, restored);
                    self.sync_stage_actor(restored);
                }
            } else {
                self.open_lingxi_launcher();
            }
            ctx.request_repaint();
        }
        if self.tray_icon.take_activate_requested() {
            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(ViewportCommand::Focus);
            ctx.request_repaint();
        }
        for tray_action in self.tray_icon.drain_actions() {
            match tray_action {
                TrayAction::FocusMainWindow => {
                    ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(ViewportCommand::Focus);
                    ctx.request_repaint();
                }
                TrayAction::ToggleFloatingCompanion => {
                    self.toggle_floating_companion(ctx);
                }
                TrayAction::CycleTheme => {
                    let next = active_theme().next();
                    self.apply_and_persist_theme(ctx, next);
                }
                TrayAction::ExitApp => {
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            }
        }
        self.handle_global_shortcuts(ctx);
        if let Some(new_theme) = self.settings.take_pending_theme_change() {
            self.apply_and_persist_theme(ctx, new_theme);
        }

        // 2. 驱动 Live2D / SoulRig 流式口型能量、AffectiveDirector 6 态声画情绪闭环、轻语气泡与主动记忆线索
        self.chat.tick_speech_energy(dt);
        let speaking = self.chat.is_streaming_output();
        let speech_energy = self.chat.streaming_speech_energy();
        self.live2d_state
            .drive_streaming_lip_sync(speaking, speech_energy, dt);
        self.chat.affective.set_zen_mode(self.chat.zen_mode);
        self.chat
            .affective
            .on_tts_speaking(self.soulrig.is_voice_playing());
        self.chat.affective.advance(dt);
        if let Some(dir) = self.chat.affective.take_directive() {
            self.live2d_state.set_action(dir.action);
            if let Some(motion_id) = dir.motion_id {
                let _ = self.soulrig.play_motion(motion_id);
            }
            if let Some(w) = dir.whisper {
                if !self.soulrig.is_voice_playing() {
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
            sync_mod.blush_boost =
                sync_mod.blush_boost.max(self.live2d_state.blush_alpha.clamp(0.0, 1.0));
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
        if let Some(whisper) = self.chat.take_pending_companion_whisper() {
            if !self.soulrig.is_voice_playing() {
                self.live2d_state.show_bubble_silent(whisper, 5.2);
            }
        }
        if self.chat.take_pending_open_floating_companion() {
            self.toggle_floating_companion(ctx);
        }
        if self.chat.take_pending_companion_toast().is_some_and(|(msg, ok)| {
            self.show_toast(msg, ok);
            true
        }) {}
        // 流式输出期间由 ApiHub 事件到达时即刻唤醒，不再无节制每帧空转 100% CPU/GPU
        // （仅在极低频保底刷新心跳动画，实际令牌流仍由 SSE 到达瞬间零延迟重绘）
        if speaking {
            let ms = if self.tab == WorkspaceTab::Chat
                && self.chat.inspector.open
                && self.chat.inspector.active_tab
                    == workspace::right_inspector::InspectorTab::SoulRig
            {
                33
            } else {
                80
            };
            ctx.request_repaint_after(Duration::from_millis(ms));
        }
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

        // 平滑插值会话计数、双舞台过渡、星系镜头缩放与抽屉滑出
        let target_sessions = self
            .health
            .as_ref()
            .and_then(|h| h.sessions)
            .unwrap_or(0) as f32;
        self.smooth_sessions += (target_sessions - self.smooth_sessions) * (dt * 6.0).min(1.0);

        let target_t = match self.stage_mode {
            StageMode::Galaxy => 0.0,
            StageMode::Live2D => 1.0,
        };
        self.stage_transition += (target_t - self.stage_transition) * (dt * 9.0).min(1.0);

        let target_zoom = if self.focused_dim.is_some() { 1.0 } else { 0.0 };
        self.camera_zoom += (target_zoom - self.camera_zoom) * (dt * 8.5).min(1.0);

        let target_drawer = if self.focused_dim.is_some() { 1.0 } else { 0.0 };
        self.drawer_open_anim += (target_drawer - self.drawer_open_anim) * (dt * 10.0).min(1.0);
        if self.drawer_open_anim < 0.004 && self.focused_dim.is_none() {
            self.drawer_open_anim = 0.0;
        }

        // 160ms ease-out 丝滑切页微淡入进度推进
        if self.tab_fade_anim < 1.0 {
            self.tab_fade_anim = (self.tab_fade_anim + dt / 0.16).min(1.0);
        }

        let main_focused = ctx.input(|i| i.focused);
        let chat_rig_visible = self.tab == WorkspaceTab::Chat
            && self.chat.inspector.open
            && self.chat.inspector.active_tab
                == workspace::right_inspector::InspectorTab::SoulRig
            && (self.soulrig.is_render_active() || self.stage_ctrl.active_actor().is_some());
        let floating_active_60fps = self.floating_companion_open
            && self
                .floating_bridge
                .lock()
                .ok()
                .is_some_and(|st| st.last_active_60fps);

        if (self.stage_transition - target_t).abs() > 0.004
            || (self.camera_zoom - target_zoom).abs() > 0.004
            || (self.drawer_open_anim - target_drawer).abs() > 0.004
            || self.tab_fade_anim < 0.999
        {
            ctx.request_repaint();
        } else if (chat_rig_visible && main_focused) || floating_active_60fps {
            // 聚焦态右翼活体舞台（SoulRig / .microrig）或活跃态悬浮桌宠：播语音/对话/活跃微动保持 60fps，静息微呼吸降频至 30fps 护热降载
            let active_rig_motion = floating_active_60fps
                || self.soulrig.is_voice_playing()
                || speaking
                || self.stage_ctrl.needs_continuous_60fps();
            ctx.request_repaint_after(Duration::from_millis(if active_rig_motion {
                16
            } else {
                33
            }));
        } else if self.floating_companion_open {
            // 悬浮桌宠静止/微呼吸时同步优雅降频，告别无条件空转 GPU
            ctx.request_repaint_after(Duration::from_millis(66));
        } else if chat_rig_visible {
            // 失焦态右翼 SoulRig 优雅降频节电
            let ms = if self.soulrig.is_voice_playing() || speaking {
                60
            } else {
                240
            };
            ctx.request_repaint_after(Duration::from_millis(ms));
        } else if self.soulrig.is_voice_playing() {
            // 切离 Live2D 舞台期间仍保持轻量唤醒，确保播完第一时间由 poll() 回收会话并释放口型
            ctx.request_repaint_after(Duration::from_millis(80));
        }

        if let Some(t) = &self.toast {
            if Instant::now() > t.until {
                self.toast = None;
            }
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
            return;
        }

        // ── 顶部琉璃导航栏（6 核心空间 · Zen 模式下自动隐去）& 底部极简状态栏 ──
        let zen_active = self.tab == WorkspaceTab::Chat && self.chat.zen_mode;
        if !zen_active {
            self.render_top_chrome(ctx, dt);
            self.render_bottom_chrome(ctx);
        }

        // ★ v2.2 彻底消灭 Chat 页双右栏叠罗汉：原 Powertools 概览已优雅融入唯一右翼 Inspector 的「引擎遥测」Tab！

        // ── 主工作区 ────────────────────────────────────────────────────────
        let tp = active_palette();
        let inner_margin = match self.tab {
            WorkspaceTab::Stage => Margin::same(0),
            WorkspaceTab::Chat => Margin::same(12),
            _ => Margin::same(16),
        };
        let mut stage_bounds: Option<Rect> = None;
        let mut stage_evaluated_this_frame = false;
        let frame_id = ctx.cumulative_pass_nr();

        let mut pending_stage_deck_action: Option<StageDeckAction> = None;
        let mut pending_theme_center_action: Option<ThemeCenterAction> = None;

        egui::CentralPanel::default()
            .frame(Frame::NONE.fill(tp.bg_void).inner_margin(inner_margin))
            .show(ctx, |ui| {
                // 在主视口共享 GL 上下文中及时销毁已关闭悬浮桌宠释放出的 GPU 资源
                self.floating_gl
                    .paint_drain_pending_destroy(ui.painter(), ui.max_rect());
                let panel_full_rect = ui.max_rect().expand2(vec2(
                    inner_margin.left as f32,
                    inner_margin.top as f32,
                ));
                let screen_rect = ctx.screen_rect();
                let cur_theme = active_theme();
                let theme_bg_src = self
                    .live2d_bank
                    .backdrop_for_theme(cur_theme)
                    .map(|h| (h.id(), h.size()))
                    .or_else(|| {
                        self.v22_tex_cache
                            .load_theme_backdrop(ctx, &self.v22_assets, cur_theme)
                    });

                let overrides = active_theme_overrides();
                let bg_opacity = overrides.backdrop_opacity.clamp(0.0, 1.0);
                let use_bg_image = overrides.backdrop_mode == BackdropMode::Image && bg_opacity > 0.01;
                let effective_bg_src = if use_bg_image { theme_bg_src } else { None };

                // L1 脏区缓存 Dual-Kawase 舞台背景预模糊（响应 glass_blur_px 与 backdrop_mode）
                if tp.glass_refraction > 0.02 {
                    let veil = palette::with_alpha(tp.bg_void, if tp.is_light { 44 } else { 56 });
                    let blur_radius = overrides
                        .glass_blur_px
                        .map(|px| (px as f32 / 14.0).clamp(0.35, 2.6))
                        .unwrap_or(1.4);
                    soul_gfx::ensure_l1_stage_backdrop_blur(
                        ui.painter(),
                        screen_rect,
                        cur_theme,
                        effective_bg_src.map(|(id, _)| id),
                        effective_bg_src.map(|(_, sz)| sz),
                        veil,
                        blur_radius,
                    );
                }

                // 非 Stage 页全站铺设主题差异化柔化 2K 背景层（尊重 5 轴 BackdropMode / backdrop_opacity）
                if self.tab != WorkspaceTab::Stage {
                    let bg_painter = ui.painter().with_clip_rect(panel_full_rect);
                    let micro_tex_id = self
                        .v22_tex_cache
                        .load_theme_micro_texture(ctx, &self.v22_assets, cur_theme);
                    let repeat_x = (panel_full_rect.width() / 512.0).max(1.0);
                    let repeat_y = (panel_full_rect.height() / 512.0).max(1.0);
                    let tile_uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(repeat_x, repeat_y));

                    if overrides.backdrop_mode == BackdropMode::None {
                        bg_painter.rect_filled(panel_full_rect, CornerRadius::ZERO, tp.bg_void);
                    } else if overrides.backdrop_mode == BackdropMode::Minimal {
                        bg_painter.rect_filled(panel_full_rect, CornerRadius::ZERO, tp.bg_void);
                        bg_painter.image(
                            micro_tex_id,
                            panel_full_rect,
                            tile_uv,
                            Color32::from_rgba_unmultiplied(255, 255, 255, 4),
                        );
                    } else if overrides.backdrop_mode == BackdropMode::Ambient {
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
                            ThemeId::SpatialAstralStudy
                            | ThemeId::AbyssalBiolume
                            | ThemeId::AstrolabeLattice
                            | ThemeId::GoldenDuskStudy
                            | ThemeId::GeminiStarcat => {
                                bg_painter.rect_filled(panel_full_rect, CornerRadius::ZERO, tp.bg_void);
                                if let Some((bg_id, bg_sz)) = effective_bg_src {
                                    let uv = ui_assets::compute_cover_uv(screen_rect, bg_sz, 0.5, 0.5);
                                    let img_a = (255.0 * bg_opacity).round().clamp(0.0, 255.0) as u8;
                                    bg_painter.image(
                                        bg_id,
                                        screen_rect,
                                        uv,
                                        Color32::from_rgba_unmultiplied(255, 255, 255, img_a),
                                    );
                                }
                                let veil_alpha = match cur_theme {
                                    ThemeId::SpatialAstralStudy => 128u8,
                                    ThemeId::GeminiStarcat => 126u8,
                                    ThemeId::GoldenDuskStudy => 136u8,
                                    ThemeId::AbyssalBiolume => 142u8,
                                    _ => 148u8,
                                };
                                bg_painter.rect_filled(
                                    panel_full_rect,
                                    CornerRadius::ZERO,
                                    palette::with_alpha(tp.bg_void, veil_alpha),
                                );
                                bg_painter.image(
                                    micro_tex_id,
                                    panel_full_rect,
                                    tile_uv,
                                    Color32::from_rgba_unmultiplied(255, 255, 255, 5),
                                );
                            }
                            ThemeId::ObsidianPrism => {
                                // 01 玄曜：极深纯碳黑 #090C0E + 低透 2K 底图 (44) + 极克制 45° 战术斜线暗纹
                                let carbon = Color32::from_rgb(0x09, 0x0C, 0x0E);
                                bg_painter.rect_filled(panel_full_rect, CornerRadius::ZERO, carbon);
                                if let Some((bg_id, bg_sz)) = effective_bg_src {
                                    let uv = ui_assets::compute_cover_uv(screen_rect, bg_sz, 0.5, 0.5);
                                    let img_a = (44.0 * bg_opacity).round().clamp(0.0, 255.0) as u8;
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
                            ThemeId::NeoCeladonEditorial | ThemeId::SunlitConservatory => {
                                // 03 暖宣纸 #F4F1EA / 08 奶油纸 #F7F3EB + 清晰宣纸纤维 (18) + 极轻柔 2K 竹影/窗影 (24)
                                let paper_base = if cur_theme == ThemeId::NeoCeladonEditorial {
                                    Color32::from_rgb(0xF4, 0xF1, 0xEA)
                                } else {
                                    Color32::from_rgb(0xF7, 0xF3, 0xEB)
                                };
                                bg_painter.rect_filled(panel_full_rect, CornerRadius::ZERO, paper_base);
                                if let Some((bg_id, bg_sz)) = effective_bg_src {
                                    let uv = ui_assets::compute_cover_uv(screen_rect, bg_sz, 0.5, 0.5);
                                    let img_a = (24.0 * bg_opacity).round().clamp(0.0, 255.0) as u8;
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

                match self.tab {
                    WorkspaceTab::Stage => {
                        let stage_rect = ui.available_rect_before_wrap();
                        stage_bounds = Some(stage_rect);
                        self.live2d_bank.ensure_loaded(ctx);

                        if self.stage_transition < 0.5 {
                            let ledger_total = self.extract_ledger_total();
                            let hmm_top_title = self.extract_hmm_top_title();
                            let telemetry = GalaxyTelemetry {
                                online: self.online,
                                latency_ms: self.last_latency_ms,
                                health: self.health.as_ref(),
                                status: self.status.as_ref(),
                                harnesses: self.harnesses.as_ref(),
                                nebula_bg: self.live2d_bank.backdrop_for_theme(active_theme()),
                                focused_dim: self.focused_dim,
                                camera_zoom: self.camera_zoom,
                                ledger_total,
                                hmm_top_title,
                            };
                            if let Some(dim) = render_galaxy_stage(
                                ui,
                                self.elapsed,
                                self.smooth_sessions,
                                &telemetry,
                            ) {
                                // 一镜到底：首次点击卫星平滑聚焦并滑出详情抽屉；再次点击同一卫星直达对应工作台
                                if self.focused_dim == Some(dim) {
                                    self.enter_dimension_workspace(dim);
                                } else {
                                    self.set_focused_dim(Some(dim));
                                }
                            }
                        } else {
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
                            let latest_note_owned: Option<String> = self
                                .panels
                                .ledger_items
                                .iter()
                                .map(|it| it.text.trim())
                                .find(|t| !is_raw_ptr_str(t))
                                .map(|t| t.to_string())
                                .or_else(|| {
                                    self.extract_hmm_top_title()
                                        .filter(|t| !is_raw_ptr_str(t))
                                        .map(|s| s.to_string())
                                });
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

                        // 双舞台一镜到底切换时的丝滑星辉过渡淡幕
                        if self.stage_transition > 0.02 && self.stage_transition < 0.98 {
                            let veil = (self.stage_transition * PI).sin().clamp(0.0, 1.0);
                            let alpha = (veil * 110.0) as u8;
                            ui.painter().rect_filled(
                                stage_rect,
                                CornerRadius::ZERO,
                                palette::with_alpha(tp.bg_void, alpha),
                            );
                        }
                    }
                    WorkspaceTab::Chat => {
                        self.live2d_bank.ensure_loaded(ctx);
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
                    WorkspaceTab::Team => {
                        render_team_panel(ui, &self.api, &mut self.panels, self.elapsed)
                    }
                    WorkspaceTab::Cognitive => {
                        render_cognitive_panel(ui, &self.api, &mut self.panels, self.elapsed)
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
                    WorkspaceTab::Echo => {
                        render_echo_panel(ui, &self.api, &mut self.panels, self.elapsed)
                    }
                    WorkspaceTab::DejaVu => {
                        render_dejavu_panel(ui, &self.api, &mut self.panels, self.elapsed)
                    }
                    WorkspaceTab::Events => {
                        if let Some(EventsPanelAction::OpenAurabotWeb) =
                            render_events_panel(ui, &self.api, &mut self.events, self.elapsed)
                        {
                            let url = format!("{}/aurabot", self.cfg.base_url.trim_end_matches('/'));
                            match open_local_url_in_browser(&url) {
                                Ok(()) => self.show_toast(format!("已在默认浏览器打开 {url}"), true),
                                Err(e) => self.show_toast(format!("打开 Aurabot 控制台失败: {e}"), false),
                            }
                        }
                    }
                    WorkspaceTab::Committee => {
                        render_committee_panel(ui, &self.api, &mut self.panels, self.elapsed)
                    }
                    WorkspaceTab::PluginsHub => self.render_plugins_hub_workspace(ctx, ui),
                    WorkspaceTab::Settings => {
                        pending_theme_center_action = render_settings_panel_with_theme_center(
                            ui,
                            &self.api,
                            &mut self.settings,
                            self.harnesses.as_ref(),
                            &mut self.theme_center,
                            Some(ThemeCenterAssets {
                                v22_assets: &self.v22_assets,
                                tex_cache: &mut self.v22_tex_cache,
                                live2d_bank: &self.live2d_bank,
                            }),
                            self.elapsed,
                        );
                    }
                }

                // 160ms ease-out 主工作台丝滑切场微淡入遮罩（轻柔不拖泥带水）
                if self.tab_fade_anim < 0.995 {
                    let eased = ease_out_cubic(self.tab_fade_anim);
                    let veil_alpha = ((1.0 - eased) * 86.0).round() as u8;
                    if veil_alpha > 0 {
                        ui.painter().rect_filled(
                            panel_full_rect,
                            CornerRadius::ZERO,
                            palette::with_alpha(tp.bg_void, veil_alpha),
                        );
                    }
                }
            });

        // 每帧消费原生主题中心产出的实时试穿 / 持久化保存 / Esc 还原 / 前往灵境舞台动作
        if let Some(tc_action) = pending_theme_center_action {
            self.handle_theme_center_action(ctx, tc_action);
        }

        // 每帧消费 Live2D 原生形象切换器选中的待切换角色 ID
        if let Some(avatar_id) = self.live2d_state.take_pending_avatar_select() {
            self.api.select_avatar(avatar_id, None);
        }

        // 每帧消费插件工作台卡片触发的「打开工作台 / 打开 Web 面板」跳转请求
        if let Some(target) = self.panels.pending_open_tab.take() {
            match target.as_str() {
                "dejavu" => self.switch_to_tab(WorkspaceTab::DejaVu),
                "committee" => self.switch_to_tab(WorkspaceTab::Committee),
                _ => {}
            }
        }
        if let Some(rel_url) = self.panels.pending_open_url.take() {
            let base = self.cfg.base_url.trim_end_matches('/');
            let full = if rel_url.starts_with("http://") || rel_url.starts_with("https://") {
                rel_url
            } else {
                format!("{base}{rel_url}")
            };
            if let Err(e) = open_local_url_in_browser(&full) {
                self.show_toast(format!("打开浏览器失败: {e}"), false);
            }
        }

        // 消费对话页左栏 Hub / Slash 跨页跳转、Powertools 设置跳转与未配置模型设置直达
        if let Some(nav) = self.chat.take_pending_cross_nav() {
            match nav {
                WorkspaceCrossNav::OpenTabKey(key) => match key.as_str() {
                    "themes" => self.open_theme_center(),
                    "team" => self.switch_to_tab(WorkspaceTab::Team),
                    "cognitive" => self.switch_to_tab(WorkspaceTab::Cognitive),
                    "vital" => self.switch_to_tab(WorkspaceTab::Vital),
                    "events" => self.switch_to_tab(WorkspaceTab::Events),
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

        // ── 舞台悬浮 Chrome（仅在双舞台首页叠加） ─────────────────────────
        if let Some(rect) = stage_bounds {
            self.render_floating_stage_switcher(ctx, rect);
            let _dock_bottom_pad = self.render_floating_layer_dock(ctx, rect);
            self.render_focused_layer_modal(ctx, rect);
        }

        // ── 压轴 L2 Cinema Rack Focus 双光轨内核诊断总览弹窗 ────────────────
        if self.kernel_diag_open {
            self.render_kernel_diagnostics_modal(ctx);
        }

        // ── Powertools 仪表盘浮窗（任意工作台可开，关闭时零开销） ──────────
        self.powertools.show_dashboard(ctx);

        // 提示音角落提示：放在所有面板之后，只占面板之外区域的右下角（不压右侧概览侧栏与底部状态栏）
        notify::panel::render_notify_toasts(ctx);

        // ── 全局 Ctrl+K / Alt+Space 灵犀指令板 (Command Palette) ─────────────
        if self.palette_state.open {
            self.render_lingxi_launcher_overlay(ctx);
        }

        // ── 首启 3 步无脑引导暗玻璃模态覆盖层 ──────────────────────────────
        if self.settings.wizard_open {
            render_setup_wizard_overlay(
                ctx,
                &self.api,
                &mut self.settings,
                self.harnesses.as_ref(),
                self.elapsed,
            );
        }

        // ── 独立无边框透明置顶悬浮桌宠视口（与主工作台无缝共存） ───────────
        self.render_floating_companion_viewport(ctx, dt, stage_evaluated_this_frame);

        // ── 可选自动化真机 OpenGL 视觉巡检抓屏（仅当显式设置 AGENT_SOUL_VERIFY_SCREENSHOTS_DIR 时激活） ──
        self.tick_automated_visual_verify(ctx);
    }

    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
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
            if self.lifecycle.stop_on_exit {
                self.api.request_graceful_shutdown_blocking();
                self.lifecycle.shutdown_if_managed();
            } else {
                let _ = self.lifecycle.detach_on_exit();
            }
        }
    }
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
        palette::with_alpha(if active { accent } else { tp.text_primary }, (255.0 * a) as u8),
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

fn render_version_chip(ui: &mut Ui, version: &str) {
    let tp = active_palette();
    let txt = format!("v{version}");
    let galley = ui
        .painter()
        .layout_no_wrap(txt, FontId::proportional(11.0), tp.accent_secondary);
    let (rect, _) = ui.allocate_exact_size(galley.size() + vec2(12.0, 5.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        p.rect_filled(
            rect,
            CornerRadius::same(9),
            palette::mix_color(tp.bg_card, tp.accent_secondary, 0.14, 210),
        );
        p.rect_stroke(
            rect,
            CornerRadius::same(9),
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
            paint_icon(p, pos2(x + 6.0, rect.center().y), 11.5, kind, color, elapsed);
            x += ic_w + gap;
        }
        p.galley(pos2(x, rect.center().y - galley.size().y * 0.5), galley, color);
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
        ThemeId::NeoCeladonEditorial | ThemeId::SunlitConservatory
    );
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), FontId::proportional(11.0), tp.text_secondary);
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
                p.rect_filled(
                    rect,
                    CornerRadius::same(3),
                    palette::with_alpha(accent, 22),
                );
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
            if is_paper { accent } else { tp.text_primary }
        } else {
            tp.text_secondary
        };
        paint_icon(
            p,
            pos2(rect.left() + pad_l + 5.5, rect.center().y),
            11.0,
            icon,
            if hovered { accent } else { palette::with_alpha(accent, 195) },
            elapsed,
        );
        let draw_galley = ui
            .painter()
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

fn paint_thin_vertical_sep(ui: &mut Ui, height: f32, color: Color32) {
    let (r, _) = ui.allocate_exact_size(vec2(1.0, height), Sense::hover());
    ui.painter()
        .line_segment([r.center_top(), r.center_bottom()], Stroke::new(1.0_f32, color));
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
            paint_icon(p, pos2(rect.left() + 14.5, rect.center().y), 12.5, icon, ic_col, elapsed);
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
    let orange = Color32::from_rgb(0xF5, 0x9E, 0x3D);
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
        if is_danger && tp.id == ThemeId::ObsidianPrism {
            // 01 玄曜压轴绯红斜切实心高亮重启键（1:1 对标原图 RESTART CORE）
            let cut = 8.0_f32;
            let fill = if resp.hovered() {
                Color32::from_rgb(0xE1, 0x1D, 0x48)
            } else {
                Color32::from_rgb(0xBE, 0x12, 0x3C)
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
            st.border_color = Color32::from_rgb(0xFB, 0x71, 0x85);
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

        let txt_col = if is_danger && tp.id == ThemeId::ObsidianPrism {
            Color32::WHITE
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
            paint_icon(p, pos2(cx + 6.5, rect.center().y), 13.0, kind, txt_col, elapsed);
            cx += ic_w + gap;
        }
        p.galley(pos2(cx, rect.center().y - galley.size().y * 0.5), galley, txt_col);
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

        const SHOTS: &[(&str, WorkspaceTab, StageMode, ThemeId, bool)] = &[
            ("00_chat_01_obsidian.png", WorkspaceTab::Chat, StageMode::Live2D, ThemeId::ObsidianPrism, false),
            ("01_chat_02_astral.png", WorkspaceTab::Chat, StageMode::Live2D, ThemeId::SpatialAstralStudy, false),
            ("02_chat_03_celadon.png", WorkspaceTab::Chat, StageMode::Live2D, ThemeId::NeoCeladonEditorial, false),
            ("03_chat_04_abyssal.png", WorkspaceTab::Chat, StageMode::Live2D, ThemeId::AbyssalBiolume, false),
            ("04_stage_04_abyssal.png", WorkspaceTab::Stage, StageMode::Live2D, ThemeId::AbyssalBiolume, false),
            ("05_stage_01_obsidian.png", WorkspaceTab::Stage, StageMode::Live2D, ThemeId::ObsidianPrism, false),
            ("06_stage_02_astral.png", WorkspaceTab::Stage, StageMode::Live2D, ThemeId::SpatialAstralStudy, false),
            ("07_stage_03_celadon.png", WorkspaceTab::Stage, StageMode::Live2D, ThemeId::NeoCeladonEditorial, false),
            ("08_stage_08_sunlit.png", WorkspaceTab::Stage, StageMode::Live2D, ThemeId::SunlitConservatory, false),
            ("09_stage_09_astrolabe.png", WorkspaceTab::Stage, StageMode::Live2D, ThemeId::AstrolabeLattice, false),
            ("10_stage_10_golden_dusk.png", WorkspaceTab::Stage, StageMode::Live2D, ThemeId::GoldenDuskStudy, false),
            ("11_modal_01_kernel_diag.png", WorkspaceTab::Stage, StageMode::Live2D, ThemeId::ObsidianPrism, true),
            ("12_team_01_obsidian.png", WorkspaceTab::Team, StageMode::Live2D, ThemeId::ObsidianPrism, false),
            ("13_cognition_02_astral.png", WorkspaceTab::Cognitive, StageMode::Live2D, ThemeId::SpatialAstralStudy, false),
            ("14_memory_09_astrolabe.png", WorkspaceTab::Echo, StageMode::Live2D, ThemeId::AstrolabeLattice, false),
            ("15_settings_01_obsidian.png", WorkspaceTab::Settings, StageMode::Live2D, ThemeId::ObsidianPrism, false),
        ];

        let state_id = Id::new("as_v24_auto_visual_verify_step");
        let (mut idx, mut wait_frames, mut requested): (usize, u32, bool) = ctx
            .data(|d| d.get_temp(state_id))
            .unwrap_or((0, 0, false));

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
            if let Some((fname, _, _, _, _)) = SHOTS.get(idx) {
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

        let Some(&(_, target_tab, target_stage, target_theme, open_kernel_modal)) = SHOTS.get(idx)
        else {
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        };

        if wait_frames == 0 {
            self.settings.wizard_open = false;
            self.palette_state.open = false;
            self.focused_dim = None;
            self.kernel_diag_open = false;
            self.live2d_layer_dock_expanded = false;
            if active_theme() != target_theme {
                self.apply_and_persist_theme(ctx, target_theme);
            }
            self.live2d_state.theme_transition = 1.0;
            self.tab = target_tab;
            self.tab_fade_anim = 1.0;
            self.stage_mode = target_stage;
            self.stage_transition = if target_stage == StageMode::Live2D { 1.0 } else { 0.0 };
            if target_tab == WorkspaceTab::Settings {
                self.settings.sub_tab = SettingsSubTab::ModelAndCore;
            }
        }
        // 对于 L2 双光轨内核诊断弹窗抓屏：先让底图舞台稳渲 4 帧，第 5 帧再 bump L2 epoch 弹出弹窗，确保景深快照清晰真实
        if open_kernel_modal && wait_frames == 5 {
            self.open_kernel_diagnostics();
        }

        wait_frames += 1;
        let ready_frames = if open_kernel_modal { 14 } else { 14 };
        if wait_frames >= ready_frames && !requested {
            requested = true;
            ctx.send_viewport_cmd(ViewportCommand::Screenshot(egui::UserData::default()));
        }

        ctx.data_mut(|d| d.insert_temp(state_id, (idx, wait_frames, requested)));
        ctx.request_repaint();
    }
}

/// 按当前七曜主题将对应的 `.microrig` / `.avloop` 或零白边高定舞台主立绘装载进 `StageController`。
fn sync_stage_controller_for_theme(
    stage_ctrl: &mut stage::StageController,
    locator: &ui_assets::V22AssetLocator,
    theme: ThemeId,
) {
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
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        Command::new("rundll32.exe")
            .args(["url.dll,FileProtocolHandler", &safe_url])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        Command::new("xdg-open")
            .arg(&safe_url)
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

fn render_toast_pill(ui: &mut Ui, icon: IconKind, text: &str, color: Color32, elapsed: f32) {
    let tp = active_palette();
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), FontId::proportional(11.0), tp.text_primary);
    let w = (8.0 + 12.0 + 5.0 + galley.size().x + 10.0).ceil();
    let (rect, _) = ui.allocate_exact_size(vec2(w, 20.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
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
        paint_icon(p, pos2(rect.left() + 13.0, rect.center().y), 11.5, icon, color, elapsed);
        p.galley(
            pos2(rect.left() + 24.0, rect.center().y - galley.size().y * 0.5),
            galley,
            tp.text_primary,
        );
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
    Frame::NONE
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(11, 8))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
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
                ui.label(RichText::new(label).size(11.0).color(tp.text_secondary));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        crate::ui_kit::bold_text(value, 12.5, value_color),
                    );
                });
            });
            if let Some(note) = sub.filter(|s| !s.trim().is_empty()) {
                ui.add_space(3.0);
                ui.horizontal(|ui| {
                    ui.add_space(9.0);
                    ui.label(RichText::new(note).size(11.0).color(tp.text_muted));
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
        return (0.0, "离线".to_string(), "Core 未连接", crate::theme::active_palette().semantic_err);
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

fn ease_out_cubic(t: f32) -> f32 {
    let x = 1.0 - t.clamp(0.0, 1.0);
    1.0 - x * x * x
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
        let _ = std::io::Write::write_all(&mut std::io::stdout(), format!("{json}\n").as_bytes());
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

    let api = match ApiHub::new(cfg.base_url.clone(), cfg.token.clone()) {
        Ok(a) => a,
        Err(e) => {
            #[cfg(windows)]
            attach_parent_console_if_needed();
            eprintln!("初始化 HTTP 客户端失败: {e}");
            std::process::exit(3);
        }
    };

    // 自动发现：先探活已有 Core，若在线则无感接管不抢端口；若离线且允许自启，后台无黑窗拉起并绑定 JobObject
    let lifecycle = if api.probe_health_blocking(700).is_some() {
        CoreLifecycle::attached_existing()
    } else if cfg.auto_start_core {
        CoreLifecycle::spawn_managed(&cfg)
    } else {
        CoreLifecycle::offline("已禁用自动拉起 (--no-autostart)")
    };

    let mut viewport = egui::ViewportBuilder::default()
        .with_title(format!("AgentSoul v{APP_VERSION}"))
        .with_inner_size(Vec2::new(1360.0, 860.0))
        .with_min_inner_size(Vec2::new(1024.0, 680.0))
        .with_transparent(true);
    if let Some(icon) = load_runtime_app_icon(cfg.app_root.as_deref()) {
        viewport = viewport.with_icon(icon);
    }

    let options = eframe::NativeOptions {
        viewport,
        multisampling: 4,
        stencil_buffer: 8,
        ..Default::default()
    };

    let hotkey_service = GlobalHotkeyService::start(cfg.self_check);
    let tray_icon = SystemTrayIcon::start(cfg.self_check);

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
            )))
        }),
    );
    drop(_instance_guard);
    if let Err(e) = run_res {
        #[cfg(windows)]
        attach_parent_console_if_needed();
        eprintln!("启动原生 GPU 窗口失败: {e}");
        std::process::exit(4);
    }
}
