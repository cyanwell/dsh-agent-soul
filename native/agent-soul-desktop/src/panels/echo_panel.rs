use super::echo_doctor_panel::{render_echo_diary_subtab, render_echo_doctor_subtab};
use super::echo_hmm_panel::{render_echo_hmm_subtab, render_echo_index_sync_subtab};
use super::echo_v3_observatory::render_echo_v3_observatory_subtab;
use super::{
    non_empty_opt, EchoSubTab, JouskaMemoryAxis, PanelsState,
};
use crate::api::ApiHub;
use crate::theme::{active_palette, palette};
use crate::ui_kit::{action_pill_button, IconKind};
use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, FontId, Frame, Layout, Margin, Rect,
    Response, ScrollArea, Sense, Stroke, Ui,
};

#[path = "echo_panel/jouska_views.rs"]
mod jouska_views;
#[path = "echo_panel/ledger_subtab.rs"]
mod ledger_subtab;
#[path = "echo_panel/search_subtab.rs"]
mod search_subtab;
#[path = "echo_panel/starmap_layout.rs"]
mod starmap_layout;
#[path = "echo_panel/starmap_view.rs"]
mod starmap_view;
#[path = "echo_panel/v452_lenses.rs"]
mod v452_lenses;

use jouska_views::{
    render_jouska_handoff_view, render_jouska_health_view, render_jouska_round_recall_view,
    render_jouska_topics_view,
};
use ledger_subtab::render_echo_ledger_subtab;
use search_subtab::render_echo_search_subtab;
use starmap_view::render_echo_starmap_subtab;

#[cfg(test)]
pub(crate) use starmap_layout::{
    classify_star_node, compute_starmap_layout, compute_starmap_layout_for_mode,
    contains_case_insensitive, hit_test_projected_stars, infer_node_primary_relations,
    project_star_3d, ProjectedStar, StarNodeClass,
};
pub(crate) use starmap_layout::topology_fingerprint;
#[cfg(test)]
use jouska_views::extract_topic_card_views;
#[cfg(test)]
use crate::models::{GraphTopologyEdge, GraphTopologyNode};
#[cfg(test)]
use crate::panels::StarMapViewMode;
#[cfg(test)]
pub(in crate::panels) use v452_lenses::extract_jouska_round_receipt;
#[cfg(test)]
use v452_lenses::{
    extract_echo_pulse_atlas_lens, extract_huanqi_epoch_handoff,
    reconcile_compaction_epoch_handoff, ECHO_PULSE_MAX_QUADRANT_SLOTS,
    ECHO_PULSE_MAX_VISIBLE_NODES,
};

// ════════════════════════════════════════════════════════════════════════════
// ② ECHO · 3D 记忆星图 · 《墨》SQLite · HMM 记忆中枢 (`ECHO`)
// （注：HMM / 索引同步位于 echo_hmm_panel.rs；15项体检与四域存储 / 日记位于 echo_doctor_panel.rs）
// ════════════════════════════════════════════════════════════════════════════

pub fn render_echo_panel(ui: &mut Ui, api: &ApiHub, state: &mut PanelsState, elapsed: f32) {
    let tp = active_palette();

    // 若外部（例如聊天点击门牌、Tide R2 星轨或 main.rs 快捷路由）直接切换了 echo_sub_tab，
    // 自动切入对应 ECHO 引擎子视图，保持 100% 路由兼容。
    if state.echo_sub_tab != state.echo_last_seen_sub_tab {
        state.echo_jouska_active = None;
        state.echo_last_seen_sub_tab = state.echo_sub_tab;
    }

    let (header_icon, header_accent) = match state.echo_jouska_active {
        Some(axis) => (IconKind::Layers, axis.accent()),
        None => (state.echo_sub_tab.icon(), state.echo_sub_tab.accent()),
    };

    crate::ui_kit::compact_toolbar_header(
        ui,
        &tp,
        header_icon,
        "ECHO 记忆",
        &[],
        header_accent,
        elapsed,
        |ui| {
            if action_pill_button(
                ui,
                Some(IconKind::RefreshSync),
                "同步当前页",
                header_accent,
                false,
                elapsed,
            )
            .clicked()
            {
                if let Some(axis) = state.echo_jouska_active {
                    refresh_jouska_axis(api, state, axis);
                } else {
                    refresh_echo_subtab(api, state, state.echo_sub_tab);
                }
            }
        },
    );
    super::render_tide_r2_page_marker(ui, "02", "MEMORY ARCHIVE   /   ECHO");
    ui.add_space(6.0);

    let in_tide_arc_shell = ui
        .ctx()
        .data(|d| d.get_temp::<bool>(egui::Id::new("tide_arc_memory_shell_active")))
        .unwrap_or(false);
    let wide = !in_tide_arc_shell && ui.available_width() >= 860.0;
    if wide {
        let avail_h = ui.available_height().max(260.0);
        ui.horizontal_top(|ui| {
            // 真 L1 液态玻璃底板（低透明 hairline + 顶部柔和菲涅耳边；Focus/低功耗/纸面自动回退净底）
            let bg_slot = ui.painter().add(egui::Shape::Noop);
            let rail_resp = Frame::NONE
                .inner_margin(Margin::symmetric(8, 10))
                .show(ui, |rail_ui| {
                    rail_ui.allocate_ui_with_layout(
                        vec2(180.0, (avail_h - 20.0).max(240.0)),
                        Layout::top_down(Align::Min),
                        |rail| {
                            render_echo_rail(rail, api, state);
                        },
                    );
                });
            let rr = rail_resp.response.rect;
            let hover_pos = ui
                .ctx()
                .input(|i| i.pointer.hover_pos())
                .filter(|&m| rr.expand(48.0).contains(m));
            let rail_style = crate::ui_kit::l1_glass_rail_style(&tp, hover_pos);
            crate::soul_gfx::paint_sdf_surface_into_slot(ui.painter(), bg_slot, rr, &rail_style);
            if rail_style.blur_layer != crate::soul_gfx::BlurSourceLayer::None {
                crate::ui_kit::paint_fresnel_top_edge(ui.painter(), rr, 6.0, &tp);
            }
            ui.painter().line_segment(
                [pos2(rr.right(), rr.top() + 6.0), pos2(rr.right(), rr.bottom() - 6.0)],
                Stroke::new(0.8_f32, palette::with_alpha(tp.hairline, 110)),
            );
            ui.add_space(12.0);
            let body_width = ui.available_width().max(1.0);
            ui.allocate_ui_with_layout(
                vec2(body_width, avail_h),
                Layout::top_down(Align::Min),
                |body| render_echo_active_view(body, api, state, elapsed),
            );
        });
    } else {
        render_echo_narrow_navigation(ui, api, state);
        ui.add_space(8.0);
        render_echo_active_view(ui, api, state, elapsed);
    }
}

