use super::{
    extract_json_field_str, format_value_brief, non_empty_opt, paint_dashed_line,
    render_chip_badge, render_empty_glass_notice, render_icon_disc, render_inline_icon,
    render_mini_stat, render_section_title, themed_glass_card, truncate_chars, PanelsState,
    VitalSubTab,
};
use crate::api::ApiHub;
use crate::models::{
    HarnessHostItem, HarnessesResponse, HealthResponse, HostLinkState, StatusLayer, StatusResponse,
};
use crate::theme::{active_palette, palette};
use crate::ui_kit::{
    action_pill_button, paint_metric_ring, paint_sparkline, status_beacon, IconKind,
};
use egui::epaint::{Mesh, Vertex, WHITE_UV};
use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, FontId, Frame, Id, Layout, Margin, Rect,
    RichText, ScrollArea, Sense, Shape, Stroke, StrokeKind, Ui,
};
use serde_json::Value;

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
    let tab_id = Id::new("vital_panel_subtab_persist");
    let saved_idx: u8 = ui.ctx().data(|d| d.get_temp::<u8>(tab_id)).unwrap_or(0);
    let mut local_state = PanelsState::default();
    local_state.vital_sub_tab = match saved_idx {
        1 => VitalSubTab::Huanqi,
        2 => VitalSubTab::Autonomy,
        _ => VitalSubTab::Overview,
    };
    render_vital_panel_with_state(
        ui,
        api,
        &mut local_state,
        online,
        latency_ms,
        latency_history,
        health,
        status,
        harnesses,
        elapsed,
    );
    let next_idx: u8 = match local_state.vital_sub_tab {
        VitalSubTab::Overview => 0,
        VitalSubTab::Huanqi => 1,
        VitalSubTab::Autonomy => 2,
    };
    ui.ctx().data_mut(|d| d.insert_temp(tab_id, next_idx));
}

#[allow(dead_code)]
#[allow(clippy::too_many_arguments)]
pub fn render_vital_panel_with_state(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut PanelsState,
    online: bool,
    latency_ms: Option<u64>,
    latency_history: &[f32],
    health: Option<&HealthResponse>,
    status: Option<&StatusResponse>,
    harnesses: Option<&HarnessesResponse>,
    elapsed: f32,
) {
    let tp = active_palette();
    ScrollArea::vertical()
        .id_salt("vital_panel_scroll")
        .auto_shrink([false; 2])
        .show(ui, |ui| {
            let tabs: Vec<_> = VitalSubTab::ALL
                .iter()
                .map(|sub| (sub.label_zh(), state.vital_sub_tab == *sub, sub.accent()))
                .collect();
            let chosen = crate::ui_kit::compact_toolbar_header(
                ui,
                &tp,
                state.vital_sub_tab.icon(),
                "体征与宿主",
                &tabs,
                state.vital_sub_tab.accent(),
                elapsed,
                |ui| {
                    if action_pill_button(
                        ui,
                        Some(IconKind::RefreshSync),
                        "刷新体征",
                        tp.accent_secondary,
                        true,
                        elapsed,
                    )
                    .clicked()
                    {
                        api.fetch_health();
                        api.fetch_status();
                        api.fetch_harnesses();
                        api.fetch_vitals();
                        match state.vital_sub_tab {
                            VitalSubTab::Overview => {}
                            VitalSubTab::Huanqi => {
                                api.fetch_huanqi_panel();
                                api.fetch_diagnose(non_empty_opt(&state.diagnose_session_filter));
                                api.fetch_cleanup();
                            }
                            VitalSubTab::Autonomy => {
                                api.fetch_autonomy();
                                api.fetch_organs();
                            }
                        }
                    }
                    if let Some(ms) = status.and_then(|s| s.took_ms) {
                        render_chip_badge(ui, &format!("status {ms}ms"), tp.semantic_ok);
                    }
                },
            );
            if let Some(idx) = chosen {
                if let Some(sub) = VitalSubTab::ALL.get(idx).copied() {
                    state.vital_sub_tab = sub;
                    match sub {
                        VitalSubTab::Overview => {
                            api.fetch_health();
                            api.fetch_status();
                            api.fetch_harnesses();
                        }
                        VitalSubTab::Huanqi => {
                            api.fetch_vitals();
                            api.fetch_huanqi_panel();
                            api.fetch_diagnose(non_empty_opt(&state.diagnose_session_filter));
                            api.fetch_cleanup();
                        }
                        VitalSubTab::Autonomy => {
                            api.fetch_vitals();
                            api.fetch_autonomy();
                            api.fetch_organs();
                        }
                    }
                }
            }
            ui.add_space(4.0);
            match state.vital_sub_tab {
                VitalSubTab::Overview => render_vital_overview_subtab(
                    ui,
                    online,
                    latency_ms,
                    latency_history,
                    health,
                    status,
                    harnesses,
                    elapsed,
                ),
                VitalSubTab::Huanqi => render_vital_huanqi_subtab(ui, api, state, status, elapsed),
                VitalSubTab::Autonomy => render_vital_autonomy_subtab(ui, api, state, elapsed),
            }
        });
}

