use crate::api::{ApiHub, EchoSurface, SearchMode};
use crate::models::{
    DshTurboStatusResponse, DualCoreStatusResponse, EchoGraphResponse, EchoNeighborItem,
    EchoOpenResponse, EchoSearchResponse, FederationMessage, FederationPeer, FederationSendRequest,
    HarnessHostItem, HarnessStatusResponse, HarnessesResponse, HealthResponse, HmmActionResponse,
    HmmObserveResponse, HmmPushedItem, HmmStateResponse, HmmTraceStep, HostLinkState,
    LedgerAppendRequest, LedgerAppendResponse, LedgerItem, LedgerStatsResponse,
    LedgerTraceResponse, PluginSnapshot, PluginsViewResponse, SearchResponse, StatusLayer,
    StatusResponse,
};
use crate::theme::palette;
use crate::ui_kit::{
    action_pill_button, glass_card, nav_pill_button, paint_glass_panel, paint_icon,
    paint_metric_ring, paint_sparkline, status_beacon, IconKind,
};
use egui::text::LayoutJob;
use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Layout, Margin,
    Painter, Pos2, Rect, Response, RichText, ScrollArea, Sense, Shape, Stroke, StrokeKind,
    TextFormat, Ui,
};
use std::f32::consts::{FRAC_PI_2, TAU};

/// 供自检审计的五大业务工作台固定文案清单（严禁出现任何易乱码 Unicode / Emoji / 箭头符号）
#[allow(dead_code)]
pub(crate) const PANEL_UI_LABELS: &[&str] = &[
    // ① Vital
    "体征与多宿主监测台",
    "刷新体征",
    "体征健康度",
    "宿主接入率",
    "延迟水位",
    "控制通道在线",
    "本机已安装·未接入",
    "未检测到",
    "五大平台宿主控制矩阵",
    "三格上下文水位",
    "Soul 六层遥测总览",
    "无读数",
    // ② ECHO / 墨 / HMM
    "ECHO · 《墨》 · HMM 记忆中枢",
    "真 ECHO 检索引擎",
    "《墨》SQLite 主动记忆",
    "HMM 图脉冲 · Top-1 推送台",
    "ECHO 词/摘要真索引",
    "ECHO 图记忆联想",
    "会话帧库 /api/search",
    "Rust 2-gram",
    "立即检索",
    "展开一手原文",
    "一手原文与上下文",
    "SQLite · mo_ledger 权威真源",
    "记入《墨》",
    "提交写入",
    "门牌溯源",
    "双向门牌溯源详情",
    "喂入一轮观测",
    "重置权重",
    "同步会话态",
    "显式采纳 (+1)",
    "已采纳",
    "推理溯源链",
    // ③ Plugins
    "微内核插件工坊与时光机",
    "拍摄时光机快照",
    "刷新插件",
    "热重载",
    "启用",
    "停用",
    "一键回滚",
    "灵魂时光机快照时间轴",
    // ④ DualCore
    "原生 Harness 与双核自愈台",
    "一键双核探活",
    "刷新全部",
    "双核拓扑星轨",
    "原生 Harness 完全体运行态",
    "Rust DSH Turbo 极速反代",
    "启动 Turbo",
    "停止 Turbo",
    "清空缓存",
    "双核互备自愈看护",
    // ⑤ Federation
    "跨平台联邦星图",
    "刷新星图",
    "多平台联邦星际节点拓扑",
    "联邦节点矩阵",
    "跨平台消息派发台",
    "发送跨平台消息",
    "全网消息",
    "节点信箱",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EchoSubTab {
    Search,
    Ledger,
    Hmm,
}

impl EchoSubTab {
    pub const ALL: [Self; 3] = [Self::Search, Self::Ledger, Self::Hmm];

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Search => "真 ECHO 检索引擎",
            Self::Ledger => "《墨》SQLite 主动记忆",
            Self::Hmm => "HMM 图脉冲 · Top-1 推送台",
        }
    }

    pub fn icon(self) -> IconKind {
        match self {
            Self::Search => IconKind::SearchEcho,
            Self::Ledger => IconKind::InkLedger,
            Self::Hmm => IconKind::Sparkles,
        }
    }

    pub fn accent(self) -> Color32 {
        match self {
            Self::Search => palette::ICE_BLUE,
            Self::Ledger => palette::AURORA_TEAL,
            Self::Hmm => palette::VIOLET,
        }
    }
}

const LEDGER_TYPES: [(&str, &str, Color32); 8] = [
    ("fact", "事实", palette::ICE_BLUE),
    ("gain", "得", palette::NEON_CYAN),
    ("shelved", "搁置", palette::AMBER),
    ("loss", "失", palette::SOFT_RED),
    ("lead", "主导", palette::VIOLET),
    ("promise", "承诺", palette::ROSE_GOLD),
    ("container", "容器", palette::AURORA_TEAL),
    ("persona", "人格", palette::AURORA_INDIGO),
];

pub struct PanelsState {
    // ── ECHO / 《墨》 / HMM 记忆中枢状态 ───────────────────────────────────
    pub echo_sub_tab: EchoSubTab,

    // 子页 A：4 路检索引擎 + 一手原文抽屉
    pub search_query: String,
    pub search_mode: SearchMode,
    pub echo_surface: EchoSurface,
    pub search_limit: usize,
    pub search_busy: bool,
    pub search_endpoint: String,
    pub search_client_ms: Option<u64>,
    pub search_result: Option<SearchResponse>,
    pub echo_search_result: Option<EchoSearchResponse>,
    pub echo_graph_result: Option<EchoGraphResponse>,
    pub search_error: Option<String>,
    pub open_busy: bool,
    pub open_ptr: Option<String>,
    pub open_result: Option<EchoOpenResponse>,
    pub open_error: Option<String>,

    // 子页 B：《墨》SQLite 主动记忆
    pub ledger_stats: Option<LedgerStatsResponse>,
    pub ledger_items: Vec<LedgerItem>,
    pub ledger_total: u64,
    pub ledger_readonly: bool,
    pub ledger_filter_type: Option<String>,
    pub ledger_filter_query: String,
    pub ledger_loading: bool,
    pub ledger_error: Option<String>,
    pub ledger_form_open: bool,
    pub ledger_new_type: String,
    pub ledger_new_text: String,
    pub ledger_new_ref: String,
    pub ledger_new_feel: String,
    pub ledger_new_by_user: bool,
    pub ledger_new_allow_promise: bool,
    pub ledger_appending: bool,
    pub ledger_last_append: Option<LedgerAppendResponse>,
    pub ledger_append_error: Option<String>,
    pub ledger_trace_busy: bool,
    pub ledger_trace_row_id: Option<i64>,
    pub ledger_trace_result: Option<LedgerTraceResponse>,
    pub ledger_trace_error: Option<String>,

    // 子页 C：HMM 图脉冲 · Top-1 推送台
    pub hmm_session_id: String,
    pub hmm_input_text: String,
    pub hmm_state: Option<HmmStateResponse>,
    pub hmm_last_observe: Option<HmmObserveResponse>,
    pub hmm_busy: bool,
    pub hmm_error: Option<String>,
    pub hmm_ack_busy: bool,
    pub hmm_last_action: Option<HmmActionResponse>,

    // ── 插件工坊状态 ───────────────────────────────────────────────────────
    pub plugins: Option<PluginsViewResponse>,
    pub snapshots: Vec<PluginSnapshot>,
    pub plugins_error: Option<String>,
    pub plugin_busy: bool,

    // ── Harness & 双核自愈状态 ─────────────────────────────────────────────
    pub harness_status: Option<HarnessStatusResponse>,
    pub dsh_turbo: Option<DshTurboStatusResponse>,
    pub dualcore: Option<DualCoreStatusResponse>,
    pub dualcore_error: Option<String>,
    pub dualcore_probing: bool,
    pub turbo_listen_port: u16,
    pub turbo_upstream_port: u16,

    // ── 跨平台联邦星图状态 ─────────────────────────────────────────────────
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
            echo_sub_tab: EchoSubTab::Search,

            search_query: String::new(),
            search_mode: SearchMode::EchoFts,
            echo_surface: EchoSurface::Both,
            search_limit: 25,
            search_busy: false,
            search_endpoint: String::new(),
            search_client_ms: None,
            search_result: None,
            echo_search_result: None,
            echo_graph_result: None,
            search_error: None,
            open_busy: false,
            open_ptr: None,
            open_result: None,
            open_error: None,

            ledger_stats: None,
            ledger_items: Vec::new(),
            ledger_total: 0,
            ledger_readonly: false,
            ledger_filter_type: None,
            ledger_filter_query: String::new(),
            ledger_loading: false,
            ledger_error: None,
            ledger_form_open: false,
            ledger_new_type: "fact".to_string(),
            ledger_new_text: String::new(),
            ledger_new_ref: String::new(),
            ledger_new_feel: String::new(),
            ledger_new_by_user: false,
            ledger_new_allow_promise: false,
            ledger_appending: false,
            ledger_last_append: None,
            ledger_append_error: None,
            ledger_trace_busy: false,
            ledger_trace_row_id: None,
            ledger_trace_result: None,
            ledger_trace_error: None,

            hmm_session_id: "desktop-live".to_string(),
            hmm_input_text: String::new(),
            hmm_state: None,
            hmm_last_observe: None,
            hmm_busy: false,
            hmm_error: None,
            hmm_ack_busy: false,
            hmm_last_action: None,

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
// ① 体征与宿主台 (`Vital`)
// ════════════════════════════════════════════════════════════════════════════

#[allow(clippy::too_many_arguments)]
pub fn render_vital_panel(
    ui: &mut Ui,
    api: &ApiHub,
    online: bool,
    latency_ms: Option<u64>,
    latency_history: &[f32],
    health: Option<&HealthResponse>,
    status: Option<&StatusResponse>,
    harnesses: Option<&HarnessesResponse>,
    elapsed: f32,
) {
    ScrollArea::vertical()
        .id_salt("vital_panel_scroll")
        .auto_shrink([false; 2])
        .show(ui, |ui| {
            // ── 顶部高定标题栏 ─────────────────────────────────────────────
            render_panel_header(
                ui,
                IconKind::VitalPulse,
                "体征与多宿主监测台",
                "Core 健康脉冲、多宿主控制通道矩阵与 Soul 六层实时遥测",
                palette::ICE_BLUE,
                elapsed,
                |ui| {
                    if action_pill_button(
                        ui,
                        Some(IconKind::RefreshSync),
                        "刷新体征",
                        palette::ICE_BLUE,
                        true,
                        elapsed,
                    )
                    .clicked()
                    {
                        api.fetch_health();
                        api.fetch_status();
                        api.fetch_harnesses();
                    }
                    if let Some(ms) = status.and_then(|s| s.took_ms) {
                        render_chip_badge(ui, &format!("status {ms}ms"), palette::NEON_CYAN);
                    }
                },
            );
            ui.add_space(12.0);

            // ── 顶部三联高定玻璃 KPI 卡片 ──────────────────────────────────
            let (health_ratio, health_label, health_col) =
                compute_vital_health(online, health, status);
            let (host_ratio, host_val_str, host_connected, host_installed, host_total) =
                match harnesses {
                    Some(hr) => {
                        let tot = hr.total.max(5);
                        let r = hr.connected_count as f32 / tot as f32;
                        (
                            r,
                            format!("{}/{}", hr.connected_count, tot),
                            hr.connected_count,
                            hr.installed_count,
                            tot,
                        )
                    }
                    None => (0.0, "待同步".to_string(), 0, 0, 5),
                };
            let (lat_ratio, lat_val_str, lat_col) = match latency_ms {
                Some(ms) => {
                    let score = (1.0 - (ms as f32 / 250.0)).clamp(0.12, 1.0);
                    let col = if ms <= 45 {
                        palette::NEON_CYAN
                    } else if ms <= 120 {
                        palette::ICE_BLUE
                    } else {
                        palette::AMBER
                    };
                    (score, format!("{ms}ms"), col)
                }
                None => (0.0, "无读数".to_string(), palette::TEXT_MUTED),
            };

            ui.columns(3, |cols| {
                // 卡 1：体征健康度 + Core / Kernel / Aurabot
                glass_card(&mut cols[0], Some(health_col), |ui| {
                    ui.set_min_height(136.0);
                    ui.horizontal(|ui| {
                        let (ring_r, _) = ui.allocate_exact_size(vec2(86.0, 86.0), Sense::hover());
                        paint_metric_ring(
                            ui.painter(),
                            ring_r.center(),
                            36.0,
                            health_ratio,
                            health_col,
                            5.5,
                            "体征健康度",
                            &health_label,
                        );
                        ui.add_space(8.0);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 4.0;
                            let core_ver = health
                                .and_then(|h| h.version.as_deref())
                                .unwrap_or("—");
                            let core_beacon_lbl = if online {
                                format!("Core v{core_ver} 在线")
                            } else {
                                "Core 离线".to_string()
                            };
                            status_beacon(
                                ui,
                                &core_beacon_lbl,
                                if online {
                                    palette::NEON_CYAN
                                } else {
                                    palette::SOFT_RED
                                },
                                online,
                                elapsed,
                            );
                            let pid_txt = health
                                .and_then(|h| h.pid)
                                .map(|p| format!("PID {p}"))
                                .unwrap_or_else(|| "PID —".to_string());
                            let rss_txt = status
                                .and_then(|s| s.core.as_ref())
                                .and_then(|c| c.rss_mb)
                                .map(|r| format!("RSS {r:.0} MB"))
                                .unwrap_or_else(|| "RSS 无读数".to_string());
                            ui.label(
                                RichText::new(format!("{pid_txt} · {rss_txt}"))
                                    .size(11.5)
                                    .color(palette::TEXT_SECONDARY),
                            );
                            let kernel_txt = match health.and_then(|h| h.kernel.as_ref()) {
                                Some(k) if k.ready => format!(
                                    "Rust Kernel 就绪 · {} 行",
                                    k.rows.map(|r| r.to_string()).unwrap_or_else(|| "—".into())
                                ),
                                Some(_) => "Rust Kernel 未就绪".to_string(),
                                None => "Rust Kernel 无读数".to_string(),
                            };
                            ui.label(
                                RichText::new(kernel_txt)
                                    .size(11.0)
                                    .color(palette::TEXT_MUTED),
                            );
                            let aura_txt = health
                                .and_then(|h| h.aurabot.as_ref())
                                .and_then(|a| a.state.as_deref())
                                .map(|s| format!("Aurabot: {s}"))
                                .unwrap_or_else(|| "Aurabot: 未挂载".to_string());
                            ui.label(RichText::new(aura_txt).size(11.0).color(palette::VIOLET));
                        });
                    });
                });

                // 卡 2：宿主控制接入率 + LLM 引擎状态
                let host_ring_col = if host_connected > 0 {
                    palette::NEON_CYAN
                } else if host_installed > 0 {
                    palette::AMBER
                } else {
                    palette::TEXT_MUTED
                };
                glass_card(&mut cols[1], Some(host_ring_col), |ui| {
                    ui.set_min_height(136.0);
                    ui.horizontal(|ui| {
                        let (ring_r, _) = ui.allocate_exact_size(vec2(86.0, 86.0), Sense::hover());
                        paint_metric_ring(
                            ui.painter(),
                            ring_r.center(),
                            36.0,
                            host_ratio,
                            host_ring_col,
                            5.5,
                            "宿主接入率",
                            &host_val_str,
                        );
                        ui.add_space(8.0);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 4.0;
                            ui.label(
                                RichText::new("多宿主控制接入")
                                    .size(13.0)
                                    .strong()
                                    .color(palette::STARLIGHT),
                            );
                            ui.horizontal_wrapped(|ui| {
                                render_chip_badge(
                                    ui,
                                    &format!("在线 {host_connected}"),
                                    if host_connected > 0 {
                                        palette::NEON_CYAN
                                    } else {
                                        palette::TEXT_MUTED
                                    },
                                );
                                render_chip_badge(
                                    ui,
                                    &format!("已装 {host_installed}/{host_total}"),
                                    palette::AMBER,
                                );
                            });
                            let llm_model = health
                                .and_then(|h| h.model.as_deref())
                                .filter(|s| !s.is_empty())
                                .unwrap_or("未配置模型");
                            let llm_ok = health.and_then(|h| h.llm_usable).unwrap_or(false);
                            ui.label(
                                RichText::new(format!("LLM: {llm_model}"))
                                    .size(11.5)
                                    .color(if llm_ok {
                                        palette::ICE_BLUE
                                    } else {
                                        palette::AMBER
                                    }),
                            );
                            let key_src = health
                                .and_then(|h| h.key_source.as_deref().or(h.api_key_ref.as_deref()))
                                .unwrap_or("未配置密钥");
                            ui.label(
                                RichText::new(format!(
                                    "协议 {} · {}",
                                    health.and_then(|h| h.protocol.as_deref()).unwrap_or("—"),
                                    key_src
                                ))
                                .size(10.5)
                                .color(palette::TEXT_MUTED),
                            );
                        });
                    });
                });

                // 卡 3：延迟水位 + 实时火花折线图
                glass_card(&mut cols[2], Some(lat_col), |ui| {
                    ui.set_min_height(136.0);
                    ui.horizontal(|ui| {
                        let (ring_r, _) = ui.allocate_exact_size(vec2(86.0, 86.0), Sense::hover());
                        paint_metric_ring(
                            ui.painter(),
                            ring_r.center(),
                            36.0,
                            lat_ratio,
                            lat_col,
                            5.5,
                            "延迟水位",
                            &lat_val_str,
                        );
                        ui.add_space(8.0);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 4.0;
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("Core 实时延迟波形")
                                        .size(12.5)
                                        .strong()
                                        .color(palette::STARLIGHT),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(
                                        RichText::new(format!("{} 采样", latency_history.len()))
                                            .size(10.5)
                                            .color(palette::TEXT_MUTED),
                                    );
                                });
                            });
                            let (sp_r, _) = ui.allocate_exact_size(
                                vec2(ui.available_width().max(80.0), 46.0),
                                Sense::hover(),
                            );
                            paint_sparkline(ui.painter(), sp_r, latency_history, lat_col);
                            let sessions_txt = health
                                .and_then(|h| h.sessions)
                                .map(|n| format!("会话容器 {n} 个"))
                                .unwrap_or_else(|| "会话容器 无读数".to_string());
                            ui.label(
                                RichText::new(sessions_txt)
                                    .size(11.0)
                                    .color(palette::TEXT_SECONDARY),
                            );
                        });
                    });
                });
            });

            // 若存在 LLM 异常则以柔和琥珀玻璃提示
            if let Some(err) = health.and_then(|h| h.llm_last_error.as_deref()) {
                ui.add_space(8.0);
                glass_card(ui, Some(palette::AMBER), |ui| {
                    ui.horizontal(|ui| {
                        render_inline_icon(ui, IconKind::Warn, 14.0, palette::AMBER, elapsed);
                        ui.label(
                            RichText::new(format!("LLM 最近一次异常: {err}"))
                                .size(12.0)
                                .color(palette::AMBER),
                        );
                    });
                });
            }

            ui.add_space(12.0);

            // ── 三格上下文水位（严格遵守：无读数就是无读数，绝不顶 0） ─────
            glass_card(ui, Some(palette::ICE_BLUE), |ui| {
                render_section_title(
                    ui,
                    IconKind::Layers,
                    "三格上下文水位 (Lead / Active / Mirror)",
                    palette::ICE_BLUE,
                    elapsed,
                );
                ui.add_space(8.0);
                let wm = status.and_then(|s| s.watermarks.as_ref());
                ui.columns(3, |cols| {
                    // 1. Lead
                    let lead = wm.and_then(|w| w.lead.as_ref());
                    render_watermark_slot(
                        &mut cols[0],
                        "1. 当前 Lead 上下文水位",
                        lead.and_then(|l| l.pct),
                        lead.and_then(|l| l.source.as_deref()),
                        lead.and_then(|l| l.why.as_deref()),
                        None,
                    );

                    // 2. Active
                    let active = wm.and_then(|w| w.active.as_ref());
                    let active_top = active.and_then(|a| a.top.as_ref());
                    let active_sub = active.map(|a| {
                        format!(
                            "30m 活跃 {} 个 · {}",
                            a.count
                                .map(|n| n.to_string())
                                .unwrap_or_else(|| "无读数".to_string()),
                            active_top
                                .and_then(|t| t.title.as_deref())
                                .unwrap_or("无活跃会话")
                        )
                    });
                    render_watermark_slot(
                        &mut cols[1],
                        "2. 30m 活跃会话最高水位",
                        active_top.and_then(|t| t.pct),
                        active_sub.as_deref(),
                        active.and_then(|a| a.why.as_deref()),
                        None,
                    );

                    // 3. Mirror
                    let mirror = wm.and_then(|w| w.mirror.as_ref());
                    render_watermark_slot(
                        &mut cols[2],
                        "3. 镜像帧字符估算",
                        mirror.and_then(|m| m.pct),
                        mirror.and_then(|m| m.note.as_deref()),
                        mirror.and_then(|m| m.why.as_deref()),
                        Some(palette::VIOLET),
                    );
                });
            });

            ui.add_space(14.0);

            // ── 5 大平台宿主矩阵（严格三态视觉分离） ───────────────────────
            render_section_title(
                ui,
                IconKind::FederationMesh,
                "五大平台宿主控制矩阵",
                palette::NEON_CYAN,
                elapsed,
            );
            ui.add_space(6.0);

            let canonical_hosts: [(&str, &str, &str); 5] = [
                ("dsh", "DSH", "DeepSeek Harness"),
                ("antigravity", "Antigravity", "Google DeepMind"),
                ("claude-code", "Claude Code", "Anthropic CLI"),
                ("codex", "OpenAI Codex CLI", "OpenAI CLI"),
                ("zcode", "ZCode", "ZCode IDE"),
            ];

            // 合并后端真实列表与 5 平台标准槽位，保持真实状态绝不混淆
            let host_items: Vec<HarnessHostItem> = if let Some(hr) = harnesses {
                let mut list = Vec::with_capacity(hr.harnesses.len().max(5));
                for (cid, cname, cvendor) in canonical_hosts {
                    if let Some(found) = hr.harnesses.iter().find(|h| {
                        h.id.eq_ignore_ascii_case(cid)
                            || (cid == "codex" && h.id.to_ascii_lowercase().contains("codex"))
                            || (cid == "claude-code" && h.id.to_ascii_lowercase().contains("claude"))
                    }) {
                        list.push(found.clone());
                    } else {
                        list.push(HarnessHostItem {
                            id: cid.to_string(),
                            name: cname.to_string(),
                            vendor: Some(cvendor.to_string()),
                            installed: false,
                            connected: false,
                            detected_paths: Vec::new(),
                            connections: Vec::new(),
                        });
                    }
                }
                for extra in &hr.harnesses {
                    if !list.iter().any(|x| x.id.eq_ignore_ascii_case(&extra.id)) {
                        list.push(extra.clone());
                    }
                }
                list
            } else {
                canonical_hosts
                    .iter()
                    .map(|(cid, cname, cvendor)| HarnessHostItem {
                        id: (*cid).to_string(),
                        name: (*cname).to_string(),
                        vendor: Some((*cvendor).to_string()),
                        installed: false,
                        connected: false,
                        detected_paths: Vec::new(),
                        connections: Vec::new(),
                    })
                    .collect()
            };

            let loaded_harnesses = harnesses.is_some();
            // 前 3 张一行，后 2 张一行（宽屏整齐呼吸感）
            for row_chunk in host_items.chunks(3) {
                let col_n = row_chunk.len().max(1);
                ui.columns(col_n, |cols| {
                    for (idx, h) in row_chunk.iter().enumerate() {
                        render_host_matrix_card(&mut cols[idx], h, loaded_harnesses, elapsed);
                    }
                });
                ui.add_space(8.0);
            }

            ui.add_space(8.0);

            // ── Soul 六层遥测总览网格 (2x3 暗玻璃卡片) ─────────────────────
            render_section_title(
                ui,
                IconKind::Galaxy,
                "Soul 六层遥测总览",
                palette::VIOLET,
                elapsed,
            );
            ui.add_space(6.0);

            let six_layers: [(&str, &str, IconKind, Color32); 6] = [
                ("echo", "Ⅰ ECHO · 记忆索引", IconKind::SearchEcho, palette::ICE_BLUE),
                ("vital", "Ⅱ VITAL · 体征水位", IconKind::VitalPulse, palette::NEON_CYAN),
                ("capability", "Ⅲ 能力 · 插件与模型", IconKind::PluginCube, palette::VIOLET),
                ("archive", "Ⅳ 档案 · 《墨》与归档", IconKind::InkLedger, palette::AURORA_TEAL),
                ("ops", "Ⅴ 运维 · 双核与加速", IconKind::DualCoreShield, palette::AMBER),
                ("events", "Ⅵ 事件 · 联邦星网", IconKind::FederationMesh, palette::ROSE_GOLD),
            ];

            for chunk in six_layers.chunks(3) {
                ui.columns(3, |cols| {
                    for (i, (key, label, icon, base_col)) in chunk.iter().enumerate() {
                        let layer = status.and_then(|s| s.layers.get(*key));
                        render_soul_layer_card(
                            &mut cols[i],
                            label,
                            *icon,
                            *base_col,
                            layer,
                            online,
                            elapsed,
                        );
                    }
                });
                ui.add_space(8.0);
            }
        });
}

