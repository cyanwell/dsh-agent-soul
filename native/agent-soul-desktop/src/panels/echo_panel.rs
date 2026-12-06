use super::echo_doctor_panel::{render_echo_diary_subtab, render_echo_doctor_subtab};
use super::echo_hmm_panel::{render_echo_hmm_subtab, render_echo_index_sync_subtab};
use super::{
    build_highlighted_job, filter_chip, ledger_type_color, ledger_type_label, non_empty_opt,
    paint_bezier_comet, paint_canvas_tech_grid, paint_starfield_dots, quad_bezier_points,
    render_chip_badge, render_empty_glass_notice, render_icon_disc, render_inline_icon,
    render_panel_header, render_section_title, render_segmented_glass_bar_wrapped,
    render_semantic_accent_card, themed_glass_card, truncate_chars, EchoSubTab, PanelsState,
    StarMapState, ledger_types,
};
use crate::api::{ApiHub, EchoSurface, SearchMode};
use crate::models::{
    EchoNeighborItem, GraphTopologyEdge, GraphTopologyNode, GraphTopologyResponse,
    LedgerAppendRequest,
};
use crate::theme::{active_palette, palette};
use crate::ui_kit::{
    action_pill_button, nav_pill_button, paint_glass_panel, paint_radial_glow, status_beacon,
    toggle_pill_switch, IconKind,
};
use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Layout, Margin,
    Painter, Pos2, Rect, RichText, ScrollArea, Sense, Shape, Stroke, StrokeKind, Ui,
};
use std::collections::HashMap;
use std::f32::consts::{PI, TAU};

// ════════════════════════════════════════════════════════════════════════════
// ② ECHO · 3D 记忆星图 · 《墨》SQLite · HMM 记忆中枢 (`ECHO`)
// （注：HMM / 索引同步位于 echo_hmm_panel.rs；15项体检与四域存储 / 日记位于 echo_doctor_panel.rs）
// ════════════════════════════════════════════════════════════════════════════

pub fn render_echo_panel(ui: &mut Ui, api: &ApiHub, state: &mut PanelsState, elapsed: f32) {
    let tp = active_palette();

    render_panel_header(
        ui,
        state.echo_sub_tab.icon(),
        "ECHO · 《墨》 · HMM 记忆中枢",
        "统一真索引检索、3D 记忆星图、SQLite 主动记忆、动态推理链与候选《墨》、四域分层存储体检与日记档案",
        state.echo_sub_tab.accent(),
        elapsed,
        |ui| {
            if action_pill_button(
                ui,
                Some(IconKind::RefreshSync),
                "同步当前页",
                state.echo_sub_tab.accent(),
                false,
                elapsed,
            )
            .clicked()
            {
                match state.echo_sub_tab {
                    EchoSubTab::Search => {
                        if !state.search_query.trim().is_empty() && !state.search_busy {
                            state.search_busy = true;
                            api.search_unified(
                                state.search_query.trim().to_string(),
                                state.search_mode,
                                state.echo_surface,
                                state.search_limit,
                                non_empty_opt(&state.hmm_session_id),
                            );
                        }
                    }
                    EchoSubTab::StarMap => {
                        state.graph_topology_busy = true;
                        state.graph_topology_loaded = true;
                        state.graph_topology_error = None;
                        api.fetch_graph_topology(
                            non_empty_opt(&state.hmm_session_id),
                            Some(state.star_map.limit_nodes),
                        );
                    }
                    EchoSubTab::Ledger => {
                        state.ledger_loading = true;
                        api.fetch_ledger_stats();
                        api.fetch_ledger_list(
                            30,
                            state.ledger_filter_type.clone(),
                            non_empty_opt(&state.ledger_filter_query),
                        );
                    }
                    EchoSubTab::Hmm => {
                        state.hmm_candidates_busy = true;
                        state.hmm_candidates_loaded = true;
                        api.fetch_hmm_state(None);
                        api.fetch_hmm_candidates();
                    }
                    EchoSubTab::IndexSync => {
                        api.fetch_echo_authority();
                        api.fetch_echo_live();
                        api.fetch_index_status();
                    }
                    EchoSubTab::Doctor => {
                        state.doctor_busy = true;
                        state.sentinel_busy = true;
                        state.storage_health_busy = true;
                        state.storage_health_loaded = true;
                        api.fetch_echo_doctor(false);
                        api.fetch_echo_sentinel(false);
                        api.fetch_storage_health();
                    }
                    EchoSubTab::Diary => {
                        state.diary_loading = true;
                        api.fetch_diary_list();
                    }
                }
            }
        },
    );
    ui.add_space(8.0);

    // 7 态暗玻璃分段切换胶囊（宽屏单行舒展、窄屏优雅折行）
    render_segmented_glass_bar_wrapped(ui, state.echo_sub_tab.accent(), |ui| {
        for tab in EchoSubTab::ALL {
            let active = state.echo_sub_tab == tab;
            if nav_pill_button(ui, tab.icon(), tab.label_zh(), active, tab.accent(), elapsed)
                .clicked()
            {
                state.echo_sub_tab = tab;
                match tab {
                    EchoSubTab::Search => {}
                    EchoSubTab::StarMap => {
                        state.graph_topology_busy = true;
                        state.graph_topology_loaded = true;
                        state.graph_topology_error = None;
                        api.fetch_graph_topology(
                            non_empty_opt(&state.hmm_session_id),
                            Some(state.star_map.limit_nodes),
                        );
                    }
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
                        state.hmm_candidates_busy = true;
                        state.hmm_candidates_loaded = true;
                        api.fetch_hmm_candidates();
                    }
                    EchoSubTab::IndexSync => {
                        api.fetch_echo_authority();
                        api.fetch_echo_live();
                        api.fetch_index_status();
                    }
                    EchoSubTab::Doctor => {
                        api.fetch_echo_doctor(false);
                        api.fetch_echo_sentinel(false);
                        state.storage_health_busy = true;
                        state.storage_health_loaded = true;
                        api.fetch_storage_health();
                    }
                    EchoSubTab::Diary => {
                        api.fetch_diary_list();
                    }
                }
            }
        }
    });
    let _ = tp;
    ui.add_space(10.0);

    match state.echo_sub_tab {
        EchoSubTab::Search => render_echo_search_subtab(ui, api, state, elapsed),
        EchoSubTab::StarMap => render_echo_starmap_subtab(ui, api, state, elapsed),
        EchoSubTab::Ledger => render_echo_ledger_subtab(ui, api, state, elapsed),
        EchoSubTab::Hmm => render_echo_hmm_subtab(ui, api, state, elapsed),
        EchoSubTab::IndexSync => render_echo_index_sync_subtab(ui, api, state, elapsed),
        EchoSubTab::Doctor => render_echo_doctor_subtab(ui, api, state, elapsed),
        EchoSubTab::Diary => render_echo_diary_subtab(ui, api, state, elapsed),
    }
}

// ════════════════════════════════════════════════════════════════════════════
// 子页 1：真 ECHO 检索引擎
// ════════════════════════════════════════════════════════════════════════════

