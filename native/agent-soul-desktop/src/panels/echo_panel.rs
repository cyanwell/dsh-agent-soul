use super::echo_doctor_panel::{render_echo_diary_subtab, render_echo_doctor_subtab};
use super::echo_hmm_panel::{render_echo_hmm_subtab, render_echo_index_sync_subtab};
use super::echo_v3_observatory::render_echo_v3_observatory_subtab;
use super::{
    build_highlighted_job, filter_chip, ledger_type_color, ledger_type_label, ledger_types,
    non_empty_opt, paint_bezier_comet, paint_canvas_tech_grid, paint_starfield_dots,
    quad_bezier_eval, quad_bezier_points, render_chip_badge, render_empty_glass_notice,
    render_icon_disc, render_inline_icon, render_section_title, render_semantic_accent_card,
    themed_glass_card, truncate_chars, EchoSubTab, PanelsState, StarMapState, StarMapViewMode,
    StarRelationKind,
};
use crate::api::{ApiHub, EchoSurface, SearchMode};
use crate::models::{
    EchoNeighborItem, GraphTopologyEdge, GraphTopologyNode, GraphTopologyResponse,
    LedgerAppendRequest,
};
use crate::theme::{active_palette, palette};
use crate::ui_kit::{
    action_pill_button, paint_glass_panel, paint_radial_glow, status_beacon, toggle_pill_switch,
    IconKind,
};
use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Layout, Margin,
    Painter, Pos2, Rect, Response, RichText, ScrollArea, Sense, Shape, Stroke, StrokeKind, Ui,
};
use std::collections::{HashMap, HashSet};
use std::f32::consts::{PI, TAU};

// ════════════════════════════════════════════════════════════════════════════
// ② ECHO · 3D 记忆星图 · 《墨》SQLite · HMM 记忆中枢 (`ECHO`)
// （注：HMM / 索引同步位于 echo_hmm_panel.rs；15项体检与四域存储 / 日记位于 echo_doctor_panel.rs）
// ════════════════════════════════════════════════════════════════════════════

pub fn render_echo_panel(ui: &mut Ui, api: &ApiHub, state: &mut PanelsState, elapsed: f32) {
    let tp = active_palette();

    crate::ui_kit::compact_toolbar_header(
        ui,
        &tp,
        state.echo_sub_tab.icon(),
        "ECHO 记忆",
        &[],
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
                    EchoSubTab::Observatory => {
                        state.echo_v3.loading = true;
                        state.echo_v3.v31_loading = true;
                        state.echo_v3.embedder_loading = true;
                        state.echo_v3.v4_gov_loading = true;
                        api.fetch_echo_v3_observatory();
                        api.fetch_echo_v31_overview();
                        api.fetch_echo_embedder_status();
                        api.fetch_echo_v4_governance();
                    }
                    EchoSubTab::Diary => {
                        state.diary_loading = true;
                        api.fetch_diary_list();
                    }
                }
            }
        },
    );
    super::render_tide_r2_page_marker(ui, "02", "MEMORY ARCHIVE   /   ECHO");
    render_memory_receipt_and_governance(ui, state, elapsed);
    ui.add_space(8.0);

    let in_tide_arc_shell = ui
        .ctx()
        .data(|d| d.get_temp::<bool>(egui::Id::new("tide_arc_memory_shell_active")))
        .unwrap_or(false);
    let wide = !in_tide_arc_shell && ui.available_width() >= 860.0;
    if wide {
        let avail_h = ui.available_height().max(260.0);
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                vec2(172.0, avail_h),
                Layout::top_down(Align::Min),
                |rail| {
                    render_echo_rail(rail, api, state);
                },
            );
            ui.add_space(10.0);
            let body_width = ui.available_width().max(1.0);
            ui.allocate_ui_with_layout(
                vec2(body_width, avail_h),
                Layout::top_down(Align::Min),
                |body| render_echo_active_subtab(body, api, state, elapsed),
            );
        });
    } else {
        render_echo_narrow_navigation(ui, api, state);
        ui.add_space(8.0);
        render_echo_active_subtab(ui, api, state, elapsed);
    }
    let _ = tp;
}

fn render_memory_receipt_and_governance(ui: &mut Ui, state: &mut PanelsState, elapsed: f32) {
    let tp = active_palette();
    Frame::NONE.fill(palette::with_alpha(tp.surface_1, 180)).corner_radius(CornerRadius::same(10)).inner_margin(Margin::same(10)).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(crate::ui_kit::bold_text("记忆回执", 12.0, tp.text_primary));
            for (status, label, accent) in [
                (super::MemoryReceiptStatus::Remembered, "已记住", tp.semantic_ok),
                (super::MemoryReceiptStatus::Pending, "待确认", tp.semantic_warn),
                (super::MemoryReceiptStatus::Forgotten, "已遗忘", tp.text_muted),
            ] {
                if crate::ui_kit::interactive_chip(ui, &tp, label, state.echo_memory_receipt.status == status, accent).clicked() {
                    state.echo_memory_receipt.status = status;
                }
            }
            ui.label(crate::ui_kit::mono_meta(&format!("范围 · {}", state.echo_memory_receipt.scope), 11.0, tp.text_secondary));
            if crate::ui_kit::action_pill_button(ui, None, "撤销", tp.accent_secondary, true, elapsed).clicked() {
                state.echo_memory_receipt.status = super::MemoryReceiptStatus::Pending;
                state.echo_memory_receipt.last_detail = "已撤销本次记忆动作".into();
            }
        });
        ui.label(crate::ui_kit::mono_meta(&state.echo_memory_receipt.last_detail, 11.0, tp.text_muted));
        ui.horizontal_wrapped(|ui| {
            ui.label(crate::ui_kit::bold_text("治理台账", 12.0, tp.text_primary));
            for (view, label) in [
                (super::GovernanceLedgerView::Constraints, "约束规则"),
                (super::GovernanceLedgerView::Permissions, "权限边界"),
                (super::GovernanceLedgerView::Receipts, "记忆回执"),
                (super::GovernanceLedgerView::Audit, "审计流水"),
            ] {
                if crate::ui_kit::interactive_chip(ui, &tp, label, state.governance_ledger_view == view, tp.accent_primary).clicked() {
                    state.governance_ledger_view = view;
                }
            }
        });
    });
}

fn render_echo_narrow_navigation(ui: &mut Ui, api: &ApiHub, state: &mut PanelsState) {
    ScrollArea::horizontal()
        .id_salt("echo_subtab_blade_strip")
        .show(ui, |nav| {
            nav.horizontal(|nav| {
                for tab in EchoSubTab::ALL {
                    let active = state.echo_sub_tab == tab;
                    let width = (tab.label_zh().chars().count() as f32 * 12.0 + 20.0).max(52.0);
                    let (rect, response) =
                        nav.allocate_exact_size(vec2(width, 29.0), Sense::click());
                    let tp = active_palette();
                    if response.hovered() || active {
                        nav.painter().rect_filled(
                            rect,
                            CornerRadius::same(2),
                            palette::with_alpha(tab.accent(), if active { 14 } else { 8 }),
                        );
                    }
                    nav.painter().text(
                        rect.center(),
                        Align2::CENTER_CENTER,
                        tab.label_zh(),
                        FontId::proportional(12.0),
                        if active {
                            tp.text_primary
                        } else {
                            tp.text_secondary
                        },
                    );
                    if active {
                        nav.painter().rect_filled(
                            Rect::from_min_size(
                                pos2(rect.left() + 4.0, rect.bottom() - 2.0),
                                vec2(rect.width() - 8.0, 2.0),
                            ),
                            CornerRadius::ZERO,
                            tab.accent(),
                        );
                    }
                    if response.clicked() {
                        activate_echo_subtab(api, state, tab);
                    }
                }
            });
        });
}

fn render_echo_active_subtab(ui: &mut Ui, api: &ApiHub, state: &mut PanelsState, elapsed: f32) {
    match state.echo_sub_tab {
        EchoSubTab::Search => render_echo_search_subtab(ui, api, state, elapsed),
        EchoSubTab::StarMap => render_echo_starmap_subtab(ui, api, state, elapsed),
        EchoSubTab::Ledger => render_echo_ledger_subtab(ui, api, state, elapsed),
        EchoSubTab::Hmm => render_echo_hmm_subtab(ui, api, state, elapsed),
        EchoSubTab::IndexSync => render_echo_index_sync_subtab(ui, api, state, elapsed),
        EchoSubTab::Doctor => render_echo_doctor_subtab(ui, api, state, elapsed),
        EchoSubTab::Observatory => render_echo_v3_observatory_subtab(ui, api, state, elapsed),
        EchoSubTab::Diary => render_echo_diary_subtab(ui, api, state, elapsed),
    }
}

