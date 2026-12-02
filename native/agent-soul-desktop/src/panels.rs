use crate::api::{ApiHub, SearchMode};
use crate::models::{
    DshTurboStatusResponse, DualCoreStatusResponse, FederationMessage, FederationPeer,
    FederationSendRequest, HarnessStatusResponse, HarnessesResponse, HealthResponse, HostLinkState,
    PluginSnapshot, PluginsViewResponse, SearchResponse, StatusResponse,
};
use crate::theme::{glass_card_frame, metric_tile, palette, status_pill};
use egui::text::LayoutJob;
use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, FontId, Rect, RichText, ScrollArea, Sense, Stroke,
    TextFormat, Ui,
};
use std::f32::consts::TAU;

pub struct PanelsState {
    // ECHO 搜索面板状态
    pub search_query: String,
    pub search_mode: SearchMode,
    pub search_limit: usize,
    pub search_busy: bool,
    pub search_endpoint: String,
    pub search_client_ms: Option<u64>,
    pub search_result: Option<SearchResponse>,
    pub search_error: Option<String>,

    // 插件工坊状态
    pub plugins: Option<PluginsViewResponse>,
    pub snapshots: Vec<PluginSnapshot>,
    pub plugins_error: Option<String>,
    pub plugin_busy: bool,

    // Harness & 双核自愈状态
    pub harness_status: Option<HarnessStatusResponse>,
    pub dsh_turbo: Option<DshTurboStatusResponse>,
    pub dualcore: Option<DualCoreStatusResponse>,
    pub dualcore_error: Option<String>,
    pub dualcore_probing: bool,
    pub turbo_listen_port: u16,
    pub turbo_upstream_port: u16,

    // 跨平台联邦星图状态
    pub fed_peers: Vec<FederationPeer>,
    pub fed_inbox_peer: String,
    pub fed_inbox: Vec<FederationMessage>,
    pub fed_messages: Vec<FederationMessage>,
    pub fed_error: Option<String>,
    pub fed_target: String,
    pub fed_kind: String,
    pub fed_priority: String,
    pub fed_title: String,
    pub fed_body: String,
    pub fed_sending: bool,
    pub fed_show_inbox_only: bool,
}

impl Default for PanelsState {
    fn default() -> Self {
        Self {
            search_query: String::new(),
            search_mode: SearchMode::Auto,
            search_limit: 25,
            search_busy: false,
            search_endpoint: String::new(),
            search_client_ms: None,
            search_result: None,
            search_error: None,

            plugins: None,
            snapshots: Vec::new(),
            plugins_error: None,
            plugin_busy: false,

            harness_status: None,
            dsh_turbo: None,
            dualcore: None,
            dualcore_error: None,
            dualcore_probing: false,
            turbo_listen_port: 3081,
            turbo_upstream_port: 3080,

            fed_peers: Vec::new(),
            fed_inbox_peer: "dsh".to_string(),
            fed_inbox: Vec::new(),
            fed_messages: Vec::new(),
            fed_error: None,
            fed_target: "dsh".to_string(),
            fed_kind: "message".to_string(),
            fed_priority: "normal".to_string(),
            fed_title: String::new(),
            fed_body: String::new(),
            fed_sending: false,
            fed_show_inbox_only: false,
        }
    }
}

// ════════════════════════════════════════════════════════════════════════════
// ② 体征与多宿主 (`Vital`)
// ════════════════════════════════════════════════════════════════════════════