#[allow(clippy::too_many_arguments)]
fn render_vital_overview_subtab(
    ui: &mut Ui,
    online: bool,
    latency_ms: Option<u64>,
    latency_history: &[f32],
    health: Option<&HealthResponse>,
    status: Option<&StatusResponse>,
    harnesses: Option<&HarnessesResponse>,
    elapsed: f32,
) {
    let tp = active_palette();

    // ── 顶部三联高定玻璃 KPI 卡片 ──────────────────────────────────
    let (health_ratio, health_label, health_col) = compute_vital_health(online, health, status);
    let (host_ratio, host_val_str, host_connected, host_installed, host_total) = match harnesses {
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
                crate::theme::active_palette().semantic_ok
            } else if ms <= 120 {
                tp.accent_secondary
            } else {
                crate::theme::active_palette().semantic_warn
            };
            (score, format!("{ms}ms"), col)
        }
        None => (0.0, "无读数".to_string(), tp.text_muted),
    };

    ui.columns(3, |cols| {
        // 卡 1：体征健康度 + Core / Kernel / Aurabot
        themed_glass_card(&mut cols[0], Some(health_col), |ui| {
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
                    let core_ver = health.and_then(|h| h.version.as_deref()).unwrap_or("—");
                    let core_beacon_lbl = if online {
                        format!("Core v{core_ver} 在线")
                    } else {
                        "Core 离线".to_string()
                    };
                    status_beacon(
                        ui,
                        &core_beacon_lbl,
                        if online {
                            crate::theme::active_palette().semantic_ok
                        } else {
                            crate::theme::active_palette().semantic_err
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
                            .size(12.0)
                            .color(tp.text_secondary),
                    );
                    let kernel_opt = health.and_then(|h| h.kernel.as_ref());
                    let (kernel_txt, kernel_col, kernel_err_full): (String, Color32, Option<&str>) =
                        match kernel_opt {
                            Some(k) => {
                                let err_opt = k
                                    .last_error
                                    .as_deref()
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty());
                                let rows_txt = k
                                    .rows
                                    .map(|r| format!("{r} 行"))
                                    .unwrap_or_else(|| "— 行".to_string());
                                if k.building == Some(true) {
                                    (
                                        format!("Rust Kernel 构建索引中… ({rows_txt})"),
                                        tp.accent_secondary,
                                        err_opt,
                                    )
                                } else if k.ready && k.built == Some(false) {
                                    let brief = err_opt
                                        .map(|e| format!(" · {}", truncate_chars(e, 22)))
                                        .unwrap_or_default();
                                    (
                                        format!("Rust Kernel 未完成建库 ({rows_txt}){brief}"),
                                        crate::theme::active_palette().semantic_warn,
                                        err_opt,
                                    )
                                } else if k.ready {
                                    if let Some(err) = err_opt {
                                        (
                                            format!(
                                                "Rust Kernel 就绪 · {rows_txt} (异常: {})",
                                                truncate_chars(err, 20)
                                            ),
                                            crate::theme::active_palette().semantic_warn,
                                            Some(err),
                                        )
                                    } else {
                                        (
                                            format!("Rust Kernel 就绪 · {rows_txt}"),
                                            crate::theme::active_palette().semantic_ok,
                                            None,
                                        )
                                    }
                                } else if let Some(err) = err_opt {
                                    (
                                        format!("Rust Kernel 未就绪 · {}", truncate_chars(err, 22)),
                                        crate::theme::active_palette().semantic_err,
                                        Some(err),
                                    )
                                } else if k.built == Some(false) {
                                    (
                                        format!("Rust Kernel 未完成建库 ({rows_txt})"),
                                        crate::theme::active_palette().semantic_warn,
                                        None,
                                    )
                                } else {
                                    (
                                        "Rust Kernel 未就绪".to_string(),
                                        crate::theme::active_palette().semantic_warn,
                                        None,
                                    )
                                }
                            }
                            None => ("Rust Kernel 无读数".to_string(), tp.text_muted, None),
                        };
                    let kernel_resp =
                        ui.label(RichText::new(kernel_txt).size(12.0).color(kernel_col));
                    if let Some(full_err) = kernel_err_full {
                        kernel_resp.on_hover_text(format!("Rust Kernel 最近异常原文:\n{full_err}"));
                    }
                    let aura_txt = health
                        .and_then(|h| h.aurabot.as_ref())
                        .and_then(|a| a.state.as_deref())
                        .map(|s| format!("Aurabot: {s}"))
                        .unwrap_or_else(|| "Aurabot: 未挂载".to_string());
                    ui.label(RichText::new(aura_txt).size(12.0).color(tp.accent_primary));
                });
            });
        });

        // 卡 2：宿主控制接入率 + LLM 引擎状态
        let host_ring_col = if host_connected > 0 {
            crate::theme::active_palette().semantic_ok
        } else if host_installed > 0 {
            crate::theme::active_palette().semantic_warn
        } else {
            tp.text_muted
        };
        themed_glass_card(&mut cols[1], Some(host_ring_col), |ui| {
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
                    ui.label(crate::ui_kit::bold_text(
                        "多宿主控制接入",
                        12.5,
                        tp.text_primary,
                    ));
                    ui.horizontal_wrapped(|ui| {
                        render_chip_badge(
                            ui,
                            &format!("在线 {host_connected}"),
                            if host_connected > 0 {
                                crate::theme::active_palette().semantic_ok
                            } else {
                                tp.text_muted
                            },
                        );
                        render_chip_badge(
                            ui,
                            &format!("已装 {host_installed}/{host_total}"),
                            crate::theme::active_palette().semantic_warn,
                        );
                    });
                    let llm_model = health
                        .and_then(|h| h.model.as_deref())
                        .filter(|s| !s.is_empty())
                        .unwrap_or("未配置模型");
                    let llm_ok = health.and_then(|h| h.llm_usable).unwrap_or(false);
                    ui.label(RichText::new(format!("LLM: {llm_model}")).size(12.0).color(
                        if llm_ok {
                            tp.accent_secondary
                        } else {
                            crate::theme::active_palette().semantic_warn
                        },
                    ));
                    let key_src = health
                        .and_then(|h| h.key_source.as_deref().or(h.api_key_ref.as_deref()))
                        .unwrap_or("未配置密钥");
                    ui.label(
                        RichText::new(format!(
                            "协议 {} · {}",
                            health.and_then(|h| h.protocol.as_deref()).unwrap_or("—"),
                            key_src
                        ))
                        .size(12.0)
                        .color(tp.text_muted),
                    );
                });
            });
        });

        // 卡 3：延迟水位 + 实时火花折线图
        themed_glass_card(&mut cols[2], Some(lat_col), |ui| {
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
                        ui.label(crate::ui_kit::bold_text(
                            "Core 实时延迟波形",
                            12.5,
                            tp.text_primary,
                        ));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!("{} 采样", latency_history.len()))
                                    .size(12.0)
                                    .color(tp.text_muted),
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
                            .size(12.0)
                            .color(tp.text_secondary),
                    );
                });
            });
        });
    });

    // 若存在 LLM 异常则以柔和琥珀玻璃提示
    if let Some(err) = health.and_then(|h| h.llm_last_error.as_deref()) {
        ui.add_space(8.0);
        themed_glass_card(
            ui,
            Some(crate::theme::active_palette().semantic_warn),
            |ui| {
                ui.horizontal(|ui| {
                    render_inline_icon(
                        ui,
                        IconKind::Warn,
                        14.0,
                        crate::theme::active_palette().semantic_warn,
                        elapsed,
                    );
                    ui.label(
                        RichText::new(format!("LLM 最近一次异常: {err}"))
                            .size(12.5)
                            .color(crate::theme::active_palette().semantic_warn),
                    );
                });
            },
        );
    }

    ui.add_space(12.0);

    // ── 三格上下文水位（严格遵守：无读数就是无读数，绝不顶 0） ─────
    themed_glass_card(ui, Some(tp.accent_secondary), |ui| {
        render_section_title(
            ui,
            IconKind::Layers,
            "三格上下文水位 (Lead / Active / Mirror)",
            tp.accent_secondary,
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
                elapsed,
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
                elapsed,
            );

            // 3. Mirror
            let mirror = wm.and_then(|w| w.mirror.as_ref());
            render_watermark_slot(
                &mut cols[2],
                "3. 镜像帧字符估算",
                mirror.and_then(|m| m.pct),
                mirror.and_then(|m| m.note.as_deref()),
                mirror.and_then(|m| m.why.as_deref()),
                Some(tp.accent_primary),
                elapsed,
            );
        });
    });

    ui.add_space(14.0);

    // ── 5 大平台宿主矩阵（严格三态视觉分离） ───────────────────────
    render_section_title(
        ui,
        IconKind::FederationMesh,
        "五大平台宿主控制矩阵",
        crate::theme::active_palette().semantic_ok,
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
        tp.accent_primary,
        elapsed,
    );
    ui.add_space(6.0);

    let six_layers: [(&str, &str, IconKind, Color32); 6] = [
        (
            "echo",
            "Ⅰ ECHO · 记忆索引",
            IconKind::SearchEcho,
            tp.accent_secondary,
        ),
        (
            "vital",
            "Ⅱ VITAL · 体征水位",
            IconKind::VitalPulse,
            crate::theme::active_palette().semantic_ok,
        ),
        (
            "capability",
            "Ⅲ 能力 · 插件与模型",
            IconKind::PluginCube,
            tp.accent_primary,
        ),
        (
            "archive",
            "Ⅳ 档案 · 《墨》与归档",
            IconKind::InkLedger,
            crate::theme::active_palette().accent_highlight,
        ),
        (
            "ops",
            "Ⅴ 运维 · 双核与加速",
            IconKind::DualCoreShield,
            crate::theme::active_palette().semantic_warn,
        ),
        (
            "events",
            "Ⅵ 事件 · 联邦星网",
            IconKind::FederationMesh,
            crate::theme::active_palette().seal_red,
        ),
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
}

// ── 体征子页 2：换气诊断与上下文自愈 ────────────────────────────────────────

