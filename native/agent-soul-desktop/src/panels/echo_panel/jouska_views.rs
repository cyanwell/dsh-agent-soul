use super::v452_lenses::{
    extract_huanqi_epoch_handoff, extract_jouska_round_receipt, paint_jouska_vertical_weave,
    render_huanqi_epoch_handoff_strip_card, render_v452_echo_pulse_and_huanqi_lenses,
};
use super::{activate_echo_subtab, paint_echo_blade_tab, refresh_jouska_axis};
use crate::api::ApiHub;
use crate::panels::{
    ledger_type_color, ledger_type_label, ledger_types, render_chip_badge, truncate_chars,
    EchoSubTab, JouskaMemoryAxis, PanelsState,
};
use crate::theme::{active_palette, palette};
use crate::ui_kit::{action_pill_button, IconKind};
use egui::{
    pos2, vec2, Align, Color32, CornerRadius, Frame, Layout, Margin, RichText, ScrollArea, Sense,
    Stroke, Ui,
};

/// 视图 A：本轮想起（三段虚线织线时间线：检索命中 → 进入上下文 → 回复引用）。
pub(super) fn render_jouska_round_recall_view(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut PanelsState,
    elapsed: f32,
) {
    let tp = active_palette();
    state.refresh_memory_receipt();
    let receipt = extract_jouska_round_receipt(state);
    let mut jump_ptr: Option<(String, Option<String>)> = None;

    ScrollArea::vertical().scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
        .id_salt("jouska_round_recall_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(crate::ui_kit::bold_text("本轮想起", 22.0, tp.text_primary));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if action_pill_button(
                        ui,
                        Some(IconKind::SearchEcho),
                        "前往统一检索",
                        tp.accent_secondary,
                        false,
                        elapsed,
                    )
                    .clicked()
                    {
                        activate_echo_subtab(api, state, EchoSubTab::Search);
                    }
                    if action_pill_button(
                        ui,
                        Some(IconKind::VitalPulse),
                        "刷新回执",
                        tp.seal_red,
                        false,
                        elapsed,
                    )
                    .clicked()
                    {
                        api.fetch_echo_last_turn_receipt();
                        refresh_jouska_axis(api, state, JouskaMemoryAxis::RoundRecall);
                    }
                });
            });
            ui.add_space(4.0);
            ui.label(
                RichText::new(receipt.summary_line.as_str())
                    .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                    .color(tp.text_secondary),
            );
            ui.add_space(8.0);
            // 去盒化通体状态轨：三段回执一屏即览，零卡片套娃
            let search_val = if receipt.search_verified {
                format!("{:02} 命中", receipt.search_hits.len())
            } else {
                "未取证".to_string()
            };
            let ctx_val = if receipt.context_verified {
                receipt.context_badge.clone()
            } else {
                "未取证".to_string()
            };
            let cit_val = if receipt.citation_verified {
                format!("{:02} 引用", receipt.citations.len())
            } else {
                "未取证".to_string()
            };
            crate::ui_kit::unified_status_rail(
                ui,
                &tp,
                &[
                    (
                        "01 检索命中",
                        search_val.as_str(),
                        if receipt.search_verified { "已取证" } else { "待回合" },
                        if receipt.search_verified { tp.semantic_ok } else { tp.text_muted },
                    ),
                    (
                        "02 进入上下文",
                        ctx_val.as_str(),
                        if receipt.context_verified { "随模送出" } else { "暂无预算" },
                        if receipt.context_verified { tp.accent_primary } else { tp.text_muted },
                    ),
                    (
                        "03 回复引用",
                        cit_val.as_str(),
                        if receipt.citation_verified { "可回溯" } else { "待核验" },
                        if receipt.citation_verified { tp.accent_warm } else { tp.text_muted },
                    ),
                ],
            );
            ui.add_space(10.0);

            let sheet_bg = palette::with_alpha(tp.surface_1, if tp.is_light { 240 } else { 208 });
            let thread_col = tp.seal_red;
            let mut node_ys: Vec<f32> = Vec::with_capacity(3);
            let card_cr = if tp.use_chamfer {
                CornerRadius::same(2)
            } else {
                CornerRadius::same(tp.chip_radius().max(6))
            };

            let frame_resp = Frame::NONE
                .fill(sheet_bg)
                .stroke(Stroke::new(0.85_f32, palette::with_alpha(tp.hairline, 128)))
                .corner_radius(card_cr)
                .inner_margin(Margin {
                    left: 34,
                    right: 20,
                    top: 16,
                    bottom: 16,
                })
                .show(ui, |ui| {
                    ui.set_min_width((ui.available_width() - 4.0).max(220.0));

                    // ── 段 1：检索命中 ──
                    let s1_top = ui.cursor().min.y;
                    node_ys.push(s1_top + 11.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(crate::ui_kit::bold_text("检索命中", 15.0, tp.text_primary));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            render_chip_badge(
                                ui,
                                &receipt.search_badge,
                                if receipt.search_verified {
                                    tp.semantic_ok
                                } else {
                                    tp.seal_red
                                },
                            );
                        });
                    });
                    ui.add_space(3.0);
                    ui.label(
                        RichText::new("这一回合找到的记忆条目及来源指针 / 版本。")
                            .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                            .color(tp.text_muted),
                    );
                    if !receipt.search_hits.is_empty() {
                        ui.add_space(6.0);
                        for hit in &receipt.search_hits {
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                if !hit.ptr.is_empty() {
                                    ui.label(crate::ui_kit::mono_meta(
                                        &hit.ptr,
                                        crate::theme::scaled_px(crate::theme::type_scale::CAPTION),
                                        tp.accent_secondary,
                                    ));
                                }
                                render_chip_badge(ui, &hit.version_tag, tp.accent_primary);
                                if !hit.ptr.is_empty()
                                    && crate::ui_kit::micro_pill_button(
                                        ui,
                                        "查看原文",
                                        tp.accent_secondary,
                                        false,
                                    )
                                    .clicked()
                                {
                                    jump_ptr = Some((hit.ptr.clone(), hit.source_id.clone()));
                                }
                            });
                            if !hit.snippet.is_empty() {
                                ui.label(
                                    RichText::new(hit.snippet.as_str())
                                        .size(crate::theme::scaled_px(
                                            crate::theme::type_scale::CAPTION,
                                        ))
                                        .color(tp.text_secondary),
                                );
                            }
                            ui.add_space(4.0);
                        }
                    }

                    ui.add_space(10.0);
                    crate::ui_kit::stitch_divider(ui, &tp);
                    ui.add_space(10.0);

                    // ── 段 2：进入上下文 ──
                    let s2_top = ui.cursor().min.y;
                    node_ys.push(s2_top + 11.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(crate::ui_kit::bold_text(
                            "进入上下文",
                            15.0,
                            tp.text_primary,
                        ));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            render_chip_badge(
                                ui,
                                &receipt.context_badge,
                                if receipt.context_verified {
                                    tp.semantic_ok
                                } else {
                                    tp.seal_red
                                },
                            );
                        });
                    });
                    ui.add_space(3.0);
                    ui.label(
                        RichText::new("实际随模型请求送出的记忆条数与预算。")
                            .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                            .color(tp.text_muted),
                    );
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(receipt.context_detail.as_str())
                            .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                            .color(if receipt.context_verified {
                                tp.text_primary
                            } else {
                                tp.text_secondary
                            }),
                    );

                    ui.add_space(10.0);
                    crate::ui_kit::stitch_divider(ui, &tp);
                    ui.add_space(10.0);

                    // ── 段 3：回复引用 ──
                    let s3_top = ui.cursor().min.y;
                    node_ys.push(s3_top + 11.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(crate::ui_kit::bold_text("回复引用", 15.0, tp.text_primary));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            render_chip_badge(
                                ui,
                                &receipt.citation_badge,
                                if receipt.citation_verified {
                                    tp.semantic_ok
                                } else {
                                    tp.seal_red
                                },
                            );
                        });
                    });
                    ui.add_space(3.0);
                    ui.label(
                        RichText::new("回复中能回溯到来源的引用，点击门牌跳转查看一手原文。")
                            .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                            .color(tp.text_muted),
                    );
                    if !receipt.citations.is_empty() {
                        ui.add_space(6.0);
                        for cit in &receipt.citations {
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                ui.label(crate::ui_kit::mono_meta(
                                    &cit.ptr,
                                    crate::theme::scaled_px(crate::theme::type_scale::CAPTION),
                                    tp.semantic_ok,
                                ));
                                render_chip_badge(ui, &cit.version_tag, tp.semantic_ok);
                                if crate::ui_kit::micro_pill_button(
                                    ui,
                                    "查看原文",
                                    tp.accent_secondary,
                                    true,
                                )
                                .clicked()
                                {
                                    jump_ptr = Some((cit.ptr.clone(), cit.source_id.clone()));
                                }
                            });
                            if !cit.snippet.is_empty() {
                                ui.label(
                                    RichText::new(cit.snippet.as_str())
                                        .size(crate::theme::scaled_px(
                                            crate::theme::type_scale::CAPTION,
                                        ))
                                        .color(tp.text_secondary),
                                );
                            }
                            ui.add_space(4.0);
                        }
                    }
                });

            // 绘制 JOUSKA 垂直虚线织线 + 空心圆环节点 + ION 320ms 单次回溯显影（静息 0Hz）
            let weave_x = frame_resp.response.rect.left() + 16.0;
            let mut sig: u64 = 1;
            for b in receipt.summary_line.bytes().take(64) {
                sig = sig.wrapping_mul(131).wrapping_add(b as u64);
            }
            sig = sig
                .wrapping_mul(31)
                .wrapping_add(receipt.search_hits.len() as u64)
                .wrapping_mul(31)
                .wrapping_add(receipt.citations.len() as u64)
                .wrapping_add(if receipt.search_verified { 7 } else { 0 })
                .wrapping_add(if receipt.citation_verified { 19 } else { 0 });
            let recall_t = crate::ui_motion::oneshot_progress(
                ui.ctx(),
                egui::Id::new("echo_jouska_recall_320ms"),
                sig.max(1),
                crate::ui_motion::ION_RECALL_SEC,
            );
            paint_jouska_vertical_weave(ui.painter(), weave_x, &node_ys, thread_col, sheet_bg);
            if recall_t > 0.01 && recall_t < 0.995 && node_ys.len() >= 2 {
                let top_y = node_ys[0];
                let bot_y = *node_ys.last().unwrap_or(&top_y);
                let sweep_y = top_y + (bot_y - top_y) * crate::ui_motion::cubic_ion_ease(recall_t);
                let glow_a = ((1.0 - recall_t) * 180.0).round().clamp(0.0, 255.0) as u8;
                ui.painter().line_segment(
                    [pos2(weave_x, top_y), pos2(weave_x, sweep_y)],
                    Stroke::new(2.0_f32, palette::with_alpha(tp.accent_secondary, glow_a)),
                );
            }
            if receipt.search_verified && !node_ys.is_empty() {
                let ring_t = crate::ui_motion::oneshot_ring_progress(
                    ui.ctx(),
                    egui::Id::new("echo_jouska_ring_640ms"),
                    sig.max(1),
                );
                if ring_t > 0.001 && ring_t < 0.999 {
                    crate::ui_kit::paint_star_gold_ripple(
                        ui.painter(),
                        pos2(weave_x, node_ys[0]),
                        6.0,
                        ring_t,
                    );
                }
            }

            render_v452_echo_pulse_and_huanqi_lenses(ui, state, sheet_bg);
        });

    if let Some((ptr, source_id)) = jump_ptr {
        state.open_echo_evidence(api, ptr, source_id);
    }
}

