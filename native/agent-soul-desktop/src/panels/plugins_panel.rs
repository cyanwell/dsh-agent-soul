use super::{
    draw_aurora_progress, ellipse_pts, paint_bezier_comet, paint_canvas_latency_badge,
    paint_canvas_pill, paint_canvas_tech_grid, paint_glow_core_orb, paint_starfield_dots,
    quad_bezier_points, render_chip_badge, render_empty_glass_notice, render_icon_disc,
    render_inline_icon, render_kpi_glass_tile, render_mini_stat, render_panel_header,
    render_section_title, themed_glass_card, truncate_chars, PanelsState,
};
use crate::api::ApiHub;
use crate::models::{
    DshTurboStatusResponse, DualCoreStatusResponse, HarnessStatusResponse, PluginItem,
};
use crate::theme::{active_palette, palette};
use crate::ui_kit::{
    action_pill_button, paint_glass_panel, paint_icon, paint_metric_ring, status_beacon, IconKind,
};
use egui::{
    pos2, vec2, Align, Align2, CornerRadius, FontId, Frame, Layout, Margin, RichText, ScrollArea,
    Sense, Shape, Stroke, Ui,
};

// ════════════════════════════════════════════════════════════════════════════
// ③ 微内核插件工坊 (`Plugins`)
// ════════════════════════════════════════════════════════════════════════════