fn render_vital_huanqi_subtab(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut PanelsState,
    status: Option<&StatusResponse>,
    elapsed: f32,
) {
    let tp = active_palette();

    // 顶部控制条：试跑探测 + 执行自愈 + 刷新诊断
    themed_glass_card(
        ui,
        Some(crate::theme::active_palette().semantic_warn),
        |ui| {
            ui.horizontal_wrapped(|ui| {
                render_section_title(
                    ui,
                    IconKind::RefreshSync,
                    "换气自主巡视与上下文自愈实控",
                    crate::theme::active_palette().semantic_warn,
                    elapsed,
                );
                ui.scope(|ui| {
                    if action_pill_button(
                        ui,
                        Some(IconKind::RefreshSync),
                        "刷新诊断",
                        tp.accent_secondary,
                        false,
                        elapsed,
                    )
                    .clicked()
                    {
                        api.fetch_vitals();
                        api.fetch_huanqi_panel();
                        api.fetch_diagnose(non_empty_opt(&state.diagnose_session_filter));
                        api.fetch_cleanup();
                    }
                    if action_pill_button(
                        ui,
                        Some(IconKind::Warn),
                        if state.huanqi_busy {
                            "换气执行中…"
                        } else {
                            "执行换气自愈"
                        },
                        crate::theme::active_palette().semantic_warn,
                        false,
                        elapsed,
                    )
                    .clicked()
                        && !state.huanqi_busy
                    {
                        state.huanqi_busy = true;
                        state.huanqi_error = None;
                        api.trigger_huanqi_auto(false, None);
                    }
                    if action_pill_button(
                        ui,
                        Some(IconKind::Play),
                        if state.huanqi_busy {
                            "探测中…"
                        } else {
                            "试跑换气探测 (dry_run=true)"
                        },
                        crate::theme::active_palette().semantic_ok,
                        !state.huanqi_busy,
                        elapsed,
                    )
                    .clicked()
                        && !state.huanqi_busy
                    {
                        state.huanqi_busy = true;
                        state.huanqi_error = None;
                        api.trigger_huanqi_auto(true, None);
                    }
                });
            });

            ui.add_space(6.0);
            ui.label(
            RichText::new(
                "换气面板监控活跃会话距红线距离（退化分与连续无产出），诊断台按绕圈/重复/空转/重影挑出候选段；建议先试跑 dry_run=true 再按需执行自愈。",
            )
            .size(12.0)
            .color(tp.text_secondary),
        );

            // 最近一次换气自动巡视 / 单会话干预回执
            if let Some(auto_r) = &state.huanqi_last_auto {
                ui.add_space(8.0);
                let col = if auto_r.ok {
                    crate::theme::active_palette().semantic_ok
                } else {
                    crate::theme::active_palette().semantic_warn
                };
                Frame::NONE
                    .fill(palette::mix_color(tp.bg_input, col, 0.12, 224))
                    .stroke(Stroke::new(1.0_f32, palette::with_alpha(col, 145)))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            render_chip_badge(
                                ui,
                                if auto_r.dry_run {
                                    "试跑回执 dry_run"
                                } else {
                                    "实控自愈回执"
                                },
                                col,
                            );
                            render_chip_badge(
                                ui,
                                &format!(
                                    "扫描 {} · 热点 {} · 动作 {} · 清理 {} · 冷却 {}",
                                    auto_r.scanned,
                                    auto_r.hot,
                                    auto_r.acted_count,
                                    auto_r.cleaned_count,
                                    auto_r.cooled_count
                                ),
                                tp.text_primary,
                            );
                            if let Some(ms) = auto_r.ms {
                                render_chip_badge(ui, &format!("{ms}ms"), tp.accent_secondary);
                            }
                            if let Some(msg) = auto_r
                                .note
                                .as_deref()
                                .or(auto_r.no_action.as_deref())
                                .or(auto_r.error.as_deref())
                            {
                                ui.label(RichText::new(msg).size(12.0).color(tp.text_primary));
                            }
                        });
                    });
            }

            if let Some(iv) = &state.huanqi_last_intervene {
                ui.add_space(6.0);
                let col = if iv.ok {
                    tp.accent_secondary
                } else {
                    crate::theme::active_palette().semantic_warn
                };
                Frame::NONE
                    .fill(palette::mix_color(tp.bg_input, col, 0.10, 220))
                    .stroke(Stroke::new(1.0_f32, palette::with_alpha(col, 135)))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::symmetric(12, 7))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            render_chip_badge(ui, "单会话干预", col);
                            render_chip_badge(
                                ui,
                                &format!(
                                    "stage={} · 命中段 {}",
                                    iv.stage.as_deref().unwrap_or("—"),
                                    iv.ranges.len()
                                ),
                                tp.text_primary,
                            );
                            if let Some(msg) = iv.reason.as_deref().or(iv.error.as_deref()) {
                                ui.label(RichText::new(msg).size(12.0).color(tp.text_secondary));
                            }
                        });
                    });
            }
        },
    );

    if let Some(err) = state.huanqi_error.as_deref() {
        ui.add_space(8.0);
        themed_glass_card(
            ui,
            Some(crate::theme::active_palette().semantic_err),
            |ui| {
                ui.horizontal(|ui| {
                    render_inline_icon(
                        ui,
                        IconKind::Error,
                        14.0,
                        crate::theme::active_palette().semantic_err,
                        elapsed,
                    );
                    ui.label(
                        RichText::new(format!("换气接口异常: {err}"))
                            .size(12.5)
                            .color(crate::theme::active_palette().semantic_err),
                    );
                });
            },
        );
    }

    ui.add_space(10.0);

    // 第一区：实时三水位刻度尺 (LEAD / ACTIVE / MIRROR) + 心跳体征摘要
    themed_glass_card(ui, Some(tp.accent_secondary), |ui| {
        render_section_title(
            ui,
            IconKind::Layers,
            "实时三水位刻度尺 (LEAD / ACTIVE / MIRROR) 与心跳体征",
            tp.accent_secondary,
            elapsed,
        );
        ui.add_space(8.0);

        let wm = status.and_then(|s| s.watermarks.as_ref());
        ui.columns(3, |cols| {
            let lead = wm.and_then(|w| w.lead.as_ref());
            render_watermark_ruler_slot(
                &mut cols[0],
                "LEAD · 主导会话水位",
                lead.and_then(|l| l.pct),
                lead.and_then(|l| l.source.as_deref()),
                lead.and_then(|l| l.why.as_deref()),
                elapsed,
            );

            let active = wm.and_then(|w| w.active.as_ref());
            let active_top = active.and_then(|a| a.top.as_ref());
            let active_note = active.map(|a| {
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
            render_watermark_ruler_slot(
                &mut cols[1],
                "ACTIVE · 30m 最高水位",
                active_top.and_then(|t| t.pct),
                active_note.as_deref(),
                active.and_then(|a| a.why.as_deref()),
                elapsed,
            );

            let mirror = wm.and_then(|w| w.mirror.as_ref());
            render_watermark_ruler_slot(
                &mut cols[2],
                "MIRROR · 镜像帧估算",
                mirror.and_then(|m| m.pct),
                mirror.and_then(|m| m.note.as_deref()),
                mirror.and_then(|m| m.why.as_deref()),
                elapsed,
            );
        });

        if let Some(vt) = &state.vitals {
            ui.add_space(10.0);
            let draw = |ui: &mut Ui, tile_i: usize| match tile_i {
                0 => {
                let mem_val = vt
                    .mem_mb
                    .map(|m| format!("{m:.0} MB"))
                    .unwrap_or_else(|| "无读数".to_string());
                let heap_sub = vt
                    .heap_mb
                    .map(|h| format!("Heap {h:.0} MB"))
                    .unwrap_or_else(|| "—".to_string());
                render_mini_stat(
                    ui,
                    &format!("Core 内存 ({heap_sub})"),
                    &mem_val,
                    tp.accent_secondary,
                );
                }
                1 => {
                let krss = vt
                    .kernel_rss_mb
                    .map(|k| format!("{k:.1} MB"))
                    .unwrap_or_else(|| "无读数".to_string());
                render_mini_stat(
                    ui,
                    if vt.kernel_ready {
                        "Rust Kernel RSS (就绪)"
                    } else {
                        "Rust Kernel RSS (未就绪)"
                    },
                    &krss,
                    if vt.kernel_ready {
                        crate::theme::active_palette().semantic_ok
                    } else {
                        crate::theme::active_palette().semantic_warn
                    },
                );
                }
                2 => {
                let persona_txt = match &vt.persona {
                    Some(p) if p.budget > 0 => format!(
                        "{:.1}% ({}/{})",
                        (p.chars as f64 / p.budget as f64) * 100.0,
                        p.chars,
                        p.budget
                    ),
                    Some(p) => format!("{} 字符", p.chars),
                    None => "无读数".to_string(),
                };
                render_mini_stat(
                    ui,
                    "人格预算占比",
                    &persona_txt,
                    tp.accent_primary,
                );
                }
                _ => {
                let ctx_txt = match &vt.context {
                    Some(c) => format!(
                        "保留 {} / 折叠 {}",
                        c.kept.map(|n| n.to_string()).unwrap_or_else(|| "—".into()),
                        c.folded
                            .map(|n| n.to_string())
                            .unwrap_or_else(|| "—".into())
                    ),
                    None => format!("会话 {} · 待答 {}", vt.sessions, vt.open_questions),
                };
                render_mini_stat(
                    ui,
                    "上下文折叠与待答",
                    &ctx_txt,
                    crate::theme::active_palette().accent_highlight,
                );
                }
            };
            let cols_n = if ui.available_width() < 580.0 { 2usize } else { 4usize };
            let mut tile_i = 0usize;
            while tile_i < 4 {
                ui.columns(cols_n, |cols| {
                    for c in 0..cols_n {
                        if tile_i + c < 4 {
                            draw(&mut cols[c], tile_i + c);
                        }
                    }
                });
                tile_i += cols_n;
            }
        }
    });

    ui.add_space(12.0);

    // 第二区左右双栏：左 = 退化风险与换气预警面板 + 清理历史，右 = 会话诊断候选污染段清单
    let mut intervene_sid: Option<String> = None;

    ui.columns(2, |cols| {
        // 左栏：HuanqiPanel + Cleanup
        themed_glass_card(
            &mut cols[0],
            Some(crate::theme::active_palette().semantic_warn),
            |ui| {
                render_section_title(
                    ui,
                    IconKind::VitalPulse,
                    "退化风险预警与历史换气事件 (/api/huanqi/panel)",
                    crate::theme::active_palette().semantic_warn,
                    elapsed,
                );
                ui.add_space(8.0);

                if let Some(hp) = &state.huanqi_panel {
                    ui.horizontal_wrapped(|ui| {
                        render_chip_badge(
                            ui,
                            &format!("扫描 {} 会话", hp.scanned),
                            tp.accent_secondary,
                        );
                        render_chip_badge(ui, &format!("已评判 {}", hp.judged), tp.accent_primary);
                        render_chip_badge(
                            ui,
                            &format!("已清理段 {}", hp.purged_count),
                            crate::theme::active_palette().semantic_ok,
                        );
                        if let Some(th) = &hp.thresholds {
                            let th_txt = format!(
                                "阈值 watch {:.2} / warn {:.2} / 干预 {:.2}",
                                th.watch.unwrap_or(0.0),
                                th.warn.unwrap_or(0.0),
                                th.intervene.unwrap_or(0.0)
                            );
                            render_chip_badge(
                                ui,
                                &th_txt,
                                crate::theme::active_palette().semantic_warn,
                            );
                        }
                    });

                    if !hp.by_level.is_empty() {
                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            for (lvl, cnt) in &hp.by_level {
                                let c = huanqi_level_color(lvl);
                                render_chip_badge(ui, &format!("{lvl}: {cnt}"), c);
                            }
                        });
                    }

                    ui.add_space(8.0);
                    if hp.sessions.is_empty() {
                        ui.label(
                            RichText::new("当前时间窗内无退化告警会话，所有活跃上下文保持洁净。")
                                .size(12.0)
                                .color(tp.text_secondary),
                        );
                    } else {
                        for s in hp.sessions.iter().take(12) {
                            let lvl = s.level.as_deref().unwrap_or("ok");
                            let col = huanqi_level_color(lvl);
                            Frame::NONE
                                .fill(palette::mix_color(tp.bg_input, col, 0.06, 215))
                                .stroke(Stroke::new(1.0_f32, palette::with_alpha(col, 118)))
                                .corner_radius(CornerRadius::same(10))
                                .inner_margin(Margin::symmetric(10, 7))
                                .show(ui, |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        render_chip_badge(ui, lvl, col);
                                        ui.label(crate::ui_kit::mono_meta(
                                            truncate_chars(&s.session_id, 24),
                                            11.0,
                                            tp.text_primary,
                                        ));
                                        ui.scope(|ui| {
                                            if action_pill_button(
                                                ui,
                                                Some(IconKind::Play),
                                                "试跑干预",
                                                tp.accent_secondary,
                                                false,
                                                elapsed,
                                            )
                                            .clicked()
                                                && !state.huanqi_busy
                                            {
                                                intervene_sid = Some(s.session_id.clone());
                                            }
                                        });
                                    });
                                    let med = s
                                        .median
                                        .map(|m| format!("{m:.3}"))
                                        .unwrap_or_else(|| "—".to_string());
                                    let age = s
                                        .age_minutes
                                        .map(|a| format!("{a:.1} 分钟前"))
                                        .unwrap_or_else(|| "—".to_string());
                                    ui.label(
                                        RichText::new(format!(
                                            "退化中位分 {med} · 长回合 {}/{} · 最近活跃 {age}",
                                            s.long_turns, s.total_turns
                                        ))
                                        .size(12.0)
                                        .color(tp.text_secondary),
                                    );
                                });
                            ui.add_space(5.0);
                        }
                    }

                    // 历史清理与巡视事件
                    if let Some(rr) = &hp.recent_runs {
                        ui.add_space(8.0);
                        ui.label(crate::ui_kit::bold_text(
                            format!(
                                "近期自主巡视记录 ({} 条 · 间隔 {}m)",
                                rr.runs.len(),
                                rr.interval_minutes.unwrap_or(0)
                            ),
                            11.0,
                            tp.text_muted,
                        ));
                        if let Some(why) = rr.why.as_deref().filter(|s| !s.is_empty()) {
                            ui.label(RichText::new(why).size(12.0).color(tp.text_secondary));
                        }
                        for run in rr.runs.iter().take(5) {
                            let summary = format_value_brief(run, 110);
                            ui.label(
                                RichText::new(format!("· {summary}"))
                                    .monospace()
                                    .size(12.0)
                                    .color(tp.text_secondary),
                            );
                        }
                    }
                } else {
                    render_empty_glass_notice(
                        ui,
                        IconKind::VitalPulse,
                        "点击上方「刷新诊断」或「试跑换气探测」拉取活跃会话退化风险与换气面板。",
                        crate::theme::active_palette().semantic_warn,
                        elapsed,
                    );
                }

                if let Some(cl) = &state.cleanup {
                    ui.add_space(10.0);
                    ui.label(crate::ui_kit::bold_text(
                        format!(
                            "定点清理回执历史 ({} 条)",
                            cl.count.unwrap_or(cl.history.len())
                        ),
                        11.0,
                        crate::theme::active_palette().accent_highlight,
                    ));
                    if let Some(note) = cl.note.as_deref().or(cl.why.as_deref()) {
                        ui.label(RichText::new(note).size(12.0).color(tp.text_muted));
                    }
                    for h in cl.history.iter().take(4) {
                        ui.label(
                            RichText::new(format!("· {}", format_value_brief(h, 110)))
                                .monospace()
                                .size(12.0)
                                .color(tp.text_secondary),
                        );
                    }
                }
            },
        );

        // 右栏：DiagnoseResponse 会话诊断候选段清单
        themed_glass_card(&mut cols[1], Some(tp.accent_primary), |ui| {
            render_section_title(
                ui,
                IconKind::SearchEcho,
                "会话诊断候选污染段清单 (/api/diagnose)",
                tp.accent_primary,
                elapsed,
            );
            ui.add_space(8.0);

            ui.horizontal(|ui| {
                ui.label(RichText::new("会话过滤:").size(12.0).color(tp.text_muted));
                let w = (ui.available_width() - 102.0).max(120.0);
                ui.add(
                    egui::TextEdit::singleline(&mut state.diagnose_session_filter)
                        .hint_text("留空自动诊断最近活跃会话…")
                        .desired_width(w)
                        .margin(Margin::symmetric(8, 5)),
                );
                if action_pill_button(
                    ui,
                    Some(IconKind::SearchEcho),
                    "诊断",
                    tp.accent_primary,
                    false,
                    elapsed,
                )
                .clicked()
                {
                    api.fetch_diagnose(non_empty_opt(&state.diagnose_session_filter));
                }
            });
            ui.add_space(8.0);

            if let Some(diag) = &state.diagnose {
                ui.horizontal_wrapped(|ui| {
                    if let Some(sid) = diag.session.as_deref() {
                        render_chip_badge(ui, &format!("会话 {sid}"), tp.accent_secondary);
                    }
                    if let Some(f) = diag.frames {
                        render_chip_badge(ui, &format!("{f} 帧"), tp.text_secondary);
                    }
                    render_chip_badge(
                        ui,
                        &format!("可疑段 {}", diag.total),
                        if diag.total > 0 {
                            crate::theme::active_palette().semantic_warn
                        } else {
                            crate::theme::active_palette().semantic_ok
                        },
                    );
                    if let Some(ms) = diag.took_ms {
                        render_chip_badge(ui, &format!("{ms}ms"), tp.text_muted);
                    }
                    for (k, v) in &diag.by_kind {
                        render_chip_badge(
                            ui,
                            &format!("{} {}", diagnose_kind_label(k), v),
                            diagnose_kind_color(k),
                        );
                    }
                });

                if let Some(note) = diag.note.as_deref().or(diag.error.as_deref()) {
                    ui.add_space(4.0);
                    ui.label(RichText::new(note).size(12.0).color(tp.text_muted));
                }
                ui.add_space(8.0);

                if diag.items.is_empty() {
                    render_empty_glass_notice(
                        ui,
                        IconKind::Check,
                        "当前会话未检出绕圈、重复、空转或重影污染段，上下文健康。",
                        crate::theme::active_palette().semantic_ok,
                        elapsed,
                    );
                } else {
                    for (idx, it) in diag.items.iter().take(20).enumerate() {
                        let col = diagnose_kind_color(&it.kind);
                        Frame::NONE
                            .fill(palette::with_alpha(tp.bg_input, 200))
                            .stroke(Stroke::new(1.0_f32, palette::with_alpha(col, 110)))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::symmetric(10, 7))
                            .show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    render_chip_badge(ui, &format!("#{}", idx + 1), tp.text_muted);
                                    render_chip_badge(ui, diagnose_kind_label(&it.kind), col);
                                    if let (Some(f), Some(t)) = (it.from, it.to) {
                                        render_chip_badge(
                                            ui,
                                            &format!("帧 #{f} .. #{t}"),
                                            tp.accent_secondary,
                                        );
                                    }
                                    if let Some(c) = it.count {
                                        render_chip_badge(ui, &format!("{c} 次"), tp.text_primary);
                                    }
                                    if it.alive == Some(true) {
                                        render_chip_badge(
                                            ui,
                                            "仍在活窗",
                                            crate::theme::active_palette().semantic_err,
                                        );
                                    }
                                });
                                if let Some(why) = it.why.as_deref().filter(|s| !s.is_empty()) {
                                    ui.add_space(3.0);
                                    ui.label(RichText::new(why).size(12.0).color(tp.text_primary));
                                }
                                if !it.door.is_empty() {
                                    ui.label(
                                        RichText::new(format!("门牌: {}", it.door.join(" , ")))
                                            .monospace()
                                            .size(12.0)
                                            .color(crate::theme::active_palette().semantic_ok),
                                    );
                                }
                                if let Some(sample) = it.sample.as_deref().filter(|s| !s.is_empty())
                                {
                                    ui.label(
                                        RichText::new(truncate_chars(sample, 130))
                                            .size(12.0)
                                            .color(tp.text_secondary),
                                    );
                                }
                            });
                        ui.add_space(6.0);
                    }
                }
            } else {
                render_empty_glass_notice(
                    ui,
                    IconKind::SearchEcho,
                    "点击「刷新诊断」或输入会话 ID 扫描候选污染段（仅指出证据，不擅自清理）。",
                    tp.accent_primary,
                    elapsed,
                );
            }
        });
    });

    if let Some(sid) = intervene_sid {
        state.huanqi_busy = true;
        state.huanqi_error = None;
        api.trigger_huanqi_intervene(sid, true);
    }
}

