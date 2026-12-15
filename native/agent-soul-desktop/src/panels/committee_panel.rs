use super::{
    paint_canvas_tech_grid, render_chip_badge, render_empty_glass_notice, render_inline_icon,
    render_kpi_glass_tile, render_panel_header, render_section_title, themed_glass_card,
    truncate_chars, CommitteeSubTab, PanelsState,
};
use crate::api::ApiHub;
use crate::models::{CommitteeGraphResponse, CommitteeSummary};
use crate::theme::{active_palette, palette};
use crate::ui_kit::{
    action_pill_button, nav_pill_button, paint_pill_tray_into_slot, status_beacon, IconKind,
};
use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, FontId, Frame, Layout, Margin, Rect,
    RichText, ScrollArea, Sense, Shape, Stroke, StrokeKind, Ui,
};
use std::collections::{HashMap, HashSet};

pub(crate) const COMMITTEE_MAIN_STATES: [&str; 14] = [
    "OPEN",
    "DELIBERATING",
    "TALLYING",
    "DISCUSSING",
    "FINAL_VOTING",
    "AWAITING_USER",
    "DECIDED",
    "DAG_READY",
    "EXECUTING",
    "AUDITING",
    "ESCALATED",
    "ACCEPTANCE",
    "DONE",
    "CLOSED",
];

pub(crate) fn phase_label_zh(phase: &str) -> &'static str {
    match phase {
        "OPEN" => "立项",
        "DELIBERATING" => "盲审",
        "TALLYING" => "计票",
        "DISCUSSING" => "讨论",
        "FINAL_VOTING" => "终投",
        "AWAITING_USER" => "待拍板",
        "DECIDED" => "已定案",
        "DAG_READY" => "DAG就绪",
        "EXECUTING" => "执行中",
        "AUDITING" => "取证审计",
        "ESCALATED" => "升级阻塞",
        "ACCEPTANCE" => "集体验收",
        "DONE" => "待确认",
        "CLOSED" => "已结案",
        _ => "未知",
    }
}

pub(crate) fn phase_accent(phase: &str) -> Color32 {
    match phase {
        "DONE" | "CLOSED" | "DECIDED" => crate::theme::active_palette().semantic_ok,
        "EXECUTING" | "DELIBERATING" | "DISCUSSING" | "FINAL_VOTING" => {
            crate::theme::active_palette().semantic_info
        }
        "AWAITING_USER" | "AUDITING" | "ACCEPTANCE" | "DAG_READY" => {
            crate::theme::active_palette().semantic_warn
        }
        "ESCALATED" => crate::theme::active_palette().semantic_err,
        _ => crate::theme::active_palette().accent_secondary,
    }
}

fn short_time(iso: &str) -> String {
    let s = iso.trim();
    if s.len() >= 16 {
        s[5..16].replace('T', " ")
    } else if s.is_empty() {
        "-".to_string()
    } else {
        s.to_string()
    }
}

/// 纯函数：计算 14 态双行矩阵在画布上的居中节点矩形列表（便于测试与无头渲染）
pub(crate) fn compute_state_machine_rects(canvas: Rect) -> Vec<(&'static str, Rect)> {
    let cols = 7usize;
    let rows = 2usize;
    let pad_x = 14.0_f32;
    let pad_y = 18.0_f32;
    let gap_x = 12.0_f32;
    let gap_y = 26.0_f32;
    let usable_w = (canvas.width() - pad_x * 2.0 - gap_x * (cols - 1) as f32).max(280.0);
    let usable_h = (canvas.height() - pad_y * 2.0 - gap_y * (rows - 1) as f32).max(80.0);
    let cell_w = usable_w / cols as f32;
    let cell_h = (usable_h / rows as f32).clamp(36.0, 56.0);

    let mut out = Vec::with_capacity(14);
    for (idx, st) in COMMITTEE_MAIN_STATES.iter().enumerate() {
        let row = idx / cols;
        let col = if row == 0 {
            idx % cols
        } else {
            cols - 1 - (idx % cols)
        };
        let x = canvas.left() + pad_x + col as f32 * (cell_w + gap_x);
        let y = canvas.top() + pad_y + row as f32 * (cell_h + gap_y);
        out.push((*st, Rect::from_min_size(pos2(x, y), vec2(cell_w, cell_h))));
    }
    out
}