/// 从 `state.echo_topic_card`（`GET /api/echo/topic-card`）抽取真实话题卡条目与状态计数。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct TopicCardEntryView {
    pub(super) topic: String,
    pub(super) state: String,
    pub(super) values: Vec<String>,
    pub(super) pointers: Vec<String>,
    pub(super) active_items: Vec<(String, Vec<String>, Option<String>)>,
    pub(super) proposed_items: Vec<(String, Vec<String>, Option<String>)>,
    pub(super) withdrawn_items: Vec<(String, Vec<String>, Option<String>)>,
    pub(super) unresolved_items: Vec<(String, Vec<String>, Option<String>)>,
}

pub(super) fn extract_topic_card_views(
    val: Option<&serde_json::Value>,
) -> Option<(Vec<TopicCardEntryView>, [u64; 5])> {
    let root = val?;
    if root.get("ok").and_then(serde_json::Value::as_bool) != Some(true) {
        return None;
    }
    let items_arr = root.get("items").and_then(serde_json::Value::as_array)?;
    let counts_obj = root.get("counts");
    let count_of = |k: &str| -> u64 {
        counts_obj
            .and_then(|c| c.get(k))
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0)
    };
    let counts = [
        count_of("active"),
        count_of("proposed"),
        count_of("withdrawn"),
        count_of("unresolved"),
        count_of("conflict"),
    ];
    let parse_bucket =
        |by_status: Option<&serde_json::Value>, key: &str| -> Vec<(String, Vec<String>, Option<String>)> {
            by_status
                .and_then(|b| b.get(key))
                .and_then(serde_json::Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|row| {
                            let v = row
                                .get("value")
                                .or_else(|| row.get("text"))
                                .and_then(serde_json::Value::as_str)?
                                .trim()
                                .to_string();
                            if v.is_empty() {
                                return None;
                            }
                            let ptrs: Vec<String> = row
                                .get("pointers")
                                .and_then(serde_json::Value::as_array)
                                .map(|p| {
                                    p.iter()
                                        .filter_map(serde_json::Value::as_str)
                                        .map(str::to_string)
                                        .collect()
                                })
                                .unwrap_or_default();
                            let durability = row
                                .get("durability")
                                .or_else(|| row.get("handleStatus"))
                                .and_then(serde_json::Value::as_str)
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .map(str::to_string);
                            Some((v, ptrs, durability))
                        })
                        .collect()
                })
                .unwrap_or_default()
        };
    let mut views = Vec::with_capacity(items_arr.len());
    for item in items_arr {
        let topic = item
            .get("topic")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        if topic.is_empty() {
            continue;
        }
        let st = item
            .get("state")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("unresolved")
            .to_string();
        let values: Vec<String> = item
            .get("values")
            .and_then(serde_json::Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(serde_json::Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let pointers: Vec<String> = item
            .get("pointers")
            .and_then(serde_json::Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(serde_json::Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let by_status = item.get("byStatus");
        views.push(TopicCardEntryView {
            topic,
            state: st,
            values,
            pointers,
            active_items: parse_bucket(by_status, "active"),
            proposed_items: parse_bucket(by_status, "proposed"),
            withdrawn_items: parse_bucket(by_status, "withdrawn"),
            unresolved_items: parse_bucket(by_status, "unresolved"),
        });
    }
    Some((views, counts))
}

fn topic_card_state_meta(state: &str) -> (&'static str, Color32) {
    let tp = active_palette();
    match state {
        "conflict" => ("冲突并列", tp.seal_red),
        "active" => ("生效", tp.semantic_ok),
        "proposed" => ("提议", tp.accent_secondary),
        "withdrawn" => ("已撤回", tp.text_muted),
        _ => ("未决", tp.semantic_warn),
    }
}

/// 视图 B：主题线（优先消费 `/api/echo/topic-card` 展示 active/proposed/withdrawn/unresolved 冲突并列卡；回退《墨》台账）。
pub(super) fn render_jouska_topics_view(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut PanelsState,
    elapsed: f32,
) {
    let tp = active_palette();
    let mut jump_ptr: Option<(String, Option<String>)> = None;
    let topic_card = extract_topic_card_views(state.echo_topic_card.as_ref());

    ScrollArea::vertical().scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
        .id_salt("jouska_topics_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(crate::ui_kit::bold_text("主题线", 22.0, tp.text_primary));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if action_pill_button(
                        ui,
                        Some(IconKind::RefreshSync),
                        if state.ledger_loading {
                            "同步中..."
                        } else {
                            "刷新话题卡与《墨》"
                        },
                        tp.accent_primary,
                        false,
                        elapsed,
                    )
                    .clicked()
                    {
                        api.fetch_echo_topic_card(None);
                        refresh_jouska_axis(api, state, JouskaMemoryAxis::Topics);
                    }
                });
            });
            ui.add_space(4.0);
            ui.label(
                RichText::new("按主题与状态查看只读话题卡（生效 / 提议 / 已撤回 / 未决与冲突并列）及出处门牌。")
                    .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                    .color(tp.text_secondary),
            );
            ui.add_space(10.0);

            let sheet_bg = palette::with_alpha(tp.surface_1, if tp.is_light { 244 } else { 220 });
            let font_px = crate::theme::scaled_px(crate::theme::type_scale::CAPTION);

            // ── 优先分支：消费真实 /api/echo/topic-card 投影（支持冲突并列卡）──
            if let Some((cards, counts)) = topic_card {
                Frame::NONE
                    .fill(sheet_bg)
                    .stroke(Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 180)))
                    .corner_radius(CornerRadius::same(4))
                    .inner_margin(Margin::same(16))
                    .show(ui, |ui| {
                        ui.set_min_width((ui.available_width() - 4.0).max(220.0));
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                            render_chip_badge(ui, "来源 · /api/echo/topic-card", tp.accent_primary);
                            for (key, lbl, col) in [
                                ("all", format!("全部 ({})", cards.len()), tp.accent_primary),
                                ("conflict", format!("冲突并列 ({})", counts[4]), tp.seal_red),
                                ("active", format!("生效 ({})", counts[0]), tp.semantic_ok),
                                ("proposed", format!("提议 ({})", counts[1]), tp.accent_secondary),
                                ("withdrawn", format!("已撤回 ({})", counts[2]), tp.text_muted),
                                ("unresolved", format!("未决 ({})", counts[3]), tp.semantic_warn),
                            ] {
                                let active = state.echo_topic_filter == key;
                                if paint_echo_blade_tab(ui, &lbl, active, col, font_px).clicked() {
                                    state.echo_topic_filter = key.to_string();
                                }
                            }
                        });
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("查找主题：").size(font_px).color(tp.text_secondary));
                            let w = (ui.available_width() - 100.0).clamp(160.0, 360.0);
                            Frame::NONE
                                .fill(tp.bg_input)
                                .stroke(Stroke::new(1.0_f32, tp.hairline))
                                .corner_radius(CornerRadius::same(4))
                                .inner_margin(Margin::symmetric(8, 5))
                                .show(ui, |ui| {
                                    ui.add(
                                        egui::TextEdit::singleline(&mut state.echo_topic_search)
                                            .frame(false)
                                            .desired_width(w)
                                            .hint_text("输入主题名、主张内容或门牌..."),
                                    );
                                });
                        });
                        ui.add_space(10.0);

                        let q = state.echo_topic_search.trim().to_ascii_lowercase();
                        let shown: Vec<&TopicCardEntryView> = cards
                            .iter()
                            .filter(|c| {
                                let st_ok = state.echo_topic_filter == "all"
                                    || c.state == state.echo_topic_filter
                                    || (state.echo_topic_filter == "active" && !c.active_items.is_empty())
                                    || (state.echo_topic_filter == "proposed" && !c.proposed_items.is_empty())
                                    || (state.echo_topic_filter == "withdrawn" && !c.withdrawn_items.is_empty())
                                    || (state.echo_topic_filter == "unresolved" && !c.unresolved_items.is_empty());
                                let q_ok = q.is_empty()
                                    || c.topic.to_ascii_lowercase().contains(&q)
                                    || c.values.iter().any(|v| v.to_ascii_lowercase().contains(&q))
                                    || c.pointers.iter().any(|p| p.to_ascii_lowercase().contains(&q));
                                st_ok && q_ok
                            })
                            .collect();

                        ui.label(crate::ui_kit::mono_meta(
                            if shown.is_empty() {
                                "暂无符合条件的话题卡条目。".to_string()
                            } else {
                                format!("{} 个主题，显示 {} 个", shown.len(), shown.len().min(20))
                            },
                            font_px,
                            tp.text_muted,
                        ));

                        if !shown.is_empty() {
                            ui.add_space(8.0);
                            let mut node_ys: Vec<f32> = Vec::new();
                            let list_resp = Frame::NONE
                                .inner_margin(Margin {
                                    left: 22,
                                    right: 4,
                                    top: 2,
                                    bottom: 2,
                                })
                                .show(ui, |ui| {
                                    for (idx, card) in shown.iter().take(20).enumerate() {
                                        if idx > 0 {
                                            paint_subtle_divider(ui, tp.hairline);
                                        }
                                        ui.add_space(6.0);
                                        node_ys.push(ui.cursor().min.y + 10.0);
                                        let (st_lbl, st_col) = topic_card_state_meta(&card.state);
                                        let key = format!("tc-{}", card.topic);
                                        let is_conflict = card.state == "conflict";
                                        let open = is_conflict || state.echo_topic_expanded.contains(&key);

                                        ui.horizontal_wrapped(|ui| {
                                            render_chip_badge(ui, st_lbl, st_col);
                                            let lbl_resp = ui.add(
                                                egui::Label::new(crate::ui_kit::bold_text(
                                                    &card.topic,
                                                    14.5,
                                                    tp.text_primary,
                                                ))
                                                .sense(Sense::click()),
                                            );
                                            if lbl_resp.clicked() && !is_conflict {
                                                if open {
                                                    state.echo_topic_expanded.remove(&key);
                                                } else {
                                                    state.echo_topic_expanded.insert(key.clone());
                                                }
                                            }
                                            if !is_conflict {
                                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                    if paint_echo_blade_tab(
                                                        ui,
                                                        if open { "收起" } else { "展开详情" },
                                                        open,
                                                        tp.text_secondary,
                                                        font_px,
                                                    )
                                                    .clicked()
                                                    {
                                                        if open {
                                                            state.echo_topic_expanded.remove(&key);
                                                        } else {
                                                            state.echo_topic_expanded.insert(key.clone());
                                                        }
                                                    }
                                                });
                                            }
                                        });

                                        if open {
                                            ui.add_space(5.0);
                                            for (bucket_lbl, bucket_col, rows) in [
                                                ("生效 (active)", tp.semantic_ok, &card.active_items),
                                                ("提议 (proposed)", tp.accent_secondary, &card.proposed_items),
                                                ("未决 (unresolved)", tp.semantic_warn, &card.unresolved_items),
                                                ("已撤回 (withdrawn)", tp.text_muted, &card.withdrawn_items),
                                            ] {
                                                if rows.is_empty() {
                                                    continue;
                                                }
                                                for (val_txt, ptrs, durability_opt) in rows {
                                                    ui.horizontal_wrapped(|ui| {
                                                        ui.spacing_mut().item_spacing.x = 8.0;
                                                        render_chip_badge(ui, bucket_lbl, bucket_col);
                                                        if let Some(dur) = durability_opt.as_deref() {
                                                            let (d_lbl, d_col) = match dur {
                                                                "stable" => ("stable", tp.semantic_ok),
                                                                "temporary" => ("temporary", tp.accent_secondary),
                                                                "not_yet_valid" => ("not_yet_valid", tp.semantic_warn),
                                                                "withdrawn" => ("withdrawn", tp.text_muted),
                                                                other => (other, tp.text_secondary),
                                                            };
                                                            render_chip_badge(ui, d_lbl, d_col);
                                                        }
                                                        ui.label(
                                                            RichText::new(val_txt.as_str())
                                                                .size(13.5)
                                                                .color(tp.text_primary),
                                                        );
                                                        if let Some(p) = ptrs.first() {
                                                            if crate::ui_kit::micro_pill_button(
                                                                ui,
                                                                "查看原文",
                                                                tp.accent_secondary,
                                                                false,
                                                            )
                                                            .clicked()
                                                            {
                                                                jump_ptr = Some((p.clone(), None));
                                                            }
                                                        }
                                                    });
                                                }
                                            }
                                            if !card.pointers.is_empty() {
                                                ui.add_space(3.0);
                                                ui.label(crate::ui_kit::mono_meta(
                                                    format!("来源门牌：{}", card.pointers.join(" · ")),
                                                    font_px,
                                                    tp.text_muted,
                                                ));
                                            }
                                        }
                                        ui.add_space(6.0);
                                    }
                                });
                            let weave_x = list_resp.response.rect.left() + 6.0;
                            paint_jouska_vertical_weave(
                                ui.painter(),
                                weave_x,
                                &node_ys,
                                tp.seal_red,
                                sheet_bg,
                            );
                        }
                    });
                return;
            }

            // ── 回退分支：《墨》台账主题筛选按钮组 + 搜索输入框 ────────────────
            Frame::NONE
                .fill(sheet_bg)
                .stroke(Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 180)))
                .corner_radius(CornerRadius::same(4))
                .inner_margin(Margin::same(16))
                .show(ui, |ui| {
                    ui.set_min_width((ui.available_width() - 4.0).max(220.0));
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                        ui.label(
                            RichText::new("主题：")
                                .size(font_px)
                                .color(tp.text_muted),
                        );
                        let all_active = state.echo_topic_filter == "all";
                        if paint_echo_blade_tab(ui, "全部主题", all_active, tp.accent_primary, font_px)
                            .clicked()
                        {
                            state.echo_topic_filter = "all".to_string();
                        }
                        for (ty, label, col) in ledger_types() {
                            let active = state.echo_topic_filter == ty;
                            if paint_echo_blade_tab(ui, label, active, col, font_px).clicked() {
                                state.echo_topic_filter = ty.to_string();
                            }
                        }
                    });
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("查找节点：")
                                .size(font_px)
                                .color(tp.text_secondary),
                        );
                        let w = (ui.available_width() - 100.0).clamp(160.0, 360.0);
                        Frame::NONE
                            .fill(tp.bg_input)
                            .stroke(Stroke::new(1.0_f32, tp.hairline))
                            .corner_radius(CornerRadius::same(4))
                            .inner_margin(Margin::symmetric(8, 5))
                            .show(ui, |ui| {
                                ui.add(
                                    egui::TextEdit::singleline(&mut state.echo_topic_search)
                                        .frame(false)
                                        .desired_width(w)
                                        .hint_text("输入关键词过滤标题、正文或门牌来源..."),
                                );
                            });
                    });
                    ui.add_space(10.0);

                    let q = state.echo_topic_search.trim().to_ascii_lowercase();
                    let filtered: Vec<_> = state
                        .ledger_items
                        .iter()
                        .filter(|item| {
                            let ty_ok = state.echo_topic_filter == "all"
                                || item.r#type.eq_ignore_ascii_case(&state.echo_topic_filter);
                            let q_ok = q.is_empty()
                                || item.text.to_ascii_lowercase().contains(&q)
                                || item.r#type.to_ascii_lowercase().contains(&q)
                                || item
                                    .r#ref
                                    .as_deref()
                                    .is_some_and(|r| r.to_ascii_lowercase().contains(&q))
                                || item.source_label().to_ascii_lowercase().contains(&q);
                            ty_ok && q_ok
                        })
                        .cloned()
                        .collect();

                    ui.label(crate::ui_kit::mono_meta(
                        if filtered.is_empty() {
                            if state.ledger_items.is_empty() {
                                "暂无已加载主题节点（可点击右上角「同步《墨》主题节点」拉取真实记录）".to_string()
                            } else {
                                "没有符合当前筛选或关键词条件的主题节点。".to_string()
                            }
                        } else {
                            format!("{} 条节点，显示 {} 条", filtered.len(), filtered.len().min(20))
                        },
                        font_px,
                        tp.text_muted,
                    ));

                    if !filtered.is_empty() {
                        ui.add_space(8.0);
                        let mut node_ys: Vec<f32> = Vec::new();
                        let list_resp = Frame::NONE
                            .inner_margin(Margin {
                                left: 22,
                                right: 4,
                                top: 2,
                                bottom: 2,
                            })
                            .show(ui, |ui| {
                                for (idx, item) in filtered.iter().take(20).enumerate() {
                                    if idx > 0 {
                                        paint_subtle_divider(ui, tp.hairline);
                                    }
                                    ui.add_space(6.0);
                                    let row_y = ui.cursor().min.y + 10.0;
                                    node_ys.push(row_y);

                                    let key = format!("mo-{}", item.row_id);
                                    let open = state.echo_topic_expanded.contains(&key);
                                    let ty_col = ledger_type_color(&item.r#type);
                                    let title = truncate_chars(&item.text, 64);

                                    ui.horizontal_wrapped(|ui| {
                                        render_chip_badge(
                                            ui,
                                            ledger_type_label(&item.r#type),
                                            ty_col,
                                        );
                                        let lbl_resp = ui.add(
                                            egui::Label::new(crate::ui_kit::bold_text(
                                                title,
                                                14.0,
                                                tp.accent_secondary,
                                            ))
                                            .sense(Sense::click()),
                                        );
                                        if lbl_resp.clicked() {
                                            if open {
                                                state.echo_topic_expanded.remove(&key);
                                            } else {
                                                state.echo_topic_expanded.insert(key.clone());
                                            }
                                        }
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            if paint_echo_blade_tab(
                                                ui,
                                                if open { "收起" } else { "展开详情" },
                                                open,
                                                tp.text_secondary,
                                                font_px,
                                            )
                                            .clicked()
                                            {
                                                if open {
                                                    state.echo_topic_expanded.remove(&key);
                                                } else {
                                                    state.echo_topic_expanded.insert(key.clone());
                                                }
                                            }
                                        });
                                    });

                                    if open {
                                        ui.add_space(4.0);
                                        ui.label(
                                            RichText::new(item.text.as_str())
                                                .size(13.5)
                                                .color(tp.text_primary),
                                        );
                                        ui.add_space(3.0);
                                        ui.horizontal_wrapped(|ui| {
                                            let src_meta = format!(
                                                "{} · 版本 #{} · {}",
                                                item.source_label(),
                                                item.row_id,
                                                item.t.as_deref().unwrap_or("时间未记录")
                                            );
                                            ui.label(crate::ui_kit::mono_meta(
                                                src_meta,
                                                font_px,
                                                tp.text_muted,
                                            ));
                                            if let Some(ptr) =
                                                item.r#ref.as_deref().filter(|s| !s.trim().is_empty())
                                            {
                                                if crate::ui_kit::micro_pill_button(
                                                    ui,
                                                    "查看原文",
                                                    tp.accent_secondary,
                                                    false,
                                                )
                                                .clicked()
                                                {
                                                    jump_ptr = Some((ptr.to_string(), None));
                                                }
                                            }
                                        });
                                    }
                                    ui.add_space(6.0);
                                }
                            });
                        let weave_x = list_resp.response.rect.left() + 6.0;
                        paint_jouska_vertical_weave(
                            ui.painter(),
                            weave_x,
                            &node_ys,
                            tp.seal_red,
                            sheet_bg,
                        );
                    }
                });
        });

    if let Some((ptr, source_id)) = jump_ptr {
        state.open_echo_evidence(api, ptr, source_id);
    }
}

