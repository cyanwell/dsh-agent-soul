use super::search_subtab::render_echo_open_drawer;
use super::starmap_layout::{
    classify_star_magnitude, classify_star_node, contains_case_insensitive, ensure_starmap_layout,
    hit_test_projected_stars, project_star_3d, render_relation_filter_pill, star_class_color,
    ProjectedStar, StarMagnitude, StarNodeClass,
};
use crate::api::{ApiHub, SearchMode};
use crate::models::GraphTopologyNode;
use crate::panels::{
    filter_chip, non_empty_opt, paint_bezier_comet, paint_canvas_tech_grid, paint_starfield_dots,
    quad_bezier_eval, quad_bezier_points, render_chip_badge, render_inline_icon,
    render_section_title, themed_glass_card, truncate_chars, EchoSubTab, PanelsState,
    StarMapViewMode, StarRelationKind,
};
use crate::theme::{active_palette, palette};
use crate::ui_kit::{
    action_pill_button, paint_glass_panel, paint_radial_glow, status_beacon, toggle_pill_switch,
    IconKind,
};
use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Layout, Margin,
    Painter, Pos2, Rect, RichText, Sense, Shape, Stroke, StrokeKind, Ui,
};
use std::collections::{HashMap, HashSet};
use std::f32::consts::{PI, TAU};

