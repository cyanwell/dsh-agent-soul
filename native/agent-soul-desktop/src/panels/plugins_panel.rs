use super::{
    draw_aurora_progress, paint_canvas_latency_badge, paint_canvas_pill, paint_canvas_tech_grid,
    render_chip_badge, render_icon_disc, render_inline_icon, render_mini_stat, render_panel_header,
    themed_glass_card, truncate_chars, PanelsState,
};
use crate::api::ApiHub;
use crate::models::{
    DshTurboStatusResponse, DualCoreStatusResponse, HarnessStatusResponse, PluginItem,
};
use crate::theme::{active_motion_mode, active_palette, palette, MotionMode};
use crate::ui_kit::{
    action_pill_button, paint_glass_panel, paint_icon, paint_metric_ring, status_beacon, IconKind,
};
use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, FontId, Frame, Layout, Margin, Pos2, Rect,
    RichText, ScrollArea, Sense, Stroke, StrokeKind, Ui,
};

// ════════════════════════════════════════════════════════════════════════════
// ③ 微内核插件工坊 (`Plugins`)
// ════════════════════════════════════════════════════════════════════════════

fn is_known_native_panel(target: &str) -> bool {
    matches!(
        target.trim().to_ascii_lowercase().as_str(),
        "dejavu"
            | "cognitive"
            | "always-on-intent"
            | "always_on_intent"
            | "committee"
            | "agent-committee"
            | "team"
            | "swarm"
            | "soul-swarm"
            | "aurabot"
            | "events"
            | "echo"
            | "dualcore"
            | "federation"
            | "vital"
            | "vm"
            | "soul-vm-bridge"
    )
}

