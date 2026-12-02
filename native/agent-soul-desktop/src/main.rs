#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod api;
mod config;
mod galaxy;
mod lifecycle;
mod live2d;
mod models;
mod panels;
mod self_check;
mod theme;

use api::{ApiEvent, ApiHub};
use config::{LaunchConfig, APP_VERSION};
use egui::{CornerRadius, RichText, Stroke, Vec2};
use galaxy::{render_galaxy_stage, GalaxyDimension, GalaxyTelemetry};
use lifecycle::CoreLifecycle;
use live2d::{render_live2d_stage, Live2DAction, Live2DState, Live2DTextureBank};
use models::{HarnessesResponse, HealthResponse, StatusResponse};
use panels::{
    render_dualcore_panel, render_echo_panel, render_federation_panel, render_plugins_panel,
    render_vital_panel, PanelsState,
};
use std::time::{Duration, Instant};
use theme::{apply_theme, install_cjk_fonts, palette, status_pill, FontLoadReport};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WorkspaceTab {
    Stage,      // ① 星系 & 灵境 Live2D 双舞台首页
    Vital,      // ② 体征与多宿主
    Echo,       // ③ ECHO 记忆检索
    Plugins,    // ④ 微内核插件工坊
    DualCore,   // ⑤ 原生 Harness & 双核自愈
    Federation, // ⑥ 跨平台联邦星图
}

impl WorkspaceTab {
    const ALL: [Self; 6] = [
        Self::Stage,
        Self::Vital,
        Self::Echo,
        Self::Plugins,
        Self::DualCore,
        Self::Federation,
    ];