pub fn render_committee_panel(ui: &mut Ui, api: &ApiHub, state: &mut PanelsState, elapsed: f32) {
    let tp = active_palette();

    if !state.committee_loaded {
        state.committee_loaded = true;
        api.fetch_committee_overview();
        api.fetch_swarm_overview();
    }

    render_panel_header(
        ui,
        IconKind::CommitteeGroup,
        "智能体委员会与 Swarm 多路并发监控台",
        "14 态动态矢量状态机 / Commit-Reveal 密封脱敏 / DAG 写域互斥锁 / 0-Token 程序取证",
        crate::theme::active_palette().seal_red,
        elapsed,
        |ui| {
            if action_pill_button(
                ui,
                Some(IconKind::RefreshSync),
                "刷新监控",
                tp.accent_secondary,
                false,
                elapsed,
            )
            .clicked()
            {
                api.fetch_committee_overview();
                api.fetch_swarm_overview();
                if let Some(cid) = state.committee_selected_id.clone() {
                    api.fetch_committee_graph(cid);
                }
            }
            if action_pill_button(
                ui,
                Some(IconKind::Play),
                if state.committee_auto_refresh {
                    "自动刷新: 开"
                } else {
                    "自动刷新: 关"
                },
                crate::theme::active_palette().semantic_ok,
                state.committee_auto_refresh,
                elapsed,
            )
            .clicked()
            {
                state.committee_auto_refresh = !state.committee_auto_refresh;
            }
            if action_pill_button(
                ui,
                Some(IconKind::Galaxy),
                "打开 Web 监控",
                tp.accent_primary,
                false,
                elapsed,
            )
            .clicked()
            {
                state.pending_open_url = Some("/committee".to_string());
            }
        },
    );
    ui.add_space(10.0);

    if let Some(err) = state.committee_error.as_deref() {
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
                        RichText::new(format!("委员会接口异常: {err}"))
                            .size(12.5)
                            .color(crate::theme::active_palette().semantic_err),
                    );
                });
            },
        );
        ui.add_space(8.0);
    }

    // 顶部 KPI + 4 宿主在线灯
    let (cm_total, active_cm, sw_total, sw_working, open_att) = {
        let cm_t = state
            .committee_overview
            .as_ref()
            .map(|o| o.committees.len())
            .unwrap_or(0);
        let cm_act = state
            .committee_overview
            .as_ref()
            .map(|o| {
                o.committees
                    .iter()
                    .filter(|c| c.phase != "CLOSED" && c.phase != "DONE")
                    .count()
            })
            .unwrap_or(0);
        let sw_t = state
            .swarm_overview
            .as_ref()
            .map(|s| s.swarms.len())
            .unwrap_or(0);
        let sw_w: usize = state
            .swarm_overview
            .as_ref()
            .map(|s| s.swarms.iter().map(|x| x.working_count).sum())
            .unwrap_or(0);
        let att: usize = state
            .swarm_overview
            .as_ref()
            .map(|s| s.swarms.iter().map(|x| x.open_attentions).sum())
            .unwrap_or(0);
        (cm_t, cm_act, sw_t, sw_w, att)
    };

    let kpi_wide = ui.available_width() >= 760.0;
    if kpi_wide {
        ui.columns(4, |cols| {
            render_kpi_glass_tile(
                &mut cols[0],
                IconKind::CommitteeGroup,
                "委员会总数",
                &format!("{cm_total}"),
                &format!("运行中 {active_cm} 场"),
                crate::theme::active_palette().seal_red,
                elapsed,
            );
            render_kpi_glass_tile(
                &mut cols[1],
                IconKind::FederationMesh,
                "Swarm 并发板",
                &format!("{sw_total}"),
                &format!("当前 working {sw_working} 席"),
                crate::theme::active_palette().semantic_ok,
                elapsed,
            );
            render_kpi_glass_tile(
                &mut cols[2],
                IconKind::DualCoreShield,
                "行为监督告警",
                &format!("{open_att}"),
                if open_att > 0 {
                    "存在待处理 attention"
                } else {
                    "全部会话运行平稳"
                },
                if open_att > 0 {
                    crate::theme::active_palette().semantic_warn
                } else {
                    crate::theme::active_palette().accent_highlight
                },
                elapsed,
            );
            render_committee_hosts_card(&mut cols[3], state, elapsed);
        });
    } else {
        ui.columns(2, |cols| {
            render_kpi_glass_tile(
                &mut cols[0],
                IconKind::CommitteeGroup,
                "委员会总数",
                &format!("{cm_total}"),
                &format!("运行中 {active_cm} 场"),
                crate::theme::active_palette().seal_red,
                elapsed,
            );
            render_kpi_glass_tile(
                &mut cols[1],
                IconKind::FederationMesh,
                "Swarm 并发板",
                &format!("{sw_total}"),
                &format!("当前 working {sw_working} 席"),
                crate::theme::active_palette().semantic_ok,
                elapsed,
            );
        });
        ui.add_space(6.0);
        ui.columns(2, |cols| {
            render_kpi_glass_tile(
                &mut cols[0],
                IconKind::DualCoreShield,
                "行为监督告警",
                &format!("{open_att}"),
                if open_att > 0 {
                    "存在待处理 attention"
                } else {
                    "全部会话运行平稳"
                },
                if open_att > 0 {
                    crate::theme::active_palette().semantic_warn
                } else {
                    crate::theme::active_palette().accent_highlight
                },
                elapsed,
            );
            render_committee_hosts_card(&mut cols[1], state, elapsed);
        });
    }

    ui.add_space(10.0);

    // 主体布局：>= 760px 左右双栏，< 760px 单列垂直堆叠并包裹垂直滚动，消灭截断与滚不到底
    let total_w = ui.available_width();
    let summaries: Vec<CommitteeSummary> = state
        .committee_overview
        .as_ref()
        .map(|o| o.committees.clone())
        .unwrap_or_default();

    // 自动选中首个委员会并拉取 /graph
    if state.committee_selected_id.is_none() {
        if let Some(first) = summaries.first() {
            state.committee_selected_id = Some(first.committee_id.clone());
            api.fetch_committee_graph(first.committee_id.clone());
        }
    }

    let mut select_cid: Option<String> = None;

    if total_w >= 760.0 {
        let gap = 14.0_f32;
        let left_w = ((total_w - gap) * 0.30)
            .clamp(220.0, 340.0)
            .min((total_w - gap - 320.0).max(220.0));
        let right_w = (total_w - left_w - gap).max(320.0);
        let avail_h = ui.available_height().max(260.0);

        ui.horizontal_top(|ui| {
            // 左侧委员会列表
            ui.allocate_ui_with_layout(
                vec2(left_w, avail_h),
                Layout::top_down(Align::LEFT),
                |ui| {
                    render_section_title(
                        ui,
                        IconKind::CommitteeGroup,
                        "委员会实例列表",
                        crate::theme::active_palette().seal_red,
                        elapsed,
                    );
                    ui.add_space(8.0);
                    ScrollArea::vertical()
                        .id_salt("committee_list_scroll")
                        .auto_shrink([false; 2])
                        .show(ui, |ui| {
                            if let Some(cid) =
                                render_committee_summary_list(ui, &summaries, state, elapsed)
                            {
                                select_cid = Some(cid);
                            }
                        });
                },
            );

            ui.add_space(gap);

            // 右侧主详情区
            ui.allocate_ui_with_layout(
                vec2(right_w, avail_h),
                Layout::top_down(Align::LEFT),
                |ui| {
                    render_committee_detail_workspace(ui, state, elapsed);
                },
            );
        });
    } else {
        ScrollArea::vertical()
            .id_salt("committee_stacked_scroll")
            .auto_shrink([false; 2])
            .show(ui, |ui| {
                render_section_title(
                    ui,
                    IconKind::CommitteeGroup,
                    "委员会实例列表",
                    crate::theme::active_palette().seal_red,
                    elapsed,
                );
                ui.add_space(8.0);
                if let Some(cid) = render_committee_summary_list(ui, &summaries, state, elapsed) {
                    select_cid = Some(cid);
                }
                ui.add_space(12.0);
                render_committee_detail_workspace(ui, state, elapsed);
            });
    }

    if let Some(cid) = select_cid {
        state.committee_selected_id = Some(cid.clone());
        api.fetch_committee_graph(cid);
    }
}

