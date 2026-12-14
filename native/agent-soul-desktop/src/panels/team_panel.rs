//! `panels/team_panel.rs` —— 原生融合「智能体团队指挥台（Swarm x Committee）」。
//!
//! 对接后端统一原生路由 `/api/team/*`：
//! - `GET /api/team/overview`：统一 KPI、DAG 活跃波次总览与行为监督 Attention 告警；
//! - `GET /api/team/instances?kind=swarm|committee`：统一团队实例清单；
//! - `GET /api/team/instances/:kind/:id`：实时成员状态、公告板消息流、DAG 任务节点与审计日志；
//! - `POST /api/team/instances/:kind/:id/steer`：卡内行内 Steer 纠偏（支持单成员或全员广播）；
//! - `POST /api/team/instances/:kind/:id/kill`：二次确认安全终止团队或指定分身。

use super::{render_empty_glass_notice, truncate_chars, PanelsState};
use crate::api::ApiHub;
use crate::models::{TeamInstanceItem, TeamWorkerInfo};
use crate::theme::{active_palette, palette, type_scale};
use crate::ui_kit::{
    action_pill_button, block_card, bold_text, interactive_chip, micro_pill_button, mono_meta,
    paint_icon, semantic_badge, status_beacon, IconKind,
};
use crate::ui_motion::SpringConfig;
use egui::{
    vec2, Align, Color32, CornerRadius, CursorIcon, Frame, Layout, Margin, RichText, ScrollArea,
    Sense, Stroke, TextEdit, Ui,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TeamKindFilter {
    All,
    Swarm,
    Committee,
}

impl TeamKindFilter {
    pub const ALL: [Self; 3] = [Self::All, Self::Swarm, Self::Committee];

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::All => "全部团队",
            Self::Swarm => "Swarm 编队",
            Self::Committee => "Committee 委员会",
        }
    }

    pub fn as_param(self) -> Option<&'static str> {
        match self {
            Self::All => None,
            Self::Swarm => Some("swarm"),
            Self::Committee => Some("committee"),
        }
    }

    #[allow(dead_code)]
    pub fn index(self) -> f32 {
        match self {
            Self::All => 0.0,
            Self::Swarm => 1.0,
            Self::Committee => 2.0,
        }
    }
}

fn kind_accent(kind: &str) -> Color32 {
    let tp = active_palette();
    if kind.eq_ignore_ascii_case("committee") {
        tp.seal_red
    } else {
        tp.accent_secondary
    }
}

fn status_accent(status: &str) -> Color32 {
    let tp = active_palette();
    match status.trim().to_ascii_lowercase().as_str() {
        "running" | "working" | "active" | "executing" | "deliberating" | "discussing" => {
            tp.semantic_ok
        }
        "attention" | "awaiting_user" | "escalated" | "auditing" | "waiting" => tp.semantic_warn,
        "failed" | "error" | "killed" | "aborted" => tp.semantic_err,
        "done" | "completed" | "closed" | "decided" => tp.accent_highlight,
        _ => tp.text_secondary,
    }
}

fn status_label_zh(status: &str) -> &'static str {
    match status.trim().to_ascii_lowercase().as_str() {
        "running" | "working" | "active" => "运行中",
        "executing" => "执行中",
        "deliberating" => "盲审中",
        "discussing" => "讨论中",
        "awaiting_user" => "待拍板",
        "auditing" => "取证审计",
        "escalated" => "升级阻塞",
        "done" | "completed" => "已完成",
        "closed" => "已结案",
        "killed" | "aborted" => "已终止",
        "failed" | "error" => "异常",
        "idle" | "pending" | "queued" => "待命",
        _ => "活跃",
    }
}

fn short_iso_time(s: &str) -> String {
    let t = s.trim();
    if t.len() >= 19 {
        t[5..19].replace('T', " ")
    } else if t.is_empty() {
        "-".to_string()
    } else {
        t.to_string()
    }
}