pub fn render_vital_panel(
    ui: &mut Ui,
    api: &ApiHub,
    online: bool,
    latency_ms: Option<u64>,
    health: Option<&HealthResponse>,
    status: Option<&StatusResponse>,
    harnesses: Option<&HarnessesResponse>,
) {
    ScrollArea::vertical().auto_shrink([false; 2]).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("体征监测与多宿主通道 (Vital)")
                    .size(18.0)
                    .strong()
                    .color(palette::TEXT_PRIMARY),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("↻ 立即刷新体征").clicked() {
                    api.fetch_health();
                    api.fetch_status();
                    api.fetch_harnesses();
                }
                if let Some(st) = status {
                    if let Some(ms) = st.took_ms {
                        status_pill(ui, &format!("status {ms}ms"), palette::ICE_BLUE);
                    }
                }
            });
        });
        ui.add_space(10.0);

        // 顶部 4 张核心 KPI 磁贴
        let core_ver = health
            .and_then(|h| h.version.as_deref())
            .unwrap_or("—");
        let core_pid = health
            .and_then(|h| h.pid)
            .map(|p| p.to_string())
            .unwrap_or_else(|| "—".into());
        let core_sub = format!(
            "PID {} · 延迟 {} · {}",
            core_pid,
            latency_ms.map(|m| format!("{m}ms")).unwrap_or_else(|| "—".into()),
            status
                .and_then(|s| s.core.as_ref())
                .and_then(|c| c.rss_mb)
                .map(|r| format!("RSS {r:.0} MB"))
                .unwrap_or_else(|| "RSS —".into())
        );

        let (k_val, k_sub, k_col) = match health.and_then(|h| h.kernel.as_ref()) {
            Some(k) if k.ready => (
                format!("PID {}", k.pid.map(|p| p.to_string()).unwrap_or_else(|| "—".into())),
                format!(
                    "端口 {} · RSS {} · {} 行",
                    k.port.map(|p| p.to_string()).unwrap_or_else(|| "—".into()),
                    k.rss_mb.map(|r| format!("{r:.1}MB")).unwrap_or_else(|| "—".into()),
                    k.rows.map(|r| r.to_string()).unwrap_or_else(|| "—".into())
                ),
                palette::NEON_CYAN,
            ),
            Some(k) => (
                "未就绪".to_string(),
                k.last_error
                    .clone()
                    .unwrap_or_else(|| "Rust Kernel 未运行或已禁用".into()),
                palette::AMBER,
            ),
            None => ("无读数".to_string(), "等待 /api/health".into(), palette::TEXT_MUTED),
        };

        let (aura_val, aura_sub, aura_col) = match health.and_then(|h| h.aurabot.as_ref()) {
            Some(a) => {
                let st = a.state.as_deref().unwrap_or("unknown");
                let ready = a.ready.unwrap_or(false) || st == "mounted";
                (
                    st.to_string(),
                    format!(
                        "模式 {} · DSH Turbo {}",
                        a.mode.as_deref().unwrap_or("—"),
                        if health.and_then(|h| h.dsh_turbo.as_ref()).map(|d| d.kernel_ready).unwrap_or(false) {
                            "内核就绪"
                        } else {
                            "未就绪"
                        }
                    ),
                    if ready { palette::VIOLET } else { palette::AMBER },
                )
            }
            None => ("未挂载".to_string(), "等待 /api/health".into(), palette::TEXT_MUTED),
        };

        let llm_model = health
            .and_then(|h| h.model.as_deref())
            .filter(|s| !s.is_empty())
            .unwrap_or("未配置");
        let llm_ok = health.and_then(|h| h.llm_usable).unwrap_or(false);
        let llm_sub = format!(
            "协议 {} · 密钥源 {}",
            health.and_then(|h| h.protocol.as_deref()).unwrap_or("—"),
            health
                .and_then(|h| h.key_source.as_deref().or(h.api_key_ref.as_deref()))
                .unwrap_or("未配")
        );

        let core_val = if online {
            format!("v{core_ver} 在线")
        } else {
            "离线".to_string()
        };
        ui.horizontal_wrapped(|ui| {
            metric_tile(
                ui,
                "AgentSoul Core",
                &core_val,
                &core_sub,
                if online { palette::NEON_CYAN } else { palette::SOFT_RED },
            );
            metric_tile(ui, "Rust Native Kernel", &k_val, &k_sub, k_col);
            metric_tile(ui, "Aurabot & Turbo", &aura_val, &aura_sub, aura_col);
            metric_tile(
                ui,
                "LLM 推理引擎",
                llm_model,
                &llm_sub,
                if llm_ok { palette::ICE_BLUE } else { palette::AMBER },
            );
        });

        if let Some(err) = health.and_then(|h| h.llm_last_error.as_deref()) {
            ui.add_space(6.0);
            glass_card_frame(Some(palette::AMBER)).show(ui, |ui| {
                ui.label(
                    RichText::new(format!("⚠ LLM 最近一次异常: {err}"))
                        .size(12.0)
                        .color(palette::AMBER),
                );
            });
        }

        ui.add_space(12.0);

        // 三水位卡片（严格遵守「无读数就是无读数，绝不拿 0 顶」）
        glass_card_frame(Some(palette::ICE_BLUE)).show(ui, |ui| {
            ui.label(
                RichText::new("三格上下文水位 (Lead / Active / Mirror)")
                    .size(14.0)
                    .strong()
                    .color(palette::TEXT_PRIMARY),
            );
            ui.add_space(6.0);
            let wm = status.and_then(|s| s.watermarks.as_ref());
            ui.columns(3, |cols| {
                // Lead
                let lead = wm.and_then(|w| w.lead.as_ref());
                cols[0].label(RichText::new("① 当前 Lead 水位").size(12.0).color(palette::TEXT_MUTED));
                if let Some(pct) = lead.and_then(|l| l.pct) {
                    let col = watermark_color(pct);
                    cols[0].label(RichText::new(format!("{pct:.1}%")).size(20.0).strong().color(col));
                    draw_progress_bar(&mut cols[0], (pct as f32 / 100.0).clamp(0.0, 1.0), col);
                    if let Some(src) = lead.and_then(|l| l.source.as_deref()) {
                        cols[0].label(RichText::new(src).size(10.5).color(palette::TEXT_SECONDARY));
                    }
                } else {
                    cols[0].label(RichText::new("无读数").size(16.0).color(palette::TEXT_MUTED));
                    if let Some(why) = lead.and_then(|l| l.why.as_deref()) {
                        cols[0].label(RichText::new(why).size(10.5).color(palette::TEXT_MUTED));
                    }
                }

                // Active
                let active = wm.and_then(|w| w.active.as_ref());
                cols[1].label(RichText::new("② 30m 活跃会话最高水位").size(12.0).color(palette::TEXT_MUTED));
                if let Some(top) = active.and_then(|a| a.top.as_ref()) {
                    let pct = top.pct.unwrap_or(0.0);
                    let col = watermark_color(pct);
                    cols[1].label(RichText::new(format!("{pct:.1}%")).size(20.0).strong().color(col));
                    draw_progress_bar(&mut cols[1], (pct as f32 / 100.0).clamp(0.0, 1.0), col);
                    cols[1].label(
                        RichText::new(format!(
                            "活跃 {} 个 · {}",
                            active.and_then(|a| a.count).unwrap_or(0),
                            top.title.as_deref().unwrap_or("—")
                        ))
                        .size(10.5)
                        .color(palette::TEXT_SECONDARY),
                    );
                } else {
                    cols[1].label(
                        RichText::new(format!(
                            "活跃 {} 个",
                            active.and_then(|a| a.count).map(|n| n.to_string()).unwrap_or_else(|| "无读数".into())
                        ))
                        .size(16.0)
                        .color(palette::TEXT_SECONDARY),
                    );
                    if let Some(why) = active.and_then(|a| a.why.as_deref()) {
                        cols[1].label(RichText::new(why).size(10.5).color(palette::TEXT_MUTED));
                    }
                }

                // Mirror
                let mirror = wm.and_then(|w| w.mirror.as_ref());
                cols[2].label(RichText::new("③ 镜像帧字符估算（另一把尺子）").size(12.0).color(palette::TEXT_MUTED));
                if let Some(pct) = mirror.and_then(|m| m.pct) {
                    cols[2].label(
                        RichText::new(format!("{pct:.1}%"))
                            .size(20.0)
                            .strong()
                            .color(palette::VIOLET),
                    );
                    draw_progress_bar(&mut cols[2], (pct as f32 / 100.0).clamp(0.0, 1.0), palette::VIOLET);
                } else {
                    cols[2].label(RichText::new("无读数").size(16.0).color(palette::TEXT_MUTED));
                }
                if let Some(note) = mirror.and_then(|m| m.note.as_deref()) {
                    cols[2].label(RichText::new(note).size(10.5).color(palette::TEXT_MUTED));
                }
            });
        });

        ui.add_space(12.0);

        // 多宿主通道状态表（严格区分 connected vs installed，绝不误报！）
        glass_card_frame(Some(palette::NEON_CYAN)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("多宿主控制通道矩阵 (严格区分已接入 vs 本地已安装)")
                        .size(14.5)
                        .strong()
                        .color(palette::TEXT_PRIMARY),
                );
                if let Some(hr) = harnesses {
                    status_pill(
                        ui,
                        &format!("已接入控制通道: {}", hr.connected_count),
                        if hr.connected_count > 0 {
                            palette::NEON_CYAN
                        } else {
                            palette::TEXT_MUTED
                        },
                    );
                    status_pill(
                        ui,
                        &format!("本地已安装: {}/{}", hr.installed_count, hr.total),
                        palette::ICE_BLUE,
                    );
                }
            });
            ui.add_space(8.0);

            if let Some(hr) = harnesses {
                egui::Grid::new("vital_hosts_grid")
                    .num_columns(5)
                    .spacing([16.0, 8.0])
                    .striped(true)
                    .show(ui, |ui| {
                        ui.label(RichText::new("宿主平台").strong().color(palette::TEXT_MUTED));
                        ui.label(RichText::new("通道状态（唯一判据）").strong().color(palette::TEXT_MUTED));
                        ui.label(RichText::new("控制通道 WS").strong().color(palette::TEXT_MUTED));
                        ui.label(RichText::new("本地安装").strong().color(palette::TEXT_MUTED));
                        ui.label(RichText::new("探测路径（脱敏）").strong().color(palette::TEXT_MUTED));
                        ui.end_row();

                        for h in &hr.harnesses {
                            let st = h.link_state();
                            let col = match st {
                                HostLinkState::Connected => palette::NEON_CYAN,
                                HostLinkState::InstalledOnly => palette::ICE_BLUE,
                                HostLinkState::NotInstalled => palette::TEXT_MUTED,
                            };
                            ui.label(
                                RichText::new(format!("{} ({})", h.name, h.id))
                                    .strong()
                                    .color(palette::TEXT_PRIMARY),
                            );
                            status_pill(ui, st.label_zh(), col);
                            ui.label(
                                RichText::new(if h.connected {
                                    format!("connected ({} 连接)", h.connections.len().max(1))
                                } else {
                                    "未连接".into()
                                })
                                .color(if h.connected {
                                    palette::NEON_CYAN
                                } else {
                                    palette::TEXT_MUTED
                                }),
                            );
                            ui.label(
                                RichText::new(if h.installed { "installed" } else { "未检出" })
                                    .color(if h.installed {
                                        palette::ICE_BLUE
                                    } else {
                                        palette::TEXT_MUTED
                                    }),
                            );
                            let path_str = if h.detected_paths.is_empty() {
                                "—".to_string()
                            } else {
                                h.detected_paths.join(" ; ")
                            };
                            ui.label(RichText::new(path_str).size(11.0).color(palette::TEXT_SECONDARY));
                            ui.end_row();
                        }
                    });
            } else {
                ui.label(
                    RichText::new("正在从 GET /api/harnesses 拉取 5 平台宿主实况…")
                        .color(palette::TEXT_MUTED),
                );
            }
        });

        ui.add_space(12.0);

        // 6 维状态层读数总览 (/api/status.layers)
        if let Some(st) = status {
            if !st.layers.is_empty() {
                ui.label(
                    RichText::new("六维运行层实时读数 (/api/status)")
                        .size(14.5)
                        .strong()
                        .color(palette::TEXT_PRIMARY),
                );
                ui.add_space(6.0);
                for key in ["echo", "vital", "capability", "archive", "ops", "events"] {
                    if let Some(layer) = st.layers.get(key) {
                        let lvl = layer.level.as_deref().unwrap_or("ok");
                        let col = match lvl {
                            "error" => palette::SOFT_RED,
                            "warn" => palette::AMBER,
                            _ => palette::NEON_CYAN,
                        };
                        glass_card_frame(Some(col)).show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "{} — {}",
                                        layer.name.as_deref().unwrap_or(key),
                                        layer.title.as_deref().unwrap_or("")
                                    ))
                                    .strong()
                                    .color(palette::TEXT_PRIMARY),
                                );
                                status_pill(ui, lvl, col);
                                if let Some(ms) = layer.ms {
                                    ui.label(
                                        RichText::new(format!("{ms}ms"))
                                            .size(11.0)
                                            .color(palette::TEXT_MUTED),
                                    );
                                }
                            });
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                for it in layer.items.iter().take(6) {
                                    ui.label(
                                        RichText::new(format!("{}: ", it.label))
                                            .size(11.5)
                                            .color(palette::TEXT_MUTED),
                                    );
                                    ui.label(
                                        RichText::new(it.display_value())
                                            .size(11.5)
                                            .color(if it.na {
                                                palette::AMBER
                                            } else {
                                                palette::TEXT_PRIMARY
                                            }),
                                    );
                                    ui.add_space(10.0);
                                }
                            });
                        });
                        ui.add_space(6.0);
                    }
                }
            }
        }
    });
}