fn refresh_jouska_axis(api: &ApiHub, state: &mut PanelsState, axis: JouskaMemoryAxis) {
    match axis {
        JouskaMemoryAxis::RoundRecall => {
            api.fetch_echo_last_turn_receipt();
            state.echo_v3.loaded = true;
            state.echo_v3.loading = true;
            api.fetch_echo_v3_observatory();
            api.fetch_hmm_state(None);
        }
        JouskaMemoryAxis::Topics => {
            api.fetch_echo_topic_card(None);
            state.ledger_loading = true;
            api.fetch_ledger_stats();
            api.fetch_ledger_list(50, None, None);
        }
        JouskaMemoryAxis::Handoff => {
            api.fetch_echo_last_turn_receipt();
            api.fetch_echo_topic_card(None);
            api.fetch_ledger_stats();
            api.fetch_ledger_list(30, None, None);
            api.fetch_echo_authority();
            api.fetch_echo_doctor(false);
        }
        JouskaMemoryAxis::Health => {
            api.fetch_ledger_stats();
            api.fetch_echo_authority();
            api.fetch_echo_live();
            api.fetch_index_status();
            api.fetch_echo_sentinel(false);
            api.fetch_storage_health();
            api.fetch_echo_v3_observatory();
        }
    }
}

fn refresh_echo_subtab(api: &ApiHub, state: &mut PanelsState, tab: EchoSubTab) {
    match tab {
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

fn render_echo_narrow_navigation(ui: &mut Ui, api: &ApiHub, state: &mut PanelsState) {
    let tp = active_palette();
    let font_px = crate::theme::scaled_px(crate::theme::type_scale::CAPTION);
    ScrollArea::horizontal()
        .id_salt("echo_subtab_blade_strip")
        .show(ui, |nav| {
            nav.horizontal(|nav| {
                nav.spacing_mut().item_spacing.x = 4.0;
                for axis in JouskaMemoryAxis::ALL {
                    let active = state.echo_jouska_active == Some(axis);
                    if paint_echo_blade_tab(nav, axis.label_zh(), active, axis.accent(), font_px)
                        .clicked()
                    {
                        state.echo_jouska_active = Some(axis);
                        refresh_jouska_axis(api, state, axis);
                    }
                }
                let (sep, _) = nav.allocate_exact_size(vec2(10.0, 28.0), Sense::hover());
                nav.painter().line_segment(
                    [pos2(sep.center().x, sep.top() + 6.0), pos2(sep.center().x, sep.bottom() - 6.0)],
                    Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 160)),
                );
                for tab in EchoSubTab::ALL {
                    let active = state.echo_jouska_active.is_none() && state.echo_sub_tab == tab;
                    if paint_echo_blade_tab(nav, tab.label_zh(), active, tab.accent(), font_px)
                        .clicked()
                    {
                        activate_echo_subtab(api, state, tab);
                    }
                }
            });
        });
}

