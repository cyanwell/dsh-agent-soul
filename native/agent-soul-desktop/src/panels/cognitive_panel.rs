//! `panels/cognitive_panel.rs` —— 原生融合「认知哨兵（DejaVu 3.0 x HMM 观察窗）」。
//!
//! 对接后端统一原生路由 `/api/cognitive/*`：
//! - `GET /api/cognitive/overview`：当前 HMM 5 态认知状态解码（`idle / exploring / focused / transitioning / recall_ready`）、
//!   置信度、5 态归一化概率分布条、活跃主题词胶囊与认识卡统计；
//! - `POST /api/cognitive/query`：融合 HMM 上下文加权的既视感即时检索盒，展示 `baseScore` + `+hmmContextBoost` 亮彩增幅徽章与 `matchedState` 风险警示；
//! - `POST /api/cognitive/feedback`：每张召回卡片内置「采纳 / 忽略」反馈按钮，实时反哺权重并写入时间线；
//! - `GET /api/cognitive/timeline`：融合 HMM 状态跃迁 + 既视感触发 + 人工反馈的统一认知时间线。

use super::{render_empty_glass_notice, render_kpi_glass_tile, truncate_chars, PanelsState};
use crate::api::ApiHub;
use crate::theme::{active_palette, palette, type_scale};
use crate::ui_kit::{
    action_pill_button, block_card, bold_text, interactive_chip, mono_meta, paint_icon,
    semantic_badge, status_beacon, workspace_header, IconKind,
};
use crate::ui_motion::SpringConfig;
use egui::{
    pos2, vec2, Align, Color32, CornerRadius, Frame, Layout, Margin, Rect, RichText, ScrollArea,
    Sense, Stroke, TextEdit, Ui,
};

const HMM_FIVE_STATES: [(&str, &str); 5] = [
    ("idle", "静默待机"),
    ("exploring", "发散探索"),
    ("focused", "深度聚焦"),
    ("transitioning", "话题跃迁"),
    ("recall_ready", "召回就绪"),
];

fn hmm_state_label(state: &str) -> &'static str {
    match state.trim().to_ascii_lowercase().as_str() {
        "idle" => "静默待机 (idle)",
        "exploring" => "发散探索 (exploring)",
        "focused" => "深度聚焦 (focused)",
        "transitioning" => "话题跃迁 (transitioning)",
        "recall_ready" => "召回就绪 (recall_ready)",
        _ => "观测中",
    }
}

fn hmm_state_color(state: &str) -> Color32 {
    let tp = active_palette();
    match state.trim().to_ascii_lowercase().as_str() {
        "idle" => tp.text_muted,
        "exploring" => tp.accent_secondary,
        "focused" => tp.semantic_ok,
        "transitioning" => tp.semantic_warn,
        "recall_ready" => tp.accent_highlight,
        _ => tp.accent_primary,
    }
}

fn short_iso(s: &str) -> String {
    let t = s.trim();
    if t.len() >= 19 {
        t[5..19].replace('T', " ")
    } else if t.is_empty() {
        "-".to_string()
    } else {
        t.to_string()
    }
}