fn render_echo_rail(ui: &mut Ui, api: &ApiHub, state: &mut PanelsState) {
    ui.label(crate::ui_kit::bold_text(
        "核心检索",
        crate::theme::scaled_px(crate::theme::type_scale::CAPTION),
        active_palette().text_secondary,
    ));
    ui.add_space(4.0);
    for tab in [
        EchoSubTab::Search,
        EchoSubTab::StarMap,
        EchoSubTab::Ledger,
        EchoSubTab::Hmm,
    ] {
        render_echo_rail_item(ui, api, state, tab);
    }
    ui.add_space(10.0);
    ui.label(crate::ui_kit::bold_text(
        "引擎治理",
        crate::theme::scaled_px(crate::theme::type_scale::CAPTION),
        active_palette().text_secondary,
    ));
    ui.add_space(4.0);
    for tab in [
        EchoSubTab::IndexSync,
        EchoSubTab::Doctor,
        EchoSubTab::Observatory,
        EchoSubTab::Diary,
    ] {
        render_echo_rail_item(ui, api, state, tab);
    }
}

fn render_echo_rail_item(ui: &mut Ui, api: &ApiHub, state: &mut PanelsState, tab: EchoSubTab) {
    let active = state.echo_sub_tab == tab;
    let tp = active_palette();
    let (rect, response) = ui.allocate_exact_size(vec2(168.0, 30.0), Sense::click());
    if active {
        ui.painter().rect_filled(
            Rect::from_min_size(rect.min, vec2(3.0, rect.height())),
            CornerRadius::ZERO,
            tp.accent_primary,
        );
    }
    if response.hovered() || active {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(2),
            palette::with_alpha(tp.accent_primary, if active { 18 } else { 10 }),
        );
    }
    ui.painter().text(
        rect.left_center() + vec2(10.0, 0.0),
        Align2::LEFT_CENTER,
        tab.label_zh(),
        FontId::proportional(12.0),
        if active {
            tp.text_primary
        } else {
            tp.text_secondary
        },
    );
    if response.clicked() {
        activate_echo_subtab(api, state, tab);
    }
}

fn activate_echo_subtab(api: &ApiHub, state: &mut PanelsState, tab: EchoSubTab) {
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
        EchoSubTab::Observatory => {
            state.echo_v3.loaded = true;
            state.echo_v3.loading = true;
            state.echo_v3.v31_loading = true;
            state.echo_v3.embedder_loading = true;
            state.echo_v3.v4_gov_loading = true;
            api.fetch_echo_v3_observatory();
            api.fetch_echo_v31_overview();
            api.fetch_echo_embedder_status();
            api.fetch_echo_v4_governance();
        }
        EchoSubTab::Diary => api.fetch_diary_list(),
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
                    .hint_text(
                        "输入记忆关键词（支持中文词句、门牌特征、代码标识，按 Enter 立即检索）…",
                    )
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
                ui.label(RichText::new("检索面:").size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)).color(tp.text_muted));
                for sf in EchoSurface::ALL {
                    let act = state.echo_surface == sf;
                    if filter_chip(
                        ui,
                        sf.label_zh(),
                        None,
                        act,
                        crate::theme::active_palette().accent_highlight,
                        elapsed,
                    )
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
                        RichText::new(format!("检索失败: {err}"))
                            .size(12.5)
                            .color(crate::theme::active_palette().semantic_err),
                    );
                });
            },
        );
    }

    ui.add_space(10.0);

    let has_open_drawer = state.open_busy
        || state.open_result.is_some()
        || state.open_error.is_some()
        || state.open_ptr.is_some();

    let mut ptr_to_open: Option<String> = None;
    let mut open_source: Option<Option<String>> = None;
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
                    render_search_results_list(ui, state, elapsed, &mut ptr_to_open, &mut open_source);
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
        render_search_results_list(ui, state, elapsed, &mut ptr_to_open, &mut open_source);
    }

    if close_open_drawer {
        state.open_ptr = None;
        state.open_source_id=None;
        state.open_result = None;
        state.open_error = None;
        state.open_busy = false;
    }
    if let Some(ptr) = ptr_to_open {
        let source=open_source.unwrap_or_else(||state.open_source_id.clone());
        state.open_echo_evidence(api,ptr,source);
    }
}