/// 视图 C：接班卡（目标 / 已定决策 / 证据 / 剩余条件 / 下一步）。
pub(super) fn render_jouska_handoff_view(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut PanelsState,
    elapsed: f32,
) {
    let tp = active_palette();
    let font_px = crate::theme::scaled_px(crate::theme::type_scale::CAPTION);

    let decisions_from_ledger: Vec<String> = state
        .ledger_items
        .iter()
        .filter(|it| matches!(it.r#type.as_str(), "promise" | "lead" | "fact"))
        .take(3)
        .map(|it| format!("#{} {}", it.row_id, truncate_chars(&it.text, 56)))
        .collect();

    let has_live_evidence = state.ledger_stats.is_some()
        || state.echo_doctor.is_some()
        || state.echo_authority.is_some();

    let target_val = state
        .ledger_stats
        .as_ref()
        .and_then(|s| s.lead.as_deref())
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| "未取证（当前尚未拉取到活跃接班目标）".to_string());

    let decisions_val = if decisions_from_ledger.is_empty() {
        "未取证（同步《墨》台账后将展示已定决策与承诺条目）".to_string()
    } else {
        decisions_from_ledger.join("；")
    };

    let evidence_val = match &state.echo_doctor {
        Some(doc) if doc.ok => format!(
            "ECHO 体检 {}（共 {} 项检查，时间 {}）",
            doc.overall.as_deref().unwrap_or("已核验"),
            doc.checks.len(),
            doc.at.as_deref().unwrap_or("-")
        ),
        Some(doc) => format!(
            "ECHO 体检存在告警（{}）",
            doc.why
                .as_deref()
                .or(doc.error.as_deref())
                .unwrap_or("待核查")
        ),
        None => "未取证（尚未运行本轮只读体检快照）".to_string(),
    };

    let remaining_val = if state.echo_v3.snapshot.is_some() {
        "普通回合自动召回三段回执需在真实对话窗口持续核验，缺失项保持「未取证」。".to_string()
    } else {
        "生产召回钩子与本轮三段回执尚未全部接入，需先完成只读健康快照核对。".to_string()
    };

    let next_val = "同步最新《墨》台账与索引健康状态，确认无断链后继续推进当前主线。".to_string();

    ScrollArea::vertical().scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
        .id_salt("jouska_handoff_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(crate::ui_kit::bold_text("接班卡", 22.0, tp.text_primary));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if action_pill_button(
                        ui,
                        Some(IconKind::RefreshSync),
                        "同步交接证据",
                        tp.accent_secondary,
                        false,
                        elapsed,
                    )
                    .clicked()
                    {
                        refresh_jouska_axis(api, state, JouskaMemoryAxis::Handoff);
                    }
                });
            });
            ui.add_space(4.0);
            ui.label(
                RichText::new("交接范围、已定决策、已验证证据、剩余条件与接手后的第一步。")
                    .size(font_px)
                    .color(tp.text_secondary),
            );
            ui.add_space(12.0);

            let sheet_bg = palette::with_alpha(tp.surface_1, if tp.is_light { 244 } else { 220 });
            Frame::NONE
                .fill(sheet_bg)
                .stroke(Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 180)))
                .corner_radius(CornerRadius::same(4))
                .inner_margin(Margin::same(18))
                .show(ui, |ui| {
                    ui.set_min_width((ui.available_width() - 4.0).max(220.0));
                    ui.horizontal_wrapped(|ui| {
                        ui.label(crate::ui_kit::bold_text(
                            if has_live_evidence {
                                "当前只读交接摘要"
                            } else {
                                "暂无实时交接记录"
                            },
                            16.0,
                            tp.text_primary,
                        ));
                        render_chip_badge(
                            ui,
                            if has_live_evidence {
                                "只读快照已同步"
                            } else {
                                "未取证 · 等待同步"
                            },
                            if has_live_evidence {
                                tp.semantic_ok
                            } else {
                                tp.seal_red
                            },
                        );
                    });
                    ui.add_space(10.0);
                    render_jouska_dl_rows(
                        ui,
                        &[
                            ("目标", target_val.as_str(), tp.text_primary),
                            ("已定决策", decisions_val.as_str(), tp.text_primary),
                            ("证据", evidence_val.as_str(), tp.text_secondary),
                            ("剩余条件", remaining_val.as_str(), tp.semantic_warn),
                            ("下一步", next_val.as_str(), tp.accent_secondary),
                        ],
                    );
                });

            let huanqi = extract_huanqi_epoch_handoff(state);
            ui.add_space(10.0);
            render_huanqi_epoch_handoff_strip_card(ui, &huanqi, sheet_bg);
        });
}