fn render_committee_hosts_card(ui: &mut Ui, state: &PanelsState, elapsed: f32) {
    let tp = active_palette();
    themed_glass_card(ui, Some(tp.accent_secondary), |ui| {
        ui.label(
            RichText::new("四宿主通道在线矩阵")
                .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                .color(tp.text_muted),
        );
        ui.add_space(6.0);
        let hosts = state
            .committee_overview
            .as_ref()
            .map(|o| &o.hosts)
            .or_else(|| state.swarm_overview.as_ref().map(|s| &s.hosts));
        ui.horizontal_wrapped(|ui| {
            for (k, lbl) in [
                ("dsh", "DSH"),
                ("antigravity", "AGY"),
                ("soul", "Soul"),
                ("external", "Ext"),
            ] {
                let online = hosts
                    .and_then(|h| h.get(k))
                    .map(|info| info.online)
                    .unwrap_or(false);
                status_beacon(
                    ui,
                    lbl,
                    if online {
                        crate::theme::active_palette().semantic_ok
                    } else {
                        tp.text_muted
                    },
                    online,
                    elapsed,
                );
            }
        });
    });
}

fn render_committee_summary_list(
    ui: &mut Ui,
    summaries: &[CommitteeSummary],
    state: &PanelsState,
    elapsed: f32,
) -> Option<String> {
    let tp = active_palette();
    if summaries.is_empty() {
        render_empty_glass_notice(
            ui,
            IconKind::CommitteeGroup,
            "暂无委员会记录。通过 MCP 工具 committee_convene 召集一场多智能体盲审后将实时展示于此。",
            crate::theme::active_palette().seal_red,
            elapsed,
        );
        return None;
    }
    let mut select_cid: Option<String> = None;
    for cm in summaries {
        let selected = state.committee_selected_id.as_deref() == Some(cm.committee_id.as_str());
        let ph_col = phase_accent(&cm.phase);
        let card_accent = if selected {
            crate::theme::active_palette().semantic_ok
        } else {
            ph_col
        };
        themed_glass_card(ui, Some(card_accent), |ui| {
            ui.horizontal_wrapped(|ui| {
                status_beacon(
                    ui,
                    phase_label_zh(&cm.phase),
                    ph_col,
                    cm.phase != "CLOSED" && cm.phase != "DONE",
                    elapsed,
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    render_chip_badge(ui, &cm.acceptance_profile, tp.text_muted);
                });
            });
            ui.add_space(4.0);
            ui.label(crate::ui_kit::bold_text(
                truncate_chars(&cm.topic, 52),
                12.5,
                tp.text_primary,
            ));
            ui.add_space(3.0);
            let dag_txt = cm
                .dag
                .as_ref()
                .map(|d| format!("DAG {} 节点", d.total))
                .unwrap_or_else(|| "无 DAG".to_string());
            ui.label(
                RichText::new(format!(
                    "{} | {} 委员 | {}",
                    cm.deliberation_mode, cm.member_count, dag_txt
                ))
                .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                .color(tp.text_muted),
            );
            ui.add_space(5.0);
            if action_pill_button(
                ui,
                Some(IconKind::ChevronRight),
                if selected {
                    "当前查看中"
                } else {
                    "查看状态机与 DAG"
                },
                card_accent,
                selected,
                elapsed,
            )
            .clicked()
            {
                select_cid = Some(cm.committee_id.clone());
            }
        });
        ui.add_space(6.0);
    }
    select_cid
}