// ── 体征子页 3：自主运行与器官明细 ──────────────────────────────────────────

fn render_vital_autonomy_subtab(ui: &mut Ui, api: &ApiHub, state: &mut PanelsState, elapsed: f32) {
    let tp = active_palette();

    themed_glass_card(ui, Some(crate::theme::active_palette().semantic_ok), |ui| {
        ui.horizontal_wrapped(|ui| {
            render_section_title(
                ui,
                IconKind::Sparkles,
                "自主运行状态机 (/api/autonomy)",
                crate::theme::active_palette().semantic_ok,
                elapsed,
            );
            ui.scope(|ui| {
                if action_pill_button(
                    ui,
                    Some(IconKind::RefreshSync),
                    "刷新自主与器官",
                    crate::theme::active_palette().semantic_ok,
                    true,
                    elapsed,
                )
                .clicked()
                {
                    api.fetch_autonomy();
                    api.fetch_organs();
                    api.fetch_vitals();
                }
            });
        });
        ui.add_space(8.0);

        if let Some(err) = state.autonomy_error.as_deref() {
            ui.label(
                RichText::new(format!("自主/器官接口异常: {err}"))
                    .size(12.0)
                    .color(crate::theme::active_palette().semantic_err),
            );
            ui.add_space(6.0);
        }

        if let Some(au) = &state.autonomy {
            let phase = au.phase.as_deref().unwrap_or("unknown");
            let phase_col = match phase {
                "ready" | "active" | "running" => crate::theme::active_palette().semantic_ok,
                "idle" | "cooldown" | "waiting" => tp.accent_secondary,
                "blocked" | "disabled" | "off" => crate::theme::active_palette().semantic_warn,
                _ => tp.accent_primary,
            };

            ui.horizontal_wrapped(|ui| {
                status_beacon(
                    ui,
                    &format!("阶段: {phase}"),
                    phase_col,
                    phase == "active" || phase == "running" || phase == "ready",
                    elapsed,
                );
                render_chip_badge(
                    ui,
                    if au.resolved {
                        "主导线索已解析"
                    } else {
                        "暂未锁定主导"
                    },
                    if au.resolved {
                        crate::theme::active_palette().semantic_ok
                    } else {
                        tp.text_muted
                    },
                );
                if let Some(idle) = au.idle_minutes {
                    render_chip_badge(ui, &format!("静默 {idle:.1} 分钟"), tp.accent_secondary);
                }
                if let Some(src) = au.lead_source.as_deref() {
                    render_chip_badge(ui, &format!("来源 {src}"), tp.accent_primary);
                }
                if let Some(ts) = au.target_session.as_deref() {
                    render_chip_badge(
                        ui,
                        &format!("目标会话 {}", truncate_chars(ts, 22)),
                        crate::theme::active_palette().accent_highlight,
                    );
                }
            });

            ui.add_space(8.0);

            let enabled_val =
                extract_json_field_str(au.verdict.as_ref(), &["enabled", "on", "allow"])
                    .or_else(|| extract_json_field_str(au.lead.as_ref(), &["enabled"]))
                    .unwrap_or_else(|| if au.ok { "已挂载" } else { "关闭/受限" }.to_string());
            let budget_val =
                extract_budget_str(au.verdict.as_ref()).unwrap_or_else(|| "按配置守卫".to_string());
            let threshold_val = extract_json_field_str(
                au.verdict.as_ref(),
                &[
                    "idleThresholdMin",
                    "minIdleMinutes",
                    "cooldownMin",
                    "threshold",
                ],
            )
            .unwrap_or_else(|| {
                au.idle_minutes
                    .map(|m| format!("当前静默 {m:.1}m"))
                    .unwrap_or_else(|| "—".to_string())
            });
            let recent_action = extract_json_field_str(
                au.verdict.as_ref(),
                &["action", "lastAction", "decision", "next", "kind"],
            )
            .or_else(|| au.reason.clone())
            .unwrap_or_else(|| "等待静默阈值与主导任务判定".to_string());

            let draw = |ui: &mut Ui, tile_i: usize| match tile_i {
                0 => {
                render_mini_stat(ui, "自主运行开关", &enabled_val, phase_col);
                }
                1 => {
                render_mini_stat(
                    ui,
                    "静默/触发阈值",
                    &threshold_val,
                    tp.accent_secondary,
                );
                }
                2 => {
                render_mini_stat(ui, "日预算与次数", &budget_val, tp.accent_primary);
                }
                _ => {
                render_mini_stat(
                    ui,
                    "最近判定/动作",
                    &truncate_chars(&recent_action, 26),
                    crate::theme::active_palette().accent_highlight,
                );
                }
            };
            let cols_n = if ui.available_width() < 580.0 { 2usize } else { 4usize };
            let mut tile_i = 0usize;
            while tile_i < 4 {
                ui.columns(cols_n, |cols| {
                    for c in 0..cols_n {
                        if tile_i + c < 4 {
                            draw(&mut cols[c], tile_i + c);
                        }
                    }
                });
                tile_i += cols_n;
            }

            if let Some(reason) = au.reason.as_deref().filter(|s| !s.trim().is_empty()) {
                ui.add_space(6.0);
                ui.label(
                    RichText::new(format!("判定说明: {reason}"))
                        .size(12.0)
                        .color(tp.text_secondary),
                );
            }
            if let Some(v) = &au.verdict {
                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!("Verdict 详情: {}", format_value_brief(v, 180)))
                        .monospace()
                        .size(12.0)
                        .color(tp.text_muted),
                );
            }
            if let Some(err) = au.lead_err.as_deref().or(au.verdict_err.as_deref()) {
                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!("解析告警: {err}"))
                        .size(12.0)
                        .color(crate::theme::active_palette().semantic_warn),
                );
            }
        } else {
            render_empty_glass_notice(
                ui,
                IconKind::Sparkles,
                "点击右上角「刷新自主与器官」拉取 /api/autonomy 自主决策状态与日预算。",
                crate::theme::active_palette().semantic_ok,
                elapsed,
            );
        }
    });

    ui.add_space(12.0);

    // 下半区：核心器官实时健康卡片矩阵 (/api/organs)
    render_section_title(
        ui,
        IconKind::Layers,
        "核心器官实时健康矩阵 (/api/organs)",
        tp.accent_secondary,
        elapsed,
    );
    ui.add_space(8.0);

    if let Some(org) = &state.organs {
        if org.organs.is_empty() {
            render_empty_glass_notice(
                ui,
                IconKind::Layers,
                "器官接口暂未返回卡片数据。",
                tp.accent_secondary,
                elapsed,
            );
        } else {
            for row in org.organs.chunks(3) {
                let n = row.len().max(1);
                ui.columns(n, |cols| {
                    for (idx, card) in row.iter().enumerate() {
                        let lvl = card.level.as_deref().unwrap_or("ok");
                        let col = organ_level_color(lvl);
                        themed_glass_card(&mut cols[idx], Some(col), |ui| {
                            ui.set_min_height(112.0);
                            ui.horizontal_wrapped(|ui| {
                                let (bar_r, _) =
                                    ui.allocate_exact_size(vec2(3.0, 22.0), Sense::hover());
                                ui.painter().rect_filled(bar_r, CornerRadius::same(2), col);
                                ui.label(crate::ui_kit::bold_text(
                                    &card.name,
                                    14.0,
                                    tp.text_primary,
                                ));
                                if let Some(k) = card.key.as_deref() {
                                    render_chip_badge(ui, k, tp.text_secondary);
                                }
                                ui.scope(|ui| {
                                    status_beacon(
                                        ui,
                                        organ_level_label(lvl),
                                        col,
                                        lvl == "ok",
                                        elapsed,
                                    );
                                });
                            });
                            ui.add_space(6.0);
                            ui.label(crate::ui_kit::bold_text(card.display_value(), 20.0, col));
                            if let Some(note) =
                                card.note.as_deref().filter(|s| !s.trim().is_empty())
                            {
                                ui.add_space(4.0);
                                ui.label(RichText::new(note).size(12.0).color(tp.text_secondary));
                            }
                            if let Some(err) =
                                card.error.as_deref().filter(|s| !s.trim().is_empty())
                            {
                                ui.add_space(3.0);
                                ui.label(
                                    RichText::new(format!("异常: {err}"))
                                        .size(12.0)
                                        .color(crate::theme::active_palette().semantic_err),
                                );
                            }
                        });
                    }
                });
                ui.add_space(8.0);
            }
        }
    } else {
        render_empty_glass_notice(
            ui,
            IconKind::Layers,
            "等待 /api/organs 同步 7 项核心器官状态卡（换气、自主、台账、人格占比、书房、思考退化、换气诊断）。",
            tp.accent_secondary,
            elapsed,
        );
    }
}