fn watermark_color(pct: f64) -> Color32 {
    if pct >= 85.0 {
        palette::SOFT_RED
    } else if pct >= 70.0 {
        palette::AMBER
    } else {
        palette::NEON_CYAN
    }
}

fn draw_progress_bar(ui: &mut Ui, frac: f32, color: Color32) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width().min(220.0), 7.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(r, CornerRadius::same(4), palette::BG_INPUT);
    let fill_w = (r.width() * frac).max(if frac > 0.0 { 4.0 } else { 0.0 });
    let fill_r = Rect::from_min_size(r.min, vec2(fill_w, r.height()));
    p.rect_filled(fill_r, CornerRadius::same(4), color);
}

// ════════════════════════════════════════════════════════════════════════════
// ③ ECHO 记忆检索 (`ECHO`)
// ════════════════════════════════════════════════════════════════════════════

pub fn render_echo_panel(ui: &mut Ui, api: &ApiHub, state: &mut PanelsState) {
    ui.label(
        RichText::new("ECHO 记忆与 Rust 极速会话检索")
            .size(18.0)
            .strong()
            .color(palette::TEXT_PRIMARY),
    );
    ui.add_space(8.0);

    glass_card_frame(Some(palette::ICE_BLUE)).show(ui, |ui| {
        ui.horizontal(|ui| {
            let input_resp = ui.add(
                egui::TextEdit::singleline(&mut state.search_query)
                    .hint_text("输入关键词（支持中文/代码/会话片段，按 Enter 立即检索）…")
                    .desired_width((ui.available_width() - 340.0).max(220.0)),
            );
            let enter = input_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));

            egui::ComboBox::from_id_salt("echo_engine_mode")
                .selected_text(state.search_mode.label_zh())
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut state.search_mode, SearchMode::Auto, SearchMode::Auto.label_zh());
                    ui.selectable_value(
                        &mut state.search_mode,
                        SearchMode::KernelSessions,
                        SearchMode::KernelSessions.label_zh(),
                    );
                    ui.selectable_value(
                        &mut state.search_mode,
                        SearchMode::EchoMemory,
                        SearchMode::EchoMemory.label_zh(),
                    );
                });

            let click = ui
                .add_enabled(!state.search_busy, egui::Button::new("🔍 检索"))
                .clicked();
            if (enter || click) && !state.search_query.trim().is_empty() {
                state.search_busy = true;
                state.search_error = None;
                api.search_echo(
                    state.search_query.trim().to_string(),
                    state.search_mode,
                    state.search_limit,
                );
            }
        });

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if state.search_busy {
                status_pill(ui, "正在检索…", palette::ICE_BLUE);
            }
            if let Some(res) = &state.search_result {
                let engine = res.engine.as_deref().unwrap_or("unknown");
                let server_ms = res
                    .took_ms
                    .map(|m| format!("{m}ms"))
                    .unwrap_or_else(|| "—".into());
                let client_ms = state
                    .search_client_ms
                    .map(|m| format!("端到端 {m}ms"))
                    .unwrap_or_default();
                status_pill(ui, &format!("引擎: {engine}"), palette::NEON_CYAN);
                status_pill(ui, &format!("内核耗时: {server_ms}"), palette::ICE_BLUE);
                if !client_ms.is_empty() {
                    status_pill(ui, &client_ms, palette::VIOLET);
                }
                status_pill(ui, &format!("命中 {} 条", res.hits.len()), palette::TEXT_PRIMARY);
                if let Some(c) = &res.counts {
                    if let Some(cand) = c.candidates {
                        ui.label(
                            RichText::new(format!("候选 {cand} · 扫描 {}", c.scanned.unwrap_or(0)))
                                .size(11.0)
                                .color(palette::TEXT_MUTED),
                        );
                    }
                }
            }
            if !state.search_endpoint.is_empty() {
                ui.label(
                    RichText::new(&state.search_endpoint)
                        .size(10.5)
                        .color(palette::TEXT_MUTED),
                );
            }
        });
    });

    if let Some(err) = &state.search_error {
        ui.add_space(8.0);
        glass_card_frame(Some(palette::SOFT_RED)).show(ui, |ui| {
            ui.label(RichText::new(format!("检索失败: {err}")).color(palette::SOFT_RED));
        });
    }

    ui.add_space(10.0);

    ScrollArea::vertical().auto_shrink([false; 2]).show(ui, |ui| {
        if let Some(res) = &state.search_result {
            if res.hits.is_empty() {
                ui.label(
                    RichText::new("没有找到匹配记忆片段，可尝试换个词或切换引擎模式。")
                        .color(palette::TEXT_MUTED),
                );
            } else {
                let q = res
                    .query
                    .as_deref()
                    .unwrap_or(state.search_query.trim());
                for (idx, hit) in res.hits.iter().enumerate() {
                    glass_card_frame(None).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            status_pill(ui, &format!("#{}", idx + 1), palette::ICE_BLUE);
                            if let Some(sid) = &hit.session_id {
                                ui.label(
                                    RichText::new(format!("会话: {sid}"))
                                        .monospace()
                                        .size(11.5)
                                        .color(palette::NEON_CYAN),
                                );
                            }
                            if let Some(ptr) = &hit.ptr {
                                ui.label(
                                    RichText::new(format!("门牌: {ptr}"))
                                        .monospace()
                                        .size(11.0)
                                        .color(palette::VIOLET),
                                );
                            } else if let Some(seq) = hit.seq {
                                ui.label(
                                    RichText::new(format!("seq #{seq}"))
                                        .size(11.0)
                                        .color(palette::TEXT_MUTED),
                                );
                            }
                            if let Some(t) = &hit.t {
                                ui.label(RichText::new(t).size(10.5).color(palette::TEXT_MUTED));
                            }
                        });
                        ui.add_space(4.0);
                        let raw = hit.snippet.as_deref().unwrap_or("(无片段文本)");
                        ui.label(build_highlighted_job(raw, q));
                    });
                    ui.add_space(6.0);
                }
            }
        } else {
            ui.label(
                RichText::new("直连 AgentSoul 真实检索接口（/api/kernel/search → /api/sessions/search & /api/search），零本地假数据。")
                    .color(palette::TEXT_MUTED),
            );
        }
    });
}