    fn label_zh(self) -> &'static str {
        match self {
            Self::Stage => "✦ 星系 / 灵境舞台",
            Self::Vital => "♥ 体征与宿主",
            Self::Echo => "⌕ ECHO 检索",
            Self::Plugins => "⚡ 插件工坊",
            Self::DualCore => "🛡 Harness / 双核",
            Self::Federation => "🦋 联邦星图",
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

struct AgentSoulApp {
    cfg: LaunchConfig,
    api: ApiHub,
    lifecycle: CoreLifecycle,
    font_report: FontLoadReport,
    tab: WorkspaceTab,
    stage_mode: StageMode,
    stage_transition: f32, // 0.0 = Galaxy, 1.0 = Live2D 一镜到底平滑过渡系数

    // 实时遥测状态（全部来自真实 HTTP API）
    online: bool,
    last_latency_ms: Option<u64>,
    health: Option<HealthResponse>,
    status: Option<StatusResponse>,
    harnesses: Option<HarnessesResponse>,
    smooth_sessions: f32,
    elapsed: f32,
    last_poll: Instant,

    live2d_state: Live2DState,
    live2d_bank: Live2DTextureBank,
    panels: PanelsState,
    toast: Option<Toast>,
}

impl AgentSoulApp {
    fn new(cc: &eframe::CreationContext<'_>, cfg: LaunchConfig, api: ApiHub, lifecycle: CoreLifecycle) -> Self {
        apply_theme(&cc.egui_ctx);
        let font_report = install_cjk_fonts(&cc.egui_ctx);
        let live2d_bank = Live2DTextureBank::new(cfg.app_root.as_deref());

        // 启动后立即发起首轮真数据拉取
        api.fetch_health();
        api.fetch_status();
        api.fetch_harnesses();
        api.fetch_plugins();
        api.fetch_plugin_snapshots();
        api.fetch_harness_status();
        api.fetch_dsh_turbo_status();
        api.fetch_dualcore_status();
        api.fetch_federation_peers();
        api.fetch_federation_messages();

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

        Self {
            cfg,
            api,
            lifecycle,
            font_report,
            tab: WorkspaceTab::Stage,
            stage_mode: StageMode::Galaxy,
            stage_transition: 0.0,
            online: false,
            last_latency_ms: None,
            health: None,
            status: None,
            harnesses: None,
            smooth_sessions: 0.0,
            elapsed: 0.0,
            last_poll: Instant::now(),
            live2d_state: Live2DState::default(),
            live2d_bank,
            panels: PanelsState::default(),
            toast: None,
        }
    }

    fn show_toast(&mut self, text: impl Into<String>, ok: bool) {
        self.toast = Some(Toast {
            text: text.into(),
            ok,
            until: Instant::now() + Duration::from_secs(4),
        });
    }

    fn drain_api_events(&mut self, ctx: &egui::Context) {
        while let Some(ev) = self.api.try_recv() {
            match ev {
                ApiEvent::AvatarAsset { key, bytes } => {
                    self.live2d_bank.ingest_http_texture(ctx, key, &bytes);
                }
                ApiEvent::Health { result, latency_ms } => match result {
                    Ok(h) => {
                        self.online = h.ok;
                        self.last_latency_ms = Some(latency_ms);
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
            }
            WorkspaceTab::Vital => {
                self.api.fetch_status();
                self.api.fetch_harnesses();
            }
            WorkspaceTab::Plugins => {
                self.api.fetch_plugins();
                self.api.fetch_plugin_snapshots();
            }
            WorkspaceTab::DualCore => {
                self.api.fetch_harness_status();
                self.api.fetch_dsh_turbo_status();
                self.api.fetch_dualcore_status();
            }
            WorkspaceTab::Federation => {
                self.api.fetch_federation_peers();
                self.api.fetch_federation_messages();
            }
            WorkspaceTab::Echo => {}
        }
    }
}

impl eframe::App for AgentSoulApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let dt = ctx.input(|i| i.stable_dt).clamp(0.001, 0.05);
        self.elapsed += dt;
        self.drain_api_events(ctx);
        self.poll_periodic();

        // 平滑插值会话计数 & 一镜到底双舞台过渡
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

        if let Some(t) = &self.toast {
            if Instant::now() > t.until {
                self.toast = None;
            }
        }

        // ── 顶部墨曜玻璃导航栏 ──────────────────────────────────────────────
        egui::TopBottomPanel::top("top_nav")
            .exact_height(50.0)
            .frame(
                egui::Frame::NONE
                    .fill(palette::BG_CARD)
                    .stroke(Stroke::new(1.0_f32, palette::BORDER_GLASS))
                    .inner_margin(egui::Margin::symmetric(14, 8)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.label(
                        RichText::new("✦ AgentSoul Native")
                            .size(15.5)
                            .strong()
                            .color(palette::ICE_BLUE),
                    );
                    ui.label(
                        RichText::new(format!("v{APP_VERSION}"))
                            .size(11.0)
                            .color(palette::TEXT_MUTED),
                    );
                    ui.separator();

                    for tab in WorkspaceTab::ALL {
                        let active = self.tab == tab;
                        let fill = if active {
                            egui::Color32::from_rgba_unmultiplied(118, 169, 250, 40)
                        } else {
                            egui::Color32::TRANSPARENT
                        };
                        let stroke = if active {
                            Stroke::new(1.0_f32, palette::ICE_BLUE)
                        } else {
                            Stroke::NONE
                        };
                        let btn = egui::Button::new(
                            RichText::new(tab.label_zh()).size(12.5).color(if active {
                                palette::TEXT_PRIMARY
                            } else {
                                palette::TEXT_SECONDARY
                            }),
                        )
                        .fill(fill)
                        .stroke(stroke)
                        .corner_radius(CornerRadius::same(10));

                        if ui.add(btn).clicked() {
                            self.tab = tab;
                            match tab {
                                WorkspaceTab::Vital => {
                                    self.api.fetch_health();
                                    self.api.fetch_status();
                                    self.api.fetch_harnesses();
                                }
                                WorkspaceTab::Plugins => {
                                    self.api.fetch_plugins();
                                    self.api.fetch_plugin_snapshots();
                                }
                                WorkspaceTab::DualCore => {
                                    self.api.fetch_harness_status();
                                    self.api.fetch_dsh_turbo_status();
                                    self.api.fetch_dualcore_status();
                                }
                                WorkspaceTab::Federation => {
                                    self.api.fetch_federation_peers();
                                    self.api.fetch_federation_messages();
                                    self.api
                                        .fetch_federation_inbox(self.panels.fed_inbox_peer.clone());
                                }
                                _ => {}
                            }
                        }
                    }

                    // 右侧状态徽章：连接态、托管模式、字体与 Token 状态
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let core_badge = if self.online {
                            format!(
                                "● Core :{} ({})",
                                self.cfg.port,
                                self.last_latency_ms
                                    .map(|m| format!("{m}ms"))
                                    .unwrap_or_else(|| "ok".into())
                            )
                        } else {
                            "○ Core 未连接".to_string()
                        };
                        status_pill(
                            ui,
                            &core_badge,
                            if self.online {
                                palette::NEON_CYAN
                            } else {
                                palette::SOFT_RED
                            },
                        );

                        if self.lifecycle.is_spawned_by_self() {
                            ui.checkbox(&mut self.lifecycle.stop_on_exit, "关窗停 Core");
                        }
                    });
                });
            });

        // ── 底部状态栏（托管态 / Token / 中文字体 / GPU 引擎） ─────────────
        egui::TopBottomPanel::bottom("bottom_status")
            .exact_height(26.0)
            .frame(
                egui::Frame::NONE
                    .fill(palette::BG_CARD)
                    .stroke(Stroke::new(1.0_f32, palette::BORDER_GLASS))
                    .inner_margin(egui::Margin::symmetric(14, 4)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.label(
                        RichText::new(format!("渲染引擎: Rust egui/glow GPU (零 WebView2) · {}", self.lifecycle.status_label()))
                            .size(11.0)
                            .color(palette::TEXT_MUTED),
                    );
                    ui.separator();
                    ui.label(
                        RichText::new(format!(
                            "中文字体: {}",
                            self.font_report
                                .font_name
                                .as_deref()
                                .unwrap_or("默认回退")
                        ))
                        .size(11.0)
                        .color(palette::TEXT_MUTED),
                    );
                    ui.separator();
                    ui.label(
                        RichText::new(if self.cfg.token.is_some() {
                            "写鉴权: X-Soul-Token 已就绪"
                        } else {
                            "写鉴权: 未检出 token.txt（仅只读）"
                        })
                        .size(11.0)
                        .color(if self.cfg.token.is_some() {
                            palette::NEON_CYAN
                        } else {
                            palette::AMBER
                        }),
                    );
                    if let Some(toast) = &self.toast {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            status_pill(
                                ui,
                                &toast.text,
                                if toast.ok {
                                    palette::NEON_CYAN
                                } else {
                                    palette::SOFT_RED
                                },
                            );
                        });
                    }
                });
            });

        // ── 主工作区 ────────────────────────────────────────────────────────
        let inner_margin = if self.tab == WorkspaceTab::Stage {
            egui::Margin::same(0)
        } else {
            egui::Margin::same(16)
        };
        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(palette::BG_VOID)
                    .inner_margin(inner_margin),
            )
            .show(ctx, |ui| match self.tab {
                WorkspaceTab::Stage => {
                    // 顶部一镜到底切换条：「星系视图」↔「灵境 Live2D 舞台」
                    egui::Frame::NONE
                        .fill(egui::Color32::from_rgba_unmultiplied(15, 20, 32, 218))
                        .stroke(Stroke::new(1.0_f32, palette::BORDER_GLASS))
                        .inner_margin(egui::Margin::symmetric(16, 6))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("双舞台切换:")
                                        .size(12.0)
                                        .color(palette::TEXT_MUTED),
                                );
                                let g_sel = self.stage_mode == StageMode::Galaxy;
                                if ui
                                    .selectable_label(
                                        g_sel,
                                        RichText::new("🌌 星系视图").size(12.5).color(if g_sel {
                                            palette::NEON_CYAN
                                        } else {
                                            palette::TEXT_SECONDARY
                                        }),
                                    )
                                    .clicked()
                                {
                                    self.stage_mode = StageMode::Galaxy;
                                }
                                ui.label(RichText::new("↔").color(palette::TEXT_MUTED));
                                let l_sel = self.stage_mode == StageMode::Live2D;
                                if ui
                                    .selectable_label(
                                        l_sel,
                                        RichText::new("🦋 灵境 Live2D 舞台")
                                            .size(12.5)
                                            .color(if l_sel {
                                                palette::VIOLET
                                            } else {
                                                palette::TEXT_SECONDARY
                                            }),
                                    )
                                    .clicked()
                                {
                                    self.stage_mode = StageMode::Live2D;
                                }
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui.small_button("↻ 同步实时遥测").clicked() {
                                            self.api.fetch_health();
                                            self.api.fetch_status();
                                            self.api.fetch_harnesses();
                                        }
                                    },
                                );
                            });
                        });

                    self.live2d_bank.ensure_loaded(ctx);

                    if self.stage_transition < 0.5 {
                        let telemetry = GalaxyTelemetry {
                            online: self.online,
                            latency_ms: self.last_latency_ms,
                            health: self.health.as_ref(),
                            status: self.status.as_ref(),
                            harnesses: self.harnesses.as_ref(),
                            nebula_bg: self.live2d_bank.nebula_bg.as_ref(),
                        };
                        if let Some(dim) = render_galaxy_stage(
                            ui,
                            self.elapsed,
                            self.smooth_sessions,
                            &telemetry,
                        ) {
                            match dim {
                                GalaxyDimension::Echo => self.tab = WorkspaceTab::Echo,
                                GalaxyDimension::Vital => self.tab = WorkspaceTab::Vital,
                                GalaxyDimension::Capability => self.tab = WorkspaceTab::Plugins,
                                GalaxyDimension::Ops => self.tab = WorkspaceTab::DualCore,
                                GalaxyDimension::Events => self.tab = WorkspaceTab::Federation,
                                GalaxyDimension::Archive => self.stage_mode = StageMode::Live2D,
                            }
                        }
                    } else {
                        let sessions = self.health.as_ref().and_then(|h| h.sessions).unwrap_or(0);
                        let hosts_connected = self
                            .harnesses
                            .as_ref()
                            .map(|h| h.connected_count)
                            .or_else(|| {
                                self.health
                                    .as_ref()
                                    .and_then(|h| h.control.as_ref())
                                    .map(|c| c.host_count)
                            })
                            .unwrap_or(0);
                        render_live2d_stage(
                            ui,
                            &mut self.live2d_state,
                            &mut self.live2d_bank,
                            self.online,
                            sessions,
                            hosts_connected,
                        );
                    }
                }
                WorkspaceTab::Vital => render_vital_panel(
                    ui,
                    &self.api,
                    self.online,
                    self.last_latency_ms,
                    self.health.as_ref(),
                    self.status.as_ref(),
                    self.harnesses.as_ref(),
                ),
                WorkspaceTab::Echo => render_echo_panel(ui, &self.api, &mut self.panels),
                WorkspaceTab::Plugins => {
                    self.live2d_bank.ensure_loaded(ctx);
                    if let Some(bg) = &self.live2d_bank.workshop_bg {
                        let rect = ui.max_rect();
                        ui.painter().image(
                            bg.id(),
                            rect,
                            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                            egui::Color32::from_rgba_unmultiplied(255, 255, 255, 58),
                        );
                    }
                    render_plugins_panel(ui, &self.api, &mut self.panels);
                }
                WorkspaceTab::DualCore => {
                    self.live2d_bank.ensure_loaded(ctx);
                    if let Some(bg) = &self.live2d_bank.workshop_bg {
                        let rect = ui.max_rect();
                        ui.painter().image(
                            bg.id(),
                            rect,
                            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                            egui::Color32::from_rgba_unmultiplied(255, 255, 255, 58),
                        );
                    }
                    render_dualcore_panel(ui, &self.api, &mut self.panels);
                }
                WorkspaceTab::Federation => {
                    render_federation_panel(ui, &self.api, &mut self.panels, self.elapsed)
                }
            });
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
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

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(format!("AgentSoul Native v{APP_VERSION} · 原生 GPU 桌面端"))
            .with_inner_size(Vec2::new(1360.0, 860.0))
            .with_min_inner_size(Vec2::new(960.0, 620.0)),
        ..Default::default()
    };

    let run_res = eframe::run_native(
        "AgentSoulNative",
        options,
        Box::new(move |cc| Ok(Box::new(AgentSoulApp::new(cc, cfg, api, lifecycle)))),
    );
    if let Err(e) = run_res {
        #[cfg(windows)]
        attach_parent_console_if_needed();
        eprintln!("启动原生 GPU 窗口失败: {e}");
        std::process::exit(4);
    }
}