fn render_watermark_ruler_slot(
    ui: &mut Ui,
    title: &str,
    pct: Option<f64>,
    sub: Option<&str>,
    why: Option<&str>,
    elapsed: f32,
) {
    let tp = active_palette();
    let slot_accent = pct.map(watermark_color).unwrap_or(tp.border_glass);
    Frame::NONE
        .fill(palette::mix_color(tp.bg_input, slot_accent, 0.04, 206))
        .stroke(Stroke::new(
            1.0_f32,
            palette::mix_color(tp.border_glass, slot_accent, 0.28, 128),
        ))
        .corner_radius(CornerRadius::same(11))
        .inner_margin(Margin::same(11))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(title).size(12.0).color(tp.text_muted));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if let Some(v) = pct {
                        ui.label(crate::ui_kit::bold_text(
                            format!("{v:.1}%"),
                            16.0,
                            watermark_color(v),
                        ));
                    } else {
                        ui.label(crate::ui_kit::bold_text("无读数", 12.5, tp.text_muted));
                    }
                });
            });
            ui.add_space(4.0);
            paint_aurora_watermark_ruler(ui, pct, None, elapsed, true);
            ui.add_space(4.0);
            ui.label(
                RichText::new("刻度: 0% · 70% 警戒 · 85% 自愈红线")
                    .size(12.0)
                    .color(tp.text_muted),
            );
            if let Some(s) = sub.filter(|x| !x.trim().is_empty()) {
                ui.label(RichText::new(s).size(12.0).color(tp.text_secondary));
            }
            if let Some(w) = why.filter(|x| !x.trim().is_empty()) {
                ui.label(RichText::new(w).size(12.0).color(tp.text_muted));
            }
        });
}