fn build_highlighted_job(text: &str, needle: &str) -> LayoutJob {
    let mut job = LayoutJob::default();
    let normal = TextFormat {
        font_id: FontId::proportional(13.0),
        color: palette::TEXT_PRIMARY,
        ..Default::default()
    };
    let hi = TextFormat {
        font_id: FontId::proportional(13.0),
        color: palette::BG_VOID,
        background: palette::NEON_CYAN,
        ..Default::default()
    };

    let n = needle.trim();
    if n.is_empty() {
        job.append(text, 0.0, normal);
        return job;
    }

    let lower_text = text.to_lowercase();
    let lower_n = n.to_lowercase();
    let mut cursor = 0usize;
    while cursor < text.len() {
        if let Some(pos) = lower_text[cursor..].find(&lower_n) {
            let abs = cursor + pos;
            if abs > cursor && text.is_char_boundary(cursor) && text.is_char_boundary(abs) {
                job.append(&text[cursor..abs], 0.0, normal.clone());
            }
            let end = abs + lower_n.len();
            if text.is_char_boundary(abs) && text.is_char_boundary(end) {
                job.append(&text[abs..end], 0.0, hi.clone());
                cursor = end;
            } else {
                job.append(&text[cursor..], 0.0, normal);
                return job;
            }
        } else {
            if text.is_char_boundary(cursor) {
                job.append(&text[cursor..], 0.0, normal);
            }
            break;
        }
    }
    job
}

// ════════════════════════════════════════════════════════════════════════════
// ④ 微内核插件工坊 (`Plugins`)
// ════════════════════════════════════════════════════════════════════════════