fn resolve_plugin_native_panel(p: &PluginItem) -> Option<&str> {
    if let Some(np) =
        p.ui.as_ref()
            .and_then(|u| u.native_panel.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
    {
        return Some(np);
    }
    let id_lower = p.id.trim().to_ascii_lowercase();
    match id_lower.as_str() {
        "dejavu" => Some("dejavu"),
        "agent-committee" | "committee" => Some("committee"),
        "always-on-intent" | "always_on_intent" => Some("always-on-intent"),
        "peer-watchdog" | "dualcore" => Some("dualcore"),
        "cognitive" => Some("cognitive"),
        "team" => Some("team"),
        "federation" => Some("federation"),
        "echo" => Some("echo"),
        "vital" => Some("vital"),
        _ if id_lower.contains("aurabot") => Some("aurabot"),
        _ => None,
    }
}

fn resolve_plugin_web_url(p: &PluginItem) -> Option<String> {
    if let Some(url) =
        p.ui.as_ref()
            .and_then(|u| u.web_url.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
    {
        return Some(url.to_string());
    }
    let expected_ui = format!("/api/p/{}/ui", p.id.trim());
    let is_get_route = |method: &str| {
        let m = method.trim().to_ascii_uppercase();
        m.is_empty()
            || m == "GET"
            || m == "*"
            || m == "ALL"
            || m.split(',').any(|x| x.trim() == "GET")
    };
    if let Some(r) = p.routes.iter().find(|r| {
        is_get_route(&r.method)
            && (r.pattern.trim() == expected_ui
                || r.pattern.trim().trim_end_matches('/') == expected_ui)
    }) {
        return Some(r.pattern.trim().to_string());
    }
    p.routes
        .iter()
        .find(|r| {
            let pat = r.pattern.trim();
            is_get_route(&r.method)
                && pat.starts_with("/api/p/")
                && (pat.ends_with("/ui") || pat.ends_with("/ui/"))
        })
        .map(|r| r.pattern.trim().to_string())
}

fn native_panel_icon(target: &str) -> IconKind {
    match target.trim().to_ascii_lowercase().as_str() {
        "dejavu" | "cognitive" => IconKind::EyeDejaVu,
        "always-on-intent" | "always_on_intent" => IconKind::Sparkles,
        "committee" | "team" => IconKind::CommitteeGroup,
        "aurabot" | "events" => IconKind::VoiceWave,
        "dualcore" => IconKind::DualCoreShield,
        "federation" => IconKind::FederationMesh,
        "echo" => IconKind::SearchEcho,
        "vital" => IconKind::VitalPulse,
        _ => IconKind::PluginCube,
    }
}

pub fn render_plugins_panel(ui: &mut Ui, api: &ApiHub, state: &mut PanelsState, elapsed: f32) {
    let tp = active_palette();

    render_panel_header(
        ui,
        IconKind::PluginCube,
        "微内核插件工坊与时光机",
        "热插拔能力生态、动态工具与路由装配、一键快照回滚",
        tp.accent_primary,
        elapsed,
        |ui| {
            if action_pill_button(
                ui,
                Some(IconKind::RefreshSync),
                "刷新插件",
                tp.accent_secondary,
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
                crate::theme::active_palette().semantic_warn,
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
                        RichText::new(format!("加载插件失败: {err}"))
                            .size(12.5)
                            .color(crate::theme::active_palette().semantic_err),
                    );
                });
            },
        );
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
        themed_glass_card(
            &mut cols[0],
            Some(crate::theme::active_palette().semantic_ok),
            |ui| {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(64.0, 64.0), Sense::hover());
                    paint_metric_ring(
                        ui.painter(),
                        r.center(),
                        27.0,
                        active_ratio,
                        crate::theme::active_palette().semantic_ok,
                        4.5,
                        "活跃率",
                        &format!("{active_cnt}/{total_cnt}"),
                    );
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new("已装微内核插件")
                                .size(11.0)
                                .color(tp.text_muted),
                        );
                        ui.label(crate::ui_kit::bold_text(
                            format!("{active_cnt} 活跃"),
                            16.0,
                            crate::theme::active_palette().semantic_ok,
                        ));
                        ui.label(
                            RichText::new(format!("停用 {disabled_cnt} · 故障 {faulted_cnt}"))
                                .size(11.0)
                                .color(if faulted_cnt > 0 {
                                    crate::theme::active_palette().semantic_err
                                } else {
                                    tp.text_secondary
                                }),
                        );
                    });
                });
            },
        );
        render_kpi_glass_tile(
            &mut cols[1],
            IconKind::PluginCube,
            "动态装配工具",
            &format!("{dyn_tools}"),
            &format!("MCP 动态工具 {dyn_mcp}"),
            tp.accent_primary,
            elapsed,
        );
        render_kpi_glass_tile(
            &mut cols[2],
            IconKind::FederationMesh,
            "热挂动态路由",
            &format!("{dyn_routes}"),
            "零重启 HTTP 路由槽",
            tp.accent_secondary,
            elapsed,
        );
        render_kpi_glass_tile(
            &mut cols[3],
            IconKind::Layers,
            "时光机快照",
            &format!("{}", state.snapshots.len()),
            "任意节点秒级回滚",
            crate::theme::active_palette().semantic_warn,
            elapsed,
        );
    });

    ui.add_space(12.0);

    // 主区域：左 62% 插件网格卡片流，右 38% 灵魂时光机快照时间轴
    let total_w = ui.available_width();
    let left_w = (total_w * 0.62).max(360.0);
    let right_w = (total_w - left_w - 14.0).max(240.0);

    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(
            vec2(left_w, ui.available_height()),
            Layout::top_down(Align::LEFT),
            |ui| {
                render_section_title(
                    ui,
                    IconKind::PluginCube,
                    "微内核插件网格",
                    tp.accent_primary,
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
                                tp.accent_primary,
                                elapsed,
                            );
                            return;
                        };
                        if pv.plugins.is_empty() {
                            render_empty_glass_notice(
                                ui,
                                IconKind::PluginCube,
                                "当前尚未装载微内核插件。",
                                tp.accent_primary,
                                elapsed,
                            );
                            return;
                        }
                        for pair in pv.plugins.chunks(2) {
                            ui.columns(pair.len(), |cols| {
                                for (i, p) in pair.iter().enumerate() {
                                    let st_col = match p.status.as_str() {
                                        "active" => crate::theme::active_palette().semantic_ok,
                                        "faulted" => crate::theme::active_palette().semantic_err,
                                        "disabled" => tp.text_muted,
                                        _ => crate::theme::active_palette().semantic_warn,
                                    };
                                    themed_glass_card(&mut cols[i], Some(st_col), |ui| {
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
                                                    crate::ui_kit::bold_text(&p.name, 14.0, tp.text_primary),
                                                );
                                                ui.label(
                                                    RichText::new(format!(
                                                        "{} · v{} · {}",
                                                        p.id, p.version, p.source
                                                    ))
                                                    .size(11.0)
                                                    .color(tp.text_muted),
                                                );
                                            });
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    status_beacon(
                                                        ui,
                                                        &p.status,
                                                        st_col,
                                                        p.status == "active",
                                                        elapsed,
                                                    );
                                                },
                                            );
                                        });

                                        ui.add_space(6.0);
                                        if !p.description.is_empty() {
                                            ui.label(
                                                RichText::new(truncate_chars(&p.description, 88))
                                                    .size(11.0)
                                                    .color(tp.text_secondary),
                                            );
                                            ui.add_space(5.0);
                                        }

                                        ui.horizontal_wrapped(|ui| {
                                            render_chip_badge(
                                                ui,
                                                &format!("rev {}", p.rev),
                                                tp.accent_primary,
                                            );
                                            render_chip_badge(
                                                ui,
                                                &format!("工具 {}", p.counts.tools),
                                                tp.accent_secondary,
                                            );
                                            render_chip_badge(
                                                ui,
                                                &format!("路由 {}", p.counts.routes),
                                                crate::theme::active_palette().accent_highlight,
                                            );
                                            render_chip_badge(
                                                ui,
                                                &format!("重载 {} 次", p.reload_count),
                                                tp.text_muted,
                                            );
                                        });

                                        if let Some(err) = p.last_error.as_deref() {
                                            ui.add_space(4.0);
                                            ui.label(
                                                RichText::new(format!("最近错误: {err}"))
                                                    .size(11.0)
                                                    .color(crate::theme::active_palette().semantic_err),
                                            );
                                        }

                                        ui.add_space(8.0);
                                        let native_panel = resolve_plugin_native_panel(p);
                                        let web_url = resolve_plugin_web_url(p);
                                        let has_ui_panel =
                                            native_panel.is_some() || web_url.is_some();
                                        let details_open =
                                            state.expanded_plugin_details.contains(&p.id);
                                        let mut toggle_details = false;

                                        ui.horizontal_wrapped(|ui| {
                                            if p.status == "active" {
                                                if let Some(np) = native_panel {
                                                    if action_pill_button(
                                                        ui,
                                                        Some(native_panel_icon(np)),
                                                        "打开面板",
                                                        crate::theme::active_palette().semantic_ok,
                                                        true,
                                                        elapsed,
                                                    )
                                                    .clicked()
                                                    {
                                                        state.pending_open_tab =
                                                            Some(np.to_string());
                                                    }
                                                    if let Some(ref wurl) = web_url {
                                                        if action_pill_button(
                                                            ui,
                                                            Some(IconKind::Galaxy),
                                                            "Web 面板",
                                                            tp.accent_primary,
                                                            false,
                                                            elapsed,
                                                        )
                                                        .clicked()
                                                        {
                                                            state.pending_open_url =
                                                                Some(wurl.clone());
                                                        }
                                                    }
                                                } else if let Some(ref wurl) = web_url {
                                                    if action_pill_button(
                                                        ui,
                                                        Some(IconKind::Galaxy),
                                                        "打开面板",
                                                        crate::theme::active_palette().semantic_ok,
                                                        true,
                                                        elapsed,
                                                    )
                                                    .clicked()
                                                    {
                                                        state.pending_open_url =
                                                            Some(wurl.clone());
                                                    }
                                                }
                                            }
                                            if !has_ui_panel || p.status != "active" {
                                                if action_pill_button(
                                                    ui,
                                                    Some(IconKind::Layers),
                                                    if details_open {
                                                        "收起详情"
                                                    } else {
                                                        "查看路由/工具"
                                                    },
                                                    tp.accent_primary,
                                                    details_open,
                                                    elapsed,
                                                )
                                                .clicked()
                                                {
                                                    toggle_details = true;
                                                }
                                            }
                                            if action_pill_button(
                                                ui,
                                                Some(IconKind::RefreshSync),
                                                "热重载",
                                                tp.accent_secondary,
                                                false,
                                                elapsed,
                                            )
                                            .clicked()
                                                && !state.plugin_busy
                                            {
                                                state.plugin_busy = true;
                                                api.plugin_action(
                                                    p.id.clone(),
                                                    "reload".to_string(),
                                                );
                                            }
                                            if p.enabled {
                                                if action_pill_button(
                                                    ui,
                                                    Some(IconKind::Close),
                                                    "停用",
                                                    crate::theme::active_palette().semantic_warn,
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
                                                crate::theme::active_palette().semantic_ok,
                                                true,
                                                elapsed,
                                            )
                                            .clicked()
                                                && !state.plugin_busy
                                            {
                                                state.plugin_busy = true;
                                                api.plugin_action(
                                                    p.id.clone(),
                                                    "enable".to_string(),
                                                );
                                            }
                                        });

                                        if toggle_details {
                                            if details_open {
                                                state.expanded_plugin_details.remove(&p.id);
                                            } else {
                                                state.expanded_plugin_details.insert(p.id.clone());
                                            }
                                        }

                                        if state.expanded_plugin_details.contains(&p.id) {
                                            ui.add_space(6.0);
                                            Frame::NONE
                                                .fill(palette::with_alpha(
                                                    tp.bg_input,
                                                    if tp.is_light { 220 } else { 168 },
                                                ))
                                                .stroke(Stroke::new(
                                                    0.8_f32,
                                                    palette::with_alpha(tp.border_glass, 145),
                                                ))
                                                .corner_radius(CornerRadius::same(8))
                                                .inner_margin(Margin::symmetric(10, 8))
                                                .show(ui, |ui| {
                                                    let has_any = !p.tools.is_empty()
                                                        || !p.mcp_tools.is_empty()
                                                        || !p.routes.is_empty();
                                                    if !has_any {
                                                        ui.label(
                                                            RichText::new(
                                                                "当前为后台服务插件，未注册工具、MCP 工具或 HTTP 路由。",
                                                            )
                                                            .size(11.0)
                                                            .color(tp.text_muted),
                                                        );
                                                        return;
                                                    }
                                                    if !p.tools.is_empty() {
                                                        ui.label(
                                                            crate::ui_kit::bold_text(
                                                                format!("动态工具 ({})", p.tools.len()),
                                                                11.0,
                                                                tp.accent_secondary,
                                                            ),
                                                        );
                                                        ui.horizontal_wrapped(|ui| {
                                                            for tool in &p.tools {
                                                                render_chip_badge(
                                                                    ui,
                                                                    tool,
                                                                    tp.accent_secondary,
                                                                );
                                                            }
                                                        });
                                                        ui.add_space(4.0);
                                                    }
                                                    if !p.mcp_tools.is_empty() {
                                                        ui.label(
                                                            crate::ui_kit::bold_text(
                                                                format!(
                                                                    "MCP 工具 ({})",
                                                                    p.mcp_tools.len()
                                                                ),
                                                                11.0,
                                                                tp.accent_primary,
                                                            ),
                                                        );
                                                        ui.horizontal_wrapped(|ui| {
                                                            for mtool in &p.mcp_tools {
                                                                render_chip_badge(
                                                                    ui,
                                                                    mtool,
                                                                    tp.accent_primary,
                                                                );
                                                            }
                                                        });
                                                        ui.add_space(4.0);
                                                    }
                                                    if !p.routes.is_empty() {
                                                        ui.label(
                                                            crate::ui_kit::bold_text(
                                                                format!(
                                                                    "HTTP 路由 ({})",
                                                                    p.routes.len()
                                                                ),
                                                                11.0,
                                                                tp.accent_highlight,
                                                            ),
                                                        );
                                                        for r in &p.routes {
                                                            let method = if r.method.trim().is_empty() {
                                                                "GET"
                                                            } else {
                                                                r.method.trim()
                                                            };
                                                            ui.label(
                                                                crate::ui_kit::mono_meta(
                                                                    format!(
                                                                        "{}  {}",
                                                                        method,
                                                                        r.pattern.trim()
                                                                    ),
                                                                    11.0,
                                                                    tp.text_secondary,
                                                                ),
                                                            );
                                                        }
                                                    }
                                                });
                                        }
                                    });
                                }
                            });
                            ui.add_space(8.0);
                        }
                    });
            },
        );

        ui.add_space(14.0);

        ui.allocate_ui_with_layout(
            vec2(right_w, ui.available_height()),
            Layout::top_down(Align::LEFT),
            |ui| {
                render_section_title(
                    ui,
                    IconKind::Layers,
                    "灵魂时光机快照时间轴",
                    crate::theme::active_palette().semantic_warn,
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
                                crate::theme::active_palette().semantic_warn,
                                elapsed,
                            );
                            return;
                        }
                        let snaps = state.snapshots.clone();
                        for (idx, snap) in snaps.iter().enumerate() {
                            let is_last = idx + 1 == snaps.len();
                            ui.horizontal_top(|ui| {
                                let (ax_r, _) =
                                    ui.allocate_exact_size(vec2(20.0, 66.0), Sense::hover());
                                let p = ui.painter();
                                let c = pos2(ax_r.center().x, ax_r.top() + 18.0);
                                if idx > 0 {
                                    p.line_segment(
                                        [pos2(c.x, ax_r.top()), pos2(c.x, c.y - 6.0)],
                                        Stroke::new(
                                            1.5_f32,
                                            palette::with_alpha(crate::theme::active_palette().semantic_warn, 130),
                                        ),
                                    );
                                }
                                if !is_last {
                                    p.line_segment(
                                        [pos2(c.x, c.y + 6.0), pos2(c.x, ax_r.bottom() + 10.0)],
                                        Stroke::new(
                                            1.5_f32,
                                            palette::with_alpha(crate::theme::active_palette().semantic_warn, 90),
                                        ),
                                    );
                                }
                                p.circle_filled(c, 7.5, palette::with_alpha(crate::theme::active_palette().semantic_warn, 44));
                                p.circle_filled(c, 3.8, crate::theme::active_palette().semantic_warn);
                                p.circle_filled(c, 1.5, crate::theme::active_palette().specular_rim);

                                ui.vertical(|ui| {
                                    themed_glass_card(ui, Some(crate::theme::active_palette().semantic_warn), |ui| {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                crate::ui_kit::mono_meta(&snap.id, 12.5, crate::theme::active_palette().semantic_warn),
                                            );
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    if action_pill_button(
                                                        ui,
                                                        Some(IconKind::RefreshSync),
                                                        "一键回滚",
                                                        crate::theme::active_palette().semantic_warn,
                                                        false,
                                                        elapsed,
                                                    )
                                                    .clicked()
                                                        && !state.plugin_busy
                                                    {
                                                        state.plugin_busy = true;
                                                        api.rollback_plugin_snapshot(
                                                            snap.id.clone(),
                                                        );
                                                    }
                                                },
                                            );
                                        });
                                        ui.label(
                                            RichText::new(format!(
                                                "原因: {}",
                                                snap.reason.as_deref().unwrap_or("—")
                                            ))
                                            .size(11.0)
                                            .color(tp.text_secondary),
                                        );
                                        ui.label(
                                            RichText::new(format!(
                                                "时间: {} · 插件 {}",
                                                snap.at.as_deref().unwrap_or("—"),
                                                snap.plugin_count
                                                    .map(|n| n.to_string())
                                                    .unwrap_or_else(|| "—".into())
                                            ))
                                            .size(11.0)
                                            .color(tp.text_muted),
                                        );
                                    });
                                });
                            });
                            ui.add_space(6.0);
                        }
                    });
            },
        );
    });
}