pub(super) fn render_echo_starmap_subtab(ui: &mut Ui, api: &ApiHub, state: &mut PanelsState, elapsed: f32) {
    let tp = active_palette();

    // 首次进入 3D 记忆星图时按需懒加载拓扑
    if !state.graph_topology_loaded && !state.graph_topology_busy {
        state.graph_topology_loaded = true;
        state.graph_topology_busy = true;
        state.graph_topology_error = None;
        api.fetch_graph_topology(
            non_empty_opt(&state.hmm_session_id),
            Some(state.star_map.limit_nodes),
        );
    }

    // 预提取当前拓扑的 5 类关系边统计与搜索命中列表（避免闭包内可变/不可变借用冲突）
    let mut sampled_rel_counts = [0usize; 5];
    let mut total_rel_counts = [0usize; 5];
    let mut search_matches: Vec<(usize, String, String)> = Vec::new();
    let search_needle = state.star_map.search_query.trim().to_lowercase();

    if let Some(topo) = &state.graph_topology {
        for e in &topo.edges {
            let rk = StarRelationKind::from_str_lossy(&e.kind);
            sampled_rel_counts[rk.index()] += 1;
        }
        if !topo.stats.edges_by_kind.is_empty() {
            for (k, st) in &topo.stats.edges_by_kind {
                let rk = StarRelationKind::from_str_lossy(k);
                total_rel_counts[rk.index()] += st.count;
            }
        } else {
            for (k, &c) in &topo.stats.edge_counts {
                let rk = StarRelationKind::from_str_lossy(k);
                total_rel_counts[rk.index()] += c;
            }
        }
        if !search_needle.is_empty() {
            for (idx, n) in topo.nodes.iter().enumerate() {
                if contains_case_insensitive(&n.label, &search_needle)
                    || contains_case_insensitive(&n.id, &search_needle)
                    || contains_case_insensitive(&n.ptr, &search_needle)
                    || contains_case_insensitive(&n.source, &search_needle)
                {
                    search_matches.push((idx, n.id.clone(), n.ptr.clone()));
                }
            }
        }
    }

    let mut ptr_to_open: Option<String> = None;
    let mut jump_search_query: Option<String> = None;
    let mut focus_node_idx: Option<usize> = None;

    // ── 顶部控制台：双视角切换 + 5 类可交互关系筛选 + 星图定位搜索 ──────────
    themed_glass_card(ui, Some(tp.accent_highlight), |ui| {
        // 第 1 行：标题 + 双视角胶囊切换 + 右侧织网/刷新动作
        ui.horizontal_wrapped(|ui| {
            render_section_title(
                ui,
                IconKind::Galaxy,
                "3D 记忆星图 · 天文星座拓扑台",
                tp.accent_highlight,
                elapsed,
            );
            ui.add_space(6.0);

            // 双视角布局切换胶囊（关系星座视图 / 平台拓扑视图）
            for mode in StarMapViewMode::ALL {
                let active = state.star_map.view_mode == mode;
                let accent = match mode {
                    StarMapViewMode::RelationConstellation => {
                        StarRelationKind::SemanticBridge.color()
                    }
                    StarMapViewMode::PlatformTopology => tp.accent_primary,
                };
                if filter_chip(ui, mode.label_zh(), None, active, accent, elapsed).clicked() {
                    state.star_map.view_mode = mode;
                }
            }

            ui.scope(|ui| {
                if action_pill_button(
                    ui,
                    Some(IconKind::Sparkles),
                    if state.graph_enrich_busy {
                        "织网中…"
                    } else {
                        "实网织边"
                    },
                    crate::theme::active_palette().semantic_warn,
                    !state.graph_enrich_busy,
                    elapsed,
                )
                .on_hover_text("执行实网织边 (POST /api/echo/graph/enrich, dry_run=false)")
                .clicked()
                    && !state.graph_enrich_busy
                {
                    state.graph_enrich_busy = true;
                    state.graph_enrich_error = None;
                    api.trigger_graph_enrich(false);
                }

                if action_pill_button(
                    ui,
                    Some(IconKind::Play),
                    if state.graph_enrich_busy {
                        "试跑中…"
                    } else {
                        "试跑织网"
                    },
                    tp.accent_primary,
                    false,
                    elapsed,
                )
                .on_hover_text("安全预演跨平台织网统计 (dry_run=true，不写库)")
                .clicked()
                    && !state.graph_enrich_busy
                {
                    state.graph_enrich_busy = true;
                    state.graph_enrich_error = None;
                    api.trigger_graph_enrich(true);
                }

                if action_pill_button(
                    ui,
                    Some(IconKind::RefreshSync),
                    if state.graph_topology_busy {
                        "刷新中…"
                    } else {
                        "刷新拓扑"
                    },
                    tp.accent_secondary,
                    false,
                    elapsed,
                )
                .clicked()
                    && !state.graph_topology_busy
                {
                    state.graph_topology_busy = true;
                    state.graph_topology_error = None;
                    api.fetch_graph_topology(
                        non_empty_opt(&state.hmm_session_id),
                        Some(state.star_map.limit_nodes),
                    );
                }
            });
        });

        ui.add_space(7.0);

        // 第 2 行：可交互 5 类关系筛选徽章（单击开关 / 双击独奏）+ 核心摘要计数
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.spacing_mut().item_spacing.y = 5.0;

            let enabled_count = state
                .star_map
                .relation_enabled
                .iter()
                .filter(|&&v| v)
                .count();
            for kind in StarRelationKind::ALL {
                let enabled = state.star_map.is_relation_enabled(kind);
                let solo = enabled && enabled_count == 1;
                let resp = render_relation_filter_pill(
                    ui,
                    kind,
                    sampled_rel_counts[kind.index()],
                    total_rel_counts[kind.index()],
                    enabled,
                    solo,
                );
                if resp.double_clicked() {
                    state.star_map.solo_relation(kind);
                } else if resp.clicked() {
                    state.star_map.toggle_relation(kind);
                }
            }

            if state.star_map.any_relation_disabled() {
                if action_pill_button(ui, None, "显示全部", tp.accent_secondary, false, elapsed)
                    .on_hover_text("恢复显示全部 5 类关系星区")
                    .clicked()
                {
                    state.star_map.reset_relations();
                }
            }

            ui.add_space(4.0);
            if let Some(topo) = &state.graph_topology {
                let st = &topo.stats;
                let total_nodes = st.total_nodes.max(topo.nodes.len());
                let total_edges = st.total_edges.max(topo.edges.len());
                render_chip_badge(
                    ui,
                    &format!("星体 {}/{}", topo.nodes.len(), total_nodes),
                    tp.accent_secondary,
                );
                render_chip_badge(
                    ui,
                    &format!("星轨 {}/{}", topo.edges.len(), total_edges),
                    tp.accent_primary,
                );
                render_chip_badge(
                    ui,
                    &format!("跨平台桥 {}", st.cross_platform_edges),
                    crate::theme::active_palette().semantic_ok,
                );
                if st.active_pulse_nodes > 0 {
                    render_chip_badge(
                        ui,
                        &format!("HMM 脉搏 {}", st.active_pulse_nodes),
                        crate::theme::active_palette().seal_red,
                    );
                }
                if let Some(ms) = topo.ms {
                    render_chip_badge(ui, &format!("{ms}ms"), tp.text_muted);
                }
            } else if state.graph_topology_busy {
                status_beacon(
                    ui,
                    "正在采样 echo-graph.db 3D 记忆星图拓扑…",
                    tp.accent_secondary,
                    true,
                    elapsed,
                );
            } else {
                render_chip_badge(ui, "等待同步 3D 记忆拓扑", tp.text_muted);
            }
        });

        ui.add_space(7.0);

        // 第 3 行：星图定位搜索框 + 主干密度/跨平台/自转开关 + 重置视角
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.spacing_mut().item_spacing.y = 5.0;

            let search_resp = ui.add(
                egui::TextEdit::singleline(&mut state.star_map.search_query)
                    .hint_text("定位恒星名称 / 门牌 / 来源…")
                    .desired_width(196.0)
                    .margin(Margin::symmetric(9, 5)),
            );
            let enter_focus =
                search_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));

            if !search_needle.is_empty() {
                let match_cnt = search_matches.len();
                render_chip_badge(
                    ui,
                    &format!("命中 {match_cnt}"),
                    if match_cnt > 0 {
                        crate::theme::active_palette().semantic_ok
                    } else {
                        tp.text_muted
                    },
                );
                if match_cnt > 0
                    && (enter_focus
                        || action_pill_button(
                            ui,
                            Some(IconKind::SearchEcho),
                            "聚焦定位",
                            StarRelationKind::SemanticBridge.color(),
                            false,
                            elapsed,
                        )
                        .on_hover_text("将视野平滑旋转至下一颗匹配恒星并选中查看详情")
                        .clicked())
                {
                    let pick = state.star_map.search_match_cursor % match_cnt;
                    state.star_map.search_match_cursor = (pick + 1) % match_cnt;
                    if let Some((idx, nid, ptr)) = search_matches.get(pick) {
                        state.star_map.selected_node_id = Some(nid.clone());
                        focus_node_idx = Some(*idx);
                        if !ptr.trim().is_empty() {
                            ptr_to_open = Some(ptr.clone());
                        }
                    }
                }
                if action_pill_button(
                    ui,
                    Some(IconKind::Close),
                    "",
                    tp.text_secondary,
                    false,
                    elapsed,
                )
                .on_hover_text("清空星图搜索")
                .clicked()
                {
                    state.star_map.search_query.clear();
                    state.star_map.search_match_cursor = 0;
                }
            }

            toggle_pill_switch(
                ui,
                &mut state.star_map.backbone_only,
                "仅看主干",
                StarRelationKind::SemanticBridge.color(),
            )
            .on_hover_text("默认弱化/隐藏密集的时序邻接细丝，避免蜘蛛网糊屏；悬停某颗星时仍自动显现其全部 1-hop 时序连线");

            toggle_pill_switch(
                ui,
                &mut state.star_map.only_cross_platform,
                "聚焦跨平台桥边",
                tp.accent_primary,
            );

            toggle_pill_switch(
                ui,
                &mut state.star_map.auto_rotate,
                "自动自转",
                crate::theme::active_palette().semantic_ok,
            );

            if action_pill_button(
                ui,
                Some(IconKind::RefreshSync),
                "重置视角",
                tp.text_secondary,
                false,
                elapsed,
            )
            .clicked()
            {
                state.star_map.reset_camera();
            }

            if state.star_map.view_mode == StarMapViewMode::PlatformTopology {
                ui.add_space(4.0);
                render_chip_badge(ui, "鎏金星芒: 墨锚点", StarRelationKind::MoAnchor.color());
                render_chip_badge(ui, "钴蓝: DSH", tp.semantic_info);
                render_chip_badge(ui, "紫罗兰: Antigravity", StarRelationKind::CoEntity.color());
                render_chip_badge(ui, "海沫青: Native", StarRelationKind::SemanticBridge.color());
            }
        });

        // 织网回执条（诚实展示 dry_run / 只读拒写 / 错误原因，绝不静默吞错）
        if let Some(enr) = &state.graph_last_enrich {
            ui.add_space(7.0);
            let is_err = !enr.ok || enr.readonly;
            let col = if !enr.ok {
                crate::theme::active_palette().semantic_err
            } else if enr.readonly {
                crate::theme::active_palette().semantic_warn
            } else if enr.written {
                crate::theme::active_palette().semantic_ok
            } else {
                tp.accent_secondary
            };
            Frame::NONE
                .fill(palette::mix_color(tp.bg_input, col, 0.12, 224))
                .stroke(Stroke::new(1.0_f32, palette::with_alpha(col, 150)))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::symmetric(12, 7))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        render_chip_badge(
                            ui,
                            if enr.dry_run {
                                "试跑织网 dry_run"
                            } else if enr.written {
                                "实网织边已落库"
                            } else if enr.readonly {
                                "只读模式未写入"
                            } else {
                                "织网回执"
                            },
                            col,
                        );
                        if let Some(tot) = &enr.totals {
                            render_chip_badge(
                                ui,
                                &format!(
                                    "节点 +{} · 边 +{} · 跨平台边 {}",
                                    tot.nodes_upserted,
                                    tot.edges_upserted,
                                    tot.cross_platform_edges
                                ),
                                tp.text_primary,
                            );
                        }
                        if let Some(ms) = enr.ms {
                            render_chip_badge(ui, &format!("{ms}ms"), tp.text_muted);
                        }
                        if let Some(code) = enr.code.as_deref().filter(|s| !s.is_empty()) {
                            render_chip_badge(ui, code, col);
                        }
                        if let Some(msg) = enr
                            .error
                            .as_deref()
                            .or(enr.reason.as_deref())
                            .or(enr.status.as_deref())
                            .filter(|s| !s.trim().is_empty())
                        {
                            ui.label(RichText::new(msg).size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)).color(if is_err {
                                col
                            } else {
                                tp.text_secondary
                            }));
                        }
                    });
                });
        }

        if let Some(err) = state
            .graph_topology_error
            .as_deref()
            .or(state.graph_enrich_error.as_deref())
        {
            ui.add_space(6.0);
            Frame::NONE
                .fill(palette::mix_color(
                    tp.bg_input,
                    crate::theme::active_palette().semantic_err,
                    0.12,
                    224,
                ))
                .stroke(Stroke::new(
                    1.0_f32,
                    palette::with_alpha(crate::theme::active_palette().semantic_err, 155),
                ))
                .corner_radius(CornerRadius::same(9))
                .inner_margin(Margin::symmetric(11, 6))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        render_inline_icon(
                            ui,
                            IconKind::Error,
                            14.0,
                            crate::theme::active_palette().semantic_err,
                            elapsed,
                        );
                        ui.label(
                            RichText::new(format!("星图/织网接口异常: {err}"))
                                .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                                .color(crate::theme::active_palette().semantic_err),
                        );
                    });
                });
        }
    });

    // 若用户点击「聚焦定位」，先确保布局已计算并立即平滑旋转相机至目标星
    if let Some(idx) = focus_node_idx {
        if let Some(topo) = state.graph_topology.as_deref() {
            ensure_starmap_layout(
                &mut state.star_map,
                topo,
                state.graph_topology_fingerprint,
            );
            if let Some(&pos3) = state.star_map.layout_positions.get(idx) {
                state.star_map.focus_on_position(pos3);
            }
        }
    }

    ui.add_space(10.0);

    // 准备当前选中恒星快照（用于在右侧展示恒星档案 + 一键聚焦/跳转检索）
    let selected_star_snap: Option<(usize, GraphTopologyNode, StarRelationKind, [usize; 5])> =
        state
            .star_map
            .selected_node_id
            .as_deref()
            .and_then(|sel_id| {
                let topo = state.graph_topology.as_ref()?;
                let idx = topo.nodes.iter().position(|n| n.id == sel_id)?;
                let node = topo.nodes.get(idx)?.clone();
                let rel = state
                    .star_map
                    .node_primary_relations
                    .get(idx)
                    .copied()
                    .unwrap_or_else(|| {
                        node.primary_relation
                            .as_deref()
                            .and_then(StarRelationKind::from_str_opt)
                            .unwrap_or_else(|| {
                                if classify_star_node(&node) == StarNodeClass::MoAnchor {
                                    StarRelationKind::MoAnchor
                                } else {
                                    StarRelationKind::Adjacent
                                }
                            })
                    });
                let mut rel_deg = [0usize; 5];
                for e in &topo.edges {
                    if e.src == sel_id || e.dst == sel_id {
                        let rk = StarRelationKind::from_str_lossy(&e.kind);
                        rel_deg[rk.index()] += 1;
                    }
                }
                Some((idx, node, rel, rel_deg))
            });

    let has_open_drawer = state.open_busy
        || state.open_result.is_some()
        || state.open_error.is_some()
        || state.open_ptr.is_some();
    let has_side_panel = selected_star_snap.is_some() || has_open_drawer;

    let mut close_open_drawer = false;
    let mut clear_selected_star = false;
    let mut focus_selected_idx: Option<usize> = None;
    let canvas_h = ui.available_height().clamp(380.0, 660.0);

    if has_side_panel {
        let total_w = ui.available_width();
        let left_w = (total_w * 0.62).max(360.0);
        let right_w = (total_w - left_w - 12.0).max(260.0);
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                vec2(left_w, canvas_h),
                Layout::top_down(Align::LEFT),
                |ui| {
                    render_starmap_3d_canvas(ui, state, canvas_h, elapsed, &mut ptr_to_open);
                },
            );
            ui.add_space(12.0);
            ui.allocate_ui_with_layout(
                vec2(right_w, canvas_h),
                Layout::top_down(Align::LEFT),
                |ui| {
                    if let Some((sel_idx, sel_node, sel_rel, rel_deg)) = &selected_star_snap {
                        render_selected_star_card(
                            ui,
                            *sel_idx,
                            sel_node,
                            *sel_rel,
                            *rel_deg,
                            elapsed,
                            &mut focus_selected_idx,
                            &mut ptr_to_open,
                            &mut jump_search_query,
                            &mut clear_selected_star,
                        );
                        if has_open_drawer {
                            ui.add_space(8.0);
                        }
                    }
                    if has_open_drawer {
                        render_echo_open_drawer(
                            ui,
                            state,
                            elapsed,
                            &mut ptr_to_open,
                            &mut close_open_drawer,
                        );
                    }
                },
            );
        });
    } else {
        render_starmap_3d_canvas(ui, state, canvas_h, elapsed, &mut ptr_to_open);
    }

    if let Some(idx) = focus_selected_idx {
        if let Some(&pos3) = state.star_map.layout_positions.get(idx) {
            state.star_map.focus_on_position(pos3);
        }
    }
    if clear_selected_star {
        state.star_map.selected_node_id = None;
        if !has_open_drawer {
            close_open_drawer = true;
        }
    }
    if close_open_drawer {
        state.open_ptr = None;
        state.open_source_id=None;
        state.open_result = None;
        state.open_error = None;
        state.open_busy = false;
    }
    if let Some(ptr) = ptr_to_open {
        let source=state.graph_topology.as_ref().and_then(|topo|topo.nodes.iter().find(|node|
            node.ptr==ptr && Some(&node.id)==state.star_map.selected_node_id.as_ref()))
            .and_then(|node|node.sid.clone()).or_else(|| {
                if state.star_map.selected_node_id.is_none() { state.open_source_id.clone() } else {None}
            });
        state.open_echo_evidence(api,ptr,source);
    }
    if let Some(q) = jump_search_query {
        state.search_query = q.clone();
        state.search_mode = SearchMode::EchoGraph;
        state.echo_sub_tab = EchoSubTab::Search;
        state.search_busy = true;
        state.search_error = None;
        api.search_unified(
            q,
            state.search_mode,
            state.echo_surface,
            state.search_limit,
            non_empty_opt(&state.hmm_session_id),
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn render_selected_star_card(
    ui: &mut Ui,
    idx: usize,
    node: &GraphTopologyNode,
    primary_rel: StarRelationKind,
    rel_deg: [usize; 5],
    elapsed: f32,
    focus_idx: &mut Option<usize>,
    ptr_to_open: &mut Option<String>,
    jump_search_query: &mut Option<String>,
    close_clicked: &mut bool,
) {
    let tp = active_palette();
    let accent = primary_rel.color();
    themed_glass_card(ui, Some(accent), |ui| {
        ui.horizontal(|ui| {
            render_inline_icon(ui, IconKind::Galaxy, 14.5, accent, elapsed);
            let title = if !node.label.trim().is_empty() {
                truncate_chars(&node.label, 22)
            } else {
                truncate_chars(&node.id, 22)
            };
            ui.label(crate::ui_kit::bold_text(&title, 13.5, tp.text_primary));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if action_pill_button(
                    ui,
                    Some(IconKind::Close),
                    "",
                    tp.text_secondary,
                    false,
                    elapsed,
                )
                .on_hover_text("取消选中恒星")
                .clicked()
                {
                    *close_clicked = true;
                }
            });
        });

        ui.add_space(5.0);
        ui.horizontal_wrapped(|ui| {
            render_chip_badge(ui, primary_rel.sector_title(), accent);
            if !node.source.trim().is_empty() {
                render_chip_badge(ui, &node.source, tp.accent_secondary);
            }
            if !node.kind.trim().is_empty() {
                render_chip_badge(ui, &node.kind, tp.text_secondary);
            }
            render_chip_badge(
                ui,
                &format!("度 {} · 调用 {}", node.degree, node.calls),
                tp.text_muted,
            );
            if node.active_pulse > 0.01 {
                render_chip_badge(
                    ui,
                    &format!("脉搏 {:.2}", node.active_pulse),
                    crate::theme::active_palette().seal_red,
                );
            }
        });

        // 1-hop 关系构成微徽章
        let has_rel_breakdown = rel_deg.iter().any(|&c| c > 0);
        if has_rel_breakdown {
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                for kind in StarRelationKind::ALL {
                    let c = rel_deg[kind.index()];
                    if c > 0 {
                        render_chip_badge(ui, &format!("{} {}", kind.label_zh(), c), kind.color());
                    }
                }
            });
        }

        if !node.ptr.trim().is_empty() {
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!("门牌: {}", truncate_chars(&node.ptr, 42)))
                    .monospace()
                    .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                    .color(crate::theme::active_palette().semantic_ok),
            );
        }

        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if action_pill_button(
                ui,
                Some(IconKind::Galaxy),
                "聚焦视角",
                accent,
                false,
                elapsed,
            )
            .clicked()
            {
                *focus_idx = Some(idx);
            }
            if !node.ptr.trim().is_empty()
                && action_pill_button(
                    ui,
                    Some(IconKind::Layers),
                    "展开一手原文",
                    tp.accent_secondary,
                    false,
                    elapsed,
                )
                .clicked()
            {
                *ptr_to_open = Some(node.ptr.clone());
            }
            let search_seed = if !node.label.trim().is_empty() {
                node.label.trim().to_string()
            } else {
                node.id.trim().to_string()
            };
            if !search_seed.is_empty()
                && action_pill_button(
                    ui,
                    Some(IconKind::SearchEcho),
                    "在 ECHO 中检索",
                    tp.accent_primary,
                    false,
                    elapsed,
                )
                .on_hover_text("携带该恒星关键词跳转至真 ECHO 图记忆检索")
                .clicked()
            {
                *jump_search_query = Some(truncate_chars(&search_seed, 32));
            }
        });
    });
}