/// 分段极光渐变水位尺：支持 0%-55%-70%-85%-100% 渐变填充、70%/85% 精细虚线警戒标与当前水位发光光珠。
fn paint_aurora_watermark_ruler(
    ui: &mut Ui,
    pct: Option<f64>,
    fixed_color: Option<Color32>,
    elapsed: f32,
    show_threshold_labels: bool,
) {
    let tp = active_palette();
    let top_pad = if show_threshold_labels { 13.0 } else { 4.0 };
    let bar_h = 11.0_f32;
    let total_h = top_pad + bar_h + 4.0;
    let (alloc_r, _) = ui.allocate_exact_size(
        vec2(ui.available_width().max(96.0), total_h),
        Sense::hover(),
    );
    let r = Rect::from_min_size(
        pos2(alloc_r.left(), alloc_r.top() + top_pad),
        vec2(alloc_r.width(), bar_h),
    );
    let p = ui.painter();
    let cr = CornerRadius::same(5);

    // 1. 深空暗槽 + 10% 细密刻度参考线
    p.rect_filled(r, cr, tp.bg_void);
    for step in 1..10 {
        let tx = step as f32 * 0.1;
        let gx = r.left() + r.width() * tx;
        p.line_segment(
            [pos2(gx, r.top() + 2.0), pos2(gx, r.bottom() - 2.0)],
            Stroke::new(0.7_f32, palette::with_alpha(tp.border_glass, 92)),
        );
    }
    p.rect_stroke(
        r,
        cr,
        Stroke::new(0.9_f32, palette::with_alpha(tp.border_glass, 175)),
        StrokeKind::Inside,
    );

    // 2. 分段极光渐变填充（Mesh 丝滑色带 + 顶部微玻璃反光）
    if let Some(v) = pct {
        let frac = (v as f32 / 100.0).clamp(0.0, 1.0);
        let tip_col = fixed_color.unwrap_or_else(|| watermark_color(v));
        if frac > 0.004 {
            let fill_w = (r.width() * frac).max(6.0);
            let fill_rect = Rect::from_min_size(
                r.min + vec2(1.0, 1.0),
                vec2((fill_w - 2.0).max(4.0), r.height() - 2.0),
            );

            p.rect_filled(
                fill_rect.expand2(vec2(1.0, 2.0)),
                CornerRadius::same(5),
                palette::with_alpha(tip_col, 34),
            );

            let stops: [(f32, Color32); 5] = if let Some(fc) = fixed_color {
                [
                    (0.0, palette::mix_color(tp.accent_secondary, fc, 0.35, 235)),
                    (0.40, palette::mix_color(tp.accent_secondary, fc, 0.65, 240)),
                    (0.70, fc),
                    (
                        0.85,
                        palette::mix_color(fc, crate::theme::active_palette().seal_red, 0.35, 245),
                    ),
                    (
                        1.0,
                        palette::mix_color(
                            fc,
                            crate::theme::active_palette().semantic_err,
                            0.45,
                            250,
                        ),
                    ),
                ]
            } else {
                [
                    (0.0, crate::theme::active_palette().semantic_ok),
                    (0.55, tp.accent_secondary),
                    (0.70, crate::theme::active_palette().semantic_warn),
                    (
                        0.85,
                        palette::mix_color(
                            crate::theme::active_palette().semantic_warn,
                            crate::theme::active_palette().semantic_err,
                            0.65,
                            250,
                        ),
                    ),
                    (1.0, crate::theme::active_palette().semantic_err),
                ]
            };

            let segs = ((frac * 24.0).ceil() as usize).clamp(4, 24);
            let mut mesh = Mesh::default();
            mesh.vertices.reserve((segs + 1) * 2);
            for i in 0..=segs {
                let u = i as f32 / segs as f32;
                let global_t = u * frac;
                let col = sample_gradient_stops(&stops, global_t);
                let top_c =
                    palette::mix_color(col, crate::theme::active_palette().specular_rim, 0.16, 245);
                let bot_c = palette::mix_color(col, tp.bg_void, 0.18, 240);
                let x = fill_rect.left() + u * fill_rect.width();
                mesh.vertices.push(Vertex {
                    pos: pos2(x, fill_rect.top()),
                    uv: WHITE_UV,
                    color: top_c,
                });
                mesh.vertices.push(Vertex {
                    pos: pos2(x, fill_rect.bottom()),
                    uv: WHITE_UV,
                    color: bot_c,
                });
                if i < segs {
                    let idx = (i * 2) as u32;
                    mesh.add_triangle(idx, idx + 1, idx + 2);
                    mesh.add_triangle(idx + 2, idx + 1, idx + 3);
                }
            }
            p.add(Shape::mesh(mesh));

            if fill_rect.width() > 8.0 {
                p.line_segment(
                    [
                        pos2(fill_rect.left() + 2.0, fill_rect.top() + 0.8),
                        pos2(fill_rect.right() - 2.0, fill_rect.top() + 0.8),
                    ],
                    Stroke::new(
                        0.9_f32,
                        palette::with_alpha(crate::theme::active_palette().specular_rim, 95),
                    ),
                );
            }

            let pulse = 0.55 + 0.45 * (elapsed * 2.8).sin().abs();
            let bead = pos2(
                fill_rect.right().clamp(r.left() + 4.0, r.right() - 3.0),
                r.center().y,
            );
            p.circle_filled(
                bead,
                8.2 + pulse * 1.6,
                palette::with_alpha(tip_col, (56.0 * pulse) as u8),
            );
            p.circle_filled(bead, 4.8, palette::with_alpha(tip_col, 195));
            p.circle_filled(bead, 2.5, crate::theme::active_palette().specular_rim);
        }
    }

    // 3. 70% 琥珀警戒与 85% 柔红干预精细虚线警戒标
    let x70 = r.left() + r.width() * 0.70;
    let x85 = r.left() + r.width() * 0.85;
    paint_dashed_line(
        p,
        pos2(x70, r.top() - 3.0),
        pos2(x70, r.bottom() + 3.0),
        2.4,
        2.0,
        Stroke::new(
            1.2_f32,
            palette::with_alpha(crate::theme::active_palette().semantic_warn, 215),
        ),
    );
    paint_dashed_line(
        p,
        pos2(x85, r.top() - 3.0),
        pos2(x85, r.bottom() + 3.0),
        2.4,
        2.0,
        Stroke::new(
            1.2_f32,
            palette::with_alpha(crate::theme::active_palette().semantic_err, 225),
        ),
    );
    if show_threshold_labels {
        p.text(
            pos2(x70, alloc_r.top() + 5.0),
            Align2::CENTER_CENTER,
            "70%",
            FontId::proportional(12.0),
            palette::with_alpha(crate::theme::active_palette().semantic_warn, 205),
        );
        p.text(
            pos2(x85, alloc_r.top() + 5.0),
            Align2::CENTER_CENTER,
            "85%",
            FontId::proportional(12.0),
            palette::with_alpha(crate::theme::active_palette().semantic_err, 215),
        );
    }
}