fn render_committee_detail_workspace(ui: &mut Ui, state: &mut PanelsState, elapsed: f32) {
    // 3 子视图分段器
    let sub_accent = state.committee_sub_tab.accent();
    let tray_slot = ui.painter().add(Shape::Noop);
    let tray_inner = Frame::NONE
        .inner_margin(Margin::symmetric(6, 5))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(5.0, 4.0);
                for sub in CommitteeSubTab::ALL {
                    let active = state.committee_sub_tab == sub;
                    if nav_pill_button(
                        ui,
                        sub.icon(),
                        sub.label_zh(),
                        active,
                        sub.accent(),
                        elapsed,
                    )
                    .clicked()
                    {
                        state.committee_sub_tab = sub;
                    }
                }
            });
        });
    paint_pill_tray_into_slot(
        ui.painter(),
        tray_slot,
        tray_inner.response.rect,
        13.0,
        sub_accent,
    );
    ui.add_space(10.0);

    let Some(graph) = state.committee_graph.clone() else {
        render_empty_glass_notice(
            ui,
            IconKind::CommitteeGroup,
            "选择左侧委员会实例以加载 14 态矢量状态机、任务 DAG 与 Swarm 并发花名册。",
            crate::theme::active_palette().seal_red,
            elapsed,
        );
        return;
    };

    match state.committee_sub_tab {
        CommitteeSubTab::StateMachine => render_committee_state_machine_view(ui, &graph, elapsed),
        CommitteeSubTab::Dag => render_committee_dag_view(ui, &graph, elapsed),
        CommitteeSubTab::SwarmAudit => render_committee_swarm_audit_view(ui, &graph, elapsed),
    }
}