pub fn render_team_panel(ui: &mut Ui, api: &ApiHub, state: &mut PanelsState, elapsed: f32) {
    let tp = active_palette();

    if !state.team_loaded {
        state.team_loaded = true;
        api.fetch_team_overview();
        api.fetch_team_instances(state.team_filter.as_param().map(str::to_string));
    }

    let dt = ui.ctx().input(|i| i.stable_dt).clamp(0.001, 0.05);

    // 1. 统一页头
    crate::ui_kit::compact_toolbar_header(
        ui,
        &tp,
        IconKind::CommitteeGroup,
        "智能体团队",
        &[],
        tp.seal_red,
        elapsed,
        |ui| {
            if action_pill_button(
                ui,
                Some(IconKind::RefreshSync),
                "刷新团队",
                tp.accent_secondary,
                false,
                elapsed,
            )
            .clicked()
            {
                api.fetch_team_overview();
                api.fetch_team_instances(state.team_filter.as_param().map(str::to_string));
                if let Some((k, id)) = state.team_selected.clone() {
                    api.fetch_team_detail(k, id);
                }
            }
            if action_pill_button(
                ui,
                Some(IconKind::Play),
                if state.team_auto_refresh {
                    "自动刷新: 开"
                } else {
                    "自动刷新: 关"
                },
                tp.semantic_ok,
                state.team_auto_refresh,
                elapsed,
            )
            .clicked()
            {
                state.team_auto_refresh = !state.team_auto_refresh;
            }
        },
    );
    ui.add_space(10.0);

    if let Some(err) = state.team_error.as_deref() {
        block_card(ui, &tp, Some(tp.semantic_err), |ui| {
            ui.horizontal(|ui| {
                let (ir, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                paint_icon(
                    ui.painter(),
                    ir.center(),
                    14.0,
                    IconKind::Error,
                    tp.semantic_err,
                    elapsed,
                );
                ui.label(
                    RichText::new(format!("团队总控接口反馈: {err}"))
                        .size(type_scale::CAPTION)
                        .color(tp.semantic_err),
                );
            });
        });
        ui.add_space(8.0);
    }

    // 2. 顶部 KPI 矩阵
    let (
        total_teams,
        active_teams,
        working_workers,
        total_workers,
        open_attentions,
        swarm_cnt,
        comm_cnt,
    ) = match &state.team_overview {
        Some(ov) => (
            ov.summary.total_instances,
            ov.summary.active_instances,
            ov.summary.working_members,
            ov.summary.online_members.max(ov.summary.working_members),
            ov.summary.open_attentions.max(ov.open_attentions.len()),
            ov.summary.swarm_count,
            ov.summary.committee_count,
        ),
        None => (state.team_instances.len(), 0, 0, 0, 0, 0, 0),
    };

    Frame::NONE
        .fill(palette::with_alpha(
            tp.surface_1,
            if tp.is_light { 238 } else { 218 },
        ))
        .stroke(Stroke::new(0.75_f32, palette::with_alpha(tp.hairline, 110)))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(10, 5))
        .show(ui, |ui| {
            let dag_cnt = state
                .team_overview
                .as_ref()
                .map(|o| o.active_dag_waves.len())
                .unwrap_or(0);
            let items = [
                (
                    "团队实例",
                    format!("{active_teams}/{total_teams}"),
                    format!("总计 {total_teams} · 活跃 {active_teams} · Swarm {swarm_cnt} / Committee {comm_cnt}"),
                    tp.seal_red,
                ),
                (
                    "并发分身",
                    format!("{working_workers}/{total_workers}"),
                    format!("工作中 {working_workers} / 在线总席位 {total_workers}"),
                    tp.semantic_ok,
                ),
                (
                    "DAG 波次",
                    format!("{dag_cnt}"),
                    format!("当前活跃 DAG 波次 {dag_cnt}"),
                    tp.accent_secondary,
                ),
                (
                    "Attention",
                    format!("{open_attentions}"),
                    format!("待拍板 / 告警事项 {open_attentions} 项"),
                    if open_attentions > 0 {
                        tp.semantic_warn
                    } else {
                        tp.accent_highlight
                    },
                ),
            ];
            let gap = 8.0_f32;
            let n = items.len() as f32;
            let avail = ui.available_width().max(120.0);
            let cell_w = ((avail - gap * (n - 1.0)) / n).max(80.0);
            if avail >= n * 96.0 + gap * (n - 1.0) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for (label, value, tip, accent) in &items {
                        ui.allocate_ui_with_layout(
                            vec2(cell_w, 30.0),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                ui.label(RichText::new(*label).size(11.5).color(tp.text_muted));
                                ui.label(crate::ui_kit::bold_text(value.as_str(), 13.0, *accent))
                                    .on_hover_text(tip.as_str());
                            },
                        );
                    }
                });
            } else {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(10.0, 4.0);
                    for (label, value, tip, accent) in &items {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            ui.label(RichText::new(*label).size(11.5).color(tp.text_muted));
                            ui.label(crate::ui_kit::bold_text(value.as_str(), 13.0, *accent))
                                .on_hover_text(tip.as_str());
                        });
                    }
                });
            }
        });
    ui.add_space(6.0);

    // 3. DAG 活跃波次总览条（有数据时渲染）
    if let Some(ov) = &state.team_overview {
        if !ov.active_dag_waves.is_empty() {
            block_card(ui, &tp, Some(tp.accent_secondary), |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(bold_text(
                        "DAG 活跃波次总览",
                        type_scale::CAPTION,
                        tp.text_primary,
                    ));
                    ui.add_space(8.0);
                    for wave in &ov.active_dag_waves {
                        let col = if wave.blocked > 0 {
                            tp.semantic_err
                        } else if wave.running > 0 {
                            tp.semantic_warn
                        } else {
                            tp.semantic_ok
                        };
                        let lbl = format!(
                            "{} · 已验 {}/{} (运行 {})",
                            if wave.title.is_empty() {
                                wave.committee_id.clone()
                            } else {
                                wave.title.clone()
                            },
                            wave.verified,
                            wave.total,
                            wave.running
                        );
                        semantic_badge(ui, &tp, &lbl, col);
                    }
                });
            });
            ui.add_space(8.0);
        }

        // 4. 待处理 Attention 告警横幅
        if !ov.open_attentions.is_empty() {
            block_card(ui, &tp, Some(tp.semantic_warn), |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(bold_text(
                        format!("待处理 Attention 告警 ({})", ov.open_attentions.len()),
                        type_scale::CAPTION,
                        tp.semantic_warn,
                    ));
                    for att in ov.open_attentions.iter().take(4) {
                        let actor = att
                            .agent
                            .as_deref()
                            .filter(|s| !s.is_empty())
                            .unwrap_or(att.instance_id.as_str());
                        let note = format!("[{actor}] {}", truncate_chars(&att.summary, 40));
                        semantic_badge(ui, &tp, &note, tp.semantic_warn);
                    }
                });
            });
            ui.add_space(8.0);
        }
    }

    // 5. 筛选条：全部 / Swarm 编队 / Committee 委员会（二阶弹簧驱动滑动高亮底板）+ 搜索
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
        let pill_slot = ui.painter().add(egui::Shape::Noop);
        let mut active_rect: Option<egui::Rect> = None;
        for f in TeamKindFilter::ALL {
            let active = state.team_filter == f;
            let resp = interactive_chip(ui, &tp, f.label_zh(), active, tp.seal_red);
            if active {
                active_rect = Some(resp.rect);
            }
            if resp.clicked() {
                state.team_filter = f;
                api.fetch_team_instances(f.as_param().map(str::to_string));
            }
        }
        if let Some(tr) = active_rect {
            let sx = state.sub_tab_springs.animate(
                "team_filter_x",
                tr.left(),
                tr.left(),
                SpringConfig::SNAPPY,
            );
            let sw = state.sub_tab_springs.animate(
                "team_filter_w",
                tr.width(),
                tr.width(),
                SpringConfig::SNAPPY,
            );
            state.sub_tab_springs.tick_and_request_repaint(ui.ctx(), dt);
            let slide_r = egui::Rect::from_min_size(
                egui::pos2(sx, tr.top()),
                vec2(sw.max(24.0), tr.height()),
            )
            .expand2(vec2(2.0, 1.5));
            let cr = CornerRadius::same(if tp.use_chamfer { 3 } else { 13 });
            ui.painter().set(
                pill_slot,
                egui::Shape::rect_filled(
                    slide_r,
                    cr,
                    palette::with_alpha(tp.seal_red, if tp.is_light { 26 } else { 38 }),
                ),
            );
        }
        ui.add_space(8.0);
        ui.add_sized(
            vec2(220.0, 24.0),
            TextEdit::singleline(&mut state.team_search).hint_text("按名称 / ID / 角色过滤..."),
        );
    });
    ui.add_space(10.0);

    // 过滤当前可见团队列表
    let q = state.team_search.trim().to_lowercase();
    let filtered: Vec<TeamInstanceItem> = state
        .team_instances
        .iter()
        .filter(|it| {
            let kind_ok = match state.team_filter {
                TeamKindFilter::All => true,
                TeamKindFilter::Swarm => it.kind.eq_ignore_ascii_case("swarm"),
                TeamKindFilter::Committee => it.kind.eq_ignore_ascii_case("committee"),
            };
            let q_ok = q.is_empty()
                || it.id.to_lowercase().contains(&q)
                || it.title.to_lowercase().contains(&q)
                || it.status.to_lowercase().contains(&q);
            kind_ok && q_ok
        })
        .cloned()
        .collect();

    // 若尚未选中但有实例，默认选中第一项并自动拉取明细
    if state.team_selected.is_none() {
        if let Some(first) = filtered.first() {
            state.team_selected = Some((first.kind.clone(), first.id.clone()));
            api.fetch_team_detail(first.kind.clone(), first.id.clone());
        }
    }

    // 6. 主工作区双栏：左列团队列表 + Bento 并发分身墙 | 右列选中实例消息板/DAG/日志与 Steer/Kill 控制台
    let avail_w = ui.available_width();
    let split = avail_w >= 880.0;

    if split {
        let left_w = (avail_w * 0.56).clamp(440.0, 760.0);
        let right_w = (avail_w - left_w - 12.0).max(320.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            ui.allocate_ui_with_layout(
                vec2(left_w, ui.available_height()),
                Layout::top_down(Align::Min),
                |ui| {
                    render_team_left_column(ui, api, state, &filtered, elapsed);
                },
            );
            ui.allocate_ui_with_layout(
                vec2(right_w, ui.available_height()),
                Layout::top_down(Align::Min),
                |ui| {
                    render_team_detail_column(ui, api, state, elapsed);
                },
            );
        });
    } else {
        ScrollArea::vertical()
            .id_salt("team_stacked_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                render_team_left_column(ui, api, state, &filtered, elapsed);
                ui.add_space(10.0);
                render_team_detail_column(ui, api, state, elapsed);
            });
    }
}