fn resolve_plugin_native_panel(p: &PluginItem) -> Option<&str> {
    if let Some(np) =
        p.ui.as_ref()
            .and_then(|u| u.native_panel.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty() && is_known_native_panel(s))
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

    crate::ui_kit::compact_toolbar_header(
        ui,
        &tp,
        IconKind::PluginCube,
        "插件工坊",
        &[],
        tp.accent_primary,
        elapsed,
        |ui| {
            #[cfg(target_os = "windows")]
            if action_pill_button(
                ui,
                Some(IconKind::PluginCube),
                "导入本地插件 (.zip)",
                tp.accent_primary,
                !state.plugin_busy,
                elapsed,
            )
            .clicked()
                && !state.plugin_busy
            {
                state.plugin_busy = true;
                api.pick_and_import_plugin_zip();
            }
            if action_pill_button(
                ui,
                Some(IconKind::RefreshSync),
                "扫描用户插件目录",
                tp.accent_secondary,
                false,
                elapsed,
            )
            .clicked()
                && !state.plugin_busy
            {
                state.plugin_busy = true;
                api.discover_plugins();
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

    // JOUSKA 插件图谱无框细线英雄总览带（大号等宽计数 + 诚实未取证态 + 一键钻取刷新）
    let plugins_loaded = state.plugins.is_some();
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
    let hero_items = [
        (
            "01  插件清单",
            if plugins_loaded {
                format!("{active_cnt:02}/{total_cnt:02}")
            } else {
                "未取证".to_string()
            },
            if plugins_loaded {
                format!("活跃 {active_cnt} · 停用 {disabled_cnt} · 故障 {faulted_cnt}")
            } else {
                "点击拉取插件清单".to_string()
            },
            if !plugins_loaded {
                tp.text_muted
            } else if faulted_cnt > 0 {
                tp.semantic_err
            } else {
                tp.semantic_ok
            },
            0usize,
        ),
        (
            "02  可用工具",
            if plugins_loaded {
                format!("{dyn_tools:02}")
            } else {
                "—".to_string()
            },
            if plugins_loaded {
                format!("动态工具 {dyn_tools} · 动态 MCP {dyn_mcp}")
            } else {
                "待连接 Core 获取工具列表".to_string()
            },
            if plugins_loaded { tp.accent_primary } else { tp.text_muted },
            1usize,
        ),
        (
            "03  动态路由",
            if plugins_loaded {
                format!("{dyn_routes:02}")
            } else {
                "—".to_string()
            },
            if plugins_loaded {
                format!("热挂 HTTP 路由 {dyn_routes} 条")
            } else {
                "待连接 Core 获取路由表".to_string()
            },
            if plugins_loaded { tp.accent_secondary } else { tp.text_muted },
            2usize,
        ),
        (
            "04  时光快照",
            format!("{:02}", state.snapshots.len()),
            if state.snapshots.is_empty() {
                "点击拍摄或拉取快照".to_string()
            } else {
                format!("已保存灵魂时光机快照 {} 份", state.snapshots.len())
            },
            tp.semantic_warn,
            3usize,
        ),
    ];
    let avail_w = ui.available_width().max(260.0);
    let hero_h = if avail_w >= 620.0 { 66.0 } else { 128.0 };
    let (hero_rect, _) = ui.allocate_exact_size(vec2(avail_w, hero_h), Sense::hover());
    let p = ui.painter();
    let hero_cr = if tp.use_chamfer {
        CornerRadius::same(2)
    } else {
        CornerRadius::same(tp.chip_radius().max(6))
    };
    p.rect_filled(
        hero_rect,
        hero_cr,
        palette::with_alpha(tp.surface_0, if tp.is_light { 210 } else { 172 }),
    );
    p.rect_stroke(
        hero_rect,
        hero_cr,
        Stroke::new(0.8_f32, palette::with_alpha(tp.hairline, 130)),
        StrokeKind::Inside,
    );
    let cols = if avail_w >= 620.0 { 4 } else { 2 };
    let rows = if cols == 4 { 1 } else { 2 };
    let cell_w = hero_rect.width() / cols as f32;
    let cell_h = hero_rect.height() / rows as f32;
    let mut hero_clicked: Option<usize> = None;
    for (idx, (kicker, value, sub, accent, action_idx)) in hero_items.iter().enumerate() {
        let col = idx % cols;
        let row = idx / cols;
        let cell = Rect::from_min_size(
            pos2(
                hero_rect.left() + col as f32 * cell_w,
                hero_rect.top() + row as f32 * cell_h,
            ),
            vec2(cell_w, cell_h),
        );
        let resp = ui.interact(
            cell,
            ui.id().with(("plugins_hero_cell", idx)),
            Sense::click(),
        );
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            ui.painter().rect_filled(
                cell.shrink(2.0),
                CornerRadius::same(if tp.use_chamfer { 2 } else { 4 }),
                palette::with_alpha(*accent, 14),
            );
        }
        if resp.has_focus() {
            crate::ui_kit::paint_focus_ring(ui.painter(), cell.shrink(1.0), 4.0, &tp);
        }
        if col > 0 {
            ui.painter().line_segment(
                [pos2(cell.left(), cell.top() + 10.0), pos2(cell.left(), cell.bottom() - 10.0)],
                Stroke::new(0.75_f32, palette::with_alpha(tp.hairline, 110)),
            );
        }
        ui.painter().rect_filled(
            Rect::from_min_size(pos2(cell.left() + 8.0, cell.top() + 2.0), vec2(18.0, 2.5)),
            CornerRadius::same(1),
            *accent,
        );
        ui.painter().text(
            pos2(cell.left() + 12.0, cell.top() + 16.0),
            Align2::LEFT_CENTER,
            *kicker,
            FontId::monospace(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)),
            tp.text_muted,
        );
        ui.painter().text(
            pos2(cell.left() + 12.0, cell.top() + 38.0),
            Align2::LEFT_CENTER,
            value.as_str(),
            FontId::monospace(crate::theme::scaled_px(18.0)),
            *accent,
        );
        ui.painter().text(
            pos2(cell.left() + 12.0, cell.bottom() - 10.0),
            Align2::LEFT_CENTER,
            truncate_chars(sub, 24),
            FontId::proportional(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)),
            tp.text_secondary,
        );
        if resp.clicked() {
            hero_clicked = Some(*action_idx);
        }
    }
    if let Some(act) = hero_clicked {
        match act {
            0 | 1 | 2 => api.fetch_plugins(),
            3 => api.fetch_plugin_snapshots(),
            _ => {}
        }
    }
    ui.add_space(8.0);

    // 主区域：当灵魂时光机快照为空时，插件网格自动全宽展开，快照空态收成紧凑底部横带；
    // 当快照非空且宽屏 (>= 820px) 时呈现左 62% 插件网格 + 右 38% 快照时间轴；
    // 低于 820px 时自动单列垂直堆叠并包裹垂直滚动，彻底杜绝窄栏裁切与水平溢出。
    let total_w = ui.available_width();
    let has_snapshots = !state.snapshots.is_empty();

    if !has_snapshots {
        let grid_cols = calc_plugin_grid_cols(total_w);
        ScrollArea::vertical().scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
            .id_salt("plugins_full_scroll")
            .auto_shrink([false; 2])
            .show(ui, |ui| {
                crate::ui_kit::fading_section_header(
                    ui,
                    &tp,
                    "01",
                    "微内核插件网格",
                    "活跃扩展与原生面板路由",
                );
                ui.add_space(8.0);
                render_plugins_card_grid(ui, api, state, grid_cols, elapsed);

                ui.add_space(10.0);
                // 紧凑底部空态横带：收拢时光机空态，消除大面积空白黑洞
                render_compact_empty_strip(
                    ui,
                    IconKind::Layers,
                    "灵魂时光机快照",
                    "当前尚无检查点，点击右侧即可定格当前插件拓扑并随时秒级回滚。",
                    tp.semantic_warn,
                    elapsed,
                    |ui| {
                        if action_pill_button(
                            ui,
                            Some(IconKind::Sparkles),
                            "拍摄快照",
                            tp.semantic_warn,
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
            });
        return;
    }

    if total_w >= 820.0 {
        let gap = 14.0_f32;
        let left_w = ((total_w - gap) * 0.62).clamp(360.0, (total_w - gap - 240.0).max(360.0));
        let right_w = (total_w - left_w - gap).max(240.0);
        let left_cols = calc_plugin_grid_cols(left_w);
        let avail_h = ui.available_height().max(260.0);

        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                vec2(left_w, avail_h),
                Layout::top_down(Align::LEFT),
                |ui| {
                    crate::ui_kit::fading_section_header(
                        ui,
                        &tp,
                        "01",
                        "微内核插件网格",
                        "活跃扩展与原生面板路由",
                    );
                    ui.add_space(8.0);
                    ScrollArea::vertical().scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
                        .id_salt("plugins_grid_scroll")
                        .auto_shrink([false; 2])
                        .show(ui, |ui| {
                            render_plugins_card_grid(ui, api, state, left_cols, elapsed);
                        });
                },
            );

            ui.add_space(gap);

            ui.allocate_ui_with_layout(
                vec2(right_w, avail_h),
                Layout::top_down(Align::LEFT),
                |ui| {
                    crate::ui_kit::fading_section_header(
                        ui,
                        &tp,
                        "02",
                        "灵魂时光机快照时间轴",
                        "拓扑检查点与秒级回滚",
                    );
                    ui.add_space(8.0);
                    ScrollArea::vertical().scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
                        .id_salt("snapshots_timeline_scroll")
                        .auto_shrink([false; 2])
                        .show(ui, |ui| {
                            render_plugin_snapshots_timeline(ui, api, state, elapsed);
                        });
                },
            );
        });
    } else {
        let stacked_cols = calc_plugin_grid_cols(total_w);
        ScrollArea::vertical().scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
            .id_salt("plugins_stacked_scroll")
            .auto_shrink([false; 2])
            .show(ui, |ui| {
                crate::ui_kit::fading_section_header(
                    ui,
                    &tp,
                    "01",
                    "微内核插件网格",
                    "活跃扩展与原生面板路由",
                );
                ui.add_space(8.0);
                render_plugins_card_grid(ui, api, state, stacked_cols, elapsed);

                ui.add_space(12.0);
                crate::ui_kit::fading_section_header(
                    ui,
                    &tp,
                    "02",
                    "灵魂时光机快照时间轴",
                    "拓扑检查点与秒级回滚",
                );
                ui.add_space(8.0);
                render_plugin_snapshots_timeline(ui, api, state, elapsed);
            });
    }
}