pub fn render_plugins_panel(ui: &mut Ui, api: &ApiHub, state: &mut PanelsState) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("微内核热插拔插件工坊 & 灵魂时光机")
                .size(18.0)
                .strong()
                .color(palette::TEXT_PRIMARY),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("↻ 刷新插件与快照").clicked() {
                api.fetch_plugins();
                api.fetch_plugin_snapshots();
            }
            if ui
                .add_enabled(!state.plugin_busy, egui::Button::new("📸 拍摄时光机快照"))
                .clicked()
            {
                state.plugin_busy = true;
                api.create_plugin_snapshot("native-desktop-manual".to_string());
            }
        });
    });
    ui.add_space(8.0);

    if let Some(err) = &state.plugins_error {
        glass_card_frame(Some(palette::SOFT_RED)).show(ui, |ui| {
            ui.label(RichText::new(format!("加载插件失败: {err}")).color(palette::SOFT_RED));
        });
        ui.add_space(8.0);
    }

    if let Some(pv) = &state.plugins {
        ui.horizontal_wrapped(|ui| {
            status_pill(ui, &format!("插件总数: {}", pv.total), palette::ICE_BLUE);
            status_pill(ui, &format!("活跃: {}", pv.active), palette::NEON_CYAN);
            status_pill(ui, &format!("停用: {}", pv.disabled), palette::TEXT_MUTED);
            if pv.faulted > 0 {
                status_pill(ui, &format!("故障: {}", pv.faulted), palette::SOFT_RED);
            }
            status_pill(ui, &format!("动态工具: {}", pv.dynamic_tools), palette::VIOLET);
            status_pill(ui, &format!("动态路由: {}", pv.dynamic_routes), palette::ICE_BLUE);
            status_pill(
                ui,
                &format!("时光机快照: {}", state.snapshots.len()),
                palette::AMBER,
            );
        });
    }
    ui.add_space(10.0);

    ui.columns(2, |cols| {
        // 左列：已装载插件列表与一键热重载/启停
        cols[0].label(
            RichText::new("微内核插件清单")
                .size(14.5)
                .strong()
                .color(palette::TEXT_PRIMARY),
        );
        cols[0].add_space(6.0);
        ScrollArea::vertical()
            .id_salt("plugins_list_scroll")
            .auto_shrink([false; 2])
            .show(&mut cols[0], |ui| {
                if let Some(pv) = &state.plugins {
                    for p in &pv.plugins {
                        let st_col = match p.status.as_str() {
                            "active" => palette::NEON_CYAN,
                            "faulted" => palette::SOFT_RED,
                            "disabled" => palette::TEXT_MUTED,
                            _ => palette::AMBER,
                        };
                        glass_card_frame(Some(st_col)).show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(&p.name)
                                        .size(14.0)
                                        .strong()
                                        .color(palette::TEXT_PRIMARY),
                                );
                                status_pill(ui, &p.status, st_col);
                                status_pill(ui, &format!("rev {}", p.rev), palette::VIOLET);
                                ui.label(
                                    RichText::new(format!("v{} · {}", p.version, p.source))
                                        .size(11.0)
                                        .color(palette::TEXT_MUTED),
                                );
                            });
                            if !p.description.is_empty() {
                                ui.label(
                                    RichText::new(&p.description)
                                        .size(11.5)
                                        .color(palette::TEXT_SECONDARY),
                                );
                            }
                            ui.label(
                                RichText::new(format!(
                                    "id: {} · 工具 {} · 路由 {} · 重载 {} 次",
                                    p.id, p.counts.tools, p.counts.routes, p.reload_count
                                ))
                                .size(11.0)
                                .color(palette::TEXT_MUTED),
                            );
                            if let Some(err) = &p.last_error {
                                ui.label(
                                    RichText::new(format!("最近错误: {err}"))
                                        .size(11.0)
                                        .color(palette::SOFT_RED),
                                );
                            }
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                if ui
                                    .add_enabled(!state.plugin_busy, egui::Button::new("⚡ 热重载"))
                                    .clicked()
                                {
                                    state.plugin_busy = true;
                                    api.plugin_action(p.id.clone(), "reload".to_string());
                                }
                                if p.enabled {
                                    if ui
                                        .add_enabled(!state.plugin_busy, egui::Button::new("⏸ 停用"))
                                        .clicked()
                                    {
                                        state.plugin_busy = true;
                                        api.plugin_action(p.id.clone(), "disable".to_string());
                                    }
                                } else if ui
                                    .add_enabled(!state.plugin_busy, egui::Button::new("▶ 启用"))
                                    .clicked()
                                {
                                    state.plugin_busy = true;
                                    api.plugin_action(p.id.clone(), "enable".to_string());
                                }
                            });
                        });
                        ui.add_space(6.0);
                    }
                } else {
                    ui.label(RichText::new("正在从 GET /api/plugins 加载…").color(palette::TEXT_MUTED));
                }
            });

        // 右列：灵魂时光机快照列表与一键回滚
        cols[1].label(
            RichText::new("灵魂时光机快照 (/api/plugins/snapshots)")
                .size(14.5)
                .strong()
                .color(palette::TEXT_PRIMARY),
        );
        cols[1].add_space(6.0);
        ScrollArea::vertical()
            .id_salt("snapshots_list_scroll")
            .auto_shrink([false; 2])
            .show(&mut cols[1], |ui| {
                if state.snapshots.is_empty() {
                    glass_card_frame(None).show(ui, |ui| {
                        ui.label(
                            RichText::new("当前尚无时光机快照，点击右上角「拍摄时光机快照」即可立即可回滚。")
                                .color(palette::TEXT_MUTED),
                        );
                    });
                } else {
                    for snap in &state.snapshots {
                        glass_card_frame(Some(palette::AMBER)).show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(&snap.id)
                                        .monospace()
                                        .strong()
                                        .color(palette::AMBER),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui
                                            .add_enabled(
                                                !state.plugin_busy,
                                                egui::Button::new("⏪ 一键回滚"),
                                            )
                                            .clicked()
                                        {
                                            state.plugin_busy = true;
                                            api.rollback_plugin_snapshot(snap.id.clone());
                                        }
                                    },
                                );
                            });
                            ui.label(
                                RichText::new(format!(
                                    "原因: {} · 时间: {}",
                                    snap.reason.as_deref().unwrap_or("—"),
                                    snap.at.as_deref().unwrap_or("—")
                                ))
                                .size(11.0)
                                .color(palette::TEXT_SECONDARY),
                            );
                        });
                        ui.add_space(6.0);
                    }
                }
            });
    });
}

// ════════════════════════════════════════════════════════════════════════════
// ⑤ 原生 Harness & 双核自愈 (`Dual-Core`)
// ════════════════════════════════════════════════════════════════════════════