fn render_team_left_column(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut PanelsState,
    filtered: &[TeamInstanceItem],
    elapsed: f32,
) {
    let tp = active_palette();
    ScrollArea::vertical()
        .id_salt("team_instances_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if filtered.is_empty() {
                render_empty_glass_notice(
                    ui,
                    IconKind::CommitteeGroup,
                    "当前暂无活跃智能体团队实例 · 在对话中使用 /team 或派发 Swarm / Committee 任务后此处将实时呈现并发分身与 DAG 波次。",
                    tp.seal_red,
                    elapsed,
                );
                return;
            }

            // 1. 团队实例清单
            ui.label(bold_text(
                format!("团队实例 ({})", filtered.len()),
                type_scale::CAPTION,
                tp.text_secondary,
            ));
            ui.add_space(6.0);

            for item in filtered {
                let is_sel = state
                    .team_selected
                    .as_ref()
                    .is_some_and(|(k, id)| k == &item.kind && id == &item.id);
                let accent = kind_accent(&item.kind);
                let st_col = status_accent(&item.status);
                let fill = if is_sel {
                    palette::mix_color(tp.surface_2, accent, 0.14, 240)
                } else {
                    tp.surface_1
                };
                let resp = Frame::NONE
                    .fill(fill)
                    .stroke(Stroke::new(
                        if is_sel { 1.35_f32 } else { 1.0_f32 },
                        if is_sel {
                            palette::with_alpha(accent, 210)
                        } else {
                            palette::with_alpha(tp.hairline, 175)
                        },
                    ))
                    .corner_radius(CornerRadius::same(if tp.use_chamfer { 4 } else { 11 }))
                    .inner_margin(Margin::same(11))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let kind_tag = if item.kind.eq_ignore_ascii_case("committee") {
                                "Committee"
                            } else {
                                "Swarm"
                            };
                            semantic_badge(ui, &tp, kind_tag, accent);
                            ui.label(bold_text(
                                if item.title.trim().is_empty() {
                                    item.id.as_str()
                                } else {
                                    item.title.as_str()
                                },
                                type_scale::BODY - 0.5,
                                tp.text_primary,
                            ));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                status_beacon(
                                    ui,
                                    status_label_zh(&item.status),
                                    st_col,
                                    matches!(
                                        item.status.to_ascii_lowercase().as_str(),
                                        "running" | "working" | "executing" | "active"
                                    ),
                                    elapsed,
                                );
                            });
                        });
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.label(mono_meta(
                                format!(
                                    "ID {} · 分身 {}/{} · 更新 {}",
                                    truncate_chars(&item.id, 14),
                                    item.working_count,
                                    item.members_count.max(item.workers.len()),
                                    short_iso_time(item.updated_at.as_deref().unwrap_or(""))
                                ),
                                type_scale::MICRO,
                                tp.text_muted,
                            ));
                            if item.open_attentions > 0 {
                                semantic_badge(
                                    ui,
                                    &tp,
                                    &format!("告警 {}", item.open_attentions),
                                    tp.semantic_warn,
                                );
                            }
                        });
                    })
                    .response
                    .interact(Sense::click());
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }
                if resp.clicked() {
                    state.team_selected = Some((item.kind.clone(), item.id.clone()));
                    state.team_kill_confirm = None;
                    api.fetch_team_detail(item.kind.clone(), item.id.clone());
                }
                ui.add_space(6.0);
            }

            // 2. Bento 并发分身卡片墙（来自当前选中团队的明细或实例 workers）
            let workers: Vec<TeamWorkerInfo> = state
                .team_detail
                .as_ref()
                .map(|d| d.workers.clone())
                .filter(|w| !w.is_empty())
                .unwrap_or_else(|| {
                    filtered
                        .iter()
                        .find(|it| {
                            state
                                .team_selected
                                .as_ref()
                                .is_some_and(|(k, id)| k == &it.kind && id == &it.id)
                        })
                        .map(|it| it.workers.clone())
                        .unwrap_or_default()
                });

            if !workers.is_empty() {
                ui.add_space(8.0);
                ui.label(bold_text(
                    format!("Bento 并发分身卡片墙 ({} 席)", workers.len()),
                    type_scale::CAPTION,
                    tp.text_primary,
                ));
                ui.add_space(6.0);

                for pair in workers.chunks(2) {
                    ui.columns(2, |cols| {
                        for (c_idx, worker) in pair.iter().enumerate() {
                            render_worker_bento_card(&mut cols[c_idx], worker, state, elapsed);
                        }
                    });
                    ui.add_space(6.0);
                }
            }
        });
}