fn render_echo_search_meta_badges(ui: &mut Ui, state: &PanelsState) {
    let tp = active_palette();
    match state.search_mode {
        SearchMode::EchoFts => {
            if let Some(res) = &state.echo_search_result {
                let eng = res.engine.as_deref().unwrap_or("echo-fts");
                render_chip_badge(
                    ui,
                    &format!("引擎 {eng}"),
                    crate::theme::active_palette().semantic_ok,
                );
                if let Some(ms) = res.ms {
                    render_chip_badge(ui, &format!("服务端 {ms}ms"), tp.accent_secondary);
                }
                if let Some(cm) = state.search_client_ms {
                    render_chip_badge(ui, &format!("端到端 {cm}ms"), tp.accent_primary);
                }
                if res.timed_out || res.timeout==Some(true) {
                    render_chip_badge(ui,"超时 · 部分结果",tp.semantic_warn);
                } else if res.match_count_complete==Some(false) {
                    render_chip_badge(ui,"还有结果未核实",tp.semantic_warn);
                }
                if res.worker_offloaded == Some(true) {
                    render_chip_badge(
                        ui,
                        "Worker 卸载",
                        crate::theme::active_palette().accent_highlight,
                    );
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
                    render_chip_badge(
                        ui,
                        &format!("叠加 HMM {active} 节点"),
                        crate::theme::active_palette().seal_red,
                    );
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
                render_chip_badge(
                    ui,
                    &format!("引擎 {eng}"),
                    crate::theme::active_palette().semantic_ok,
                );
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
    state: &mut PanelsState,
    elapsed: f32,
    ptr_to_open: &mut Option<String>,
    open_source:&mut Option<Option<String>>,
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
                                    RichText::new(hint).size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)).color(tp.text_secondary),
                                );
                            }
                        });
                        return;
                    }
                    if res.results.is_empty() {
                        render_empty_glass_notice(
                            ui,
                            IconKind::SearchEcho,
                            if res.timed_out || res.timeout==Some(true) {
                                "本次检索超时。请缩小范围后重试。"
                            } else {
                                res.crag.as_ref().and_then(|c|c.abstain_reason.as_deref())
                                    .unwrap_or("没有找到匹配的原文。可以换一个关键词或切到图记忆联想。")
                            },
                            tp.accent_secondary,
                            elapsed,
                        );
                        return;
                    }
                    if let Some(crag) = &res.crag {
                        let verdict = crag.verdict.as_deref().unwrap_or(if crag.abstained { "abstain" } else { "ambiguous" });
                        let crag_accent = if crag.abstained {
                            tp.semantic_warn
                        } else if verdict.eq_ignore_ascii_case("ambiguous") {
                            tp.accent_highlight
                        } else {
                            tp.semantic_ok
                        };
                        themed_glass_card(ui, Some(crag_accent), |ui| {
                            ui.horizontal_wrapped(|ui| {
                                render_chip_badge(ui, match verdict {
                                    "high"=>"找到可用证据",
                                    "ambiguous"=>"只给线索，待核实",
                                    _=>"证据不足",
                                }, crag_accent);
                                if let Some(confidence) = crag.confidence {
                                    render_chip_badge(ui, &format!("证据评分 {confidence:.2}"), tp.accent_secondary);
                                }
                                if let Some(plan)=&res.evidence_plan {
                                    let role=plan.get("role").and_then(serde_json::Value::as_str);
                                    let degraded=res.channels.as_ref().and_then(|c|c.pointer("/vector/degraded")).and_then(serde_json::Value::as_bool)==Some(true);
                                    render_chip_badge(ui,super::echo_v3_observatory::route_label(role,degraded),tp.accent_primary);
                                }
                                if let Some(reason) = crag.abstain_reason.as_deref() {
                                    ui.label(RichText::new(reason).size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)).color(tp.text_secondary));
                                }
                            });
                        });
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
                            && state.open_ptr.as_deref() == item.ptr.as_deref() && state.open_source_id==item.echo_source_id;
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
                                            .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                                            .color(crate::theme::active_palette().semantic_ok),
                                    );
                                }
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    let expanded = state.echo_trace_expanded.contains(&idx);
                                    if action_pill_button(ui, Some(IconKind::Layers), "白盒归因", tp.accent_highlight, expanded, elapsed).clicked() {
                                        if expanded { state.echo_trace_expanded.remove(&idx); } else { state.echo_trace_expanded.insert(idx); }
                                    }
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
                                            *open_source = Some(item.echo_source_id.clone());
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
                                    .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                                    .color(tp.text_muted),
                                );
                            }
                            ui.add_space(4.0);
                            let raw = item.snippet.as_deref().unwrap_or("(无文本片段)");
                            ui.label(build_highlighted_job(raw, q));
                            if state.echo_trace_expanded.contains(&idx) {
                                ui.add_space(5.0);
                                let entries = item.channel_entries();
                                let has_numeric_scores = entries.iter().any(|(_, sc, _)| sc.is_some());
                                if entries.is_empty() {
                                    ui.label(
                                        RichText::new("通道归因：当前命中未返回细分通道明细")
                                            .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                                            .color(tp.text_muted),
                                    );
                                } else if has_numeric_scores {
                                    for (name, val_opt, rank_opt) in &entries {
                                        if let Some(value) = val_opt {
                                            ui.horizontal(|ui| {
                                                let lbl = match rank_opt {
                                                    Some(r) => format!("{name} #{r}"),
                                                    None => name.clone(),
                                                };
                                                ui.label(RichText::new(lbl).size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)).color(tp.text_secondary));
                                                let width = (ui.available_width() - 62.0).max(24.0);
                                                let (rect, _) = ui.allocate_exact_size(vec2(width, 7.0), Sense::hover());
                                                ui.painter().rect_filled(rect, 3.0, tp.surface_1);
                                                ui.painter().rect_filled(
                                                    Rect::from_min_size(
                                                        rect.min,
                                                        vec2(rect.width() * value.abs().clamp(0.0, 1.0) as f32, rect.height()),
                                                    ),
                                                    3.0,
                                                    tp.accent_secondary,
                                                );
                                                ui.label(RichText::new(format!("{value:.3}")).size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)).color(tp.text_muted));
                                            });
                                        } else {
                                            ui.horizontal_wrapped(|ui| {
                                                let lbl = match rank_opt {
                                                    Some(r) => format!("通道 {name} #{r}"),
                                                    None => format!("通道 {name}"),
                                                };
                                                render_chip_badge(ui, &lbl, tp.accent_secondary);
                                            });
                                        }
                                    }
                                } else {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(RichText::new("命中通道:").size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)).color(tp.text_muted));
                                        for (name, _, rank_opt) in &entries {
                                            let lbl = match rank_opt {
                                                Some(r) => format!("{name} #{r}"),
                                                None => name.clone(),
                                            };
                                            render_chip_badge(ui, &lbl, tp.accent_secondary);
                                        }
                                    });
                                }
                                ui.add_space(3.0);
                                ui.horizontal_wrapped(|ui| {
                                    if let Some(rrf) = item.rrf_score {
                                        render_chip_badge(ui, &format!("RRF {rrf:.4}"), tp.accent_secondary);
                                    }
                                    if let Some(z) = item.z_score {
                                        render_chip_badge(ui, &format!("Z分 {z:.2}"), tp.accent_primary);
                                    }
                                    if let Some(score) = item.evidence_score {
                                        render_chip_badge(ui, &format!("证据分 {score:.3}"), tp.accent_primary);
                                    }
                                    if let Some(boost_lbl) = item.temporal_boost_label() {
                                        render_chip_badge(ui, &boost_lbl, tp.accent_highlight);
                                    }
                                    if let Some(delta) = item.signed_delta {
                                        render_chip_badge(
                                            ui,
                                            &format!("有向修正 {delta:+.3}"),
                                            if delta < 0.0 { tp.semantic_warn } else { tp.semantic_ok },
                                        );
                                    }
                                    if let Some(suppressed_lbl) = item.suppressed_by_label() {
                                        render_chip_badge(ui, &suppressed_lbl, tp.semantic_warn);
                                    }
                                    if item.superseded {
                                        let label = match item.superseded_by.as_deref() {
                                            Some(by) if !by.trim().is_empty() => format!("已废止 ({by})"),
                                            _ => "已废止".to_string(),
                                        };
                                        render_chip_badge(ui, &label, tp.semantic_warn);
                                    }
                                    if let Some(score) = item.signed_score {
                                        render_chip_badge(ui, &format!("有向分 {score:.3}"), tp.text_secondary);
                                    }
                                    if let Some(crag) = &res.crag {
                                        render_chip_badge(
                                            ui,
                                            &format!("CRAG {}", crag.verdict.as_deref().unwrap_or("ambiguous")),
                                            if crag.abstained { tp.semantic_warn } else { tp.semantic_ok },
                                        );
                                    }
                                });
                            }
                        });
                        ui.add_space(8.0);
                    }
                } else {
                    render_empty_glass_notice(
                        ui,
                        IconKind::SearchEcho,
                        "当前已选中「ECHO 词/摘要真索引」(GET /api/echo/hybrid-search)，输入关键词按 Enter 即可直接检索 meta.sqlite 真派生索引，并一键回取一手原文。",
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
                            && state.open_ptr.as_deref() == item.ptr.as_deref() && state.open_source_id==item.echo_source_id;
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
                                            .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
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
                                            *open_source = Some(item.echo_source_id.clone());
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
                            ui.label(RichText::new(meta_line).size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)).color(tp.text_muted));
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
                                                .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                                                .color(crate::theme::active_palette().semantic_ok),
                                        );
                                    }
                                    if let Some(ptr) = &hit.ptr {
                                        ui.label(
                                            RichText::new(ptr)
                                                .monospace()
                                                .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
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
                                                *open_source = Some(None);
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
            render_inline_icon(
                ui,
                IconKind::Layers,
                15.0,
                crate::theme::active_palette().semantic_ok,
                elapsed,
            );
            ui.label(crate::ui_kit::bold_text(
                "一手原文与上下文",
                14.0,
                tp.text_primary,
            ));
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
                    .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                    .color(tp.accent_secondary),
            );
        }
        ui.add_space(6.0);

        if state.open_busy {
            status_beacon(ui, "正在回取一手原文…", tp.accent_secondary, true, elapsed);
            return;
        }
        if let Some(err) = state.open_error.as_deref() {
            ui.label(
                RichText::new(err)
                    .size(12.5)
                    .color(crate::theme::active_palette().semantic_err),
            );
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
                        ui.label(crate::ui_kit::bold_text(
                            "前文邻居脉络",
                            crate::theme::scaled_px(crate::theme::type_scale::CAPTION),
                            tp.text_muted,
                        ));
                        ui.add_space(4.0);
                        for n in &ctx.before {
                            render_neighbor_row(ui, n, tp.text_secondary, ptr_to_open, elapsed);
                        }
                        ui.add_space(8.0);
                    }
                }

                Frame::NONE
                    .fill(palette::mix_color(
                        tp.bg_input,
                        crate::theme::active_palette().semantic_ok,
                        0.08,
                        228,
                    ))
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
                                    ui.label(RichText::new(t).size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)).color(tp.text_muted));
                                }
                            } else if let Some(s) = &open.summary {
                                if let Some(cid) = s.cmp_id.as_deref() {
                                    render_chip_badge(ui, cid, tp.accent_primary);
                                }
                                if let Some(t) = s.t.as_deref() {
                                    ui.label(RichText::new(t).size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)).color(tp.text_muted));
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
                        ui.label(crate::ui_kit::bold_text(
                            "后文邻居脉络",
                            crate::theme::scaled_px(crate::theme::type_scale::CAPTION),
                            tp.text_muted,
                        ));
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
        .stroke(Stroke::new(
            1.0_f32,
            palette::with_alpha(tp.border_glass, 120),
        ))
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
                            .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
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
                ui.label(RichText::new(snip).size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)).color(col));
            }
        });
    ui.add_space(4.0);
}