fn compute_vital_health(
    online: bool,
    health: Option<&HealthResponse>,
    status: Option<&StatusResponse>,
) -> (f32, String, Color32) {
    if !online {
        return (0.0, "离线".to_string(), palette::SOFT_RED);
    }
    let mut score = 0.55_f32;
    if health
        .and_then(|h| h.kernel.as_ref())
        .map(|k| k.ready)
        .unwrap_or(false)
    {
        score += 0.15;
    }
    if health.and_then(|h| h.llm_usable).unwrap_or(false) {
        score += 0.10;
    }
    if let Some(st) = status {
        let mut errs = 0usize;
        let mut warns = 0usize;
        for l in st.layers.values() {
            match l.level.as_deref() {
                Some("error") => errs += 1,
                Some("warn") => warns += 1,
                _ => {}
            }
        }
        score += 0.20;
        score -= errs as f32 * 0.22 + warns as f32 * 0.08;
    }
    let clamped = score.clamp(0.15, 1.0);
    let col = if clamped >= 0.80 {
        palette::NEON_CYAN
    } else if clamped >= 0.55 {
        palette::AMBER
    } else {
        palette::SOFT_RED
    };
    (clamped, format!("{}%", (clamped * 100.0).round() as u32), col)
}

fn render_watermark_slot(
    ui: &mut Ui,
    title: &str,
    pct: Option<f64>,
    sub: Option<&str>,
    why: Option<&str>,
    fixed_color: Option<Color32>,
) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.label(RichText::new(title).size(11.5).color(palette::TEXT_MUTED));
        if let Some(v) = pct {
            let col = fixed_color.unwrap_or_else(|| watermark_color(v));
            ui.label(
                RichText::new(format!("{v:.1}%"))
                    .size(20.0)
                    .strong()
                    .color(col),
            );
            draw_aurora_progress(ui, (v as f32 / 100.0).clamp(0.0, 1.0), col, 6.5);
        } else {
            ui.label(
                RichText::new("无读数")
                    .size(16.0)
                    .strong()
                    .color(palette::TEXT_MUTED),
            );
            draw_aurora_progress(ui, 0.0, palette::BORDER_GLASS, 6.5);
        }
        if let Some(s) = sub.filter(|x| !x.trim().is_empty()) {
            ui.label(RichText::new(s).size(10.5).color(palette::TEXT_SECONDARY));
        }
        if let Some(w) = why.filter(|x| !x.trim().is_empty()) {
            ui.label(RichText::new(w).size(10.5).color(palette::TEXT_MUTED));
        }
    });
}

fn render_host_matrix_card(
    ui: &mut Ui,
    host: &HarnessHostItem,
    loaded: bool,
    elapsed: f32,
) {
    let state = host.link_state();
    let (accent, state_text, pulsing, icon) = if !loaded {
        (palette::TEXT_MUTED, "待同步", false, IconKind::RefreshSync)
    } else {
        match state {
            HostLinkState::Connected => {
                (palette::NEON_CYAN, "控制通道在线", true, IconKind::Check)
            }
            HostLinkState::InstalledOnly => {
                (palette::AMBER, "本机已安装·未接入", false, IconKind::Warn)
            }
            HostLinkState::NotInstalled => {
                (palette::TEXT_MUTED, "未检测到", false, IconKind::Layers)
            }
        }
    };

    glass_card(ui, Some(accent), |ui| {
        ui.set_min_height(106.0);
        ui.horizontal(|ui| {
            render_icon_disc(ui, icon, accent, 26.0, elapsed);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.label(
                    RichText::new(&host.name)
                        .size(13.5)
                        .strong()
                        .color(palette::STARLIGHT),
                );
                let sub = host
                    .vendor
                    .as_deref()
                    .map(|v| format!("{} · {}", host.id, v))
                    .unwrap_or_else(|| host.id.clone());
                ui.label(RichText::new(sub).size(10.5).color(palette::TEXT_MUTED));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                status_beacon(ui, state_text, accent, pulsing, elapsed);
            });
        });

        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            let ws_txt = if host.connected {
                format!("WS 连接 {} 路", host.connections.len().max(1))
            } else {
                "WS 未接入".to_string()
            };
            render_chip_badge(
                ui,
                &ws_txt,
                if host.connected {
                    palette::NEON_CYAN
                } else {
                    palette::TEXT_MUTED
                },
            );
            render_chip_badge(
                ui,
                if host.installed {
                    "本地已安装"
                } else {
                    "本地未检出"
                },
                if host.installed {
                    palette::AMBER
                } else {
                    palette::TEXT_MUTED
                },
            );
        });

        ui.add_space(4.0);
        let path_txt = if host.detected_paths.is_empty() {
            "脱敏探测路径: 无".to_string()
        } else {
            format!("探测路径: {}", host.detected_paths.join(" ; "))
        };
        ui.label(
            RichText::new(truncate_chars(&path_txt, 58))
                .size(10.5)
                .color(palette::TEXT_SECONDARY),
        );
    });
}

fn render_soul_layer_card(
    ui: &mut Ui,
    label: &str,
    icon: IconKind,
    base_col: Color32,
    layer: Option<&StatusLayer>,
    online: bool,
    elapsed: f32,
) {
    let (status_col, status_txt, pulsing) = if !online {
        (palette::TEXT_MUTED, "离线", false)
    } else {
        match layer.and_then(|l| l.level.as_deref()) {
            Some("error") => (palette::SOFT_RED, "异常", false),
            Some("warn") => (palette::AMBER, "告警", false),
            Some("ok") => (palette::NEON_CYAN, "健康", true),
            _ => (base_col, "待同步", false),
        }
    };

    glass_card(ui, Some(status_col), |ui| {
        ui.set_min_height(132.0);
        ui.horizontal(|ui| {
            render_inline_icon(ui, icon, 15.0, base_col, elapsed);
            ui.label(
                RichText::new(label)
                    .size(13.0)
                    .strong()
                    .color(palette::STARLIGHT),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                status_beacon(ui, status_txt, status_col, pulsing, elapsed);
            });
        });

        ui.add_space(6.0);
        if let Some(l) = layer {
            if let Some(ms) = l.ms {
                ui.label(
                    RichText::new(format!(
                        "{} · 采样 {}ms",
                        l.title.as_deref().unwrap_or("实时读数"),
                        ms
                    ))
                    .size(10.5)
                    .color(palette::TEXT_MUTED),
                );
            }
            ui.add_space(4.0);
            if l.items.is_empty() {
                ui.label(RichText::new("无读数").size(12.0).color(palette::TEXT_MUTED));
            } else {
                for it in l.items.iter().take(4) {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(&it.label)
                                .size(11.5)
                                .color(palette::TEXT_SECONDARY),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let val = it.display_value();
                            ui.label(
                                RichText::new(val)
                                    .size(11.5)
                                    .strong()
                                    .color(if it.na {
                                        palette::AMBER
                                    } else {
                                        palette::STARLIGHT
                                    }),
                            );
                        });
                    });
                }
            }
        } else {
            ui.add_space(10.0);
            ui.label(
                RichText::new("无读数 · 等待 /api/status 遥测")
                    .size(11.5)
                    .color(palette::TEXT_MUTED),
            );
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

// ════════════════════════════════════════════════════════════════════════════
// ② ECHO · 《墨》SQLite · HMM 记忆中枢 (`ECHO`)
// ════════════════════════════════════════════════════════════════════════════

pub fn render_echo_panel(ui: &mut Ui, api: &ApiHub, state: &mut PanelsState, elapsed: f32) {
    render_panel_header(
        ui,
        state.echo_sub_tab.icon(),
        "ECHO · 《墨》 · HMM 记忆中枢",
        "统一真索引检索、SQLite mo_ledger 权威主动记忆与会话级图脉冲主动推送",
        state.echo_sub_tab.accent(),
        elapsed,
        |ui| {
            // 顶部 3 态暗玻璃分段切换器
            render_segmented_glass_bar(ui, state.echo_sub_tab.accent(), |ui| {
                for tab in EchoSubTab::ALL {
                    let active = state.echo_sub_tab == tab;
                    if nav_pill_button(ui, tab.icon(), tab.label_zh(), active, tab.accent(), elapsed)
                        .clicked()
                    {
                        state.echo_sub_tab = tab;
                        match tab {
                            EchoSubTab::Ledger => {
                                api.fetch_ledger_stats();
                                api.fetch_ledger_list(
                                    30,
                                    state.ledger_filter_type.clone(),
                                    non_empty_opt(&state.ledger_filter_query),
                                );
                            }
                            EchoSubTab::Hmm => {
                                api.fetch_hmm_state(None);
                            }
                            EchoSubTab::Search => {}
                        }
                    }
                }
            });
        },
    );
    ui.add_space(10.0);

    match state.echo_sub_tab {
        EchoSubTab::Search => render_echo_search_subtab(ui, api, state, elapsed),
        EchoSubTab::Ledger => render_echo_ledger_subtab(ui, api, state, elapsed),
        EchoSubTab::Hmm => render_echo_hmm_subtab(ui, api, state, elapsed),
    }
}

// ── 子页 A：真 ECHO 检索引擎 ─────────────────────────────────────────────────

fn render_echo_search_subtab(ui: &mut Ui, api: &ApiHub, state: &mut PanelsState, elapsed: f32) {
    // 顶部 4 路引擎切换 + 搜索栏暗玻璃卡片
    glass_card(ui, Some(palette::ICE_BLUE), |ui| {
        // 1. 4 路检索引擎切换胶囊
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for mode in SearchMode::ALL {
                let active = state.search_mode == mode;
                let accent = match mode {
                    SearchMode::EchoFts => palette::ICE_BLUE,
                    SearchMode::EchoGraph => palette::VIOLET,
                    SearchMode::SessionFrames => palette::AURORA_TEAL,
                    SearchMode::RustKernel => palette::NEON_CYAN,
                };
                if filter_chip(
                    ui,
                    &format!("{} · {}", mode.label_zh(), mode.tag()),
                    None,
                    active,
                    accent,
                    elapsed,
                )
                .clicked()
                {
                    state.search_mode = mode;
                }
            }
        });

        ui.add_space(8.0);

        // 2. 深空搜索输入栏 + 立即检索胶囊按钮
        let mut trigger_search = false;
        ui.horizontal(|ui| {
            let input_w = (ui.available_width() - 122.0).max(200.0);
            let resp = ui.add(
                egui::TextEdit::singleline(&mut state.search_query)
                    .hint_text("输入记忆关键词（支持中文词句、门牌特征、代码标识，按 Enter 立即检索）…")
                    .desired_width(input_w)
                    .margin(Margin::symmetric(12, 8)),
            );
            if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                trigger_search = true;
            }
            if action_pill_button(
                ui,
                Some(IconKind::SearchEcho),
                if state.search_busy {
                    "检索中…"
                } else {
                    "立即检索"
                },
                palette::ICE_BLUE,
                true,
                elapsed,
            )
            .clicked()
                && !state.search_busy
            {
                trigger_search = true;
            }
        });

        if trigger_search && !state.search_query.trim().is_empty() && !state.search_busy {
            state.search_busy = true;
            state.search_error = None;
            let hmm_sess = if state.search_mode == SearchMode::EchoGraph {
                non_empty_opt(&state.hmm_session_id)
            } else {
                None
            };
            api.search_unified(
                state.search_query.trim().to_string(),
                state.search_mode,
                state.echo_surface,
                state.search_limit,
                hmm_sess,
            );
        }

        ui.add_space(8.0);

        // 3. Surface 筛选（仅 EchoFts）+ 实时耗时/元数据遥测行
        ui.horizontal_wrapped(|ui| {
            if state.search_mode == SearchMode::EchoFts {
                ui.label(RichText::new("检索面:").size(11.5).color(palette::TEXT_MUTED));
                for sf in EchoSurface::ALL {
                    let act = state.echo_surface == sf;
                    if filter_chip(ui, sf.label_zh(), None, act, palette::AURORA_TEAL, elapsed)
                        .clicked()
                    {
                        state.echo_surface = sf;
                    }
                }
                ui.add_space(6.0);
            }

            if state.search_busy {
                status_beacon(ui, "正在执行真库检索", palette::ICE_BLUE, true, elapsed);
            }
            render_echo_search_meta_badges(ui, state);
        });
    });

    if let Some(err) = &state.search_error {
        ui.add_space(8.0);
        glass_card(ui, Some(palette::SOFT_RED), |ui| {
            ui.horizontal(|ui| {
                render_inline_icon(ui, IconKind::Error, 14.0, palette::SOFT_RED, elapsed);
                ui.label(
                    RichText::new(format!("检索失败: {err}"))
                        .size(12.0)
                        .color(palette::SOFT_RED),
                );
            });
        });
    }

    ui.add_space(10.0);

    // 主体区：打开了一手原文抽屉时分左右双栏，否则全宽展示检索流
    let has_open_drawer = state.open_busy
        || state.open_result.is_some()
        || state.open_error.is_some()
        || state.open_ptr.is_some();

    let mut ptr_to_open: Option<String> = None;
    let mut close_open_drawer = false;

    if has_open_drawer {
        let total_w = ui.available_width();
        let left_w = (total_w * 0.58).max(320.0);
        let right_w = (total_w - left_w - 12.0).max(260.0);
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(vec2(left_w, ui.available_height()), Layout::top_down(Align::LEFT), |ui| {
                render_search_results_list(ui, state, elapsed, &mut ptr_to_open);
            });
            ui.add_space(12.0);
            ui.allocate_ui_with_layout(vec2(right_w, ui.available_height()), Layout::top_down(Align::LEFT), |ui| {
                render_echo_open_drawer(
                    ui,
                    state,
                    elapsed,
                    &mut ptr_to_open,
                    &mut close_open_drawer,
                );
            });
        });
    } else {
        render_search_results_list(ui, state, elapsed, &mut ptr_to_open);
    }

    if close_open_drawer {
        state.open_ptr = None;
        state.open_result = None;
        state.open_error = None;
        state.open_busy = false;
    }
    if let Some(ptr) = ptr_to_open {
        state.open_busy = true;
        state.open_ptr = Some(ptr.clone());
        state.open_error = None;
        api.open_echo_ptr(ptr);
    }
}