fn render_worker_bento_card(
    ui: &mut Ui,
    w: &TeamWorkerInfo,
    state: &mut PanelsState,
    elapsed: f32,
) {
    let tp = active_palette();
    let col = status_accent(&w.status);
    let is_target = state.team_steer_target.as_deref() == Some(w.name.as_str());
    let is_running = matches!(
        w.status.trim().to_ascii_lowercase().as_str(),
        "running" | "working" | "active"
    );

    let resp = Frame::NONE
        .fill(if is_target {
            palette::mix_color(tp.surface_2, col, 0.14, 240)
        } else {
            tp.surface_1
        })
        .stroke(Stroke::new(
            if is_target { 1.3_f32 } else { 1.0_f32 },
            palette::with_alpha(col, if is_target { 210 } else { 120 }),
        ))
        .corner_radius(CornerRadius::same(if tp.use_chamfer { 4 } else { 10 }))
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (dr, _) = ui.allocate_exact_size(vec2(10.0, 14.0), Sense::hover());
                if is_running {
                    let p = 0.5 + 0.5 * (elapsed * 4.2).sin();
                    ui.painter().circle_filled(
                        dr.center(),
                        4.8 + p * 1.6,
                        palette::with_alpha(col, 68),
                    );
                }
                ui.painter().circle_filled(dr.center(), 3.0, col);
                let title = if w.role.trim().is_empty() {
                    w.name.as_str()
                } else {
                    w.role.as_str()
                };
                ui.label(bold_text(
                    truncate_chars(title, 18),
                    type_scale::CAPTION,
                    tp.text_primary,
                ));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    semantic_badge(ui, &tp, status_label_zh(&w.status), col);
                });
            });

            ui.add_space(4.0);
            let dur_txt = if w.elapsed_ms >= 1000 {
                format!("{:.1}s", w.elapsed_ms as f64 / 1000.0)
            } else if w.elapsed_ms > 0 {
                format!("{}ms", w.elapsed_ms)
            } else {
                "-".to_string()
            };
            ui.label(mono_meta(
                format!(
                    "{} · {} · {}",
                    w.host
                        .as_deref()
                        .filter(|s| !s.is_empty())
                        .unwrap_or("local"),
                    w.model
                        .as_deref()
                        .filter(|s| !s.is_empty())
                        .unwrap_or("default"),
                    dur_txt
                ),
                type_scale::MICRO,
                tp.text_muted,
            ));

            if let Some(summary) = w
                .last_output_summary
                .as_deref()
                .filter(|s| !s.trim().is_empty())
            {
                ui.add_space(4.0);
                ui.label(
                    RichText::new(truncate_chars(summary, 72))
                        .size(type_scale::MICRO)
                        .color(tp.text_secondary),
                );
            }
        })
        .response
        .interact(Sense::click());

    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if resp.clicked() {
        if is_target {
            state.team_steer_target = None;
        } else {
            state.team_steer_target = Some(w.name.clone());
        }
    }
}