pub fn render_dualcore_panel(ui: &mut Ui, api: &ApiHub, state: &mut PanelsState) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("原生 Harness · Rust DSH Turbo · 双核互备自愈")
                .size(18.0)
                .strong()
                .color(palette::TEXT_PRIMARY),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("↻ 刷新全部").clicked() {
                api.fetch_harness_status();
                api.fetch_dsh_turbo_status();
                api.fetch_dualcore_status();
            }
            if ui
                .add_enabled(!state.dualcore_probing, egui::Button::new("🩺 一键双核探活"))
                .clicked()
            {
                state.dualcore_probing = true;
                api.probe_dualcore();
            }
        });
    });
    ui.add_space(10.0);

    ScrollArea::vertical().auto_shrink([false; 2]).show(ui, |ui| {
        ui.columns(2, |cols| {
            // 左栏：原生 Harness + DSH Turbo 反代控制
            glass_card_frame(Some(palette::ICE_BLUE)).show(&mut cols[0], |ui| {
                ui.label(
                    RichText::new("原生 Harness 运行态 (/api/harness/status)")
                        .size(14.5)
                        .strong()
                        .color(palette::TEXT_PRIMARY),
                );
                ui.add_space(6.0);
                if let Some(hs) = &state.harness_status {
                    ui.horizontal_wrapped(|ui| {
                        status_pill(ui, &format!("活跃回合: {}", hs.active_count), palette::NEON_CYAN);
                        status_pill(ui, &format!("内建工具: {}", hs.tool_count), palette::ICE_BLUE);
                        if let Some(sub) = &hs.subtasks {
                            status_pill(
                                ui,
                                &format!("子任务: {} 运行 / {} 总计", sub.running, sub.total),
                                palette::VIOLET,
                            );
                        }
                        if let Some(hub) = &hs.mcp_hub {
                            status_pill(
                                ui,
                                &format!("外部 MCP: {}/{} ({} 工具)", hub.connected, hub.total, hub.total_tools),
                                palette::AMBER,
                            );
                        }
                    });
                    if let Some(st) = &hs.stats {
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(format!(
                                "累计回合: {} · 完成 {} · 纠偏 Steer {} · 失败 {}",
                                st.total_turns, st.completed_turns, st.total_steers, st.failed_turns
                            ))
                            .size(11.5)
                            .color(palette::TEXT_SECONDARY),
                        );
                    }
                } else {
                    ui.label(RichText::new("正在加载 /api/harness/status…").color(palette::TEXT_MUTED));
                }
            });

            cols[0].add_space(10.0);

            glass_card_frame(Some(palette::NEON_CYAN)).show(&mut cols[0], |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Rust DSH Turbo 极速反代 (/api/dsh-turbo)")
                            .size(14.5)
                            .strong()
                            .color(palette::TEXT_PRIMARY),
                    );
                    if let Some(dt) = &state.dsh_turbo {
                        status_pill(
                            ui,
                            if dt.running { "运行中" } else { "已停止" },
                            if dt.running { palette::NEON_CYAN } else { palette::TEXT_MUTED },
                        );
                    }
                });
                ui.add_space(6.0);
                if let Some(dt) = &state.dsh_turbo {
                    ui.label(
                        RichText::new(format!(
                            "Kernel 就绪: {} · 监听端口: {} · 上游: {}",
                            if dt.kernel_ready { "是" } else { "否" },
                            if dt.listen_port > 0 { dt.listen_port.to_string() } else { "未监听".into() },
                            dt.upstream_url.as_deref().filter(|s| !s.is_empty()).unwrap_or("—")
                        ))
                        .size(12.0)
                        .color(palette::TEXT_PRIMARY),
                    );
                    ui.label(
                        RichText::new(format!(
                            "代理请求: {} · 静态缓存命中: {} ({} 条 / {:.1} KB) · 冷启兜底: {}",
                            dt.proxied_requests,
                            dt.cache_hits,
                            dt.cache_entries,
                            dt.cache_bytes as f64 / 1024.0,
                            dt.cold_start_served
                        ))
                        .size(11.5)
                        .color(palette::TEXT_SECONDARY),
                    );
                    if let Some(note) = &dt.note {
                        ui.label(RichText::new(note).size(11.0).color(palette::AMBER));
                    }
                } else {
                    ui.label(RichText::new("正在加载 /api/dsh-turbo/status…").color(palette::TEXT_MUTED));
                }

                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("监听端口:").size(11.5).color(palette::TEXT_MUTED));
                    ui.add(egui::DragValue::new(&mut state.turbo_listen_port).range(1024..=65535));
                    ui.label(RichText::new("上游端口:").size(11.5).color(palette::TEXT_MUTED));
                    ui.add(egui::DragValue::new(&mut state.turbo_upstream_port).range(1024..=65535));
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button("🚀 启动 DSH Turbo").clicked() {
                        api.dsh_turbo_action("start", state.turbo_listen_port, state.turbo_upstream_port);
                    }
                    if ui.button("⏹ 停止 Turbo").clicked() {
                        api.dsh_turbo_action("stop", state.turbo_listen_port, state.turbo_upstream_port);
                    }
                    if ui.button("🧹 清空 LRU 缓存").clicked() {
                        api.dsh_turbo_action("purge", state.turbo_listen_port, state.turbo_upstream_port);
                    }
                });
            });

            // 右栏：双核互备自愈看护（熔断态 + 延迟 + 策略）
            glass_card_frame(Some(palette::VIOLET)).show(&mut cols[1], |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("双核互备自愈看护 (PeerWatchdog)")
                            .size(14.5)
                            .strong()
                            .color(palette::TEXT_PRIMARY),
                    );
                    if let Some(dc) = &state.dualcore {
                        if let Some(pol) = &dc.host_mutation_policy {
                            status_pill(ui, pol, palette::VIOLET);
                        }
                    }
                });
                ui.add_space(6.0);

                if let Some(err) = &state.dualcore_error {
                    ui.label(RichText::new(format!("读取失败: {err}")).color(palette::SOFT_RED));
                }

                if let Some(dc) = &state.dualcore {
                    let peers = dc.peer_list();
                    if peers.is_empty() {
                        ui.label(RichText::new("暂无受监控的对端节点").color(palette::TEXT_MUTED));
                    } else {
                        for p in peers {
                            let col = match p.state.as_str() {
                                "healthy" => palette::NEON_CYAN,
                                "degraded" => palette::AMBER,
                                "healing" => palette::ICE_BLUE,
                                "circuit-open" => palette::SOFT_RED,
                                _ => palette::TEXT_MUTED,
                            };
                            glass_card_frame(Some(col)).show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(format!("{} ({})", p.name, p.id))
                                            .strong()
                                            .color(palette::TEXT_PRIMARY),
                                    );
                                    status_pill(ui, &p.state, col);
                                    if p.rescue_needed {
                                        status_pill(ui, "熔断需人工救援", palette::SOFT_RED);
                                    }
                                });
                                ui.label(
                                    RichText::new(format!(
                                        "延迟: {} · 连续失败: {}/{} · 熔断窗口拉回: {}/{} · 自动拉回: {}",
                                        p.last_latency_ms
                                            .map(|m| format!("{m}ms"))
                                            .unwrap_or_else(|| "—".into()),
                                        p.consecutive_failures,
                                        p.fail_threshold,
                                        p.heals_in_window,
                                        p.max_heals_in_window,
                                        if p.auto_heal { "开" } else { "关 (只读提案)" }
                                    ))
                                    .size(11.5)
                                    .color(palette::TEXT_SECONDARY),
                                );
                                ui.label(
                                    RichText::new(format!(
                                        "总探活 {} · 总失败 {} · WS控制通道 {}",
                                        p.total_probes,
                                        p.total_failures,
                                        match p.last_ws_connected {
                                            Some(true) => "在线",
                                            Some(false) => "未连",
                                            None => "未知",
                                        }
                                    ))
                                    .size(11.0)
                                    .color(palette::TEXT_MUTED),
                                );
                                if let Some(err) = &p.last_error {
                                    ui.label(
                                        RichText::new(format!("最近探测信息: {err}"))
                                            .size(11.0)
                                            .color(palette::AMBER),
                                    );
                                }
                            });
                            ui.add_space(6.0);
                        }
                    }
                } else {
                    ui.label(RichText::new("正在加载双核看护状态…").color(palette::TEXT_MUTED));
                }
            });
        });
    });
}