fn render_echo_search_meta_badges(ui: &mut Ui, state: &PanelsState) {
    match state.search_mode {
        SearchMode::EchoFts => {
            if let Some(res) = &state.echo_search_result {
                let eng = res.engine.as_deref().unwrap_or("echo-fts");
                render_chip_badge(ui, &format!("引擎 {eng}"), palette::NEON_CYAN);
                if let Some(ms) = res.ms {
                    render_chip_badge(ui, &format!("服务端 {ms}ms"), palette::ICE_BLUE);
                }
                if let Some(cm) = state.search_client_ms {
                    render_chip_badge(ui, &format!("端到端 {cm}ms"), palette::VIOLET);
                }
                if res.worker_offloaded == Some(true) {
                    render_chip_badge(ui, "Worker 卸载", palette::AURORA_TEAL);
                }
                if let Some(sp) = res.scan_path.as_deref() {
                    render_chip_badge(ui, sp, palette::TEXT_SECONDARY);
                }
                render_chip_badge(
                    ui,
                    &format!("命中 {} 条", res.results.len()),
                    palette::STARLIGHT,
                );
            }
        }
        SearchMode::EchoGraph => {
            if let Some(res) = &state.echo_graph_result {
                render_chip_badge(ui, "引擎 echo-graph", palette::VIOLET);
                let graph_lbl = if res.graph_ready {
                    format!("图节点 {}", res.graph_nodes)
                } else {
                    "图索引未就绪".to_string()
                };
                render_chip_badge(
                    ui,
                    &graph_lbl,
                    if res.graph_ready {
                        palette::NEON_CYAN
                    } else {
                        palette::AMBER
                    },
                );
                if let Some(ms) = res.ms {
                    render_chip_badge(ui, &format!("图检索 {ms}ms"), palette::ICE_BLUE);
                }
                if let Some(active) = res.hmm_active_nodes.filter(|&n| n > 0) {
                    render_chip_badge(ui, &format!("叠加 HMM {active} 节点"), palette::ROSE_GOLD);
                }
                render_chip_badge(
                    ui,
                    &format!("命中 {} 条", res.results.len()),
                    palette::STARLIGHT,
                );
            }
        }
        SearchMode::SessionFrames | SearchMode::RustKernel => {
            if let Some(res) = &state.search_result {
                let eng = res.engine.as_deref().unwrap_or("legacy");
                render_chip_badge(ui, &format!("引擎 {eng}"), palette::NEON_CYAN);
                if let Some(ms) = res.took_ms {
                    render_chip_badge(ui, &format!("耗时 {ms}ms"), palette::ICE_BLUE);
                }
                if let Some(cm) = state.search_client_ms {
                    render_chip_badge(ui, &format!("端到端 {cm}ms"), palette::VIOLET);
                }
                render_chip_badge(
                    ui,
                    &format!("命中 {} 条", res.hits.len()),
                    palette::STARLIGHT,
                );
            }
        }
    }
}

fn render_search_results_list(
    ui: &mut Ui,
    state: &PanelsState,
    elapsed: f32,
    ptr_to_open: &mut Option<String>,
) {
    ScrollArea::vertical()
        .id_salt("echo_search_results_scroll")
        .auto_shrink([false; 2])
        .show(ui, |ui| match state.search_mode {
            SearchMode::EchoFts => {
                if let Some(res) = &state.echo_search_result {
                    if !res.ok {
                        glass_card(ui, Some(palette::AMBER), |ui| {
                            ui.horizontal(|ui| {
                                render_inline_icon(ui, IconKind::Warn, 14.0, palette::AMBER, elapsed);
                                ui.label(
                                    RichText::new(
                                        res.error
                                            .as_deref()
                                            .unwrap_or("ECHO 真索引返回降级状态"),
                                    )
                                    .strong()
                                    .color(palette::AMBER),
                                );
                            });
                            if let Some(hint) = res.hint.as_deref() {
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new(hint)
                                        .size(11.5)
                                        .color(palette::TEXT_SECONDARY),
                                );
                            }
                        });
                        return;
                    }
                    if res.results.is_empty() {
                        render_empty_glass_notice(
                            ui,
                            IconKind::SearchEcho,
                            "未检索到匹配的 ECHO 词句或摘要，可尝试换词或切换「ECHO 图记忆联想」。",
                            palette::ICE_BLUE,
                            elapsed,
                        );
                        return;
                    }
                    let q = res
                        .query
                        .as_deref()
                        .unwrap_or(state.search_query.trim());
                    for (idx, item) in res.results.iter().enumerate() {
                        let surface = item.surface.as_deref().unwrap_or("words");
                        let badge_col = if surface == "summaries" {
                            palette::VIOLET
                        } else {
                            palette::ICE_BLUE
                        };
                        let is_opened = state.open_ptr.as_deref().is_some()
                            && state.open_ptr.as_deref() == item.ptr.as_deref();
                        glass_card(
                            ui,
                            Some(if is_opened { palette::NEON_CYAN } else { badge_col }),
                            |ui| {
                                ui.horizontal(|ui| {
                                    render_chip_badge(ui, &format!("#{}", idx + 1), palette::TEXT_SECONDARY);
                                    render_chip_badge(ui, surface, badge_col);
                                    if let Some(role) = item.role.as_deref() {
                                        render_chip_badge(ui, role, palette::AURORA_TEAL);
                                    }
                                    if let Some(ptr) = item.ptr.as_deref() {
                                        ui.label(
                                            RichText::new(ptr)
                                                .monospace()
                                                .size(11.5)
                                                .color(palette::NEON_CYAN),
                                        );
                                    }
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if let Some(ptr) = item.ptr.as_deref() {
                                            if action_pill_button(
                                                ui,
                                                Some(IconKind::Layers),
                                                "展开一手原文",
                                                palette::ICE_BLUE,
                                                is_opened,
                                                elapsed,
                                            )
                                            .clicked()
                                            {
                                                *ptr_to_open = Some(ptr.to_string());
                                            }
                                        }
                                        if let Some(score) = item.score {
                                            render_chip_badge(
                                                ui,
                                                &format!("分值 {score:.2}"),
                                                palette::TEXT_MUTED,
                                            );
                                        }
                                    });
                                });
                                if let Some(t) = item.t.as_deref() {
                                    ui.label(
                                        RichText::new(format!(
                                            "时间 {} · 会话 {}",
                                            t,
                                            item.session.as_deref().unwrap_or("—")
                                        ))
                                        .size(10.5)
                                        .color(palette::TEXT_MUTED),
                                    );
                                }
                                ui.add_space(4.0);
                                let raw = item.snippet.as_deref().unwrap_or("(无文本片段)");
                                ui.label(build_highlighted_job(raw, q));
                            },
                        );
                        ui.add_space(8.0);
                    }
                } else {
                    render_empty_glass_notice(
                        ui,
                        IconKind::SearchEcho,
                        "当前已选中「ECHO 词/摘要真索引」(GET /api/echo/search)，输入关键词按 Enter 即可直接检索 meta.sqlite 真派生索引，并一键回取一手原文。",
                        palette::ICE_BLUE,
                        elapsed,
                    );
                }
            }
            SearchMode::EchoGraph => {
                if let Some(res) = &state.echo_graph_result {
                    if !res.ok {
                        glass_card(ui, Some(palette::AMBER), |ui| {
                            ui.horizontal(|ui| {
                                render_inline_icon(ui, IconKind::Warn, 14.0, palette::AMBER, elapsed);
                                ui.label(
                                    RichText::new(
                                        res.error
                                            .as_deref()
                                            .unwrap_or("ECHO 图记忆库暂未就绪"),
                                    )
                                    .color(palette::AMBER),
                                );
                            });
                        });
                        return;
                    }
                    if res.results.is_empty() {
                        render_empty_glass_notice(
                            ui,
                            IconKind::Sparkles,
                            "图记忆库未联想出匹配节点，可换用更具体的实体词或检查 echo-graph.db 状态。",
                            palette::VIOLET,
                            elapsed,
                        );
                        return;
                    }
                    let q = res
                        .query
                        .as_deref()
                        .unwrap_or(state.search_query.trim());
                    for (idx, item) in res.results.iter().enumerate() {
                        let is_opened = state.open_ptr.as_deref().is_some()
                            && state.open_ptr.as_deref() == item.ptr.as_deref();
                        glass_card(
                            ui,
                            Some(if is_opened {
                                palette::NEON_CYAN
                            } else {
                                palette::VIOLET
                            }),
                            |ui| {
                                ui.horizontal(|ui| {
                                    render_chip_badge(ui, &format!("#{}", idx + 1), palette::TEXT_SECONDARY);
                                    render_chip_badge(ui, "graph", palette::VIOLET);
                                    render_chip_badge(ui, &item.node_id, palette::ICE_BLUE);
                                    if let Some(ew) = item.ephemeral_weight.filter(|&w| w > 0.0) {
                                        render_chip_badge(
                                            ui,
                                            &format!("HMM +{ew:.2}"),
                                            palette::ROSE_GOLD,
                                        );
                                    }
                                    if let Some(ptr) = item.ptr.as_deref() {
                                        ui.label(
                                            RichText::new(ptr)
                                                .monospace()
                                                .size(11.0)
                                                .color(palette::NEON_CYAN),
                                        );
                                    }
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if let Some(ptr) = item.ptr.as_deref() {
                                            if action_pill_button(
                                                ui,
                                                Some(IconKind::Layers),
                                                "展开一手原文",
                                                palette::VIOLET,
                                                is_opened,
                                                elapsed,
                                            )
                                            .clicked()
                                            {
                                                *ptr_to_open = Some(ptr.to_string());
                                            }
                                        }
                                        if let Some(score) = item.score {
                                            render_chip_badge(
                                                ui,
                                                &format!("图分 {score:.3}"),
                                                palette::AURORA_TEAL,
                                            );
                                        }
                                    });
                                });
                                ui.add_space(4.0);
                                let meta_line = format!(
                                    "来源 {} · 边 {} · 采纳 {}",
                                    if item.from_seed == Some(true) {
                                        "种子命中"
                                    } else {
                                        "图边扩散"
                                    },
                                    item.edge_kind.as_deref().unwrap_or("—"),
                                    item.calls.unwrap_or(0)
                                );
                                ui.label(
                                    RichText::new(meta_line)
                                        .size(10.5)
                                        .color(palette::TEXT_MUTED),
                                );
                                ui.add_space(4.0);
                                let raw = item
                                    .snippet
                                    .as_deref()
                                    .unwrap_or("(图节点无内联摘要，请点击展开一手原文)");
                                ui.label(build_highlighted_job(raw, q));
                            },
                        );
                        ui.add_space(8.0);
                    }
                } else {
                    render_empty_glass_notice(
                        ui,
                        IconKind::Sparkles,
                        "「ECHO 图记忆联想」(GET /api/echo/graph) 基于 echo-graph.db 实体关系扩散，并自动叠加当前 HMM 会话临时权重。",
                        palette::VIOLET,
                        elapsed,
                    );
                }
            }
            SearchMode::SessionFrames | SearchMode::RustKernel => {
                if let Some(res) = &state.search_result {
                    if res.hits.is_empty() {
                        render_empty_glass_notice(
                            ui,
                            IconKind::SearchEcho,
                            "当前引擎未命中会话帧，建议切换「ECHO 词/摘要真索引」。",
                            palette::AURORA_TEAL,
                            elapsed,
                        );
                        return;
                    }
                    let q = res
                        .query
                        .as_deref()
                        .unwrap_or(state.search_query.trim());
                    for (idx, hit) in res.hits.iter().enumerate() {
                        let tag = if state.search_mode == SearchMode::RustKernel {
                            "rust-2gram"
                        } else {
                            "frame"
                        };
                        glass_card(ui, Some(palette::AURORA_TEAL), |ui| {
                            ui.horizontal(|ui| {
                                render_chip_badge(ui, &format!("#{}", idx + 1), palette::TEXT_SECONDARY);
                                render_chip_badge(ui, tag, palette::AURORA_TEAL);
                                if let Some(sid) = &hit.session_id {
                                    ui.label(
                                        RichText::new(format!("会话 {sid}"))
                                            .monospace()
                                            .size(11.0)
                                            .color(palette::NEON_CYAN),
                                    );
                                }
                                if let Some(ptr) = &hit.ptr {
                                    ui.label(
                                        RichText::new(ptr)
                                            .monospace()
                                            .size(11.0)
                                            .color(palette::VIOLET),
                                    );
                                }
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if let Some(ptr) = hit.ptr.as_deref() {
                                        if action_pill_button(
                                            ui,
                                            Some(IconKind::Layers),
                                            "展开一手原文",
                                            palette::AURORA_TEAL,
                                            false,
                                            elapsed,
                                        )
                                        .clicked()
                                        {
                                            *ptr_to_open = Some(ptr.to_string());
                                        }
                                    }
                                });
                            });
                            ui.add_space(4.0);
                            let raw = hit.snippet.as_deref().unwrap_or("(无片段文本)");
                            ui.label(build_highlighted_job(raw, q));
                        });
                        ui.add_space(8.0);
                    }
                } else {
                    render_empty_glass_notice(
                        ui,
                        IconKind::SearchEcho,
                        "可输入关键词直连会话帧库 (/api/search) 或 Rust 2-gram 内核高速检索。",
                        palette::AURORA_TEAL,
                        elapsed,
                    );
                }
            }
        });
}

fn render_echo_open_drawer(
    ui: &mut Ui,
    state: &PanelsState,
    elapsed: f32,
    ptr_to_open: &mut Option<String>,
    close_clicked: &mut bool,
) {
    glass_card(ui, Some(palette::NEON_CYAN), |ui| {
        ui.horizontal(|ui| {
            render_inline_icon(ui, IconKind::Layers, 15.0, palette::NEON_CYAN, elapsed);
            ui.label(
                RichText::new("一手原文与上下文")
                    .size(14.0)
                    .strong()
                    .color(palette::STARLIGHT),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if action_pill_button(
                    ui,
                    Some(IconKind::Close),
                    "",
                    palette::TEXT_SECONDARY,
                    false,
                    elapsed,
                )
                .clicked()
                {
                    *close_clicked = true;
                }
            });
        });

        if let Some(ptr) = state.open_ptr.as_deref() {
            ui.add_space(4.0);
            ui.label(
                RichText::new(ptr)
                    .monospace()
                    .size(11.5)
                    .color(palette::ICE_BLUE),
            );
        }
        ui.add_space(6.0);

        if state.open_busy {
            status_beacon(ui, "正在回取一手原文…", palette::ICE_BLUE, true, elapsed);
            return;
        }
        if let Some(err) = state.open_error.as_deref() {
            ui.label(RichText::new(err).size(12.0).color(palette::SOFT_RED));
            return;
        }
        let Some(open) = &state.open_result else {
            return;
        };
        if !open.ok {
            ui.label(
                RichText::new(open.error.as_deref().unwrap_or("门牌回取未命中"))
                    .size(12.0)
                    .color(palette::AMBER),
            );
            return;
        }

        ScrollArea::vertical()
            .id_salt("echo_open_drawer_scroll")
            .auto_shrink([false; 2])
            .show(ui, |ui| {
                if let Some(ctx) = &open.context {
                    if !ctx.before.is_empty() {
                        ui.label(
                            RichText::new("前文邻居脉络")
                                .size(11.0)
                                .strong()
                                .color(palette::TEXT_MUTED),
                        );
                        ui.add_space(4.0);
                        for n in &ctx.before {
                            render_neighbor_row(ui, n, palette::TEXT_SECONDARY, ptr_to_open, elapsed);
                        }
                        ui.add_space(8.0);
                    }
                }

                // 当前锚点一手正文卡片
                Frame::NONE
                    .fill(palette::mix_color(palette::BG_INPUT, palette::NEON_CYAN, 0.08, 228))
                    .stroke(Stroke::new(1.0_f32, palette::with_alpha(palette::NEON_CYAN, 130)))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::same(12))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            render_chip_badge(
                                ui,
                                open.kind.as_deref().unwrap_or("word"),
                                palette::NEON_CYAN,
                            );
                            if let Some(w) = &open.word {
                                if let Some(role) = w.role.as_deref() {
                                    render_chip_badge(ui, role, palette::ICE_BLUE);
                                }
                                if let Some(t) = w.t.as_deref() {
                                    ui.label(RichText::new(t).size(10.5).color(palette::TEXT_MUTED));
                                }
                            } else if let Some(s) = &open.summary {
                                if let Some(cid) = s.cmp_id.as_deref() {
                                    render_chip_badge(ui, cid, palette::VIOLET);
                                }
                                if let Some(t) = s.t.as_deref() {
                                    ui.label(RichText::new(t).size(10.5).color(palette::TEXT_MUTED));
                                }
                            }
                        });
                        ui.add_space(6.0);
                        let body = open
                            .word
                            .as_ref()
                            .map(|w| w.text.as_str())
                            .or_else(|| open.summary.as_ref().map(|s| s.summary.as_str()))
                            .unwrap_or("(无正文内容)");
                        ui.label(
                            RichText::new(body)
                                .size(13.0)
                                .color(palette::STARLIGHT),
                        );
                    });

                if let Some(ctx) = &open.context {
                    if !ctx.after.is_empty() {
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new("后文邻居脉络")
                                .size(11.0)
                                .strong()
                                .color(palette::TEXT_MUTED),
                        );
                        ui.add_space(4.0);
                        for n in &ctx.after {
                            render_neighbor_row(ui, n, palette::TEXT_SECONDARY, ptr_to_open, elapsed);
                        }
                    }
                }
            });
    });
}

fn render_neighbor_row(
    ui: &mut Ui,
    item: &EchoNeighborItem,
    col: Color32,
    ptr_to_open: &mut Option<String>,
    elapsed: f32,
) {
    Frame::NONE
        .fill(palette::with_alpha(palette::BG_INPUT, 185))
        .stroke(Stroke::new(1.0_f32, palette::BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(9, 6))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                if let Some(role) = item.role.as_deref() {
                    render_chip_badge(ui, role, palette::ICE_BLUE);
                }
                if let Some(seq) = item.seq {
                    ui.label(
                        RichText::new(format!("#{seq}"))
                            .monospace()
                            .size(10.5)
                            .color(palette::TEXT_MUTED),
                    );
                }
                if let Some(ptr) = item.ptr.as_deref() {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if action_pill_button(
                            ui,
                            Some(IconKind::ChevronRight),
                            "打开",
                            palette::ICE_BLUE,
                            false,
                            elapsed,
                        )
                        .clicked()
                        {
                            *ptr_to_open = Some(ptr.to_string());
                        }
                    });
                }
            });
            if let Some(snip) = item.snippet.as_deref() {
                ui.label(RichText::new(snip).size(11.5).color(col));
            }
        });
    ui.add_space(4.0);
}

// ── 子页 B：《墨》SQLite 主动记忆 ────────────────────────────────────────────