// ════════════════════════════════════════════════════════════════════════════
// 子页 2：60FPS 交互式 3D 天文记忆星图画布 (`EchoSubTab::StarMap`)
// ════════════════════════════════════════════════════════════════════════════

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StarNodeClass {
    MoAnchor,
    Dsh,
    Antigravity,
    NativeOther,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StarMagnitude {
    /// 一等亮星（枢纽/锚点）：核心 4.6px，外晕 r*1.9，alpha <= 24，选中/悬停展开十字星芒
    First,
    /// 二等星：核心 3.1px，外晕 r*1.6，alpha <= 18
    Second,
    /// 三等伴星：核心 2.0px，无厚重光晕
    Third,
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

/// 分类星图节点平台/锚点归属（用于平台拓扑视图分层与星点主色）。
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
        StarNodeClass::MoAnchor => StarRelationKind::MoAnchor.color(),
        StarNodeClass::Dsh => tp.semantic_info,
        StarNodeClass::Antigravity => StarRelationKind::CoEntity.color(),
        StarNodeClass::NativeOther => StarRelationKind::SemanticBridge.color(),
    }
}

fn classify_star_magnitude(node: &GraphTopologyNode, class: StarNodeClass) -> StarMagnitude {
    if class == StarNodeClass::MoAnchor
        || node.is_primary_chain
        || node.degree >= 5
        || node.calls >= 5
        || node.active_pulse > 0.35
    {
        StarMagnitude::First
    } else if node.degree >= 2 || node.calls >= 2 || node.active_pulse > 0.05 {
        StarMagnitude::Second
    } else {
        StarMagnitude::Third
    }
}

/// 零耦合推算每个节点的主关系类别：
/// 1) 优先读取后端返回的 `primary_relation`；
/// 2) 其次真《墨》锚点节点归入 `MoAnchor`；
/// 3) 其次读取后端 `relation_counts` 按语义加权择优（抑制高频 `adjacent` 淹没语义关系）；
/// 4) 否则直接扫描 `edges` 自行推算，100% 兼容旧后端！
pub(crate) fn infer_node_primary_relations(
    nodes: &[GraphTopologyNode],
    edges: &[GraphTopologyEdge],
) -> Vec<StarRelationKind> {
    // 语义优先权重（对非《墨》节点，优先突出语义桥/推理链/共现归属，避免全部吸回核心环）
    const SEMANTIC_WEIGHTS: [f32; 5] = [3.2, 5.4, 4.4, 4.8, 0.55];

    let n = nodes.len();
    let mut id_to_idx: HashMap<&str, usize> = HashMap::with_capacity(n);
    for (i, node) in nodes.iter().enumerate() {
        id_to_idx.insert(node.id.as_str(), i);
    }

    let mut edge_scores: Vec<[f32; 5]> = vec![[0.0; 5]; n];
    for e in edges {
        let rk = StarRelationKind::from_str_lossy(&e.kind);
        let w = (e.weight as f32).clamp(0.4, 2.5);
        if let Some(&ia) = id_to_idx.get(e.src.as_str()) {
            edge_scores[ia][rk.index()] += w;
        }
        if let Some(&ib) = id_to_idx.get(e.dst.as_str()) {
            edge_scores[ib][rk.index()] += w;
        }
    }

    let pick_best = |raw_scores: [f32; 5]| -> Option<StarRelationKind> {
        let mut best_idx: Option<usize> = None;
        let mut best_val = 0.0_f32;
        for i in 0..5 {
            let v = raw_scores[i] * SEMANTIC_WEIGHTS[i];
            if v > best_val {
                best_val = v;
                best_idx = Some(i);
            }
        }
        best_idx.map(|i| StarRelationKind::ALL[i])
    };

    let mut out = Vec::with_capacity(n);
    for (i, node) in nodes.iter().enumerate() {
        // 1. 优先采用后端显式给出的 primary_relation
        if let Some(rk) = node
            .primary_relation
            .as_deref()
            .and_then(StarRelationKind::from_str_opt)
        {
            out.push(rk);
            continue;
        }

        // 2. 真《墨》锚点节点归入核心《墨》星环
        if classify_star_node(node) == StarNodeClass::MoAnchor {
            out.push(StarRelationKind::MoAnchor);
            continue;
        }

        // 3. 若后端提供 relation_counts，按语义加权择优
        if !node.relation_counts.is_empty() {
            let mut counts_arr = [0.0_f32; 5];
            for (k, &c) in &node.relation_counts {
                let rk = StarRelationKind::from_str_lossy(k);
                counts_arr[rk.index()] += c as f32;
            }
            if let Some(rk) = pick_best(counts_arr) {
                out.push(rk);
                continue;
            }
        }

        // 4. 从采样 edges 自行推算
        if let Some(rk) = pick_best(edge_scores[i]) {
            out.push(rk);
            continue;
        }

        // 5. 孤立节点兜底归类
        if node.is_primary_chain {
            out.push(StarRelationKind::BlockChain);
        } else if node.kind.eq_ignore_ascii_case("summary") {
            out.push(StarRelationKind::SemanticBridge);
        } else {
            out.push(StarRelationKind::Adjacent);
        }
    }
    out
}