// ════════════════════════════════════════════════════════════════════════════
// ④ 原生 Harness & 双核自愈 (`Dual-Core`)
// ════════════════════════════════════════════════════════════════════════════

pub fn render_dualcore_panel(ui: &mut Ui, api: &ApiHub, state: &mut PanelsState, elapsed: f32) {
    let tp = active_palette();

    render_panel_header(
        ui,
        IconKind::DualCoreShield,
        "原生 Harness 与双核自愈台",
        "原生 GPU 双核拓扑星轨、完全体 Harness 运行态、Rust DSH Turbo 反代与 PeerWatchdog 看护",
        crate::theme::active_palette().semantic_warn,
        elapsed,
        |ui| {
            if action_pill_button(
                ui,
                Some(IconKind::RefreshSync),
                "刷新全部",
                tp.accent_secondary,
                false,
                elapsed,
            )
            .clicked()
            {
                api.fetch_harness_status();
                api.fetch_dsh_turbo_status();
                api.fetch_dualcore_status();
                api.fetch_mcp_hub_status();
            }
            if action_pill_button(
                ui,
                Some(IconKind::DualCoreShield),
                if state.dualcore_probing {
                    "探活中…"
                } else {
                    "一键双核探活"
                },
                crate::theme::active_palette().semantic_ok,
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
            themed_glass_card(ui, Some(tp.accent_secondary), |ui| {
                ui.horizontal(|ui| {
                    render_section_title(
                        ui,
                        IconKind::Galaxy,
                        "双核拓扑星轨 (AgentSoul Core / DSH Turbo & PeerWatchdog)",
                        tp.accent_secondary,
                        elapsed,
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let turbo_on = state.dsh_turbo.as_ref().map(|d| d.running).unwrap_or(false);
                        status_beacon(
                            ui,
                            if turbo_on {
                                "双轨加速在线"
                            } else {
                                "守护监听待命"
                            },
                            if turbo_on {
                                crate::theme::active_palette().semantic_ok
                            } else {
                                crate::theme::active_palette().semantic_warn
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
                themed_glass_card(&mut cols[0], Some(tp.accent_secondary), |ui| {
                    render_section_title(
                        ui,
                        IconKind::Sparkles,
                        "原生 Harness 完全体运行态",
                        tp.accent_secondary,
                        elapsed,
                    );
                    ui.add_space(8.0);
                    if let Some(hs) = &state.harness_status {
                        ui.horizontal_wrapped(|ui| {
                            render_chip_badge(
                                ui,
                                &format!("活跃回合 {}", hs.active_count),
                                if hs.active_count > 0 {
                                    crate::theme::active_palette().semantic_ok
                                } else {
                                    tp.accent_secondary
                                },
                            );
                            render_chip_badge(
                                ui,
                                &format!("内建工具 {}", hs.tool_count),
                                tp.accent_primary,
                            );
                            if let Some(sub) = &hs.subtasks {
                                render_chip_badge(
                                    ui,
                                    &format!(
                                        "子任务 运行 {} / 完成 {} / 总 {}",
                                        sub.running, sub.done, sub.total
                                    ),
                                    crate::theme::active_palette().accent_highlight,
                                );
                            }
                            if let Some(hub) = &hs.mcp_hub {
                                render_chip_badge(
                                    ui,
                                    &format!(
                                        "MCP Hub {}/{} ({} 工具)",
                                        hub.connected, hub.total, hub.total_tools
                                    ),
                                    crate::theme::active_palette().semantic_warn,
                                );
                            }
                        });

                        if let Some(st) = &hs.stats {
                            ui.add_space(8.0);
                            ui.columns(3, |s_cols| {
                                render_mini_stat(
                                    &mut s_cols[0],
                                    "累计回合",
                                    &st.total_turns.to_string(),
                                    tp.text_primary,
                                );
                                render_mini_stat(
                                    &mut s_cols[1],
                                    "Steer 纠偏",
                                    &st.total_steers.to_string(),
                                    tp.accent_secondary,
                                );
                                render_mini_stat(
                                    &mut s_cols[2],
                                    "中止 / 失败",
                                    &format!("{} / {}", st.aborted_turns, st.failed_turns),
                                    if st.failed_turns > 0 {
                                        crate::theme::active_palette().semantic_err
                                    } else {
                                        crate::theme::active_palette().semantic_ok
                                    },
                                );
                            });
                        }

                        if !hs.active_turns.is_empty() {
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new(format!(
                                    "当前活跃执行流 ({} 条)",
                                    hs.active_turns.len()
                                ))
                                .size(11.0)
                                .color(tp.text_muted),
                            );
                        }
                    } else {
                        ui.label(
                            RichText::new("正在同步 /api/harness/status 运行态…")
                                .size(11.0)
                                .color(tp.text_muted),
                        );
                    }
                });

                cols[0].add_space(10.0);

                // 左下：Rust DSH Turbo 极速反代卡
                let turbo_running = state.dsh_turbo.as_ref().map(|d| d.running).unwrap_or(false);
                themed_glass_card(
                    &mut cols[0],
                    Some(if turbo_running {
                        crate::theme::active_palette().semantic_ok
                    } else {
                        crate::theme::active_palette().semantic_warn
                    }),
                    |ui| {
                        ui.horizontal(|ui| {
                            render_section_title(
                                ui,
                                IconKind::Layers,
                                "Rust DSH Turbo 极速反代",
                                crate::theme::active_palette().semantic_ok,
                                elapsed,
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                status_beacon(
                                    ui,
                                    if turbo_running { "运行中" } else { "已停止" },
                                    if turbo_running {
                                        crate::theme::active_palette().semantic_ok
                                    } else {
                                        tp.text_muted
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
                                    crate::theme::active_palette().semantic_ok,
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
                                        .size(11.0)
                                        .color(tp.text_primary),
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
                                        .color(tp.text_secondary),
                                    );
                                    if let Some(note) = dt.note.as_deref() {
                                        ui.label(
                                            RichText::new(note).size(11.0).color(crate::theme::active_palette().semantic_warn),
                                        );
                                    }
                                });
                            });
                        } else {
                            ui.label(
                                RichText::new("正在同步 /api/dsh-turbo/status…")
                                    .size(11.0)
                                    .color(tp.text_muted),
                            );
                        }

                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("监听端口:").size(11.0).color(tp.text_muted));
                            crate::ui_kit::styled_stepper(
                                ui,
                                &mut state.turbo_listen_port,
                                1024..=65535,
                                1.0,
                                "",
                                tp.accent_primary,
                            );
                            ui.add_space(8.0);
                            ui.label(RichText::new("上游端口:").size(11.0).color(tp.text_muted));
                            crate::ui_kit::styled_stepper(
                                ui,
                                &mut state.turbo_upstream_port,
                                1024..=65535,
                                1.0,
                                "",
                                tp.accent_secondary,
                            );
                        });
                        ui.add_space(8.0);
                        ui.horizontal_wrapped(|ui| {
                            if action_pill_button(
                                ui,
                                Some(IconKind::Play),
                                "启动 Turbo",
                                crate::theme::active_palette().semantic_ok,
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
                                crate::theme::active_palette().semantic_err,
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
                                crate::theme::active_palette().semantic_warn,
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
                themed_glass_card(&mut cols[1], Some(tp.accent_primary), |ui| {
                    ui.horizontal(|ui| {
                        render_section_title(
                            ui,
                            IconKind::DualCoreShield,
                            "双核互备自愈看护 (PeerWatchdog)",
                            tp.accent_primary,
                            elapsed,
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if let Some(pol) = state
                                .dualcore
                                .as_ref()
                                .and_then(|d| d.host_mutation_policy.as_deref())
                            {
                                render_chip_badge(ui, pol, tp.accent_primary);
                            }
                        });
                    });
                    ui.add_space(8.0);

                    if let Some(err) = state.dualcore_error.as_deref() {
                        ui.label(
                            RichText::new(format!("读取失败: {err}"))
                                .size(12.5)
                                .color(crate::theme::active_palette().semantic_err),
                        );
                    }

                    if let Some(dc) = &state.dualcore {
                        let peers = dc.peer_list();
                        if peers.is_empty() {
                            ui.label(
                                RichText::new("当前暂无受监控对端节点。")
                                    .size(11.0)
                                    .color(tp.text_muted),
                            );
                        } else {
                            for p in peers {
                                let col = match p.state.as_str() {
                                    "healthy" => crate::theme::active_palette().semantic_ok,
                                    "degraded" => crate::theme::active_palette().semantic_warn,
                                    "healing" => tp.accent_secondary,
                                    "circuit-open" => crate::theme::active_palette().semantic_err,
                                    _ => tp.text_muted,
                                };
                                Frame::NONE
                                    .fill(palette::mix_color(tp.bg_input, col, 0.06, 215))
                                    .stroke(Stroke::new(1.0_f32, palette::with_alpha(col, 118)))
                                    .corner_radius(CornerRadius::same(12))
                                    .inner_margin(Margin::same(11))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                crate::ui_kit::bold_text(format!("{} ({})", p.name, p.id), 12.5, tp.text_primary),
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
                                                    crate::theme::active_palette().semantic_err,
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
                                                .color(tp.text_secondary),
                                            );
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    ui.label(
                                                        crate::ui_kit::bold_text(
                                                            p.last_latency_ms
                                                                .map(|m| format!("{m}ms"))
                                                                .unwrap_or_else(|| "无读数".into()),
                                                            11.0,
                                                            col,
                                                        ),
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
                                            .size(11.0)
                                            .color(tp.text_muted),
                                        );
                                        if let Some(err) = p.last_error.as_deref() {
                                            ui.label(
                                                RichText::new(format!("最近探测: {err}"))
                                                    .size(11.0)
                                                    .color(crate::theme::active_palette().semantic_warn),
                                            );
                                        }
                                    });
                                ui.add_space(7.0);
                            }
                        }

                        if !dc.recent_incidents.is_empty() {
                            ui.add_space(4.0);
                            ui.label(
                                crate::ui_kit::bold_text(format!(
                                    "最近看护事件 ({} 条)",
                                    dc.recent_incidents.len()
                                ), 11.0, tp.text_muted),
                            );
                        }
                    } else {
                        ui.label(
                            RichText::new("正在同步双核自愈看护状态…")
                                .size(11.0)
                                .color(tp.text_muted),
                        );
                    }
                });
            });

            // ── 全宽新增：MCP Client Hub 外部服务器管理暗玻璃区 ──────────────
            ui.add_space(12.0);
            render_mcp_hub_section(ui, api, state, elapsed);
        });
}

fn render_mcp_hub_section(ui: &mut Ui, api: &ApiHub, state: &mut PanelsState, elapsed: f32) {
    let tp = active_palette();
    let mut reconnect_id: Option<String> = None;
    let mut disconnect_id: Option<String> = None;
    let mut remove_id: Option<String> = None;
    let mut add_spec: Option<serde_json::Value> = None;

    themed_glass_card(ui, Some(tp.accent_highlight), |ui| {
        ui.horizontal_wrapped(|ui| {
            render_section_title(
                ui,
                IconKind::PluginCube,
                "MCP Client Hub 外部服务器管理",
                tp.accent_highlight,
                elapsed,
            );
            if let Some(hub) = &state.mcp_hub {
                render_chip_badge(ui, &format!("总计 {}", hub.total), tp.text_primary);
                render_chip_badge(ui, &format!("已连接 {}", hub.connected), tp.semantic_ok);
                let err_n = hub.error_count();
                render_chip_badge(
                    ui,
                    &format!("异常 {err_n}"),
                    if err_n > 0 {
                        tp.semantic_err
                    } else {
                        tp.text_muted
                    },
                );
                render_chip_badge(
                    ui,
                    &format!("已断开 {}", hub.disconnected),
                    tp.semantic_warn,
                );
                render_chip_badge(
                    ui,
                    &format!("外部工具 {}", hub.total_tools),
                    tp.accent_primary,
                );
            } else if let Some(hb) = state
                .harness_status
                .as_ref()
                .and_then(|h| h.mcp_hub.as_ref())
            {
                render_chip_badge(
                    ui,
                    &format!("已连接 {}/{}", hb.connected, hb.total),
                    tp.semantic_ok,
                );
                render_chip_badge(
                    ui,
                    &format!("外部工具 {}", hb.total_tools),
                    tp.accent_primary,
                );
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if action_pill_button(
                    ui,
                    Some(IconKind::RefreshSync),
                    if state.mcp_hub_busy {
                        "同步中…"
                    } else {
                        "刷新 MCP Hub"
                    },
                    tp.accent_highlight,
                    false,
                    elapsed,
                )
                .clicked()
                    && !state.mcp_hub_busy
                {
                    state.mcp_hub_busy = true;
                    state.mcp_hub_error = None;
                    api.fetch_mcp_hub_status();
                }

                if action_pill_button(
                    ui,
                    Some(if state.mcp_add_open {
                        IconKind::Close
                    } else {
                        IconKind::Sparkles
                    }),
                    if state.mcp_add_open {
                        "收起表单"
                    } else {
                        "新增 MCP Server"
                    },
                    tp.accent_primary,
                    !state.mcp_add_open,
                    elapsed,
                )
                .clicked()
                {
                    state.mcp_add_open = !state.mcp_add_open;
                    state.mcp_add_error = None;
                }
            });
        });

        // ── 新增外部 MCP Server 表单卡片（对接 POST /api/harness/mcp-servers）──
        if state.mcp_add_open {
            ui.add_space(8.0);
            Frame::NONE
                .fill(palette::mix_color(
                    tp.surface_2,
                    tp.accent_primary,
                    0.05,
                    232,
                ))
                .stroke(Stroke::new(
                    1.0_f32,
                    palette::with_alpha(tp.accent_primary, 130),
                ))
                .corner_radius(CornerRadius::same(if tp.use_chamfer { 4 } else { 11 }))
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(crate::ui_kit::bold_text(
                            "接入外部 MCP 服务器",
                            12.5,
                            tp.text_primary,
                        ));
                        ui.label(RichText::new("传输协议:").size(11.0).color(tp.text_muted));
                        for proto in ["stdio", "http", "sse"] {
                            let active = state.mcp_add_transport == proto;
                            if crate::ui_kit::interactive_chip(
                                ui,
                                &tp,
                                proto,
                                active,
                                tp.accent_primary,
                            )
                            .clicked()
                            {
                                state.mcp_add_transport = proto.to_string();
                            }
                        }
                    });
                    ui.add_space(7.0);
                    ui.columns(2, |cols| {
                        cols[0].label(
                            RichText::new("服务器标识 (ID，必填，字母/数字/连字符)")
                                .size(11.0)
                                .color(tp.text_secondary),
                        );
                        cols[0].add(
                            egui::TextEdit::singleline(&mut state.mcp_add_id)
                                .hint_text("例如 filesystem / github-mcp")
                                .desired_width(f32::INFINITY),
                        );
                        cols[1].label(
                            RichText::new("显示名称 (可选)")
                                .size(11.0)
                                .color(tp.text_secondary),
                        );
                        cols[1].add(
                            egui::TextEdit::singleline(&mut state.mcp_add_name)
                                .hint_text("例如 本地文件工具集")
                                .desired_width(f32::INFINITY),
                        );
                    });
                    ui.add_space(6.0);
                    let is_stdio = state.mcp_add_transport == "stdio";
                    ui.label(
                        RichText::new(if is_stdio {
                            "启动命令 (command，必填)"
                        } else {
                            "服务端地址 (URL，必填)"
                        })
                        .size(11.0)
                        .color(tp.text_secondary),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut state.mcp_add_target)
                            .hint_text(if is_stdio {
                                "例如 npx 或 node"
                            } else {
                                "例如 http://127.0.0.1:8080/mcp"
                            })
                            .desired_width(f32::INFINITY),
                    );
                    if is_stdio {
                        ui.add_space(6.0);
                        ui.columns(2, |cols| {
                            cols[0].label(
                                RichText::new("命令参数 (args，空格或换行分隔)")
                                    .size(11.0)
                                    .color(tp.text_secondary),
                            );
                            cols[0].add(
                                egui::TextEdit::singleline(&mut state.mcp_add_args)
                                    .hint_text(
                                        "例如 -y @modelcontextprotocol/server-filesystem D:/work",
                                    )
                                    .desired_width(f32::INFINITY),
                            );
                            cols[1].label(
                                RichText::new("环境变量 (可选，逗号或换行分隔 KEY=VAL)")
                                    .size(11.0)
                                    .color(tp.text_secondary),
                            );
                            cols[1].add(
                                egui::TextEdit::singleline(&mut state.mcp_add_env)
                                    .hint_text("例如 LOG_LEVEL=info")
                                    .desired_width(f32::INFINITY),
                            );
                        });
                    }
                    if let Some(err) = state.mcp_add_error.as_deref() {
                        ui.add_space(5.0);
                        ui.label(RichText::new(err).size(11.0).color(tp.semantic_err));
                    }
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if action_pill_button(
                            ui,
                            Some(IconKind::Check),
                            if state.mcp_hub_busy {
                                "连接中…"
                            } else {
                                "添加并连接"
                            },
                            tp.semantic_ok,
                            !state.mcp_hub_busy,
                            elapsed,
                        )
                        .clicked()
                            && !state.mcp_hub_busy
                        {
                            let id = state.mcp_add_id.trim();
                            let target = state.mcp_add_target.trim();
                            if id.is_empty() {
                                state.mcp_add_error = Some("请填写服务器标识 (ID)".to_string());
                            } else if target.is_empty() {
                                state.mcp_add_error = Some(if is_stdio {
                                    "请填写 stdio 启动命令".to_string()
                                } else {
                                    "请填写服务器 URL".to_string()
                                });
                            } else {
                                state.mcp_add_error = None;
                                let mut obj = serde_json::Map::new();
                                obj.insert("id".into(), serde_json::json!(id));
                                let name = state.mcp_add_name.trim();
                                obj.insert(
                                    "name".into(),
                                    serde_json::json!(if name.is_empty() { id } else { name }),
                                );
                                obj.insert(
                                    "transport".into(),
                                    serde_json::json!(state.mcp_add_transport),
                                );
                                if is_stdio {
                                    obj.insert("command".into(), serde_json::json!(target));
                                    let args: Vec<String> = state
                                        .mcp_add_args
                                        .split_whitespace()
                                        .map(str::to_string)
                                        .collect();
                                    obj.insert("args".into(), serde_json::json!(args));
                                    let mut env_map = serde_json::Map::new();
                                    for item in state.mcp_add_env.split([',', '\n']) {
                                        if let Some((k, v)) = item.trim().split_once('=') {
                                            let kk = k.trim();
                                            if !kk.is_empty() {
                                                env_map.insert(
                                                    kk.to_string(),
                                                    serde_json::json!(v.trim()),
                                                );
                                            }
                                        }
                                    }
                                    if !env_map.is_empty() {
                                        obj.insert(
                                            "env".into(),
                                            serde_json::Value::Object(env_map),
                                        );
                                    }
                                } else {
                                    obj.insert("url".into(), serde_json::json!(target));
                                }
                                add_spec = Some(serde_json::Value::Object(obj));
                            }
                        }
                        if action_pill_button(
                            ui,
                            Some(IconKind::Close),
                            "取消",
                            tp.text_muted,
                            false,
                            elapsed,
                        )
                        .clicked()
                        {
                            state.mcp_add_open = false;
                            state.mcp_add_error = None;
                        }
                    });
                });
        }

        if let Some(err) = state.mcp_hub_error.as_deref() {
            ui.add_space(6.0);
            ui.label(
                RichText::new(format!("MCP Hub 状态提示: {err}"))
                    .size(11.0)
                    .color(tp.semantic_warn),
            );
        }

        ui.add_space(8.0);

        if let Some(hub) = &state.mcp_hub {
            if hub.servers.is_empty() {
                render_empty_glass_notice(
                    ui,
                    IconKind::PluginCube,
                    "当前尚未挂载外部 MCP 服务器；接入外部 MCP Server 后可在此实时查看连接态、工具清单并一键重连或断开。",
                    crate::theme::active_palette().accent_highlight,
                    elapsed,
                );
            } else {
                for row in hub.servers.chunks(2) {
                    let n = row.len().max(1);
                    ui.columns(n, |cols| {
                        for (idx, srv) in row.iter().enumerate() {
                            let st_col = match srv.status.as_str() {
                                "connected" | "online" | "ready" => {
                                    crate::theme::active_palette().semantic_ok
                                }
                                "connecting" | "reconnecting" => tp.accent_secondary,
                                "error" | "failed" => crate::theme::active_palette().semantic_err,
                                _ => crate::theme::active_palette().semantic_warn,
                            };
                            let is_connected = srv.status == "connected" || srv.status == "online";
                            Frame::NONE
                                .fill(palette::mix_color(tp.bg_input, st_col, 0.05, 215))
                                .stroke(Stroke::new(1.0_f32, palette::with_alpha(st_col, 118)))
                                .corner_radius(CornerRadius::same(11))
                                .inner_margin(Margin::same(11))
                                .show(&mut cols[idx], |ui| {
                                    ui.set_min_width(ui.available_width());
                                    ui.horizontal_wrapped(|ui| {
                                        let disp = if srv.name.trim().is_empty() {
                                            srv.id.as_str()
                                        } else {
                                            srv.name.as_str()
                                        };
                                        ui.label(crate::ui_kit::bold_text(
                                            disp,
                                            12.5,
                                            tp.text_primary,
                                        ));
                                        render_chip_badge(ui, &srv.transport, tp.accent_secondary);
                                        render_chip_badge(
                                            ui,
                                            &format!("{} 工具", srv.tool_count),
                                            tp.accent_primary,
                                        );
                                        if let Some(ms) = srv.latency_ms {
                                            render_chip_badge(
                                                ui,
                                                &format!("{ms}ms"),
                                                tp.text_secondary,
                                            );
                                        }
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                status_beacon(
                                                    ui,
                                                    &srv.status,
                                                    st_col,
                                                    is_connected,
                                                    elapsed,
                                                );
                                            },
                                        );
                                    });
                                    ui.add_space(4.0);
                                    ui.label(
                                        RichText::new(format!(
                                            "ID: {} · 目标: {} · 协议: {}",
                                            srv.id,
                                            srv.target.as_deref().unwrap_or("—"),
                                            srv.protocol_version.as_deref().unwrap_or("—")
                                        ))
                                        .monospace()
                                        .size(11.0)
                                        .color(tp.text_muted),
                                    );
                                    if !srv.tools.is_empty() {
                                        ui.add_space(4.0);
                                        let preview = srv
                                            .tools
                                            .iter()
                                            .take(5)
                                            .map(|t| t.name.as_str())
                                            .collect::<Vec<_>>()
                                            .join(" , ");
                                        ui.label(
                                            RichText::new(format!("已注册工具: {preview}"))
                                                .size(11.0)
                                                .color(tp.text_secondary),
                                        );
                                    }
                                    if let Some(err) = srv.last_error.as_deref() {
                                        ui.add_space(3.0);
                                        ui.label(
                                            RichText::new(format!(
                                                "最近异常: {}",
                                                truncate_chars(err, 120)
                                            ))
                                            .size(11.0)
                                            .color(crate::theme::active_palette().semantic_err),
                                        );
                                    }
                                    ui.add_space(7.0);
                                    ui.horizontal_wrapped(|ui| {
                                        if action_pill_button(
                                            ui,
                                            Some(IconKind::RefreshSync),
                                            "一键重连",
                                            tp.semantic_ok,
                                            !is_connected,
                                            elapsed,
                                        )
                                        .clicked()
                                            && !state.mcp_hub_busy
                                        {
                                            reconnect_id = Some(srv.id.clone());
                                        }
                                        if action_pill_button(
                                            ui,
                                            Some(IconKind::Close),
                                            "断开连接",
                                            tp.semantic_warn,
                                            false,
                                            elapsed,
                                        )
                                        .clicked()
                                            && !state.mcp_hub_busy
                                        {
                                            disconnect_id = Some(srv.id.clone());
                                        }
                                        let confirming = state.mcp_confirm_remove_id.as_deref()
                                            == Some(srv.id.as_str());
                                        if confirming {
                                            if action_pill_button(
                                                ui,
                                                Some(IconKind::Error),
                                                "确认移除",
                                                tp.semantic_err,
                                                true,
                                                elapsed,
                                            )
                                            .clicked()
                                                && !state.mcp_hub_busy
                                            {
                                                remove_id = Some(srv.id.clone());
                                            }
                                            if action_pill_button(
                                                ui,
                                                None,
                                                "取消",
                                                tp.text_muted,
                                                false,
                                                elapsed,
                                            )
                                            .clicked()
                                            {
                                                state.mcp_confirm_remove_id = None;
                                            }
                                        } else if action_pill_button(
                                            ui,
                                            Some(IconKind::Close),
                                            "移除",
                                            tp.semantic_err,
                                            false,
                                            elapsed,
                                        )
                                        .clicked()
                                            && !state.mcp_hub_busy
                                        {
                                            state.mcp_confirm_remove_id = Some(srv.id.clone());
                                        }
                                    });
                                });
                        }
                    });
                    ui.add_space(7.0);
                }
            }
        } else {
            render_empty_glass_notice(
                ui,
                IconKind::PluginCube,
                "点击「刷新 MCP Hub」拉取外部 MCP Client Hub 服务器清单与工具注册状态。",
                crate::theme::active_palette().accent_highlight,
                elapsed,
            );
        }
    });

    if let Some(spec) = add_spec {
        state.mcp_hub_busy = true;
        state.mcp_hub_error = None;
        api.add_mcp_server(spec);
    }
    if let Some(sid) = reconnect_id {
        state.mcp_hub_busy = true;
        state.mcp_hub_error = None;
        api.reconnect_mcp_server(sid);
    }
    if let Some(sid) = disconnect_id {
        state.mcp_hub_busy = true;
        state.mcp_hub_error = None;
        api.disconnect_mcp_server(sid);
    }
    if let Some(sid) = remove_id {
        state.mcp_hub_busy = true;
        state.mcp_hub_error = None;
        state.mcp_confirm_remove_id = None;
        api.remove_mcp_server(sid);
    }
}