// ════════════════════════════════════════════════════════════════════════════
// ⑥ 跨平台联邦星图 (`Federation`)
// ════════════════════════════════════════════════════════════════════════════

pub fn render_federation_panel(ui: &mut Ui, api: &ApiHub, state: &mut PanelsState, elapsed: f32) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("跨平台联邦协作星图 (Federation Mesh)")
                .size(18.0)
                .strong()
                .color(palette::TEXT_PRIMARY),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("↻ 刷新星图与消息").clicked() {
                api.fetch_federation_peers();
                api.fetch_federation_messages();
                api.fetch_federation_inbox(state.fed_inbox_peer.clone());
            }
            status_pill(
                ui,
                &format!("联邦节点: {}", state.fed_peers.len()),
                palette::VIOLET,
            );
        });
    });
    ui.add_space(8.0);

    if let Some(err) = &state.fed_error {
        glass_card_frame(Some(palette::SOFT_RED)).show(ui, |ui| {
            ui.label(RichText::new(format!("联邦接口异常: {err}")).color(palette::SOFT_RED));
        });
        ui.add_space(6.0);
    }

    // 上半区：左 = 6 平台 GPU 星图拓扑，右 = 跨平台真发信台
    ui.columns(2, |cols| {
        glass_card_frame(Some(palette::VIOLET)).show(&mut cols[0], |ui| {
            ui.label(
                RichText::new("6 平台联邦星图拓扑（点击节点切换目标）")
                    .size(13.5)
                    .strong()
                    .color(palette::TEXT_PRIMARY),
            );
            let clicked = draw_federation_star_map(
                ui,
                &state.fed_peers,
                &state.fed_target,
                elapsed,
            );
            if let Some(peer_id) = clicked {
                state.fed_target = peer_id.clone();
                state.fed_inbox_peer = peer_id.clone();
                api.fetch_federation_inbox(peer_id);
            }
        });

        glass_card_frame(Some(palette::NEON_CYAN)).show(&mut cols[1], |ui| {
            ui.label(
                RichText::new("发送跨平台协作消息 (POST /api/federation/send)")
                    .size(13.5)
                    .strong()
                    .color(palette::TEXT_PRIMARY),
            );
            ui.add_space(6.0);

            ui.horizontal(|ui| {
                ui.label(RichText::new("目标平台:").color(palette::TEXT_SECONDARY));
                egui::ComboBox::from_id_salt("fed_target_combo")
                    .selected_text(&state.fed_target)
                    .show_ui(ui, |ui| {
                        for p in ["dsh", "antigravity", "claude-code", "codex", "zcode", "broadcast"] {
                            ui.selectable_value(&mut state.fed_target, p.to_string(), p);
                        }
                    });

                ui.label(RichText::new("类型:").color(palette::TEXT_SECONDARY));
                egui::ComboBox::from_id_salt("fed_kind_combo")
                    .selected_text(&state.fed_kind)
                    .show_ui(ui, |ui| {
                        for k in ["message", "task", "handoff", "event"] {
                            ui.selectable_value(&mut state.fed_kind, k.to_string(), k);
                        }
                    });

                egui::ComboBox::from_id_salt("fed_prio_combo")
                    .selected_text(&state.fed_priority)
                    .show_ui(ui, |ui| {
                        for pr in ["normal", "high", "urgent", "low"] {
                            ui.selectable_value(&mut state.fed_priority, pr.to_string(), pr);
                        }
                    });
            });

            ui.add_space(6.0);
            ui.add(
                egui::TextEdit::singleline(&mut state.fed_title)
                    .hint_text("消息标题 (title)…")
                    .desired_width(f32::INFINITY),
            );
            ui.add_space(4.0);
            ui.add(
                egui::TextEdit::multiline(&mut state.fed_body)
                    .hint_text("消息正文 (body)，支持任务派发、交接或跨平台协作通知（自动过宪章脱敏闸）…")
                    .desired_rows(4)
                    .desired_width(f32::INFINITY),
            );
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let can_send = !state.fed_sending
                    && (!state.fed_title.trim().is_empty() || !state.fed_body.trim().is_empty());
                if ui
                    .add_enabled(can_send, egui::Button::new("🦋 发送跨平台消息"))
                    .clicked()
                {
                    state.fed_sending = true;
                    api.send_federation_message(FederationSendRequest {
                        from_peer: "agent-soul".to_string(),
                        to_peer: state.fed_target.clone(),
                        kind: state.fed_kind.clone(),
                        priority: state.fed_priority.clone(),
                        title: state.fed_title.trim().to_string(),
                        body: state.fed_body.trim().to_string(),
                    });
                }
                if state.fed_sending {
                    ui.label(RichText::new("正在投递…").color(palette::ICE_BLUE));
                }
            });
        });
    });

    ui.add_space(10.0);

    // 下半区：收件 / 发件实时流
    glass_card_frame(None).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("联邦消息流")
                    .size(14.0)
                    .strong()
                    .color(palette::TEXT_PRIMARY),
            );
            if ui
                .selectable_label(!state.fed_show_inbox_only, format!("全网消息 ({})", state.fed_messages.len()))
                .clicked()
            {
                state.fed_show_inbox_only = false;
                api.fetch_federation_messages();
            }
            if ui
                .selectable_label(
                    state.fed_show_inbox_only,
                    format!("{} 信箱 ({})", state.fed_inbox_peer, state.fed_inbox.len()),
                )
                .clicked()
            {
                state.fed_show_inbox_only = true;
                api.fetch_federation_inbox(state.fed_inbox_peer.clone());
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                egui::ComboBox::from_id_salt("fed_inbox_filter")
                    .selected_text(format!("查看信箱: {}", state.fed_inbox_peer))
                    .show_ui(ui, |ui| {
                        for p in ["dsh", "antigravity", "claude-code", "codex", "zcode", "agent-soul"] {
                            if ui
                                .selectable_value(&mut state.fed_inbox_peer, p.to_string(), p)
                                .clicked()
                            {
                                api.fetch_federation_inbox(p.to_string());
                            }
                        }
                    });
            });
        });
        ui.add_space(6.0);

        let list = if state.fed_show_inbox_only {
            &state.fed_inbox
        } else {
            &state.fed_messages
        };

        ScrollArea::vertical()
            .id_salt("fed_messages_scroll")
            .max_height(260.0)
            .auto_shrink([false; 2])
            .show(ui, |ui| {
                if list.is_empty() {
                    ui.label(
                        RichText::new("当前视图暂无跨平台消息；可在右上方填写标题和正文立即实发测试。")
                            .color(palette::TEXT_MUTED),
                    );
                } else {
                    for m in list.iter().rev() {
                        let st_col = if m.status.contains("ws") {
                            palette::NEON_CYAN
                        } else {
                            palette::ICE_BLUE
                        };
                        glass_card_frame(None).show(ui, |ui| {
                            ui.horizontal(|ui| {
                                status_pill(ui, &format!("{} → {}", m.from_peer, m.to_peer), palette::VIOLET);
                                status_pill(ui, &m.kind, palette::ICE_BLUE);
                                status_pill(ui, &m.status, st_col);
                                ui.label(
                                    RichText::new(&m.created_at)
                                        .size(10.5)
                                        .color(palette::TEXT_MUTED),
                                );
                            });
                            if !m.title.is_empty() {
                                ui.label(
                                    RichText::new(&m.title)
                                        .strong()
                                        .size(13.0)
                                        .color(palette::TEXT_PRIMARY),
                                );
                            }
                            if !m.body.is_empty() {
                                ui.label(
                                    RichText::new(&m.body)
                                        .size(12.0)
                                        .color(palette::TEXT_SECONDARY),
                                );
                            }
                        });
                        ui.add_space(4.0);
                    }
                }
            });
    });
}