fn paint_state_machine_canvas(ui: &mut Ui, graph: &CommitteeGraphResponse, elapsed: f32) {
    let tp = active_palette();
    let avail_w = ui.available_width().max(320.0);
    let (canvas, _) = ui.allocate_exact_size(vec2(avail_w, 162.0), Sense::hover());
    let p = ui.painter();

    p.rect_filled(canvas, CornerRadius::same(12), tp.bg_input);
    p.rect_stroke(
        canvas,
        CornerRadius::same(12),
        Stroke::new(1.0_f32, tp.border_glass),
        StrokeKind::Inside,
    );
    paint_canvas_tech_grid(p, canvas, tp.accent_secondary, 28.0);

    let visited: HashSet<&str> = graph
        .state_machine
        .phase_history
        .iter()
        .map(|h| h.to.as_str())
        .collect();
    let cur = graph.state_machine.current_phase.as_str();

    // 统计各状态机节点上锚定的活跃会话数量
    let mut sess_counts: HashMap<&str, usize> = HashMap::new();
    for s in &graph.sessions {
        if let Some(pl) = &s.placement {
            if let Some(node) = pl.main_node.as_deref() {
                let key = node.strip_prefix("phase:").unwrap_or(node);
                *sess_counts.entry(key).or_insert(0) += 1;
            }
        }
    }

    let rects = compute_state_machine_rects(canvas);

    // 先画相邻流转连线（按 S 型双行顺序连接 0->1->...->13）
    for i in 0..rects.len().saturating_sub(1) {
        let (s_a, r_a) = rects[i];
        let (s_b, r_b) = rects[i + 1];
        let on_path = visited.contains(s_a) && visited.contains(s_b);
        let line_col = if on_path {
            palette::with_alpha(crate::theme::active_palette().semantic_ok, 175)
        } else {
            palette::with_alpha(tp.text_muted, 65)
        };
        let p0 = r_a.center();
        let p1 = r_b.center();
        p.line_segment(
            [p0, p1],
            Stroke::new(if on_path { 2.0_f32 } else { 1.1_f32 }, line_col),
        );
    }

    // 再画 14 个状态节点玻璃胶囊
    for (st, r) in rects {
        let is_cur = st == cur;
        let is_vis = visited.contains(st);
        let st_col = phase_accent(st);

        if is_cur {
            let pulse = 1.0 + (elapsed * 3.2).sin() * 0.14;
            p.rect_filled(
                r.expand(4.0 * pulse),
                CornerRadius::same(11),
                palette::with_alpha(st_col, 42),
            );
        }

        let fill = if is_cur {
            palette::with_alpha(st_col, 68)
        } else if is_vis {
            palette::with_alpha(st_col, 26)
        } else {
            palette::with_alpha(tp.bg_card, 210)
        };
        let border = if is_cur {
            Stroke::new(1.8_f32, st_col)
        } else if is_vis {
            Stroke::new(1.1_f32, palette::with_alpha(st_col, 155))
        } else {
            Stroke::new(0.9_f32, tp.border_glass)
        };

        p.rect_filled(r, CornerRadius::same(9), fill);
        p.rect_stroke(r, CornerRadius::same(9), border, StrokeKind::Inside);

        p.text(
            pos2(r.center().x, r.top() + r.height() * 0.36),
            Align2::CENTER_CENTER,
            phase_label_zh(st),
            FontId::proportional(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)),
            if is_cur || is_vis {
                tp.text_primary
            } else {
                tp.text_muted
            },
        );
        p.text(
            pos2(r.center().x, r.top() + r.height() * 0.72),
            Align2::CENTER_CENTER,
            truncate_chars(st, 10),
            FontId::monospace(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)),
            if is_cur { st_col } else { tp.text_muted },
        );

        if let Some(&cnt) = sess_counts.get(st) {
            if cnt > 0 {
                let badge_c = pos2(r.right() - 8.0, r.top() + 8.0);
                let badge_bg = tp.semantic_warn;
                p.circle_filled(badge_c, 7.5, badge_bg);
                p.text(
                    badge_c,
                    Align2::CENTER_CENTER,
                    format!("{cnt}"),
                    FontId::monospace(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)),
                    crate::theme::contrast_on(badge_bg),
                );
            }
        }
    }
}

fn render_committee_state_machine_view(ui: &mut Ui, graph: &CommitteeGraphResponse, elapsed: f32) {
    let tp = active_palette();
    ScrollArea::vertical()
        .id_salt("committee_sm_scroll")
        .auto_shrink([false; 2])
        .show(ui, |ui| {
            themed_glass_card(ui, Some(phase_accent(&graph.committee.phase)), |ui| {
                ui.horizontal_wrapped(|ui| {
                    render_section_title(
                        ui,
                        IconKind::Galaxy,
                        "14 态委员会主状态机矢量流转图",
                        phase_accent(&graph.committee.phase),
                        elapsed,
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        render_chip_badge(
                            ui,
                            if graph.committee.sealed {
                                "Commit-Reveal 密封中"
                            } else {
                                "已开票可溯源"
                            },
                            if graph.committee.sealed {
                                crate::theme::active_palette().semantic_warn
                            } else {
                                crate::theme::active_palette().semantic_ok
                            },
                        );
                        render_chip_badge(
                            ui,
                            &graph.committee.deliberation_mode,
                            tp.accent_primary,
                        );
                    });
                });
                ui.add_space(8.0);
                paint_state_machine_canvas(ui, graph, elapsed);
                ui.add_space(8.0);
                ui.label(crate::ui_kit::bold_text(
                    &graph.committee.topic,
                    14.0,
                    tp.text_primary,
                ));
                if !graph.committee.question.is_empty() {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(truncate_chars(&graph.committee.question, 220))
                            .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                            .color(tp.text_secondary),
                    );
                }
            });

            ui.add_space(10.0);

            ui.columns(2, |cols| {
                themed_glass_card(&mut cols[0], Some(tp.accent_secondary), |ui| {
                    render_section_title(
                        ui,
                        IconKind::Layers,
                        &format!("状态流转轨迹 ({})", graph.state_machine.phase_history.len()),
                        tp.accent_secondary,
                        elapsed,
                    );
                    ui.add_space(6.0);
                    for tr in graph.state_machine.phase_history.iter().rev().take(12) {
                        let from = tr.from.as_deref().unwrap_or("START");
                        ui.horizontal_wrapped(|ui| {
                            render_chip_badge(
                                ui,
                                &format!("{from} -> {}", tr.to),
                                phase_accent(&tr.to),
                            );
                            ui.label(
                                RichText::new(format!(
                                    "{} | {}",
                                    short_time(&tr.at),
                                    truncate_chars(&tr.reason, 48)
                                ))
                                .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                                .color(tp.text_secondary),
                            );
                        });
                        ui.add_space(3.0);
                    }
                });

                themed_glass_card(
                    &mut cols[1],
                    Some(crate::theme::active_palette().accent_highlight),
                    |ui| {
                        render_section_title(
                            ui,
                            IconKind::Sparkles,
                            "有限讨论与 Claim 注册表",
                            crate::theme::active_palette().accent_highlight,
                            elapsed,
                        );
                        ui.add_space(6.0);
                        if let Some(disc) = &graph.discussion {
                            ui.horizontal_wrapped(|ui| {
                                render_chip_badge(
                                    ui,
                                    &format!("轮次 {}/{}", disc.active_round, disc.max_rounds),
                                    crate::theme::active_palette().semantic_info,
                                );
                                render_chip_badge(
                                    ui,
                                    &format!("Claims {}", disc.claims.len()),
                                    crate::theme::active_palette().accent_highlight,
                                );
                                if !disc.warnings.is_empty() {
                                    render_chip_badge(
                                        ui,
                                        &format!("告警 {}", disc.warnings.len()),
                                        crate::theme::active_palette().semantic_warn,
                                    );
                                }
                            });
                            ui.add_space(6.0);
                            for (idx, c) in disc.claims.iter().take(8).enumerate() {
                                let status =
                                    c.get("status").and_then(|v| v.as_str()).unwrap_or("open");
                                let text = c
                                    .get("text")
                                    .or_else(|| c.get("statement"))
                                    .or_else(|| c.get("claim"))
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("(claim)");
                                ui.label(
                                    RichText::new(format!(
                                        "{}. [{}] {}",
                                        idx + 1,
                                        status,
                                        truncate_chars(text, 78)
                                    ))
                                    .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                                    .color(tp.text_primary),
                                );
                            }
                        } else {
                            ui.label(
                                RichText::new("本次审议未进入有限讨论阶段（或纯盲审直达定案）")
                                    .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                                    .color(tp.text_muted),
                            );
                        }
                    },
                );
            });
        });
}