fn render_echo_ledger_subtab(ui: &mut Ui, api: &ApiHub, state: &mut PanelsState, elapsed: f32) {
    let total_count = state
        .ledger_stats
        .as_ref()
        .map(|s| s.total)
        .unwrap_or(state.ledger_total);
    let live_count = state.ledger_stats.as_ref().map(|s| s.live_count).unwrap_or(0);
    let imported_count = state
        .ledger_stats
        .as_ref()
        .map(|s| s.imported_count)
        .unwrap_or(0);
    let readonly = state
        .ledger_stats
        .as_ref()
        .map(|s| s.readonly)
        .unwrap_or(state.ledger_readonly);

    // 顶部《墨》权威真源状态卡 + 8 类胶囊筛选
    glass_card(ui, Some(palette::AURORA_TEAL), |ui| {
        ui.horizontal_wrapped(|ui| {
            render_icon_disc(ui, IconKind::InkLedger, palette::AURORA_TEAL, 30.0, elapsed);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.horizontal(|ui| {
                    render_chip_badge(ui, "SQLite · mo_ledger 权威真源", palette::AURORA_TEAL);
                    render_chip_badge(ui, &format!("{total_count} 条"), palette::STARLIGHT);
                    render_chip_badge(ui, &format!("本机实时 {live_count}"), palette::NEON_CYAN);
                    render_chip_badge(ui, &format!("历史导入 {imported_count}"), palette::ICE_BLUE);
                    if readonly {
                        render_chip_badge(ui, "只读守护", palette::AMBER);
                    }
                });
                let span_txt = match state.ledger_stats.as_ref() {
                    Some(st) => format!(
                        "时间跨度 {} 至 {} · 导入批次 {}",
                        st.first.as_deref().unwrap_or("—"),
                        st.last.as_deref().unwrap_or("—"),
                        st.batches
                    ),
                    None => "等待 GET /api/ledger/stats 同步…".to_string(),
                };
                ui.label(RichText::new(span_txt).size(11.0).color(palette::TEXT_MUTED));
            });

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if action_pill_button(
                    ui,
                    Some(IconKind::RefreshSync),
                    "刷新账本",
                    palette::ICE_BLUE,
                    false,
                    elapsed,
                )
                .clicked()
                {
                    state.ledger_loading = true;
                    api.fetch_ledger_stats();
                    api.fetch_ledger_list(
                        30,
                        state.ledger_filter_type.clone(),
                        non_empty_opt(&state.ledger_filter_query),
                    );
                }
                if action_pill_button(
                    ui,
                    Some(IconKind::InkLedger),
                    if state.ledger_form_open {
                        "收起写入表单"
                    } else {
                        "记入《墨》"
                    },
                    palette::AURORA_TEAL,
                    !state.ledger_form_open,
                    elapsed,
                )
                .clicked()
                {
                    state.ledger_form_open = !state.ledger_form_open;
                }
            });
        });

        ui.add_space(10.0);

        // 8 类分类胶囊计数筛选行
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.spacing_mut().item_spacing.y = 6.0;

            let all_active = state.ledger_filter_type.is_none();
            if filter_chip(
                ui,
                "全部类型",
                Some(total_count),
                all_active,
                palette::STARLIGHT,
                elapsed,
            )
            .clicked()
            {
                state.ledger_filter_type = None;
                state.ledger_loading = true;
                api.fetch_ledger_list(30, None, non_empty_opt(&state.ledger_filter_query));
            }

            for (ty, zh, col) in LEDGER_TYPES {
                let cnt = state
                    .ledger_stats
                    .as_ref()
                    .and_then(|s| s.by_type.get(ty).copied());
                let act = state.ledger_filter_type.as_deref() == Some(ty);
                if filter_chip(ui, &format!("{ty} {zh}"), cnt, act, col, elapsed).clicked() {
                    state.ledger_filter_type = Some(ty.to_string());
                    state.ledger_loading = true;
                    api.fetch_ledger_list(
                        30,
                        Some(ty.to_string()),
                        non_empty_opt(&state.ledger_filter_query),
                    );
                }
            }
        });
    });

    // 受控写入内联折叠暗玻璃表单
    if state.ledger_form_open {
        ui.add_space(8.0);
        render_ledger_append_form(ui, api, state, elapsed);
    }

    if let Some(err) = state.ledger_error.as_deref() {
        ui.add_space(8.0);
        glass_card(ui, Some(palette::SOFT_RED), |ui| {
            ui.horizontal(|ui| {
                render_inline_icon(ui, IconKind::Error, 14.0, palette::SOFT_RED, elapsed);
                ui.label(
                    RichText::new(format!("《墨》账本读取失败: {err}"))
                        .size(12.0)
                        .color(palette::SOFT_RED),
                );
            });
        });
    }

    ui.add_space(10.0);

    // 主体区：点击门牌溯源后左右分栏展示双向溯源抽屉
    let has_trace = state.ledger_trace_busy
        || state.ledger_trace_result.is_some()
        || state.ledger_trace_error.is_some();
    let mut trace_row_click: Option<i64> = None;
    let mut close_trace = false;

    if has_trace {
        let total_w = ui.available_width();
        let left_w = (total_w * 0.58).max(320.0);
        let right_w = (total_w - left_w - 12.0).max(260.0);
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(vec2(left_w, ui.available_height()), Layout::top_down(Align::LEFT), |ui| {
                render_ledger_items_list(ui, state, elapsed, &mut trace_row_click);
            });
            ui.add_space(12.0);
            ui.allocate_ui_with_layout(vec2(right_w, ui.available_height()), Layout::top_down(Align::LEFT), |ui| {
                render_ledger_trace_drawer(ui, state, elapsed, &mut close_trace);
            });
        });
    } else {
        render_ledger_items_list(ui, state, elapsed, &mut trace_row_click);
    }

    if close_trace {
        state.ledger_trace_busy = false;
        state.ledger_trace_row_id = None;
        state.ledger_trace_result = None;
        state.ledger_trace_error = None;
    }
    if let Some(row_id) = trace_row_click {
        state.ledger_trace_busy = true;
        state.ledger_trace_row_id = Some(row_id);
        state.ledger_trace_error = None;
        api.trace_ledger(row_id);
    }
}

fn render_ledger_append_form(ui: &mut Ui, api: &ApiHub, state: &mut PanelsState, elapsed: f32) {
    glass_card(ui, Some(palette::VIOLET), |ui| {
        render_section_title(
            ui,
            IconKind::InkLedger,
            "受控写入《墨》SQLite (POST /api/ledger/append · 闸门强校验)",
            palette::VIOLET,
            elapsed,
        );
        ui.add_space(8.0);

        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("记录类型:").size(11.5).color(palette::TEXT_MUTED));
            for (ty, zh, col) in LEDGER_TYPES {
                let act = state.ledger_new_type == ty;
                if filter_chip(ui, &format!("{ty} {zh}"), None, act, col, elapsed).clicked() {
                    state.ledger_new_type = ty.to_string();
                }
            }
        });
        ui.add_space(8.0);

        ui.add(
            egui::TextEdit::multiline(&mut state.ledger_new_text)
                .hint_text("输入要铭刻进 SQLite mo_ledger 的事实、收获、搁置或判断正文…")
                .desired_rows(3)
                .desired_width(f32::INFINITY)
                .margin(Margin::symmetric(10, 8)),
        );
        ui.add_space(6.0);

        ui.columns(2, |cols| {
            cols[0].add(
                egui::TextEdit::singleline(&mut state.ledger_new_ref)
                    .hint_text("可选 ref 门牌（如 墨:1 / log:<sid>#seq=12 / echo:<id>）")
                    .desired_width(f32::INFINITY)
                    .margin(Margin::symmetric(10, 6)),
            );
            cols[1].add(
                egui::TextEdit::singleline(&mut state.ledger_new_feel)
                    .hint_text("可选 feel 感受注记（可留空）")
                    .desired_width(f32::INFINITY)
                    .margin(Margin::symmetric(10, 6)),
            );
        });

        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            let can_submit = !state.ledger_appending && !state.ledger_new_text.trim().is_empty();
            if action_pill_button(
                ui,
                Some(IconKind::Check),
                if state.ledger_appending {
                    "提交中…"
                } else {
                    "提交写入"
                },
                palette::NEON_CYAN,
                can_submit,
                elapsed,
            )
            .clicked()
                && can_submit
            {
                state.ledger_appending = true;
                state.ledger_append_error = None;
                state.ledger_last_append = None;
                api.append_ledger(LedgerAppendRequest {
                    r#type: state.ledger_new_type.clone(),
                    text: state.ledger_new_text.trim().to_string(),
                    r#ref: non_empty_opt(&state.ledger_new_ref),
                    feel: non_empty_opt(&state.ledger_new_feel),
                    session_id: None,
                    by_user: state.ledger_new_by_user,
                    allow_promise: state.ledger_new_allow_promise,
                });
            }

            if state.ledger_new_type == "promise" {
                render_chip_badge(
                    ui,
                    "promise 受双闸门保护 (PROMISE_HUMAN_REQUIRED)",
                    palette::ROSE_GOLD,
                );
            } else {
                ui.label(
                    RichText::new("门牌 ref 传入时将经过服务端格式强校验，非法格式将诚实返回 INVALID_REF")
                        .size(11.0)
                        .color(palette::TEXT_MUTED),
                );
            }
        });

        // 诚实回显最近一次写入结果或闸门拒绝码
        if let Some(resp) = &state.ledger_last_append {
            ui.add_space(8.0);
            if resp.ok {
                let rid = resp
                    .effective_row_id()
                    .map(|id| format!("#{id}"))
                    .unwrap_or_else(|| "成功".to_string());
                Frame::NONE
                    .fill(palette::mix_color(palette::BG_INPUT, palette::NEON_CYAN, 0.14, 220))
                    .stroke(Stroke::new(1.0_f32, palette::with_alpha(palette::NEON_CYAN, 150)))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            render_inline_icon(ui, IconKind::Check, 14.0, palette::NEON_CYAN, elapsed);
                            ui.label(
                                RichText::new(format!(
                                    "已写入 SQLite mo_ledger (rowId {rid})，列表与统计已同步刷新"
                                ))
                                .size(12.0)
                                .color(palette::NEON_CYAN),
                            );
                        });
                    });
            } else {
                let code = resp
                    .code
                    .as_deref()
                    .or(resp.sqlite_code.as_deref())
                    .unwrap_or("REJECTED");
                let msg = resp.error.as_deref().unwrap_or("写入已被账本闸门拒绝");
                Frame::NONE
                    .fill(palette::mix_color(palette::BG_INPUT, palette::AMBER, 0.14, 225))
                    .stroke(Stroke::new(1.0_f32, palette::with_alpha(palette::AMBER, 165)))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            render_inline_icon(ui, IconKind::Warn, 14.0, palette::AMBER, elapsed);
                            render_chip_badge(ui, code, palette::SOFT_RED);
                            ui.label(RichText::new(msg).size(12.0).color(palette::AMBER));
                        });
                    });
            }
        } else if let Some(err) = state.ledger_append_error.as_deref() {
            ui.add_space(6.0);
            ui.label(RichText::new(err).size(12.0).color(palette::SOFT_RED));
        }
    });
}

fn render_ledger_items_list(
    ui: &mut Ui,
    state: &PanelsState,
    elapsed: f32,
    trace_row_click: &mut Option<i64>,
) {
    ScrollArea::vertical()
        .id_salt("ledger_items_scroll")
        .auto_shrink([false; 2])
        .show(ui, |ui| {
            if state.ledger_items.is_empty() {
                render_empty_glass_notice(
                    ui,
                    IconKind::InkLedger,
                    if state.ledger_loading {
                        "正在从 SQLite mo_ledger 拉取《墨》记忆流…"
                    } else {
                        "当前筛选条件下暂无《墨》记录，可点击上方「刷新账本」或切换分类筛选。"
                    },
                    palette::AURORA_TEAL,
                    elapsed,
                );
                return;
            }

            for item in &state.ledger_items {
                let ty_col = ledger_type_color(&item.r#type);
                let is_traced = state.ledger_trace_row_id == Some(item.row_id);
                glass_card(
                    ui,
                    Some(if is_traced { palette::NEON_CYAN } else { ty_col }),
                    |ui| {
                        ui.horizontal_wrapped(|ui| {
                            render_chip_badge(ui, &format!("墨:{}", item.row_id), palette::STARLIGHT);
                            let zh = item
                                .label
                                .as_deref()
                                .unwrap_or_else(|| ledger_type_label(&item.r#type));
                            render_chip_badge(ui, &format!("{} {}", item.r#type, zh), ty_col);
                            render_chip_badge(
                                ui,
                                item.source_label(),
                                if item.imported {
                                    palette::ICE_BLUE
                                } else {
                                    palette::NEON_CYAN
                                },
                            );
                            if let Some(t) = item.t.as_deref() {
                                ui.label(RichText::new(t).size(10.5).color(palette::TEXT_MUTED));
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if item.r#ref.as_deref().is_some_and(|s| !s.trim().is_empty()) {
                                    if action_pill_button(
                                        ui,
                                        Some(IconKind::SearchEcho),
                                        "门牌溯源",
                                        palette::AURORA_TEAL,
                                        is_traced,
                                        elapsed,
                                    )
                                    .clicked()
                                    {
                                        *trace_row_click = Some(item.row_id);
                                    }
                                }
                            });
                        });

                        ui.add_space(5.0);
                        ui.label(
                            RichText::new(&item.text)
                                .size(13.0)
                                .color(palette::TEXT_PRIMARY),
                        );

                        if item.r#ref.is_some() || item.feel.is_some() {
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                if let Some(rf) = item.r#ref.as_deref().filter(|s| !s.is_empty()) {
                                    ui.label(
                                        RichText::new(format!("门牌 {rf}"))
                                            .monospace()
                                            .size(11.0)
                                            .color(palette::ICE_BLUE),
                                    );
                                }
                                if let Some(feel) = item.feel.as_deref().filter(|s| !s.is_empty()) {
                                    ui.label(
                                        RichText::new(format!("感受: {feel}"))
                                            .size(11.0)
                                            .color(palette::ROSE_GOLD),
                                    );
                                }
                            });
                        }
                    },
                );
                ui.add_space(7.0);
            }
        });
}

fn render_ledger_trace_drawer(
    ui: &mut Ui,
    state: &PanelsState,
    elapsed: f32,
    close_clicked: &mut bool,
) {
    glass_card(ui, Some(palette::AURORA_TEAL), |ui| {
        ui.horizontal(|ui| {
            render_inline_icon(ui, IconKind::SearchEcho, 15.0, palette::AURORA_TEAL, elapsed);
            ui.label(
                RichText::new("双向门牌溯源详情")
                    .size(14.0)
                    .strong()
                    .color(palette::STARLIGHT),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if action_pill_button(
                    ui,
                    Some(IconKind::Close),
                    "",
                    palette::TEXT_SECONDARY,
                    false,
                    elapsed,
                )
                .clicked()
                {
                    *close_clicked = true;
                }
            });
        });
        ui.add_space(6.0);

        if state.ledger_trace_busy {
            status_beacon(ui, "正在执行门牌双向溯源…", palette::AURORA_TEAL, true, elapsed);
            return;
        }
        if let Some(err) = state.ledger_trace_error.as_deref() {
            ui.label(RichText::new(err).size(12.0).color(palette::SOFT_RED));
            return;
        }
        let Some(tr) = &state.ledger_trace_result else {
            return;
        };

        ScrollArea::vertical()
            .id_salt("ledger_trace_scroll")
            .auto_shrink([false; 2])
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if let Some(rid) = state.ledger_trace_row_id {
                        render_chip_badge(ui, &format!("来源 墨:{rid}"), palette::STARLIGHT);
                    }
                    render_chip_badge(
                        ui,
                        if tr.traced { "溯源命中" } else { "未直接回取" },
                        if tr.traced {
                            palette::NEON_CYAN
                        } else {
                            palette::AMBER
                        },
                    );
                    if let Some(tk) = tr.target_kind.as_deref() {
                        render_chip_badge(ui, tk, palette::VIOLET);
                    }
                    if let Some(ec) = tr.error_code.as_deref() {
                        render_chip_badge(ui, ec, palette::SOFT_RED);
                    }
                });

                if let Some(rf) = tr.r#ref.as_deref().or(tr.ptr.as_deref()) {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(format!("门牌: {rf}"))
                            .monospace()
                            .size(11.5)
                            .color(palette::ICE_BLUE),
                    );
                }

                ui.add_space(8.0);
                if let Some(txt) = tr.best_text() {
                    Frame::NONE
                        .fill(palette::mix_color(
                            palette::BG_INPUT,
                            palette::AURORA_TEAL,
                            0.08,
                            228,
                        ))
                        .stroke(Stroke::new(
                            1.0_f32,
                            palette::with_alpha(palette::AURORA_TEAL, 130),
                        ))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::same(12))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new("溯源一手原文")
                                    .size(11.0)
                                    .strong()
                                    .color(palette::AURORA_TEAL),
                            );
                            ui.add_space(4.0);
                            ui.label(RichText::new(txt).size(12.5).color(palette::STARLIGHT));
                        });
                } else {
                    let msg = tr
                        .reason
                        .as_deref()
                        .or(tr.error.as_deref())
                        .unwrap_or("未能直接回取原文内容");
                    ui.label(RichText::new(msg).size(12.0).color(palette::AMBER));
                }

                if !tr.context_before.is_empty() || !tr.context_after.is_empty() {
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(format!(
                            "附带上下文: 前 {} 条 / 后 {} 条",
                            tr.context_before.len(),
                            tr.context_after.len()
                        ))
                        .size(11.0)
                        .color(palette::TEXT_MUTED),
                    );
                    for n in tr.context_before.iter().chain(tr.context_after.iter()).take(4) {
                        if let Some(s) = n.snippet.as_deref() {
                            ui.label(
                                RichText::new(format!(
                                    "[{}] {}",
                                    n.role.as_deref().unwrap_or("ctx"),
                                    truncate_chars(s, 120)
                                ))
                                .size(11.0)
                                .color(palette::TEXT_SECONDARY),
                            );
                        }
                    }
                }
            });
    });
}

// ── 子页 C：HMM 图脉冲 · Top-1 推送台 ────────────────────────────────────────