fn render_starmap_3d_canvas(
    ui: &mut Ui,
    state: &mut PanelsState,
    canvas_h: f32,
    elapsed: f32,
    ptr_to_open: &mut Option<String>,
) {
    let tp = active_palette();
    let dt = ui.ctx().input(|i| i.stable_dt).clamp(0.001, 0.05);

    let desired = vec2(ui.available_width().max(320.0), canvas_h);
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::click_and_drag());
    let p = ui.painter_at(rect);

    // 1. 深空暗玻璃底座 + 克制星云底辉 + 轻盈经纬网格 + 远景背景星尘
    paint_glass_panel(&p, rect, 16.0, tp.bg_deep, tp.accent_highlight, true);
    let nebula_a = if tp.is_light { 10 } else { 14 };
    paint_radial_glow(
        &p,
        pos2(
            rect.left() + rect.width() * 0.24,
            rect.top() + rect.height() * 0.26,
        ),
        rect.width().min(rect.height()) * 0.52,
        tp.accent_primary,
        nebula_a,
    );
    paint_radial_glow(
        &p,
        pos2(
            rect.right() - rect.width() * 0.22,
            rect.bottom() - rect.height() * 0.22,
        ),
        rect.width().min(rect.height()) * 0.46,
        tp.accent_secondary,
        nebula_a,
    );
    paint_canvas_tech_grid(&p, rect, tp.accent_secondary, 48.0);
    paint_starfield_dots(&p, rect, 54, elapsed);

    // 2. 平滑更新关系筛选淡隐与聚焦相机动画
    let fade_animating = state.star_map.step_relation_fades(dt);
    let mut focus_animating = false;

    // 轨道相机交互：鼠标左键拖拽 360 deg 旋转 + 松手惯性滑行 + 滚轮缩放 + 自动缓慢自转
    if resp.dragged_by(egui::PointerButton::Primary) {
        let delta = resp.drag_delta();
        let dyaw = delta.x * 0.0085;
        let dpitch = delta.y * 0.0075;
        state.star_map.focus_target_yaw = None;
        state.star_map.focus_target_pitch = None;
        state.star_map.focus_target_zoom = None;
        state.star_map.yaw = (state.star_map.yaw + dyaw) % TAU;
        state.star_map.pitch = (state.star_map.pitch + dpitch).clamp(-1.28, 1.28);
        state.star_map.vel_yaw = dyaw / dt.max(0.008);
        state.star_map.vel_pitch = dpitch / dt.max(0.008);
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
    } else if state.star_map.focus_target_yaw.is_some() {
        focus_animating = state.star_map.step_focus_camera(dt);
    } else {
        // 惯性阻尼旋转
        let damping = (-4.2 * dt).exp();
        if state.star_map.vel_yaw.abs() > 0.002 || state.star_map.vel_pitch.abs() > 0.002 {
            state.star_map.yaw = (state.star_map.yaw + state.star_map.vel_yaw * dt) % TAU;
            state.star_map.pitch =
                (state.star_map.pitch + state.star_map.vel_pitch * dt).clamp(-1.28, 1.28);
            state.star_map.vel_yaw *= damping;
            state.star_map.vel_pitch *= damping;
        } else {
            state.star_map.vel_yaw = 0.0;
            state.star_map.vel_pitch = 0.0;
            if state.star_map.auto_rotate {
                state.star_map.yaw = (state.star_map.yaw + dt * 0.13) % TAU;
            }
        }
    }

    if resp.hovered() {
        let scroll_y = ui.ctx().input(|i| i.smooth_scroll_delta.y);
        if scroll_y.abs() > 0.1 {
            state.star_map.focus_target_zoom = None;
            let factor = (1.0 + scroll_y * 0.0018).clamp(0.82, 1.22);
            state.star_map.zoom = (state.star_map.zoom * factor).clamp(0.45, 2.8);
        }
    }

    // 3. 3D 旋转天球经纬星环 + 5 大星座分区中文名自然投影
    paint_celestial_sphere_and_sectors(
        &p,
        rect,
        state.star_map.yaw,
        state.star_map.pitch,
        state.star_map.zoom,
        state.star_map.view_mode,
        &state.star_map.relation_alpha,
        tp.accent_secondary,
        tp.accent_primary,
    );

    let Some(topo) = state.graph_topology.as_deref() else {
        p.text(
            rect.center(),
            Align2::CENTER_CENTER,
            if state.graph_topology_busy {
                "正在向 echo-graph.db 采样 3D 记忆星图…"
            } else {
                "点击上方「刷新拓扑」装载 3D 记忆星图"
            },
            FontId::proportional(14.0),
            tp.text_secondary,
        );
        if state.graph_topology_busy {
            let focused = ui.ctx().input(|i| i.focused);
            let delay = if !focused {
                std::time::Duration::from_millis(500)
            } else {
                std::time::Duration::from_millis(120)
            };
            ui.ctx().request_repaint_after(delay);
        }
        return;
    };

    if !topo.ok || !topo.graph_ready || topo.nodes.is_empty() {
        let msg = topo
            .error
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(if !topo.graph_ready {
                "图记忆索引尚未就绪，可先点击「试跑织网」或「实网织边」构建星图边网。"
            } else {
                "当前采样范围内暂无记忆星图节点，可点击「实网织边」或「刷新拓扑」。"
            });
        p.text(
            rect.center(),
            Align2::CENTER_CENTER,
            msg,
            FontId::proportional(14.0),
            crate::theme::active_palette().semantic_warn,
        );
        if state.graph_topology_busy {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(120));
        }
        return;
    }

    ensure_starmap_layout(
        &mut state.star_map,
        &topo,
        state.graph_topology_fingerprint,
    );

    let n = topo.nodes.len();
    let search_needle = state.star_map.search_query.trim().to_lowercase();
    let mut search_hits: HashSet<usize> = HashSet::new();
    let mut id_to_idx: HashMap<&str, usize> = HashMap::with_capacity(n);

    // 4. 投影所有 3D 星点（克制三档星等尺寸）
    let mut projected: Vec<ProjectedStar> = Vec::with_capacity(n);
    let mut magnitudes: Vec<StarMagnitude> = Vec::with_capacity(n);
    let mut node_classes: Vec<StarNodeClass> = Vec::with_capacity(n);

    for (idx, node) in topo.nodes.iter().enumerate() {
        id_to_idx.insert(node.id.as_str(), idx);
        if !search_needle.is_empty()
            && (contains_case_insensitive(&node.label, &search_needle)
                || contains_case_insensitive(&node.id, &search_needle)
                || contains_case_insensitive(&node.ptr, &search_needle)
                || contains_case_insensitive(&node.source, &search_needle))
        {
            search_hits.insert(idx);
        }

        let pos3 = state
            .star_map
            .layout_positions
            .get(idx)
            .copied()
            .unwrap_or([0.0, 0.0, 0.0]);
        let (screen, depth_z, persp) = project_star_3d(
            pos3,
            state.star_map.yaw,
            state.star_map.pitch,
            state.star_map.zoom,
            rect,
        );
        let class = classify_star_node(node);
        let mag = classify_star_magnitude(node, class);
        // 克制的三档星等基础半径（一等 4.6px / 二等 3.1px / 三等 2.0px）
        let (base_r, r_min, r_max) = match mag {
            StarMagnitude::First => (4.6_f32, 3.3_f32, 6.2_f32),
            StarMagnitude::Second => (3.1_f32, 2.2_f32, 4.3_f32),
            StarMagnitude::Third => (2.0_f32, 1.5_f32, 2.9_f32),
        };
        let radius = (base_r * persp.clamp(0.74, 1.32)).clamp(r_min, r_max);
        node_classes.push(class);
        magnitudes.push(mag);
        projected.push(ProjectedStar {
            index: idx,
            screen,
            depth_z,
            persp,
            radius,
        });
    }

    // 计算每个节点在当前 5 类关系开关下的平滑可见度（专属星点随关系关闭平滑淡隐）
    let mut node_vis_fade: Vec<f32> = (0..n)
        .map(|i| {
            let rk = state
                .star_map
                .node_primary_relations
                .get(i)
                .copied()
                .unwrap_or(StarRelationKind::Adjacent);
            state.star_map.relation_fade(rk)
        })
        .collect();
    for edge in &topo.edges {
        if state.star_map.only_cross_platform && !edge.cross_platform {
            continue;
        }
        let rk = StarRelationKind::from_str_lossy(&edge.kind);
        if state.star_map.backbone_only && rk == StarRelationKind::Adjacent {
            continue;
        }
        let ef = state.star_map.relation_fade(rk);
        if ef <= 0.02 {
            continue;
        }
        if let Some(&ia) = id_to_idx.get(edge.src.as_str()) {
            node_vis_fade[ia] = node_vis_fade[ia].max(ef);
        }
        if let Some(&ib) = id_to_idx.get(edge.dst.as_str()) {
            node_vis_fade[ib] = node_vis_fade[ib].max(ef);
        }
    }

    // 5. 悬停与点击命中测试（仅命中当前可见度 > 0.15 的恒星）
    let visible_projected: Vec<ProjectedStar> = projected
        .iter()
        .copied()
        .filter(|st| node_vis_fade.get(st.index).copied().unwrap_or(0.0) > 0.15)
        .collect();
    let hovered_idx = resp
        .hover_pos()
        .and_then(|ptr_pos| hit_test_projected_stars(&visible_projected, ptr_pos));
    let last_hovered_idx = ui
        .ctx()
        .data(|data| data.get_temp::<usize>(egui::Id::new("echo_star_last_hovered_idx")));
    if let Some(idx) = hovered_idx {
        ui.ctx()
            .data_mut(|data| data.insert_temp(egui::Id::new("echo_star_last_hovered_idx"), idx));
    }
    let visual_hover_idx = hovered_idx.or(last_hovered_idx);
    let motion = crate::theme::active_motion_mode();
    let (hover_blend, hover_animating) = crate::ui_motion::spring_value(
        ui.ctx(),
        egui::Id::new("echo_star_hover_blend"),
        if hovered_idx.is_some() { 1.0 } else { 0.0 },
        0.0,
        crate::ui_motion::SpringConfig::MICRO_HOVER,
        motion,
    );
    if hovered_idx.is_some() && !resp.dragged() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if resp.clicked() {
        if let Some(hit_i) = hovered_idx {
            if let Some(node) = topo.nodes.get(hit_i) {
                state.star_map.selected_node_id = Some(node.id.clone());
                if !node.ptr.trim().is_empty() {
                    *ptr_to_open = Some(node.ptr.clone());
                }
            }
        }
    }

    // 预构建悬停星 1-hop 星座聚光灯邻接集
    let only_cp = state.star_map.only_cross_platform;
    let backbone_only = state.star_map.backbone_only;
    let mut hover_neighbors: HashSet<usize> = HashSet::new();
    let mut hover_rel_counts = [0usize; 5];
    if let Some(h) = visual_hover_idx {
        for edge in &topo.edges {
            if only_cp && !edge.cross_platform {
                continue;
            }
            let rk = StarRelationKind::from_str_lossy(&edge.kind);
            if state.star_map.relation_fade(rk) <= 0.04 {
                continue;
            }
            let (Some(&ia), Some(&ib)) = (
                id_to_idx.get(edge.src.as_str()),
                id_to_idx.get(edge.dst.as_str()),
            ) else {
                continue;
            };
            if ia == h {
                hover_neighbors.insert(ib);
                hover_rel_counts[rk.index()] += 1;
            } else if ib == h {
                hover_neighbors.insert(ia);
                hover_rel_counts[rk.index()] += 1;
            }
        }
    }

    // 6. 差异化渲染 5 类星连线（含悬停聚光灯 16% 降噪与中点关系标签采集）
    let mut hover_edge_mid_tags: Vec<(Pos2, StarRelationKind)> = Vec::new();
    let mut bridge_comet_budget = 0usize;

    for (edge_idx, edge) in topo.edges.iter().enumerate() {
        if only_cp && !edge.cross_platform {
            continue;
        }
        let rk = StarRelationKind::from_str_lossy(&edge.kind);
        let rel_fade = state.star_map.relation_fade(rk);
        if rel_fade <= 0.02 {
            continue;
        }
        let Some(&ia) = id_to_idx.get(edge.src.as_str()) else {
            continue;
        };
        let Some(&ib) = id_to_idx.get(edge.dst.as_str()) else {
            continue;
        };
        if ia == ib {
            continue;
        }

        let touches_hover = visual_hover_idx.is_some_and(|h| h == ia || h == ib);
        // 仅看主干模式：过滤背景 adjacent 细丝，但悬停星的直接时序边依然在聚光灯下呈现
        if backbone_only && rk == StarRelationKind::Adjacent && !touches_hover {
            continue;
        }

        let (Some(&pa), Some(&pb)) = (projected.get(ia), projected.get(ib)) else {
            continue;
        };
        let avg_z = (pa.depth_z + pb.depth_z) * 0.5;
        let depth_factor = ((avg_z + 1.35) / 2.65).clamp(0.24, 1.0);
        let spotlight =
            if visual_hover_idx.is_some() && (hovered_idx.is_some() || hover_blend > 0.01) {
                if touches_hover {
                    0.16 + hover_blend * 0.84
                } else {
                    1.0 - hover_blend * 0.84
                }
            } else {
                1.0
            };
        let col = rk.color();

        match rk {
            StarRelationKind::MoAnchor => {
                // 暖星金微光实线 (1.4px)
                let halo_a = (18.0 * depth_factor * rel_fade * spotlight).clamp(0.0, 26.0) as u8;
                let core_a = (if touches_hover { 215.0 } else { 112.0 }
                    * depth_factor
                    * rel_fade
                    * spotlight)
                    .clamp(4.0, 235.0) as u8;
                if halo_a > 2 {
                    p.line_segment(
                        [pa.screen, pb.screen],
                        Stroke::new(2.6_f32, palette::with_alpha(col, halo_a)),
                    );
                }
                p.line_segment(
                    [pa.screen, pb.screen],
                    Stroke::new(
                        if touches_hover { 2.0_f32 } else { 1.4_f32 },
                        palette::with_alpha(col, core_a),
                    ),
                );
                if touches_hover && hover_edge_mid_tags.len() < 16 {
                    hover_edge_mid_tags.push((pa.screen.lerp(pb.screen, 0.5), rk));
                }
            }
            StarRelationKind::SemanticBridge => {
                // 极光青微弧贝塞尔星桥连线 (1.25px)
                let mid = pa.screen.lerp(pb.screen, 0.5);
                let delta = pb.screen - pa.screen;
                let perp = vec2(-delta.y, delta.x);
                let len = perp.length().max(1.0);
                let bend =
                    (len * 0.14).clamp(8.0, 34.0) * if edge_idx % 2 == 0 { 1.0 } else { -1.0 };
                let ctrl = mid + (perp / len) * bend;
                let arc_pts = quad_bezier_points(pa.screen, ctrl, pb.screen, 16);

                let halo_a = (18.0 * depth_factor * rel_fade * spotlight).clamp(0.0, 34.0) as u8;
                let core_a = (if touches_hover { 225.0 } else { 128.0 }
                    * depth_factor
                    * rel_fade
                    * spotlight)
                    .clamp(5.0, 240.0) as u8;
                if halo_a > 2 {
                    p.add(Shape::line(
                        arc_pts.clone(),
                        Stroke::new(2.8_f32, palette::with_alpha(col, halo_a)),
                    ));
                }
                p.add(Shape::line(
                    arc_pts,
                    Stroke::new(
                        if touches_hover { 1.9_f32 } else { 1.25_f32 },
                        palette::with_alpha(col, core_a),
                    ),
                ));

                // 仅对悬停边或少量跨平台星桥点缀克制流光微星
                if touches_hover
                    || (edge.cross_platform
                        && bridge_comet_budget < 20
                        && visual_hover_idx.is_none())
                {
                    bridge_comet_budget += 1;
                    let speed = 0.22 + (edge_idx % 5) as f32 * 0.03;
                    let flow_t = (elapsed * speed + edge_idx as f32 * 0.173).fract();
                    paint_bezier_comet(&p, pa.screen, ctrl, pb.screen, flow_t, 4, col, 1.8);
                }
                if touches_hover && hover_edge_mid_tags.len() < 16 {
                    let arc_mid = quad_bezier_eval(pa.screen, ctrl, pb.screen, 0.5);
                    hover_edge_mid_tags.push((arc_mid, rk));
                }
            }
            StarRelationKind::CoEntity => {
                // 星云紫细实线 (1.1px)
                let a = (if touches_hover { 210.0 } else { 96.0 }
                    * depth_factor
                    * rel_fade
                    * spotlight)
                    .clamp(4.0, 225.0) as u8;
                p.line_segment(
                    [pa.screen, pb.screen],
                    Stroke::new(
                        if touches_hover { 1.7_f32 } else { 1.1_f32 },
                        palette::with_alpha(col, a),
                    ),
                );
                if touches_hover && hover_edge_mid_tags.len() < 16 {
                    hover_edge_mid_tags.push((pa.screen.lerp(pb.screen, 0.5), rk));
                }
            }
            StarRelationKind::BlockChain => {
                // 珊瑚橙带方向微箭头分段感连线 (1.25px)
                let a = (if touches_hover { 220.0 } else { 114.0 }
                    * depth_factor
                    * rel_fade
                    * spotlight)
                    .clamp(5.0, 232.0) as u8;
                let stroke_w = if touches_hover { 1.85_f32 } else { 1.25_f32 };
                let line_col = palette::with_alpha(col, a);
                paint_directional_chain_edge(&p, pa.screen, pb.screen, stroke_w, line_col);
                if touches_hover && hover_edge_mid_tags.len() < 16 {
                    hover_edge_mid_tags.push((pa.screen.lerp(pb.screen, 0.5), rk));
                }
            }
            StarRelationKind::Adjacent => {
                // 苍穹银蓝极细背景星轨 (0.65px, alpha <= 42；悬停时清晰浮现)
                let base_a = if touches_hover { 155.0 } else { 40.0 };
                let a = (base_a * depth_factor * rel_fade * spotlight)
                    .clamp(2.0, if touches_hover { 175.0 } else { 42.0 })
                    as u8;
                p.line_segment(
                    [pa.screen, pb.screen],
                    Stroke::new(
                        if touches_hover { 0.95_f32 } else { 0.65_f32 },
                        palette::with_alpha(col, a),
                    ),
                );
                if touches_hover && hover_edge_mid_tags.len() < 16 {
                    hover_edge_mid_tags.push((pa.screen.lerp(pb.screen, 0.5), rk));
                }
            }
        }
    }

    // 7. Painter's Algorithm：按 depth_z 从远到近绘制克制三档星等 + 锐利星核
    let mut draw_order: Vec<usize> = (0..n).collect();
    draw_order.sort_by(|&a, &b| {
        let za = projected.get(a).map(|s| s.depth_z).unwrap_or(0.0);
        let zb = projected.get(b).map(|s| s.depth_z).unwrap_or(0.0);
        za.total_cmp(&zb)
    });

    let mut label_candidates: Vec<(i32, usize, Pos2, f32, String, Color32, f32, u8, bool)> =
        Vec::with_capacity(48);

    for idx in draw_order {
        let vis_fade = node_vis_fade.get(idx).copied().unwrap_or(0.0);
        if vis_fade <= 0.03 {
            continue;
        }
        let (Some(&st), Some(node), Some(&class), Some(&mag)) = (
            projected.get(idx),
            topo.nodes.get(idx),
            node_classes.get(idx),
            magnitudes.get(idx),
        ) else {
            continue;
        };
        let rel = state
            .star_map
            .node_primary_relations
            .get(idx)
            .copied()
            .unwrap_or(StarRelationKind::Adjacent);
        let col = match state.star_map.view_mode {
            StarMapViewMode::RelationConstellation => rel.color(),
            StarMapViewMode::PlatformTopology => star_class_color(class),
        };

        let is_hovered = visual_hover_idx == Some(idx);
        let is_selected = state.star_map.selected_node_id.as_deref() == Some(node.id.as_str());
        let is_neighbor = hover_neighbors.contains(&idx);
        let is_search_hit = search_hits.contains(&idx);

        // 悬停星座聚光灯：无关恒星平滑降至 16% 透明度
        let spotlight =
            if visual_hover_idx.is_some() && (hovered_idx.is_some() || hover_blend > 0.01) {
                if is_hovered || is_neighbor || is_selected {
                    1.0
                } else {
                    1.0 - hover_blend * 0.84
                }
            } else {
                1.0
            };
        let depth_alpha = ((st.depth_z + 1.35) / 2.65).clamp(0.38, 1.0);
        let eff_alpha = (depth_alpha * vis_fade * spotlight).clamp(0.0, 1.0);
        if eff_alpha <= 0.02 {
            continue;
        }

        let r = if is_hovered {
            st.radius * (1.0 + hover_blend * 0.26)
        } else if is_selected || is_search_hit {
            st.radius * 1.15
        } else {
            st.radius
        };

        // HMM 活跃脉搏呼吸波纹环（克制优雅）
        if node.active_pulse > 0.01 && eff_alpha > 0.25 {
            let pulse_strength = (node.active_pulse as f32).clamp(0.2, 1.0);
            let wave = (elapsed * 0.62 + idx as f32 * 0.23).fract();
            let wr = r * (1.35 + wave * 2.1);
            let wa = ((1.0 - wave).powf(1.8) * 105.0 * pulse_strength * eff_alpha) as u8;
            if wa > 3 {
                p.circle_stroke(
                    st.screen,
                    wr,
                    Stroke::new(
                        1.15_f32,
                        palette::with_alpha(crate::theme::active_palette().seal_red, wa),
                    ),
                );
            }
        }

        // 搜索命中定位脉冲环
        if is_search_hit {
            let pulse = 0.55 + 0.45 * (elapsed * 3.4 + idx as f32).sin().abs();
            p.circle_stroke(
                st.screen,
                r + 4.5 + pulse * 2.6,
                Stroke::new(
                    1.3_f32,
                    palette::with_alpha(
                        StarRelationKind::SemanticBridge.color(),
                        (180.0 * pulse * eff_alpha) as u8,
                    ),
                ),
            );
        }

        // 克制三档星等渲染（告别 45 个点叠加过曝毛球；亮色主题自动换深邃高对比星核，杜绝白底白点）
        let core_base = if tp.is_light {
            palette::mix_color(col, tp.text_primary, 0.58, 255)
        } else {
            Color32::WHITE
        };
        match mag {
            StarMagnitude::First => {
                let halo_a = ((if tp.is_light { 34.0 } else { 24.0 }) * eff_alpha).min(38.0) as u8;
                if halo_a > 1 {
                    p.circle_filled(st.screen, r * 1.9, palette::with_alpha(col, halo_a));
                }
                p.circle_filled(
                    st.screen,
                    r,
                    palette::with_alpha(col, (242.0 * eff_alpha) as u8),
                );
                // 锐利星核 (1.25px)
                p.circle_filled(
                    st.screen,
                    1.25_f32,
                    palette::with_alpha(core_base, (245.0 * eff_alpha) as u8),
                );
            }
            StarMagnitude::Second => {
                let halo_a = ((if tp.is_light { 26.0 } else { 18.0 }) * eff_alpha).min(28.0) as u8;
                if halo_a > 1 {
                    p.circle_filled(st.screen, r * 1.6, palette::with_alpha(col, halo_a));
                }
                p.circle_filled(
                    st.screen,
                    r,
                    palette::with_alpha(col, (232.0 * eff_alpha) as u8),
                );
                // 锐利星核 (1.15px)
                p.circle_filled(
                    st.screen,
                    1.15_f32,
                    palette::with_alpha(core_base, (235.0 * eff_alpha) as u8),
                );
            }
            StarMagnitude::Third => {
                // 三等伴星无厚重光晕，呈现高对比清冽质感
                p.circle_filled(
                    st.screen,
                    r,
                    palette::with_alpha(col, (218.0 * eff_alpha) as u8),
                );
                p.circle_filled(
                    st.screen,
                    0.95_f32,
                    palette::with_alpha(core_base, (210.0 * eff_alpha) as u8),
                );
            }
        }

        // 仅在选中 / 悬停 / 搜索命中时展开细腻十字星芒与聚焦环
        if is_hovered || is_selected || is_search_hit {
            let ray = r * 2.55;
            let ray_a = ((if is_hovered { 215.0 } else { 175.0 }) * eff_alpha) as u8;
            let ray_col = palette::with_alpha(col, ray_a);
            p.line_segment(
                [st.screen + vec2(-ray, 0.0), st.screen + vec2(ray, 0.0)],
                Stroke::new(1.1_f32, ray_col),
            );
            p.line_segment(
                [st.screen + vec2(0.0, -ray), st.screen + vec2(0.0, ray)],
                Stroke::new(1.1_f32, ray_col),
            );
            let diag = ray * 0.48;
            let diag_col = palette::with_alpha(
                if tp.is_light { col } else { Color32::WHITE },
                (145.0 * eff_alpha) as u8,
            );
            p.line_segment(
                [st.screen + vec2(-diag, -diag), st.screen + vec2(diag, diag)],
                Stroke::new(0.75_f32, diag_col),
            );
            p.line_segment(
                [st.screen + vec2(diag, -diag), st.screen + vec2(-diag, diag)],
                Stroke::new(0.75_f32, diag_col),
            );
            p.circle_stroke(
                st.screen,
                r + 3.8,
                Stroke::new(
                    1.25_f32,
                    palette::with_alpha(
                        if tp.is_light { col } else { Color32::WHITE },
                        (200.0 * eff_alpha) as u8,
                    ),
                ),
            );
        }

        // 收集候选标签（按优先级进入 2D 边界框碰撞避让队列）
        let should_consider_label = is_hovered
            || is_selected
            || is_search_hit
            || is_neighbor
            || (hovered_idx.is_none()
                && depth_alpha > 0.56
                && (mag == StarMagnitude::First || node.degree >= 3));
        if should_consider_label {
            let priority = if is_hovered {
                100_000
            } else if is_selected {
                90_000
            } else if is_search_hit {
                80_000
            } else if is_neighbor {
                70_000 + (node.degree as i32) * 10
            } else {
                (node.degree as i32) * 25
                    + (node.calls.min(50) as i32) * 6
                    + (depth_alpha * 100.0) as i32
                    + if class == StarNodeClass::MoAnchor {
                        120
                    } else {
                        0
                    }
            };
            let lbl = if !node.label.trim().is_empty() {
                truncate_chars(&node.label, 14)
            } else {
                truncate_chars(&node.id, 14)
            };
            let font_sz = if is_hovered || is_selected {
                crate::theme::scaled_px(crate::theme::type_scale::CAPTION) + 1.0
            } else {
                crate::theme::scaled_px(crate::theme::type_scale::CAPTION)
            };
            let lbl_alpha = if is_hovered || is_selected || is_search_hit {
                245
            } else if is_neighbor {
                230
            } else {
                (195.0 * eff_alpha).clamp(70.0, 210.0) as u8
            };
            let pill_bg = is_hovered || is_selected || is_neighbor || is_search_hit;
            label_candidates.push((
                priority, idx, st.screen, r, lbl, col, font_sz, lbl_alpha, pill_bg,
            ));
        }
    }

    // 8. 2D 边界框碰撞避让：先登记底部操作提示占区，再绘制悬停边中点标签与 0 重叠星点标签
    let mut occupied: Vec<Rect> = Vec::with_capacity(64);
    occupied.push(Rect::from_min_max(
        pos2(rect.left(), rect.bottom() - 26.0),
        pos2(rect.right(), rect.bottom()),
    ));

    // 8a. 悬停聚光灯连线中点关系小胶囊（防重叠，最多 8 条）
    if hovered_idx.is_some() && !hover_edge_mid_tags.is_empty() {
        let mut drawn_edge_tags = 0usize;
        for (mid_pt, rk) in hover_edge_mid_tags {
            if drawn_edge_tags >= 8 {
                break;
            }
            let col = rk.color();
            let galley =
                p.layout_no_wrap(rk.label_zh().to_string(), FontId::proportional(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)), col);
            let box_size = galley.size() + vec2(10.0, 4.0);
            let tag_rect = Rect::from_center_size(mid_pt, box_size);
            if !rect.shrink(6.0).contains_rect(tag_rect) {
                continue;
            }
            if occupied.iter().any(|o| o.intersects(tag_rect.expand(2.0))) {
                continue;
            }
            occupied.push(tag_rect.expand(2.0));
            let cr = CornerRadius::same(7);
            p.rect_filled(tag_rect, cr, palette::mix_color(tp.bg_deep, col, 0.16, 224));
            p.rect_stroke(
                tag_rect,
                cr,
                Stroke::new(0.8_f32, palette::with_alpha(col, 150)),
                StrokeKind::Inside,
            );
            p.galley(
                pos2(
                    tag_rect.center().x - galley.size().x * 0.5,
                    tag_rect.center().y - galley.size().y * 0.5,
                ),
                galley,
                col,
            );
            drawn_edge_tags += 1;
        }
    }

    // 8b. 恒星名称 2D 碰撞避让排版（严格保证 0 文字重叠）
    label_candidates.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let inner_bounds = rect.shrink(6.0);
    for (_, _, screen, r, text, accent, font_sz, alpha, pill_bg) in label_candidates {
        let text_col = palette::with_alpha(tp.text_primary, alpha);
        let galley = p.layout_no_wrap(text, FontId::proportional(font_sz), text_col);
        let pad = if pill_bg {
            vec2(8.0, 4.0)
        } else {
            vec2(5.0, 2.0)
        };
        let box_sz = galley.size() + pad;

        // 优先放星点正下方，贴近画布底边时自动翻到星点上方
        let below_top = screen.y + r + 5.0;
        let cand_rect = if below_top + box_sz.y <= inner_bounds.bottom() {
            Rect::from_min_size(pos2(screen.x - box_sz.x * 0.5, below_top), box_sz)
        } else {
            Rect::from_min_size(
                pos2(screen.x - box_sz.x * 0.5, screen.y - r - 5.0 - box_sz.y),
                box_sz,
            )
        };

        if !inner_bounds.contains_rect(cand_rect) {
            continue;
        }
        let guard_rect = cand_rect.expand(2.5);
        if occupied.iter().any(|o| o.intersects(guard_rect)) {
            continue;
        }
        occupied.push(guard_rect);

        if pill_bg {
            let cr = CornerRadius::same(6);
            p.rect_filled(
                cand_rect,
                cr,
                palette::mix_color(tp.bg_deep, accent, 0.14, 218),
            );
            p.rect_stroke(
                cand_rect,
                cr,
                Stroke::new(0.8_f32, palette::with_alpha(accent, 125)),
                StrokeKind::Inside,
            );
        } else {
            p.rect_filled(
                cand_rect,
                CornerRadius::same(4),
                palette::with_alpha(tp.bg_deep, if tp.is_light { 165 } else { 150 }),
            );
        }
        p.galley(
            pos2(
                cand_rect.center().x - galley.size().x * 0.5,
                cand_rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            text_col,
        );
    }

    // 9. 悬停暗玻璃信息浮窗（展示星区、平台、度数与 1-hop 关系构成）
    if let Some(hit_i) = hovered_idx {
        if let (Some(node), Some(proj)) = (topo.nodes.get(hit_i), projected.get(hit_i)) {
            let anchor = proj.screen;
            let rel = state
                .star_map
                .node_primary_relations
                .get(hit_i)
                .copied()
                .unwrap_or(StarRelationKind::Adjacent);
            paint_starmap_hover_tooltip(&p, rect, anchor, node, rel, hover_rel_counts);
        }
    }

    // 10. 左下角轻量交互操作提示条
    let mode_hint = match state.star_map.view_mode {
        StarMapViewMode::RelationConstellation => "关系星座分区",
        StarMapViewMode::PlatformTopology => "平台拓扑分区",
    };
    p.text(
        pos2(rect.left() + 14.0, rect.bottom() - 10.0),
        Align2::LEFT_BOTTOM,
        format!(
            "{mode_hint} · 拖拽 360° 旋转 · 滚轮缩放 ({:.0}%) · 悬停进入星座聚光灯 · 点击选星看详情",
            state.star_map.zoom * 100.0
        ),
        FontId::proportional(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)),
        palette::with_alpha(tp.text_muted, 210),
    );

    let focused = ui.ctx().input(|i| i.focused);
    let dragging = resp.dragged_by(egui::PointerButton::Primary);
    let allow_motion =
        motion == crate::theme::MotionMode::Full && !crate::theme::is_low_power_lite_mode();
    let active_60fps = dragging
        || (allow_motion
            && (state.star_map.vel_yaw.abs() > 0.002
                || state.star_map.vel_pitch.abs() > 0.002
                || state.star_map.auto_rotate
                || fade_animating
                || focus_animating
                || hover_animating));
    if focused && active_60fps {
        ui.ctx().request_repaint_after(crate::frame_scheduler::TARGET_FRAME_PERIOD);
    }
}