fn render_committee_dag_view(ui: &mut Ui, graph: &CommitteeGraphResponse, elapsed: f32) {
    let tp = active_palette();
    ScrollArea::vertical()
        .id_salt("committee_dag_scroll")
        .auto_shrink([false; 2])
        .show(ui, |ui| {
            let Some(dag) = &graph.dag else {
                render_empty_glass_notice(
                    ui,
                    IconKind::Layers,
                    "当前委员会尚未提交任务 DAG（待方案批准并调用 committee_plan_dag 后展示节点拓扑与写域锁）。",
                    crate::theme::active_palette().semantic_warn,
                    elapsed,
                );
                return;
            };

            themed_glass_card(ui, Some(crate::theme::active_palette().semantic_info), |ui| {
                ui.horizontal_wrapped(|ui| {
                    render_section_title(
                        ui,
                        IconKind::Layers,
                        &format!("任务 DAG 拓扑 ({})", dag.dag_id),
                        crate::theme::active_palette().semantic_info,
                        elapsed,
                    );
                    render_chip_badge(ui, &format!("总节点 {}", dag.nodes.len()), crate::theme::active_palette().semantic_ok);
                    render_chip_badge(
                        ui,
                        &format!("波次 {}", dag.waves.len()),
                        tp.accent_primary,
                    );
                    render_chip_badge(
                        ui,
                        &format!("活跃写域锁 {}", dag.active_locks.len()),
                        if dag.active_locks.is_empty() {
                            tp.text_muted
                        } else {
                            crate::theme::active_palette().semantic_warn
                        },
                    );
                });
            });

            if !dag.active_locks.is_empty() || !dag.waiting_lock.is_empty() {
                ui.add_space(8.0);
                themed_glass_card(ui, Some(crate::theme::active_palette().semantic_warn), |ui| {
                    render_section_title(
                        ui,
                        IconKind::Lock,
                        "活跃 writeScope 写域互斥锁",
                        crate::theme::active_palette().semantic_warn,
                        elapsed,
                    );
                    ui.add_space(4.0);
                    for lk in &dag.active_locks {
                        ui.horizontal_wrapped(|ui| {
                            render_chip_badge(ui, &lk.node_id, crate::theme::active_palette().semantic_warn);
                            if let Some(owner) = lk.owner_member.as_deref() {
                                render_chip_badge(ui, owner, tp.accent_primary);
                            }
                            ui.label(
                                RichText::new(format!(
                                    "{}{}{}",
                                    lk.display_scope(),
                                    if lk.is_wildcard { " [wildcard]" } else { "" },
                                    if lk.stale { " (stale)" } else { "" }
                                ))
                                .monospace()
                                .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                                .color(tp.text_primary),
                            );
                        });
                    }
                    for wl in &dag.waiting_lock {
                        ui.horizontal_wrapped(|ui| {
                            render_chip_badge(ui, &format!("等锁 {}", wl.node_id), crate::theme::active_palette().semantic_err);
                            let blockers = if wl.blocked_by.is_empty() {
                                "-".to_string()
                            } else {
                                wl.blocked_by.join(", ")
                            };
                            ui.label(
                                RichText::new(format!("受阻于: {blockers}"))
                                    .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                                    .color(tp.text_secondary),
                            );
                        });
                    }
                });
            }

            ui.add_space(10.0);

            for node in &dag.nodes {
                let st_col = match node.status.as_str() {
                    "verified" => crate::theme::active_palette().semantic_ok,
                    "running" | "submitted" => crate::theme::active_palette().semantic_info,
                    "waiting_lock" | "ready" => crate::theme::active_palette().semantic_warn,
                    "escalated" | "failed" => crate::theme::active_palette().semantic_err,
                    _ => tp.text_muted,
                };
                themed_glass_card(ui, Some(st_col), |ui| {
                    ui.horizontal_wrapped(|ui| {
                        status_beacon(
                            ui,
                            &node.status,
                            st_col,
                            node.status == "running",
                            elapsed,
                        );
                        ui.label(
                            crate::ui_kit::bold_text(format!("[{}] {}", node.id, node.title), 12.5, tp.text_primary),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            render_chip_badge(
                                ui,
                                &format!("委员: {}", node.owner_member),
                                tp.accent_primary,
                            );
                            if let Some(eng) = node.assigned_engineer.as_deref() {
                                render_chip_badge(ui, eng, tp.accent_secondary);
                            }
                        });
                    });
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        let dep_txt = if node.depends_on.is_empty() {
                            "无依赖".to_string()
                        } else {
                            format!("依赖: {}", node.depends_on.join(", "))
                        };
                        render_chip_badge(ui, &dep_txt, tp.text_muted);
                        render_chip_badge(
                            ui,
                            &format!("尝试 {} / 返工 {}", node.attempts, node.rework_count),
                            if node.rework_count > 0 {
                                crate::theme::active_palette().semantic_warn
                            } else {
                                tp.text_muted
                            },
                        );
                        if node.read_only {
                            render_chip_badge(ui, "只读节点", crate::theme::active_palette().accent_highlight);
                        } else {
                            for ws in node.write_scope.iter().take(3) {
                                render_chip_badge(ui, ws, crate::theme::active_palette().semantic_info);
                            }
                        }
                    });
                    if let Some(rep) = &node.report {
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(truncate_chars(
                                rep.handoff_conclusion
                                    .as_deref()
                                    .filter(|s| !s.is_empty())
                                    .unwrap_or(&rep.summary),
                                150,
                            ))
                            .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                            .color(tp.text_secondary),
                        );
                    }
                });
                ui.add_space(6.0);
            }
        });
}