fn fnv1a_hash_str(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

pub(crate) fn topology_fingerprint(nodes: &[GraphTopologyNode], edges: &[GraphTopologyEdge]) -> u64 {
    fn mix(hash: &mut u64, value: u64) {
        *hash ^= value;
        *hash = hash.wrapping_mul(0x100000001b3);
    }
    fn mix_str(hash: &mut u64, value: &str) {
        mix(hash, value.len() as u64);
        for byte in value.as_bytes() {
            mix(hash, *byte as u64);
        }
    }
    let mut h = 0xcbf29ce484222325;
    mix(&mut h, nodes.len() as u64);
    mix(&mut h, edges.len() as u64);
    for node in nodes {
        mix_str(&mut h, &node.id);
        mix_str(&mut h, &node.kind);
        mix_str(&mut h, &node.source);
        mix_str(&mut h, &node.ptr);
        mix(&mut h, node.degree as u64);
        mix(&mut h, node.calls);
        mix(&mut h, node.is_primary_chain as u64);
        if let Some(relation) = node.primary_relation.as_deref() {
            mix_str(&mut h, relation);
        } else {
            mix(&mut h, u64::MAX);
        }
        let mut relation_counts = node.relation_counts.iter().collect::<Vec<_>>();
        relation_counts.sort_unstable_by(|left, right| left.0.cmp(right.0));
        for (relation, count) in relation_counts {
            mix_str(&mut h, relation);
            mix(&mut h, *count as u64);
        }
    }
    for edge in edges {
        mix_str(&mut h, &edge.src);
        mix_str(&mut h, &edge.dst);
        mix_str(&mut h, &edge.kind);
        mix(&mut h, edge.weight.to_bits());
        mix(&mut h, edge.cross_session as u64);
        mix(&mut h, edge.cross_platform as u64);
        if let Some(value) = edge.src_sid.as_deref() {
            mix_str(&mut h, value);
        }
        if let Some(value) = edge.src_node_id.as_deref() {
            mix_str(&mut h, value);
        }
        if let Some(value) = edge.dst_sid.as_deref() {
            mix_str(&mut h, value);
        }
        if let Some(value) = edge.dst_node_id.as_deref() {
            mix_str(&mut h, value);
        }
    }
    h
}

const BARNES_HUT_THRESHOLD: usize = 180;
const OCTREE_LEAF_CAPACITY: usize = 8;
const OCTREE_MAX_DEPTH: usize = 18;
const BARNES_HUT_THETA: f32 = 0.58;
const REPULSION_CUTOFF_SQ: f32 = 0.42;
const SAME_GROUP_BOOST_SQ: f32 = 0.16;
const REPULSION_RADIUS_SQ: f32 = REPULSION_CUTOFF_SQ - 0.012;
const SAME_GROUP_BOOST_RADIUS_SQ: f32 = SAME_GROUP_BOOST_SQ - 0.012;

struct OctreeNode {
    center: [f32; 3],
    half: f32,
    count: usize,
    center_of_mass: [f32; 3],
    children: [Option<Box<OctreeNode>>; 8],
    points: Vec<usize>,
}

impl OctreeNode {
    fn new(center: [f32; 3], half: f32) -> Self {
        Self {
            center,
            half,
            count: 0,
            center_of_mass: [0.0; 3],
            children: std::array::from_fn(|_| None),
            points: Vec::with_capacity(OCTREE_LEAF_CAPACITY),
        }
    }

    fn insert(&mut self, positions: &[[f32; 3]], point_index: usize, depth: usize) {
        let point = positions[point_index];
        self.count += 1;
        let count = self.count as f32;
        for axis in 0..3 {
            self.center_of_mass[axis] += (point[axis] - self.center_of_mass[axis]) / count;
        }

        let leaf = self.children.iter().all(Option::is_none);
        if leaf && (self.points.len() < OCTREE_LEAF_CAPACITY || depth >= OCTREE_MAX_DEPTH) {
            self.points.push(point_index);
            return;
        }
        if leaf {
            let existing = std::mem::take(&mut self.points);
            for old_index in existing {
                self.insert_into_child(positions, old_index, depth);
            }
        }
        self.insert_into_child(positions, point_index, depth);
    }

    fn insert_into_child(&mut self, positions: &[[f32; 3]], point_index: usize, depth: usize) {
        let point = positions[point_index];
        let mut child_index = 0usize;
        for axis in 0..3 {
            if point[axis] >= self.center[axis] {
                child_index |= 1 << axis;
            }
        }
        let child_half = self.half * 0.5;
        let child = self.children[child_index].get_or_insert_with(|| {
            let mut center = self.center;
            for axis in 0..3 {
                center[axis] += if child_index & (1 << axis) == 0 {
                    -child_half
                } else {
                    child_half
                };
            }
            Box::new(Self::new(center, child_half))
        });
        child.insert(positions, point_index, depth + 1);
    }

    fn accumulate_repulsion(
        &self,
        query: [f32; 3],
        query_index: usize,
        same_group: bool,
        positions: &[[f32; 3]],
        force: &mut [f32; 3],
    ) {
        if self.count == 0 {
            return;
        }
        let leaf = self.children.iter().all(Option::is_none);
        if leaf {
            for &source_index in &self.points {
                if source_index == query_index {
                    continue;
                }
                let dx = query[0] - positions[source_index][0];
                let dy = query[1] - positions[source_index][1];
                let dz = query[2] - positions[source_index][2];
                let distance_sq = dx * dx + dy * dy + dz * dz + 0.012;
                if distance_sq < REPULSION_CUTOFF_SQ {
                    let boost = if same_group && distance_sq < SAME_GROUP_BOOST_SQ {
                        1.55
                    } else {
                        1.0
                    };
                    let scale = (0.0085 * boost) / distance_sq;
                    force[0] += dx * scale;
                    force[1] += dy * scale;
                    force[2] += dz * scale;
                }
            }
            return;
        }

        let dx = query[0] - self.center_of_mass[0];
        let dy = query[1] - self.center_of_mass[1];
        let dz = query[2] - self.center_of_mass[2];
        let distance_sq = dx * dx + dy * dy + dz * dz;
        let distance = distance_sq.sqrt();
        let radius = self.half * 1.732_050_8;
        let contains_query = (0..3).all(|axis| {
            query[axis] >= self.center[axis] - self.half
                && query[axis] <= self.center[axis] + self.half
        });
        if !contains_query
            && distance - radius >= REPULSION_RADIUS_SQ.sqrt()
        {
            return;
        }

        let fully_inside_cutoff = distance + radius < REPULSION_RADIUS_SQ.sqrt();
        let boost = if same_group {
            if distance + radius < SAME_GROUP_BOOST_RADIUS_SQ.sqrt() {
                Some(1.55)
            } else if distance - radius >= SAME_GROUP_BOOST_RADIUS_SQ.sqrt() {
                Some(1.0)
            } else {
                None
            }
        } else {
            Some(1.0)
        };
        if !contains_query
            && fully_inside_cutoff
            && boost.is_some()
            && distance > 1.0e-6
            && radius / distance < BARNES_HUT_THETA
        {
            let scale = (0.0085 * boost.unwrap_or(1.0) * self.count as f32)
                / (distance_sq + 0.012);
            force[0] += dx * scale;
            force[1] += dy * scale;
            force[2] += dz * scale;
            return;
        }
        for child in self.children.iter().flatten() {
            child.accumulate_repulsion(query, query_index, same_group, positions, force);
        }
    }
}

fn build_relation_octrees(
    positions: &[[f32; 3]],
    node_groups: &[usize],
) -> [Option<Box<OctreeNode>>; 5] {
    let mut min_bounds = [[f32::INFINITY; 3]; 5];
    let mut max_bounds = [[f32::NEG_INFINITY; 3]; 5];
    let mut counts = [0usize; 5];
    for (index, point) in positions.iter().enumerate() {
        let group = node_groups[index].min(4);
        counts[group] += 1;
        for axis in 0..3 {
            min_bounds[group][axis] = min_bounds[group][axis].min(point[axis]);
            max_bounds[group][axis] = max_bounds[group][axis].max(point[axis]);
        }
    }
    let mut trees: [Option<Box<OctreeNode>>; 5] = std::array::from_fn(|_| None);
    for group in 0..5 {
        if counts[group] == 0 {
            continue;
        }
        let mut center = [0.0; 3];
        let mut half = 1.0e-4_f32;
        for axis in 0..3 {
            center[axis] = (min_bounds[group][axis] + max_bounds[group][axis]) * 0.5;
            half = half.max((max_bounds[group][axis] - min_bounds[group][axis]) * 0.500_001);
        }
        trees[group] = Some(Box::new(OctreeNode::new(center, half)));
    }
    for (index, point_group) in node_groups.iter().copied().enumerate() {
        if let Some(tree) = trees[point_group.min(4)].as_mut() {
            tree.insert(positions, index, 0);
        }
    }
    trees
}

/// 确定性 3D 天文星图布局默认入口（默认走「关系星座视图」，保留旧签名以兼容单测与调用方）。
#[allow(dead_code)]
pub(crate) fn compute_starmap_layout(
    nodes: &[GraphTopologyNode],
    edges: &[GraphTopologyEdge],
) -> Vec<[f32; 3]> {
    let primary_rels = infer_node_primary_relations(nodes, edges);
    compute_starmap_layout_for_mode(
        nodes,
        edges,
        StarMapViewMode::RelationConstellation,
        &primary_rels,
    )
}

/// 双视角 3D 球面分层力导布局器：
/// - 「关系星座视图」：按 5 大关系类别划分 5 个天球星区（半径 0.42..1.28）+ 28 轮增强斥力松弛，彻底消除中心堆叠毛球；
/// - 「平台拓扑视图」：按来源平台（MoAnchor / DSH / Antigravity / Native）清晰分区舒展。
pub(crate) fn compute_starmap_layout_for_mode(
    nodes: &[GraphTopologyNode],
    edges: &[GraphTopologyEdge],
    mode: StarMapViewMode,
    primary_rels: &[StarRelationKind],
) -> Vec<[f32; 3]> {
    let n = nodes.len();
    if n == 0 {
        return Vec::new();
    }

    let mut pos: Vec<[f32; 3]> = Vec::with_capacity(n);
    let mut anchor_pos: Vec<[f32; 3]> = Vec::with_capacity(n);
    let mut target_r_bounds: Vec<(f32, f32)> = Vec::with_capacity(n);
    let mut is_true_mo: Vec<bool> = Vec::with_capacity(n);
    let mut id_to_idx: HashMap<&str, usize> = HashMap::with_capacity(n);

    // 预统计各分区节点总数与组内序号，采用均匀黄金格点铺开避免同区扎堆
    let mut group_counts = [0usize; 5];
    let mut node_group = vec![0usize; n];
    let mut node_local_idx = vec![0usize; n];

    for (i, node) in nodes.iter().enumerate() {
        id_to_idx.insert(node.id.as_str(), i);
        let class = classify_star_node(node);
        is_true_mo.push(class == StarNodeClass::MoAnchor);
        let g = match mode {
            StarMapViewMode::RelationConstellation => primary_rels
                .get(i)
                .copied()
                .unwrap_or(StarRelationKind::Adjacent)
                .index(),
            StarMapViewMode::PlatformTopology => match class {
                StarNodeClass::MoAnchor => 0,
                StarNodeClass::Dsh => 1,
                StarNodeClass::Antigravity => 2,
                StarNodeClass::NativeOther => 3,
            },
        };
        node_group[i] = g;
        node_local_idx[i] = group_counts[g];
        group_counts[g] += 1;
    }

    let golden_ratio_frac = 0.618_034_f32;
    for (i, node) in nodes.iter().enumerate() {
        let g = node_group[i];
        let local_i = node_local_idx[i];
        let g_total = group_counts[g].max(1) as f32;
        let frac = (local_i as f32 + 0.5) / g_total;
        let gold_u = (local_i as f32 * golden_ratio_frac).fract();

        let h = fnv1a_hash_str(&node.id);
        let jitter_a = ((h & 0xFFFF) as f32 / 65535.0) - 0.5;
        let jitter_b = (((h >> 16) & 0xFFFF) as f32 / 65535.0) - 0.5;
        let jitter_c = (((h >> 32) & 0xFFFF) as f32 / 65535.0) - 0.5;
        let deg_pull = (node.degree as f32 / 14.0).clamp(0.0, 1.0);

        let (theta, y_unit, base_r, r_min, r_max) = match mode {
            StarMapViewMode::RelationConstellation => {
                let rel = StarRelationKind::ALL[g];
                match rel {
                    StarRelationKind::MoAnchor => {
                        // 北天拱极核心星环：半径 0.42..0.62 均匀环形展开，彻底告别 0.22 小球毛球
                        let th = frac * TAU + jitter_a * 0.14;
                        let (r, rmin, rmax) = if is_true_mo[i] {
                            let tier = (local_i % 3) as f32 * 0.042;
                            let rr = (0.43 + tier + jitter_c.abs() * 0.032).clamp(0.42, 0.55);
                            (rr, 0.41, 0.56)
                        } else {
                            let rr = (0.57 + jitter_c.abs() * 0.05).clamp(0.56, 0.63);
                            (rr, 0.56, 0.64)
                        };
                        let y_ring = (0.20 + 0.22 * (th * 2.0 + 0.4).sin() + jitter_b * 0.16)
                            .clamp(-0.26, 0.58);
                        (th, y_ring, r, rmin, rmax)
                    }
                    StarRelationKind::SemanticBridge => {
                        // 东天扇区（0 deg ~ 90 deg，留边界缓冲 7 deg ~ 83 deg），半径 0.68..1.18
                        let th = 0.12 + frac * (PI * 0.5 - 0.24) + jitter_a * 0.08;
                        let r = (0.72 + (1.0 - deg_pull * 0.55) * 0.36 + (gold_u - 0.5) * 0.16)
                            .clamp(0.68, 1.18);
                        let y_u =
                            ((gold_u * 2.0 - 1.0) * 0.54 + jitter_b * 0.14).clamp(-0.62, 0.62);
                        (th, y_u, r, 0.66, 1.20)
                    }
                    StarRelationKind::CoEntity => {
                        // 南天扇区（90 deg ~ 180 deg），半径 0.68..1.18
                        let th = PI * 0.5 + 0.12 + frac * (PI * 0.5 - 0.24) + jitter_a * 0.08;
                        let r = (0.72 + (1.0 - deg_pull * 0.55) * 0.36 + (gold_u - 0.5) * 0.16)
                            .clamp(0.68, 1.18);
                        let y_u =
                            ((gold_u * 2.0 - 1.0) * 0.54 + jitter_b * 0.14).clamp(-0.62, 0.62);
                        (th, y_u, r, 0.66, 1.20)
                    }
                    StarRelationKind::BlockChain => {
                        // 西天扇区（180 deg ~ 270 deg），半径 0.68..1.18
                        let th = PI + 0.12 + frac * (PI * 0.5 - 0.24) + jitter_a * 0.08;
                        let r = (0.72 + (1.0 - deg_pull * 0.55) * 0.36 + (gold_u - 0.5) * 0.16)
                            .clamp(0.68, 1.18);
                        let y_u =
                            ((gold_u * 2.0 - 1.0) * 0.54 + jitter_b * 0.14).clamp(-0.62, 0.62);
                        (th, y_u, r, 0.66, 1.20)
                    }
                    StarRelationKind::Adjacent => {
                        // 外环银道带（270 deg ~ 360 deg 为主扇区，半径 0.85..1.28）
                        let span = if group_counts[g] > 36 {
                            PI * 0.62
                        } else {
                            PI * 0.5 - 0.22
                        };
                        let center_th = PI * 1.75;
                        let th = center_th + (frac - 0.5) * span + jitter_a * 0.08;
                        let r = (0.88 + gold_u * 0.36 + jitter_c * 0.05).clamp(0.85, 1.28);
                        // 优雅银道倾斜面
                        let y_u = ((frac - 0.5) * 0.52 + (gold_u - 0.5) * 0.34 + jitter_b * 0.12)
                            .clamp(-0.46, 0.46);
                        (th, y_u, r, 0.84, 1.30)
                    }
                }
            }
            StarMapViewMode::PlatformTopology => match g {
                0 => {
                    // MoAnchor 核心星环
                    let th = frac * TAU + jitter_a * 0.14;
                    let r = (0.43 + (local_i % 3) as f32 * 0.042 + jitter_c.abs() * 0.03)
                        .clamp(0.42, 0.55);
                    let y_u = (0.18 + 0.24 * (th * 2.0).sin() + jitter_b * 0.18).clamp(-0.35, 0.56);
                    (th, y_u, r, 0.41, 0.56)
                }
                1 => {
                    // DSH 东半球星团
                    let th = -PI * 0.36 + frac * (PI * 0.72) + jitter_a * 0.12;
                    let r = (0.76 + (1.0 - deg_pull * 0.5) * 0.32 + (gold_u - 0.5) * 0.14)
                        .clamp(0.70, 1.18);
                    let y_u = ((gold_u * 2.0 - 1.0) * 0.58 + jitter_b * 0.14).clamp(-0.68, 0.68);
                    (th, y_u, r, 0.68, 1.20)
                }
                2 => {
                    // Antigravity 西半球星团
                    let th = PI - PI * 0.36 + frac * (PI * 0.72) + jitter_a * 0.12;
                    let r = (0.76 + (1.0 - deg_pull * 0.5) * 0.32 + (gold_u - 0.5) * 0.14)
                        .clamp(0.70, 1.18);
                    let y_u = ((gold_u * 2.0 - 1.0) * 0.58 + jitter_b * 0.14).clamp(-0.68, 0.68);
                    (th, y_u, r, 0.68, 1.20)
                }
                _ => {
                    // Native / 其它外环星带
                    let th = frac * TAU + 0.35 + jitter_a * 0.16;
                    let r = (0.86 + gold_u * 0.36 + jitter_c * 0.05).clamp(0.84, 1.26);
                    let y_u = ((gold_u * 2.0 - 1.0) * 0.50 + jitter_b * 0.14).clamp(-0.60, 0.60);
                    (th, y_u, r, 0.82, 1.28)
                }
            },
        };

        let radial_xy = (1.0 - y_unit * y_unit).max(0.08).sqrt();
        let x = theta.cos() * radial_xy * base_r;
        let y = y_unit * base_r;
        let z = theta.sin() * radial_xy * base_r;
        pos.push([x, y, z]);
        anchor_pos.push([x, y, z]);
        target_r_bounds.push((r_min, r_max));
    }

    // 预构建力导向弹簧边（跨星区边设定较长理想距离，防止把分区拉塌回圆心）
    let edge_pairs: Vec<(usize, usize, f32, f32)> = edges
        .iter()
        .filter_map(|e| {
            let a = *id_to_idx.get(e.src.as_str())?;
            let b = *id_to_idx.get(e.dst.as_str())?;
            if a == b {
                return None;
            }
            let rk = StarRelationKind::from_str_lossy(&e.kind);
            let same_group = node_group[a] == node_group[b];
            let base_s = match rk {
                StarRelationKind::MoAnchor => 0.018,
                StarRelationKind::SemanticBridge => 0.016,
                StarRelationKind::BlockChain => 0.020,
                StarRelationKind::CoEntity => 0.015,
                StarRelationKind::Adjacent => 0.006,
            };
            let strength =
                base_s * (e.weight as f32).clamp(0.4, 2.0) * if same_group { 1.0 } else { 0.45 };
            let ideal = if same_group { 0.30 } else { 0.68 };
            Some((a, b, strength, ideal))
        })
        .collect();

    // 28 轮增强 3D 斥力 + 轻量弹簧 + 扇区软锚定松弛
    let mut disp = vec![[0.0_f32; 3]; n];
    for _iter in 0..28 {
        for d in &mut disp {
            *d = [0.0, 0.0, 0.0];
        }

        // 增强排斥力：确保同区星点与核心星环均匀疏朗、零毛球堆叠
        if n > BARNES_HUT_THRESHOLD {
            let octrees = build_relation_octrees(&pos, &node_group);
            for i in 0..n {
                for (group, tree) in octrees.iter().enumerate() {
                    if let Some(tree) = tree {
                        tree.accumulate_repulsion(
                            pos[i],
                            i,
                            node_group[i] == group,
                            &pos,
                            &mut disp[i],
                        );
                    }
                }
            }
        } else {
            for i in 0..n {
                for j in (i + 1)..n {
                    let dx = pos[i][0] - pos[j][0];
                    let dy = pos[i][1] - pos[j][1];
                    let dz = pos[i][2] - pos[j][2];
                    let d2 = dx * dx + dy * dy + dz * dz + 0.012;
                    if d2 < REPULSION_CUTOFF_SQ {
                        let boost = if node_group[i] == node_group[j] && d2 < SAME_GROUP_BOOST_SQ {
                            1.55
                        } else {
                            1.0
                        };
                        let f = (0.0085 * boost) / d2;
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
                }
            }
        }

        // 柔和弹簧引力：拉近同星座关联恒星
        for &(a, b, strength, ideal) in &edge_pairs {
            let dx = pos[b][0] - pos[a][0];
            let dy = pos[b][1] - pos[a][1];
            let dz = pos[b][2] - pos[a][2];
            let dist = (dx * dx + dy * dy + dz * dz).sqrt().max(0.001);
            let delta = (dist - ideal) * strength / dist;
            disp[a][0] += dx * delta;
            disp[a][1] += dy * delta;
            disp[a][2] += dz * delta;
            disp[b][0] -= dx * delta;
            disp[b][1] -= dy * delta;
            disp[b][2] -= dz * delta;
        }

        // 积分更新 + 扇区软锚定 + 轨道壳层限幅
        for i in 0..n {
            let step_len =
                (disp[i][0] * disp[i][0] + disp[i][1] * disp[i][1] + disp[i][2] * disp[i][2])
                    .sqrt();
            let cap = 0.065_f32;
            let scale = if step_len > cap { cap / step_len } else { 1.0 };
            pos[i][0] += disp[i][0] * scale;
            pos[i][1] += disp[i][1] * scale;
            pos[i][2] += disp[i][2] * scale;

            // 16% 柔拉向初始星座扇区锚点，保持 5 大天区边界清朗
            pos[i][0] = pos[i][0] * 0.84 + anchor_pos[i][0] * 0.16;
            pos[i][1] = pos[i][1] * 0.84 + anchor_pos[i][1] * 0.16;
            pos[i][2] = pos[i][2] * 0.84 + anchor_pos[i][2] * 0.16;

            let cur_r = (pos[i][0] * pos[i][0] + pos[i][1] * pos[i][1] + pos[i][2] * pos[i][2])
                .sqrt()
                .max(0.01);
            let (r_min, r_max) = target_r_bounds[i];
            let clamped_r = cur_r.clamp(r_min, r_max);
            if (clamped_r - cur_r).abs() > 1e-4 {
                let r_ratio = clamped_r / cur_r;
                pos[i][0] *= r_ratio;
                pos[i][1] *= r_ratio;
                pos[i][2] *= r_ratio;
            }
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

    let cam_dist = 3.45_f32;
    let persp = cam_dist / (cam_dist - z2).max(0.45);
    let base_scale = rect.width().min(rect.height()) * 0.34 * zoom.clamp(0.4, 3.0);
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

fn ensure_starmap_layout(
    star_map: &mut StarMapState,
    topo: &GraphTopologyResponse,
    fp: u64,
) {
    let needs_recompute = star_map.layout_fingerprint != fp
        || star_map.layout_positions.len() != topo.nodes.len()
        || star_map.node_primary_relations.len() != topo.nodes.len()
        || star_map.layout_mode_cached != star_map.view_mode;
    if needs_recompute {
        if star_map.layout_fingerprint != fp
            || star_map.node_primary_relations.len() != topo.nodes.len()
        {
            star_map.node_primary_relations =
                infer_node_primary_relations(&topo.nodes, &topo.edges);
        }
        star_map.layout_positions = compute_starmap_layout_for_mode(
            &topo.nodes,
            &topo.edges,
            star_map.view_mode,
            &star_map.node_primary_relations,
        );
        star_map.layout_fingerprint = fp;
        star_map.layout_mode_cached = star_map.view_mode;
    }
}

fn render_relation_filter_pill(
    ui: &mut Ui,
    kind: StarRelationKind,
    sampled_cnt: usize,
    total_cnt: usize,
    enabled: bool,
    solo_active: bool,
) -> Response {
    let tp = active_palette();
    let col = kind.color();
    let label_txt = format!("{} {}", kind.label_zh(), sampled_cnt);
    let galley = ui.painter().layout_no_wrap(
        label_txt,
        FontId::proportional(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)),
        if enabled {
            tp.text_primary
        } else {
            tp.text_muted
        },
    );
    let desired = vec2(galley.size().x + 26.0, 24.0);
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let cr = CornerRadius::same(12);
        let fill = if enabled {
            let mix = if solo_active {
                0.24
            } else if resp.hovered() {
                0.19
            } else {
                0.13
            };
            palette::mix_color(tp.bg_input, col, mix, 232)
        } else if resp.hovered() {
            palette::with_alpha(tp.bg_input, 190)
        } else {
            palette::with_alpha(tp.bg_input, 128)
        };
        let stroke_col = if enabled {
            palette::with_alpha(
                col,
                if solo_active {
                    220
                } else if resp.hovered() {
                    195
                } else {
                    145
                },
            )
        } else {
            palette::with_alpha(tp.border_glass, 95)
        };
        p.rect_filled(rect, cr, fill);
        p.rect_stroke(
            rect,
            cr,
            Stroke::new(if solo_active { 1.35_f32 } else { 1.0_f32 }, stroke_col),
            StrokeKind::Inside,
        );

        let dot_c = pos2(rect.left() + 11.0, rect.center().y);
        if enabled {
            p.circle_filled(dot_c, 5.0, palette::with_alpha(col, 46));
            p.circle_filled(dot_c, 3.2, col);
            p.circle_filled(
                dot_c,
                1.1,
                palette::with_alpha(Color32::WHITE, if tp.is_light { 160 } else { 220 }),
            );
        } else {
            p.circle_stroke(
                dot_c,
                3.0,
                Stroke::new(1.0_f32, palette::with_alpha(col, 110)),
            );
        }

        let txt_pos = pos2(rect.left() + 20.0, rect.center().y - galley.size().y * 0.5);
        p.galley(
            txt_pos,
            galley,
            if enabled {
                tp.text_primary
            } else {
                tp.text_muted
            },
        );
    }

    resp.on_hover_text(format!(
        "{} ({})\n当前采样 {} 条 · 全库 {} 条\n单击开关该关系星群 · 双击独奏该星区",
        kind.sector_title(),
        kind.key(),
        sampled_cnt,
        total_cnt.max(sampled_cnt)
    ))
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
                if n.label.to_lowercase().contains(&search_needle)
                    || n.id.to_lowercase().contains(&search_needle)
                    || n.ptr.to_lowercase().contains(&search_needle)
                    || n.source.to_lowercase().contains(&search_needle)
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
                    let (idx, nid, ptr) = &search_matches[pick];
                    state.star_map.selected_node_id = Some(nid.clone());
                    focus_node_idx = Some(*idx);
                    if !ptr.trim().is_empty() {
                        ptr_to_open = Some(ptr.clone());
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
                let node = topo.nodes[idx].clone();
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
            && (node.label.to_lowercase().contains(&search_needle)
                || node.id.to_lowercase().contains(&search_needle)
                || node.ptr.to_lowercase().contains(&search_needle)
                || node.source.to_lowercase().contains(&search_needle))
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
        .filter(|st| node_vis_fade[st.index] > 0.15)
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

        let pa = projected[ia];
        let pb = projected[ib];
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
    draw_order.sort_by(|&a, &b| projected[a].depth_z.total_cmp(&projected[b].depth_z));

    let mut label_candidates: Vec<(i32, usize, Pos2, f32, String, Color32, f32, u8, bool)> =
        Vec::with_capacity(48);

    for idx in draw_order {
        let vis_fade = node_vis_fade[idx];
        if vis_fade <= 0.03 {
            continue;
        }
        let st = projected[idx];
        let node = &topo.nodes[idx];
        let class = node_classes[idx];
        let mag = magnitudes[idx];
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
        if let Some(node) = topo.nodes.get(hit_i) {
            let anchor = projected[hit_i].screen;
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
    let live_count = state
        .ledger_stats
        .as_ref()
        .map(|s| s.live_count)
        .unwrap_or(0);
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

    themed_glass_card(
        ui,
        Some(crate::theme::active_palette().accent_highlight),
        |ui| {
            ui.horizontal_wrapped(|ui| {
                render_icon_disc(
                    ui,
                    IconKind::InkLedger,
                    crate::theme::active_palette().accent_highlight,
                    30.0,
                    elapsed,
                );
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.horizontal(|ui| {
                        render_chip_badge(
                            ui,
                            "SQLite · mo_ledger 权威真源",
                            crate::theme::active_palette().accent_highlight,
                        );
                        render_chip_badge(ui, &format!("{total_count} 条"), tp.text_primary);
                        render_chip_badge(
                            ui,
                            &format!("本机实时 {live_count}"),
                            crate::theme::active_palette().semantic_ok,
                        );
                        render_chip_badge(
                            ui,
                            &format!("历史导入 {imported_count}"),
                            tp.accent_secondary,
                        );
                        if readonly {
                            render_chip_badge(
                                ui,
                                "只读守护",
                                crate::theme::active_palette().semantic_warn,
                            );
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
                    ui.label(RichText::new(span_txt).size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)).color(tp.text_muted));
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
        },
    );

    if state.ledger_form_open {
        ui.add_space(8.0);
        render_ledger_append_form(ui, api, state, elapsed);
    }

    if let Some(err) = state.ledger_error.as_deref() {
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
                        RichText::new(format!("《墨》账本读取失败: {err}"))
                            .size(12.5)
                            .color(crate::theme::active_palette().semantic_err),
                    );
                });
            },
        );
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
            ui.label(RichText::new("记录类型:").size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)).color(tp.text_muted));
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
                    .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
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
                    .fill(palette::mix_color(
                        tp.bg_input,
                        crate::theme::active_palette().semantic_ok,
                        0.14,
                        220,
                    ))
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
                    .fill(palette::mix_color(
                        tp.bg_input,
                        crate::theme::active_palette().semantic_warn,
                        0.14,
                        225,
                    ))
                    .stroke(Stroke::new(
                        1.0_f32,
                        palette::with_alpha(crate::theme::active_palette().semantic_warn, 165),
                    ))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            render_inline_icon(
                                ui,
                                IconKind::Warn,
                                14.0,
                                crate::theme::active_palette().semantic_warn,
                                elapsed,
                            );
                            render_chip_badge(
                                ui,
                                code,
                                crate::theme::active_palette().semantic_err,
                            );
                            ui.label(
                                RichText::new(msg)
                                    .size(12.5)
                                    .color(crate::theme::active_palette().semantic_warn),
                            );
                        });
                    });
            }
        } else if let Some(err) = state.ledger_append_error.as_deref() {
            ui.add_space(6.0);
            ui.label(
                RichText::new(err)
                    .size(12.5)
                    .color(crate::theme::active_palette().semantic_err),
            );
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
                            ui.label(RichText::new(t).size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)).color(tp.text_muted));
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
                                        .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                                        .color(tp.accent_secondary),
                                );
                            }
                            if let Some(feel) = item.feel.as_deref().filter(|s| !s.is_empty()) {
                                ui.label(
                                    RichText::new(format!("感受: {feel}"))
                                        .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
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
    themed_glass_card(
        ui,
        Some(crate::theme::active_palette().accent_highlight),
        |ui| {
            ui.horizontal(|ui| {
                render_inline_icon(
                    ui,
                    IconKind::SearchEcho,
                    15.0,
                    crate::theme::active_palette().accent_highlight,
                    elapsed,
                );
                ui.label(crate::ui_kit::bold_text(
                    "双向门牌溯源详情",
                    14.0,
                    tp.text_primary,
                ));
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
                ui.label(
                    RichText::new(err)
                        .size(12.5)
                        .color(crate::theme::active_palette().semantic_err),
                );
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
                            if tr.traced {
                                "溯源命中"
                            } else {
                                "未直接回取"
                            },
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
                                .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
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
                                palette::with_alpha(
                                    crate::theme::active_palette().accent_highlight,
                                    130,
                                ),
                            ))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::same(12))
                            .show(ui, |ui| {
                                ui.label(crate::ui_kit::bold_text(
                                    "溯源一手原文",
                                    crate::theme::scaled_px(crate::theme::type_scale::CAPTION),
                                    crate::theme::active_palette().accent_highlight,
                                ));
                                ui.add_space(4.0);
                                ui.label(RichText::new(txt).size(12.5).color(tp.text_primary));
                            });
                    } else {
                        let msg = tr
                            .reason
                            .as_deref()
                            .or(tr.error.as_deref())
                            .unwrap_or("未能直接回取原文内容");
                        ui.label(
                            RichText::new(msg)
                                .size(12.5)
                                .color(crate::theme::active_palette().semantic_warn),
                        );
                    }

                    if !tr.context_before.is_empty() || !tr.context_after.is_empty() {
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new(format!(
                                "附带上下文: 前 {} 条 / 后 {} 条",
                                tr.context_before.len(),
                                tr.context_after.len()
                            ))
                            .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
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
                                    .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                                    .color(tp.text_secondary),
                                );
                            }
                        }
                    }
                });
        },
    );
}