/// 绘制带方向微箭头的推理链连线（纯矢量双翼箭头，零豆腐块风险）
fn paint_directional_chain_edge(
    painter: &Painter,
    a: Pos2,
    b: Pos2,
    stroke_w: f32,
    color: Color32,
) {
    let delta = b - a;
    let dist = delta.length();
    if dist < 2.0 {
        return;
    }
    let dir = delta / dist;
    // 分段微感主线：画清朗实线并在 62% 处叠加方向微箭翼
    if dist > 26.0 {
        let gap_a = a + dir * (dist * 0.56);
        let gap_b = a + dir * (dist * 0.61);
        painter.line_segment([a, gap_a], Stroke::new(stroke_w, color));
        painter.line_segment([gap_b, b], Stroke::new(stroke_w, color));
    } else {
        painter.line_segment([a, b], Stroke::new(stroke_w, color));
    }

    if dist >= 18.0 {
        let tip = a + dir * (dist * 0.64);
        let perp = vec2(-dir.y, dir.x);
        let wing_len = 5.2_f32;
        let wing_spread = 2.6_f32;
        let left_wing = tip - dir * wing_len + perp * wing_spread;
        let right_wing = tip - dir * wing_len - perp * wing_spread;
        painter.line_segment([tip, left_wing], Stroke::new(stroke_w, color));
        painter.line_segment([tip, right_wing], Stroke::new(stroke_w, color));
    }
}