fn paint_echo_blade_tab(
    ui: &mut Ui,
    label: &str,
    active: bool,
    accent: Color32,
    font_px: f32,
) -> Response {
    let tp = active_palette();
    let font = FontId::proportional(font_px);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font.clone(), tp.text_primary);
    let width = (galley.size().x + 20.0).max(54.0);
    let (rect, response) = ui.allocate_exact_size(vec2(width, 29.0), Sense::click());
    if ui.is_rect_visible(rect) {
        if response.hovered() || active {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(3),
                palette::with_alpha(accent, if active { 20 } else { 10 }),
            );
        }
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            font,
            if active {
                tp.text_primary
            } else {
                tp.text_secondary
            },
        );
        if active {
            ui.painter().rect_filled(
                Rect::from_min_size(
                    pos2(rect.left() + 5.0, rect.bottom() - 2.0),
                    vec2((rect.width() - 10.0).max(8.0), 2.0),
                ),
                CornerRadius::ZERO,
                accent,
            );
        }
    }
    response
}

fn render_echo_active_view(ui: &mut Ui, api: &ApiHub, state: &mut PanelsState, elapsed: f32) {
    if let Some(axis) = state.echo_jouska_active {
        match axis {
            JouskaMemoryAxis::RoundRecall => {
                render_jouska_round_recall_view(ui, api, state, elapsed);
            }
            JouskaMemoryAxis::Topics => {
                render_jouska_topics_view(ui, api, state, elapsed);
            }
            JouskaMemoryAxis::Handoff => {
                render_jouska_handoff_view(ui, api, state, elapsed);
            }
            JouskaMemoryAxis::Health => {
                render_jouska_health_view(ui, api, state, elapsed);
            }
        }
        return;
    }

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
    let tp = active_palette();
    let blade_slot = ui.painter().add(egui::Shape::Noop);
    let mut active_blade: Option<(Rect, Color32)> = None;

    ui.label(crate::ui_kit::bold_text(
        "织我 · 记忆主轴",
        crate::theme::scaled_px(crate::theme::type_scale::CAPTION),
        tp.text_secondary,
    ));
    ui.add_space(4.0);
    for axis in JouskaMemoryAxis::ALL {
        let active = state.echo_jouska_active == Some(axis);
        let resp = render_echo_rail_button(ui, axis.label_zh(), active, axis.accent());
        if active {
            active_blade = Some((resp.rect, axis.accent()));
        }
        if resp.clicked() {
            state.echo_jouska_active = Some(axis);
            refresh_jouska_axis(api, state, axis);
        }
    }

    ui.add_space(10.0);
    ui.label(crate::ui_kit::bold_text(
        "核心检索",
        crate::theme::scaled_px(crate::theme::type_scale::CAPTION),
        tp.text_secondary,
    ));
    ui.add_space(4.0);
    for tab in [
        EchoSubTab::Search,
        EchoSubTab::StarMap,
        EchoSubTab::Ledger,
        EchoSubTab::Hmm,
    ] {
        let active = state.echo_jouska_active.is_none() && state.echo_sub_tab == tab;
        let resp = render_echo_rail_button(ui, tab.label_zh(), active, tab.accent());
        if active {
            active_blade = Some((resp.rect, tab.accent()));
        }
        if resp.clicked() {
            activate_echo_subtab(api, state, tab);
        }
    }

    ui.add_space(10.0);
    ui.label(crate::ui_kit::bold_text(
        "引擎治理",
        crate::theme::scaled_px(crate::theme::type_scale::CAPTION),
        tp.text_secondary,
    ));
    ui.add_space(4.0);
    for tab in [
        EchoSubTab::IndexSync,
        EchoSubTab::Doctor,
        EchoSubTab::Observatory,
        EchoSubTab::Diary,
    ] {
        let active = state.echo_jouska_active.is_none() && state.echo_sub_tab == tab;
        let resp = render_echo_rail_button(ui, tab.label_zh(), active, tab.accent());
        if active {
            active_blade = Some((resp.rect, tab.accent()));
        }
        if resp.clicked() {
            activate_echo_subtab(api, state, tab);
        }
    }

    if let Some((target_rect, accent)) = active_blade {
        let shapes = crate::ui_kit::build_sliding_vertical_blade_shapes(
            ui,
            egui::Id::new("echo_left_rail_sliding_blade"),
            target_rect,
            accent,
        );
        ui.painter().set(blade_slot, egui::Shape::Vec(shapes));
    }
}

fn render_echo_rail_button(ui: &mut Ui, label: &str, active: bool, accent: Color32) -> Response {
    let tp = active_palette();
    let (rect, response) = ui.allocate_exact_size(vec2(176.0, 30.0), Sense::click());
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if ui.is_rect_visible(rect) {
        if response.hovered() && !active {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(4),
                palette::with_alpha(accent, 11),
            );
        }
        ui.painter().text(
            rect.left_center() + vec2(12.0, 0.0),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)),
            if active {
                tp.text_primary
            } else {
                tp.text_secondary
            },
        );
        if response.has_focus() {
            crate::ui_kit::paint_focus_ring(ui.painter(), rect, 4.0, &tp);
        }
    }
    response
}

fn activate_echo_subtab(api: &ApiHub, state: &mut PanelsState, tab: EchoSubTab) {
    state.echo_jouska_active = None;
    state.echo_sub_tab = tab;
    state.echo_last_seen_sub_tab = tab;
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

#[cfg(test)]
#[path = "echo_panel/tests.rs"]
mod performance_algorithm_tests;