/// 原生 GPU 矢量「AgentSoul Core 双轨 DSH Turbo 拓扑星轨图」
fn paint_dualcore_topology_canvas(
    ui: &mut Ui,
    harness: Option<&HarnessStatusResponse>,
    turbo: Option<&DshTurboStatusResponse>,
    dualcore: Option<&DualCoreStatusResponse>,
    elapsed: f32,
) {
    let tp = active_palette();
    let desired = vec2(ui.available_width().max(460.0), 206.0);
    let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());
    let p = ui.painter_at(rect);

    paint_glass_panel(&p, rect, 14.0, tp.bg_deep, tp.accent_secondary, true);
    paint_canvas_tech_grid(&p, rect, tp.accent_secondary, 28.0);
    paint_starfield_dots(&p, rect, 34, elapsed);

    let center = rect.center();
    let left_c = pos2(rect.left() + rect.width() * 0.20, center.y - 4.0);
    let right_c = pos2(rect.right() - rect.width() * 0.20, center.y - 4.0);

    for (k, mult) in [0.46_f32, 0.74, 1.0].into_iter().enumerate() {
        let rx = (rect.width() * 0.32 * mult).clamp(44.0, 260.0);
        let ry = (rect.height() * 0.42 * mult).clamp(26.0, 86.0);
        let a = match k {
            0 => 26_u8,
            1 => 20_u8,
            _ => 15_u8,
        };
        let pts = ellipse_pts(center + vec2(0.0, -4.0), rx, ry, 0.0, 56);
        p.add(Shape::closed_line(
            pts,
            Stroke::new(0.85_f32, palette::with_alpha(tp.accent_secondary, a)),
        ));
    }
    p.circle_stroke(
        left_c,
        48.0,
        Stroke::new(
            0.8_f32,
            palette::with_alpha(crate::theme::active_palette().semantic_ok, 26),
        ),
    );
    p.circle_stroke(
        right_c,
        48.0,
        Stroke::new(0.8_f32, palette::with_alpha(tp.accent_primary, 26)),
    );

    let peers = dualcore.map(|d| d.peer_list()).unwrap_or_default();
    let dsh_peer = peers.first();
    let dsh_state = dsh_peer.map(|x| x.state.as_str()).unwrap_or("standby");
    let right_col = match dsh_state {
        "healthy" => crate::theme::active_palette().semantic_ok,
        "degraded" => crate::theme::active_palette().semantic_warn,
        "circuit-open" => crate::theme::active_palette().semantic_err,
        _ => {
            if turbo.map(|t| t.running).unwrap_or(false) {
                tp.accent_secondary
            } else {
                tp.accent_primary
            }
        }
    };
    let left_col = crate::theme::active_palette().semantic_ok;

    let top_ctrl = pos2(center.x, center.y - 54.0);
    let bot_ctrl = pos2(center.x, center.y + 46.0);
    let start_top = left_c + vec2(36.0, -11.0);
    let end_top = right_c + vec2(-36.0, -11.0);
    let start_bot = right_c + vec2(-36.0, 11.0);
    let end_bot = left_c + vec2(36.0, 11.0);

    let top_pts = quad_bezier_points(start_top, top_ctrl, end_top, 36);
    let bot_pts = quad_bezier_points(start_bot, bot_ctrl, end_bot, 36);

    p.add(Shape::line(
        top_pts.clone(),
        Stroke::new(6.0_f32, palette::with_alpha(tp.accent_secondary, 20)),
    ));
    p.add(Shape::line(
        top_pts.clone(),
        Stroke::new(3.0_f32, palette::with_alpha(tp.accent_secondary, 46)),
    ));
    p.add(Shape::line(
        top_pts,
        Stroke::new(1.4_f32, palette::with_alpha(tp.accent_secondary, 185)),
    ));

    p.add(Shape::line(
        bot_pts.clone(),
        Stroke::new(6.0_f32, palette::with_alpha(right_col, 20)),
    ));
    p.add(Shape::line(
        bot_pts.clone(),
        Stroke::new(3.0_f32, palette::with_alpha(right_col, 46)),
    ));
    p.add(Shape::line(
        bot_pts,
        Stroke::new(1.4_f32, palette::with_alpha(right_col, 185)),
    ));

    for i in 0..3 {
        let phase_top = (elapsed * 0.40 + i as f32 / 3.0).fract();
        paint_bezier_comet(
            &p,
            start_top,
            top_ctrl,
            end_top,
            phase_top,
            8,
            tp.accent_secondary,
            2.9,
        );
        let phase_bot = (elapsed * 0.40 + i as f32 / 3.0 + 0.16).fract();
        paint_bezier_comet(
            &p, start_bot, bot_ctrl, end_bot, phase_bot, 8, right_col, 2.9,
        );
    }

    let lat_ms = dsh_peer.and_then(|x| x.last_latency_ms);
    let (lat_txt, lat_col) = match lat_ms {
        Some(m) if m <= 50 => (
            format!("实时延迟 {m} ms · 双轨畅通"),
            crate::theme::active_palette().semantic_ok,
        ),
        Some(m) if m <= 160 => (format!("实时延迟 {m} ms · 链路平稳"), tp.accent_secondary),
        Some(m) => (
            format!("实时延迟 {m} ms · 波动关注"),
            crate::theme::active_palette().semantic_warn,
        ),
        None => ("探活心跳 · 实时监听中".to_string(), tp.accent_secondary),
    };
    let policy_txt = dualcore
        .and_then(|d| d.host_mutation_policy.as_deref())
        .unwrap_or("PeerWatchdog 自愈通道");
    paint_canvas_latency_badge(
        &p,
        pos2(center.x, center.y - 42.0),
        &lat_txt,
        lat_col,
        elapsed,
    );
    paint_canvas_pill(&p, pos2(center.x, center.y + 38.0), policy_txt, right_col);

    let orb_icon_col = if tp.is_light {
        tp.text_primary
    } else {
        tp.specular_rim
    };
    paint_glow_core_orb(&p, left_c, 32.0, left_col, elapsed, 0.0);
    paint_icon(&p, left_c, 22.0, IconKind::BrandOrb, orb_icon_col, elapsed);
    p.text(
        left_c + vec2(0.0, 46.0),
        Align2::CENTER_TOP,
        "AgentSoul Core",
        FontId::proportional(12.5),
        tp.text_primary,
    );
    let left_sub = match harness {
        Some(h) => format!("活跃 {} · 工具 {}", h.active_count, h.tool_count),
        None => "主核运行中".to_string(),
    };
    p.text(
        left_c + vec2(0.0, 63.0),
        Align2::CENTER_TOP,
        left_sub,
        FontId::proportional(11.0),
        tp.text_secondary,
    );

    paint_glow_core_orb(&p, right_c, 32.0, right_col, elapsed, 1.8);
    paint_icon(
        &p,
        right_c,
        21.0,
        IconKind::DualCoreShield,
        orb_icon_col,
        elapsed,
    );
    p.text(
        right_c + vec2(0.0, 46.0),
        Align2::CENTER_TOP,
        "DSH Turbo & Host",
        FontId::proportional(12.5),
        tp.text_primary,
    );
    let right_sub = match turbo {
        Some(t) if t.running => format!("端口 :{} · 命中 {}", t.listen_port, t.cache_hits),
        _ => format!("看护态: {dsh_state}"),
    };
    p.text(
        right_c + vec2(0.0, 63.0),
        Align2::CENTER_TOP,
        right_sub,
        FontId::proportional(11.0),
        tp.text_secondary,
    );

    let focused = ui.ctx().input(|i| i.focused);
    let delay = if !focused {
        std::time::Duration::from_millis(500)
    } else {
        std::time::Duration::from_millis(33)
    };
    ui.ctx().request_repaint_after(delay);
}