fn render_committee_swarm_audit_view(ui: &mut Ui, graph: &CommitteeGraphResponse, elapsed: f32) {
    let tp = active_palette();
    ScrollArea::vertical()
        .id_salt("committee_swarm_scroll")
        .auto_shrink([false; 2])
        .show(ui, |ui| {
            // 1. 0-Token 程序取证门与看门狗告警
            ui.columns(2, |cols| {
                themed_glass_card(
                    &mut cols[0],
                    Some(crate::theme::active_palette().semantic_ok),
                    |ui| {
                        render_section_title(
                            ui,
                            IconKind::DualCoreShield,
                            "0-Token 程序取证门",
                            crate::theme::active_palette().semantic_ok,
                            elapsed,
                        );
                        ui.add_space(6.0);
                        if let Some(f) = &graph.forensic {
                            let f_col = if f.passed {
                                crate::theme::active_palette().semantic_ok
                            } else {
                                crate::theme::active_palette().semantic_err
                            };
                            ui.horizontal_wrapped(|ui| {
                                status_beacon(
                                    ui,
                                    if f.passed {
                                        "取证通过"
                                    } else {
                                        "取证未过"
                                    },
                                    f_col,
                                    false,
                                    elapsed,
                                );
                                render_chip_badge(
                                    ui,
                                    &format!("改动 {} 文件", f.changed_files.len()),
                                    tp.accent_secondary,
                                );
                                render_chip_badge(
                                    ui,
                                    &format!("越界 {}", f.scope_violations.len()),
                                    if f.scope_violations.is_empty() {
                                        crate::theme::active_palette().semantic_ok
                                    } else {
                                        crate::theme::active_palette().semantic_err
                                    },
                                );
                                render_chip_badge(
                                    ui,
                                    &format!("作弊信号 {}", f.cheat_signals.len()),
                                    if f.cheat_signals.is_empty() {
                                        crate::theme::active_palette().semantic_ok
                                    } else {
                                        crate::theme::active_palette().semantic_err
                                    },
                                );
                            });
                            for cmd in f.command_results.iter().take(4) {
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new(format!(
                                        "[{}] exit={} ({}ms) {}",
                                        if cmd.ok { "PASS" } else { "FAIL" },
                                        cmd.exit_code,
                                        cmd.duration_ms,
                                        truncate_chars(&cmd.command, 66)
                                    ))
                                    .monospace()
                                    .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                                    .color(if cmd.ok {
                                        crate::theme::active_palette().semantic_ok
                                    } else {
                                        crate::theme::active_palette().semantic_err
                                    }),
                                );
                            }
                        } else {
                            ui.label(
                                RichText::new(
                                    "尚未执行程序取证门（DAG 节点全部核验通过后自动触发）",
                                )
                                .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                                .color(tp.text_muted),
                            );
                        }
                    },
                );

                themed_glass_card(
                    &mut cols[1],
                    Some(crate::theme::active_palette().semantic_warn),
                    |ui| {
                        render_section_title(
                            ui,
                            IconKind::Warn,
                            &format!("看门狗行为监督告警 ({})", graph.attentions.len()),
                            crate::theme::active_palette().semantic_warn,
                            elapsed,
                        );
                        ui.add_space(6.0);
                        if graph.attentions.is_empty() {
                            ui.label(
                                RichText::new("零未处理告警：推理循环与工具空转看门狗均正常。")
                                    .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                                    .color(crate::theme::active_palette().semantic_ok),
                            );
                        } else {
                            for a in graph.attentions.iter().take(8) {
                                ui.horizontal_wrapped(|ui| {
                                    render_chip_badge(
                                        ui,
                                        &a.kind,
                                        if a.acked {
                                            tp.text_muted
                                        } else {
                                            crate::theme::active_palette().semantic_warn
                                        },
                                    );
                                    ui.label(
                                        RichText::new(format!(
                                            "{}: {}",
                                            a.member.as_deref().unwrap_or("-"),
                                            truncate_chars(&a.summary, 68)
                                        ))
                                        .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                                        .color(tp.text_primary),
                                    );
                                });
                            }
                        }
                    },
                );
            });

            ui.add_space(10.0);

            // 2. 三级 Swarm 会话花名册
            themed_glass_card(ui, Some(tp.accent_primary), |ui| {
                render_section_title(
                    ui,
                    IconKind::CommitteeGroup,
                    &format!("三级并发会话花名册 ({})", graph.sessions.len()),
                    tp.accent_primary,
                    elapsed,
                );
                ui.add_space(6.0);
                for s in &graph.sessions {
                    let st_col = match s.status.as_str() {
                        "working" => crate::theme::active_palette().semantic_ok,
                        "waiting" => crate::theme::active_palette().semantic_info,
                        "queued" => crate::theme::active_palette().semantic_warn,
                        "killed" | "failed" => crate::theme::active_palette().semantic_err,
                        _ => tp.text_muted,
                    };
                    let display_name = s.name.as_deref().or(s.alias.as_deref()).unwrap_or(&s.key);
                    let budget = s
                        .budget
                        .as_ref()
                        .map(|b| format!("{}/{}轮", b.used_turns, b.max_turns))
                        .unwrap_or_else(|| "-".to_string());
                    ui.horizontal_wrapped(|ui| {
                        render_chip_badge(ui, &format!("T{}", s.tier), tp.accent_primary);
                        status_beacon(ui, &s.status, st_col, s.status == "working", elapsed);
                        ui.label(crate::ui_kit::bold_text(
                            display_name,
                            12.5,
                            tp.text_primary,
                        ));
                        render_chip_badge(ui, &s.role, tp.text_muted);
                        if let Some(h) = s.host.as_deref() {
                            render_chip_badge(
                                ui,
                                h,
                                crate::theme::active_palette().accent_highlight,
                            );
                        }
                        if let Some(m) = s.model.as_deref() {
                            render_chip_badge(
                                ui,
                                &truncate_chars(m, 24),
                                crate::theme::active_palette().semantic_info,
                            );
                        }
                        ui.label(
                            RichText::new(format!("预算 {budget}"))
                                .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                                .color(tp.text_muted),
                        );
                    });
                    ui.add_space(4.0);
                }
            });

            ui.add_space(10.0);

            // 3. 公共板最近流水
            themed_glass_card(ui, Some(tp.accent_secondary), |ui| {
                render_section_title(
                    ui,
                    IconKind::InkLedger,
                    &format!("公共板最近流水 ({})", graph.board.len()),
                    tp.accent_secondary,
                    elapsed,
                );
                ui.add_space(6.0);
                if graph.board.is_empty() {
                    ui.label(
                        RichText::new("公共板暂无可见消息（未封轮阶段自动脱敏隐藏）")
                            .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                            .color(tp.text_muted),
                    );
                } else {
                    for b in graph.board.iter().rev().take(12) {
                        ui.horizontal_wrapped(|ui| {
                            render_chip_badge(ui, &format!("#{}", b.seq), tp.text_muted);
                            render_chip_badge(ui, &b.channel, tp.accent_secondary);
                            ui.label(crate::ui_kit::bold_text(
                                b.agent.as_deref().unwrap_or("system"),
                                crate::theme::scaled_px(crate::theme::type_scale::CAPTION),
                                crate::theme::active_palette().semantic_info,
                            ));
                            ui.label(
                                RichText::new(truncate_chars(&b.text.replace('\n', " "), 92))
                                    .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                                    .color(tp.text_secondary),
                            );
                        });
                        ui.add_space(3.0);
                    }
                }
            });
        });
}