#[cfg(test)]
mod performance_algorithm_tests {
    use super::*;

    #[test]
    fn topology_fingerprint_changes_for_edge_endpoint_type_and_weight_updates() {
        let nodes = vec![
            GraphTopologyNode { id: "a".into(), kind: "summary".into(), ..Default::default() },
            GraphTopologyNode { id: "b".into(), kind: "summary".into(), ..Default::default() },
        ];
        let base_edge = GraphTopologyEdge {
            src: "a".into(),
            dst: "b".into(),
            kind: "adjacent".into(),
            weight: 0.5,
            ..Default::default()
        };
        let base = topology_fingerprint(&nodes, std::slice::from_ref(&base_edge));
        for changed in [
            GraphTopologyEdge { src: "b".into(), ..base_edge.clone() },
            GraphTopologyEdge { dst: "a".into(), ..base_edge.clone() },
            GraphTopologyEdge { kind: "co_entity".into(), ..base_edge.clone() },
            GraphTopologyEdge { weight: 0.75, ..base_edge.clone() },
        ] {
            assert_ne!(base, topology_fingerprint(&nodes, &[changed]));
        }
    }

    #[test]
    fn barnes_hut_large_graph_layout_is_deterministic_and_finite() {
        let nodes = (0..240)
            .map(|index| GraphTopologyNode {
                id: format!("node-{index:03}"),
                kind: if index % 2 == 0 { "summary" } else { "memory" }.into(),
                source: if index % 3 == 0 { "moanchor" } else { "native" }.into(),
                degree: index % 19,
                ..Default::default()
            })
            .collect::<Vec<_>>();
        let edges = (0..120)
            .map(|index| GraphTopologyEdge {
                src: format!("node-{index:03}"),
                dst: format!("node-{:03}", (index + 17) % nodes.len()),
                kind: if index % 2 == 0 { "semantic_bridge" } else { "adjacent" }.into(),
                weight: (index % 7) as f64 * 0.2 + 0.1,
                ..Default::default()
            })
            .collect::<Vec<_>>();
        let primary = infer_node_primary_relations(&nodes, &edges);
        let first = compute_starmap_layout_for_mode(
            &nodes,
            &edges,
            StarMapViewMode::RelationConstellation,
            &primary,
        );
        let second = compute_starmap_layout_for_mode(
            &nodes,
            &edges,
            StarMapViewMode::RelationConstellation,
            &primary,
        );
        assert_eq!(first, second);
        assert!(first.iter().flatten().all(|value| value.is_finite()));
    }
}