fn render_team_detail_column(ui: &mut Ui, api: &ApiHub, state: &mut PanelsState, elapsed: f32) {
    let tp = active_palette();
    let Some((sel_kind, sel_id)) = state.team_selected.clone() else {
        render_empty_glass_notice(
            ui,
            IconKind::Layers,
            "未选择团队实例 · 在左侧点击任意 Swarm 编队或 Committee 委员会，即可查看实时消息板、DAG 状态机与 Steer 纠偏面板。",
            tp.accent_secondary,
            elapsed,
        );
        return;
    };

    let accent = kind_accent(&sel_kind);
    block_card(ui, &tp, Some(accent), |ui| {
        // 顶行：实例标题 + 二次确认 Kill 按钮
        let detail_title = state
            .team_detail
            .as_ref()
            .and_then(|d| {
                if !d.title.trim().is_empty() {
                    Some(d.title.as_str())
                } else {
                    None
                }
            })
            .unwrap_or(sel_id.as_str());

        ui.horizontal_wrapped(|ui| {
            semantic_badge(
                ui,
                &tp,
                if sel_kind.eq_ignore_ascii_case("committee") {
                    "Committee"
                } else {
                    "Swarm"
                },
                accent,
            );
            ui.label(bold_text(
                truncate_chars(detail_title, 28),
                type_scale::SUBTITLE,
                tp.text_primary,
            ));

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let confirm_key = format!(
                    "{}:{}:{}",
                    sel_kind,
                    sel_id,
                    state.team_steer_target.as_deref().unwrap_or("ALL")
                );
                let confirming = state.team_kill_confirm.as_deref() == Some(confirm_key.as_str());
                if confirming {
                    if action_pill_button(
                        ui,
                        Some(IconKind::Error),
                        "确认终止",
                        tp.semantic_err,
                        true,
                        elapsed,
                    )
                    .clicked()
                    {
                        let target = state.team_steer_target.clone();
                        let kill_all = target.is_none();
                        api.kill_team_instance(sel_kind.clone(), sel_id.clone(), target, kill_all);
                        state.team_kill_confirm = None;
                    }
                    if action_pill_button(ui, None, "取消", tp.text_secondary, false, elapsed)
                        .clicked()
                    {
                        state.team_kill_confirm = None;
                    }
                } else {
                    let lbl = if let Some(tgt) = &state.team_steer_target {
                        format!("终止 {}", truncate_chars(tgt, 10))
                    } else {
                        "终止团队".to_string()
                    };
                    if action_pill_button(
                        ui,
                        Some(IconKind::Error),
                        &lbl,
                        tp.semantic_err,
                        false,
                        elapsed,
                    )
                    .clicked()
                    {
                        state.team_kill_confirm = Some(confirm_key);
                    }
                }
            });
        });

        ui.add_space(8.0);

        // 行内 Steer 纠偏输入框
        ui.horizontal(|ui| {
            let tgt_lbl = state
                .team_steer_target
                .as_deref()
                .map(|t| format!("定向: {}", truncate_chars(t, 12)))
                .unwrap_or_else(|| "全员广播".to_string());
            semantic_badge(ui, &tp, &tgt_lbl, tp.accent_primary);
            if state.team_steer_target.is_some()
                && micro_pill_button(ui, "切回全员", tp.text_secondary, false).clicked()
            {
                state.team_steer_target = None;
            }
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let input_w = (ui.available_width() - 96.0).max(140.0);
            ui.add_sized(
                vec2(input_w, 28.0),
                TextEdit::singleline(&mut state.team_steer_input)
                    .hint_text("输入 Steer 纠偏指令 (如聚焦某模块、停止重试)..."),
            );
            if action_pill_button(
                ui,
                Some(IconKind::Sparkles),
                if state.team_action_busy {
                    "发送中..."
                } else {
                    "发送 Steer"
                },
                tp.accent_primary,
                true,
                elapsed,
            )
            .clicked()
                && !state.team_action_busy
                && !state.team_steer_input.trim().is_empty()
            {
                state.team_action_busy = true;
                let text = state.team_steer_input.trim().to_string();
                let target = state.team_steer_target.clone();
                let broadcast = target.is_none();
                api.steer_team_instance(sel_kind.clone(), sel_id.clone(), text, target, broadcast);
                state.team_steer_input.clear();
            }
        });

        ui.add_space(10.0);

        // 实时消息板 / DAG / 日志流
        ScrollArea::vertical()
            .id_salt("team_detail_log_scroll")
            .max_height(420.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                let Some(detail) = &state.team_detail else {
                    ui.label(
                        RichText::new("正在拉取团队明细与实时消息流...")
                            .size(type_scale::CAPTION)
                            .color(tp.text_muted),
                    );
                    return;
                };

                // DAG 阶段与状态机节点条
                if let Some(phase) = detail.phase.as_deref().filter(|s| !s.trim().is_empty()) {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(bold_text(
                            "当前状态机阶段:",
                            type_scale::MICRO,
                            tp.text_secondary,
                        ));
                        semantic_badge(ui, &tp, phase, status_accent(phase));
                    });
                    ui.add_space(6.0);
                }

                let dag_nodes = detail
                    .dag
                    .as_ref()
                    .map(|d| d.nodes.as_slice())
                    .unwrap_or(&[]);
                if !dag_nodes.is_empty() {
                    ui.label(bold_text(
                        format!("DAG 任务节点 ({})", dag_nodes.len()),
                        type_scale::CAPTION,
                        tp.text_primary,
                    ));
                    ui.add_space(4.0);
                    for node in dag_nodes {
                        let nc = status_accent(&node.status);
                        ui.horizontal_wrapped(|ui| {
                            let (r, _) = ui.allocate_exact_size(vec2(8.0, 14.0), Sense::hover());
                            ui.painter().circle_filled(r.center(), 2.8, nc);
                            ui.label(bold_text(
                                if node.title.is_empty() {
                                    node.id.as_str()
                                } else {
                                    node.title.as_str()
                                },
                                type_scale::MICRO,
                                tp.text_primary,
                            ));
                            semantic_badge(ui, &tp, status_label_zh(&node.status), nc);
                            if !node.owner_member.is_empty() {
                                ui.label(mono_meta(
                                    &node.owner_member,
                                    type_scale::MICRO,
                                    tp.text_muted,
                                ));
                            }
                        });
                    }
                    ui.add_space(8.0);
                }

                // 实时公告板与日志流
                let combined_logs: Vec<&crate::models::TeamLogEntry> =
                    if !detail.recent_logs.is_empty() {
                        detail.recent_logs.iter().collect()
                    } else {
                        detail.board.iter().collect()
                    };
                ui.label(bold_text(
                    format!("实时消息板与日志流 ({})", combined_logs.len()),
                    type_scale::CAPTION,
                    tp.text_primary,
                ));
                ui.add_space(4.0);

                if combined_logs.is_empty() {
                    ui.label(
                        RichText::new("暂无实时消息或日志记录")
                            .size(type_scale::CAPTION)
                            .color(tp.text_muted),
                    );
                } else {
                    for entry in combined_logs.iter().rev().take(40) {
                        let lc = if entry.kind.to_ascii_lowercase().contains("error")
                            || entry.kind.to_ascii_lowercase().contains("fail")
                        {
                            tp.semantic_err
                        } else if entry.kind.to_ascii_lowercase().contains("warn")
                            || entry.kind.to_ascii_lowercase().contains("attention")
                        {
                            tp.semantic_warn
                        } else {
                            tp.accent_secondary
                        };
                        let sender = entry
                            .agent
                            .as_deref()
                            .or(entry.worker_name.as_deref())
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or(if entry.source.is_empty() {
                                "system"
                            } else {
                                entry.source.as_str()
                            });
                        let ts_str = entry.at.as_deref().or(entry.time.as_deref()).unwrap_or("");
                        Frame::NONE
                            .fill(palette::with_alpha(tp.surface_2, 185))
                            .corner_radius(CornerRadius::same(7))
                            .inner_margin(Margin::symmetric(8, 5))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(bold_text(sender, type_scale::MICRO, lc));
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.label(mono_meta(
                                            short_iso_time(ts_str),
                                            type_scale::MICRO,
                                            tp.text_muted,
                                        ));
                                    });
                                });
                                ui.label(
                                    RichText::new(&entry.text)
                                        .size(type_scale::CAPTION)
                                        .color(tp.text_primary),
                                );
                            });
                        ui.add_space(4.0);
                    }
                }
            });
    });
}