fn render_echo_search_subtab(ui: &mut Ui, api: &ApiHub, state: &mut PanelsState, elapsed: f32) {
    let tp = active_palette();

    themed_glass_card(ui, Some(tp.accent_secondary), |ui| {
        // 1. 4 路检索引擎切换胶囊
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for mode in SearchMode::ALL {
                let active = state.search_mode == mode;
                let accent = match mode {
                    SearchMode::EchoFts => tp.accent_secondary,
                    SearchMode::EchoGraph => tp.accent_primary,
                    SearchMode::SessionFrames => crate::theme::active_palette().accent_highlight,
                    SearchMode::RustKernel => crate::theme::active_palette().semantic_ok,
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
                tp.accent_secondary,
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
                ui.label(RichText::new("检索面:").size(11.0).color(tp.text_muted));
                for sf in EchoSurface::ALL {
                    let act = state.echo_surface == sf;
                    if filter_chip(ui, sf.label_zh(), None, act, crate::theme::active_palette().accent_highlight, elapsed)
                        .clicked()
                    {
                        state.echo_surface = sf;
                    }
                }
                ui.add_space(6.0);
            }

            if state.search_busy {
                status_beacon(ui, "正在执行真库检索", tp.accent_secondary, true, elapsed);
            }
            render_echo_search_meta_badges(ui, state);
        });
    });

    if let Some(err) = &state.search_error {
        ui.add_space(8.0);
        themed_glass_card(ui, Some(crate::theme::active_palette().semantic_err), |ui| {
            ui.horizontal(|ui| {
                render_inline_icon(ui, IconKind::Error, 14.0, crate::theme::active_palette().semantic_err, elapsed);
                ui.label(
                    RichText::new(format!("检索失败: {err}"))
                        .size(12.5)
                        .color(crate::theme::active_palette().semantic_err),
                );
            });
        });
    }

    ui.add_space(10.0);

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
            ui.allocate_ui_with_layout(
                vec2(left_w, ui.available_height()),
                Layout::top_down(Align::LEFT),
                |ui| {
                    render_search_results_list(ui, state, elapsed, &mut ptr_to_open);
                },
            );
            ui.add_space(12.0);
            ui.allocate_ui_with_layout(
                vec2(right_w, ui.available_height()),
                Layout::top_down(Align::LEFT),
                |ui| {
                    render_echo_open_drawer(
                        ui,
                        state,
                        elapsed,
                        &mut ptr_to_open,
                        &mut close_open_drawer,
                    );
                },
            );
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
    let tp = active_palette();
    match state.search_mode {
        SearchMode::EchoFts => {
            if let Some(res) = &state.echo_search_result {
                let eng = res.engine.as_deref().unwrap_or("echo-fts");
                render_chip_badge(ui, &format!("引擎 {eng}"), crate::theme::active_palette().semantic_ok);
                if let Some(ms) = res.ms {
                    render_chip_badge(ui, &format!("服务端 {ms}ms"), tp.accent_secondary);
                }
                if let Some(cm) = state.search_client_ms {
                    render_chip_badge(ui, &format!("端到端 {cm}ms"), tp.accent_primary);
                }
                if res.worker_offloaded == Some(true) {
                    render_chip_badge(ui, "Worker 卸载", crate::theme::active_palette().accent_highlight);
                }
                if let Some(sp) = res.scan_path.as_deref() {
                    render_chip_badge(ui, sp, tp.text_secondary);
                }
                render_chip_badge(
                    ui,
                    &format!("命中 {} 条", res.results.len()),
                    tp.text_primary,
                );
            }
        }
        SearchMode::EchoGraph => {
            if let Some(res) = &state.echo_graph_result {
                render_chip_badge(ui, "引擎 echo-graph", tp.accent_primary);
                let graph_lbl = if res.graph_ready {
                    format!("图节点 {}", res.graph_nodes)
                } else {
                    "图索引未就绪".to_string()
                };
                render_chip_badge(
                    ui,
                    &graph_lbl,
                    if res.graph_ready {
                        crate::theme::active_palette().semantic_ok
                    } else {
                        crate::theme::active_palette().semantic_warn
                    },
                );
                if let Some(ms) = res.ms {
                    render_chip_badge(ui, &format!("图检索 {ms}ms"), tp.accent_secondary);
                }
                if let Some(active) = res.hmm_active_nodes.filter(|&n| n > 0) {
                    render_chip_badge(ui, &format!("叠加 HMM {active} 节点"), crate::theme::active_palette().seal_red);
                }
                render_chip_badge(
                    ui,
                    &format!("命中 {} 条", res.results.len()),
                    tp.text_primary,
                );
            }
        }
        SearchMode::SessionFrames | SearchMode::RustKernel => {
            if let Some(res) = &state.search_result {
                let eng = res.engine.as_deref().unwrap_or("legacy");
                render_chip_badge(ui, &format!("引擎 {eng}"), crate::theme::active_palette().semantic_ok);
                if let Some(ms) = res.took_ms {
                    render_chip_badge(ui, &format!("耗时 {ms}ms"), tp.accent_secondary);
                }
                if let Some(cm) = state.search_client_ms {
                    render_chip_badge(ui, &format!("端到端 {cm}ms"), tp.accent_primary);
                }
                render_chip_badge(ui, &format!("命中 {} 条", res.hits.len()), tp.text_primary);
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
    let tp = active_palette();
    ScrollArea::vertical()
        .id_salt("echo_search_results_scroll")
        .auto_shrink([false; 2])
        .show(ui, |ui| match state.search_mode {
            SearchMode::EchoFts => {
                if let Some(res) = &state.echo_search_result {
                    if !res.ok {
                        themed_glass_card(ui, Some(crate::theme::active_palette().semantic_warn), |ui| {
                            ui.horizontal(|ui| {
                                render_inline_icon(
                                    ui,
                                    IconKind::Warn,
                                    14.0,
                                    crate::theme::active_palette().semantic_warn,
                                    elapsed,
                                );
                                ui.label(
                                    crate::ui_kit::bold_text(
                                        res.error
                                            .as_deref()
                                            .unwrap_or("ECHO 真索引返回降级状态"),
                                        14.0,
                                        crate::theme::active_palette().semantic_warn,
                                    ),
                                );
                            });
                            if let Some(hint) = res.hint.as_deref() {
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new(hint).size(11.0).color(tp.text_secondary),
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
                            tp.accent_secondary,
                            elapsed,
                        );
                        return;
                    }
                    let q = res.query.as_deref().unwrap_or(state.search_query.trim());
                    for (idx, item) in res.results.iter().enumerate() {
                        let surface = item.surface.as_deref().unwrap_or("words");
                        let badge_col = if surface == "summaries" {
                            tp.accent_primary
                        } else {
                            tp.accent_secondary
                        };
                        let is_opened = state.open_ptr.as_deref().is_some()
                            && state.open_ptr.as_deref() == item.ptr.as_deref();
                        let bar_col = if is_opened {
                            crate::theme::active_palette().semantic_ok
                        } else {
                            badge_col
                        };
                        render_semantic_accent_card(ui, bar_col, is_opened, |ui| {
                            ui.horizontal(|ui| {
                                render_chip_badge(ui, &format!("#{}", idx + 1), tp.text_secondary);
                                render_chip_badge(ui, surface, badge_col);
                                if let Some(role) = item.role.as_deref() {
                                    render_chip_badge(ui, role, crate::theme::active_palette().accent_highlight);
                                }
                                if let Some(ptr) = item.ptr.as_deref() {
                                    ui.label(
                                        RichText::new(ptr)
                                            .monospace()
                                            .size(11.0)
                                            .color(crate::theme::active_palette().semantic_ok),
                                    );
                                }
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if let Some(ptr) = item.ptr.as_deref() {
                                        if action_pill_button(
                                            ui,
                                            Some(IconKind::Layers),
                                            "展开一手原文",
                                            tp.accent_secondary,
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
                                            tp.text_muted,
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
                                    .size(11.0)
                                    .color(tp.text_muted),
                                );
                            }
                            ui.add_space(4.0);
                            let raw = item.snippet.as_deref().unwrap_or("(无文本片段)");
                            ui.label(build_highlighted_job(raw, q));
                        });
                        ui.add_space(8.0);
                    }
                } else {
                    render_empty_glass_notice(
                        ui,
                        IconKind::SearchEcho,
                        "当前已选中「ECHO 词/摘要真索引」(GET /api/echo/search)，输入关键词按 Enter 即可直接检索 meta.sqlite 真派生索引，并一键回取一手原文。",
                        tp.accent_secondary,
                        elapsed,
                    );
                }
            }
            SearchMode::EchoGraph => {
                if let Some(res) = &state.echo_graph_result {
                    if !res.ok {
                        themed_glass_card(ui, Some(crate::theme::active_palette().semantic_warn), |ui| {
                            ui.horizontal(|ui| {
                                render_inline_icon(
                                    ui,
                                    IconKind::Warn,
                                    14.0,
                                    crate::theme::active_palette().semantic_warn,
                                    elapsed,
                                );
                                ui.label(
                                    RichText::new(
                                        res.error
                                            .as_deref()
                                            .unwrap_or("ECHO 图记忆库暂未就绪"),
                                    )
                                    .color(crate::theme::active_palette().semantic_warn),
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
                            tp.accent_primary,
                            elapsed,
                        );
                        return;
                    }
                    let q = res.query.as_deref().unwrap_or(state.search_query.trim());
                    for (idx, item) in res.results.iter().enumerate() {
                        let is_opened = state.open_ptr.as_deref().is_some()
                            && state.open_ptr.as_deref() == item.ptr.as_deref();
                        let bar_col = if is_opened {
                            crate::theme::active_palette().semantic_ok
                        } else if item.ephemeral_weight.is_some_and(|w| w > 0.0) {
                            crate::theme::active_palette().seal_red
                        } else if item.from_seed == Some(true) {
                            tp.accent_secondary
                        } else {
                            tp.accent_primary
                        };
                        render_semantic_accent_card(ui, bar_col, is_opened, |ui| {
                            ui.horizontal(|ui| {
                                render_chip_badge(ui, &format!("#{}", idx + 1), tp.text_secondary);
                                render_chip_badge(ui, "graph", tp.accent_primary);
                                render_chip_badge(ui, &item.node_id, tp.accent_secondary);
                                if let Some(ew) = item.ephemeral_weight.filter(|&w| w > 0.0) {
                                    render_chip_badge(
                                        ui,
                                        &format!("HMM +{ew:.2}"),
                                        crate::theme::active_palette().seal_red,
                                    );
                                }
                                if let Some(ptr) = item.ptr.as_deref() {
                                    ui.label(
                                        RichText::new(ptr)
                                            .monospace()
                                            .size(11.0)
                                            .color(crate::theme::active_palette().semantic_ok),
                                    );
                                }
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if let Some(ptr) = item.ptr.as_deref() {
                                        if action_pill_button(
                                            ui,
                                            Some(IconKind::Layers),
                                            "展开一手原文",
                                            tp.accent_primary,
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
                                            crate::theme::active_palette().accent_highlight,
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
                            ui.label(RichText::new(meta_line).size(11.0).color(tp.text_muted));
                            ui.add_space(4.0);
                            let raw = item
                                .snippet
                                .as_deref()
                                .unwrap_or("(图节点无内联摘要，请点击展开一手原文)");
                            ui.label(build_highlighted_job(raw, q));
                        });
                        ui.add_space(8.0);
                    }
                } else {
                    render_empty_glass_notice(
                        ui,
                        IconKind::Sparkles,
                        "「ECHO 图记忆联想」(GET /api/echo/graph) 基于 echo-graph.db 实体关系扩散，并自动叠加当前 HMM 会话临时权重。",
                        tp.accent_primary,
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
                            crate::theme::active_palette().accent_highlight,
                            elapsed,
                        );
                        return;
                    }
                    let q = res.query.as_deref().unwrap_or(state.search_query.trim());
                    for (idx, hit) in res.hits.iter().enumerate() {
                        let (tag, bar_col) = if state.search_mode == SearchMode::RustKernel {
                            ("rust-2gram", crate::theme::active_palette().semantic_ok)
                        } else {
                            ("frame", crate::theme::active_palette().accent_highlight)
                        };
                        let is_opened = state.open_ptr.as_deref().is_some()
                            && state.open_ptr.as_deref() == hit.ptr.as_deref();
                        render_semantic_accent_card(
                            ui,
                            if is_opened { crate::theme::active_palette().semantic_ok } else { bar_col },
                            is_opened,
                            |ui| {
                                ui.horizontal(|ui| {
                                    render_chip_badge(
                                        ui,
                                        &format!("#{}", idx + 1),
                                        tp.text_secondary,
                                    );
                                    render_chip_badge(ui, tag, bar_col);
                                    if let Some(sid) = &hit.session_id {
                                        ui.label(
                                            RichText::new(format!("会话 {sid}"))
                                                .monospace()
                                                .size(11.0)
                                                .color(crate::theme::active_palette().semantic_ok),
                                        );
                                    }
                                    if let Some(ptr) = &hit.ptr {
                                        ui.label(
                                            RichText::new(ptr)
                                                .monospace()
                                                .size(11.0)
                                                .color(tp.accent_primary),
                                        );
                                    }
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if let Some(ptr) = hit.ptr.as_deref() {
                                            if action_pill_button(
                                                ui,
                                                Some(IconKind::Layers),
                                                "展开一手原文",
                                                bar_col,
                                                is_opened,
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
                            },
                        );
                        ui.add_space(8.0);
                    }
                } else {
                    render_empty_glass_notice(
                        ui,
                        IconKind::SearchEcho,
                        "可输入关键词直连会话帧库 (/api/search) 或 Rust 2-gram 内核高速检索。",
                        crate::theme::active_palette().accent_highlight,
                        elapsed,
                    );
                }
            }
        });
}

pub(super) fn render_echo_open_drawer(
    ui: &mut Ui,
    state: &PanelsState,
    elapsed: f32,
    ptr_to_open: &mut Option<String>,
    close_clicked: &mut bool,
) {
    let tp = active_palette();
    themed_glass_card(ui, Some(crate::theme::active_palette().semantic_ok), |ui| {
        ui.horizontal(|ui| {
            render_inline_icon(ui, IconKind::Layers, 15.0, crate::theme::active_palette().semantic_ok, elapsed);
            ui.label(
                crate::ui_kit::bold_text("一手原文与上下文", 14.0, tp.text_primary),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if action_pill_button(
                    ui,
                    Some(IconKind::Close),
                    "",
                    tp.text_secondary,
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
                    .size(11.0)
                    .color(tp.accent_secondary),
            );
        }
        ui.add_space(6.0);

        if state.open_busy {
            status_beacon(ui, "正在回取一手原文…", tp.accent_secondary, true, elapsed);
            return;
        }
        if let Some(err) = state.open_error.as_deref() {
            ui.label(RichText::new(err).size(12.5).color(crate::theme::active_palette().semantic_err));
            return;
        }
        let Some(open) = &state.open_result else {
            return;
        };
        if !open.ok {
            ui.label(
                RichText::new(open.error.as_deref().unwrap_or("门牌回取未命中"))
                    .size(12.5)
                    .color(crate::theme::active_palette().semantic_warn),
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
                            crate::ui_kit::bold_text("前文邻居脉络", 11.0, tp.text_muted),
                        );
                        ui.add_space(4.0);
                        for n in &ctx.before {
                            render_neighbor_row(ui, n, tp.text_secondary, ptr_to_open, elapsed);
                        }
                        ui.add_space(8.0);
                    }
                }

                Frame::NONE
                    .fill(palette::mix_color(tp.bg_input, crate::theme::active_palette().semantic_ok, 0.08, 228))
                    .stroke(Stroke::new(
                        1.0_f32,
                        palette::with_alpha(crate::theme::active_palette().semantic_ok, 130),
                    ))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::same(12))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            render_chip_badge(
                                ui,
                                open.kind.as_deref().unwrap_or("word"),
                                crate::theme::active_palette().semantic_ok,
                            );
                            if let Some(w) = &open.word {
                                if let Some(role) = w.role.as_deref() {
                                    render_chip_badge(ui, role, tp.accent_secondary);
                                }
                                if let Some(t) = w.t.as_deref() {
                                    ui.label(RichText::new(t).size(11.0).color(tp.text_muted));
                                }
                            } else if let Some(s) = &open.summary {
                                if let Some(cid) = s.cmp_id.as_deref() {
                                    render_chip_badge(ui, cid, tp.accent_primary);
                                }
                                if let Some(t) = s.t.as_deref() {
                                    ui.label(RichText::new(t).size(11.0).color(tp.text_muted));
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
                        ui.label(RichText::new(body).size(12.5).color(tp.text_primary));
                    });

                if let Some(ctx) = &open.context {
                    if !ctx.after.is_empty() {
                        ui.add_space(8.0);
                        ui.label(
                            crate::ui_kit::bold_text("后文邻居脉络", 11.0, tp.text_muted),
                        );
                        ui.add_space(4.0);
                        for n in &ctx.after {
                            render_neighbor_row(ui, n, tp.text_secondary, ptr_to_open, elapsed);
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
    let tp = active_palette();
    Frame::NONE
        .fill(palette::with_alpha(tp.bg_input, 185))
        .stroke(Stroke::new(1.0_f32, palette::with_alpha(tp.border_glass, 120)))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(9, 6))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                if let Some(role) = item.role.as_deref() {
                    render_chip_badge(ui, role, tp.accent_secondary);
                }
                if let Some(seq) = item.seq {
                    ui.label(
                        RichText::new(format!("#{seq}"))
                            .monospace()
                            .size(11.0)
                            .color(tp.text_muted),
                    );
                }
                if let Some(ptr) = item.ptr.as_deref() {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if action_pill_button(
                            ui,
                            Some(IconKind::ChevronRight),
                            "打开",
                            tp.accent_secondary,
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
                ui.label(RichText::new(snip).size(11.0).color(col));
            }
        });
    ui.add_space(4.0);
}

// ════════════════════════════════════════════════════════════════════════════
// 子页 2：60FPS 交互式 3D 记忆星图画布 (`EchoSubTab::StarMap`)
// ════════════════════════════════════════════════════════════════════════════

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StarNodeClass {
    MoAnchor,
    Dsh,
    Antigravity,
    NativeOther,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct ProjectedStar {
    pub index: usize,
    pub screen: Pos2,
    pub depth_z: f32,
    #[allow(dead_code)]
    pub persp: f32,
    pub radius: f32,
}

/// 分类星图节点平台/锚点归属（用于确定分层半径与星点主色）。
pub(crate) fn classify_star_node(node: &GraphTopologyNode) -> StarNodeClass {
    let k = node.kind.trim().to_ascii_lowercase();
    let s = node.source.trim().to_ascii_lowercase();
    if k == "mo" || k == "mo_anchor" || s == "mo" || node.ptr.starts_with("墨:") {
        StarNodeClass::MoAnchor
    } else if s.contains("dsh") {
        StarNodeClass::Dsh
    } else if s.contains("antigravity") || s.contains("agy") {
        StarNodeClass::Antigravity
    } else {
        StarNodeClass::NativeOther
    }
}

fn star_class_color(class: StarNodeClass) -> Color32 {
    let tp = active_palette();
    match class {
        StarNodeClass::MoAnchor => crate::theme::active_palette().semantic_warn,
        StarNodeClass::Dsh => Color32::from_rgb(0x3B, 0x82, 0xF6),
        StarNodeClass::Antigravity => crate::theme::active_palette().accent_secondary,
        StarNodeClass::NativeOther => palette::mix_color(crate::theme::active_palette().accent_highlight, tp.accent_secondary, 0.35, 255),
    }
}

fn fnv1a_hash_str(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn topology_fingerprint(nodes: &[GraphTopologyNode], edges: &[GraphTopologyEdge]) -> u64 {
    let mut h: u64 = (nodes.len() as u64).wrapping_mul(0x9e3779b97f4a7c15) ^ (edges.len() as u64);
    for (i, n) in nodes.iter().enumerate() {
        h ^= fnv1a_hash_str(&n.id).rotate_left((i % 31) as u32);
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// 确定性 3D 球面分层力导布局器：
/// - `mo_anchor` 锚点聚于核心恒星球层（r=0.22..0.44）
/// - `DSH` 与 `Antigravity` 分别聚于东西半球星团扇区（r=0.58..0.95）
/// - 其他/Native 分布于外环赤道与高纬星带（r=0.64..1.02）
/// - 经 18 轮轻量级 3D 弹簧吸引 + 球壳排斥松弛，让跨平台桥边与星座脉络清晰舒展。
pub(crate) fn compute_starmap_layout(
    nodes: &[GraphTopologyNode],
    edges: &[GraphTopologyEdge],
) -> Vec<[f32; 3]> {
    let n = nodes.len();
    if n == 0 {
        return Vec::new();
    }

    let mut pos: Vec<[f32; 3]> = Vec::with_capacity(n);
    let mut target_r: Vec<f32> = Vec::with_capacity(n);
    let mut id_to_idx: HashMap<&str, usize> = HashMap::with_capacity(n);

    let golden_angle = PI * (3.0 - 5.0_f32.sqrt());
    for (i, node) in nodes.iter().enumerate() {
        id_to_idx.insert(node.id.as_str(), i);
        let class = classify_star_node(node);
        let h = fnv1a_hash_str(&node.id);
        let jitter_a = ((h & 0xFFFF) as f32 / 65535.0) - 0.5;
        let jitter_b = (((h >> 16) & 0xFFFF) as f32 / 65535.0) - 0.5;
        let jitter_c = (((h >> 32) & 0xFFFF) as f32 / 65535.0) - 0.5;

        let t = (i as f32 + 0.5) / n as f32;
        let y_fib = 1.0 - 2.0 * t;
        let ring_r = (1.0 - y_fib * y_fib).max(0.0).sqrt();

        let (theta, y_unit, base_r) = match class {
            StarNodeClass::MoAnchor => {
                let th = i as f32 * golden_angle + jitter_a * 0.45;
                let r = if node.is_primary_chain {
                    0.22 + (jitter_c.abs() * 0.14)
                } else {
                    0.30 + (jitter_c.abs() * 0.16)
                };
                (th, (y_fib * 0.8 + jitter_b * 0.25).clamp(-0.95, 0.95), r)
            }
            StarNodeClass::Dsh => {
                // 东半球星团扇区
                let th = jitter_a * 1.65 + (i as f32 * 0.37).sin() * 0.45;
                let r = (0.64 + (1.0 - (node.degree as f32 / 14.0).clamp(0.0, 0.5)) * 0.28
                    + jitter_c * 0.08)
                    .clamp(0.54, 0.96);
                (th, (y_fib * 0.85 + jitter_b * 0.22).clamp(-0.92, 0.92), r)
            }
            StarNodeClass::Antigravity => {
                // 西半球星团扇区
                let th = PI + jitter_a * 1.65 + (i as f32 * 0.41).cos() * 0.45;
                let r = (0.64 + (1.0 - (node.degree as f32 / 14.0).clamp(0.0, 0.5)) * 0.28
                    + jitter_c * 0.08)
                    .clamp(0.54, 0.96);
                (th, (y_fib * 0.85 + jitter_b * 0.22).clamp(-0.92, 0.92), r)
            }
            StarNodeClass::NativeOther => {
                let th = i as f32 * golden_angle + jitter_a * 0.55;
                let r = (0.70 + jitter_c * 0.22).clamp(0.58, 1.02);
                (th, (y_fib * 0.92 + jitter_b * 0.18).clamp(-0.95, 0.95), r)
            }
        };

        let radial_xy = (1.0 - y_unit * y_unit).max(0.05).sqrt().max(ring_r * 0.25);
        let x = theta.cos() * radial_xy * base_r;
        let y = y_unit * base_r;
        let z = theta.sin() * radial_xy * base_r;
        pos.push([x, y, z]);
        target_r.push(base_r);
    }

    // 预构建边索引列表
    let edge_pairs: Vec<(usize, usize, f32)> = edges
        .iter()
        .filter_map(|e| {
            let a = *id_to_idx.get(e.src.as_str())?;
            let b = *id_to_idx.get(e.dst.as_str())?;
            if a == b {
                return None;
            }
            let k = e.kind.to_ascii_lowercase();
            let strength = if k == "mo_anchor" {
                0.038
            } else if k == "semantic_bridge" {
                0.024
            } else {
                0.016
            } * (e.weight as f32).clamp(0.4, 2.0);
            Some((a, b, strength))
        })
        .collect();

    // 18 轮轻量级 3D 力导松弛（上限 220 节点 O(N^2) 仅数十万次浮点操作，<1ms）
    let mut disp = vec![[0.0_f32; 3]; n];
    let repulse_stride = if n > 180 { 2 } else { 1 };
    for _iter in 0..18 {
        for d in &mut disp {
            *d = [0.0, 0.0, 0.0];
        }

        // 排斥力：避免近距星点重叠
        for i in 0..n {
            let mut j = i + 1;
            while j < n {
                let dx = pos[i][0] - pos[j][0];
                let dy = pos[i][1] - pos[j][1];
                let dz = pos[i][2] - pos[j][2];
                let d2 = dx * dx + dy * dy + dz * dz + 0.008;
                if d2 < 0.28 {
                    let f = 0.0042 / d2;
                    let fx = dx * f;
                    let fy = dy * f;
                    let fz = dz * f;
                    disp[i][0] += fx;
                    disp[i][1] += fy;
                    disp[i][2] += fz;
                    disp[j][0] -= fx;
                    disp[j][1] -= fy;
                    disp[j][2] -= fz;
                }
                j += repulse_stride;
            }
        }

        // 弹簧引力：拉近关联记忆节点形成星座
        for &(a, b, strength) in &edge_pairs {
            let dx = pos[b][0] - pos[a][0];
            let dy = pos[b][1] - pos[a][1];
            let dz = pos[b][2] - pos[a][2];
            let dist = (dx * dx + dy * dy + dz * dz).sqrt().max(0.001);
            let ideal = 0.34_f32;
            let delta = (dist - ideal) * strength / dist;
            disp[a][0] += dx * delta;
            disp[a][1] += dy * delta;
            disp[a][2] += dz * delta;
            disp[b][0] -= dx * delta;
            disp[b][1] -= dy * delta;
            disp[b][2] -= dz * delta;
        }

        // 积分更新 + 软球壳归位
        for i in 0..n {
            let step_len = (disp[i][0] * disp[i][0]
                + disp[i][1] * disp[i][1]
                + disp[i][2] * disp[i][2])
                .sqrt();
            let cap = 0.06_f32;
            let scale = if step_len > cap { cap / step_len } else { 1.0 };
            pos[i][0] += disp[i][0] * scale;
            pos[i][1] += disp[i][1] * scale;
            pos[i][2] += disp[i][2] * scale;

            let cur_r = (pos[i][0] * pos[i][0]
                + pos[i][1] * pos[i][1]
                + pos[i][2] * pos[i][2])
                .sqrt()
                .max(0.01);
            let blended_r = cur_r * 0.72 + target_r[i] * 0.28;
            let r_ratio = blended_r / cur_r;
            pos[i][0] *= r_ratio;
            pos[i][1] *= r_ratio;
            pos[i][2] *= r_ratio;
        }
    }

    pos
}

/// 3D 球面星图透视投影器（先绕 Y 轴偏航 `yaw`，再绕 X 轴俯仰 `pitch`，最后透视投影到画布像素坐标）。
pub(crate) fn project_star_3d(
    pos: [f32; 3],
    yaw: f32,
    pitch: f32,
    zoom: f32,
    rect: Rect,
) -> (Pos2, f32, f32) {
    let cy = yaw.cos();
    let sy = yaw.sin();
    let cp = pitch.cos();
    let sp = pitch.sin();

    // 绕 Y 轴旋转
    let x1 = pos[0] * cy + pos[2] * sy;
    let y1 = pos[1];
    let z1 = -pos[0] * sy + pos[2] * cy;

    // 绕 X 轴旋转
    let x2 = x1;
    let y2 = y1 * cp - z1 * sp;
    let z2 = y1 * sp + z1 * cp;

    let cam_dist = 3.15_f32;
    let persp = cam_dist / (cam_dist - z2).max(0.45);
    let base_scale = rect.width().min(rect.height()) * 0.40 * zoom.clamp(0.4, 3.0);
    let center = rect.center();
    let screen = pos2(
        center.x + x2 * base_scale * persp,
        center.y - y2 * base_scale * persp,
    );
    (screen, z2, persp)
}

/// 星图点击/悬停精准命中测试：按距离优先并偏向最前景节点（较大 `depth_z`）。
pub(crate) fn hit_test_projected_stars(
    projected: &[ProjectedStar],
    pointer: Pos2,
) -> Option<usize> {
    let mut best: Option<(usize, f32, f32)> = None;
    for st in projected {
        let hit_r = (st.radius + 7.5).max(11.0);
        let dist = pointer.distance(st.screen);
        if dist <= hit_r {
            let take = match best {
                None => true,
                Some((_, best_dist, best_z)) => {
                    if (dist - best_dist).abs() < 3.0 {
                        st.depth_z > best_z
                    } else {
                        dist < best_dist
                    }
                }
            };
            if take {
                best = Some((st.index, dist, st.depth_z));
            }
        }
    }
    best.map(|(idx, _, _)| idx)
}

fn ensure_starmap_layout(star_map: &mut StarMapState, topo: &GraphTopologyResponse) {
    let fp = topology_fingerprint(&topo.nodes, &topo.edges);
    if star_map.layout_fingerprint != fp || star_map.layout_positions.len() != topo.nodes.len() {
        star_map.layout_positions = compute_starmap_layout(&topo.nodes, &topo.edges);
        star_map.layout_fingerprint = fp;
    }
}

fn render_echo_starmap_subtab(ui: &mut Ui, api: &ApiHub, state: &mut PanelsState, elapsed: f32) {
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

    // ── 顶部统计栏 + 交互控制栏 ────────────────────────────────────────────
    themed_glass_card(ui, Some(tp.accent_highlight), |ui| {
        ui.horizontal_wrapped(|ui| {
            render_section_title(
                ui,
                IconKind::Galaxy,
                "3D 记忆星图 · 跨平台异构拓扑与织网控制台",
                tp.accent_highlight,
                elapsed,
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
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

        // 统计徽章行：总节点数、总边数、跨平台桥边数、各边类型占比徽章
        ui.horizontal_wrapped(|ui| {
            if let Some(topo) = &state.graph_topology {
                let st = &topo.stats;
                let total_nodes = st.total_nodes.max(topo.nodes.len());
                let total_edges = st.total_edges.max(topo.edges.len());
                render_chip_badge(
                    ui,
                    &format!("总节点 {total_nodes} (采样 {})", topo.nodes.len()),
                    tp.accent_secondary,
                );
                render_chip_badge(
                    ui,
                    &format!("总边数 {total_edges} (采样 {})", topo.edges.len()),
                    tp.accent_primary,
                );
                render_chip_badge(
                    ui,
                    &format!("跨平台桥边 {}", st.cross_platform_edges),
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

                // 各边类型占比徽章（按 count 降序）
                let mut kind_stats: Vec<(&String, usize, f64)> = if !st.edges_by_kind.is_empty() {
                    st.edges_by_kind
                        .iter()
                        .map(|(k, v)| (k, v.count, v.ratio))
                        .collect()
                } else {
                    let sum = st.edge_counts.values().sum::<usize>().max(1) as f64;
                    st.edge_counts
                        .iter()
                        .map(|(k, &c)| (k, c, c as f64 / sum))
                        .collect()
                };
                kind_stats.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));

                for (kind, count, ratio) in kind_stats.into_iter().take(6) {
                    let pct = if ratio > 0.0 {
                        ratio * 100.0
                    } else if total_edges > 0 {
                        (count as f64 / total_edges as f64) * 100.0
                    } else {
                        0.0
                    };
                    let col = edge_kind_color(kind);
                    render_chip_badge(ui, &format!("{kind} {count} ({pct:.1}%)"), col);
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

        // 交互控制与图例行：自动自转开关 + 重置视角 + 仅看跨平台桥边 + 节点图例
        ui.horizontal_wrapped(|ui| {
            toggle_pill_switch(
                ui,
                &mut state.star_map.auto_rotate,
                "自动自转",
                crate::theme::active_palette().semantic_ok,
            );
            toggle_pill_switch(
                ui,
                &mut state.star_map.only_cross_platform,
                "聚焦跨平台桥边",
                tp.accent_primary,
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

            ui.add_space(6.0);
            render_chip_badge(ui, "鎏金星芒: 墨锚点", crate::theme::active_palette().semantic_warn);
            render_chip_badge(ui, "钴蓝: DSH", Color32::from_rgb(0x3B, 0x82, 0xF6));
            render_chip_badge(ui, "紫罗兰: Antigravity", crate::theme::active_palette().accent_secondary);
            render_chip_badge(ui, "海沫青: Native", crate::theme::active_palette().accent_highlight);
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
                            ui.label(
                                RichText::new(msg)
                                    .size(11.0)
                                    .color(if is_err { col } else { tp.text_secondary }),
                            );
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
                .fill(palette::mix_color(tp.bg_input, crate::theme::active_palette().semantic_err, 0.12, 224))
                .stroke(Stroke::new(
                    1.0_f32,
                    palette::with_alpha(crate::theme::active_palette().semantic_err, 155),
                ))
                .corner_radius(CornerRadius::same(9))
                .inner_margin(Margin::symmetric(11, 6))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        render_inline_icon(ui, IconKind::Error, 14.0, crate::theme::active_palette().semantic_err, elapsed);
                        ui.label(
                            RichText::new(format!("星图/织网接口异常: {err}"))
                                .size(11.0)
                                .color(crate::theme::active_palette().semantic_err),
                        );
                    });
                });
        }
    });

    ui.add_space(10.0);

    // ── 主画布区：开启了一手原文抽屉时分左右双栏，否则全宽展示 3D 记忆星图 ──
    let has_open_drawer = state.open_busy
        || state.open_result.is_some()
        || state.open_error.is_some()
        || state.open_ptr.is_some();

    let mut ptr_to_open: Option<String> = None;
    let mut close_open_drawer = false;
    let canvas_h = ui.available_height().clamp(360.0, 620.0);

    if has_open_drawer {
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
                    render_echo_open_drawer(
                        ui,
                        state,
                        elapsed,
                        &mut ptr_to_open,
                        &mut close_open_drawer,
                    );
                },
            );
        });
    } else {
        render_starmap_3d_canvas(ui, state, canvas_h, elapsed, &mut ptr_to_open);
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

fn edge_kind_color(kind: &str) -> Color32 {
    let tp = active_palette();
    match kind.to_ascii_lowercase().as_str() {
        "semantic_bridge" => crate::theme::active_palette().semantic_ok,
        "mo_anchor" => crate::theme::active_palette().semantic_warn,
        "co_entity" => tp.accent_secondary,
        "cooccur" => tp.accent_primary,
        _ => tp.text_secondary,
    }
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

    // 1. 深空暗玻璃底座 + 双极光径向辉光 + 精密网格 + 背景星尘
    paint_glass_panel(&p, rect, 16.0, tp.bg_deep, tp.accent_highlight, true);
    paint_radial_glow(
        &p,
        pos2(rect.left() + rect.width() * 0.25, rect.top() + rect.height() * 0.28),
        rect.width().min(rect.height()) * 0.55,
        tp.accent_primary,
        18,
    );
    paint_radial_glow(
        &p,
        pos2(rect.right() - rect.width() * 0.24, rect.bottom() - rect.height() * 0.24),
        rect.width().min(rect.height()) * 0.50,
        tp.accent_secondary,
        16,
    );
    paint_canvas_tech_grid(&p, rect, tp.accent_secondary, 44.0);
    paint_starfield_dots(&p, rect, 64, elapsed);

    // 2. 轨道相机交互：鼠标左键拖拽 360° 旋转 + 松手惯性滑行 + 滚轮缩放 + 自动缓慢自转
    if resp.dragged_by(egui::PointerButton::Primary) {
        let delta = resp.drag_delta();
        let dyaw = delta.x * 0.0085;
        let dpitch = delta.y * 0.0075;
        state.star_map.yaw = (state.star_map.yaw + dyaw) % TAU;
        state.star_map.pitch = (state.star_map.pitch + dpitch).clamp(-1.28, 1.28);
        state.star_map.vel_yaw = dyaw / dt.max(0.008);
        state.star_map.vel_pitch = dpitch / dt.max(0.008);
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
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
                state.star_map.yaw = (state.star_map.yaw + dt * 0.16) % TAU;
            }
        }
    }

    if resp.hovered() {
        let scroll_y = ui.ctx().input(|i| i.smooth_scroll_delta.y);
        if scroll_y.abs() > 0.1 {
            let factor = (1.0 + scroll_y * 0.0018).clamp(0.82, 1.22);
            state.star_map.zoom = (state.star_map.zoom * factor).clamp(0.45, 2.8);
        }
    }

    // 3. 3D 旋转天球大圆星盘（赤道环 + 两条倾斜经纬星轨，随相机 yaw/pitch 真实透视旋转）
    paint_celestial_sphere_rings(
        &p,
        rect,
        state.star_map.yaw,
        state.star_map.pitch,
        state.star_map.zoom,
        tp.accent_secondary,
        tp.accent_primary,
    );

    let Some(topo) = state.graph_topology.clone() else {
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
        let focused = ui.ctx().input(|i| i.focused);
        let delay = if !focused {
            std::time::Duration::from_millis(500)
        } else {
            std::time::Duration::from_millis(33)
        };
        ui.ctx().request_repaint_after(delay);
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
        let focused = ui.ctx().input(|i| i.focused);
        let delay = if !focused {
            std::time::Duration::from_millis(500)
        } else {
            std::time::Duration::from_millis(33)
        };
        ui.ctx().request_repaint_after(delay);
        return;
    }

    ensure_starmap_layout(&mut state.star_map, &topo);

    // 4. 投影所有 3D 星点
    let mut projected: Vec<ProjectedStar> = Vec::with_capacity(topo.nodes.len());
    let mut id_to_idx: HashMap<&str, usize> = HashMap::with_capacity(topo.nodes.len());
    for (idx, node) in topo.nodes.iter().enumerate() {
        id_to_idx.insert(node.id.as_str(), idx);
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
        let deg_bonus = (node.degree as f32).sqrt().min(4.0) * 0.9;
        let call_bonus = ((node.calls as f32 + 1.0).ln()).min(3.5) * 0.7;
        let base_r = match class {
            StarNodeClass::MoAnchor => 6.2 + deg_bonus + call_bonus * 0.6,
            _ => 3.4 + deg_bonus * 0.7 + call_bonus * 0.45,
        };
        let radius = (base_r * persp).clamp(2.4, 15.0);
        projected.push(ProjectedStar {
            index: idx,
            screen,
            depth_z,
            persp,
            radius,
        });
    }

    // 5. 悬停与点击命中测试
    let hovered_idx = resp
        .hover_pos()
        .and_then(|ptr_pos| hit_test_projected_stars(&projected, ptr_pos));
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

    // 6. 渲染边（按类型区分流光极光弧线 / mo_anchor 引力连线 / co_entity 共现边）
    let only_cp = state.star_map.only_cross_platform;
    for (edge_idx, edge) in topo.edges.iter().enumerate() {
        if only_cp && !edge.cross_platform {
            continue;
        }
        let Some(&ia) = id_to_idx.get(edge.src.as_str()) else {
            continue;
        };
        let Some(&ib) = id_to_idx.get(edge.dst.as_str()) else {
            continue;
        };
        let pa = projected[ia];
        let pb = projected[ib];

        let avg_z = (pa.depth_z + pb.depth_z) * 0.5;
        let depth_factor = ((avg_z + 1.2) / 2.4).clamp(0.22, 1.0);
        let touches_hover = hovered_idx.is_some_and(|h| h == ia || h == ib);
        let dim_factor = if hovered_idx.is_some() && !touches_hover {
            0.32
        } else if touches_hover {
            1.75
        } else {
            1.0
        };

        let kind_l = edge.kind.to_ascii_lowercase();
        if kind_l == "semantic_bridge" || edge.cross_platform {
            // 跨平台 semantic_bridge 极光动态流光弧线
            let mid = pa.screen.lerp(pb.screen, 0.5);
            let delta = pb.screen - pa.screen;
            let perp = vec2(-delta.y, delta.x);
            let len = perp.length().max(1.0);
            let bend = (len * 0.16).clamp(10.0, 42.0) * if edge_idx % 2 == 0 { 1.0 } else { -1.0 };
            let ctrl = mid + (perp / len) * bend;
            let arc_pts = quad_bezier_points(pa.screen, ctrl, pb.screen, 18);

            let bridge_col = if kind_l == "semantic_bridge" {
                palette::mix_color(crate::theme::active_palette().semantic_ok, tp.accent_primary, 0.32, 255)
            } else if kind_l == "mo_anchor" {
                crate::theme::active_palette().semantic_warn
            } else {
                tp.accent_secondary
            };

            let halo_a = (28.0 * depth_factor * dim_factor).clamp(4.0, 96.0) as u8;
            let core_a = (135.0 * depth_factor * dim_factor).clamp(24.0, 235.0) as u8;
            p.add(Shape::line(
                arc_pts.clone(),
                Stroke::new(3.8_f32, palette::with_alpha(bridge_col, halo_a)),
            ));
            p.add(Shape::line(
                arc_pts,
                Stroke::new(
                    if touches_hover { 1.9_f32 } else { 1.25_f32 },
                    palette::with_alpha(bridge_col, core_a),
                ),
            ));

            // 流光粒子流（控制粒子数确保 60FPS 零卡顿）
            if edge_idx < 48 || touches_hover {
                let speed = 0.24 + (edge_idx % 5) as f32 * 0.035;
                let flow_t = (elapsed * speed + edge_idx as f32 * 0.173).fract();
                paint_bezier_comet(&p, pa.screen, ctrl, pb.screen, flow_t, 5, bridge_col, 2.2);
            }
        } else if kind_l == "mo_anchor" {
            let a = (82.0 * depth_factor * dim_factor).clamp(14.0, 210.0) as u8;
            p.line_segment(
                [pa.screen, pb.screen],
                Stroke::new(
                    if touches_hover { 1.6_f32 } else { 1.0_f32 },
                    palette::with_alpha(crate::theme::active_palette().semantic_warn, a),
                ),
            );
        } else if kind_l == "co_entity" {
            let a = (58.0 * depth_factor * dim_factor).clamp(10.0, 170.0) as u8;
            p.line_segment(
                [pa.screen, pb.screen],
                Stroke::new(
                    if touches_hover { 1.4_f32 } else { 0.85_f32 },
                    palette::with_alpha(tp.accent_secondary, a),
                ),
            );
        } else {
            let a = (38.0 * depth_factor * dim_factor).clamp(8.0, 140.0) as u8;
            p.line_segment(
                [pa.screen, pb.screen],
                Stroke::new(0.75_f32, palette::with_alpha(tp.text_muted, a)),
            );
        }
    }

    // 7. Painter's Algorithm：按 depth_z 从远到近绘制所有星点
    let mut draw_order: Vec<usize> = (0..projected.len()).collect();
    draw_order.sort_by(|&a, &b| projected[a].depth_z.total_cmp(&projected[b].depth_z));

    for idx in draw_order {
        let st = projected[idx];
        let node = &topo.nodes[idx];
        let class = classify_star_node(node);
        let col = star_class_color(class);
        let is_hovered = hovered_idx == Some(idx);
        let is_selected = state.star_map.selected_node_id.as_deref() == Some(node.id.as_str());
        let depth_alpha = ((st.depth_z + 1.25) / 2.4).clamp(0.35, 1.0);
        let r = if is_hovered {
            st.radius * 1.28
        } else if is_selected {
            st.radius * 1.18
        } else {
            st.radius
        };

        // HMM 活跃脉搏呼吸波纹环（active_pulse > 0.01）
        if node.active_pulse > 0.01 {
            let pulse_strength = (node.active_pulse as f32).clamp(0.2, 1.0);
            for k in 0..2 {
                let wave = (elapsed * 0.65 + idx as f32 * 0.23 + k as f32 * 0.5).fract();
                let wr = r * (1.25 + wave * 2.4);
                let wa = ((1.0 - wave).powf(1.8) * 145.0 * pulse_strength * depth_alpha) as u8;
                if wa > 3 {
                    p.circle_stroke(
                        st.screen,
                        wr,
                        Stroke::new(1.3_f32, palette::with_alpha(crate::theme::active_palette().seal_red, wa)),
                    );
                }
            }
        }

        // 星点本体绘制
        match class {
            StarNodeClass::MoAnchor => {
                // 鎏金/琥珀星芒恒星锚点（发光星核 + 十字星芒）
                paint_radial_glow(
                    &p,
                    st.screen,
                    r * 3.1,
                    crate::theme::active_palette().semantic_warn,
                    (78.0 * depth_alpha) as u8,
                );
                let ray = r * 2.35;
                let ray_col = palette::with_alpha(crate::theme::active_palette().semantic_warn, (195.0 * depth_alpha) as u8);
                p.line_segment(
                    [st.screen + vec2(-ray, 0.0), st.screen + vec2(ray, 0.0)],
                    Stroke::new(1.35_f32, ray_col),
                );
                p.line_segment(
                    [st.screen + vec2(0.0, -ray), st.screen + vec2(0.0, ray)],
                    Stroke::new(1.35_f32, ray_col),
                );
                let diag = ray * 0.52;
                let diag_col = palette::with_alpha(crate::theme::active_palette().specular_rim, (125.0 * depth_alpha) as u8);
                p.line_segment(
                    [st.screen + vec2(-diag, -diag), st.screen + vec2(diag, diag)],
                    Stroke::new(0.85_f32, diag_col),
                );
                p.line_segment(
                    [st.screen + vec2(diag, -diag), st.screen + vec2(-diag, diag)],
                    Stroke::new(0.85_f32, diag_col),
                );
                p.circle_filled(
                    st.screen,
                    r,
                    palette::with_alpha(crate::theme::active_palette().semantic_warn, (245.0 * depth_alpha) as u8),
                );
                p.circle_filled(
                    st.screen,
                    (r * 0.48).max(1.8),
                    palette::with_alpha(crate::theme::active_palette().specular_rim, (250.0 * depth_alpha) as u8),
                );
            }
            _ => {
                p.circle_filled(
                    st.screen,
                    r * 2.1,
                    palette::with_alpha(col, (42.0 * depth_alpha) as u8),
                );
                p.circle_filled(
                    st.screen,
                    r,
                    palette::with_alpha(col, (235.0 * depth_alpha) as u8),
                );
                p.circle_filled(
                    st.screen + vec2(-r * 0.22, -r * 0.22),
                    (r * 0.36).max(1.0),
                    palette::with_alpha(crate::theme::active_palette().specular_rim, (215.0 * depth_alpha) as u8),
                );
            }
        }

        if is_hovered || is_selected {
            p.circle_stroke(
                st.screen,
                r + 4.0,
                Stroke::new(1.4_f32, palette::with_alpha(crate::theme::active_palette().specular_rim, 215)),
            );
        }

        // 对核心恒星锚点、主链节点或高连接枢纽渲染轻量微标签（避免密密麻麻重叠）
        if is_hovered
            || is_selected
            || (depth_alpha > 0.68 && (class == StarNodeClass::MoAnchor || node.is_primary_chain))
        {
            let lbl = if !node.label.trim().is_empty() {
                truncate_chars(&node.label, 14)
            } else {
                truncate_chars(&node.id, 14)
            };
            p.text(
                st.screen + vec2(0.0, r + 6.0),
                Align2::CENTER_TOP,
                lbl,
                FontId::proportional(if is_hovered { 11.2 } else { 9.8 }),
                palette::with_alpha(
                    tp.text_primary,
                    if is_hovered || is_selected { 245 } else { 185 },
                ),
            );
        }
    }

    // 8. 悬停暗玻璃信息浮窗（展示 label, source, kind, calls, degree, ptr）
    if let Some(hit_i) = hovered_idx {
        if let Some(node) = topo.nodes.get(hit_i) {
            let anchor = projected[hit_i].screen;
            paint_starmap_hover_tooltip(&p, rect, anchor, node);
        }
    }

    // 9. 左下角轻量交互操作提示条
    p.text(
        pos2(rect.left() + 14.0, rect.bottom() - 12.0),
        Align2::LEFT_BOTTOM,
        format!(
            "左键拖拽 360° 轨道旋转 · 滚轮缩放 ({:.0}%) · 点击星点直达一手原文",
            state.star_map.zoom * 100.0
        ),
        FontId::proportional(11.0),
        palette::with_alpha(tp.text_muted, 210),
    );

    let focused = ui.ctx().input(|i| i.focused);
    let active_60fps = resp.dragged_by(egui::PointerButton::Primary)
        || state.star_map.vel_yaw.abs() > 0.002
        || state.star_map.vel_pitch.abs() > 0.002;
    let delay = if !focused {
        std::time::Duration::from_millis(500)
    } else if active_60fps {
        std::time::Duration::from_millis(16)
    } else {
        std::time::Duration::from_millis(33)
    };
    ui.ctx().request_repaint_after(delay);
}

fn paint_celestial_sphere_rings(
    painter: &Painter,
    rect: Rect,
    yaw: f32,
    pitch: f32,
    zoom: f32,
    col_a: Color32,
    col_b: Color32,
) {
    let segs = 48usize;
    // 1. 赤道星轨 (y = 0)
    let mut eq_pts = Vec::with_capacity(segs + 1);
    for i in 0..=segs {
        let th = (i as f32 / segs as f32) * TAU;
        let (pt, _, _) = project_star_3d([th.cos() * 1.06, 0.0, th.sin() * 1.06], yaw, pitch, zoom, rect);
        eq_pts.push(pt);
    }
    painter.add(Shape::line(
        eq_pts,
        Stroke::new(0.85_f32, palette::with_alpha(col_a, 34)),
    ));

    // 2. 子午星轨 (z = 0)
    let mut mer_pts = Vec::with_capacity(segs + 1);
    for i in 0..=segs {
        let th = (i as f32 / segs as f32) * TAU;
        let (pt, _, _) = project_star_3d([th.cos() * 1.06, th.sin() * 1.06, 0.0], yaw, pitch, zoom, rect);
        mer_pts.push(pt);
    }
    painter.add(Shape::line(
        mer_pts,
        Stroke::new(0.75_f32, palette::with_alpha(col_b, 26)),
    ));

    // 3. 倾斜黄道星轨
    let mut ecl_pts = Vec::with_capacity(segs + 1);
    for i in 0..=segs {
        let th = (i as f32 / segs as f32) * TAU;
        let (pt, _, _) = project_star_3d(
            [th.cos() * 0.78, th.sin() * 0.45, th.sin() * 0.64],
            yaw,
            pitch,
            zoom,
            rect,
        );
        ecl_pts.push(pt);
    }
    painter.add(Shape::line(
        ecl_pts,
        Stroke::new(0.75_f32, palette::with_alpha(crate::theme::active_palette().semantic_warn, 24)),
    ));
}

fn paint_starmap_hover_tooltip(
    painter: &Painter,
    canvas: Rect,
    anchor: Pos2,
    node: &GraphTopologyNode,
) {
    let tp = active_palette();
    let class = classify_star_node(node);
    let accent = star_class_color(class);

    let title = if !node.label.trim().is_empty() {
        truncate_chars(&node.label, 34)
    } else {
        truncate_chars(&node.id, 34)
    };
    let line_meta = format!(
        "source: {} · kind: {}",
        if node.source.is_empty() { "—" } else { &node.source },
        if node.kind.is_empty() { "—" } else { &node.kind }
    );
    let line_stats = if node.active_pulse > 0.01 {
        format!(
            "calls: {} · degree: {} · pulse: {:.2}",
            node.calls, node.degree, node.active_pulse
        )
    } else {
        format!("calls: {} · degree: {}", node.calls, node.degree)
    };
    let line_ptr = if node.ptr.trim().is_empty() {
        "ptr: (无门牌)".to_string()
    } else {
        format!("ptr: {}", truncate_chars(&node.ptr, 36))
    };

    let box_w = 278.0_f32;
    let box_h = if node.ptr.trim().is_empty() { 94.0 } else { 110.0 };
    let mut x = anchor.x + 16.0;
    let mut y = anchor.y - box_h * 0.5;
    if x + box_w > canvas.right() - 10.0 {
        x = anchor.x - box_w - 16.0;
    }
    x = x.clamp(canvas.left() + 8.0, (canvas.right() - box_w - 8.0).max(canvas.left() + 8.0));
    y = y.clamp(canvas.top() + 8.0, (canvas.bottom() - box_h - 8.0).max(canvas.top() + 8.0));

    let tip_rect = Rect::from_min_size(pos2(x, y), vec2(box_w, box_h));
    let cr = CornerRadius::same(11);
    painter.rect_filled(
        tip_rect.expand(1.5),
        CornerRadius::same(12),
        Color32::from_rgba_unmultiplied(2, 4, 10, 128),
    );
    painter.rect_filled(tip_rect, cr, tp.bg_glass_strong);
    painter.rect_stroke(
        tip_rect,
        cr,
        Stroke::new(1.1_f32, palette::with_alpha(accent, 185)),
        StrokeKind::Inside,
    );

    let left_x = tip_rect.left() + 11.0;
    painter.text(
        pos2(left_x, tip_rect.top() + 10.0),
        Align2::LEFT_TOP,
        title,
        FontId::proportional(12.5),
        tp.text_primary,
    );
    painter.text(
        pos2(left_x, tip_rect.top() + 30.0),
        Align2::LEFT_TOP,
        line_meta,
        FontId::proportional(11.0),
        accent,
    );
    painter.text(
        pos2(left_x, tip_rect.top() + 48.0),
        Align2::LEFT_TOP,
        line_stats,
        FontId::proportional(11.0),
        tp.text_secondary,
    );
    painter.text(
        pos2(left_x, tip_rect.top() + 66.0),
        Align2::LEFT_TOP,
        line_ptr,
        FontId::monospace(11.0),
        crate::theme::active_palette().semantic_ok,
    );
    if !node.ptr.trim().is_empty() {
        painter.text(
            pos2(left_x, tip_rect.top() + 86.0),
            Align2::LEFT_TOP,
            "点击该星点立即展开一手原文抽屉",
            FontId::proportional(11.0),
            tp.text_muted,
        );
    }
}

// ════════════════════════════════════════════════════════════════════════════
// 子页 3：《墨》SQLite 主动记忆
// ════════════════════════════════════════════════════════════════════════════

fn render_echo_ledger_subtab(ui: &mut Ui, api: &ApiHub, state: &mut PanelsState, elapsed: f32) {
    let tp = active_palette();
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

    themed_glass_card(ui, Some(crate::theme::active_palette().accent_highlight), |ui| {
        ui.horizontal_wrapped(|ui| {
            render_icon_disc(ui, IconKind::InkLedger, crate::theme::active_palette().accent_highlight, 30.0, elapsed);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.horizontal(|ui| {
                    render_chip_badge(ui, "SQLite · mo_ledger 权威真源", crate::theme::active_palette().accent_highlight);
                    render_chip_badge(ui, &format!("{total_count} 条"), tp.text_primary);
                    render_chip_badge(ui, &format!("本机实时 {live_count}"), crate::theme::active_palette().semantic_ok);
                    render_chip_badge(
                        ui,
                        &format!("历史导入 {imported_count}"),
                        tp.accent_secondary,
                    );
                    if readonly {
                        render_chip_badge(ui, "只读守护", crate::theme::active_palette().semantic_warn);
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
                ui.label(RichText::new(span_txt).size(11.0).color(tp.text_muted));
            });

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if action_pill_button(
                    ui,
                    Some(IconKind::RefreshSync),
                    "刷新账本",
                    tp.accent_secondary,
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
                    crate::theme::active_palette().accent_highlight,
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
                tp.text_primary,
                elapsed,
            )
            .clicked()
            {
                state.ledger_filter_type = None;
                state.ledger_loading = true;
                api.fetch_ledger_list(30, None, non_empty_opt(&state.ledger_filter_query));
            }

            for (ty, zh, col) in ledger_types() {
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

    if state.ledger_form_open {
        ui.add_space(8.0);
        render_ledger_append_form(ui, api, state, elapsed);
    }

    if let Some(err) = state.ledger_error.as_deref() {
        ui.add_space(8.0);
        themed_glass_card(ui, Some(crate::theme::active_palette().semantic_err), |ui| {
            ui.horizontal(|ui| {
                render_inline_icon(ui, IconKind::Error, 14.0, crate::theme::active_palette().semantic_err, elapsed);
                ui.label(
                    RichText::new(format!("《墨》账本读取失败: {err}"))
                        .size(12.5)
                        .color(crate::theme::active_palette().semantic_err),
                );
            });
        });
    }

    ui.add_space(10.0);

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
            ui.allocate_ui_with_layout(
                vec2(left_w, ui.available_height()),
                Layout::top_down(Align::LEFT),
                |ui| {
                    render_ledger_items_list(ui, state, elapsed, &mut trace_row_click);
                },
            );
            ui.add_space(12.0);
            ui.allocate_ui_with_layout(
                vec2(right_w, ui.available_height()),
                Layout::top_down(Align::LEFT),
                |ui| {
                    render_ledger_trace_drawer(ui, state, elapsed, &mut close_trace);
                },
            );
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
    let tp = active_palette();
    themed_glass_card(ui, Some(tp.accent_primary), |ui| {
        render_section_title(
            ui,
            IconKind::InkLedger,
            "受控写入《墨》SQLite (POST /api/ledger/append · 闸门强校验)",
            tp.accent_primary,
            elapsed,
        );
        ui.add_space(8.0);

        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("记录类型:").size(11.0).color(tp.text_muted));
            for (ty, zh, col) in ledger_types() {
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
                crate::theme::active_palette().semantic_ok,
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
                    crate::theme::active_palette().seal_red,
                );
            } else {
                ui.label(
                    RichText::new(
                        "门牌 ref 传入时将经过服务端格式强校验，非法格式将诚实返回 INVALID_REF",
                    )
                    .size(11.0)
                    .color(tp.text_muted),
                );
            }
        });

        if let Some(resp) = &state.ledger_last_append {
            ui.add_space(8.0);
            if resp.ok {
                let rid = resp
                    .effective_row_id()
                    .map(|id| format!("#{id}"))
                    .unwrap_or_else(|| "成功".to_string());
                Frame::NONE
                    .fill(palette::mix_color(tp.bg_input, crate::theme::active_palette().semantic_ok, 0.14, 220))
                    .stroke(Stroke::new(
                        1.0_f32,
                        palette::with_alpha(crate::theme::active_palette().semantic_ok, 150),
                    ))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            render_inline_icon(
                                ui,
                                IconKind::Check,
                                14.0,
                                crate::theme::active_palette().semantic_ok,
                                elapsed,
                            );
                            ui.label(
                                RichText::new(format!(
                                    "已写入 SQLite mo_ledger (rowId {rid})，列表与统计已同步刷新"
                                ))
                                .size(12.5)
                                .color(crate::theme::active_palette().semantic_ok),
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
                    .fill(palette::mix_color(tp.bg_input, crate::theme::active_palette().semantic_warn, 0.14, 225))
                    .stroke(Stroke::new(
                        1.0_f32,
                        palette::with_alpha(crate::theme::active_palette().semantic_warn, 165),
                    ))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            render_inline_icon(ui, IconKind::Warn, 14.0, crate::theme::active_palette().semantic_warn, elapsed);
                            render_chip_badge(ui, code, crate::theme::active_palette().semantic_err);
                            ui.label(RichText::new(msg).size(12.5).color(crate::theme::active_palette().semantic_warn));
                        });
                    });
            }
        } else if let Some(err) = state.ledger_append_error.as_deref() {
            ui.add_space(6.0);
            ui.label(RichText::new(err).size(12.5).color(crate::theme::active_palette().semantic_err));
        }
    });
}

fn render_ledger_items_list(
    ui: &mut Ui,
    state: &PanelsState,
    elapsed: f32,
    trace_row_click: &mut Option<i64>,
) {
    let tp = active_palette();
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
                    crate::theme::active_palette().accent_highlight,
                    elapsed,
                );
                return;
            }

            for item in &state.ledger_items {
                let ty_col = ledger_type_color(&item.r#type);
                let is_traced = state.ledger_trace_row_id == Some(item.row_id);
                render_semantic_accent_card(ui, ty_col, is_traced, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        render_chip_badge(ui, &format!("墨:{}", item.row_id), tp.text_primary);
                        let zh = item
                            .label
                            .as_deref()
                            .unwrap_or_else(|| ledger_type_label(&item.r#type));
                        render_chip_badge(ui, &format!("{} {}", item.r#type, zh), ty_col);
                        render_chip_badge(
                            ui,
                            item.source_label(),
                            if item.imported {
                                tp.accent_secondary
                            } else {
                                crate::theme::active_palette().semantic_ok
                            },
                        );
                        if let Some(t) = item.t.as_deref() {
                            ui.label(RichText::new(t).size(11.0).color(tp.text_muted));
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if item.r#ref.as_deref().is_some_and(|s| !s.trim().is_empty()) {
                                if action_pill_button(
                                    ui,
                                    Some(IconKind::SearchEcho),
                                    "门牌溯源",
                                    ty_col,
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
                    ui.label(RichText::new(&item.text).size(12.5).color(tp.text_primary));

                    if item.r#ref.is_some() || item.feel.is_some() {
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            if let Some(rf) = item.r#ref.as_deref().filter(|s| !s.is_empty()) {
                                ui.label(
                                    RichText::new(format!("门牌 {rf}"))
                                        .monospace()
                                        .size(11.0)
                                        .color(tp.accent_secondary),
                                );
                            }
                            if let Some(feel) = item.feel.as_deref().filter(|s| !s.is_empty()) {
                                ui.label(
                                    RichText::new(format!("感受: {feel}"))
                                        .size(11.0)
                                        .color(crate::theme::active_palette().seal_red),
                                );
                            }
                        });
                    }
                });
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
    let tp = active_palette();
    themed_glass_card(ui, Some(crate::theme::active_palette().accent_highlight), |ui| {
        ui.horizontal(|ui| {
            render_inline_icon(ui, IconKind::SearchEcho, 15.0, crate::theme::active_palette().accent_highlight, elapsed);
            ui.label(
                crate::ui_kit::bold_text("双向门牌溯源详情", 14.0, tp.text_primary),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if action_pill_button(
                    ui,
                    Some(IconKind::Close),
                    "",
                    tp.text_secondary,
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
            status_beacon(
                ui,
                "正在执行门牌双向溯源…",
                crate::theme::active_palette().accent_highlight,
                true,
                elapsed,
            );
            return;
        }
        if let Some(err) = state.ledger_trace_error.as_deref() {
            ui.label(RichText::new(err).size(12.5).color(crate::theme::active_palette().semantic_err));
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
                        render_chip_badge(ui, &format!("来源 墨:{rid}"), tp.text_primary);
                    }
                    render_chip_badge(
                        ui,
                        if tr.traced { "溯源命中" } else { "未直接回取" },
                        if tr.traced {
                            crate::theme::active_palette().semantic_ok
                        } else {
                            crate::theme::active_palette().semantic_warn
                        },
                    );
                    if let Some(tk) = tr.target_kind.as_deref() {
                        render_chip_badge(ui, tk, tp.accent_primary);
                    }
                    if let Some(ec) = tr.error_code.as_deref() {
                        render_chip_badge(ui, ec, crate::theme::active_palette().semantic_err);
                    }
                });

                if let Some(rf) = tr.r#ref.as_deref().or(tr.ptr.as_deref()) {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(format!("门牌: {rf}"))
                            .monospace()
                            .size(11.0)
                            .color(tp.accent_secondary),
                    );
                }

                ui.add_space(8.0);
                if let Some(txt) = tr.best_text() {
                    Frame::NONE
                        .fill(palette::mix_color(
                            tp.bg_input,
                            crate::theme::active_palette().accent_highlight,
                            0.08,
                            228,
                        ))
                        .stroke(Stroke::new(
                            1.0_f32,
                            palette::with_alpha(crate::theme::active_palette().accent_highlight, 130),
                        ))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::same(12))
                        .show(ui, |ui| {
                            ui.label(
                                crate::ui_kit::bold_text("溯源一手原文", 11.0, crate::theme::active_palette().accent_highlight),
                            );
                            ui.add_space(4.0);
                            ui.label(RichText::new(txt).size(12.5).color(tp.text_primary));
                        });
                } else {
                    let msg = tr
                        .reason
                        .as_deref()
                        .or(tr.error.as_deref())
                        .unwrap_or("未能直接回取原文内容");
                    ui.label(RichText::new(msg).size(12.5).color(crate::theme::active_palette().semantic_warn));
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
                        .color(tp.text_muted),
                    );
                    for n in tr
                        .context_before
                        .iter()
                        .chain(tr.context_after.iter())
                        .take(4)
                    {
                        if let Some(s) = n.snippet.as_deref() {
                            ui.label(
                                RichText::new(format!(
                                    "[{}] {}",
                                    n.role.as_deref().unwrap_or("ctx"),
                                    truncate_chars(s, 120)
                                ))
                                .size(11.0)
                                .color(tp.text_secondary),
                            );
                        }
                    }
                }
            });
    });
}