/// 绘出精细经纬星环、扇区边界微刻度与 5 大星座分区中文名（随 3D 球面自然透视投影）
#[allow(clippy::too_many_arguments)]
fn paint_celestial_sphere_and_sectors(
    painter: &Painter,
    rect: Rect,
    yaw: f32,
    pitch: f32,
    zoom: f32,
    view_mode: StarMapViewMode,
    relation_alpha: &[f32; 5],
    col_a: Color32,
    col_b: Color32,
) {
    let segs = 56usize;
    let outer_r = 1.24_f32;
    let inner_r = 0.56_f32;

    // 1. 外天球赤道星环 (y = 0, r = 1.24, alpha 28)
    let mut eq_pts = Vec::with_capacity(segs + 1);
    for i in 0..=segs {
        let th = (i as f32 / segs as f32) * TAU;
        let (pt, _, _) = project_star_3d(
            [th.cos() * outer_r, 0.0, th.sin() * outer_r],
            yaw,
            pitch,
            zoom,
            rect,
        );
        eq_pts.push(pt);
    }
    painter.add(Shape::line(
        eq_pts,
        Stroke::new(0.85_f32, palette::with_alpha(col_a, 28)),
    ));

    // 2. 内核心星环 (y = 0.14, r = 0.56, alpha 30) 标志《墨》锚点拱极星环
    let mut core_pts = Vec::with_capacity(segs + 1);
    for i in 0..=segs {
        let th = (i as f32 / segs as f32) * TAU;
        let (pt, _, _) = project_star_3d(
            [th.cos() * inner_r, 0.14, th.sin() * inner_r],
            yaw,
            pitch,
            zoom,
            rect,
        );
        core_pts.push(pt);
    }
    painter.add(Shape::line(
        core_pts,
        Stroke::new(
            0.8_f32,
            palette::with_alpha(StarRelationKind::MoAnchor.color(), 30),
        ),
    ));

    // 3. 两条正交天球子午经线环 (alpha 22)
    let mut mer_x = Vec::with_capacity(segs + 1);
    let mut mer_z = Vec::with_capacity(segs + 1);
    for i in 0..=segs {
        let th = (i as f32 / segs as f32) * TAU;
        let (px, _, _) = project_star_3d(
            [th.cos() * outer_r, th.sin() * outer_r, 0.0],
            yaw,
            pitch,
            zoom,
            rect,
        );
        let (pz, _, _) = project_star_3d(
            [0.0, th.sin() * outer_r, th.cos() * outer_r],
            yaw,
            pitch,
            zoom,
            rect,
        );
        mer_x.push(px);
        mer_z.push(pz);
    }
    painter.add(Shape::line(
        mer_x,
        Stroke::new(0.7_f32, palette::with_alpha(col_b, 22)),
    ));
    painter.add(Shape::line(
        mer_z,
        Stroke::new(0.7_f32, palette::with_alpha(col_a, 22)),
    ));

    // 4. 关系星座视图：4 条象限赤道星区界线 + 5 大星座中文名 3D 球面自然投影
    match view_mode {
        StarMapViewMode::RelationConstellation => {
            for k in 0..4 {
                let th = (k as f32) * PI * 0.5;
                let (p_in, _, _) = project_star_3d(
                    [th.cos() * inner_r, 0.0, th.sin() * inner_r],
                    yaw,
                    pitch,
                    zoom,
                    rect,
                );
                let (p_out, _, _) = project_star_3d(
                    [th.cos() * outer_r, 0.0, th.sin() * outer_r],
                    yaw,
                    pitch,
                    zoom,
                    rect,
                );
                painter.line_segment(
                    [p_in, p_out],
                    Stroke::new(0.7_f32, palette::with_alpha(col_a, 24)),
                );
            }

            let sectors: [(StarRelationKind, [f32; 3]); 5] = [
                (StarRelationKind::MoAnchor, [0.0, 0.62, 0.0]),
                (
                    StarRelationKind::SemanticBridge,
                    [(PI * 0.25).cos() * 1.32, 0.14, (PI * 0.25).sin() * 1.32],
                ),
                (
                    StarRelationKind::CoEntity,
                    [(PI * 0.75).cos() * 1.32, 0.14, (PI * 0.75).sin() * 1.32],
                ),
                (
                    StarRelationKind::BlockChain,
                    [(PI * 1.25).cos() * 1.32, 0.14, (PI * 1.25).sin() * 1.32],
                ),
                (
                    StarRelationKind::Adjacent,
                    [(PI * 1.75).cos() * 1.36, -0.14, (PI * 1.75).sin() * 1.36],
                ),
            ];
            for (kind, anchor3) in sectors {
                let fade = relation_alpha[kind.index()].clamp(0.18, 1.0);
                let (pt, z, _) = project_star_3d(anchor3, yaw, pitch, zoom, rect);
                if !rect.shrink(14.0).contains(pt) {
                    continue;
                }
                let depth_k = ((z + 1.35) / 2.7).clamp(0.28, 1.0);
                let a = (145.0 * depth_k * fade).clamp(24.0, 155.0) as u8;
                let scol = kind.color();
                let galley = painter.layout_no_wrap(
                    kind.sector_title().to_string(),
                    FontId::proportional(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)),
                    palette::with_alpha(scol, a),
                );
                let dot_x = pt.x - galley.size().x * 0.5 - 6.0;
                painter.circle_filled(pos2(dot_x, pt.y), 2.3, palette::with_alpha(scol, a));
                painter.galley(
                    pos2(
                        pt.x - galley.size().x * 0.5 + 2.0,
                        pt.y - galley.size().y * 0.5,
                    ),
                    galley,
                    palette::with_alpha(scol, a),
                );
            }
        }
        StarMapViewMode::PlatformTopology => {
            let tp = active_palette();
            let plat_labels: [(&str, Color32, [f32; 3]); 4] = [
                (
                    "《墨》核心星环",
                    StarRelationKind::MoAnchor.color(),
                    [0.0, 0.60, 0.0],
                ),
                ("DSH 东天星团", tp.semantic_info, [1.28, 0.14, 0.0]),
                (
                    "Antigravity 西天星团",
                    StarRelationKind::CoEntity.color(),
                    [-1.28, 0.14, 0.0],
                ),
                (
                    "Native 外环星带",
                    StarRelationKind::SemanticBridge.color(),
                    [0.0, -0.18, 1.32],
                ),
            ];
            for (title, scol, anchor3) in plat_labels {
                let (pt, z, _) = project_star_3d(anchor3, yaw, pitch, zoom, rect);
                if !rect.shrink(14.0).contains(pt) {
                    continue;
                }
                let depth_k = ((z + 1.35) / 2.7).clamp(0.30, 1.0);
                let a = (140.0 * depth_k).clamp(28.0, 150.0) as u8;
                painter.text(
                    pt,
                    Align2::CENTER_CENTER,
                    title,
                    FontId::proportional(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)),
                    palette::with_alpha(scol, a),
                );
            }
        }
    }
}

