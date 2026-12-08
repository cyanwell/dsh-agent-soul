#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(test)]
mod api_contract_gate;
mod api;
mod chat_panel;
mod config;
mod desktop_context;
mod emotion_calibrator;
mod emotion_dry_run;
mod events_panel;
mod galaxy;
mod lifecycle;
mod live2d;
mod models;
mod notify;
mod panels;
mod pet_app;
mod pet_capture;
mod pet_dropcatcher;
mod pet_hotkeys;
mod pet_renderer;
mod pet_tts;
mod pet_window;
mod self_check;
mod settings_panel;
mod soulrig_stage;
mod stage_director;
mod theme;
mod ui_kit;
mod ui_recovery;
mod voice_ptt;
// Powertools 设计稿融合：Onyx Token + 概览侧栏 + 仪表盘浮窗
mod onyx;
mod powertools;

use api::{ApiEvent, ApiExtEvent, ApiHub, EchoSurface};
use chat_panel::{
    render_chat_panel_with_companion, ChatCompanionContext, ChatEntry, ChatPanelState,
};
use config::{load_embedded_app_icon, validate_target_url, LaunchConfig, APP_VERSION};
use egui::epaint::{Mesh, Vertex, WHITE_UV};
use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Id, Key, Layout,
    Margin, Modifiers, Order, Rect, RichText, ScrollArea, Sense, Shape, Stroke, StrokeKind, Ui,
    Vec2, ViewportBuilder, ViewportCommand, ViewportId, WindowLevel,
};
use events_panel::{render_events_panel, EventsPanelState};
use galaxy::{render_galaxy_stage, GalaxyDimension, GalaxyTelemetry};
use lifecycle::{
    load_desktop_theme_pref, resolve_desktop_prefs_dir, save_desktop_theme_pref,
    spawn_relaunch_self, spawn_sibling_mode, CoreLifecycle, CoreOwnership, GlobalHotkeyService,
    SingleInstanceGuard, SingleInstanceOutcome, SystemTrayIcon, TrayAction, TrayMenuCommand,
};
use live2d::{render_live2d_stage_with_soulrig, Live2DAction, Live2DState, Live2DTextureBank};
use models::{
    AvatarsListResponse, HarnessesResponse, HealthResponse, StatusLayer, StatusResponse,
    TurnStreamEvent,
};
use panels::{
    render_committee_panel, render_dejavu_panel, render_dualcore_panel, render_echo_panel,
    render_federation_panel, render_plugins_panel, render_vital_panel_with_state, EchoSubTab,
    PanelsState, VitalSubTab,
};
use settings_panel::{
    render_settings_panel, render_setup_wizard_overlay, SettingsPanelState, SettingsSubTab,
};
use soulrig_stage::{
    find_motion_spec, FloatingRigGlSlot, SoulRigStageController, BUILTIN_MOTION_SPECS,
    QUICK_COMPANION_MOTION_IDS,
};
use std::f32::consts::PI;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use theme::{
    active_palette, active_theme, apply_theme_for, install_cjk_fonts, palette, set_active_theme,
    FontLoadReport, ThemeId,
};
use ui_recovery::{reconnect_toast_text, CoreRecoveryTracker, HealthTransition};
use ui_kit::{
    action_pill_button, layer_dock_pill, nav_pill_button, nav_pill_button_in_tray,
    paint_ambient_panel_backdrop, paint_fading_hairline, paint_glass_panel,
    paint_glass_panel_into_slot, paint_icon, paint_metric_ring, paint_pill_tray_into_slot,
    paint_radial_glow, paint_sparkline, paint_spring_nav_capsule_into_slot,
    paint_vertical_fading_hairline, status_beacon, toggle_pill_switch, IconKind,
};

/// 供自检审计的全局固定 Chrome 文案清单（严禁出现任何易乱码 Unicode/Emoji 符号）
#[allow(dead_code)]
pub(crate) const CHROME_UI_LABELS: &[&str] = &[
    "AgentSoul",
    "星系·灵境",
    "对话",
    "体征",
    "ECHO",
    "既视感",
    "事件",
    "委员会",
    "插件·双核",
    "设置",
    "微内核插件工坊",
    "Harness · 双核自愈 & MCP Hub",
    "跨平台联邦星图 & 自愈直投",
    "星系观测",
    "灵境 Live2D",
    "同步遥测",
    "同步",
    "刷新",
    "刷新当前页面",
    "重启 AgentSoul",
    "关窗停 Core",
    "0 核球总览",
    "进入工作台",
    "返回核球总览",
    "GPU 原生引擎",
    "Token 就绪",
    "仅只读",
    "Web 面板",
    "蝶影",
    "鲸歌",
    "月璃",
    "青釉",
    "悬浮桌宠",
    "桌宠",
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
    Stage,      // ① 星系·灵境双舞台首页
    Chat,       // ② 原生真 SSE 流式对话 & 完全体 Harness
    Vital,      // ③ 体征全景 / 换气自愈 / 自主运行
    Echo,       // ④ ECHO 记忆检索 / 《墨》 / HMM / 索引 / 体检 / 日记
    DejaVu,     // 扩展工作台：既视感 3.0 认识卡与新会话初始化（插件激活时动态显现）
    Events,     // ⑤ Aurabot QQ / 唤醒台账 / 向你提问 / 事件出站
    Committee,  // 扩展工作台：智能体委员会与 Swarm 监控台（插件激活时动态显现）
    PluginsHub, // ⑥ 插件工坊 / 双核自愈 & MCP Hub / 跨平台联邦星图
    Settings,   // ⑦ 13+ LLM DPAPI 配置 / 5 大宿主 / 手机配对
}

impl WorkspaceTab {
    pub(crate) const ALL: [Self; 7] = [
        Self::Stage,
        Self::Chat,
        Self::Vital,
        Self::Echo,
        Self::Events,
        Self::PluginsHub,
        Self::Settings,
    ];

    pub(crate) const PLUGIN_TABS: [Self; 2] = [Self::DejaVu, Self::Committee];