/// 视图 D：索引状态（只读生产健康快照）。
pub(super) fn render_jouska_health_view(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut PanelsState,
    elapsed: f32,
) {
    let tp = active_palette();
    let font_px = crate::theme::scaled_px(crate::theme::type_scale::CAPTION);

    let ledger_row = match &state.ledger_stats {
        Some(st) if st.ok => (
            format!(
                "共 {} 条（实时 {} 条，历史导入 {} 条，只读={}）",
                st.total,
                st.live_count,
                st.imported_count,
                if st.readonly { "是" } else { "否" }
            ),
            tp.semantic_ok,
        ),
        Some(st) => (
            format!(
                "异常（{}）",
                st.error.as_deref().unwrap_or("读取失败")
            ),
            tp.semantic_err,
        ),
        None => ("未取证（尚未读取《墨》统计快照）".to_string(), tp.text_muted),
    };

    let authority_row = match &state.echo_authority {
        Some(a) if a.ok == Some(true) => (
            format!(
                "已就绪（{}）",
                a.issue
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .unwrap_or("权威源一致")
            ),
            tp.semantic_ok,
        ),
        Some(a) => (
            format!(
                "需复查（{}）",
                a.issue
                    .as_deref()
                    .or(a.code.as_deref())
                    .unwrap_or("未就绪")
            ),
            tp.semantic_warn,
        ),
        None => ("未取证".to_string(), tp.text_muted),
    };

    let live_row = match (&state.echo_live, &state.index_status) {
        (Some(lv), Some(idx)) => (
            format!(
                "实时守护：{} · 定时索引：{}（累计 {} 次）",
                if lv.running == Some(true) {
                    "运行中"
                } else {
                    "未运行"
                },
                if idx.enabled { "已启用" } else { "未启用" },
                idx.runs
            ),
            if lv.running == Some(true) || idx.enabled {
                tp.semantic_ok
            } else {
                tp.semantic_warn
            },
        ),
        (Some(lv), None) => (
            format!(
                "实时守护：{}",
                if lv.running == Some(true) {
                    "运行中"
                } else {
                    lv.reason.as_deref().unwrap_or("未运行")
                }
            ),
            tp.text_secondary,
        ),
        (None, Some(idx)) => (
            format!(
                "定时索引：{}（累计 {} 次）",
                if idx.enabled { "已启用" } else { "未启用" },
                idx.runs
            ),
            tp.text_secondary,
        ),
        (None, None) => ("未取证".to_string(), tp.text_muted),
    };

    let checkpoint_row = match &state.echo_sentinel {
        Some(s) if s.ok && s.stale != Some(true) => (
            format!(
                "哨兵对齐（状态 {}）",
                s.state.as_deref().unwrap_or("healthy")
            ),
            tp.semantic_ok,
        ),
        Some(s) => (
            format!(
                "需要复查（{}）",
                s.why
                    .as_deref()
                    .or(s.state.as_deref())
                    .unwrap_or("状态陈旧或异常")
            ),
            tp.semantic_warn,
        ),
        None => ("未取证".to_string(), tp.text_muted),
    };

    let recall_hook_row = if let Some(counters) = state
        .echo_v3
        .snapshot
        .as_ref()
        .and_then(|v| v.pointer("/status/counters"))
    {
        let total = counters
            .get("totalRecalls")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0);
        (
            format!("已检测到观测入口（本次启动累计 {total} 次召回）"),
            tp.semantic_ok,
        )
    } else {
        ("生产入口未取证（点击同步获取快照）".to_string(), tp.seal_red)
    };

    let storage_row = match &state.storage_health {
        Some(st) if st.ok => (
            format!(
                "四域分层健康：{}（只读={}）",
                st.tier_status.as_deref().unwrap_or("正常"),
                if st.readonly { "是" } else { "否" }
            ),
            tp.semantic_ok,
        ),
        Some(st) => (
            format!(
                "存储待排查（{}）",
                st.error.as_deref().unwrap_or("状态异常")
            ),
            tp.semantic_warn,
        ),
        None => ("暂无生产测量 / 未取证".to_string(), tp.text_muted),
    };

    ScrollArea::vertical().scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
        .id_salt("jouska_health_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(crate::ui_kit::bold_text("索引状态", 22.0, tp.text_primary));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if action_pill_button(
                        ui,
                        Some(IconKind::RefreshSync),
                        "拉取只读健康快照",
                        tp.semantic_ok,
                        false,
                        elapsed,
                    )
                    .clicked()
                    {
                        refresh_jouska_axis(api, state, JouskaMemoryAxis::Health);
                    }
                });
            });
            ui.add_space(4.0);
            ui.label(
                RichText::new("长期记忆与索引底座的只读生产健康快照（缺数直报未取证，绝不补零冒充就绪）。")
                    .size(font_px)
                    .color(tp.text_secondary),
            );
            ui.add_space(12.0);

            let sheet_bg = palette::with_alpha(tp.surface_1, if tp.is_light { 244 } else { 220 });
            Frame::NONE
                .fill(sheet_bg)
                .stroke(Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 180)))
                .corner_radius(CornerRadius::same(4))
                .inner_margin(Margin::same(18))
                .show(ui, |ui| {
                    ui.set_min_width((ui.available_width() - 4.0).max(220.0));
                    render_jouska_dl_rows(
                        ui,
                        &[
                            ("记忆记录", ledger_row.0.as_str(), ledger_row.1),
                            ("ECHO 权威", authority_row.0.as_str(), authority_row.1),
                            ("同步守护", live_row.0.as_str(), live_row.1),
                            ("检查点与哨兵", checkpoint_row.0.as_str(), checkpoint_row.1),
                            ("召回挂载", recall_hook_row.0.as_str(), recall_hook_row.1),
                            ("索引与四域存储", storage_row.0.as_str(), storage_row.1),
                        ],
                    );
                });
        });
}

fn render_jouska_dl_rows(ui: &mut Ui, rows: &[(&str, &str, Color32)]) {
    let tp = active_palette();
    let font_px = crate::theme::scaled_px(crate::theme::type_scale::CAPTION);
    for (idx, &(term, value, col)) in rows.iter().enumerate() {
        if idx > 0 {
            paint_subtle_divider(ui, tp.hairline);
        }
        ui.add_space(7.0);
        ui.horizontal_wrapped(|ui| {
            ui.allocate_ui_with_layout(
                vec2(112.0, 20.0),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.label(crate::ui_kit::bold_text(term, font_px, tp.text_primary));
                },
            );
            ui.label(RichText::new(value).size(13.5).color(col));
        });
        ui.add_space(7.0);
    }
}

fn paint_subtle_divider(ui: &mut Ui, hairline: Color32) {
    let w = ui.available_width().max(24.0);
    let (r, _) = ui.allocate_exact_size(vec2(w, 1.0), Sense::hover());
    if ui.is_rect_visible(r) {
        ui.painter().line_segment(
            [r.left_center(), r.right_center()],
            Stroke::new(1.0_f32, palette::with_alpha(hairline, 150)),
        );
    }
}