fn draw_federation_star_map(
    ui: &mut Ui,
    peers: &[FederationPeer],
    selected_target: &str,
    elapsed: f32,
) -> Option<String> {
    let desired = vec2(ui.available_width(), 224.0);
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());
    let painter = ui.painter_at(rect);

    painter.rect_filled(rect, CornerRadius::same(10), palette::BG_VOID);
    let center = rect.center();
    let rx = (rect.width() * 0.37).max(90.0);
    let ry = (rect.height() * 0.36).max(62.0);

    // 固定 6 平台星图骨架（用真实 API 状态覆盖）
    let defaults = [
        ("dsh", "DSH"),
        ("antigravity", "Antigravity"),
        ("claude-code", "Claude Code"),
        ("codex", "Codex"),
        ("zcode", "ZCode"),
        ("aurabot", "Aurabot"),
    ];

    let mut clicked = None;
    let ptr = ui.ctx().pointer_latest_pos();

    // 轨道背景环
    painter.circle_stroke(
        center,
        ry * 0.96,
        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(167, 139, 250, 48)),
    );

    for (idx, (id, fallback_label)) in defaults.iter().enumerate() {
        let angle = -std::f32::consts::FRAC_PI_2 + (idx as f32 / defaults.len() as f32) * TAU;
        let p = pos2(center.x + angle.cos() * rx, center.y + angle.sin() * ry);
        let peer_info = peers.iter().find(|x| x.id == *id || x.platform == *id);
        let status = peer_info.map(|x| x.status.as_str()).unwrap_or("offline");
        let unread = peer_info.map(|x| x.unread_count).unwrap_or(0);
        let label = peer_info
            .map(|x| x.label.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(*fallback_label);

        let col = match status {
            "online" => palette::NEON_CYAN,
            "standby" => palette::ICE_BLUE,
            _ => palette::TEXT_MUTED,
        };
        let is_sel = selected_target == *id;

        // 连线 + 脉冲光点
        painter.line_segment(
            [center, p],
            Stroke::new(
                if is_sel { 2.0_f32 } else { 1.1_f32 },
                Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), if status == "online" { 150 } else { 64 }),
            ),
        );
        if status == "online" || is_sel {
            let flow = (elapsed * 0.75 + idx as f32 * 0.19) % 1.0;
            let dot = pos2(
                center.x + (p.x - center.x) * flow,
                center.y + (p.y - center.y) * flow,
            );
            painter.circle_filled(dot, 2.8, col);
        }

        let r = if is_sel { 13.0 } else { 10.0 };
        painter.circle_filled(
            p,
            r * 1.9,
            Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), if is_sel { 64 } else { 28 }),
        );
        painter.circle_filled(p, r, palette::BG_CARD);
        painter.circle_stroke(p, r, Stroke::new(if is_sel { 2.2_f32 } else { 1.5_f32 }, col));
        painter.circle_filled(p, 3.6, col);

        if unread > 0 {
            let b = p + vec2(r, -r);
            painter.circle_filled(b, 7.5, palette::AMBER);
            painter.text(
                b,
                Align2::CENTER_CENTER,
                format!("{unread}"),
                FontId::proportional(9.5),
                palette::BG_VOID,
            );
        }

        painter.text(
            p + vec2(0.0, r + 9.0),
            Align2::CENTER_TOP,
            label,
            FontId::proportional(10.5),
            if is_sel {
                palette::TEXT_PRIMARY
            } else {
                palette::TEXT_SECONDARY
            },
        );

        if resp.clicked() {
            if let Some(pos) = ptr {
                if pos.distance(p) <= 24.0 {
                    clicked = Some((*id).to_string());
                }
            }
        }
    }

    // 中心 AgentSoul 枢纽球
    painter.circle_filled(center, 22.0, Color32::from_rgb(0x11, 0x1A, 0x2F));
    painter.circle_stroke(center, 22.0, Stroke::new(2.0_f32, palette::VIOLET));
    painter.text(
        center,
        Align2::CENTER_CENTER,
        "Soul",
        FontId::proportional(11.5),
        palette::TEXT_PRIMARY,
    );

    ui.ctx().request_repaint();
    clicked
}