fn calc_plugin_grid_cols(avail_w: f32) -> usize {
    let gap = 8.0_f32;
    ((avail_w + gap) / 360.0).floor().clamp(1.0, 3.0) as usize
}

fn render_plugin_snapshots_timeline(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut PanelsState,
    elapsed: f32,
) {
    let tp = active_palette();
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
            p.circle_filled(
                c,
                7.5,
                palette::with_alpha(crate::theme::active_palette().semantic_warn, 44),
            );
            p.circle_filled(c, 3.8, crate::theme::active_palette().semantic_warn);
            p.circle_filled(c, 1.5, crate::theme::active_palette().specular_rim);

            ui.vertical(|ui| {
                themed_glass_card(
                    ui,
                    Some(crate::theme::active_palette().semantic_warn),
                    |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.horizontal_wrapped(|ui| {
                            ui.label(crate::ui_kit::mono_meta(
                                &snap.id,
                                12.5,
                                crate::theme::active_palette().semantic_warn,
                            ));
                            ui.scope(|ui| {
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
                                    api.rollback_plugin_snapshot(snap.id.clone());
                                }
                            });
                        });
                        ui.label(
                            RichText::new(format!(
                                "原因: {}",
                                snap.reason.as_deref().unwrap_or("—")
                            ))
                            .size(12.0)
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
                            .size(12.0)
                            .color(tp.text_muted),
                        );
                    },
                );
            });
        });
        ui.add_space(6.0);
    }
}

/// 紧凑单行空态底部横带（消除空态模块造成的大面积空白黑洞）。
fn render_compact_empty_strip(
    ui: &mut Ui,
    icon: IconKind,
    title: &str,
    hint: &str,
    accent: Color32,
    elapsed: f32,
    trailing: impl FnOnce(&mut Ui),
) {
    let tp = active_palette();
    let cr = CornerRadius::same(if tp.use_chamfer { 4 } else { 11 });
    Frame::NONE
        .fill(palette::mix_color(
            tp.bg_glass_strong,
            accent,
            if tp.is_light { 0.03 } else { 0.05 },
            if tp.is_light { 234 } else { 206 },
        ))
        .stroke(Stroke::new(1.0_f32, palette::with_alpha(accent, 96)))
        .corner_radius(cr)
        .inner_margin(Margin::symmetric(12, 9))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                render_icon_disc(ui, icon, accent, 24.0, elapsed);
                ui.label(crate::ui_kit::bold_text(title, 12.5, tp.text_primary));
                ui.label(RichText::new("·").size(12.0).color(tp.text_muted));
                ui.label(RichText::new(hint).size(12.0).color(tp.text_secondary));
                trailing(ui);
            });
        });
}