fn paint_starmap_hover_tooltip(
    painter: &Painter,
    canvas: Rect,
    anchor: Pos2,
    node: &GraphTopologyNode,
    primary_rel: StarRelationKind,
    hover_rel_counts: [usize; 5],
) {
    let tp = active_palette();
    let accent = primary_rel.color();

    let title = if !node.label.trim().is_empty() {
        truncate_chars(&node.label, 34)
    } else {
        truncate_chars(&node.id, 34)
    };
    let line_sector = format!(
        "星区: {} · 来源: {} · {}",
        primary_rel.sector_title(),
        if node.source.is_empty() {
            "—"
        } else {
            &node.source
        },
        if node.kind.is_empty() {
            "—"
        } else {
            &node.kind
        }
    );
    let line_stats = if node.active_pulse > 0.01 {
        format!(
            "calls: {} · degree: {} · pulse: {:.2}",
            node.calls, node.degree, node.active_pulse
        )
    } else {
        format!("calls: {} · degree: {}", node.calls, node.degree)
    };
    let rel_parts: Vec<String> = StarRelationKind::ALL
        .iter()
        .filter_map(|&rk| {
            let c = hover_rel_counts[rk.index()];
            if c > 0 {
                Some(format!("{} {}", rk.label_zh(), c))
            } else {
                None
            }
        })
        .collect();
    let line_rels = if rel_parts.is_empty() {
        "直连脉络: (当前筛选无直连边)".to_string()
    } else {
        format!("直连: {}", rel_parts.join(" · "))
    };
    let line_ptr = if node.ptr.trim().is_empty() {
        "ptr: (无门牌)".to_string()
    } else {
        format!("ptr: {}", truncate_chars(&node.ptr, 36))
    };

    let box_w = 292.0_f32;
    let box_h = if node.ptr.trim().is_empty() {
        112.0
    } else {
        128.0
    };
    let mut x = anchor.x + 16.0;
    let mut y = anchor.y - box_h * 0.5;
    if x + box_w > canvas.right() - 10.0 {
        x = anchor.x - box_w - 16.0;
    }
    x = x.clamp(
        canvas.left() + 8.0,
        (canvas.right() - box_w - 8.0).max(canvas.left() + 8.0),
    );
    y = y.clamp(
        canvas.top() + 8.0,
        (canvas.bottom() - box_h - 8.0).max(canvas.top() + 8.0),
    );

    let tip_rect = Rect::from_min_size(pos2(x, y), vec2(box_w, box_h));
    let tip_st = crate::soul_gfx::SdfSurfaceStyle::from_theme(
        &tp,
        None,
        Some(tp.bg_glass_strong),
        Some(accent),
        Some(accent),
        true,
        None,
    );
    crate::soul_gfx::paint_sdf_surface(painter, tip_rect, &tip_st);

    let left_x = tip_rect.left() + 11.0;
    painter.text(
        pos2(left_x, tip_rect.top() + 10.0),
        Align2::LEFT_TOP,
        title,
        FontId::proportional(12.5),
        tp.text_primary,
    );
    painter.text(
        pos2(left_x, tip_rect.top() + 29.0),
        Align2::LEFT_TOP,
        line_sector,
        FontId::proportional(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)),
        accent,
    );
    painter.text(
        pos2(left_x, tip_rect.top() + 47.0),
        Align2::LEFT_TOP,
        line_stats,
        FontId::proportional(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)),
        tp.text_secondary,
    );
    painter.text(
        pos2(left_x, tip_rect.top() + 65.0),
        Align2::LEFT_TOP,
        truncate_chars(&line_rels, 40),
        FontId::proportional(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)),
        tp.text_secondary,
    );
    painter.text(
        pos2(left_x, tip_rect.top() + 83.0),
        Align2::LEFT_TOP,
        line_ptr,
        FontId::monospace(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)),
        crate::theme::active_palette().semantic_ok,
    );
    if !node.ptr.trim().is_empty() {
        painter.text(
            pos2(left_x, tip_rect.top() + 103.0),
            Align2::LEFT_TOP,
            "点击该恒星展开右侧档案与一手原文",
            FontId::proportional(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)),
            tp.text_muted,
        );
    }
}