fn render_echo_hmm_subtab(ui: &mut Ui, api: &ApiHub, state: &mut PanelsState, elapsed: f32) {
    ScrollArea::vertical()
        .id_salt("echo_hmm_scroll")
        .auto_shrink([false; 2])
        .show(ui, |ui| {
            // 顶部双列：左侧对话观测输入台，右侧实时话题连贯度与脉冲仪
            ui.columns(2, |cols| {
                glass_card(&mut cols[0], Some(palette::VIOLET), |ui| {
                    render_section_title(
                        ui,
                        IconKind::Sparkles,
                        "会话级 HMM 观测输入",
                        palette::VIOLET,
                        elapsed,
                    );
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("会话 ID:").size(11.5).color(palette::TEXT_MUTED));
                        ui.add(
                            egui::TextEdit::singleline(&mut state.hmm_session_id)
                                .hint_text("如 desktop-live")
                                .desired_width(180.0)
                                .margin(Margin::symmetric(8, 5)),
                        );
                    });
                    ui.add_space(6.0);
                    ui.add(
                        egui::TextEdit::multiline(&mut state.hmm_input_text)
                            .hint_text("输入本轮对话或话题文本，喂入 HMM 图脉冲观察临时权重累积与 Top-1 主动推送…")
                            .desired_rows(3)
                            .desired_width(f32::INFINITY)
                            .margin(Margin::symmetric(10, 8)),
                    );
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        let can_obs = !state.hmm_busy && !state.hmm_input_text.trim().is_empty();
                        if action_pill_button(
                            ui,
                            Some(IconKind::Play),
                            if state.hmm_busy {
                                "脉冲扩散中…"
                            } else {
                                "喂入一轮观测"
                            },
                            palette::VIOLET,
                            can_obs,
                            elapsed,
                        )
                        .clicked()
                            && can_obs
                        {
                            state.hmm_busy = true;
                            state.hmm_error = None;
                            let sid = if state.hmm_session_id.trim().is_empty() {
                                "desktop-live".to_string()
                            } else {
                                state.hmm_session_id.trim().to_string()
                            };
                            api.observe_hmm(sid, state.hmm_input_text.trim().to_string());
                        }

                        if action_pill_button(
                            ui,
                            Some(IconKind::RefreshSync),
                            "重置权重",
                            palette::AMBER,
                            false,
                            elapsed,
                        )
                        .clicked()
                            && !state.hmm_busy
                        {
                            let sid = if state.hmm_session_id.trim().is_empty() {
                                "desktop-live".to_string()
                            } else {
                                state.hmm_session_id.trim().to_string()
                            };
                            api.reset_hmm(sid);
                        }

                        if action_pill_button(
                            ui,
                            Some(IconKind::Layers),
                            "同步会话态",
                            palette::ICE_BLUE,
                            false,
                            elapsed,
                        )
                        .clicked()
                        {
                            api.fetch_hmm_state(None);
                        }
                    });
                });

                // 右侧：实时话题连贯度仪表卡
                let obs = state.hmm_last_observe.as_ref();
                let continuity = obs.map(|o| o.continuity).unwrap_or(0.0);
                let shifted = obs.map(|o| o.topic_shifted).unwrap_or(false);
                let cont_col = if shifted {
                    palette::AMBER
                } else if continuity >= 0.4 {
                    palette::NEON_CYAN
                } else {
                    palette::ICE_BLUE
                };
                glass_card(&mut cols[1], Some(cont_col), |ui| {
                    ui.horizontal(|ui| {
                        render_section_title(
                            ui,
                            IconKind::VitalPulse,
                            "话题连贯度与临时权重场",
                            cont_col,
                            elapsed,
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if let Some(o) = obs {
                                status_beacon(
                                    ui,
                                    if o.topic_shifted {
                                        "话题转移·已回收旧场"
                                    } else {
                                        "话题驻留·权重累积"
                                    },
                                    cont_col,
                                    !o.topic_shifted,
                                    elapsed,
                                );
                            }
                        });
                    });
                    ui.add_space(8.0);

                    // 实时话题连贯度进度条
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("实时话题连贯度")
                                .size(11.5)
                                .color(palette::TEXT_SECONDARY),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!("{:.0}%", (continuity * 100.0).clamp(0.0, 100.0)))
                                    .size(14.0)
                                    .strong()
                                    .color(cont_col),
                            );
                        });
                    });
                    ui.add_space(4.0);
                    draw_aurora_progress(ui, continuity as f32, cont_col, 8.0);
                    ui.add_space(8.0);

                    if let Some(o) = obs {
                        ui.horizontal_wrapped(|ui| {
                            render_chip_badge(ui, &format!("轮次 Turn {}", o.turn), palette::ICE_BLUE);
                            render_chip_badge(ui, &format!("纪元 Epoch {}", o.topic_epoch), palette::VIOLET);
                            render_chip_badge(
                                ui,
                                &format!("活跃节点 {}", o.active_node_count),
                                palette::NEON_CYAN,
                            );
                            render_chip_badge(
                                ui,
                                &format!("已回收 {}", o.reclaimed),
                                palette::AMBER,
                            );
                            if let Some(ms) = o.ms {
                                render_chip_badge(ui, &format!("{ms}ms"), palette::TEXT_MUTED);
                            }
                        });
                        if !o.terms.is_empty() {
                            ui.add_space(6.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new("提取词项:").size(11.0).color(palette::TEXT_MUTED),
                                );
                                for t in o.terms.iter().take(8) {
                                    render_chip_badge(ui, t, palette::AURORA_TEAL);
                                }
                            });
                        }
                    } else if let Some(st) = &state.hmm_state {
                        ui.label(
                            RichText::new(format!(
                                "当前内存驻留活跃会话 {} 个（上限 {}）；在左侧喂入 2 轮相关话题即可观察 Top-1 聚焦推送。",
                                st.sessions.len(),
                                st.config
                                    .as_ref()
                                    .and_then(|c| c.min_turns_for_push)
                                    .unwrap_or(2)
                            ))
                            .size(11.5)
                            .color(palette::TEXT_SECONDARY),
                        );
                    } else {
                        ui.label(
                            RichText::new("等待同步 /api/echo/hmm/state 或在左侧喂入观测文本…")
                                .size(11.5)
                                .color(palette::TEXT_MUTED),
                        );
                    }
                });
            });

            if let Some(err) = state.hmm_error.as_deref() {
                ui.add_space(8.0);
                glass_card(ui, Some(palette::SOFT_RED), |ui| {
                    ui.horizontal(|ui| {
                        render_inline_icon(ui, IconKind::Error, 14.0, palette::SOFT_RED, elapsed);
                        ui.label(RichText::new(err).size(12.0).color(palette::SOFT_RED));
                    });
                });
            }

            // ── 高亮微光 Top-1 主动推送主推卡 ───────────────────────────────
            let active_push: Option<HmmPushedItem> = state
                .hmm_last_observe
                .as_ref()
                .and_then(|o| o.pushed.clone())
                .or_else(|| {
                    state
                        .hmm_state
                        .as_ref()
                        .and_then(|s| s.last_pushed.clone())
                });

            if let Some(pushed) = active_push {
                ui.add_space(12.0);
                render_hmm_top1_push_card(ui, api, state, &pushed, elapsed);
            }

            ui.add_space(12.0);

            // ── 下方双栏：Top 候选热度榜 + 活跃 HMM 会话列表 ───────────────
            let push_threshold = state
                .hmm_state
                .as_ref()
                .and_then(|s| s.config.as_ref())
                .and_then(|c| c.push_threshold)
                .unwrap_or(0.72);
            let candidates = state
                .hmm_last_observe
                .as_ref()
                .map(|o| o.top_candidates.clone())
                .filter(|v| !v.is_empty())
                .or_else(|| {
                    state
                        .hmm_state
                        .as_ref()
                        .map(|s| s.hot_nodes.clone())
                })
                .unwrap_or_default();

            let sessions = state
                .hmm_state
                .as_ref()
                .map(|s| s.sessions.clone())
                .unwrap_or_default();

            ui.columns(2, |cols| {
                glass_card(&mut cols[0], Some(palette::ICE_BLUE), |ui| {
                    render_section_title(
                        ui,
                        IconKind::Layers,
                        &format!("Top 候选热度榜（推送阈值 {push_threshold:.2}）"),
                        palette::ICE_BLUE,
                        elapsed,
                    );
                    ui.add_space(8.0);
                    if candidates.is_empty() {
                        ui.label(
                            RichText::new("暂无候选激活节点，连续喂入同话题观测后将展示图扩散热度。")
                                .size(11.5)
                                .color(palette::TEXT_MUTED),
                        );
                    } else {
                        for (idx, c) in candidates.iter().enumerate() {
                            let ratio = (c.ephemeral_weight / push_threshold.max(0.1)).clamp(0.0, 1.0)
                                as f32;
                            let col = if c.ephemeral_weight >= push_threshold {
                                palette::NEON_CYAN
                            } else {
                                palette::ICE_BLUE
                            };
                            ui.horizontal(|ui| {
                                render_chip_badge(ui, &format!("#{}", idx + 1), col);
                                ui.label(
                                    RichText::new(c.ptr.as_deref().unwrap_or(&c.node_id))
                                        .monospace()
                                        .size(11.0)
                                        .color(palette::STARLIGHT),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(
                                        RichText::new(format!(
                                            "w={:.3} · {} 轮",
                                            c.ephemeral_weight, c.turns_accumulated
                                        ))
                                        .size(11.0)
                                        .color(col),
                                    );
                                });
                            });
                            ui.add_space(3.0);
                            draw_aurora_progress(ui, ratio, col, 5.0);
                            ui.add_space(6.0);
                        }
                    }
                });

                glass_card(&mut cols[1], Some(palette::AURORA_TEAL), |ui| {
                    render_section_title(
                        ui,
                        IconKind::FederationMesh,
                        &format!("活跃 HMM 会话态 ({})", sessions.len()),
                        palette::AURORA_TEAL,
                        elapsed,
                    );
                    ui.add_space(8.0);
                    if sessions.is_empty() {
                        ui.label(
                            RichText::new("当前没有驻留中的 HMM 会话，喂入第一轮观测后将自动创建。")
                                .size(11.5)
                                .color(palette::TEXT_MUTED),
                        );
                    } else {
                        for sess in &sessions {
                            let is_cur = sess.session_id == state.hmm_session_id;
                            Frame::NONE
                                .fill(palette::mix_color(
                                    palette::BG_INPUT,
                                    palette::AURORA_TEAL,
                                    if is_cur { 0.12 } else { 0.02 },
                                    210,
                                ))
                                .stroke(Stroke::new(
                                    1.0_f32,
                                    if is_cur {
                                        palette::with_alpha(palette::AURORA_TEAL, 145)
                                    } else {
                                        palette::BORDER_SUBTLE
                                    },
                                ))
                                .corner_radius(CornerRadius::same(10))
                                .inner_margin(Margin::symmetric(10, 7))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(&sess.session_id)
                                                .monospace()
                                                .strong()
                                                .size(12.0)
                                                .color(palette::STARLIGHT),
                                        );
                                        render_chip_badge(
                                            ui,
                                            &format!("T{}", sess.turn),
                                            palette::ICE_BLUE,
                                        );
                                        render_chip_badge(
                                            ui,
                                            &format!("{} 节点", sess.active_node_count),
                                            palette::NEON_CYAN,
                                        );
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                if action_pill_button(
                                                    ui,
                                                    Some(IconKind::ChevronRight),
                                                    if is_cur { "当前" } else { "观察" },
                                                    palette::AURORA_TEAL,
                                                    is_cur,
                                                    elapsed,
                                                )
                                                .clicked()
                                                {
                                                    state.hmm_session_id = sess.session_id.clone();
                                                    api.fetch_hmm_state(Some(
                                                        sess.session_id.clone(),
                                                    ));
                                                }
                                            },
                                        );
                                    });
                                    if let Some(ptr) = sess.last_pushed_ptr.as_deref() {
                                        ui.label(
                                            RichText::new(format!("最近推送: {ptr}"))
                                                .monospace()
                                                .size(10.5)
                                                .color(palette::VIOLET),
                                        );
                                    }
                                });
                            ui.add_space(5.0);
                        }
                    }
                });
            });
        });
}

fn render_hmm_top1_push_card(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut PanelsState,
    pushed: &HmmPushedItem,
    elapsed: f32,
) {
    let pulse = 0.5 + 0.5 * (elapsed * 2.4).sin();
    let glow_accent = palette::mix_color(palette::NEON_CYAN, palette::VIOLET, pulse * 0.45, 255);

    glass_card(ui, Some(glow_accent), |ui| {
        ui.horizontal_wrapped(|ui| {
            render_icon_disc(ui, IconKind::Sparkles, palette::NEON_CYAN, 30.0, elapsed);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.horizontal_wrapped(|ui| {
                    status_beacon(
                        ui,
                        "Top-1 聚焦主动推送触发",
                        palette::NEON_CYAN,
                        true,
                        elapsed,
                    );
                    render_chip_badge(
                        ui,
                        &format!("临时权重 {:.3}", pushed.ephemeral_weight),
                        palette::VIOLET,
                    );
                    render_chip_badge(
                        ui,
                        &format!("连续 {} 轮汇聚", pushed.turns_accumulated),
                        palette::ICE_BLUE,
                    );
                });
                ui.label(
                    RichText::new(format!(
                        "门牌 {} · 节点 {}",
                        pushed.ptr.as_deref().unwrap_or("—"),
                        pushed.node_id
                    ))
                    .monospace()
                    .size(11.5)
                    .color(palette::NEON_CYAN),
                );
            });

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if pushed.acknowledged {
                    status_beacon(ui, "已采纳", palette::NEON_CYAN, false, elapsed);
                } else if action_pill_button(
                    ui,
                    Some(IconKind::Check),
                    if state.hmm_ack_busy {
                        "采纳中…"
                    } else {
                        "显式采纳 (+1)"
                    },
                    palette::NEON_CYAN,
                    true,
                    elapsed,
                )
                .clicked()
                    && !state.hmm_ack_busy
                {
                    state.hmm_ack_busy = true;
                    api.ack_hmm(
                        state.hmm_session_id.clone(),
                        pushed.ptr.clone(),
                        Some(pushed.node_id.clone()),
                        pushed.sid.clone(),
                    );
                }

                if let Some(ptr) = pushed.ptr.as_deref() {
                    if action_pill_button(
                        ui,
                        Some(IconKind::Layers),
                        "展开一手原文",
                        palette::ICE_BLUE,
                        false,
                        elapsed,
                    )
                    .clicked()
                    {
                        state.echo_sub_tab = EchoSubTab::Search;
                        state.open_busy = true;
                        state.open_ptr = Some(ptr.to_string());
                        state.open_error = None;
                        api.open_echo_ptr(ptr.to_string());
                    }
                }
            });
        });

        ui.add_space(10.0);

        // 一手摘要片段高光框
        Frame::NONE
            .fill(palette::mix_color(palette::BG_INPUT, palette::NEON_CYAN, 0.08, 224))
            .stroke(Stroke::new(1.0_f32, palette::with_alpha(palette::NEON_CYAN, 118)))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                let txt = pushed
                    .snippet
                    .as_deref()
                    .unwrap_or("(该图节点暂无摘要片段，可点击右上角展开一手原文)");
                ui.label(RichText::new(txt).size(13.0).color(palette::STARLIGHT));
            });

        // 分步骤可视化推理溯源链时间轴
        if !pushed.reasoning_trace.is_empty() {
            ui.add_space(12.0);
            render_section_title(
                ui,
                IconKind::Layers,
                &format!("推理溯源链 ({} 步图脉冲轨迹)", pushed.reasoning_trace.len()),
                palette::VIOLET,
                elapsed,
            );
            ui.add_space(8.0);
            render_hmm_reasoning_timeline(ui, &pushed.reasoning_trace);
        }
    });
}

fn render_hmm_reasoning_timeline(ui: &mut Ui, steps: &[HmmTraceStep]) {
    for (idx, step) in steps.iter().enumerate() {
        let is_last = idx + 1 == steps.len();
        let col = match step.kind.as_str() {
            "seed" => palette::NEON_CYAN,
            "spread-1hop" => palette::ICE_BLUE,
            _ => palette::VIOLET,
        };
        let kind_zh = match step.kind.as_str() {
            "seed" => "种子激活",
            "spread-1hop" => "一跳扩散",
            "spread-2hop" => "二跳汇聚",
            other => other,
        };

        ui.horizontal_top(|ui| {
            // 左侧矢量发光时间轴节点与连线
            let (axis_r, _) = ui.allocate_exact_size(vec2(24.0, 56.0), Sense::hover());
            let p = ui.painter();
            let node_c = pos2(axis_r.center().x, axis_r.top() + 14.0);
            if idx > 0 {
                p.line_segment(
                    [pos2(node_c.x, axis_r.top()), pos2(node_c.x, node_c.y - 6.0)],
                    Stroke::new(1.5_f32, palette::with_alpha(col, 130)),
                );
            }
            if !is_last {
                p.line_segment(
                    [pos2(node_c.x, node_c.y + 6.0), pos2(node_c.x, axis_r.bottom() + 8.0)],
                    Stroke::new(1.5_f32, palette::with_alpha(palette::ICE_BLUE, 105)),
                );
            }
            p.circle_filled(node_c, 8.0, palette::with_alpha(col, 42));
            p.circle_filled(node_c, 4.2, col);
            p.circle_filled(node_c, 1.8, palette::STARLIGHT);

            // 右侧步骤内容暗玻璃条
            Frame::NONE
                .fill(palette::with_alpha(palette::BG_INPUT, 190))
                .stroke(Stroke::new(1.0_f32, palette::with_alpha(col, 85)))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::symmetric(10, 7))
                .show(ui, |ui| {
                    ui.set_min_width((ui.available_width() - 4.0).max(200.0));
                    ui.horizontal_wrapped(|ui| {
                        render_chip_badge(ui, &format!("步骤 {}", idx + 1), palette::TEXT_SECONDARY);
                        render_chip_badge(ui, &format!("Turn {}", step.turn), palette::ICE_BLUE);
                        render_chip_badge(ui, kind_zh, col);
                        if let Some(d) = step.delta {
                            render_chip_badge(ui, &format!("+{d:.3}"), palette::NEON_CYAN);
                        }
                        if let Some(edge) = step.via_edge.as_deref() {
                            let ew = step
                                .edge_weight
                                .map(|w| format!(" ({w:.2})"))
                                .unwrap_or_default();
                            render_chip_badge(ui, &format!("边 {edge}{ew}"), palette::VIOLET);
                        }
                        if let Some(ptr) = step.ptr.as_deref() {
                            ui.label(
                                RichText::new(ptr)
                                    .monospace()
                                    .size(10.5)
                                    .color(palette::TEXT_SECONDARY),
                            );
                        }
                    });
                    if !step.terms.is_empty() {
                        ui.label(
                            RichText::new(format!("触发词: {}", step.terms.join(" / ")))
                                .size(11.0)
                                .color(palette::AURORA_TEAL),
                        );
                    }
                    if let Some(snip) = step.snippet.as_deref() {
                        ui.label(
                            RichText::new(truncate_chars(snip, 140))
                                .size(11.5)
                                .color(palette::TEXT_PRIMARY),
                        );
                    }
                });
        });
        ui.add_space(4.0);
    }
}

// ════════════════════════════════════════════════════════════════════════════
// ③ 微内核插件工坊 (`Plugins`)
// ════════════════════════════════════════════════════════════════════════════