/// 固定列数微内核插件卡片网格（LG-004：严格使用固定列数 `grid_cols`，末行留空槽绝不拉宽 2 倍）。
fn render_plugins_card_grid(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut PanelsState,
    grid_cols: usize,
    elapsed: f32,
) {
    let tp = active_palette();
    let cols_n = grid_cols.max(1);
    let Some(pv) = state.plugins.clone() else {
        render_compact_empty_strip(
            ui,
            IconKind::PluginCube,
            "微内核插件清单",
            "正在从 GET /api/plugins 同步装载状态…",
            tp.accent_primary,
            elapsed,
            |_| {},
        );
        return;
    };
    if pv.plugins.is_empty() {
        render_compact_empty_strip(
            ui,
            IconKind::PluginCube,
            "微内核插件清单",
            "当前尚未装载微内核插件，可前往「插件市场」或刷新同步。",
            tp.accent_primary,
            elapsed,
            |_| {},
        );
        return;
    }

    for row in pv.plugins.chunks(cols_n) {
        ui.columns(cols_n, |cols| {
            for (i, p) in row.iter().enumerate() {
                let st_col = match p.status.as_str() {
                    "active" => crate::theme::active_palette().semantic_ok,
                    "faulted" => crate::theme::active_palette().semantic_err,
                    "disabled" => tp.text_muted,
                    _ => crate::theme::active_palette().semantic_warn,
                };
                themed_glass_card(&mut cols[i], Some(st_col), |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.set_min_height(148.0);
                    ui.horizontal_wrapped(|ui| {
                        render_icon_disc(ui, IconKind::PluginCube, st_col, 26.0, elapsed);
                        let plugin_meta = format!("{} · v{} · {}", p.id, p.version, p.source);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 1.0;
                            ui.add(
                                egui::Label::new(crate::ui_kit::bold_text(
                                    &p.name,
                                    14.0,
                                    tp.text_primary,
                                ))
                                .truncate(),
                            )
                            .on_hover_text(&p.name);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&plugin_meta)
                                        .size(12.0)
                                        .color(tp.text_muted),
                                )
                                .truncate(),
                            )
                            .on_hover_text(&plugin_meta);
                        });
                        status_beacon(ui, &p.status, st_col, p.status == "active", elapsed);
                    });

                    ui.add_space(6.0);
                    if !p.description.is_empty() {
                        ui.label(
                            RichText::new(truncate_chars(&p.description, 88))
                                .size(12.0)
                                .color(tp.text_secondary),
                        );
                        ui.add_space(5.0);
                    }

                    ui.horizontal_wrapped(|ui| {
                        render_chip_badge(ui, &format!("rev {}", p.rev), tp.accent_primary);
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
                        render_chip_badge(ui, &format!("重载 {} 次", p.reload_count), tp.text_muted);
                    });

                    if let Some(err) = p.last_error.as_deref() {
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(format!("最近错误: {err}"))
                                .size(12.0)
                                .color(crate::theme::active_palette().semantic_err),
                        );
                    }

                    ui.add_space(8.0);
                    let native_panel = resolve_plugin_native_panel(p);
                    let web_url = resolve_plugin_web_url(p);
                    let has_ui_panel = native_panel.is_some() || web_url.is_some();
                    let details_open = state.expanded_plugin_details.contains(&p.id);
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
                                    state.pending_open_tab = Some(np.to_string());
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
                                        state.pending_open_url = Some(wurl.clone());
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
                                    state.pending_open_url = Some(wurl.clone());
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
                            api.plugin_action(p.id.clone(), "reload".to_string());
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
                                api.plugin_action(p.id.clone(), "disable".to_string());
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
                            api.plugin_action(p.id.clone(), "enable".to_string());
                        }
                        if p.source != "builtin" {
                            if action_pill_button(
                                ui,
                                Some(IconKind::Close),
                                "删除",
                                crate::theme::active_palette().semantic_err,
                                false,
                                elapsed,
                            )
                            .clicked()
                                && !state.plugin_busy
                            {
                                state.pending_delete_plugin =
                                    Some((p.id.clone(), p.name.clone()));
                            }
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
                            .corner_radius(CornerRadius::same(if tp.use_chamfer { 4 } else { 8 }))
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
                                        .size(12.0)
                                        .color(tp.text_muted),
                                    );
                                    return;
                                }
                                if !p.tools.is_empty() {
                                    ui.label(crate::ui_kit::bold_text(
                                        format!("动态工具 ({})", p.tools.len()),
                                        12.0,
                                        tp.accent_secondary,
                                    ));
                                    ui.horizontal_wrapped(|ui| {
                                        for tool in &p.tools {
                                            render_chip_badge(ui, tool, tp.accent_secondary);
                                        }
                                    });
                                    ui.add_space(4.0);
                                }
                                if !p.mcp_tools.is_empty() {
                                    ui.label(crate::ui_kit::bold_text(
                                        format!("MCP 工具 ({})", p.mcp_tools.len()),
                                        12.0,
                                        tp.accent_primary,
                                    ));
                                    ui.horizontal_wrapped(|ui| {
                                        for mtool in &p.mcp_tools {
                                            render_chip_badge(ui, mtool, tp.accent_primary);
                                        }
                                    });
                                    ui.add_space(4.0);
                                }
                                if !p.routes.is_empty() {
                                    ui.label(crate::ui_kit::bold_text(
                                        format!("HTTP 路由 ({})", p.routes.len()),
                                        12.0,
                                        tp.accent_highlight,
                                    ));
                                    for r in &p.routes {
                                        let method = if r.method.trim().is_empty() {
                                            "GET"
                                        } else {
                                            r.method.trim()
                                        };
                                        ui.label(crate::ui_kit::mono_meta(
                                            format!("{}  {}", method, r.pattern.trim()),
                                            11.5,
                                            tp.text_secondary,
                                        ));
                                    }
                                }
                            });
                    }
                });
            }
        });
        ui.add_space(8.0);
    }

    // 删除本地插件二次确认弹窗
    if let Some((del_id, del_name)) = state.pending_delete_plugin.clone() {
        let mut close_dialog = false;
        let mut confirm_delete = false;
        egui::Window::new("确认删除本地插件")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ui.ctx(), |ui| {
                ui.set_min_width(340.0);
                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!("确定要删除本地插件「{del_name}」({del_id}) 吗？"))
                        .size(13.5)
                        .strong()
                        .color(tp.text_primary),
                );
                ui.add_space(6.0);
                ui.label(
                    RichText::new("删除后会立即停用该插件并永久移除其本地插件目录（包含其状态文件），操作不可撤销。")
                        .size(12.0)
                        .color(tp.text_secondary),
                );
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if action_pill_button(
                            ui,
                            Some(IconKind::Close),
                            "确认删除",
                            tp.semantic_err,
                            true,
                            elapsed,
                        )
                        .clicked()
                        {
                            confirm_delete = true;
                            close_dialog = true;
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
                            close_dialog = true;
                        }
                    });
                });
            });
        if confirm_delete && !state.plugin_busy {
            state.plugin_busy = true;
            api.plugin_action(del_id, "uninstall".to_string());
        }
        if close_dialog {
            state.pending_delete_plugin = None;
        }
    }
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

    ScrollArea::vertical().scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
        .id_salt("dualcore_panel_scroll")
        .auto_shrink([false; 2])
        .show(ui, |ui| {
            // ── 顶部：原生 GPU 矢量「AgentSoul Core 双轨 DSH Turbo 拓扑星轨图」 ──
            themed_glass_card(ui, Some(tp.accent_secondary), |ui| {
                ui.horizontal(|ui| {
                    crate::ui_kit::fading_section_header(
                        ui,
                        &tp,
                        "01",
                        "双核拓扑星轨",
                        "AgentSoul Core / DSH Turbo & PeerWatchdog",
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
                    crate::ui_kit::fading_section_header(
                        ui,
                        &tp,
                        "02",
                        "原生 Harness 完全体运行态",
                        "",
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
                                .size(12.0)
                                .color(tp.text_muted),
                            );
                        }
                    } else {
                        ui.label(
                            RichText::new("正在同步 /api/harness/status 运行态…")
                                .size(12.0)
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
                            crate::ui_kit::fading_section_header(
                                ui,
                                &tp,
                                "03",
                                "Rust DSH Turbo 极速反代",
                                "",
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
                                        .size(12.0)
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
                                        .size(12.0)
                                        .color(tp.text_secondary),
                                    );
                                    if let Some(note) = dt.note.as_deref() {
                                        ui.label(
                                            RichText::new(note).size(12.0).color(crate::theme::active_palette().semantic_warn),
                                        );
                                    }
                                });
                            });
                        } else {
                            ui.label(
                                RichText::new("正在同步 /api/dsh-turbo/status…")
                                    .size(12.0)
                                    .color(tp.text_muted),
                            );
                        }

                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("监听端口:").size(12.0).color(tp.text_muted));
                            crate::ui_kit::styled_stepper(
                                ui,
                                &mut state.turbo_listen_port,
                                1024..=65535,
                                1.0,
                                "",
                                tp.accent_primary,
                            );
                            ui.add_space(8.0);
                            ui.label(RichText::new("上游端口:").size(12.0).color(tp.text_muted));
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
                        crate::ui_kit::fading_section_header(
                            ui,
                            &tp,
                            "04",
                            "双核互备自愈看护 (PeerWatchdog)",
                            "",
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
                                    .size(12.0)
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
                                                .size(12.0)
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
                                            .size(12.0)
                                            .color(tp.text_muted),
                                        );
                                        if let Some(err) = p.last_error.as_deref() {
                                            ui.label(
                                                RichText::new(format!("最近探测: {err}"))
                                                    .size(12.0)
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
                                .size(12.0)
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

    let has_servers = state
        .mcp_hub
        .as_ref()
        .map(|h| !h.servers.is_empty())
        .unwrap_or(false);
    // 空态且未展开新增表单时，收成紧凑单行底部横带，彻底消除底部空态大框黑洞
    if !has_servers && !state.mcp_add_open && state.mcp_hub_error.is_none() {
        let hint = if state.mcp_hub.is_some() {
            "当前尚未挂载外部 MCP Server，接入后可在此实时查看连接态与工具清单。"
        } else {
            "尚未拉取外部 MCP Client Hub 清单，可点击右侧刷新或直接接入新服务器。"
        };
        render_compact_empty_strip(
            ui,
            IconKind::PluginCube,
            "MCP Client Hub",
            hint,
            tp.accent_highlight,
            elapsed,
            |ui| {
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
                    Some(IconKind::Sparkles),
                    "新增 MCP Server",
                    tp.accent_primary,
                    true,
                    elapsed,
                )
                .clicked()
                {
                    state.mcp_add_open = true;
                    state.mcp_add_error = None;
                }
            },
        );
        return;
    }

    themed_glass_card(ui, Some(tp.accent_highlight), |ui| {
        ui.horizontal_wrapped(|ui| {
            crate::ui_kit::fading_section_header(
                ui,
                &tp,
                "05",
                "MCP Client Hub 外部服务器管理",
                "",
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

            ui.scope(|ui| {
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
                        ui.label(RichText::new("传输协议:").size(12.0).color(tp.text_muted));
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
                                .size(12.0)
                                .color(tp.text_secondary),
                        );
                        cols[0].add(
                            egui::TextEdit::singleline(&mut state.mcp_add_id)
                                .hint_text("例如 filesystem / github-mcp")
                                .desired_width(f32::INFINITY),
                        );
                        cols[1].label(
                            RichText::new("显示名称 (可选)")
                                .size(12.0)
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
                        .size(12.0)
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
                                    .size(12.0)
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
                                    .size(12.0)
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
                        ui.label(RichText::new(err).size(12.0).color(tp.semantic_err));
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
                    .size(12.0)
                    .color(tp.semantic_warn),
            );
        }

        ui.add_space(8.0);

        if let Some(hub) = &state.mcp_hub {
            if hub.servers.is_empty() {
                ui.label(
                    RichText::new("当前尚未挂载外部 MCP 服务器，填好上方表单即可添加并连接。")
                        .size(12.0)
                        .color(tp.text_muted),
                );
            } else {
                const MCP_COLS: usize = 2;
                for row in hub.servers.chunks(MCP_COLS) {
                    ui.columns(MCP_COLS, |cols| {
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
                                .fill(palette::mix_color(
                                    tp.bg_input,
                                    st_col,
                                    0.05,
                                    if tp.is_light { 234 } else { 215 },
                                ))
                                .stroke(Stroke::new(1.0_f32, palette::with_alpha(st_col, 118)))
                                .corner_radius(CornerRadius::same(if tp.use_chamfer {
                                    4
                                } else {
                                    11
                                }))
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
                                        ui.scope(|ui| {
                                            status_beacon(
                                                ui,
                                                &srv.status,
                                                st_col,
                                                is_connected,
                                                elapsed,
                                            );
                                        });
                                    });
                                    ui.add_space(4.0);
                                    let srv_meta = format!(
                                        "ID: {} · 目标: {} · 协议: {}",
                                        srv.id,
                                        srv.target.as_deref().unwrap_or("—"),
                                        srv.protocol_version.as_deref().unwrap_or("—")
                                    );
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&srv_meta)
                                                .monospace()
                                                .size(12.0)
                                                .color(tp.text_muted),
                                        )
                                        .truncate(),
                                    )
                                    .on_hover_text(&srv_meta);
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
                                                .size(12.0)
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
                                            .size(12.0)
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
            ui.label(
                RichText::new(
                    "点击「刷新 MCP Hub」拉取外部 MCP Client Hub 服务器清单与工具注册状态。",
                )
                .size(12.0)
                .color(tp.text_muted),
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

/// 绘制单条水平平行光纤轨道与流动脉冲光束。
#[allow(clippy::too_many_arguments)]
fn paint_fiber_rail(
    p: &egui::Painter,
    x_start: f32,
    x_end: f32,
    y: f32,
    color: Color32,
    specular: Color32,
    forward: bool,
    phase_base: f32,
    animate: bool,
) {
    let span = (x_end - x_start).abs();
    if span < 16.0 {
        return;
    }
    let a = pos2(x_start, y);
    let b = pos2(x_end, y);

    // 1. 外层柔光护套与光纤主芯线
    p.line_segment([a, b], Stroke::new(4.5_f32, palette::with_alpha(color, 26)));
    p.line_segment(
        [a, b],
        Stroke::new(1.5_f32, palette::with_alpha(color, 168)),
    );

    // 2. 左右端口光纤焊盘
    for end_pt in [a, b] {
        p.circle_filled(end_pt, 5.5, palette::with_alpha(color, 44));
        p.circle_filled(end_pt, 2.7, color);
    }

    // 3. 2 束平稳光纤脉冲（拖尾渐隐 + 高光核心点）
    let trail_len = (span * 0.16).clamp(18.0, 44.0);
    let pulse_count = if animate { 2usize } else { 1usize };
    for i in 0..pulse_count {
        let t = if animate {
            (phase_base + i as f32 * 0.5).fract()
        } else {
            0.5
        };
        let head_x = if forward {
            x_start + span * t
        } else {
            x_end - span * t
        };
        let tail_x = if forward {
            (head_x - trail_len).max(x_start)
        } else {
            (head_x + trail_len).min(x_end)
        };
        let segs = 6usize;
        for s in 0..segs {
            let f0 = s as f32 / segs as f32;
            let f1 = (s + 1) as f32 / segs as f32;
            let sx0 = tail_x + (head_x - tail_x) * f0;
            let sx1 = tail_x + (head_x - tail_x) * f1;
            let alpha = (24.0 + 190.0 * f1 * f1).round() as u8;
            p.line_segment(
                [pos2(sx0, y), pos2(sx1, y)],
                Stroke::new(2.6_f32, palette::with_alpha(color, alpha)),
            );
        }
        let head = pos2(head_x, y);
        p.circle_filled(head, 5.2, palette::with_alpha(color, 76));
        p.circle_filled(head, 2.4, specular);
    }
}

/// 绘制圆角磨砂拓扑节点卡片（替代旧版简笔画圆圈）。
#[allow(clippy::too_many_arguments)]
fn paint_topology_node_card(
    p: &egui::Painter,
    card_rect: Rect,
    icon: IconKind,
    title: &str,
    subtitle: &str,
    badge: &str,
    accent: Color32,
    elapsed: f32,
) {
    let tp = active_palette();
    let cr = CornerRadius::same(if tp.use_chamfer { 4 } else { 12 });
    let fill = palette::mix_color(
        tp.bg_glass_strong,
        accent,
        if tp.is_light { 0.04 } else { 0.07 },
        if tp.is_light { 240 } else { 216 },
    );
    p.rect_filled(card_rect, cr, fill);
    p.rect_stroke(
        card_rect,
        cr,
        Stroke::new(
            1.0_f32,
            palette::with_alpha(accent, if tp.is_light { 138 } else { 148 }),
        ),
        StrokeKind::Inside,
    );
    // 顶部微妙镜面高光棱线
    p.line_segment(
        [
            pos2(card_rect.left() + 12.0, card_rect.top() + 1.0),
            pos2(card_rect.right() - 12.0, card_rect.top() + 1.0),
        ],
        Stroke::new(
            1.0_f32,
            palette::with_alpha(tp.specular_rim, if tp.is_light { 160 } else { 72 }),
        ),
    );
    // 左侧 3px 状态色柱
    let bar = Rect::from_min_max(
        pos2(card_rect.left() + 1.5, card_rect.top() + 14.0),
        pos2(card_rect.left() + 4.5, card_rect.bottom() - 14.0),
    );
    p.rect_filled(bar, CornerRadius::same(2), accent);

    // 图标底座 + 矢量图标
    let icon_center = pos2(card_rect.left() + 26.0, card_rect.top() + 28.0);
    p.circle_filled(icon_center, 14.0, palette::with_alpha(accent, 34));
    p.circle_stroke(
        icon_center,
        14.0,
        Stroke::new(1.0_f32, palette::with_alpha(accent, 132)),
    );
    paint_icon(p, icon_center, 15.0, icon, accent, elapsed);

    // 节点标题与实时遥测副文
    let text_x = card_rect.left() + 48.0;
    p.text(
        pos2(text_x, card_rect.top() + 17.0),
        Align2::LEFT_TOP,
        title,
        FontId::proportional(13.0),
        tp.text_primary,
    );
    p.text(
        pos2(text_x, card_rect.top() + 36.0),
        Align2::LEFT_TOP,
        subtitle,
        FontId::proportional(12.0),
        tp.text_secondary,
    );

    // 底部状态行（状态灯 + 精简标签）
    let dot_c = pos2(card_rect.left() + 18.0, card_rect.bottom() - 18.0);
    p.circle_filled(dot_c, 4.6, palette::with_alpha(accent, 48));
    p.circle_filled(dot_c, 2.4, accent);
    p.text(
        pos2(card_rect.left() + 28.0, card_rect.bottom() - 18.0),
        Align2::LEFT_CENTER,
        badge,
        FontId::proportional(12.0),
        accent,
    );
}

/// 原生 GPU 矢量「双核光纤拓扑图」：左右圆角磨砂节点卡 + 平行双轨光纤脉冲 + 居中状态徽章（LG-004）。
fn paint_dualcore_topology_canvas(
    ui: &mut Ui,
    harness: Option<&HarnessStatusResponse>,
    turbo: Option<&DshTurboStatusResponse>,
    dualcore: Option<&DualCoreStatusResponse>,
    elapsed: f32,
) {
    let tp = active_palette();
    let desired = vec2(ui.available_width().max(460.0), 172.0);
    let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());
    let p = ui.painter_at(rect);

    let bg_r = if tp.use_chamfer { 4.0 } else { 14.0 };
    paint_glass_panel(&p, rect, bg_r, tp.bg_deep, tp.accent_secondary, false);
    paint_canvas_tech_grid(&p, rect, tp.accent_secondary, 32.0);

    let peers = dualcore.map(|d| d.peer_list()).unwrap_or_default();
    let dsh_peer = peers.first();
    let dsh_state = dsh_peer.map(|x| x.state.as_str()).unwrap_or("standby");
    let right_col = match dsh_state {
        "healthy" => tp.semantic_ok,
        "degraded" => tp.semantic_warn,
        "circuit-open" => tp.semantic_err,
        _ => {
            if turbo.map(|t| t.running).unwrap_or(false) {
                tp.accent_secondary
            } else {
                tp.accent_primary
            }
        }
    };
    let left_col = tp.semantic_ok;

    // 1. 左右对称圆角磨砂节点卡
    let pad_x = 20.0_f32;
    let node_w = (rect.width() * 0.27).clamp(164.0, 228.0);
    let node_h = 104.0_f32;
    let center = rect.center();
    let left_card = Rect::from_center_size(
        Pos2::new(rect.left() + pad_x + node_w * 0.5, center.y),
        vec2(node_w, node_h),
    );
    let right_card = Rect::from_center_size(
        Pos2::new(rect.right() - pad_x - node_w * 0.5, center.y),
        vec2(node_w, node_h),
    );

    // 2. 中央平行双轨光纤脉冲（上行 Core -> DSH，下行 Watchdog <- Host）
    let rail_x0 = left_card.right() + 8.0;
    let rail_x1 = right_card.left() - 8.0;
    let y_top = center.y - 26.0;
    let y_bot = center.y + 26.0;
    let animate = active_motion_mode() != MotionMode::Off;
    paint_fiber_rail(
        &p,
        rail_x0,
        rail_x1,
        y_top,
        tp.accent_primary,
        tp.specular_rim,
        true,
        elapsed * 0.42,
        animate,
    );
    paint_fiber_rail(
        &p,
        rail_x0,
        rail_x1,
        y_bot,
        right_col,
        tp.specular_rim,
        false,
        elapsed * 0.42 + 0.24,
        animate,
    );

    if rail_x1 - rail_x0 >= 150.0 {
        p.text(
            pos2(center.x, y_top - 12.0),
            Align2::CENTER_CENTER,
            "CORE  ->  DSH",
            FontId::monospace(12.0),
            tp.text_muted,
        );
        p.text(
            pos2(center.x, y_bot + 13.0),
            Align2::CENTER_CENTER,
            "WATCHDOG  <-  HOST",
            FontId::monospace(12.0),
            tp.text_muted,
        );
    }

    // 3. 居中状态徽章（悬浮在双轨正中，不压光纤与文字）
    let lat_ms = dsh_peer.and_then(|x| x.last_latency_ms);
    let (lat_txt, lat_col) = match lat_ms {
        Some(m) if m <= 50 => (format!("实时延迟 {m} ms · 双轨畅通"), tp.semantic_ok),
        Some(m) if m <= 160 => (format!("实时延迟 {m} ms · 链路平稳"), tp.accent_secondary),
        Some(m) => (format!("实时延迟 {m} ms · 波动关注"), tp.semantic_warn),
        None => ("探活心跳 · 实时监听中".to_string(), tp.accent_secondary),
    };
    let policy_txt = dualcore
        .and_then(|d| d.host_mutation_policy.as_deref())
        .unwrap_or("PeerWatchdog 自愈通道");
    paint_canvas_latency_badge(&p, pos2(center.x, center.y), &lat_txt, lat_col, elapsed);
    paint_canvas_pill(
        &p,
        pos2(center.x, rect.bottom() - 18.0),
        policy_txt,
        right_col,
    );

    // 4. 渲染左右节点卡
    let left_sub = match harness {
        Some(h) => format!("活跃 {} · 工具 {}", h.active_count, h.tool_count),
        None => "主核运行中".to_string(),
    };
    paint_topology_node_card(
        &p,
        left_card,
        IconKind::BrandOrb,
        "AgentSoul Core",
        &left_sub,
        "主核在线",
        left_col,
        elapsed,
    );

    let right_sub = match turbo {
        Some(t) if t.running => format!("端口 :{} · 命中 {}", t.listen_port, t.cache_hits),
        _ => format!("看护态: {dsh_state}"),
    };
    let right_badge = if turbo.map(|t| t.running).unwrap_or(false) {
        "Turbo 加速"
    } else {
        dsh_state
    };
    paint_topology_node_card(
        &p,
        right_card,
        IconKind::DualCoreShield,
        "DSH Turbo & Host",
        &right_sub,
        right_badge,
        right_col,
        elapsed,
    );

    let focused = ui.ctx().input(|i| i.focused);
    let delay = if !focused {
        std::time::Duration::from_millis(500)
    } else {
        std::time::Duration::from_millis(33)
    };
    ui.ctx().request_repaint_after(delay);
}