    pub(crate) fn label_zh(self) -> &'static str {
        match self {
            Self::Stage => "星系·灵境",
            Self::Chat => "对话",
            Self::Vital => "体征",
            Self::Echo => "ECHO",
            Self::DejaVu => "既视感",
            Self::Events => "事件",
            Self::Committee => "委员会",
            Self::PluginsHub => "插件·双核",
            Self::Settings => "设置",
        }
    }

    fn icon(self) -> IconKind {
        match self {
            Self::Stage => IconKind::Galaxy,
            Self::Chat => IconKind::Sparkles,
            Self::Vital => IconKind::VitalPulse,
            Self::Echo => IconKind::SearchEcho,
            Self::DejaVu => IconKind::EyeDejaVu,
            Self::Events => IconKind::Layers,
            Self::Committee => IconKind::CommitteeGroup,
            Self::PluginsHub => IconKind::PluginCube,
            Self::Settings => IconKind::Lock,
        }
    }

    fn accent(self) -> Color32 {
        match self {
            Self::Stage => palette::NEON_CYAN,
            Self::Chat => palette::ICE_BLUE,
            Self::Vital => palette::AURORA_TEAL,
            Self::Echo => palette::VIOLET,
            Self::DejaVu => palette::NEON_CYAN,
            Self::Events => palette::AMBER,
            Self::Committee => palette::ROSE_GOLD,
            Self::PluginsHub => palette::ROSE_GOLD,
            Self::Settings => palette::ICE_BLUE,
        }
    }

    /// 各非星系工作台对应的深空氛围底光主题色
    fn backdrop_accent(self) -> Color32 {
        let tp = active_palette();
        match self {
            Self::Stage => tp.accent_highlight,
            Self::Chat => palette::mix_color(tp.accent_secondary, tp.accent_primary, 0.36, 255),
            Self::Vital => tp.accent_highlight,
            Self::Echo => tp.accent_secondary,
            Self::DejaVu => palette::mix_color(tp.accent_highlight, tp.accent_secondary, 0.44, 255),
            Self::Events => palette::mix_color(palette::AMBER, tp.accent_primary, 0.42, 255),
            Self::Committee => palette::mix_color(palette::ROSE_GOLD, tp.accent_primary, 0.42, 255),
            Self::PluginsHub => {
                palette::mix_color(palette::AURORA_TEAL, tp.accent_primary, 0.46, 255)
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
            Self::Plugins => palette::VIOLET,
            Self::DualCore => palette::AMBER,
            Self::Federation => palette::ROSE_GOLD,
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
    FocusMain,
    TogglePassthrough,
    CycleCorner,
    CloseFloating,
}

struct FloatingCompanionState {
    doc: Option<Arc<studio_rig::ir::SoulRigDocument>>,
    eval: Option<Arc<studio_rig::eval::EvaluatedFrame>>,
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
    hud_alpha: f32,
    elapsed: f32,
    cmds: Vec<FloatingCmd>,
}

impl Default for FloatingCompanionState {
    fn default() -> Self {
        Self {
            doc: None,
            eval: None,
            theme: ThemeId::YanqingObsidian,
            voice_energy: 0.0,
            bounce: 0.0,
            whisper: None,
            active_motion_id: None,
            passthrough: false,
            pending_passthrough_sync: false,
            corner_idx: 0,
            pending_corner_snap: false,
            show_all_motions: false,
            hud_alpha: 0.0,
            elapsed: 0.0,
            cmds: Vec::new(),
        }
    }
}

fn theme_icon_for(theme: ThemeId) -> IconKind {
    match theme {
        ThemeId::YanqingObsidian => IconKind::Butterfly,
        ThemeId::DeepSeekWhale => IconKind::Whale,
        ThemeId::MoonlightGlass => IconKind::MoonGlass,
        ThemeId::CeladonLight => IconKind::CeladonLeaf,
    }
}

struct AgentSoulApp {
    cfg: LaunchConfig,
    prefs_dir: PathBuf,
    api: ApiHub,
    lifecycle: CoreLifecycle,
    /// 关窗确认弹框是否正在显示（点 X 时置 true，选完关闭）
    close_prompt_open: bool,
    /// 放行标志：弹框里选了「退出」后置 true。
    /// 不加这个的话，ViewportCommand::Close 会再次触发 close_requested，
    /// 又被 CancelClose 拦回来 —— 表现就是「点退出没反应、弹框反复出现」。
    allow_close: bool,
    /// 平滑重启标记：点击托盘「重启 AgentSoul」或灵犀重启指令后置 true，
    /// 走完整退出流程释放单实例锁与托管 Core 后由 `main()` 拉起新实例。
    restart_after_exit: Arc<AtomicBool>,
    hotkey_service: GlobalHotkeyService,
    tray_icon: SystemTrayIcon,
    font_report: FontLoadReport,
    tab: WorkspaceTab,
    tab_fade_anim: f32, // 0.0 -> 1.0 (160ms ease-out 切页丝滑淡入)
    // 顶部流体弹簧导航胶囊状态
    nav_capsule_x: f32,
    nav_capsule_w: f32,
    nav_capsule_vx: f32,
    nav_capsule_vw: f32,
    nav_capsule_init: bool,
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
    lingxi_open: bool,
    lingxi_query: String,
    lingxi_focus_pending: bool,
    lingxi_selected_idx: usize,

    // 实时遥测与冷启动自愈状态（全部来自真实 HTTP API）
    online: bool,
    recovery: CoreRecoveryTracker,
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
    panels: PanelsState,
    chat: ChatPanelState,
    events: EventsPanelState,
    settings: SettingsPanelState,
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
        // 1. 启动即加载持久化双世界主题偏好并同步 Visuals + Live2D 双世界舞台
        let prefs_dir = resolve_desktop_prefs_dir(cfg.app_root.as_deref());
        let saved_theme = load_desktop_theme_pref(&prefs_dir);
        set_active_theme(saved_theme);
        apply_theme_for(&cc.egui_ctx, saved_theme);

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

        // 初始化 Phase 3 原生实时 SoulRig 骨骼活体控制器（自动发现 *.soulrig 并按 GL 上下文安全启用）
        let has_gl = cc.gl.is_some();
        let soulrig = SoulRigStageController::new(
            cfg.app_root.as_deref(),
            Some(&prefs_dir),
            has_gl,
        );
        soulrig.attach_egui_ctx(cc.egui_ctx.clone());

        // 启动时仅拉取核心基础遥测（避免启动风暴，各工作台在首次切换时懒加载）
        api.fetch_health();
        api.fetch_status();
        api.fetch_harnesses();
        api.fetch_ledger_stats();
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

        let initial_focus_sid = if !cfg.pet_mode && !cfg.pet_wing_mode {
            cfg.pet_wing_session_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        } else {
            None
        };
        let mut initial_tab = WorkspaceTab::Stage;
        let mut chat = ChatPanelState::default();
        if let Some(sid) = initial_focus_sid {
            initial_tab = WorkspaceTab::Chat;
            chat.sessions_drawer_open = true;
            chat.selected_session_id = Some(sid.clone());
            chat.frames_loading = true;
            chat.engine_loading = true;
            chat.ensure_loaded(&api);
            api.fetch_session_frames(sid.clone(), 300);
            api.fetch_harness_engine(sid);
        }

        let initial_online = matches!(lifecycle.ownership, CoreOwnership::AttachedExisting);

        Self {
            cfg,
            prefs_dir,
            api,
            lifecycle,
            close_prompt_open: false,
            allow_close: false,
            restart_after_exit,
            hotkey_service,
            tray_icon,
            font_report,
            tab: initial_tab,
            tab_fade_anim: 1.0,
            nav_capsule_x: 0.0,
            nav_capsule_w: 0.0,
            nav_capsule_vx: 0.0,
            nav_capsule_vw: 0.0,
            nav_capsule_init: false,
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
            lingxi_open: false,
            lingxi_query: String::new(),
            lingxi_focus_pending: false,
            lingxi_selected_idx: 0,
            online: initial_online,
            recovery: CoreRecoveryTracker::new(initial_online),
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
            panels: PanelsState::default(),
            chat,
            events: EventsPanelState::default(),
            settings: SettingsPanelState::default(),
            toast: None,
            powertools,
        }
    }

    fn apply_and_persist_theme(&mut self, ctx: &egui::Context, target: ThemeId) {
        self.avatar_custom_active = false;
        set_active_theme(target);
        apply_theme_for(ctx, target);
        self.live2d_state.sync_theme(target);
        self.live2d_bank.sync_theme(ctx, target);
        let _ = save_desktop_theme_pref(&self.prefs_dir, target);
        self.show_toast(format!("已切换至 {}", target.display_name()), true);
        ctx.request_repaint();
    }

    /// 点 X 时弹出的确认框：退出 / 隐藏到托盘 / 取消。
    ///
    /// ★ 为什么不在 lifecycle.rs 里拦 WM_CLOSE：主窗口是 eframe 自己创建的，
    ///   它的 WM_CLOSE 不走托盘那个隐藏窗口的 WndProc——实测改那里点了 X 直接退出、无弹框。
    ///   只能用 egui 的 close_requested + CancelClose（见 update 里那一处）。
    /// ★ 永远询问，没有「记住我的选择」。
    fn show_close_prompt(&mut self, ctx: &egui::Context) {
        let mut decision: Option<bool> = None; // Some(true)=退出, Some(false)=隐藏
        let mut cancel = false;

        egui::Window::new("close_prompt")
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .frame(
                egui::Frame::NONE
                    .fill(palette::BG_ELEVATED)
                    .corner_radius(egui::CornerRadius::same(14))
                    .stroke(egui::Stroke::new(1.0_f32, palette::NEON_CYAN))
                    .inner_margin(egui::Margin::same(20)),
            )
            .show(ctx, |ui| {
                ui.set_max_width(380.0);
                ui.label(
                    egui::RichText::new("要退出，还是收进托盘？")
                        .size(15.0)
                        .strong()
                        .color(palette::STARLIGHT),
                );
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(if self.lifecycle.stop_on_exit {
                        "退出会同时停止由本客户端托管的 Core；隐藏则一切继续在后台跑。"
                    } else {
                        "隐藏后 Core 仍会留在后台，点托盘图标或 Alt+Space 可唤回。"
                    })
                    .size(11.5)
                    .color(palette::TEXT_MUTED),
                );
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new("退出").size(12.5).color(Color32::BLACK),
                            )
                            .fill(palette::AMBER),
                        )
                        .clicked()
                    {
                        decision = Some(true);
                    }
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new("隐藏到托盘")
                                    .size(12.5)
                                    .color(Color32::BLACK),
                            )
                            .fill(palette::NEON_CYAN),
                        )
                        .clicked()
                    {
                        decision = Some(false);
                    }
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new("取消").size(12.5).color(palette::STARLIGHT),
                            )
                            .fill(palette::BG_INPUT),
                        )
                        .clicked()
                    {
                        cancel = true;
                    }
                });
            });

        if cancel {
            self.close_prompt_open = false;
            return;
        }
        if let Some(exit) = decision {
            self.close_prompt_open = false;
            if exit {
                // 先放行再发 Close，否则会被上面的 close_requested 拦截逻辑再拦一次
                self.allow_close = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else {
                self.allow_close = false;
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
                self.show_toast("已最小化到系统托盘（点托盘图标或 Alt+Space 唤回）", true);
            }
        }
    }

    fn toggle_companion_mode(&mut self, ctx: &egui::Context) {
        if !self.companion_mode {
            let cur_size = ctx.screen_rect().size();
            if cur_size.x >= 900.0 && cur_size.y >= 600.0 {
                self.saved_normal_size = cur_size;
            }
            self.companion_mode = true;
            self.lingxi_open = false;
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
        self.lingxi_open = true;
        self.lingxi_focus_pending = true;
        self.lingxi_selected_idx = 0;
    }

    fn toggle_floating_companion(&mut self, ctx: &egui::Context) {
        self.floating_companion_open = !self.floating_companion_open;
        if self.floating_companion_open {
            if let Ok(mut st) = self.floating_bridge.lock() {
                st.passthrough = false;
                st.pending_passthrough_sync = true;
                st.show_all_motions = false;
                st.hud_alpha = 0.85;
            }
            let _ = self.soulrig.play_motion("wave_hello");
            self.live2d_state
                .speak("透明悬浮桌宠已就位，拖我就能移动位置哦！", 4.0);
            self.show_toast("已唤出透明置顶悬浮桌宠 (Ctrl+Shift+C)", true);
        } else {
            self.floating_gl.schedule_release();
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

        // 全局页面刷新：F5 / Ctrl+R（排除模态向导与灵犀面板打开期间）
        if !self.lingxi_open && !self.settings.wizard_open && !self.close_prompt_open {
            let f5_pressed = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F5));
            let ctrl_r_pressed = !ctx.wants_keyboard_input()
                && ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::R));
            if f5_pressed || ctrl_r_pressed {
                self.refresh_active_page(true);
                self.show_toast("已刷新当前页面 (F5 / Ctrl+R)", true);
                ctx.request_repaint();
                return;
            }
        }

        if ctx.wants_keyboard_input() || self.lingxi_open || self.settings.wizard_open {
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
        self.focused_dim = dim;
        if let Some(d) = dim {
            self.last_drawer_dim = Some(d);
        }
    }

    fn is_plugin_active(&self, id: &str) -> bool {
        self.panels
            .plugins
            .as_ref()
            .map(|pv| pv.plugins.iter().any(|p| p.id == id && p.status == "active"))
            .unwrap_or(false)
    }

    /// 计算当前顶栏应展示的工作台标签：7 大核心工作台 + 已激活插件工作台（未安装时保持简洁 7 页）
    fn visible_workspace_tabs(&self) -> Vec<WorkspaceTab> {
        let mut tabs = Vec::with_capacity(9);
        tabs.push(WorkspaceTab::Stage);
        tabs.push(WorkspaceTab::Chat);
        tabs.push(WorkspaceTab::Vital);
        tabs.push(WorkspaceTab::Echo);
        if self.is_plugin_active("dejavu") || self.tab == WorkspaceTab::DejaVu {
            tabs.push(WorkspaceTab::DejaVu);
        }
        tabs.push(WorkspaceTab::Events);
        if self.is_plugin_active("agent-committee") || self.tab == WorkspaceTab::Committee {
            tabs.push(WorkspaceTab::Committee);
        }
        tabs.push(WorkspaceTab::PluginsHub);
        tabs.push(WorkspaceTab::Settings);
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
                let was_init = self.chat.initialized;
                self.chat.ensure_loaded(&self.api);
                if was_init {
                    self.chat.sessions_loading = true;
                    if self.chat.show_archived {
                        self.api.fetch_archived_sessions();
                    } else {
                        self.api.fetch_sessions();
                    }
                }
                self.api.fetch_status();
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

    /// 清理各面板因 Core 冷启动/瞬时断连残留的旧错误提示（随后由新一轮真实请求回填）。
    fn clear_transient_panel_errors(&mut self) {
        self.chat.sessions_error = None;
        self.chat.frames_error = None;
        self.chat.models_error = None;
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
            WorkspaceTab::Stage => {
                self.api.fetch_avatars();
                self.api.fetch_setup_status();
            }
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

    fn sync_realtime_now(&mut self) {
        self.refresh_active_page(true);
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
            Some("error") => palette::SOFT_RED,
            Some("warn") => palette::AMBER,
            Some("ok") => palette::NEON_CYAN,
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
                        let healthy = h.ok;
                        self.online = healthy;
                        self.last_latency_ms = Some(latency_ms);
                        self.latency_history.push(latency_ms as f32);
                        if self.latency_history.len() > 24 {
                            let overflow = self.latency_history.len() - 24;
                            self.latency_history.drain(0..overflow);
                        }
                        self.health = Some(h);
                        if let HealthTransition::BecameOnline { cold_start } =
                            self.recovery.on_health_result(healthy)
                        {
                            self.refresh_active_page(true);
                            // 非对话页时也顺手清错预拉一次会话列表，确保切过去即就绪
                            if self.tab != WorkspaceTab::Chat {
                                self.api.fetch_sessions();
                            }
                            self.show_toast(reconnect_toast_text(cold_start), true);
                            ctx.request_repaint();
                        }
                    }
                    Err(_) => {
                        self.online = false;
                        self.recovery.on_health_result(false);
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
            if !self.chat.streaming {
                if let Some(sid) = self.chat.take_pending_frames_refresh() {
                    self.api.fetch_session_frames(sid, 300);
                }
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
                            self.apply_and_persist_theme(ctx, ThemeId::YanqingObsidian);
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
                }) => {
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
                _ => {}
            }
        }
    }

    fn poll_periodic(&mut self) {
        if self.last_poll.elapsed() < self.recovery.poll_interval() {
            return;
        }
        self.last_poll = Instant::now();
        self.api.fetch_health();
        if !self.online {
            // Core 冷启动/离线阶段每 1 秒仅快速探活 /api/health，避免重复制造 10061 错误风暴；
            // 一旦就绪立即在 HealthTransition::BecameOnline 自动全量重刷当前页。
            return;
        }
        match self.tab {
            WorkspaceTab::Stage => {
                self.api.fetch_status();
                self.api.fetch_harnesses();
                self.api.fetch_ledger_stats();
                self.api.fetch_hmm_state(None);
            }
            WorkspaceTab::Chat => {
                if !self.chat.show_archived {
                    self.api.fetch_sessions();
                }
                self.api.fetch_status();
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

    /// 渲染顶部深邃琉璃导航栏（流体弹簧滑动激活胶囊 · 1px 渐隐极光底线 · 4 主题切换器 + 透明悬浮桌宠 + 全矢量图标）
    fn render_top_chrome(&mut self, ctx: &egui::Context, dt: f32) {
        let tp = active_palette();
        let cur_theme = active_theme();
        let active_accent = self.tab.accent();
        let mut switch_theme_to: Option<ThemeId> = None;
        let mut toggle_floating = false;
        let mut launch_standalone_pet = false;
        let mut unlock_passthrough = false;
        let floating_open = self.floating_companion_open;
        let floating_passthrough = self.is_floating_passthrough();

        egui::TopBottomPanel::top("top_nav")
            .exact_height(56.0)
            .frame(
                Frame::NONE
                    .fill(tp.bg_chrome)
                    .inner_margin(Margin::symmetric(14, 7)),
            )
            .show(ctx, |ui| {
                // 底部 1px 渐隐极光流光细线（随当前主题与 Tab 主题色呼应）
                let bar_rect = ui.max_rect().expand2(vec2(14.0, 7.0));
                let p = ui.painter();
                let y_bot = bar_rect.bottom() - 0.5;
                p.line_segment(
                    [pos2(bar_rect.left(), y_bot), pos2(bar_rect.right(), y_bot)],
                    Stroke::new(1.0_f32, palette::with_alpha(tp.border_glass, 140)),
                );
                let glow_span = (bar_rect.width() * 0.62).clamp(240.0, 760.0);
                paint_fading_hairline(
                    p,
                    bar_rect.center().x - glow_span * 0.5,
                    bar_rect.center().x + glow_span * 0.5,
                    y_bot,
                    1.35,
                    palette::mix_color(tp.accent_secondary, active_accent, 0.52, 148),
                );

                // 自适应 1024px–1920px 宽度预算（完整容纳 PR #39 Powertools 与 PR #44 既视感/委员会 9 标签）
                let visible_tabs = self.visible_workspace_tabs();
                let tab_cnt = visible_tabs.len();
                let avail_w = ui.available_width();
                let compact = avail_w < 1380.0 || (tab_cnt > 7 && avail_w < 1520.0);
                let nav_compact = avail_w < 1260.0 || (tab_cnt > 7 && avail_w < 1420.0);
                let ultra_compact = avail_w < 1180.0 || (tab_cnt > 7 && avail_w < 1280.0);
                let show_four_theme_pills = avail_w >= 1320.0 && (tab_cnt <= 7 || avail_w >= 1460.0);

                let est_brand_w = if ultra_compact {
                    108.0_f32
                } else if compact {
                    148.0_f32
                } else {
                    180.0_f32
                };
                let per_tab_w = if nav_compact { 62.0_f32 } else { 80.0_f32 };
                let est_nav_w = (tab_cnt as f32) * per_tab_w + 18.0;
                let est_right_w = if ultra_compact {
                    if self.lifecycle.is_spawned_by_self() {
                        282.0_f32
                    } else {
                        234.0_f32
                    }
                } else if compact {
                    if self.lifecycle.is_spawned_by_self() {
                        436.0_f32
                    } else {
                        354.0_f32
                    }
                } else if self.lifecycle.is_spawned_by_self() {
                    636.0_f32
                } else {
                    548.0_f32
                };
                let max_safe_gap = (avail_w - est_brand_w - est_nav_w - est_right_w).max(0.0);
                let ideal_left_gap = ((avail_w - est_nav_w) * 0.5 - est_brand_w).max(0.0);
                let lead_gap = ideal_left_gap.min(max_safe_gap).clamp(0.0, 120.0);

                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = if ultra_compact {
                        3.0
                    } else if compact {
                        4.0
                    } else {
                        6.0
                    };

                    // 左侧品牌星核徽标（带柔和呼吸外晕）+ 标题 + 版本微胶囊
                    let (orb_rect, orb_resp) =
                        ui.allocate_exact_size(vec2(26.0, 26.0), Sense::click());
                    if orb_resp.hovered() {
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                    }
                    let orb_hov = ui.ctx().animate_bool_with_time(
                        orb_resp.id.with("brand_orb_hov"),
                        orb_resp.hovered(),
                        0.15,
                    );
                    let orb_breath = 0.5 + 0.5 * (self.elapsed * 1.9).sin();
                    let halo_r = 15.5 + orb_breath * 4.5 + orb_hov * 3.5;
                    let halo_a = (36.0 + 22.0 * orb_breath + 26.0 * orb_hov) as u8;
                    let brand_col = tp.accent_highlight;
                    paint_radial_glow(
                        ui.painter(),
                        orb_rect.center(),
                        halo_r,
                        brand_col,
                        halo_a,
                    );
                    paint_icon(
                        ui.painter(),
                        orb_rect.center(),
                        21.0,
                        theme_icon_for(cur_theme),
                        brand_col,
                        self.elapsed,
                    );
                    if orb_resp
                        .on_hover_text(format!("AgentSoul v{APP_VERSION} · 返回星系舞台总览"))
                        .clicked()
                    {
                        self.switch_to_tab(WorkspaceTab::Stage);
                        self.set_focused_dim(None);
                    }

                    ui.label(
                        RichText::new("AgentSoul")
                            .size(if ultra_compact { 13.5 } else { 15.5 })
                            .strong()
                            .extra_letter_spacing(if ultra_compact { 0.1 } else { 0.45 })
                            .color(tp.text_primary),
                    );
                    if !compact {
                        render_version_chip(ui, APP_VERSION);
                    }

                    ui.add_space(lead_gap);

                    // 中间主工作台矢量胶囊托盘 + 流体弹簧阻尼滑动激活胶囊
                    let tray_slot = ui.painter().add(Shape::Noop);
                    let capsule_slot = ui.painter().add(Shape::Noop);
                    let mut active_tab_rect: Option<Rect> = None;

                    let tray_inner = Frame::NONE
                        .inner_margin(Margin::symmetric(if nav_compact { 3 } else { 5 }, 4))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x =
                                    if nav_compact { 2.0 } else { 4.0 };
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
                            });
                        });
                    paint_pill_tray_into_slot(
                        ui.painter(),
                        tray_slot,
                        tray_inner.response.rect,
                        13.0,
                        active_accent,
                    );

                    if let Some(target) = active_tab_rect {
                        let step_dt = dt.clamp(0.001, 0.033);
                        if !self.nav_capsule_init
                            || (self.nav_capsule_x - target.left()).abs() > 700.0
                        {
                            self.nav_capsule_x = target.left();
                            self.nav_capsule_w = target.width();
                            self.nav_capsule_vx = 0.0;
                            self.nav_capsule_vw = 0.0;
                            self.nav_capsule_init = true;
                        } else {
                            let k = 270.0_f32;
                            let d = 27.5_f32;
                            let ax = (target.left() - self.nav_capsule_x) * k
                                - self.nav_capsule_vx * d;
                            let aw = (target.width() - self.nav_capsule_w) * k
                                - self.nav_capsule_vw * d;
                            self.nav_capsule_vx += ax * step_dt;
                            self.nav_capsule_vw += aw * step_dt;
                            self.nav_capsule_x += self.nav_capsule_vx * step_dt;
                            self.nav_capsule_w =
                                (self.nav_capsule_w + self.nav_capsule_vw * step_dt).max(28.0);

                            if (target.left() - self.nav_capsule_x).abs() > 0.35
                                || (target.width() - self.nav_capsule_w).abs() > 0.35
                                || self.nav_capsule_vx.abs() > 1.0
                            {
                                ctx.request_repaint();
                            } else {
                                self.nav_capsule_x = target.left();
                                self.nav_capsule_w = target.width();
                                self.nav_capsule_vx = 0.0;
                                self.nav_capsule_vw = 0.0;
                            }
                        }

                        let cap_rect = Rect::from_min_size(
                            pos2(self.nav_capsule_x, target.top()),
                            vec2(self.nav_capsule_w, target.height()),
                        );
                        paint_spring_nav_capsule_into_slot(
                            ui.painter(),
                            capsule_slot,
                            cap_rect,
                            active_accent,
                        );
                    }

                    // 右侧：遥测 + Powertools + 透明悬浮桌宠 + 4 主题药丸切换器 + 托管控制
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
                            if compact { "" } else { "刷新" },
                            tp.accent_secondary,
                            false,
                            self.elapsed,
                        )
                        .on_hover_text("刷新当前页面并同步 Core 状态 (F5 / Ctrl+R)")
                        .clicked()
                        {
                            self.refresh_active_page(true);
                            self.show_toast("已刷新当前页面", true);
                        }

                        // Powertools 仪表盘入口（完整保留 PR #39）
                        if action_pill_button(
                            ui,
                            Some(IconKind::VitalPulse),
                            if ultra_compact {
                                ""
                            } else if compact {
                                "PT"
                            } else {
                                "Powertools"
                            },
                            tp.accent_secondary,
                            self.powertools.dashboard_open(),
                            self.elapsed,
                        )
                        .on_hover_text("Powertools 仪表盘：请求遥测、用量热力图、模型健康与价格")
                        .clicked()
                        {
                            self.powertools.toggle_dashboard();
                        }

                        let core_badge_full = if self.online {
                            match self.last_latency_ms {
                                Some(ms) => format!("Core :{} · {ms}ms", self.cfg.port),
                                None => format!("Core :{} · 在线", self.cfg.port),
                            }
                        } else {
                            "Core 离线".to_string()
                        };
                        let core_badge = if compact {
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
                        status_beacon(
                            ui,
                            &core_badge,
                            if self.online {
                                palette::NEON_CYAN
                            } else {
                                palette::SOFT_RED
                            },
                            self.online,
                            self.elapsed,
                        );

                        // 若悬浮桌宠处于鼠标穿透态，显示一键解锁胶囊
                        if floating_passthrough {
                            if action_pill_button(
                                ui,
                                Some(IconKind::Lock),
                                if ultra_compact { "" } else { "解穿透" },
                                palette::AMBER,
                                true,
                                self.elapsed,
                            )
                            .on_hover_text("悬浮桌宠当前为点击穿透态，点击立即恢复拖拽与触控交互")
                            .clicked()
                            {
                                unlock_passthrough = true;
                            }
                        }

                        // 独立常驻透明桌宠 2.0 入口（脱离主工作台独立进程运行，关闭主窗仍可常驻）
                        if action_pill_button(
                            ui,
                            Some(IconKind::Sparkles),
                            if ultra_compact { "" } else { "桌宠" },
                            tp.accent_primary,
                            false,
                            self.elapsed,
                        )
                        .on_hover_text("启动独立常驻透明桌宠 (--pet，关闭主窗仍可常驻)")
                        .clicked()
                        {
                            launch_standalone_pet = true;
                        }

                        // 独立无边框透明置顶悬浮桌宠开关（与主工作台共存，支持 Ctrl+Shift+C）
                        let float_label = if ultra_compact {
                            ""
                        } else if compact {
                            "悬浮"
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

                        // 4 套旗舰视觉主题切换器（宽屏 4 药丸直选组 · 窄窗单钮循环，支持 Ctrl+Shift+T）
                        if show_four_theme_pills {
                            let pill_slot = ui.painter().add(Shape::Noop);
                            let pill_inner = Frame::NONE
                                .inner_margin(Margin::symmetric(3, 2))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 2.0;
                                        for theme in ThemeId::ALL {
                                            let is_cur = cur_theme == theme;
                                            let t_pal = theme.palette();
                                            let (r, resp) = ui.allocate_exact_size(
                                                vec2(22.0, 22.0),
                                                Sense::click(),
                                            );
                                            if resp.hovered() {
                                                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                            }
                                            let hov = ui.ctx().animate_bool_with_time(
                                                resp.id.with("theme_dot_hov"),
                                                resp.hovered(),
                                                0.12,
                                            );
                                            if ui.is_rect_visible(r) {
                                                let pt = ui.painter();
                                                let cr = CornerRadius::same(11);
                                                if is_cur {
                                                    pt.rect_filled(
                                                        r,
                                                        cr,
                                                        palette::mix_color(
                                                            tp.bg_elevated,
                                                            t_pal.accent_highlight,
                                                            0.30,
                                                            238,
                                                        ),
                                                    );
                                                    pt.rect_stroke(
                                                        r,
                                                        cr,
                                                        Stroke::new(
                                                            1.15_f32,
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
                                                    13.0,
                                                    theme_icon_for(theme),
                                                    ic_col,
                                                    self.elapsed,
                                                );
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
                                13.0,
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
                                "停"
                            } else if compact {
                                "停Core"
                            } else {
                                "关窗停 Core"
                            };
                            toggle_pill_switch(
                                ui,
                                &mut self.lifecycle.stop_on_exit,
                                stop_lbl,
                                palette::NEON_CYAN,
                            )
                            .on_hover_text("关闭窗口时自动停止本客户端托管启动的 Core 进程");
                        }
                    });
                });
            });

        if let Some(target) = switch_theme_to {
            self.apply_and_persist_theme(ctx, target);
        }
        if self.close_prompt_open {
            self.show_close_prompt(ctx);
        }
        if unlock_passthrough {
            self.unlock_floating_passthrough(ctx);
        }
        if toggle_floating {
            self.toggle_floating_companion(ctx);
        }
        if launch_standalone_pet {
            match spawn_sibling_mode(true, &self.cfg) {
                Ok(()) => self.show_toast("已唤起独立常驻透明桌宠 (--pet)", true),
                Err(e) => self.show_toast(e, false),
            }
        }
    }

    /// 渲染底部极简暗玻璃状态栏（含 Alt+Space 灵犀快捷入口）
    fn render_bottom_chrome(&mut self, ctx: &egui::Context) {
        let tp = active_palette();
        let mut open_web_clicked = false;
        let mut open_lingxi_clicked = false;
        let global_hk = self.hotkey_service.is_registered();

        egui::TopBottomPanel::bottom("bottom_status")
            .exact_height(28.0)
            .frame(
                Frame::NONE
                    .fill(tp.bg_chrome)
                    .inner_margin(Margin::symmetric(14, 4)),
            )
            .show(ctx, |ui| {
                let bar_rect = ui.max_rect().expand2(vec2(14.0, 4.0));
                ui.painter().line_segment(
                    [
                        pos2(bar_rect.left(), bar_rect.top() + 0.5),
                        pos2(bar_rect.right(), bar_rect.top() + 0.5),
                    ],
                    Stroke::new(1.0_f32, palette::with_alpha(tp.border_glass, 140)),
                );

                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;

                    render_micro_badge(
                        ui,
                        Some(IconKind::Sparkles),
                        "GPU 原生引擎",
                        tp.accent_highlight,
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
                    render_micro_badge(
                        ui,
                        None,
                        self.font_report
                            .font_name
                            .as_deref()
                            .unwrap_or("默认字体"),
                        tp.text_muted,
                        self.elapsed,
                    );
                    render_micro_dot(ui);
                    let token_ok = self.cfg.token.is_some();
                    render_micro_badge(
                        ui,
                        Some(IconKind::Lock),
                        if token_ok { "Token 就绪" } else { "仅只读" },
                        if token_ok {
                            palette::NEON_CYAN
                        } else {
                            palette::AMBER
                        },
                        self.elapsed,
                    );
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
                        "灵犀 Alt+Space",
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
                            palette::AURORA_TEAL,
                            self.elapsed,
                        );
                    }

                    if let Some(toast) = &self.toast {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let col = if toast.ok {
                                palette::NEON_CYAN
                            } else {
                                palette::SOFT_RED
                            };
                            let kind = if toast.ok {
                                IconKind::Check
                            } else {
                                IconKind::Error
                            };
                            render_toast_pill(ui, kind, &toast.text, col, self.elapsed);
                        });
                    }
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
                        palette::NEON_CYAN
                    } else {
                        palette::SOFT_RED
                    };
                    ui.painter()
                        .circle_filled(dot_r.center(), 4.2, status_col);
                    ui.label(
                        RichText::new(cur_theme.display_name())
                            .size(12.0)
                            .strong()
                            .color(tp.text_primary),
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
                                palette::AMBER,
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
                                RichText::new(summary_text).size(11.2).color(summary_col),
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
                if let Some(act) = render_live2d_stage_with_soulrig(
                    ui,
                    &mut self.live2d_state,
                    &mut self.live2d_bank,
                    self.elapsed,
                    dt,
                    None,
                    Some(&mut self.soulrig),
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

    /// 渲染全局 / 应用内 Alt+Space 灵犀极速命令浮层（全键盘上下/回车/Esc操控 · ECHO 检索 · 4 主题 · 悬浮桌宠 · 10 动作 · 工作台）
    fn render_lingxi_launcher_overlay(&mut self, ctx: &egui::Context) {
        if !self.lingxi_open {
            return;
        }
        let tp = active_palette();
        let cur_theme = active_theme();

        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.lingxi_open = false;
            return;
        }

        #[derive(Clone)]
        enum LingxiCmd {
            SearchEcho(String),
            OpenEchoPtr(String),
            SetTheme(ThemeId),
            ToggleFloatingCompanion,
            LaunchStandalonePet,
            ToggleMiniCompanion,
            PlayMotion(&'static str),
            NewChat,
            OpenSoulArk,
            SyncTelemetry,
            RestartApp,
            JumpTab(WorkspaceTab),
        }

        struct LingxiItem {
            title: String,
            subtitle: String,
            badge: String,
            icon: IconKind,
            accent: Color32,
            cmd: LingxiCmd,
        }

        let query_trimmed = self.lingxi_query.trim().to_string();
        let q_lower = query_trimmed.to_lowercase();
        let matches_query = |haystack: &str| {
            q_lower.is_empty() || haystack.to_lowercase().contains(&q_lower)
        };

        let mut items: Vec<LingxiItem> = Vec::new();

        // 1. 当用户输入关键词时，置顶 ECHO 检索指令
        if !query_trimmed.is_empty() {
            items.push(LingxiItem {
                title: format!("ECHO 检索: {query_trimmed}"),
                subtitle: "向 Rust FTS5 + 图记忆引擎检索一手原文".to_string(),
                badge: "检索".to_string(),
                icon: IconKind::SearchEcho,
                accent: tp.accent_primary,
                cmd: LingxiCmd::SearchEcho(query_trimmed.clone()),
            });
        }

        // 2. 已有 ECHO 检索命中直达条目（支持方向键直接选中打开）
        if let Some(res) = &self.panels.echo_search_result {
            for hit in res.results.iter().take(5) {
                let hit_ptr = hit.ptr.as_deref().unwrap_or("").trim();
                if hit_ptr.is_empty() {
                    continue;
                }
                let snip: String = hit
                    .snippet
                    .as_deref()
                    .unwrap_or("")
                    .replace('\n', " ")
                    .chars()
                    .take(56)
                    .collect();
                items.push(LingxiItem {
                    title: hit_ptr.to_string(),
                    subtitle: snip,
                    badge: hit.role.clone().unwrap_or_else(|| "ECHO".to_string()),
                    icon: IconKind::SearchEcho,
                    accent: tp.accent_secondary,
                    cmd: LingxiCmd::OpenEchoPtr(hit_ptr.to_string()),
                });
            }
        }

        // 3. 悬浮桌宠、独立常驻桌宠 2.0 与伴随态
        if matches_query("悬浮桌宠 透明 置顶 companion floating pet 桌宠") {
            items.push(LingxiItem {
                title: if self.floating_companion_open {
                    "收起透明悬浮桌宠".to_string()
                } else {
                    "唤出透明悬浮桌宠".to_string()
                },
                subtitle: "独立无边框透明置顶窗口 · 与主工作台并存".to_string(),
                badge: "Ctrl+Shift+C".to_string(),
                icon: IconKind::FloatingPet,
                accent: tp.accent_highlight,
                cmd: LingxiCmd::ToggleFloatingCompanion,
            });
        }
        if matches_query("独立桌宠 常驻桌宠 pet standalone desktop 桌宠") {
            items.push(LingxiItem {
                title: "启动独立常驻透明桌宠".to_string(),
                subtitle: "独立进程运行 · 关闭主工作台后依然常驻桌面".to_string(),
                badge: "--pet".to_string(),
                icon: IconKind::Sparkles,
                accent: tp.accent_primary,
                cmd: LingxiCmd::LaunchStandalonePet,
            });
        }

        // 4. 全部 4 套视觉主题
        for theme in ThemeId::ALL {
            let search_key = format!(
                "主题 theme {} {} {}",
                theme.display_name(),
                theme.short_label_zh(),
                theme.as_str()
            );
            if matches_query(&search_key) {
                let active_tag = if cur_theme == theme { "当前" } else { "主题" };
                items.push(LingxiItem {
                    title: format!("切换主题 · {}", theme.display_name()),
                    subtitle: theme.subtitle().to_string(),
                    badge: active_tag.to_string(),
                    icon: theme_icon_for(theme),
                    accent: theme.palette().accent_highlight,
                    cmd: LingxiCmd::SetTheme(theme),
                });
            }
        }

        // 5. 快捷系统动作（新建对话 / 伴随态 / 灵魂方舟 / 同步遥测）
        if matches_query("新会话 新建对话 chat new session") {
            items.push(LingxiItem {
                title: "新建对话会话".to_string(),
                subtitle: "立即创建新会话并聚焦对话工作台".to_string(),
                badge: "Ctrl+N".to_string(),
                icon: IconKind::Sparkles,
                accent: palette::NEON_CYAN,
                cmd: LingxiCmd::NewChat,
            });
        }
        if matches_query("伴随态 迷你 companion mini") {
            items.push(LingxiItem {
                title: if self.companion_mode {
                    "退出伴随态".to_string()
                } else {
                    "进入伴随态".to_string()
                },
                subtitle: "切换主窗 380x540 迷你置顶速聊模式".to_string(),
                badge: "窗口".to_string(),
                icon: IconKind::Layers,
                accent: tp.accent_secondary,
                cmd: LingxiCmd::ToggleMiniCompanion,
            });
        }
        if matches_query("灵魂方舟 ark 导出 备份") {
            items.push(LingxiItem {
                title: "灵魂方舟".to_string(),
                subtitle: "打开加密导出与离线恢复工作台".to_string(),
                badge: "设置".to_string(),
                icon: IconKind::ArkShield,
                accent: palette::NEON_CYAN,
                cmd: LingxiCmd::OpenSoulArk,
            });
        }
        if matches_query("刷新 页面 同步 遥测 sync refresh reload f5") {
            items.push(LingxiItem {
                title: "刷新当前页面".to_string(),
                subtitle: "清空瞬态异常并重新拉取当前页与 Core 实时状态 (F5 / Ctrl+R)".to_string(),
                badge: "F5".to_string(),
                icon: IconKind::RefreshSync,
                accent: tp.accent_primary,
                cmd: LingxiCmd::SyncTelemetry,
            });
        }
        if matches_query("重启 重新启动 restart reboot") {
            items.push(LingxiItem {
                title: "重启 AgentSoul".to_string(),
                subtitle: "优雅收尾后自动重新拉起桌面端".to_string(),
                badge: "系统".to_string(),
                icon: IconKind::RefreshSync,
                accent: palette::AMBER,
                cmd: LingxiCmd::RestartApp,
            });
        }

        // 6. 全部可见工作台跳转
        let visible_tabs = self.visible_workspace_tabs();
        for (idx, tab) in visible_tabs.iter().copied().enumerate() {
            let search_key = format!("工作台 tab {} {}", tab.label_zh(), idx + 1);
            if matches_query(&search_key) {
                items.push(LingxiItem {
                    title: format!("跳转工作台 · {}", tab.label_zh()),
                    subtitle: format!("快捷键 Ctrl+{}", idx + 1),
                    badge: format!("Ctrl+{}", idx + 1),
                    icon: tab.icon(),
                    accent: tab.accent(),
                    cmd: LingxiCmd::JumpTab(tab),
                });
            }
        }

        // 7. 全部 10 个内置 3D 动作编舞
        for spec in BUILTIN_MOTION_SPECS {
            let search_key = format!(
                "动作 编舞 3d motion {} {} {}",
                spec.id, spec.full_zh, spec.short_zh
            );
            if matches_query(&search_key) {
                items.push(LingxiItem {
                    title: format!("3D 动作 · {}", spec.full_zh),
                    subtitle: format!("播放 SoulRig 编舞 ({})", spec.id),
                    badge: spec.short_zh.to_string(),
                    icon: IconKind::Butterfly,
                    accent: tp.accent_primary,
                    cmd: LingxiCmd::PlayMotion(spec.id),
                });
            }
        }

        // 修正高亮索引边界并处理键盘上下选择与回车执行
        let item_count = items.len();
        if item_count == 0 {
            self.lingxi_selected_idx = 0;
        } else {
            self.lingxi_selected_idx = self.lingxi_selected_idx.min(item_count - 1);
        }

        let arrow_down = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowDown));
        let arrow_up = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowUp));
        let enter_exec = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
        if item_count > 0 {
            if arrow_down {
                self.lingxi_selected_idx = (self.lingxi_selected_idx + 1) % item_count;
            } else if arrow_up {
                self.lingxi_selected_idx =
                    (self.lingxi_selected_idx + item_count - 1) % item_count;
            }
        }

        let screen = ctx.screen_rect();
        let mut close_now = false;
        let mut chosen_cmd: Option<LingxiCmd> = None;
        if enter_exec && item_count > 0 {
            chosen_cmd = Some(items[self.lingxi_selected_idx].cmd.clone());
        }

        // 暗幕背景（点击面板外部即秒关）
        egui::Area::new(Id::new("lingxi_launcher_backdrop"))
            .order(Order::Foreground)
            .fixed_pos(screen.min)
            .interactable(true)
            .show(ctx, |ui| {
                let (_, bg_resp) = ui.allocate_exact_size(screen.size(), Sense::click());
                ui.painter().rect_filled(
                    screen,
                    CornerRadius::ZERO,
                    Color32::from_rgba_unmultiplied(3, 7, 16, 168),
                );
                if bg_resp.clicked() {
                    close_now = true;
                }
            });

        // 居中琉璃命令面板
        let card_w = 592.0_f32.min((screen.width() - 32.0).max(320.0));
        let top_y = (screen.height() * 0.11).clamp(40.0, 116.0);

        egui::Area::new(Id::new("lingxi_launcher_card"))
            .order(Order::Foreground)
            .anchor(Align2::CENTER_TOP, vec2(0.0, top_y))
            .interactable(true)
            .show(ctx, |ui| {
                ui.set_min_width(card_w);
                ui.set_max_width(card_w);

                let bg_slot = ui.painter().add(Shape::Noop);
                let inner = Frame::NONE
                    .inner_margin(Margin::same(16))
                    .show(ui, |ui| {
                        ui.set_min_width(card_w - 32.0);
                        ui.set_max_width(card_w - 32.0);

                        // 标题行
                        ui.horizontal(|ui| {
                            paint_icon(
                                ui.painter(),
                                ui.cursor().min + vec2(10.0, 10.0),
                                18.0,
                                theme_icon_for(cur_theme),
                                tp.accent_highlight,
                                self.elapsed,
                            );
                            ui.add_space(24.0);
                            ui.label(
                                RichText::new("灵犀极速唤起")
                                    .size(15.0)
                                    .strong()
                                    .color(tp.text_primary),
                            );
                            render_kbd_chip(ui, "Up/Down");
                            render_kbd_chip(ui, "Enter");
                            render_kbd_chip(ui, "Esc");
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if action_pill_button(
                                    ui,
                                    Some(IconKind::Close),
                                    "",
                                    tp.text_secondary,
                                    false,
                                    self.elapsed,
                                )
                                .clicked()
                                {
                                    close_now = true;
                                }
                            });
                        });

                        ui.add_space(10.0);

                        // 统一检索与命令过滤输入框
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            let edit_w = (ui.available_width() - 106.0).max(160.0);
                            let edit_resp = ui.add_sized(
                                vec2(edit_w, 34.0),
                                egui::TextEdit::singleline(&mut self.lingxi_query)
                                    .id(Id::new("lingxi_search_input"))
                                    .hint_text("输入检索 ECHO、切换主题、唤出桌宠或播放 3D 动作...")
                                    .margin(Margin::symmetric(12, 8)),
                            );
                            if self.lingxi_focus_pending {
                                edit_resp.request_focus();
                                self.lingxi_focus_pending = false;
                            }
                            if edit_resp.changed() {
                                self.lingxi_selected_idx = 0;
                            }
                            if action_pill_button(
                                ui,
                                Some(IconKind::SearchEcho),
                                "ECHO 检索",
                                tp.accent_primary,
                                true,
                                self.elapsed,
                            )
                            .clicked()
                            {
                                let q = self.lingxi_query.trim().to_string();
                                if !q.is_empty() {
                                    chosen_cmd = Some(LingxiCmd::SearchEcho(q));
                                }
                            }
                        });

                        if self.panels.search_busy {
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new("正在向 Rust ECHO 引擎检索...")
                                    .size(11.5)
                                    .color(tp.accent_secondary),
                            );
                        }

                        ui.add_space(10.0);
                        let sep_y = ui.cursor().min.y;
                        paint_fading_hairline(
                            ui.painter(),
                            ui.cursor().min.x,
                            ui.cursor().min.x + ui.available_width(),
                            sep_y,
                            1.0,
                            palette::with_alpha(tp.border_glass, 140),
                        );
                        ui.add_space(8.0);

                        // 全键盘可导航命令列表（支持上下键滚动高亮 + Enter 立即执行）
                        let list_h = (screen.height() * 0.48).clamp(210.0, 360.0);
                        ScrollArea::vertical()
                            .id_salt("lingxi_unified_commands")
                            .max_height(list_h)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 4.0;
                                for (idx, item) in items.iter().enumerate() {
                                    let selected = idx == self.lingxi_selected_idx;
                                    let row_w = ui.available_width().max(240.0);
                                    let (row_rect, row_resp) =
                                        ui.allocate_exact_size(vec2(row_w, 40.0), Sense::click());
                                    if row_resp.hovered() {
                                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                        self.lingxi_selected_idx = idx;
                                    }
                                    if selected && (arrow_down || arrow_up) {
                                        row_resp.scroll_to_me(Some(Align::Center));
                                    }
                                    if ui.is_rect_visible(row_rect) {
                                        let pt = ui.painter();
                                        let cr = CornerRadius::same(9);
                                        let fill = if selected {
                                            palette::mix_color(
                                                tp.bg_elevated,
                                                item.accent,
                                                0.16,
                                                236,
                                            )
                                        } else {
                                            palette::with_alpha(tp.bg_input, 155)
                                        };
                                        let border = if selected {
                                            palette::with_alpha(item.accent, 185)
                                        } else {
                                            palette::with_alpha(tp.border_glass, 88)
                                        };
                                        pt.rect_filled(row_rect, cr, fill);
                                        pt.rect_stroke(
                                            row_rect,
                                            cr,
                                            Stroke::new(if selected { 1.2_f32 } else { 1.0_f32 }, border),
                                            StrokeKind::Inside,
                                        );
                                        if selected {
                                            let bar = Rect::from_min_max(
                                                pos2(row_rect.left() + 3.0, row_rect.top() + 7.0),
                                                pos2(
                                                    row_rect.left() + 6.0,
                                                    row_rect.bottom() - 7.0,
                                                ),
                                            );
                                            pt.rect_filled(bar, CornerRadius::same(2), item.accent);
                                        }

                                        let ic_c = pos2(row_rect.left() + 22.0, row_rect.center().y);
                                        paint_icon(
                                            pt,
                                            ic_c,
                                            14.5,
                                            item.icon,
                                            item.accent,
                                            self.elapsed,
                                        );

                                        pt.text(
                                            pos2(row_rect.left() + 38.0, row_rect.top() + 12.0),
                                            Align2::LEFT_CENTER,
                                            &item.title,
                                            FontId::proportional(12.6),
                                            if selected {
                                                tp.text_primary
                                            } else {
                                                tp.text_secondary
                                            },
                                        );
                                        pt.text(
                                            pos2(row_rect.left() + 38.0, row_rect.bottom() - 10.0),
                                            Align2::LEFT_CENTER,
                                            &item.subtitle,
                                            FontId::proportional(10.3),
                                            tp.text_muted,
                                        );

                                        let right_lbl = if selected {
                                            format!("{} · Enter", item.badge)
                                        } else {
                                            item.badge.clone()
                                        };
                                        pt.text(
                                            pos2(row_rect.right() - 12.0, row_rect.center().y),
                                            Align2::RIGHT_CENTER,
                                            right_lbl,
                                            FontId::monospace(10.0),
                                            if selected { item.accent } else { tp.text_muted },
                                        );
                                    }
                                    if row_resp.clicked() {
                                        chosen_cmd = Some(item.cmd.clone());
                                    }
                                }
                            });
                    });

                paint_glass_panel_into_slot(
                    ui.painter(),
                    bg_slot,
                    inner.response.rect,
                    16.0,
                    tp.bg_glass_strong,
                    tp.accent_primary,
                    true,
                );
            });

        if let Some(cmd) = chosen_cmd {
            match cmd {
                LingxiCmd::SearchEcho(q) => {
                    self.panels.search_busy = true;
                    self.panels.search_error = None;
                    self.api.search_echo_fts(q, EchoSurface::Both, 8);
                }
                LingxiCmd::OpenEchoPtr(ptr) => {
                    if self.companion_mode {
                        self.toggle_companion_mode(ctx);
                    }
                    self.open_echo_ptr_and_switch(ptr);
                    self.lingxi_open = false;
                }
                LingxiCmd::SetTheme(target) => {
                    self.apply_and_persist_theme(ctx, target);
                    self.lingxi_open = false;
                }
                LingxiCmd::ToggleFloatingCompanion => {
                    self.toggle_floating_companion(ctx);
                    self.lingxi_open = false;
                }
                LingxiCmd::LaunchStandalonePet => {
                    match spawn_sibling_mode(true, &self.cfg) {
                        Ok(()) => self.show_toast("已唤起独立常驻透明桌宠 (--pet)", true),
                        Err(e) => self.show_toast(e, false),
                    }
                    self.lingxi_open = false;
                }
                LingxiCmd::ToggleMiniCompanion => {
                    self.toggle_companion_mode(ctx);
                    self.lingxi_open = false;
                }
                LingxiCmd::PlayMotion(mid) => {
                    if self.soulrig.play_motion(mid) {
                        let lbl = find_motion_spec(mid).map(|s| s.full_zh).unwrap_or(mid);
                        self.live2d_state.speak(format!("为你演示「{lbl}」！"), 3.0);
                        self.show_toast(format!("已触发 3D 动作：{lbl}"), true);
                    }
                    self.lingxi_open = false;
                }
                LingxiCmd::NewChat => {
                    if self.companion_mode {
                        self.toggle_companion_mode(ctx);
                    }
                    self.switch_to_tab(WorkspaceTab::Chat);
                    self.chat.trigger_new_session(&self.api);
                    self.lingxi_open = false;
                }
                LingxiCmd::OpenSoulArk => {
                    if self.companion_mode {
                        self.toggle_companion_mode(ctx);
                    }
                    self.settings.sub_tab = SettingsSubTab::SoulArk;
                    self.switch_to_tab(WorkspaceTab::Settings);
                    self.lingxi_open = false;
                }
                LingxiCmd::SyncTelemetry => {
                    self.refresh_active_page(true);
                    self.show_toast("已通过灵犀刷新当前页面", true);
                    self.lingxi_open = false;
                }
                LingxiCmd::RestartApp => {
                    self.lingxi_open = false;
                    self.request_app_restart(ctx);
                }
                LingxiCmd::JumpTab(tab) => {
                    if self.companion_mode {
                        self.toggle_companion_mode(ctx);
                    }
                    self.switch_to_tab(tab);
                    self.lingxi_open = false;
                }
            }
        }
        if close_now {
            self.lingxi_open = false;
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
                    if let Some(outcome) = self.soulrig.interact_manifest_at(nx, ny) {
                        self.live2d_state.speak(outcome.whisper, 3.8);
                    } else {
                        let _ = self.soulrig.play_motion("wave_hello");
                        self.live2d_state.speak("在呢，随时听候差遣。", 3.2);
                    }
                }
                FloatingCmd::PlayMotion(mid) => {
                    if self.soulrig.play_motion(mid) {
                        let lbl = find_motion_spec(mid).map(|s| s.full_zh).unwrap_or(mid);
                        self.live2d_state.speak(format!("演示「{lbl}」中！"), 3.0);
                    }
                }
                FloatingCmd::StopMotion => {
                    self.soulrig.stop_motion();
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
                }
            }
        }
    }

    /// 渲染独立无边框透明置顶悬浮桌宠视口（`show_viewport_deferred` · 60fps SoulRig v3 · 自动淡隐琉璃 HUD · 轻语气泡）
    fn render_floating_companion_viewport(
        &mut self,
        ctx: &egui::Context,
        dt: f32,
        stage_evaluated_this_frame: bool,
    ) {
        if !self.floating_companion_open {
            return;
        }

        // 若本帧主窗口已步进并求值（Live2D 舞台或 Chat PiP），直接复用该帧，杜绝双步进物理
        let frame_pair = if stage_evaluated_this_frame {
            self.soulrig.latest_evaluated_frame().or_else(|| {
                self.soulrig
                    .evaluate_frame_shared(ctx.cumulative_pass_nr(), &self.live2d_state, dt)
            })
        } else {
            self.soulrig
                .evaluate_frame_shared(ctx.cumulative_pass_nr(), &self.live2d_state, dt)
        };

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

        if let Ok(mut st) = self.floating_bridge.lock() {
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
            st.elapsed = self.elapsed;
        }

        let bridge = Arc::clone(&self.floating_bridge);
        let gl_slot = self.floating_gl.clone();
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

            // 读取当前共享快照并处理穿透/贴角同步命令
            let (
                doc_opt,
                eval_opt,
                theme,
                v_energy,
                bounce,
                whisper,
                active_mid,
                passthrough,
                show_all,
                elapsed,
                hud_alpha,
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
                let target_alpha = if hovered || st.show_all_motions { 1.0 } else { 0.0 };
                st.hud_alpha += (target_alpha - st.hud_alpha) * (vp_dt * 8.5).min(1.0);
                if st.hud_alpha < 0.01 && target_alpha == 0.0 {
                    st.hud_alpha = 0.0;
                }

                (
                    st.doc.clone(),
                    st.eval.clone(),
                    st.theme,
                    st.voice_energy,
                    st.bounce,
                    st.whisper.clone(),
                    st.active_motion_id.clone(),
                    st.passthrough,
                    st.show_all_motions,
                    st.elapsed,
                    st.hud_alpha,
                )
            };

            let tp = theme.palette();
            egui::CentralPanel::default()
                .frame(Frame::NONE.fill(Color32::TRANSPARENT))
                .show(vp_ctx, |ui| {
                    let full = ui.max_rect();

                    // 1. 透明画布角色交互区（拖拽直接拖动窗口 / 双击唤起主窗 / 单击触发 SkinInteractionManifest 触控）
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

                    // 2. 极轻柔透明月晕光环（绝无不透明黑色矩形底，仅环绕角色底部的空气感月光）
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

                    // 3. 在透明画布上直接绘制 60fps 31 层 SoulRig v3 骨骼活体
                    let mut painted_gl = false;
                    if let (Some(doc), Some(eval)) = (doc_opt, eval_opt) {
                        painted_gl = gl_slot.paint_transparent(
                            p,
                            full,
                            char_rect,
                            doc,
                            eval,
                            bounce,
                        );
                    }
                    if !painted_gl {
                        // 离线或无 `.soulrig` 资产时的轻盈透明月蝶灵核兜底（同样零黑底）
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

                    // 4. 头顶半透明琉璃轻语气泡（互动或收到对话回复时温柔浮现）
                    if let Some(ref line) = whisper {
                        let clipped: String = line.chars().take(28).collect();
                        let display = if line.chars().count() > 28 {
                            format!("{clipped}…")
                        } else {
                            clipped
                        };
                        let galley = p.layout_no_wrap(
                            display,
                            FontId::proportional(11.5),
                            tp.text_primary,
                        );
                        let bw = (galley.size().x + 22.0).min(full.width() - 24.0);
                        let bh = 28.0_f32;
                        let bubble_y = if hud_alpha > 0.25 {
                            full.top() + 40.0
                        } else {
                            full.top() + 12.0
                        };
                        let bubble_rect = Rect::from_center_size(
                            pos2(full.center().x, bubble_y + bh * 0.5),
                            vec2(bw, bh),
                        );
                        p.rect_filled(
                            bubble_rect,
                            CornerRadius::same(14),
                            palette::with_alpha(tp.bg_glass_strong, 214),
                        );
                        p.rect_stroke(
                            bubble_rect,
                            CornerRadius::same(14),
                            Stroke::new(
                                1.0_f32,
                                palette::with_alpha(tp.accent_highlight, 155),
                            ),
                            StrokeKind::Inside,
                        );
                        p.galley(
                            pos2(
                                bubble_rect.center().x - galley.size().x * 0.5,
                                bubble_rect.center().y - galley.size().y * 0.5,
                            ),
                            galley,
                            tp.text_primary,
                        );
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
                                                            .size(10.5)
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
                                                palette::AMBER,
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
                                                palette::SOFT_RED,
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

                        // 底部微控制条：5 快捷 3D 动作 + 可展开全部 10 动作抽屉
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
                                    .inner_margin(Margin::symmetric(8, 4))
                                    .show(ui, |ui| {
                                        ui.vertical_centered(|ui| {
                                            ui.spacing_mut().item_spacing.y = 4.0;
                                            if show_all {
                                                ui.horizontal_wrapped(|ui| {
                                                    ui.set_max_width(284.0);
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
                                                                if active {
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
                                                    if show_all { "收起" } else { "全10" },
                                                    show_all,
                                                    tp.accent_secondary,
                                                    hud_alpha,
                                                )
                                                .on_hover_text("展开或收起全部 10 项 3D 动作编舞")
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

            // 悬浮桌宠保持 60fps 灵动刷新
            vp_ctx.request_repaint_after(Duration::from_millis(16));
        });
    }

    /// 渲染舞台顶部悬浮双舞台切换胶囊（「星系观测」↔「灵境 Live2D」+ Tab 提示 + 暗玻璃同步按钮）
    fn render_floating_stage_switcher(&mut self, ctx: &egui::Context, stage_rect: Rect) {
        let accent = match self.stage_mode {
            StageMode::Galaxy => palette::NEON_CYAN,
            StageMode::Live2D => palette::VIOLET,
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
                                palette::NEON_CYAN,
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
                                palette::VIOLET,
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
                paint_glass_panel_into_slot(
                    ui.painter(),
                    bg_slot,
                    inner.response.rect,
                    18.0,
                    active_palette().bg_glass_strong,
                    accent,
                    true,
                );
            });
    }

    /// 渲染底部悬浮 Soul 六层一镜到底快捷胶囊条（双舞台共享，自动避让底层动作条/HMM 胶囊，支持 0–6 / Esc）
    fn render_floating_layer_dock(&mut self, ctx: &egui::Context, stage_rect: Rect) -> f32 {
        let tp = active_palette();
        let dock_accent = self
            .focused_dim
            .map(|d| d.base_color())
            .unwrap_or(tp.accent_highlight);
        // 自动避让：Galaxy 无 HMM 胶囊时贴底 14px；有 HMM 胶囊时上浮至 54px；Live2D 舞台平滑上浮至 64px 避开底部 7 态动作条
        let galaxy_pad = if self.extract_hmm_top_title().is_some() {
            54.0_f32
        } else {
            14.0_f32
        };
        let live2d_pad = 64.0_f32;
        let stage_bottom_pad = galaxy_pad + (live2d_pad - galaxy_pad) * self.stage_transition;
        let bottom_offset = (ctx.screen_rect().bottom() - stage_rect.bottom()) + stage_bottom_pad;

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
                                palette::NEON_CYAN
                            } else {
                                palette::SOFT_RED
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

                            let (sep, _) = ui.allocate_exact_size(vec2(1.0, 16.0), Sense::hover());
                            ui.painter().line_segment(
                                [sep.center_top(), sep.center_bottom()],
                                Stroke::new(1.0_f32, palette::with_alpha(tp.border_glass, 96)),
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
                paint_glass_panel_into_slot(
                    ui.painter(),
                    bg_slot,
                    inner.response.rect,
                    18.0,
                    tp.bg_glass_strong,
                    dock_accent,
                    true,
                );
            });

        stage_bottom_pad
    }

    /// 渲染右侧半透明毛玻璃层详情滑出抽屉（平滑缓动，展示真实遥测 + 环形健康仪表 + 一键进工作台）
    fn render_floating_layer_drawer(
        &mut self,
        ctx: &egui::Context,
        stage_rect: Rect,
        dock_bottom_pad: f32,
    ) {
        if self.drawer_open_anim <= 0.01 {
            return;
        }
        let Some(dim) = self.focused_dim.or(self.last_drawer_dim) else {
            return;
        };

        let tp = active_palette();
        let eased = ease_out_cubic(self.drawer_open_anim);
        let drawer_w = 328.0_f32.min((stage_rect.width() - 32.0).max(240.0));
        let top_pad = 64.0_f32;
        let bot_pad = (dock_bottom_pad + 46.0).clamp(64.0, 118.0);
        let drawer_h = (stage_rect.height() - top_pad - bot_pad).clamp(240.0, 640.0);
        let slide_offset = (1.0 - eased) * (drawer_w + 28.0);
        let x = stage_rect.right() - 14.0 - drawer_w + slide_offset;
        let y = stage_rect.top() + top_pad;
        let drawer_rect = Rect::from_min_size(pos2(x, y), vec2(drawer_w, drawer_h));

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

        egui::Area::new(Id::new("soul_layer_detail_drawer"))
            .order(Order::Foreground)
            .fixed_pos(drawer_rect.min)
            .interactable(self.drawer_open_anim > 0.35)
            .show(ctx, |ui| {
                ui.set_clip_rect(stage_rect);
                ui.set_min_size(drawer_rect.size());
                ui.set_max_size(drawer_rect.size());

                // 左边缘 3 层柔和极光外晕投影 + 1px 高光分割细丝
                paint_drawer_left_aura(ui.painter(), drawer_rect, accent, eased);

                paint_glass_panel(
                    ui.painter(),
                    drawer_rect,
                    16.0,
                    tp.bg_glass_strong,
                    accent,
                    true,
                );

                // 抽屉左沿 1px 渐隐水晶高光分割丝
                paint_vertical_fading_hairline(
                    ui.painter(),
                    drawer_rect.left() + 0.8,
                    drawer_rect.top() + 18.0,
                    drawer_rect.bottom() - 18.0,
                    1.15,
                    palette::mix_color(tp.text_primary, accent, 0.45, (148.0 * eased) as u8),
                );

                Frame::NONE
                    .inner_margin(Margin::same(14))
                    .show(ui, |ui| {
                        ui.set_min_size(drawer_rect.size() - vec2(28.0, 28.0));
                        ui.set_max_size(drawer_rect.size() - vec2(28.0, 28.0));

                        // 1. 抽屉顶部标题行 + 关闭按钮
                        ui.horizontal(|ui| {
                            let (ic_r, _) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::hover());
                            ui.painter().circle_filled(
                                ic_r.center(),
                                12.5,
                                palette::with_alpha(accent, 34),
                            );
                            ui.painter().circle_stroke(
                                ic_r.center(),
                                12.5,
                                Stroke::new(1.0_f32, palette::with_alpha(accent, 130)),
                            );
                            paint_icon(
                                ui.painter(),
                                ic_r.center(),
                                14.0,
                                dimension_icon(dim),
                                accent,
                                self.elapsed,
                            );

                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 1.0;
                                ui.label(
                                    RichText::new(dim.short_zh())
                                        .size(14.5)
                                        .strong()
                                        .color(tp.text_primary),
                                );
                                ui.label(
                                    RichText::new(dim.label())
                                        .size(11.0)
                                        .color(tp.text_muted),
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
                            });
                        });

                        ui.add_space(10.0);

                        // 2. 健康度环形仪表 + 状态摘要卡片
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
                                    ui.add_space(6.0);
                                    ui.vertical(|ui| {
                                        ui.spacing_mut().item_spacing.y = 5.0;
                                        status_beacon(
                                            ui,
                                            level_label,
                                            level_col,
                                            self.online && level_col == palette::NEON_CYAN,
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
                                            RichText::new(note)
                                                .size(11.0)
                                                .color(tp.text_muted),
                                        );
                                    });
                                });
                            });
                        paint_glass_panel_into_slot(
                            ui.painter(),
                            summary_slot,
                            summary_resp.response.rect,
                            12.0,
                            palette::mix_color(tp.bg_card, accent, 0.06, 210),
                            accent,
                            false,
                        );

                        // 3. 真实延迟微折线图（采集 >=2 次 /api/health 响应后显示）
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
                                        ui.label(
                                            RichText::new(format!("{ms} ms"))
                                                .size(11.0)
                                                .strong()
                                                .color(accent),
                                        );
                                    }
                                });
                            });
                            let (sp_rect, _) = ui.allocate_exact_size(
                                vec2(ui.available_width(), 30.0),
                                Sense::hover(),
                            );
                            paint_sparkline(ui.painter(), sp_rect, &self.latency_history, accent);
                        }

                        ui.add_space(10.0);

                        // 4. 真实层指标明细滚动区
                        let footer_h = 42.0_f32;
                        let scroll_h = (ui.available_height() - footer_h).max(60.0);
                        ScrollArea::vertical()
                            .id_salt(("drawer_metrics", dim.key()))
                            .max_height(scroll_h)
                            .auto_shrink([false; 2])
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 6.0;

                                // 优先呈现真实 /api/status.layers[dim.key()].items（交替暗纹层次排版）
                                let mut row_idx = 0usize;
                                if let Some(layer) = &layer_opt {
                                    if !layer.items.is_empty() {
                                        for item in &layer.items {
                                            render_drawer_metric_row(
                                                ui,
                                                row_idx,
                                                &item.label,
                                                &item.display_value(),
                                                item.sub
                                                    .as_deref()
                                                    .or(item.why.as_deref()),
                                                if item.na {
                                                    palette::AMBER
                                                } else {
                                                    tp.text_primary
                                                },
                                                accent,
                                            );
                                            row_idx += 1;
                                        }
                                    }
                                }

                                // 补充该层来自 /api/health & /api/harnesses 的实时真数据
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

                                if layer_opt
                                    .as_ref()
                                    .map(|l| l.items.is_empty())
                                    .unwrap_or(true)
                                    && !self.online
                                {
                                    ui.label(
                                        RichText::new("Core 当前离线，等待连接后自动同步真实指标。")
                                            .size(11.5)
                                            .color(tp.text_muted),
                                    );
                                }
                            });

                        // 5. 底部渐隐分隔丝与一键操作栏
                        ui.add_space(6.0);
                        let sep_y = ui.cursor().min.y;
                        paint_fading_hairline(
                            ui.painter(),
                            ui.cursor().min.x + 6.0,
                            ui.cursor().min.x + ui.available_width() - 6.0,
                            sep_y,
                            1.0,
                            palette::mix_color(tp.border_glass, accent, 0.35, 110),
                        );
                        ui.add_space(7.0);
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
            if let Some(bg) = &self.live2d_bank.workshop_bg {
                let rect = ui.max_rect();
                ui.painter().image(
                    bg.id(),
                    rect,
                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                    Color32::from_rgba_unmultiplied(255, 255, 255, 58),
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
        self.drain_api_events(ctx);
        if let Some((msg, ok)) = self.soulrig.poll(&mut self.live2d_state) {
            self.show_toast(msg, ok);
        }
        self.drain_floating_companion_cmds(ctx);
        self.poll_periodic();

        // 1. 消费全局 Alt+Space 热键 / 应用内 Alt+Space / 系统托盘左键与原生右键菜单 / 全局快捷键 / 设置主题切换
        if self.hotkey_service.take_triggered() {
            self.open_lingxi_launcher();
            ctx.send_viewport_cmd(ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(ViewportCommand::Focus);
            ctx.request_repaint();
        }
        let alt_space = ctx.input_mut(|i| i.consume_key(Modifiers::ALT, Key::Space));
        if alt_space {
            if self.lingxi_open {
                self.lingxi_open = false;
            } else {
                self.open_lingxi_launcher();
            }
            ctx.request_repaint();
        }
        // ★ 拦截点 X：主窗口是 eframe 建的，WM_CLOSE 不走托盘 WndProc，
        //   所以在这里用 close_requested + CancelClose 撤销退出，改成弹框。
        if ctx.input(|i| i.viewport().close_requested()) {
            if self.allow_close {
                // 用户在弹框里明确选了「退出」——放行，不再拦
            } else {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.close_prompt_open = true;
                ctx.request_repaint();
            }
        }
        if self.tray_icon.take_activate_requested() {
            ctx.send_viewport_cmd(ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(ViewportCommand::Focus);
            ctx.request_repaint();
        }
        for tray_action in self.tray_icon.drain_actions() {
            match tray_action {
                TrayAction::FocusMainWindow => {
                    ctx.send_viewport_cmd(ViewportCommand::Visible(true));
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
        if let Some(cmd) = self.tray_icon.take_menu_command() {
            match cmd {
                TrayMenuCommand::Activate => {
                    ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(ViewportCommand::Focus);
                }
                TrayMenuCommand::OpenPet => match spawn_sibling_mode(true, &self.cfg) {
                    Ok(()) => self.show_toast("已唤起独立常驻透明桌宠 (--pet)", true),
                    Err(e) => self.show_toast(e, false),
                },
                TrayMenuCommand::Quit => {
                    self.close_prompt_open = false;
                    self.allow_close = true;
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                    return;
                }
                _ => {}
            }
            ctx.request_repaint();
        }
        self.handle_global_shortcuts(ctx);
        if let Some(new_theme) = self.settings.take_pending_theme_change() {
            self.apply_and_persist_theme(ctx, new_theme);
        }

        // 2. 驱动 Live2D / SoulRig 流式口型能量、对话情绪自动 3D 动作联动、轻语气泡与主动记忆线索
        self.chat.tick_speech_energy(dt);
        let speaking = self.chat.is_streaming_output();
        let speech_energy = self.chat.streaming_speech_energy();
        self.live2d_state
            .drive_streaming_lip_sync(speaking, speech_energy, dt);
        if let Some((motion_id, act)) = self.chat.take_pending_emotion_motion() {
            self.live2d_state.set_action(act);
            let _ = self.soulrig.play_motion(motion_id);
        }
        if let Some(whisper) = self.chat.take_pending_companion_whisper() {
            if !self.soulrig.is_voice_playing() {
                self.live2d_state.show_bubble_silent(whisper, 5.2);
            }
        }
        if self.chat.take_pending_open_floating_companion() {
            self.toggle_floating_companion(ctx);
        }
        if let Some((msg, ok)) = self.chat.take_pending_companion_toast() {
            self.show_toast(msg, ok);
        }
        if speaking {
            ctx.request_repaint();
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

        if !self.lingxi_open && !self.companion_mode {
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

        if (self.stage_transition - target_t).abs() > 0.004
            || (self.camera_zoom - target_zoom).abs() > 0.004
            || (self.drawer_open_anim - target_drawer).abs() > 0.004
            || self.tab_fade_anim < 0.999
        {
            ctx.request_repaint();
        } else if self.floating_companion_open
            || (self.tab == WorkspaceTab::Chat
                && self.chat.telemetry_drawer_open
                && self.chat.companion_pip_expanded
                && self.soulrig.is_render_active())
            || (self.tab == WorkspaceTab::Chat
                && self.chat.stage_mode != stage_director::StageMode::Classic
                && !(self.chat.stage_mode == stage_director::StageMode::WorkScreenShare
                    && self.chat.pip_collapsed))
        {
            // 透明悬浮桌宠、三机位直播舞台/展开画中画、或 Chat 实时 60fps SoulRig PiP 展开时保持平滑呼吸与动画
            let interval_ms = if self.floating_companion_open || self.soulrig.is_render_active() {
                16
            } else {
                20
            };
            ctx.request_repaint_after(Duration::from_millis(interval_ms));
        } else if self.soulrig.is_voice_playing() {
            // 切离 Live2D 舞台期间仍保持轻量唤醒，确保播完第一时间由 poll() 回收会话并释放口型
            ctx.request_repaint_after(Duration::from_millis(80));
        } else if !self.online {
            // Core 冷启动/离线等待期间维持轻量唤醒，确保无需移动鼠标也能按 1s 间隔探活并第一时间自动重刷
            ctx.request_repaint_after(Duration::from_millis(500));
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
            if self.lingxi_open {
                self.render_lingxi_launcher_overlay(ctx);
            }
            notify::panel::render_notify_toasts(ctx);
            self.render_floating_companion_viewport(ctx, dt, true);
            return;
        }

        // ── 顶部琉璃导航栏（含弹簧滑动激活胶囊）& 底部极简状态栏 ───────────
        self.render_top_chrome(ctx, dt);
        self.render_bottom_chrome(ctx);

        // ── Powertools：Harness 对话台右侧「概览」侧栏（须先于 CentralPanel 挂载） ──
        if self.tab == WorkspaceTab::Chat
            && self.powertools.show_sidebar(ctx, &self.chat, self.elapsed)
                == Some(powertools::PowertoolsNav::Settings)
        {
            self.switch_to_tab(WorkspaceTab::Settings);
        }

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

        egui::CentralPanel::default()
            .frame(Frame::NONE.fill(tp.bg_void).inner_margin(inner_margin))
            .show(ctx, |ui| {
                // 在主视口共享 GL 上下文中及时销毁已关闭悬浮桌宠释放出的 GPU 资源
                self.floating_gl
                    .paint_drain_pending_destroy(ui.painter(), ui.max_rect());
                // 非星系工作台全站铺设对应主题色的缓慢呼吸深空氛围底光与天球星盘弧线
                let panel_full_rect = ui.max_rect().expand2(vec2(
                    inner_margin.left as f32,
                    inner_margin.top as f32,
                ));
                if self.tab != WorkspaceTab::Stage {
                    paint_ambient_panel_backdrop(
                        ui.painter(),
                        panel_full_rect,
                        self.tab.backdrop_accent(),
                        self.elapsed,
                    );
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
                                nebula_bg: self.live2d_bank.nebula_bg.as_ref(),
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
                            if let Some(act) = render_live2d_stage_with_soulrig(
                                ui,
                                &mut self.live2d_state,
                                &mut self.live2d_bank,
                                self.elapsed,
                                dt,
                                self.focused_dim,
                                Some(&mut self.soulrig),
                            ) {
                                if self.live2d_state.action != act {
                                    self.live2d_state.set_action(act);
                                }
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
                        let chat_renders_soulrig = match self.chat.stage_mode {
                            stage_director::StageMode::TalkLive => true,
                            stage_director::StageMode::WorkScreenShare => {
                                !self.chat.pip_collapsed
                                    || (self.chat.telemetry_drawer_open
                                        && self.chat.companion_pip_expanded)
                            }
                            stage_director::StageMode::Classic => {
                                self.chat.telemetry_drawer_open && self.chat.companion_pip_expanded
                            }
                        };
                        if chat_renders_soulrig {
                            stage_evaluated_this_frame = true;
                        }
                        let comp = ChatCompanionContext {
                            live2d: &mut self.live2d_state,
                            live2d_bank: &mut self.live2d_bank,
                            soulrig: &mut self.soulrig,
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
                        render_events_panel(ui, &self.api, &mut self.events, self.elapsed)
                    }
                    WorkspaceTab::Committee => {
                        render_committee_panel(ui, &self.api, &mut self.panels, self.elapsed)
                    }
                    WorkspaceTab::PluginsHub => self.render_plugins_hub_workspace(ctx, ui),
                    WorkspaceTab::Settings => render_settings_panel(
                        ui,
                        &self.api,
                        &mut self.settings,
                        self.harnesses.as_ref(),
                        self.elapsed,
                    ),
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

        // 消费对话页未配置模型触发的设置页直达请求
        if let Some((provider_opt, msg)) = self.chat.take_pending_open_settings() {
            self.show_toast(msg, false);
            self.settings.sub_tab = SettingsSubTab::ModelAndCore;
            self.switch_to_tab(WorkspaceTab::Settings);
            if let Some(pid) = provider_opt {
                self.settings.preselect_provider_by_id(&pid, &self.api);
            }
        }

        // ── 舞台悬浮 Chrome（仅在双舞台首页叠加） ─────────────────────────
        if let Some(rect) = stage_bounds {
            self.render_floating_stage_switcher(ctx, rect);
            let dock_bottom_pad = self.render_floating_layer_dock(ctx, rect);
            self.render_floating_layer_drawer(ctx, rect, dock_bottom_pad);
        }

        // ── Powertools 仪表盘浮窗（任意工作台可开，关闭时零开销） ──────────
        self.powertools.show_dashboard(ctx);

        // 提示音角落提示：放在所有面板之后，只占面板之外区域的右下角（不压右侧概览侧栏与底部状态栏）
        notify::panel::render_notify_toasts(ctx);

        // ── Alt+Space 灵犀极速唤起命令浮层 ─────────────────────────────────
        if self.lingxi_open {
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
    }

    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        // 提示音：断开事件流、停掉后台线程与正在放的声音（最多等 1.5 秒）
        notify::shutdown();
        self.soulrig.stop_audio();
        if let Some(gl_ctx) = gl {
            self.floating_gl.destroy_gl(gl_ctx);
            self.soulrig.destroy_gl(gl_ctx);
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
        FontId::proportional(10.5),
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

/// 绘制右侧毛玻璃抽屉左边缘 3 层柔和极光外晕投影（远层极光淡晕 + 中层深空柔和投影 + 近层紧贴边影）。
fn paint_drawer_left_aura(painter: &egui::Painter, rect: Rect, accent: Color32, eased: f32) {
    if rect.height() < 24.0 || eased <= 0.02 {
        return;
    }
    let tp = active_palette();
    let layers: [(f32, Color32); 3] = [
        (30.0, palette::with_alpha(accent, (24.0 * eased) as u8)),
        (18.0, palette::with_alpha(tp.bg_deep, (78.0 * eased) as u8)),
        (8.0, palette::mix_color(tp.bg_deep, accent, 0.16, (108.0 * eased) as u8)),
    ];
    let y0 = rect.top() + 8.0;
    let y1 = rect.bottom() - 8.0;
    let x_right = rect.left() + 1.0;

    for (spread, right_col) in layers {
        let x_left = x_right - spread;
        let mut mesh = Mesh::default();
        mesh.vertices.push(Vertex { pos: pos2(x_left, y0), uv: WHITE_UV, color: Color32::TRANSPARENT });
        mesh.vertices.push(Vertex { pos: pos2(x_right, y0), uv: WHITE_UV, color: right_col });
        mesh.vertices.push(Vertex { pos: pos2(x_right, y1), uv: WHITE_UV, color: right_col });
        mesh.vertices.push(Vertex { pos: pos2(x_left, y1), uv: WHITE_UV, color: Color32::TRANSPARENT });
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        painter.add(Shape::mesh(mesh));
    }
}

fn render_version_chip(ui: &mut Ui, version: &str) {
    let tp = active_palette();
    let txt = format!("v{version}");
    let galley = ui
        .painter()
        .layout_no_wrap(txt, FontId::proportional(10.5), tp.accent_secondary);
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
    let galley = ui
        .painter()
        .layout_no_wrap(key_label.to_string(), FontId::monospace(10.0), tp.text_muted);
    let (rect, _) = ui.allocate_exact_size(galley.size() + vec2(10.0, 5.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::same(6), palette::with_alpha(tp.bg_input, 210));
        p.rect_stroke(
            rect,
            CornerRadius::same(6),
            Stroke::new(1.0_f32, palette::with_alpha(tp.border_glass, 96)),
            StrokeKind::Inside,
        );
        p.galley(
            pos2(
                rect.center().x - galley.size().x * 0.5,
                rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            tp.text_muted,
        );
    }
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
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), FontId::proportional(10.8), tp.text_secondary);
    let w = (8.0 + 11.5 + 4.5 + galley.size().x + 9.0).ceil();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 20.0), Sense::click());
    let hovered = resp.hovered();
    if hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let fill = if hovered {
            palette::mix_color(tp.bg_card, accent, 0.18, 224)
        } else {
            palette::with_alpha(tp.bg_input, 175)
        };
        let border = if hovered {
            palette::with_alpha(accent, 150)
        } else {
            palette::with_alpha(tp.border_glass, 96)
        };
        let txt_col = if hovered {
            tp.text_primary
        } else {
            tp.text_secondary
        };
        p.rect_filled(rect, CornerRadius::same(9), fill);
        p.rect_stroke(
            rect,
            CornerRadius::same(9),
            Stroke::new(1.0_f32, border),
            StrokeKind::Inside,
        );
        paint_icon(
            p,
            pos2(rect.left() + 13.0, rect.center().y),
            11.0,
            icon,
            if hovered { accent } else { palette::with_alpha(accent, 190) },
            elapsed,
        );
        let draw_galley = ui
            .painter()
            .layout_no_wrap(label.to_string(), FontId::proportional(10.8), txt_col);
        p.galley(
            pos2(rect.left() + 23.5, rect.center().y - draw_galley.size().y * 0.5),
            draw_galley,
            txt_col,
        );
    }
    resp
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
                ui.label(RichText::new(label).size(11.5).color(tp.text_secondary));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(value)
                            .size(12.2)
                            .strong()
                            .color(value_color),
                    );
                });
            });
            if let Some(note) = sub.filter(|s| !s.trim().is_empty()) {
                ui.add_space(3.0);
                ui.horizontal(|ui| {
                    ui.add_space(9.0);
                    ui.label(RichText::new(note).size(10.5).color(tp.text_muted));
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
        return (0.0, "离线".to_string(), "Core 未连接", palette::SOFT_RED);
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
            palette::SOFT_RED,
        ),
        "warn" => (
            (0.68 * (0.5 + 0.5 * non_na_ratio)).clamp(0.45, 0.78),
            format!("{}%", (68.0 * (0.5 + 0.5 * non_na_ratio)).round() as u32),
            "轻度告警",
            palette::AMBER,
        ),
        _ => {
            let score = (0.70 + 0.30 * non_na_ratio).clamp(0.70, 1.0);
            (
                score,
                format!("{}%", (score * 100.0).round() as u32),
                "运行健康",
                palette::NEON_CYAN,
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
        println!("{json}");
        std::process::exit(if report.ok { 0 } else { 1 });
    }

    // 纯 Rust 情绪调试与自助校准模式（用用户真实 ECHO 历史消息自动画像调参 + 倾向灵敏度联动动作随机区间）
    if cfg.emotion_calibrate {
        #[cfg(windows)]
        attach_parent_console_if_needed();
        let report = emotion_calibrator::run_emotion_calibration(&cfg);
        if cfg.dry_run_json {
            let json = serde_json::to_string_pretty(&report)
                .unwrap_or_else(|_| "{\"ok\":false,\"error\":\"serialize\"}".to_string());
            println!("{json}");
        } else {
            print!("{}", emotion_calibrator::format_calibration_report(&report));
        }
        std::process::exit(if report.ok { 0 } else { 1 });
    }

    // 纯 Rust 情绪导演引擎离线干跑模式（只读消费 ECHO 历史消息或 JSONL，不弹窗口、不占单实例锁）
    if cfg.emotion_dry_run {
        #[cfg(windows)]
        attach_parent_console_if_needed();
        let report = emotion_dry_run::run_emotion_dry_run(&cfg);
        if cfg.dry_run_json {
            let json = serde_json::to_string_pretty(&report)
                .unwrap_or_else(|_| "{\"ok\":false,\"error\":\"serialize\"}".to_string());
            println!("{json}");
        } else {
            print!("{}", emotion_dry_run::format_human_report(&report));
        }
        std::process::exit(if report.ok { 0 } else { 1 });
    }

    // Win32 单实例锁：主工作台与 `--pet` 独立桌宠各自持有独立互斥锁，互不阻塞；
    // `--pet-wing` 独立实心侧翼作为轻量子进程回退入口，不占主窗或桌宠单实例锁。
    let _instance_guard = match SingleInstanceGuard::acquire_for_mode(
        cfg.self_check || cfg.pet_wing_mode,
        cfg.pet_mode,
    ) {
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

    let disable_bg_hooks = cfg.self_check || cfg.pet_wing_mode;
    let hotkey_service = GlobalHotkeyService::start_for_mode(disable_bg_hooks, cfg.pet_mode);
    let tray_icon = SystemTrayIcon::start_for_mode(disable_bg_hooks, cfg.pet_mode);
    let restart_after_exit = Arc::new(AtomicBool::new(false));
    let relaunch_cfg = cfg.clone();

    let run_res = if cfg.pet_wing_mode {
        drop(hotkey_service);
        drop(tray_icon);
        let mut viewport = egui::ViewportBuilder::default()
            .with_title(format!("AgentSoul Pet Wing v{APP_VERSION}"))
            .with_inner_size(Vec2::new(pet_window::INPUT_WING_WIDTH_DP, 168.0))
            .with_min_inner_size(Vec2::new(340.0, 128.0))
            .with_decorations(false)
            .with_close_button(false)
            .with_minimize_button(false)
            .with_maximize_button(false)
            .with_resizable(false)
            .with_transparent(true)
            .with_taskbar(false)
            .with_always_on_top();
        if let Some(icon) = load_embedded_app_icon() {
            viewport = viewport.with_icon(icon);
        }
        let options = eframe::NativeOptions {
            viewport,
            ..Default::default()
        };
        eframe::run_native(
            "AgentSoulPetWing",
            options,
            Box::new(move |cc| {
                Ok(Box::new(pet_app::PetWingApp::new(cc, cfg, api, lifecycle)))
            }),
        )
    } else if cfg.pet_mode {
        let mut viewport = egui::ViewportBuilder::default()
            .with_title(format!("AgentSoul Pet v{APP_VERSION}"))
            .with_inner_size(Vec2::new(420.0, 620.0))
            .with_min_inner_size(Vec2::new(220.0, 320.0))
            .with_decorations(false)
            .with_transparent(true)
            .with_taskbar(false)
            .with_always_on_top();
        if let Some(icon) = load_embedded_app_icon() {
            viewport = viewport.with_icon(icon);
        }
        let options = eframe::NativeOptions {
            viewport,
            ..Default::default()
        };
        eframe::run_native(
            "AgentSoulPet",
            options,
            Box::new(move |cc| {
                Ok(Box::new(pet_app::PetApp::new(
                    cc,
                    cfg,
                    api,
                    lifecycle,
                    hotkey_service,
                    tray_icon,
                )))
            }),
        )
    } else {
        let mut viewport = egui::ViewportBuilder::default()
            .with_title(format!("AgentSoul v{APP_VERSION}"))
            .with_inner_size(Vec2::new(1360.0, 860.0))
            .with_min_inner_size(Vec2::new(1024.0, 680.0))
            .with_transparent(true);
        if let Some(icon) = load_embedded_app_icon() {
            viewport = viewport.with_icon(icon);
        }

        let options = eframe::NativeOptions {
            viewport,
            ..Default::default()
        };

        let restart_flag = Arc::clone(&restart_after_exit);
        eframe::run_native(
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
        )
    };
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
