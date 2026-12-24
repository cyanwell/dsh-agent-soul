use crate::api::ApiHub;
use crate::models::LedgerAppendRequest;
use crate::panels::{
    filter_chip, ledger_type_color, ledger_type_label, ledger_types, non_empty_opt,
    render_chip_badge, render_empty_glass_notice, render_icon_disc, render_inline_icon,
    render_section_title, render_semantic_accent_card, themed_glass_card, truncate_chars,
    PanelsState,
};
use crate::theme::{active_palette, palette};
use crate::ui_kit::{action_pill_button, status_beacon, IconKind};
use egui::{vec2, Align, CornerRadius, Frame, Layout, Margin, RichText, ScrollArea, Stroke, Ui};

// ════════════════════════════════════════════════════════════════════════════
// 子页 3：《墨》SQLite 主动记忆
// ════════════════════════════════════════════════════════════════════════════

pub(super) fn render_echo_ledger_subtab(ui: &mut Ui, api: &ApiHub, state: &mut PanelsState, elapsed: f32) {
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
    ScrollArea::vertical().scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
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

            ScrollArea::vertical().scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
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