pub fn render_plugins_panel(ui: &mut Ui, api: &ApiHub, state: &mut PanelsState, elapsed: f32) {
    render_panel_header(
        ui,
        IconKind::PluginCube,
        "微内核插件工坊与时光机",
        "热插拔能力生态、动态工具与路由装配、一键快照回滚",
        palette::VIOLET,
        elapsed,
        |ui| {
            if action_pill_button(
                ui,
                Some(IconKind::RefreshSync),
                "刷新插件",
                palette::ICE_BLUE,
                false,
                elapsed,
            )
            .clicked()
            {
                api.fetch_plugins();
                api.fetch_plugin_snapshots();
            }
            if action_pill_button(
                ui,
                Some(IconKind::Sparkles),
                "拍摄时光机快照",
                palette::AMBER,
                !state.plugin_busy,
                elapsed,
            )
            .clicked()
                && !state.plugin_busy
            {
                state.plugin_busy = true;
                api.create_plugin_snapshot("native-desktop-manual".to_string());
            }
        },
    );
    ui.add_space(10.0);

    if let Some(err) = state.plugins_error.as_deref() {
        glass_card(ui, Some(palette::SOFT_RED), |ui| {
            ui.horizontal(|ui| {
                render_inline_icon(ui, IconKind::Error, 14.0, palette::SOFT_RED, elapsed);
                ui.label(
                    RichText::new(format!("加载插件失败: {err}"))
                        .size(12.0)
                        .color(palette::SOFT_RED),
                );
            });
        });
        ui.add_space(8.0);
    }

    // 顶部 KPI 概览卡（含环形活跃率仪表）
    let (active_cnt, total_cnt, disabled_cnt, faulted_cnt, dyn_tools, dyn_mcp, dyn_routes) =
        match &state.plugins {
            Some(pv) => (
                pv.active,
                pv.total,
                pv.disabled,
                pv.faulted,
                pv.dynamic_tools,
                pv.dynamic_mcp_tools,
                pv.dynamic_routes,
            ),
            None => (0, 0, 0, 0, 0, 0, 0),
        };
    let active_ratio = if total_cnt > 0 {
        active_cnt as f32 / total_cnt as f32
    } else {
        0.0
    };

    ui.columns(4, |cols| {
        glass_card(&mut cols[0], Some(palette::NEON_CYAN), |ui| {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(64.0, 64.0), Sense::hover());
                paint_metric_ring(
                    ui.painter(),
                    r.center(),
                    27.0,
                    active_ratio,
                    palette::NEON_CYAN,
                    4.5,
                    "活跃率",
                    &format!("{active_cnt}/{total_cnt}"),
                );
                ui.vertical(|ui| {
                    ui.label(RichText::new("已装微内核插件").size(11.5).color(palette::TEXT_MUTED));
                    ui.label(
                        RichText::new(format!("{active_cnt} 活跃"))
                            .size(16.0)
                            .strong()
                            .color(palette::NEON_CYAN),
                    );
                    ui.label(
                        RichText::new(format!("停用 {disabled_cnt} · 故障 {faulted_cnt}"))
                            .size(11.0)
                            .color(if faulted_cnt > 0 {
                                palette::SOFT_RED
                            } else {
                                palette::TEXT_SECONDARY
                            }),
                    );
                });
            });
        });
        render_kpi_glass_tile(
            &mut cols[1],
            IconKind::PluginCube,
            "动态装配工具",
            &format!("{dyn_tools}"),
            &format!("MCP 动态工具 {dyn_mcp}"),
            palette::VIOLET,
            elapsed,
        );
        render_kpi_glass_tile(
            &mut cols[2],
            IconKind::FederationMesh,
            "热挂动态路由",
            &format!("{dyn_routes}"),
            "零重启 HTTP 路由槽",
            palette::ICE_BLUE,
            elapsed,
        );
        render_kpi_glass_tile(
            &mut cols[3],
            IconKind::Layers,
            "时光机快照",
            &format!("{}", state.snapshots.len()),
            "任意节点秒级回滚",
            palette::AMBER,
            elapsed,
        );
    });

    ui.add_space(12.0);

    // 主区域：左 62% 插件网格卡片流，右 38% 灵魂时光机快照时间轴
    let total_w = ui.available_width();
    let left_w = (total_w * 0.62).max(360.0);
    let right_w = (total_w - left_w - 14.0).max(240.0);

    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(vec2(left_w, ui.available_height()), Layout::top_down(Align::LEFT), |ui| {
            render_section_title(
                ui,
                IconKind::PluginCube,
                "微内核插件网格",
                palette::VIOLET,
                elapsed,
            );
            ui.add_space(8.0);
            ScrollArea::vertical()
                .id_salt("plugins_grid_scroll")
                .auto_shrink([false; 2])
                .show(ui, |ui| {
                    let Some(pv) = state.plugins.clone() else {
                        render_empty_glass_notice(
                            ui,
                            IconKind::PluginCube,
                            "正在从 GET /api/plugins 加载微内核插件清单…",
                            palette::VIOLET,
                            elapsed,
                        );
                        return;
                    };
                    if pv.plugins.is_empty() {
                        render_empty_glass_notice(
                            ui,
                            IconKind::PluginCube,
                            "当前尚未装载微内核插件。",
                            palette::VIOLET,
                            elapsed,
                        );
                        return;
                    }
                    for pair in pv.plugins.chunks(2) {
                        ui.columns(pair.len(), |cols| {
                            for (i, p) in pair.iter().enumerate() {
                                let st_col = match p.status.as_str() {
                                    "active" => palette::NEON_CYAN,
                                    "faulted" => palette::SOFT_RED,
                                    "disabled" => palette::TEXT_MUTED,
                                    _ => palette::AMBER,
                                };
                                glass_card(&mut cols[i], Some(st_col), |ui| {
                                    ui.set_min_height(148.0);
                                    ui.horizontal(|ui| {
                                        render_icon_disc(
                                            ui,
                                            IconKind::PluginCube,
                                            st_col,
                                            26.0,
                                            elapsed,
                                        );
                                        ui.vertical(|ui| {
                                            ui.spacing_mut().item_spacing.y = 1.0;
                                            ui.label(
                                                RichText::new(&p.name)
                                                    .size(13.5)
                                                    .strong()
                                                    .color(palette::STARLIGHT),
                                            );
                                            ui.label(
                                                RichText::new(format!(
                                                    "{} · v{} · {}",
                                                    p.id, p.version, p.source
                                                ))
                                                .size(10.5)
                                                .color(palette::TEXT_MUTED),
                                            );
                                        });
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            status_beacon(
                                                ui,
                                                &p.status,
                                                st_col,
                                                p.status == "active",
                                                elapsed,
                                            );
                                        });
                                    });

                                    ui.add_space(6.0);
                                    if !p.description.is_empty() {
                                        ui.label(
                                            RichText::new(truncate_chars(&p.description, 88))
                                                .size(11.5)
                                                .color(palette::TEXT_SECONDARY),
                                        );
                                        ui.add_space(5.0);
                                    }

                                    ui.horizontal_wrapped(|ui| {
                                        render_chip_badge(
                                            ui,
                                            &format!("rev {}", p.rev),
                                            palette::VIOLET,
                                        );
                                        render_chip_badge(
                                            ui,
                                            &format!("工具 {}", p.counts.tools),
                                            palette::ICE_BLUE,
                                        );
                                        render_chip_badge(
                                            ui,
                                            &format!("路由 {}", p.counts.routes),
                                            palette::AURORA_TEAL,
                                        );
                                        render_chip_badge(
                                            ui,
                                            &format!("重载 {} 次", p.reload_count),
                                            palette::TEXT_MUTED,
                                        );
                                    });

                                    if let Some(err) = p.last_error.as_deref() {
                                        ui.add_space(4.0);
                                        ui.label(
                                            RichText::new(format!("最近错误: {err}"))
                                                .size(11.0)
                                                .color(palette::SOFT_RED),
                                        );
                                    }

                                    ui.add_space(8.0);
                                    ui.horizontal(|ui| {
                                        if action_pill_button(
                                            ui,
                                            Some(IconKind::RefreshSync),
                                            "热重载",
                                            palette::ICE_BLUE,
                                            false,
                                            elapsed,
                                        )
                                        .clicked()
                                            && !state.plugin_busy
                                        {
                                            state.plugin_busy = true;
                                            api.plugin_action(p.id.clone(), "reload".to_string());
                                        }
                                        if p.enabled {
                                            if action_pill_button(
                                                ui,
                                                Some(IconKind::Close),
                                                "停用",
                                                palette::AMBER,
                                                false,
                                                elapsed,
                                            )
                                            .clicked()
                                                && !state.plugin_busy
                                            {
                                                state.plugin_busy = true;
                                                api.plugin_action(
                                                    p.id.clone(),
                                                    "disable".to_string(),
                                                );
                                            }
                                        } else if action_pill_button(
                                            ui,
                                            Some(IconKind::Play),
                                            "启用",
                                            palette::NEON_CYAN,
                                            true,
                                            elapsed,
                                        )
                                        .clicked()
                                            && !state.plugin_busy
                                        {
                                            state.plugin_busy = true;
                                            api.plugin_action(p.id.clone(), "enable".to_string());
                                        }
                                    });
                                });
                            }
                        });
                        ui.add_space(8.0);
                    }
                });
        });

        ui.add_space(14.0);

        ui.allocate_ui_with_layout(vec2(right_w, ui.available_height()), Layout::top_down(Align::LEFT), |ui| {
            render_section_title(
                ui,
                IconKind::Layers,
                "灵魂时光机快照时间轴",
                palette::AMBER,
                elapsed,
            );
            ui.add_space(8.0);
            ScrollArea::vertical()
                .id_salt("snapshots_timeline_scroll")
                .auto_shrink([false; 2])
                .show(ui, |ui| {
                    if state.snapshots.is_empty() {
                        render_empty_glass_notice(
                            ui,
                            IconKind::Sparkles,
                            "当前尚无时光机快照，点击右上角「拍摄时光机快照」即可建立即时可回滚检查点。",
                            palette::AMBER,
                            elapsed,
                        );
                        return;
                    }
                    let snaps = state.snapshots.clone();
                    for (idx, snap) in snaps.iter().enumerate() {
                        let is_last = idx + 1 == snaps.len();
                        ui.horizontal_top(|ui| {
                            let (ax_r, _) = ui.allocate_exact_size(vec2(20.0, 66.0), Sense::hover());
                            let p = ui.painter();
                            let c = pos2(ax_r.center().x, ax_r.top() + 18.0);
                            if idx > 0 {
                                p.line_segment(
                                    [pos2(c.x, ax_r.top()), pos2(c.x, c.y - 6.0)],
                                    Stroke::new(1.5_f32, palette::with_alpha(palette::AMBER, 130)),
                                );
                            }
                            if !is_last {
                                p.line_segment(
                                    [pos2(c.x, c.y + 6.0), pos2(c.x, ax_r.bottom() + 10.0)],
                                    Stroke::new(1.5_f32, palette::with_alpha(palette::AMBER, 90)),
                                );
                            }
                            p.circle_filled(c, 7.5, palette::with_alpha(palette::AMBER, 44));
                            p.circle_filled(c, 3.8, palette::AMBER);
                            p.circle_filled(c, 1.5, palette::STARLIGHT);

                            ui.vertical(|ui| {
                                glass_card(ui, Some(palette::AMBER), |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(&snap.id)
                                                .monospace()
                                                .strong()
                                                .size(12.0)
                                                .color(palette::AMBER),
                                        );
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                if action_pill_button(
                                                    ui,
                                                    Some(IconKind::RefreshSync),
                                                    "一键回滚",
                                                    palette::AMBER,
                                                    false,
                                                    elapsed,
                                                )
                                                .clicked()
                                                    && !state.plugin_busy
                                                {
                                                    state.plugin_busy = true;
                                                    api.rollback_plugin_snapshot(snap.id.clone());
                                                }
                                            },
                                        );
                                    });
                                    ui.label(
                                        RichText::new(format!(
                                            "原因: {}",
                                            snap.reason.as_deref().unwrap_or("—")
                                        ))
                                        .size(11.5)
                                        .color(palette::TEXT_SECONDARY),
                                    );
                                    ui.label(
                                        RichText::new(format!(
                                            "时间: {} · 插件 {}",
                                            snap.at.as_deref().unwrap_or("—"),
                                            snap.plugin_count
                                                .map(|n| n.to_string())
                                                .unwrap_or_else(|| "—".into())
                                        ))
                                        .size(10.5)
                                        .color(palette::TEXT_MUTED),
                                    );
                                });
                            });
                        });
                        ui.add_space(6.0);
                    }
                });
        });
    });
}

// ════════════════════════════════════════════════════════════════════════════
// ④ 原生 Harness & 双核自愈 (`Dual-Core`)
// ════════════════════════════════════════════════════════════════════════════

pub fn render_dualcore_panel(ui: &mut Ui, api: &ApiHub, state: &mut PanelsState, elapsed: f32) {
    render_panel_header(
        ui,
        IconKind::DualCoreShield,
        "原生 Harness 与双核自愈台",
        "原生 GPU 双核拓扑星轨、完全体 Harness 运行态、Rust DSH Turbo 反代与 PeerWatchdog 看护",
        palette::AMBER,
        elapsed,
        |ui| {
            if action_pill_button(
                ui,
                Some(IconKind::RefreshSync),
                "刷新全部",
                palette::ICE_BLUE,
                false,
                elapsed,
            )
            .clicked()
            {
                api.fetch_harness_status();
                api.fetch_dsh_turbo_status();
                api.fetch_dualcore_status();
            }
            if action_pill_button(
                ui,
                Some(IconKind::DualCoreShield),
                if state.dualcore_probing {
                    "探活中…"
                } else {
                    "一键双核探活"
                },
                palette::NEON_CYAN,
                !state.dualcore_probing,
                elapsed,
            )
            .clicked()
                && !state.dualcore_probing
            {
                state.dualcore_probing = true;
                api.probe_dualcore();
            }
        },
    );
    ui.add_space(10.0);

    ScrollArea::vertical()
        .id_salt("dualcore_panel_scroll")
        .auto_shrink([false; 2])
        .show(ui, |ui| {
            // ── 顶部：原生 GPU 矢量「AgentSoul Core 双轨 DSH Turbo 拓扑星轨图」 ──
            glass_card(ui, Some(palette::ICE_BLUE), |ui| {
                ui.horizontal(|ui| {
                    render_section_title(
                        ui,
                        IconKind::Galaxy,
                        "双核拓扑星轨 (AgentSoul Core / DSH Turbo & PeerWatchdog)",
                        palette::ICE_BLUE,
                        elapsed,
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let turbo_on = state
                            .dsh_turbo
                            .as_ref()
                            .map(|d| d.running)
                            .unwrap_or(false);
                        status_beacon(
                            ui,
                            if turbo_on {
                                "双轨加速在线"
                            } else {
                                "守护监听待命"
                            },
                            if turbo_on {
                                palette::NEON_CYAN
                            } else {
                                palette::AMBER
                            },
                            turbo_on,
                            elapsed,
                        );
                    });
                });
                ui.add_space(8.0);
                paint_dualcore_topology_canvas(
                    ui,
                    state.harness_status.as_ref(),
                    state.dsh_turbo.as_ref(),
                    state.dualcore.as_ref(),
                    elapsed,
                );
            });

            ui.add_space(12.0);

            // ── 下方左右双列高定玻璃卡 ─────────────────────────────────────
            ui.columns(2, |cols| {
                // 左栏：原生 Harness 完全体运行态 + DSH Turbo 控制卡
                glass_card(&mut cols[0], Some(palette::ICE_BLUE), |ui| {
                    render_section_title(
                        ui,
                        IconKind::Sparkles,
                        "原生 Harness 完全体运行态",
                        palette::ICE_BLUE,
                        elapsed,
                    );
                    ui.add_space(8.0);
                    if let Some(hs) = &state.harness_status {
                        ui.horizontal_wrapped(|ui| {
                            render_chip_badge(
                                ui,
                                &format!("活跃回合 {}", hs.active_count),
                                if hs.active_count > 0 {
                                    palette::NEON_CYAN
                                } else {
                                    palette::ICE_BLUE
                                },
                            );
                            render_chip_badge(
                                ui,
                                &format!("内建工具 {}", hs.tool_count),
                                palette::VIOLET,
                            );
                            if let Some(sub) = &hs.subtasks {
                                render_chip_badge(
                                    ui,
                                    &format!(
                                        "子任务 运行 {} / 完成 {} / 总 {}",
                                        sub.running, sub.done, sub.total
                                    ),
                                    palette::AURORA_TEAL,
                                );
                            }
                            if let Some(hub) = &hs.mcp_hub {
                                render_chip_badge(
                                    ui,
                                    &format!(
                                        "MCP Hub {}/{} ({} 工具)",
                                        hub.connected, hub.total, hub.total_tools
                                    ),
                                    palette::AMBER,
                                );
                            }
                        });

                        if let Some(st) = &hs.stats {
                            ui.add_space(8.0);
                            ui.columns(3, |s_cols| {
                                render_mini_stat(&mut s_cols[0], "累计回合", &st.total_turns.to_string(), palette::STARLIGHT);
                                render_mini_stat(&mut s_cols[1], "Steer 纠偏", &st.total_steers.to_string(), palette::ICE_BLUE);
                                render_mini_stat(
                                    &mut s_cols[2],
                                    "中止 / 失败",
                                    &format!("{} / {}", st.aborted_turns, st.failed_turns),
                                    if st.failed_turns > 0 {
                                        palette::SOFT_RED
                                    } else {
                                        palette::NEON_CYAN
                                    },
                                );
                            });
                        }

                        if !hs.active_turns.is_empty() {
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new(format!("当前活跃执行流 ({} 条)", hs.active_turns.len()))
                                    .size(11.0)
                                    .color(palette::TEXT_MUTED),
                            );
                        }
                    } else {
                        ui.label(
                            RichText::new("正在同步 /api/harness/status 运行态…")
                                .size(11.5)
                                .color(palette::TEXT_MUTED),
                        );
                    }
                });

                cols[0].add_space(10.0);

                // 左下：Rust DSH Turbo 极速反代卡
                let turbo_running = state
                    .dsh_turbo
                    .as_ref()
                    .map(|d| d.running)
                    .unwrap_or(false);
                glass_card(
                    &mut cols[0],
                    Some(if turbo_running {
                        palette::NEON_CYAN
                    } else {
                        palette::AMBER
                    }),
                    |ui| {
                        ui.horizontal(|ui| {
                            render_section_title(
                                ui,
                                IconKind::Layers,
                                "Rust DSH Turbo 极速反代",
                                palette::NEON_CYAN,
                                elapsed,
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                status_beacon(
                                    ui,
                                    if turbo_running { "运行中" } else { "已停止" },
                                    if turbo_running {
                                        palette::NEON_CYAN
                                    } else {
                                        palette::TEXT_MUTED
                                    },
                                    turbo_running,
                                    elapsed,
                                );
                            });
                        });
                        ui.add_space(8.0);

                        if let Some(dt) = &state.dsh_turbo {
                            let hit_ratio = if dt.proxied_requests > 0 {
                                (dt.cache_hits as f32 / dt.proxied_requests as f32).clamp(0.0, 1.0)
                            } else {
                                0.0
                            };
                            ui.horizontal(|ui| {
                                let (ring_r, _) =
                                    ui.allocate_exact_size(vec2(72.0, 72.0), Sense::hover());
                                paint_metric_ring(
                                    ui.painter(),
                                    ring_r.center(),
                                    30.0,
                                    hit_ratio,
                                    palette::NEON_CYAN,
                                    4.5,
                                    "命中率",
                                    &format!("{}%", (hit_ratio * 100.0).round() as u32),
                                );
                                ui.add_space(8.0);
                                ui.vertical(|ui| {
                                    ui.label(
                                        RichText::new(format!(
                                            "Kernel 就绪: {} · 监听 :{} · 上游 {}",
                                            if dt.kernel_ready { "是" } else { "否" },
                                            if dt.listen_port > 0 {
                                                dt.listen_port.to_string()
                                            } else {
                                                "未监听".to_string()
                                            },
                                            dt.upstream_url
                                                .as_deref()
                                                .filter(|s| !s.is_empty())
                                                .unwrap_or("—")
                                        ))
                                        .size(11.5)
                                        .color(palette::TEXT_PRIMARY),
                                    );
                                    ui.label(
                                        RichText::new(format!(
                                            "代理请求 {} · 缓存命中 {} · 条目 {} ({:.1} KB) · 冷启兜底 {}",
                                            dt.proxied_requests,
                                            dt.cache_hits,
                                            dt.cache_entries,
                                            dt.cache_bytes as f64 / 1024.0,
                                            dt.cold_start_served
                                        ))
                                        .size(11.0)
                                        .color(palette::TEXT_SECONDARY),
                                    );
                                    if let Some(note) = dt.note.as_deref() {
                                        ui.label(
                                            RichText::new(note).size(11.0).color(palette::AMBER),
                                        );
                                    }
                                });
                            });
                        } else {
                            ui.label(
                                RichText::new("正在同步 /api/dsh-turbo/status…")
                                    .size(11.5)
                                    .color(palette::TEXT_MUTED),
                            );
                        }

                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("监听端口:").size(11.5).color(palette::TEXT_MUTED),
                            );
                            ui.add(
                                egui::DragValue::new(&mut state.turbo_listen_port)
                                    .range(1024..=65535),
                            );
                            ui.add_space(8.0);
                            ui.label(
                                RichText::new("上游端口:").size(11.5).color(palette::TEXT_MUTED),
                            );
                            ui.add(
                                egui::DragValue::new(&mut state.turbo_upstream_port)
                                    .range(1024..=65535),
                            );
                        });
                        ui.add_space(8.0);
                        ui.horizontal_wrapped(|ui| {
                            if action_pill_button(
                                ui,
                                Some(IconKind::Play),
                                "启动 Turbo",
                                palette::NEON_CYAN,
                                !turbo_running,
                                elapsed,
                            )
                            .clicked()
                            {
                                api.dsh_turbo_action(
                                    "start",
                                    state.turbo_listen_port,
                                    state.turbo_upstream_port,
                                );
                            }
                            if action_pill_button(
                                ui,
                                Some(IconKind::Close),
                                "停止 Turbo",
                                palette::SOFT_RED,
                                false,
                                elapsed,
                            )
                            .clicked()
                            {
                                api.dsh_turbo_action(
                                    "stop",
                                    state.turbo_listen_port,
                                    state.turbo_upstream_port,
                                );
                            }
                            if action_pill_button(
                                ui,
                                Some(IconKind::RefreshSync),
                                "清空缓存",
                                palette::AMBER,
                                false,
                                elapsed,
                            )
                            .clicked()
                            {
                                api.dsh_turbo_action(
                                    "purge",
                                    state.turbo_listen_port,
                                    state.turbo_upstream_port,
                                );
                            }
                        });
                    },
                );

                // 右栏：PeerWatchdog 双核互备自愈看护卡
                glass_card(&mut cols[1], Some(palette::VIOLET), |ui| {
                    ui.horizontal(|ui| {
                        render_section_title(
                            ui,
                            IconKind::DualCoreShield,
                            "双核互备自愈看护 (PeerWatchdog)",
                            palette::VIOLET,
                            elapsed,
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if let Some(pol) = state
                                .dualcore
                                .as_ref()
                                .and_then(|d| d.host_mutation_policy.as_deref())
                            {
                                render_chip_badge(ui, pol, palette::VIOLET);
                            }
                        });
                    });
                    ui.add_space(8.0);

                    if let Some(err) = state.dualcore_error.as_deref() {
                        ui.label(
                            RichText::new(format!("读取失败: {err}"))
                                .size(12.0)
                                .color(palette::SOFT_RED),
                        );
                    }

                    if let Some(dc) = &state.dualcore {
                        let peers = dc.peer_list();
                        if peers.is_empty() {
                            ui.label(
                                RichText::new("当前暂无受监控对端节点。")
                                    .size(11.5)
                                    .color(palette::TEXT_MUTED),
                            );
                        } else {
                            for p in peers {
                                let col = match p.state.as_str() {
                                    "healthy" => palette::NEON_CYAN,
                                    "degraded" => palette::AMBER,
                                    "healing" => palette::ICE_BLUE,
                                    "circuit-open" => palette::SOFT_RED,
                                    _ => palette::TEXT_MUTED,
                                };
                                Frame::NONE
                                    .fill(palette::mix_color(palette::BG_INPUT, col, 0.06, 215))
                                    .stroke(Stroke::new(1.0_f32, palette::with_alpha(col, 118)))
                                    .corner_radius(CornerRadius::same(12))
                                    .inner_margin(Margin::same(11))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(format!("{} ({})", p.name, p.id))
                                                    .size(13.0)
                                                    .strong()
                                                    .color(palette::STARLIGHT),
                                            );
                                            status_beacon(
                                                ui,
                                                &p.state,
                                                col,
                                                p.state == "healthy",
                                                elapsed,
                                            );
                                            if p.rescue_needed {
                                                render_chip_badge(
                                                    ui,
                                                    "熔断需人工救援",
                                                    palette::SOFT_RED,
                                                );
                                            }
                                        });
                                        ui.add_space(6.0);
                                        let fail_frac = if p.fail_threshold > 0 {
                                            (p.consecutive_failures as f32
                                                / p.fail_threshold as f32)
                                                .clamp(0.0, 1.0)
                                        } else {
                                            0.0
                                        };
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(format!(
                                                    "连续失败 {}/{} · 熔断窗口拉回 {}/{}",
                                                    p.consecutive_failures,
                                                    p.fail_threshold,
                                                    p.heals_in_window,
                                                    p.max_heals_in_window
                                                ))
                                                .size(11.0)
                                                .color(palette::TEXT_SECONDARY),
                                            );
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    ui.label(
                                                        RichText::new(
                                                            p.last_latency_ms
                                                                .map(|m| format!("{m}ms"))
                                                                .unwrap_or_else(|| "无读数".into()),
                                                        )
                                                        .size(11.5)
                                                        .strong()
                                                        .color(col),
                                                    );
                                                },
                                            );
                                        });
                                        ui.add_space(3.0);
                                        draw_aurora_progress(ui, fail_frac, col, 5.0);
                                        ui.add_space(5.0);
                                        ui.label(
                                            RichText::new(format!(
                                                "总探活 {} · 总失败 {} · 自动拉回 {} · WS 通道 {}",
                                                p.total_probes,
                                                p.total_failures,
                                                if p.auto_heal { "开" } else { "只读提案" },
                                                match p.last_ws_connected {
                                                    Some(true) => "在线",
                                                    Some(false) => "未连",
                                                    None => "未知",
                                                }
                                            ))
                                            .size(10.5)
                                            .color(palette::TEXT_MUTED),
                                        );
                                        if let Some(err) = p.last_error.as_deref() {
                                            ui.label(
                                                RichText::new(format!("最近探测: {err}"))
                                                    .size(11.0)
                                                    .color(palette::AMBER),
                                            );
                                        }
                                    });
                                ui.add_space(7.0);
                            }
                        }

                        if !dc.recent_incidents.is_empty() {
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(format!(
                                    "最近看护事件 ({} 条)",
                                    dc.recent_incidents.len()
                                ))
                                .size(11.0)
                                .strong()
                                .color(palette::TEXT_MUTED),
                            );
                        }
                    } else {
                        ui.label(
                            RichText::new("正在同步双核自愈看护状态…")
                                .size(11.5)
                                .color(palette::TEXT_MUTED),
                        );
                    }
                });
            });
        });
}