fn sample_gradient_stops(stops: &[(f32, Color32)], t: f32) -> Color32 {
    let clamped = t.clamp(0.0, 1.0);
    for w in stops.windows(2) {
        let (t0, c0) = w[0];
        let (t1, c1) = w[1];
        if clamped <= t1 {
            let local = ((clamped - t0) / (t1 - t0).max(1e-4)).clamp(0.0, 1.0);
            return palette::mix_color(c0, c1, local, 255);
        }
    }
    stops
        .last()
        .map(|s| s.1)
        .unwrap_or(crate::theme::active_palette().semantic_ok)
}

fn huanqi_level_color(lvl: &str) -> Color32 {
    match lvl.to_ascii_lowercase().as_str() {
        "intervene" | "emergency" | "bad" | "error" | "critical" => {
            crate::theme::active_palette().semantic_err
        }
        "warn" | "watch" | "hot" => crate::theme::active_palette().semantic_warn,
        "ok" | "clean" | "healthy" => crate::theme::active_palette().semantic_ok,
        _ => active_palette().accent_secondary,
    }
}

fn diagnose_kind_label(kind: &str) -> &'static str {
    match kind {
        "spin" => "绕圈 (spin)",
        "repeat" => "重复 (repeat)",
        "empty" => "空转 (empty)",
        "dup" => "重影 (dup)",
        _ => "候选段",
    }
}

fn diagnose_kind_color(kind: &str) -> Color32 {
    let tp = active_palette();
    match kind {
        "spin" => crate::theme::active_palette().semantic_err,
        "repeat" => crate::theme::active_palette().semantic_warn,
        "empty" => tp.accent_primary,
        "dup" => tp.accent_secondary,
        _ => crate::theme::active_palette().accent_highlight,
    }
}

fn organ_level_color(lvl: &str) -> Color32 {
    match lvl.to_ascii_lowercase().as_str() {
        "ok" | "healthy" => crate::theme::active_palette().semantic_ok,
        "warn" | "watch" => crate::theme::active_palette().semantic_warn,
        "bad" | "error" | "emergency" => crate::theme::active_palette().semantic_err,
        _ => active_palette().accent_secondary,
    }
}

fn organ_level_label(lvl: &str) -> &'static str {
    match lvl.to_ascii_lowercase().as_str() {
        "ok" | "healthy" => "正常",
        "warn" | "watch" => "告警",
        "emergency" => "紧急",
        "bad" | "error" => "异常",
        _ => "观测",
    }
}

fn extract_budget_str(val: Option<&Value>) -> Option<String> {
    let obj = val?.as_object()?;
    let used = obj
        .get("todayRuns")
        .or_else(|| obj.get("runsToday"))
        .or_else(|| obj.get("used"))
        .and_then(|x| x.as_u64());
    let limit = obj
        .get("dailyBudget")
        .or_else(|| obj.get("maxDailyRuns"))
        .or_else(|| obj.get("budget"))
        .or_else(|| obj.get("limit"))
        .and_then(|x| x.as_u64());
    match (used, limit) {
        (Some(u), Some(l)) => Some(format!("{u} / {l} 次")),
        (None, Some(l)) => Some(format!("上限 {l} 次/日")),
        (Some(u), None) => Some(format!("今日 {u} 次")),
        (None, None) => None,
    }
}