pub fn render_cognitive_panel(ui: &mut Ui, api: &ApiHub, state: &mut PanelsState, elapsed: f32) {
    let tp = active_palette();

    if !state.cognitive_loaded {
        state.cognitive_loaded = true;
        api.fetch_cognitive_overview(None);
        api.fetch_cognitive_timeline(None, state.cognitive_timeline_source.clone(), 50);
    }

    let dt = ui.ctx().input(|i| i.stable_dt).clamp(0.001, 0.05);

    // 1. 统一页头
    workspace_header(
        ui,
        &tp,
        IconKind::EyeDejaVu,
        "认知哨兵 (DejaVu 3.0 x HMM 融合观察窗)",
        "HMM 5 态认知状态实时解码 · 上下文加权既视感召回 · 采纳/忽略闭环反哺 · 统一认知时间线",
        tp.semantic_ok,
        elapsed,
        |ui| {
            if action_pill_button(
                ui,
                Some(IconKind::RefreshSync),
                "刷新认知状态",
                tp.accent_secondary,
                false,
                elapsed,
            )
            .clicked()
            {
                api.fetch_cognitive_overview(None);
                api.fetch_cognitive_timeline(None, state.cognitive_timeline_source.clone(), 50);
            }
        },
    );
    ui.add_space(10.0);

    if let Some(err) = state.cognitive_error.as_deref() {
        block_card(ui, &tp, Some(tp.semantic_err), |ui| {
            ui.horizontal(|ui| {
                let (ir, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                paint_icon(ui.painter(), ir.center(), 14.0, IconKind::Error, tp.semantic_err, elapsed);
                ui.label(
                    RichText::new(format!("认知哨兵接口异常: {err}"))
                        .size(type_scale::CAPTION)
                        .color(tp.semantic_err),
                );
            });
        });
        ui.add_space(8.0);
    }

    // 2. 顶区：当前 HMM 5 态认知状态解码 + 置信度 + 5 态归一化概率分布条 + 活跃主题词胶囊
    let (cur_state, confidence, dist_map, topic_terms, active_cards, adopt_cnt, dismiss_cnt) =
        match &state.cognitive_overview {
            Some(ov) => (
                ov.hmm.state.clone(),
                ov.hmm.confidence,
                ov.hmm.distribution.clone(),
                ov.hmm.active_topic_terms.clone(),
                ov.dejavu.counts.active,
                ov.fusion.feedback_stats.adopted,
                ov.fusion.feedback_stats.dismissed,
            ),
            None => (
                "idle".to_string(),
                0.0,
                Default::default(),
                Vec::new(),
                0,
                0,
                0,
            ),
        };
    let st_col = hmm_state_color(&cur_state);

    ui.columns(4, |cols| {
        render_kpi_glass_tile(
            &mut cols[0],
            IconKind::Sparkles,
            "当前 HMM 认知态",
            hmm_state_label(&cur_state),
            &format!("置信度 {:.0}%", (confidence * 100.0).clamp(0.0, 100.0)),
            st_col,
            elapsed,
        );
        render_kpi_glass_tile(
            &mut cols[1],
            IconKind::EyeDejaVu,
            "活跃既视感认识卡",
            &format!("{active_cards}"),
            "BGE 语义索引 + HMM 加权",
            tp.semantic_ok,
            elapsed,
        );
        render_kpi_glass_tile(
            &mut cols[2],
            IconKind::Check,
            "采纳反哺权重",
            &format!("{adopt_cnt}"),
            &format!("已忽略 {dismiss_cnt} 条"),
            tp.accent_highlight,
            elapsed,
        );
        render_kpi_glass_tile(
            &mut cols[3],
            IconKind::Layers,
            "统一认知事件",
            &format!("{}", state.cognitive_timeline.len()),
            "HMM 跃迁 / 既视感 / 反馈",
            tp.accent_secondary,
            elapsed,
        );
    });
    ui.add_space(10.0);

    // HMM 5 态归一化概率分布条 + 活跃主题词胶囊
    block_card(ui, &tp, Some(st_col), |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(bold_text("HMM 5 态归一化概率分布", type_scale::CAPTION, tp.text_primary));
            ui.add_space(8.0);
            status_beacon(
                ui,
                &format!(
                    "{} · 置信度 {:.1}%",
                    hmm_state_label(&cur_state),
                    (confidence * 100.0).clamp(0.0, 100.0)
                ),
                st_col,
                !cur_state.eq_ignore_ascii_case("idle"),
                elapsed,
            );
        });
        ui.add_space(8.0);

        // 5 态水平归一化堆叠条
        let probs: Vec<(&str, &str, f64, Color32)> = HMM_FIVE_STATES
            .iter()
            .map(|&(key, zh)| {
                let raw = match key {
                    "idle" => dist_map.idle,
                    "exploring" => dist_map.exploring,
                    "focused" => dist_map.focused,
                    "transitioning" => dist_map.transitioning,
                    "recall_ready" => dist_map.recall_ready,
                    _ => 0.0,
                };
                let p = raw.clamp(0.0, 1.0);
                (key, zh, p, hmm_state_color(key))
            })
            .collect();
        let sum: f64 = probs.iter().map(|x| x.2).sum();
        let bar_w = ui.available_width().max(220.0);
        let (bar_rect, _) = ui.allocate_exact_size(vec2(bar_w, 12.0), Sense::hover());
        ui.painter().rect_filled(
            bar_rect,
            CornerRadius::same(6),
            palette::with_alpha(tp.surface_3, 180),
        );
        let mut cursor_x = bar_rect.left();
        for (idx, &(_, _, p, col)) in probs.iter().enumerate() {
            let norm = if sum > 1e-6 { p / sum } else { 0.2 };
            let seg_w = if idx + 1 == probs.len() {
                (bar_rect.right() - cursor_x).max(0.0)
            } else {
                (bar_w * norm as f32).max(2.0)
            };
            if seg_w > 0.5 {
                let seg = Rect::from_min_size(pos2(cursor_x, bar_rect.top()), vec2(seg_w, 12.0));
                ui.painter().rect_filled(seg, CornerRadius::same(3), col);
                cursor_x += seg_w;
            }
        }

        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(12.0, 4.0);
            for (key, zh, p, col) in &probs {
                let pct = if sum > 1e-6 { (*p / sum) * 100.0 } else { 20.0 };
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let (dr, _) = ui.allocate_exact_size(vec2(8.0, 12.0), Sense::hover());
                    ui.painter().circle_filled(dr.center(), 3.2, *col);
                    let is_cur = cur_state.eq_ignore_ascii_case(key);
                    let txt = format!("{zh} {pct:.0}%");
                    if is_cur {
                        ui.label(bold_text(txt, type_scale::MICRO, *col));
                    } else {
                        ui.label(mono_meta(txt, type_scale::MICRO, tp.text_secondary));
                    }
                });
            }
        });

        // 活跃主题词胶囊
        if !topic_terms.is_empty() {
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(bold_text("活跃主题词:", type_scale::MICRO, tp.text_secondary));
                for term in topic_terms.iter().take(12) {
                    semantic_badge(ui, &tp, term, tp.accent_primary);
                }
            });
        }
    });
    ui.add_space(10.0);

    // 3. 中区 + 下区：左侧/上部「融合 HMM 上下文加权既视感即时检索盒」，右侧/下部「统一认知时间线」
    ScrollArea::vertical()
        .id_salt("cognitive_main_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            // 既视感融合即时检索盒
            block_card(ui, &tp, Some(tp.accent_primary), |ui| {
                ui.horizontal(|ui| {
                    ui.label(bold_text(
                        "融合 HMM 上下文加权 · 既视感即时检索盒",
                        type_scale::SUBTITLE,
                        tp.text_primary,
                    ));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        semantic_badge(ui, &tp, "BGE + HMM 实时融合", tp.accent_secondary);
                    });
                });
                ui.add_space(6.0);

                ui.horizontal(|ui| {
                    let w = (ui.available_width() - 112.0).max(180.0);
                    let te = ui.add_sized(
                        vec2(w, 30.0),
                        TextEdit::singleline(&mut state.cognitive_query_input)
                            .hint_text("输入当前问题或决策语境，即时检索带 HMM 加权的既视感认识卡..."),
                    );
                    let enter = te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    let clicked = action_pill_button(
                        ui,
                        Some(IconKind::SearchEcho),
                        if state.cognitive_query_busy { "检索中..." } else { "融合检索" },
                        tp.accent_primary,
                        true,
                        elapsed,
                    )
                    .clicked();

                    if (enter || clicked)
                        && !state.cognitive_query_busy
                        && !state.cognitive_query_input.trim().is_empty()
                    {
                        state.cognitive_query_busy = true;
                        api.query_cognitive(
                            state.cognitive_query_input.trim().to_string(),
                            None,
                            Some(8),
                        );
                    }
                });

                if let Some(qres) = &state.cognitive_query_result {
                    ui.add_space(8.0);
                    // 若存在匹配状态的风险警示，顶部高亮提醒
                    if !qres.risk_hints.is_empty() {
                        for hint in &qres.risk_hints {
                            Frame::NONE
                                .fill(palette::mix_color(tp.surface_2, tp.semantic_warn, 0.14, 232))
                                .stroke(Stroke::new(
                                    1.0_f32,
                                    palette::with_alpha(tp.semantic_warn, 165),
                                ))
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::symmetric(10, 6))
                                .show(ui, |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        semantic_badge(
                                            ui,
                                            &tp,
                                            &format!(
                                                "状态风险 · {}",
                                                hint.matched_state.as_deref().unwrap_or("active")
                                            ),
                                            tp.semantic_warn,
                                        );
                                        let hint_msg = if !hint.hint.trim().is_empty() {
                                            hint.hint.as_str()
                                        } else {
                                            hint.summary.as_str()
                                        };
                                        ui.label(
                                            RichText::new(hint_msg)
                                                .size(type_scale::CAPTION)
                                                .color(tp.text_primary),
                                        );
                                    });
                                });
                            ui.add_space(4.0);
                        }
                    }

                    if qres.matches.is_empty() {
                        ui.label(
                            RichText::new("未命中相关既视感认识卡，可换用核心概念关键词再试。")
                                .size(type_scale::CAPTION)
                                .color(tp.text_muted),
                        );
                    } else {
                        for m in &qres.matches {
                            let primary_ptr = m
                                .evidence_ptrs
                                .first()
                                .map(String::as_str)
                                .unwrap_or("");
                            let card_key = if m.card_id.is_empty() {
                                primary_ptr.to_string()
                            } else {
                                m.card_id.clone()
                            };
                            let fb_status = state.cognitive_feedback_marks.get(&card_key).cloned();

                            Frame::NONE
                                .fill(palette::with_alpha(tp.surface_2, 220))
                                .stroke(Stroke::new(
                                    1.0_f32,
                                    palette::with_alpha(tp.hairline, 180),
                                ))
                                .corner_radius(CornerRadius::same(9))
                                .inner_margin(Margin::same(10))
                                .show(ui, |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(bold_text(
                                            if m.topic.is_empty() {
                                                "既视感认识卡"
                                            } else {
                                                m.topic.as_str()
                                            },
                                            type_scale::CAPTION,
                                            tp.text_primary,
                                        ));
                                        semantic_badge(
                                            ui,
                                            &tp,
                                            &format!("base {:.2}", m.base_score),
                                            tp.accent_secondary,
                                        );
                                        if m.hmm_context_boost.abs() > 0.001 {
                                            let boost_txt = if m.hmm_context_boost > 0.0 {
                                                format!("+HMM {:.2}", m.hmm_context_boost)
                                            } else {
                                                format!("HMM {:.2}", m.hmm_context_boost)
                                            };
                                            semantic_badge(
                                                ui,
                                                &tp,
                                                &boost_txt,
                                                tp.accent_highlight,
                                            );
                                        }
                                        semantic_badge(
                                            ui,
                                            &tp,
                                            &format!("总分 {:.2}", m.final_score),
                                            tp.semantic_ok,
                                        );
                                        if let Some(ms) = m
                                            .matched_state
                                            .as_deref()
                                            .filter(|s| !s.trim().is_empty())
                                        {
                                            semantic_badge(
                                                ui,
                                                &tp,
                                                &format!("态:{ms}"),
                                                hmm_state_color(ms),
                                            );
                                        }
                                    });

                                    ui.add_space(4.0);
                                    let body_text = if !m.current_text.trim().is_empty() {
                                        m.current_text.as_str()
                                    } else {
                                        m.topic.as_str()
                                    };
                                    ui.label(
                                        RichText::new(body_text)
                                            .size(type_scale::BODY - 0.5)
                                            .color(tp.text_primary),
                                    );

                                    if m.is_risk && !m.hint.trim().is_empty() {
                                        ui.add_space(3.0);
                                        ui.label(
                                            RichText::new(format!("风险提示: {}", m.hint))
                                                .size(type_scale::MICRO)
                                                .color(tp.semantic_warn),
                                        );
                                    }

                                    ui.add_space(6.0);
                                    ui.horizontal(|ui| {
                                        if !primary_ptr.is_empty() {
                                            ui.label(mono_meta(
                                                primary_ptr,
                                                type_scale::MICRO,
                                                tp.text_muted,
                                            ));
                                        }
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            if let Some(mark) = fb_status {
                                                let is_adopt = mark == "adopt";
                                                semantic_badge(
                                                    ui,
                                                    &tp,
                                                    if is_adopt { "已采纳反哺" } else { "已忽略" },
                                                    if is_adopt {
                                                        tp.semantic_ok
                                                    } else {
                                                        tp.text_muted
                                                    },
                                                );
                                            } else {
                                                if action_pill_button(
                                                    ui,
                                                    None,
                                                    "忽略",
                                                    tp.text_secondary,
                                                    false,
                                                    elapsed,
                                                )
                                                .clicked()
                                                {
                                                    state
                                                        .cognitive_feedback_marks
                                                        .insert(card_key.clone(), "dismiss".to_string());
                                                    api.send_cognitive_feedback(
                                                        "dismiss".to_string(),
                                                        Some(m.card_id.clone()),
                                                        if primary_ptr.is_empty() {
                                                            None
                                                        } else {
                                                            Some(primary_ptr.to_string())
                                                        },
                                                        m.matched_state.clone(),
                                                    );
                                                }
                                                if action_pill_button(
                                                    ui,
                                                    Some(IconKind::Check),
                                                    "采纳",
                                                    tp.semantic_ok,
                                                    true,
                                                    elapsed,
                                                )
                                                .clicked()
                                                {
                                                    state
                                                        .cognitive_feedback_marks
                                                        .insert(card_key.clone(), "adopt".to_string());
                                                    api.send_cognitive_feedback(
                                                        "adopt".to_string(),
                                                        Some(m.card_id.clone()),
                                                        if primary_ptr.is_empty() {
                                                            None
                                                        } else {
                                                            Some(primary_ptr.to_string())
                                                        },
                                                        m.matched_state.clone(),
                                                    );
                                                }
                                            }
                                        });
                                    });
                                });
                            ui.add_space(6.0);
                        }
                    }
                }
            });

            ui.add_space(10.0);

            // 下区：统一认知时间线（融合 HMM 状态跃迁 + 既视感触发 + 反馈事件）
            block_card(ui, &tp, Some(tp.accent_secondary), |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(bold_text(
                        "统一认知时间线",
                        type_scale::SUBTITLE,
                        tp.text_primary,
                    ));
                    ui.add_space(10.0);
                    let filters: &[(Option<&str>, &str)] = &[
                        (None, "全部来源"),
                        (Some("hmm"), "HMM 跃迁"),
                        (Some("dejavu"), "既视感触发"),
                        (Some("cognitive"), "人工反馈"),
                    ];
                    let pill_slot = ui.painter().add(egui::Shape::Noop);
                    let mut active_rect: Option<Rect> = None;
                    for &(src, lbl) in filters {
                        let active = state.cognitive_timeline_source.as_deref() == src;
                        let resp = interactive_chip(ui, &tp, lbl, active, tp.accent_secondary);
                        if active {
                            active_rect = Some(resp.rect);
                        }
                        if resp.clicked() {
                            state.cognitive_timeline_source = src.map(str::to_string);
                            api.fetch_cognitive_timeline(None, state.cognitive_timeline_source.clone(), 50);
                        }
                    }
                    if let Some(tr) = active_rect {
                        let sx = state.sub_tab_springs.animate(
                            "cog_tl_x",
                            tr.left(),
                            tr.left(),
                            SpringConfig::SNAPPY,
                        );
                        let sw = state.sub_tab_springs.animate(
                            "cog_tl_w",
                            tr.width(),
                            tr.width(),
                            SpringConfig::SNAPPY,
                        );
                        state.sub_tab_springs.tick_and_request_repaint(ui.ctx(), dt);
                        let slide_r = Rect::from_min_size(
                            pos2(sx, tr.top()),
                            vec2(sw.max(24.0), tr.height()),
                        )
                        .expand2(vec2(2.0, 1.5));
                        let cr = CornerRadius::same(if tp.use_chamfer { 3 } else { 13 });
                        ui.painter().set(
                            pill_slot,
                            egui::Shape::rect_filled(
                                slide_r,
                                cr,
                                palette::with_alpha(
                                    tp.accent_secondary,
                                    if tp.is_light { 24 } else { 36 },
                                ),
                            ),
                        );
                    }
                });
                ui.add_space(8.0);

                if state.cognitive_timeline.is_empty() {
                    render_empty_glass_notice(
                        ui,
                        IconKind::Sparkles,
                        "认知时间线暂无事件 · 当对话引起 HMM 态跃迁、触发既视感联想或点击采纳/忽略反哺时，此处将实时汇集轨迹。",
                        tp.accent_secondary,
                        elapsed,
                    );
                } else {
                    for ev in state.cognitive_timeline.iter().take(40) {
                        let col = match ev.source.trim().to_ascii_lowercase().as_str() {
                            "hmm" => tp.accent_primary,
                            "dejavu" => tp.semantic_ok,
                            "cognitive" | "feedback" => tp.accent_highlight,
                            _ => tp.accent_secondary,
                        };
                        Frame::NONE
                            .fill(palette::with_alpha(tp.surface_2, 190))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::symmetric(10, 6))
                            .show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    semantic_badge(ui, &tp, &ev.source, col);
                                    if !ev.event_type.is_empty() {
                                        semantic_badge(ui, &tp, &ev.event_type, tp.text_secondary);
                                    }
                                    ui.label(bold_text(
                                        truncate_chars(&ev.title, 44),
                                        type_scale::CAPTION,
                                        tp.text_primary,
                                    ));
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.label(mono_meta(
                                            short_iso(ev.at.as_deref().unwrap_or("")),
                                            type_scale::MICRO,
                                            tp.text_muted,
                                        ));
                                    });
                                });
                                if !ev.summary.trim().is_empty() {
                                    ui.add_space(3.0);
                                    ui.label(
                                        RichText::new(truncate_chars(&ev.summary, 140))
                                            .size(type_scale::MICRO)
                                            .color(tp.text_secondary),
                                    );
                                }
                            });
                        ui.add_space(4.0);
                    }
                }
            });
        });
}
