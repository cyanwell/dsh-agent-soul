use crate::api::{ApiHub, EchoSurface, SearchMode};
use crate::models::EchoNeighborItem;
use crate::panels::{
    build_highlighted_job, echo_v3_observatory, filter_chip, non_empty_opt, render_chip_badge,
    render_empty_glass_notice, render_inline_icon, render_semantic_accent_card,
    themed_glass_card, PanelsState,
};
use crate::theme::{active_palette, palette};
use crate::ui_kit::{action_pill_button, status_beacon, IconKind};
use egui::{
    vec2, Align, Color32, CornerRadius, Frame, Layout, Margin, Rect, RichText, ScrollArea, Sense,
    Stroke, Ui,
};

// ════════════════════════════════════════════════════════════════════════════
// 子页 1：真 ECHO 检索引擎
// ════════════════════════════════════════════════════════════════════════════

pub(super) fn render_echo_search_subtab(ui: &mut Ui, api: &ApiHub, state: &mut PanelsState, elapsed: f32) {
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
    ScrollArea::vertical().scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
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
                                    render_chip_badge(ui,echo_v3_observatory::route_label(role,degraded),tp.accent_primary);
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

        ScrollArea::vertical().scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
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