fn compute_vital_health(
    online: bool,
    health: Option<&HealthResponse>,
    status: Option<&StatusResponse>,
) -> (f32, String, Color32) {
    if !online {
        return (
            0.0,
            "离线".to_string(),
            crate::theme::active_palette().semantic_err,
        );
    }
    let mut score = 0.55_f32;
    if let Some(k) = health.and_then(|h| h.kernel.as_ref()) {
        let has_err = k
            .last_error
            .as_deref()
            .map(str::trim)
            .is_some_and(|s| !s.is_empty());
        if k.ready && k.built != Some(false) && k.building != Some(true) && !has_err {
            score += 0.15;
        } else if k.ready || k.building == Some(true) {
            score += 0.07;
        }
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
        crate::theme::active_palette().semantic_ok
    } else if clamped >= 0.55 {
        crate::theme::active_palette().semantic_warn
    } else {
        crate::theme::active_palette().semantic_err
    };
    (
        clamped,
        format!("{}%", (clamped * 100.0).round() as u32),
        col,
    )
}

fn render_watermark_slot(
    ui: &mut Ui,
    title: &str,
    pct: Option<f64>,
    sub: Option<&str>,
    why: Option<&str>,
    fixed_color: Option<Color32>,
    elapsed: f32,
) {
    let tp = active_palette();
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.horizontal(|ui| {
            ui.label(RichText::new(title).size(12.0).color(tp.text_muted));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if let Some(v) = pct {
                    let col = fixed_color.unwrap_or_else(|| watermark_color(v));
                    ui.label(crate::ui_kit::bold_text(format!("{v:.1}%"), 20.0, col));
                } else {
                    ui.label(crate::ui_kit::bold_text("无读数", 14.0, tp.text_muted));
                }
            });
        });
        paint_aurora_watermark_ruler(ui, pct, fixed_color, elapsed, true);
        if let Some(s) = sub.filter(|x| !x.trim().is_empty()) {
            ui.label(RichText::new(s).size(12.0).color(tp.text_secondary));
        }
        if let Some(w) = why.filter(|x| !x.trim().is_empty()) {
            ui.label(RichText::new(w).size(12.0).color(tp.text_muted));
        }
    });
}

fn render_host_matrix_card(ui: &mut Ui, host: &HarnessHostItem, loaded: bool, elapsed: f32) {
    let tp = active_palette();
    let state = host.link_state();
    let (accent, state_text, pulsing, icon) = if !loaded {
        (tp.text_muted, "待同步", false, IconKind::RefreshSync)
    } else {
        match state {
            HostLinkState::Connected => (
                crate::theme::active_palette().semantic_ok,
                "控制通道在线",
                true,
                IconKind::Check,
            ),
            HostLinkState::InstalledOnly => (
                crate::theme::active_palette().semantic_warn,
                "本机已安装·未接入",
                false,
                IconKind::Warn,
            ),
            HostLinkState::NotInstalled => (tp.text_muted, "未检测到", false, IconKind::Layers),
        }
    };

    themed_glass_card(ui, Some(accent), |ui| {
        ui.set_min_height(106.0);
        ui.horizontal(|ui| {
            render_icon_disc(ui, icon, accent, 26.0, elapsed);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.label(crate::ui_kit::bold_text(&host.name, 14.0, tp.text_primary));
                let sub = host
                    .vendor
                    .as_deref()
                    .map(|v| format!("{} · {}", host.id, v))
                    .unwrap_or_else(|| host.id.clone());
                ui.label(RichText::new(sub).size(12.0).color(tp.text_muted));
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
                    crate::theme::active_palette().semantic_ok
                } else {
                    tp.text_muted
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
                    crate::theme::active_palette().semantic_warn
                } else {
                    tp.text_muted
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
                .size(12.0)
                .color(tp.text_secondary),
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
    let tp = active_palette();
    let (status_col, status_txt, pulsing) = if !online {
        (tp.text_muted, "离线", false)
    } else {
        match layer.and_then(|l| l.level.as_deref()) {
            Some("error") => (crate::theme::active_palette().semantic_err, "异常", false),
            Some("warn") => (crate::theme::active_palette().semantic_warn, "告警", false),
            Some("ok") => (crate::theme::active_palette().semantic_ok, "健康", true),
            _ => (base_col, "待同步", false),
        }
    };

    themed_glass_card(ui, Some(status_col), |ui| {
        ui.set_min_height(132.0);
        ui.horizontal(|ui| {
            render_inline_icon(ui, icon, 15.0, base_col, elapsed);
            ui.label(crate::ui_kit::bold_text(label, 12.5, tp.text_primary));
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
                    .size(12.0)
                    .color(tp.text_muted),
                );
            }
            ui.add_space(4.0);
            if l.items.is_empty() {
                ui.label(RichText::new("无读数").size(12.5).color(tp.text_muted));
            } else {
                for it in l.items.iter().take(4) {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&it.label).size(12.0).color(tp.text_secondary));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let val = it.display_value();
                            let lbl_resp = ui.add(
                                egui::Label::new(crate::ui_kit::bold_text(
                                    val.clone(),
                                    11.0,
                                    if it.na {
                                        crate::theme::active_palette().semantic_warn
                                    } else {
                                        tp.text_primary
                                    },
                                ))
                                .truncate(),
                            );
                            if val.chars().count() > 24 {
                                lbl_resp.on_hover_text(val);
                            }
                        });
                    });
                }
            }
        } else {
            ui.add_space(10.0);
            ui.label(
                RichText::new("无读数 · 等待 /api/status 遥测")
                    .size(12.0)
                    .color(tp.text_muted),
            );
        }
    });
}

fn watermark_color(pct: f64) -> Color32 {
    if pct >= 85.0 {
        crate::theme::active_palette().semantic_err
    } else if pct >= 70.0 {
        crate::theme::active_palette().semantic_warn
    } else {
        crate::theme::active_palette().semantic_ok
    }
}

#[cfg(test)]
mod vital_p1_tests {
    use super::*;
    use crate::models::KernelHealth;

    #[test]
    fn test_vital_health_distinguishes_kernel_built_false_and_building() {
        let mut h_built = HealthResponse {
            ok: true,
            llm_usable: Some(true),
            kernel: Some(KernelHealth {
                available: true,
                ready: true,
                built: Some(true),
                building: Some(false),
                rows: Some(12000),
                last_error: None,
                ..Default::default()
            }),
            ..Default::default()
        };
        let (r_full, _, _) = compute_vital_health(true, Some(&h_built), None);

        // ready: true 但 built: false 不得享有完整建库健康分
        h_built.kernel.as_mut().unwrap().built = Some(false);
        h_built.kernel.as_mut().unwrap().last_error = Some("index build interrupted".to_string());
        let (r_unbuilt, _, _) = compute_vital_health(true, Some(&h_built), None);
        assert!(
            r_unbuilt < r_full,
            "unbuilt kernel ({r_unbuilt}) must score lower than fully built kernel ({r_full})"
        );

        // 无头渲染所有三种 kernel 状态（building / built:false+error / ready+built:true）
        let api = ApiHub::new("http://127.0.0.1:7310".to_string(), None).unwrap();
        let ctx = egui::Context::default();
        crate::theme::apply_theme_for(&ctx, crate::theme::active_theme());
        for (built, building, err) in [
            (Some(false), Some(true), None),
            (
                Some(false),
                Some(false),
                Some("FTS rebuild pending".to_string()),
            ),
            (Some(true), Some(false), None),
        ] {
            let h = HealthResponse {
                ok: true,
                kernel: Some(KernelHealth {
                    available: true,
                    ready: true,
                    rows: Some(42),
                    built,
                    building,
                    last_error: err,
                    ..Default::default()
                }),
                ..Default::default()
            };
            let out = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    render_vital_panel(
                        ui,
                        &api,
                        true,
                        Some(10),
                        &[10.0, 12.0],
                        Some(&h),
                        None,
                        None,
                        1.0,
                    );
                });
            });
            assert!(!out.shapes.is_empty());
        }
    }
}