/// 原生 GPU 矢量「AgentSoul Core 双轨 DSH Turbo 拓扑星轨图」
fn paint_dualcore_topology_canvas(
    ui: &mut Ui,
    harness: Option<&HarnessStatusResponse>,
    turbo: Option<&DshTurboStatusResponse>,
    dualcore: Option<&DualCoreStatusResponse>,
    elapsed: f32,
) {
    let desired = vec2(ui.available_width().max(460.0), 184.0);
    let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());
    let p = ui.painter_at(rect);

    // 深空暗玻璃底板 + 细微网格星尘
    paint_glass_panel(
        &p,
        rect,
        14.0,
        palette::BG_DEEP,
        palette::ICE_BLUE,
        true,
    );
    paint_starfield_dots(&p, rect, 28, elapsed);

    let left_c = pos2(rect.left() + rect.width() * 0.21, rect.center().y);
    let right_c = pos2(rect.right() - rect.width() * 0.21, rect.center().y);

    let peers = dualcore.map(|d| d.peer_list()).unwrap_or_default();
    let dsh_peer = peers.first();
    let dsh_state = dsh_peer.map(|x| x.state.as_str()).unwrap_or("standby");
    let right_col = match dsh_state {
        "healthy" => palette::NEON_CYAN,
        "degraded" => palette::AMBER,
        "circuit-open" => palette::SOFT_RED,
        _ => {
            if turbo.map(|t| t.running).unwrap_or(false) {
                palette::ICE_BLUE
            } else {
                palette::VIOLET
            }
        }
    };
    let left_col = palette::NEON_CYAN;

    // ── 中间双轨动态弧线与流动光珠 ─────────────────────────────────────────
    let top_ctrl = pos2(rect.center().x, rect.center().y - 44.0);
    let bot_ctrl = pos2(rect.center().x, rect.center().y + 44.0);
    let start_top = left_c + vec2(34.0, -10.0);
    let end_top = right_c + vec2(-34.0, -10.0);
    let start_bot = right_c + vec2(-34.0, 10.0);
    let end_bot = left_c + vec2(34.0, 10.0);

    let top_pts = quad_bezier_points(start_top, top_ctrl, end_top, 32);
    let bot_pts = quad_bezier_points(start_bot, bot_ctrl, end_bot, 32);

    // 柔光外轨 + 主轨线
    p.add(Shape::line(
        top_pts.clone(),
        Stroke::new(4.5_f32, palette::with_alpha(palette::ICE_BLUE, 28)),
    ));
    p.add(Shape::line(
        top_pts,
        Stroke::new(1.6_f32, palette::with_alpha(palette::ICE_BLUE, 175)),
    ));
    p.add(Shape::line(
        bot_pts.clone(),
        Stroke::new(4.5_f32, palette::with_alpha(right_col, 28)),
    ));
    p.add(Shape::line(
        bot_pts,
        Stroke::new(1.6_f32, palette::with_alpha(right_col, 175)),
    ));

    // 沿双轨定向流动的 3 颗发光脉冲粒子
    for i in 0..3 {
        let phase = (elapsed * 0.42 + i as f32 / 3.0) % 1.0;
        let pt_top = quad_bezier_eval(start_top, top_ctrl, end_top, phase);
        p.circle_filled(pt_top, 6.2, palette::with_alpha(palette::ICE_BLUE, 54));
        p.circle_filled(pt_top, 2.8, palette::STARLIGHT);

        let pt_bot = quad_bezier_eval(start_bot, bot_ctrl, end_bot, (phase + 0.18) % 1.0);
        p.circle_filled(pt_bot, 6.2, palette::with_alpha(right_col, 54));
        p.circle_filled(pt_bot, 2.8, palette::STARLIGHT);
    }

    // 中央轨道状态标注胶囊
    let lat_txt = dsh_peer
        .and_then(|x| x.last_latency_ms)
        .map(|m| format!("探活心跳 · {m}ms"))
        .unwrap_or_else(|| "探活心跳 · 监听中".to_string());
    let policy_txt = dualcore
        .and_then(|d| d.host_mutation_policy.as_deref())
        .unwrap_or("PeerWatchdog 自愈通道");
    paint_canvas_pill(
        &p,
        pos2(rect.center().x, rect.center().y - 34.0),
        &lat_txt,
        palette::ICE_BLUE,
    );
    paint_canvas_pill(
        &p,
        pos2(rect.center().x, rect.center().y + 34.0),
        policy_txt,
        right_col,
    );

    // ── 左侧发光星核：AgentSoul Core ────────────────────────────────────────
    paint_glow_core_orb(&p, left_c, 31.0, left_col, elapsed, 0.0);
    paint_icon(&p, left_c, 22.0, IconKind::BrandOrb, palette::STARLIGHT, elapsed);
    p.text(
        left_c + vec2(0.0, 44.0),
        Align2::CENTER_TOP,
        "AgentSoul Core",
        FontId::proportional(12.5),
        palette::STARLIGHT,
    );
    let left_sub = match harness {
        Some(h) => format!("活跃 {} · 工具 {}", h.active_count, h.tool_count),
        None => "主核运行中".to_string(),
    };
    p.text(
        left_c + vec2(0.0, 61.0),
        Align2::CENTER_TOP,
        left_sub,
        FontId::proportional(10.5),
        palette::TEXT_SECONDARY,
    );

    // ── 右侧发光星核：DSH Turbo & Host ──────────────────────────────────────
    paint_glow_core_orb(&p, right_c, 31.0, right_col, elapsed, 1.8);
    paint_icon(
        &p,
        right_c,
        21.0,
        IconKind::DualCoreShield,
        palette::STARLIGHT,
        elapsed,
    );
    p.text(
        right_c + vec2(0.0, 44.0),
        Align2::CENTER_TOP,
        "DSH Turbo & Host",
        FontId::proportional(12.5),
        palette::STARLIGHT,
    );
    let right_sub = match turbo {
        Some(t) if t.running => format!("端口 :{} · 命中 {}", t.listen_port, t.cache_hits),
        _ => format!("看护态: {dsh_state}"),
    };
    p.text(
        right_c + vec2(0.0, 61.0),
        Align2::CENTER_TOP,
        right_sub,
        FontId::proportional(10.5),
        palette::TEXT_SECONDARY,
    );

    ui.ctx().request_repaint();
}

// ════════════════════════════════════════════════════════════════════════════
// ⑤ 跨平台联邦星图 (`Federation`)
// ════════════════════════════════════════════════════════════════════════════

pub fn render_federation_panel(ui: &mut Ui, api: &ApiHub, state: &mut PanelsState, elapsed: f32) {
    let online_peers = state
        .fed_peers
        .iter()
        .filter(|p| p.status == "online")
        .count();

    render_panel_header(
        ui,
        IconKind::FederationMesh,
        "跨平台联邦星图",
        "多平台联邦星际节点连线画布、实时状态矩阵与跨端协作消息派发",
        palette::ROSE_GOLD,
        elapsed,
        |ui| {
            status_beacon(
                ui,
                &format!("{} 在线 / {} 节点", online_peers, state.fed_peers.len()),
                if online_peers > 0 {
                    palette::NEON_CYAN
                } else {
                    palette::VIOLET
                },
                online_peers > 0,
                elapsed,
            );
            if action_pill_button(
                ui,
                Some(IconKind::RefreshSync),
                "刷新星图",
                palette::ICE_BLUE,
                false,
                elapsed,
            )
            .clicked()
            {
                api.fetch_federation_peers();
                api.fetch_federation_messages();
                api.fetch_federation_inbox(state.fed_inbox_peer.clone());
            }
        },
    );
    ui.add_space(10.0);

    if let Some(err) = state.fed_error.as_deref() {
        glass_card(ui, Some(palette::SOFT_RED), |ui| {
            ui.horizontal(|ui| {
                render_inline_icon(ui, IconKind::Error, 14.0, palette::SOFT_RED, elapsed);
                ui.label(
                    RichText::new(format!("联邦接口异常: {err}"))
                        .size(12.0)
                        .color(palette::SOFT_RED),
                );
            });
        });
        ui.add_space(8.0);
    }

    ScrollArea::vertical()
        .id_salt("federation_panel_scroll")
        .auto_shrink([false; 2])
        .show(ui, |ui| {
            // ── 顶部全宽原生 GPU 矢量「多平台联邦星际节点连线画布」 ────────
            glass_card(ui, Some(palette::VIOLET), |ui| {
                ui.horizontal(|ui| {
                    render_section_title(
                        ui,
                        IconKind::Galaxy,
                        "多平台联邦星际节点拓扑（点击任意节点切换目标与信箱）",
                        palette::VIOLET,
                        elapsed,
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        render_chip_badge(
                            ui,
                            &format!("当前目标: {}", state.fed_target),
                            palette::NEON_CYAN,
                        );
                    });
                });
                ui.add_space(8.0);
                if let Some(peer_id) = draw_federation_star_map(
                    ui,
                    &state.fed_peers,
                    &state.fed_target,
                    elapsed,
                ) {
                    state.fed_target = peer_id.clone();
                    state.fed_inbox_peer = peer_id.clone();
                    api.fetch_federation_inbox(peer_id);
                }
            });

            ui.add_space(12.0);

            // ── 下方左右双栏：左 = 节点状态卡片列表，右 = 派发台 + 实时收件箱 ──
            let total_w = ui.available_width();
            let left_w = (total_w * 0.42).max(290.0);
            let right_w = (total_w - left_w - 14.0).max(320.0);

            ui.horizontal_top(|ui| {
                // 左栏：联邦节点矩阵卡片列表
                ui.allocate_ui_with_layout(vec2(left_w, 520.0), Layout::top_down(Align::LEFT), |ui| {
                    render_section_title(
                        ui,
                        IconKind::FederationMesh,
                        "联邦节点矩阵",
                        palette::ROSE_GOLD,
                        elapsed,
                    );
                    ui.add_space(8.0);

                    let defaults = [
                        ("dsh", "DSH", "ws-push"),
                        ("antigravity", "Antigravity", "mcp-inbox"),
                        ("claude-code", "Claude Code", "mcp-inbox"),
                        ("codex", "Codex", "mcp-inbox"),
                        ("zcode", "ZCode", "mcp-inbox"),
                        ("aurabot", "Aurabot", "builtin"),
                    ];
                    let mut clicked_peer: Option<String> = None;

                    for (id, fallback_label, fallback_tr) in defaults {
                        let peer = state
                            .fed_peers
                            .iter()
                            .find(|x| x.id == id || x.platform == id);
                        let status = peer.map(|x| x.status.as_str()).unwrap_or("offline");
                        let label = peer
                            .map(|x| x.label.as_str())
                            .filter(|s| !s.is_empty())
                            .unwrap_or(fallback_label);
                        let transport = peer
                            .map(|x| x.transport.as_str())
                            .filter(|s| !s.is_empty())
                            .unwrap_or(fallback_tr);
                        let unread = peer.map(|x| x.unread_count).unwrap_or(0);
                        let is_sel = state.fed_target == id;
                        let col = match status {
                            "online" => palette::NEON_CYAN,
                            "standby" => palette::ICE_BLUE,
                            _ => palette::TEXT_MUTED,
                        };

                        glass_card(
                            ui,
                            Some(if is_sel { palette::ROSE_GOLD } else { col }),
                            |ui| {
                                ui.horizontal(|ui| {
                                    ui.vertical(|ui| {
                                        ui.spacing_mut().item_spacing.y = 2.0;
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(label)
                                                    .size(13.0)
                                                    .strong()
                                                    .color(palette::STARLIGHT),
                                            );
                                            render_chip_badge(ui, transport, palette::VIOLET);
                                            if unread > 0 {
                                                render_chip_badge(
                                                    ui,
                                                    &format!("未读 {unread}"),
                                                    palette::AMBER,
                                                );
                                            }
                                        });
                                        ui.label(
                                            RichText::new(format!(
                                                "ID: {id} · 最近活跃 {}",
                                                peer.and_then(|x| x.last_seen_at.as_deref())
                                                    .unwrap_or("—")
                                            ))
                                            .size(10.5)
                                            .color(palette::TEXT_MUTED),
                                        );
                                    });
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if action_pill_button(
                                            ui,
                                            Some(IconKind::ChevronRight),
                                            if is_sel { "已选中" } else { "选定" },
                                            col,
                                            is_sel,
                                            elapsed,
                                        )
                                        .clicked()
                                        {
                                            clicked_peer = Some(id.to_string());
                                        }
                                        status_beacon(
                                            ui,
                                            match status {
                                                "online" => "在线",
                                                "standby" => "待命",
                                                _ => "离线",
                                            },
                                            col,
                                            status == "online",
                                            elapsed,
                                        );
                                    });
                                });
                            },
                        );
                        ui.add_space(6.0);
                    }

                    if let Some(pid) = clicked_peer {
                        state.fed_target = pid.clone();
                        state.fed_inbox_peer = pid.clone();
                        api.fetch_federation_inbox(pid);
                    }
                });

                ui.add_space(14.0);

                // 右栏：跨平台消息派发台 + 实时收件箱
                ui.allocate_ui_with_layout(vec2(right_w, 520.0), Layout::top_down(Align::LEFT), |ui| {
                    // 派发台
                    glass_card(ui, Some(palette::NEON_CYAN), |ui| {
                        render_section_title(
                            ui,
                            IconKind::Butterfly,
                            "跨平台消息派发台 (POST /api/federation/send)",
                            palette::NEON_CYAN,
                            elapsed,
                        );
                        ui.add_space(8.0);

                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new("目标:").size(11.5).color(palette::TEXT_MUTED));
                            for t in [
                                "dsh",
                                "antigravity",
                                "claude-code",
                                "codex",
                                "zcode",
                                "broadcast",
                            ] {
                                let act = state.fed_target == t;
                                if filter_chip(ui, t, None, act, palette::NEON_CYAN, elapsed)
                                    .clicked()
                                {
                                    state.fed_target = t.to_string();
                                }
                            }
                        });
                        ui.add_space(5.0);

                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new("类型:").size(11.5).color(palette::TEXT_MUTED));
                            for k in ["message", "task", "handoff", "event"] {
                                let act = state.fed_kind == k;
                                if filter_chip(ui, k, None, act, palette::ICE_BLUE, elapsed)
                                    .clicked()
                                {
                                    state.fed_kind = k.to_string();
                                }
                            }
                            ui.add_space(8.0);
                            ui.label(RichText::new("优先级:").size(11.5).color(palette::TEXT_MUTED));
                            for pr in ["normal", "high", "urgent"] {
                                let act = state.fed_priority == pr;
                                let c = match pr {
                                    "urgent" => palette::SOFT_RED,
                                    "high" => palette::AMBER,
                                    _ => palette::VIOLET,
                                };
                                if filter_chip(ui, pr, None, act, c, elapsed).clicked() {
                                    state.fed_priority = pr.to_string();
                                }
                            }
                        });

                        ui.add_space(8.0);
                        ui.add(
                            egui::TextEdit::singleline(&mut state.fed_title)
                                .hint_text("消息标题 (title)…")
                                .desired_width(f32::INFINITY)
                                .margin(Margin::symmetric(10, 7)),
                        );
                        ui.add_space(5.0);
                        ui.add(
                            egui::TextEdit::multiline(&mut state.fed_body)
                                .hint_text("消息正文 (body)，支持任务派发、交接或协作通知（自动通过宪章脱敏闸）…")
                                .desired_rows(3)
                                .desired_width(f32::INFINITY)
                                .margin(Margin::symmetric(10, 8)),
                        );
                        ui.add_space(8.0);

                        ui.horizontal(|ui| {
                            let can_send = !state.fed_sending
                                && (!state.fed_title.trim().is_empty()
                                    || !state.fed_body.trim().is_empty());
                            if action_pill_button(
                                ui,
                                Some(IconKind::Butterfly),
                                if state.fed_sending {
                                    "投递中…"
                                } else {
                                    "发送跨平台消息"
                                },
                                palette::NEON_CYAN,
                                can_send,
                                elapsed,
                            )
                            .clicked()
                                && can_send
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
                        });
                    });

                    ui.add_space(10.0);

                    // 实时收件箱与消息流
                    glass_card(ui, Some(palette::ICE_BLUE), |ui| {
                        ui.horizontal_wrapped(|ui| {
                            render_section_title(
                                ui,
                                IconKind::Layers,
                                "实时收件箱与联邦消息流",
                                palette::ICE_BLUE,
                                elapsed,
                            );
                            ui.add_space(8.0);
                            if filter_chip(
                                ui,
                                "全网消息",
                                Some(state.fed_messages.len() as u64),
                                !state.fed_show_inbox_only,
                                palette::ICE_BLUE,
                                elapsed,
                            )
                            .clicked()
                            {
                                state.fed_show_inbox_only = false;
                                api.fetch_federation_messages();
                            }
                            if filter_chip(
                                ui,
                                &format!("{} 节点信箱", state.fed_inbox_peer),
                                Some(state.fed_inbox.len() as u64),
                                state.fed_show_inbox_only,
                                palette::VIOLET,
                                elapsed,
                            )
                            .clicked()
                            {
                                state.fed_show_inbox_only = true;
                                api.fetch_federation_inbox(state.fed_inbox_peer.clone());
                            }
                        });
                        ui.add_space(8.0);

                        let list = if state.fed_show_inbox_only {
                            &state.fed_inbox
                        } else {
                            &state.fed_messages
                        };

                        ScrollArea::vertical()
                            .id_salt("fed_inbox_stream_scroll")
                            .max_height(260.0)
                            .auto_shrink([false; 2])
                            .show(ui, |ui| {
                                if list.is_empty() {
                                    ui.label(
                                        RichText::new("当前视图暂无跨平台消息，可在上方直接派发测试。")
                                            .size(11.5)
                                            .color(palette::TEXT_MUTED),
                                    );
                                } else {
                                    for m in list.iter().rev() {
                                        let st_col = if m.status.contains("ws") {
                                            palette::NEON_CYAN
                                        } else {
                                            palette::ICE_BLUE
                                        };
                                        Frame::NONE
                                            .fill(palette::with_alpha(palette::BG_INPUT, 195))
                                            .stroke(Stroke::new(1.0_f32, palette::BORDER_SUBTLE))
                                            .corner_radius(CornerRadius::same(10))
                                            .inner_margin(Margin::symmetric(10, 8))
                                            .show(ui, |ui| {
                                                ui.horizontal_wrapped(|ui| {
                                                    render_chip_badge(
                                                        ui,
                                                        &m.from_peer,
                                                        palette::VIOLET,
                                                    );
                                                    render_inline_icon(
                                                        ui,
                                                        IconKind::ChevronRight,
                                                        11.0,
                                                        palette::TEXT_MUTED,
                                                        elapsed,
                                                    );
                                                    render_chip_badge(
                                                        ui,
                                                        &m.to_peer,
                                                        palette::NEON_CYAN,
                                                    );
                                                    render_chip_badge(
                                                        ui,
                                                        &m.kind,
                                                        palette::ICE_BLUE,
                                                    );
                                                    render_chip_badge(ui, &m.status, st_col);
                                                    ui.label(
                                                        RichText::new(&m.created_at)
                                                            .size(10.0)
                                                            .color(palette::TEXT_MUTED),
                                                    );
                                                });
                                                if !m.title.is_empty() {
                                                    ui.add_space(3.0);
                                                    ui.label(
                                                        RichText::new(&m.title)
                                                            .strong()
                                                            .size(12.5)
                                                            .color(palette::STARLIGHT),
                                                    );
                                                }
                                                if !m.body.is_empty() {
                                                    ui.label(
                                                        RichText::new(&m.body)
                                                            .size(11.5)
                                                            .color(palette::TEXT_SECONDARY),
                                                    );
                                                }
                                            });
                                        ui.add_space(5.0);
                                    }
                                }
                            });
                    });
                });
            });
        });
}

fn draw_federation_star_map(
    ui: &mut Ui,
    peers: &[FederationPeer],
    selected_target: &str,
    elapsed: f32,
) -> Option<String> {
    let desired = vec2(ui.available_width().max(480.0), 232.0);
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());
    let p = ui.painter_at(rect);

    paint_glass_panel(&p, rect, 14.0, palette::BG_DEEP, palette::VIOLET, true);
    paint_starfield_dots(&p, rect, 36, elapsed);

    let center = rect.center();
    let rx = (rect.width() * 0.36).clamp(115.0, 340.0);
    let ry = (rect.height() * 0.35).clamp(66.0, 88.0);

    // 双层极光星轨环
    let outer_ring = ellipse_pts(center, rx, ry, 0.0, 64);
    let inner_ring = ellipse_pts(center, rx * 0.56, ry * 0.56, 0.0, 48);
    p.add(Shape::closed_line(
        outer_ring,
        Stroke::new(1.0_f32, palette::with_alpha(palette::VIOLET, 62)),
    ));
    p.add(Shape::closed_line(
        inner_ring,
        Stroke::new(0.85_f32, palette::with_alpha(palette::ICE_BLUE, 44)),
    ));

    let defaults = [
        ("dsh", "DSH"),
        ("antigravity", "Antigravity"),
        ("claude-code", "Claude Code"),
        ("codex", "Codex"),
        ("zcode", "ZCode"),
        ("aurabot", "Aurabot"),
    ];

    let mut clicked = None;
    let ptr_pos = ui.ctx().pointer_latest_pos();

    for (idx, (id, fallback_label)) in defaults.iter().enumerate() {
        let angle = -FRAC_PI_2 + (idx as f32 / defaults.len() as f32) * TAU;
        let node_p = pos2(center.x + angle.cos() * rx, center.y + angle.sin() * ry);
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

        // 连线：在线高亮实线 + 定向流动光珠；离线柔和虚线
        if status == "online" || status == "standby" || is_sel {
            let line_a = if status == "online" || is_sel { 165 } else { 88 };
            p.line_segment(
                [center, node_p],
                Stroke::new(4.0_f32, palette::with_alpha(col, 24)),
            );
            p.line_segment(
                [center, node_p],
                Stroke::new(
                    if is_sel { 2.0_f32 } else { 1.3_f32 },
                    palette::with_alpha(col, line_a),
                ),
            );
            let bead_count = if status == "online" { 2 } else { 1 };
            for b in 0..bead_count {
                let flow = (elapsed * 0.55 + idx as f32 * 0.17 + b as f32 * 0.5) % 1.0;
                let dot = pos2(
                    center.x + (node_p.x - center.x) * flow,
                    center.y + (node_p.y - center.y) * flow,
                );
                p.circle_filled(dot, 5.2, palette::with_alpha(col, 64));
                p.circle_filled(dot, 2.3, palette::STARLIGHT);
            }
        } else {
            paint_dashed_line(
                &p,
                center,
                node_p,
                5.0,
                5.0,
                Stroke::new(1.0_f32, palette::with_alpha(palette::TEXT_MUTED, 84)),
            );
        }

        // 节点星环
        let r = if is_sel { 15.0 } else { 12.0 };
        if status == "online" || is_sel {
            let pulse = 0.5 + 0.5 * (elapsed * 2.8 + idx as f32).sin();
            p.circle_filled(
                node_p,
                r * (1.75 + pulse * 0.25),
                palette::with_alpha(col, if is_sel { 58 } else { 32 }),
            );
        }
        p.circle_filled(node_p, r, palette::BG_CARD);
        p.circle_stroke(
            node_p,
            r,
            Stroke::new(if is_sel { 2.2_f32 } else { 1.4_f32 }, col),
        );
        p.circle_filled(node_p, 4.0, col);
        p.circle_filled(node_p + vec2(-1.0, -1.0), 1.4, palette::STARLIGHT);

        if unread > 0 {
            let badge_c = node_p + vec2(r * 0.9, -r * 0.9);
            p.circle_filled(badge_c, 8.0, palette::AMBER);
            p.text(
                badge_c,
                Align2::CENTER_CENTER,
                format!("{unread}"),
                FontId::proportional(9.5),
                palette::BG_VOID,
            );
        }

        p.text(
            node_p + vec2(0.0, r + 8.0),
            Align2::CENTER_TOP,
            label,
            FontId::proportional(11.0),
            if is_sel || status == "online" {
                palette::STARLIGHT
            } else {
                palette::TEXT_SECONDARY
            },
        );

        if resp.clicked() {
            if let Some(pos) = ptr_pos {
                if pos.distance(node_p) <= 26.0 {
                    clicked = Some((*id).to_string());
                }
            }
        }
    }

    // 中心 AgentSoul Hub 发光星核
    paint_glow_core_orb(&p, center, 26.0, palette::VIOLET, elapsed, 0.6);
    paint_icon(&p, center, 18.0, IconKind::BrandOrb, palette::STARLIGHT, elapsed);
    p.text(
        center + vec2(0.0, 32.0),
        Align2::CENTER_TOP,
        "AgentSoul Hub",
        FontId::proportional(11.0),
        palette::STARLIGHT,
    );

    ui.ctx().request_repaint();
    clicked
}

// ════════════════════════════════════════════════════════════════════════════
// 内部高定墨曜极光组件 & 矢量绘制辅助
// ════════════════════════════════════════════════════════════════════════════

fn render_panel_header(
    ui: &mut Ui,
    icon: IconKind,
    title: &str,
    subtitle: &str,
    accent: Color32,
    elapsed: f32,
    right_ui: impl FnOnce(&mut Ui),
) {
    ui.horizontal(|ui| {
        render_icon_disc(ui, icon, accent, 34.0, elapsed);
        ui.add_space(4.0);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.label(
                RichText::new(title)
                    .size(18.5)
                    .strong()
                    .color(palette::STARLIGHT),
            );
            ui.label(
                RichText::new(subtitle)
                    .size(11.5)
                    .color(palette::TEXT_SECONDARY),
            );
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            right_ui(ui);
        });
    });
}

fn render_section_title(
    ui: &mut Ui,
    icon: IconKind,
    title: &str,
    accent: Color32,
    elapsed: f32,
) {
    ui.horizontal(|ui| {
        render_inline_icon(ui, icon, 14.5, accent, elapsed);
        ui.label(
            RichText::new(title)
                .size(13.5)
                .strong()
                .color(palette::STARLIGHT),
        );
    });
}

fn render_inline_icon(ui: &mut Ui, icon: IconKind, size: f32, color: Color32, elapsed: f32) {
    let (r, _) = ui.allocate_exact_size(vec2(size + 2.0, size + 2.0), Sense::hover());
    paint_icon(ui.painter(), r.center(), size, icon, color, elapsed);
}

fn render_icon_disc(ui: &mut Ui, icon: IconKind, accent: Color32, diameter: f32, elapsed: f32) {
    let (r, _) = ui.allocate_exact_size(vec2(diameter, diameter), Sense::hover());
    let p = ui.painter();
    let rad = diameter * 0.5;
    p.circle_filled(r.center(), rad, palette::with_alpha(accent, 30));
    p.circle_stroke(
        r.center(),
        rad,
        Stroke::new(1.0_f32, palette::with_alpha(accent, 132)),
    );
    paint_icon(p, r.center(), diameter * 0.56, icon, accent, elapsed);
}

fn render_segmented_glass_bar(ui: &mut Ui, accent: Color32, add_contents: impl FnOnce(&mut Ui)) {
    let bg_slot = ui.painter().add(Shape::Noop);
    let inner = Frame::NONE
        .inner_margin(Margin::symmetric(6, 4))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                add_contents(ui);
            });
        });
    let rect = inner.response.rect;
    let cr = CornerRadius::same(14);
    let shapes = vec![
        Shape::rect_filled(rect, cr, palette::BG_GLASS_STRONG),
        Shape::rect_stroke(
            rect,
            cr,
            Stroke::new(1.0_f32, palette::mix_color(palette::BORDER_GLASS, accent, 0.34, 150)),
            StrokeKind::Inside,
        ),
    ];
    ui.painter().set(bg_slot, Shape::Vec(shapes));
}

fn filter_chip(
    ui: &mut Ui,
    label: &str,
    count: Option<u64>,
    active: bool,
    accent: Color32,
    _elapsed: f32,
) -> Response {
    let txt = match count {
        Some(n) => format!("{label}  {n}"),
        None => label.to_string(),
    };
    let galley = ui
        .painter()
        .layout_no_wrap(txt, FontId::proportional(11.5), palette::TEXT_PRIMARY);
    let w = (galley.size().x + 20.0).ceil();
    let h = 25.0_f32;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let cr = CornerRadius::same(13);
        let fill = if active {
            palette::mix_color(palette::BG_GLASS_ACTIVE, accent, 0.22, 236)
        } else if resp.hovered() {
            palette::mix_color(palette::BG_GLASS_HOVER, accent, 0.10, 218)
        } else {
            palette::with_alpha(palette::BG_INPUT, 196)
        };
        let border = if active {
            palette::with_alpha(accent, 210)
        } else if resp.hovered() {
            palette::with_alpha(accent, 125)
        } else {
            palette::BORDER_GLASS
        };
        p.rect_filled(rect, cr, fill);
        p.rect_stroke(rect, cr, Stroke::new(1.0_f32, border), StrokeKind::Inside);
        let text_col = if active {
            palette::STARLIGHT
        } else if resp.hovered() {
            palette::TEXT_PRIMARY
        } else {
            palette::TEXT_SECONDARY
        };
        p.galley(
            pos2(
                rect.center().x - galley.size().x * 0.5,
                rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            text_col,
        );
    }
    resp
}

fn render_chip_badge(ui: &mut Ui, text: &str, color: Color32) {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), FontId::proportional(11.0), color);
    let (rect, _) = ui.allocate_exact_size(galley.size() + vec2(14.0, 6.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let cr = CornerRadius::same(11);
        p.rect_filled(
            rect,
            cr,
            palette::mix_color(palette::BG_CARD, color, 0.14, 216),
        );
        p.rect_stroke(
            rect,
            cr,
            Stroke::new(1.0_f32, palette::with_alpha(color, 118)),
            StrokeKind::Inside,
        );
        p.galley(
            pos2(
                rect.center().x - galley.size().x * 0.5,
                rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            palette::mix_color(palette::STARLIGHT, color, 0.45, 255),
        );
    }
}

fn render_kpi_glass_tile(
    ui: &mut Ui,
    icon: IconKind,
    title: &str,
    value: &str,
    subtitle: &str,
    accent: Color32,
    elapsed: f32,
) {
    glass_card(ui, Some(accent), |ui| {
        ui.set_min_height(64.0);
        ui.horizontal(|ui| {
            render_icon_disc(ui, icon, accent, 28.0, elapsed);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(RichText::new(title).size(11.0).color(palette::TEXT_MUTED));
                ui.label(RichText::new(value).size(18.0).strong().color(accent));
                ui.label(
                    RichText::new(subtitle)
                        .size(10.5)
                        .color(palette::TEXT_SECONDARY),
                );
            });
        });
    });
}

fn render_mini_stat(ui: &mut Ui, label: &str, value: &str, color: Color32) {
    Frame::NONE
        .fill(palette::with_alpha(palette::BG_INPUT, 190))
        .stroke(Stroke::new(1.0_f32, palette::BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(9))
        .inner_margin(Margin::symmetric(9, 6))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(RichText::new(label).size(10.5).color(palette::TEXT_MUTED));
            ui.label(RichText::new(value).size(14.0).strong().color(color));
        });
}

fn render_empty_glass_notice(
    ui: &mut Ui,
    icon: IconKind,
    text: &str,
    accent: Color32,
    elapsed: f32,
) {
    glass_card(ui, Some(accent), |ui| {
        ui.horizontal(|ui| {
            render_icon_disc(ui, icon, accent, 28.0, elapsed);
            ui.add_space(4.0);
            ui.label(RichText::new(text).size(12.0).color(palette::TEXT_SECONDARY));
        });
    });
}

fn draw_aurora_progress(ui: &mut Ui, frac: f32, color: Color32, height: f32) {
    let clamped = frac.clamp(0.0, 1.0);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width().max(60.0), height), Sense::hover());
    let p = ui.painter();
    let cr = CornerRadius::same((height * 0.5).round() as u8);
    p.rect_filled(r, cr, palette::BG_INPUT);
    p.rect_stroke(r, cr, Stroke::new(0.8_f32, palette::BORDER_SUBTLE), StrokeKind::Inside);
    if clamped > 0.005 {
        let w = (r.width() * clamped).max(height);
        let fill_r = Rect::from_min_size(r.min, vec2(w, r.height()));
        p.rect_filled(
            fill_r.expand2(vec2(1.0, 1.5)),
            cr,
            palette::with_alpha(color, 44),
        );
        p.rect_filled(fill_r, cr, color);
        p.circle_filled(
            pos2(fill_r.right() - height * 0.4, fill_r.center().y),
            (height * 0.34).max(1.5),
            palette::STARLIGHT,
        );
    }
}

fn paint_glow_core_orb(
    painter: &Painter,
    center: Pos2,
    radius: f32,
    color: Color32,
    elapsed: f32,
    phase_off: f32,
) {
    let breathe = 1.0 + 0.06 * (elapsed * 2.2 + phase_off).sin();
    painter.circle_filled(center, radius * 1.65 * breathe, palette::with_alpha(color, 20));
    painter.circle_filled(center, radius * 1.24 * breathe, palette::with_alpha(color, 46));
    painter.circle_filled(center, radius, palette::mix_color(palette::BG_CARD, color, 0.24, 245));
    painter.circle_stroke(center, radius, Stroke::new(1.8_f32, color));

    // 倾斜微旋星环
    let ring = ellipse_pts(center, radius * 1.28, radius * 0.46, -0.42 + phase_off * 0.15, 32);
    painter.add(Shape::closed_line(
        ring,
        Stroke::new(1.0_f32, palette::with_alpha(palette::STARLIGHT, 95)),
    ));
}

fn paint_canvas_pill(painter: &Painter, center: Pos2, text: &str, accent: Color32) {
    let galley = painter.layout_no_wrap(text.to_string(), FontId::proportional(10.5), palette::STARLIGHT);
    let rect = Rect::from_center_size(center, galley.size() + vec2(16.0, 8.0));
    let cr = CornerRadius::same(10);
    painter.rect_filled(rect, cr, palette::mix_color(palette::BG_CARD, accent, 0.16, 224));
    painter.rect_stroke(
        rect,
        cr,
        Stroke::new(1.0_f32, palette::with_alpha(accent, 130)),
        StrokeKind::Inside,
    );
    painter.galley(
        pos2(
            rect.center().x - galley.size().x * 0.5,
            rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        palette::mix_color(palette::STARLIGHT, accent, 0.35, 255),
    );
}

fn paint_starfield_dots(painter: &Painter, rect: Rect, count: usize, elapsed: f32) {
    for i in 0..count {
        let f = i as f32;
        let sx = ((f * 73.137).sin() * 0.5 + 0.5) * rect.width();
        let sy = ((f * 41.873 + 1.3).cos() * 0.5 + 0.5) * rect.height();
        let tw = 0.35 + 0.65 * (elapsed * (1.1 + (i % 4) as f32 * 0.35) + f).sin().abs();
        let a = (28.0 + tw * 70.0) as u8;
        let r = if i % 5 == 0 { 1.4 } else { 0.9 };
        painter.circle_filled(
            pos2(rect.left() + sx, rect.top() + sy),
            r,
            palette::with_alpha(palette::STARLIGHT, a),
        );
    }
}

fn paint_dashed_line(painter: &Painter, a: Pos2, b: Pos2, dash: f32, gap: f32, stroke: Stroke) {
    let delta = b - a;
    let dist = delta.length();
    if dist < 1.0 {
        return;
    }
    let dir = delta / dist;
    let step = (dash + gap).max(2.0);
    let mut t = 0.0_f32;
    while t < dist {
        let end = (t + dash).min(dist);
        painter.line_segment([a + dir * t, a + dir * end], stroke);
        t += step;
    }
}

fn quad_bezier_eval(p0: Pos2, p1: Pos2, p2: Pos2, t: f32) -> Pos2 {
    let u = 1.0 - t;
    let x = u * u * p0.x + 2.0 * u * t * p1.x + t * t * p2.x;
    let y = u * u * p0.y + 2.0 * u * t * p1.y + t * t * p2.y;
    pos2(x, y)
}

fn quad_bezier_points(p0: Pos2, p1: Pos2, p2: Pos2, segs: usize) -> Vec<Pos2> {
    let n = segs.max(4);
    let mut pts = Vec::with_capacity(n + 1);
    for i in 0..=n {
        pts.push(quad_bezier_eval(p0, p1, p2, i as f32 / n as f32));
    }
    pts
}

fn ellipse_pts(c: Pos2, rx: f32, ry: f32, tilt: f32, segs: usize) -> Vec<Pos2> {
    let ct = tilt.cos();
    let st = tilt.sin();
    let mut pts = Vec::with_capacity(segs);
    for i in 0..segs {
        let th = (i as f32 / segs as f32) * TAU;
        let lx = th.cos() * rx;
        let ly = th.sin() * ry;
        pts.push(pos2(c.x + lx * ct - ly * st, c.y + lx * st + ly * ct));
    }
    pts
}

fn ledger_type_color(ty: &str) -> Color32 {
    LEDGER_TYPES
        .iter()
        .find(|(k, _, _)| *k == ty)
        .map(|(_, _, c)| *c)
        .unwrap_or(palette::ICE_BLUE)
}

fn ledger_type_label(ty: &str) -> &'static str {
    LEDGER_TYPES
        .iter()
        .find(|(k, _, _)| *k == ty)
        .map(|(_, zh, _)| *zh)
        .unwrap_or("记录")
}

fn non_empty_opt(s: &str) -> Option<String> {
    let t = s.trim();
    if t.is_empty() {
        None
    } else {
        Some(t.to_string())
    }
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut it = s.chars();
    let taken: String = it.by_ref().take(max_chars).collect();
    if it.next().is_some() {
        format!("{taken}…")
    } else {
        taken
    }
}

fn build_highlighted_job(text: &str, needle: &str) -> LayoutJob {
    let mut job = LayoutJob::default();
    let normal = TextFormat {
        font_id: FontId::proportional(12.5),
        color: palette::TEXT_PRIMARY,
        ..Default::default()
    };
    let hi = TextFormat {
        font_id: FontId::proportional(12.5),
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
