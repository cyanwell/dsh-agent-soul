//! `panels/cognitive_panel.rs` —— 原生融合「认知哨兵（DejaVu 3.0 x HMM 观察窗）」与「主动意图与情绪池 (Always-On Intent v2.5)」。
//!
//! 子页 1（`CognitiveSubTab::Sentinel`）对接后端 `/api/cognitive/*`：
//! - `GET /api/cognitive/overview`：当前 HMM 5 态认知状态解码（`idle / exploring / focused / transitioning / recall_ready`）、
//!   置信度、5 态归一化概率分布条、活跃主题词胶囊与认识卡统计；
//! - `POST /api/cognitive/query`：融合 HMM 上下文加权的既视感即时检索盒，展示 `baseScore` + `+hmmContextBoost` 亮彩增幅徽章与 `matchedState` 风险警示；
//! - `POST /api/cognitive/feedback`：每张召回卡片内置「采纳 / 忽略」反馈按钮，实时反哺权重并写入时间线；
//! - `GET /api/cognitive/timeline`：融合 HMM 状态跃迁 + 既视感触发 + 人工反馈的统一认知时间线。
//!
//! 子页 2（`CognitiveSubTab::AlwaysOnIntent`）对接后端 `/api/p/always-on-intent/*`：
//! - 情绪态势 KPI 四卡（主导情绪 / 情绪引擎开关 / 活跃规则与桌面传感器 / 最近校准时间）；
//! - 一键历史情绪校准、手动采样桌面传感器、逐规则情绪池锁定/解锁与重置池操作闭环。

use super::{
    draw_aurora_progress, emotion_code_label_zh, render_empty_glass_notice, render_kpi_glass_tile,
    render_semantic_accent_card, truncate_chars, AlwaysOnIntentAction, AlwaysOnRuleRow,
    CognitiveSubTab, EmotionPoolRow, PanelsState,
};
use crate::api::ApiHub;
use crate::theme::{active_palette, palette, type_scale};
use crate::ui_kit::{
    action_pill_button, block_card, bold_text, interactive_chip, mono_meta, nav_pill_button,
    paint_icon, paint_pill_tray_into_slot, semantic_badge, status_beacon, toggle_pill_switch,
    workspace_header, IconKind,
};
use crate::ui_motion::SpringConfig;
use egui::{
    pos2, vec2, Align, Color32, CornerRadius, Frame, Layout, Margin, Rect, RichText, ScrollArea,
    Sense, Shape, Stroke, TextEdit, Ui,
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

fn emotion_color(code: &str) -> Color32 {
    let tp = active_palette();
    match code.trim().to_ascii_lowercase().as_str() {
        "happy" => tp.accent_highlight,
        "tease" => tp.accent_primary,
        "warm" => tp.semantic_ok,
        "curious" => tp.accent_secondary,
        "think" => tp.semantic_info,
        "shock" => tp.semantic_err,
        "pout" => tp.semantic_warn,
        "shy" => tp.seal_red,
        "sleepy" => tp.text_secondary,
        _ => tp.accent_secondary,
    }
}

fn preset_label_zh(code: &str) -> &'static str {
    match code.trim().to_ascii_lowercase().as_str() {
        "lively" => "活泼外向 (lively)",
        "gentle" => "温柔治愈 (gentle)",
        "tsundere" => "灵动傲娇 (tsundere)",
        "calm" => "沉静克制 (calm)",
        _ => "均衡自然 (balanced)",
    }
}

fn domain_label_zh(domain: &str) -> &'static str {
    match domain.trim().to_ascii_lowercase().as_str() {
        "task" => "工程任务",
        "life" => "日常陪伴",
        "boundary" => "勿扰边界",
        _ => "综合场景",
    }
}

fn pool_source_label_zh(source: &str) -> &'static str {
    match source.trim().to_ascii_lowercase().as_str() {
        "user_edited" => "用户精调",
        "audit" => "12h 审计演化",
        _ => "档案默认推导",
    }
}

const INIT_PROFILE_PRESETS: [(&str, &str, &str); 3] = [
    (
        "companion_balanced",
        "均衡陪伴",
        "日常与工作平衡响应，默认游戏勿扰",
    ),
    (
        "observe_48h",
        "静观观察 48h",
        "先记录节奏与偏好再低打扰轻触达",
    ),
    (
        "troubleshoot_only",
        "仅排障助手",
        "仅在编码排障与明确卡壳时温和提示",
    ),
];

const EMOTION_BIAS_PRESETS: [(&str, &str); 5] = [
    ("balanced", "均衡"),
    ("lively", "活泼"),
    ("gentle", "温柔"),
    ("tsundere", "傲娇"),
    ("calm", "沉稳"),
];

fn outreach_label_zh(outreach: &str) -> &'static str {
    match outreach.trim().to_ascii_uppercase().as_str() {
        "OUT_SILENT" => "静默勿扰",
        "OUT_INVITE" => "主动邀请",
        "OUT_AMBIENT" => "轻柔陪伴",
        _ => "默认触达",
    }
}

fn emotion_source_label_zh(source: &str) -> &'static str {
    match source.trim().to_ascii_lowercase().as_str() {
        "chat_turn" | "conversation" | "chat" => "真实对话",
        "calibration" | "history_calibration" => "历史校准",
        "preset" | "profile" => "预设切换",
        "manual" => "手动调整",
        "audit" => "周期审计",
        "outreach" => "主动触达",
        "" => "系统演化",
        _ => "运行事件",
    }
}

/// 保持原签名 100% 向后兼容；若在「主动意图与情绪池」子页产生操作指令，会同步暂存到
/// `state.always_on_intent.pending_action`，主窗口也可直接改调 `render_cognitive_panel_with_actions`。
#[allow(dead_code)]
pub fn render_cognitive_panel(ui: &mut Ui, api: &ApiHub, state: &mut PanelsState, elapsed: f32) {
    if let Some(act) = render_cognitive_panel_with_actions(ui, api, state, elapsed) {
        state.always_on_intent.pending_action = Some(act);
    }
}

/// 渲染认知双子页工作台，并在用户在「主动意图与情绪池 (v2.5)」子页点击控制项时返回对应动作。
pub fn render_cognitive_panel_with_actions(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut PanelsState,
    elapsed: f32,
) -> Option<AlwaysOnIntentAction> {
    let mut action: Option<AlwaysOnIntentAction> = None;
    let tp_governance = active_palette();
    ui.horizontal_wrapped(|ui| {
        ui.label(crate::ui_kit::bold_text("治理台账", 12.0, tp_governance.text_primary));
        for (view, label) in [
            (super::GovernanceLedgerView::Constraints, "约束规则"),
            (super::GovernanceLedgerView::Permissions, "权限边界"),
            (super::GovernanceLedgerView::Receipts, "记忆回执"),
            (super::GovernanceLedgerView::Audit, "审计流水"),
        ] {
            if crate::ui_kit::interactive_chip(ui, &tp_governance, label, state.governance_ledger_view == view, tp_governance.accent_primary).clicked() {
                state.governance_ledger_view = view;
            }
        }
    });

    // 顶部双子页胶囊切换条（默认 Sentinel 保持兼容）
    let sub_accent = state.cognitive_sub_tab.accent();
    let tray_slot = ui.painter().add(Shape::Noop);
    let tray_inner = Frame::NONE
        .inner_margin(Margin::symmetric(6, 5))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                for sub in CognitiveSubTab::ALL {
                    let active = state.cognitive_sub_tab == sub;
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
                        state.cognitive_sub_tab = sub;
                        if sub == CognitiveSubTab::AlwaysOnIntent
                            && !state.always_on_intent.loaded
                            && !state.always_on_intent.busy
                        {
                            state.always_on_intent.busy = true;
                            action = Some(AlwaysOnIntentAction::Refresh);
                        }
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

    match state.cognitive_sub_tab {
        CognitiveSubTab::Sentinel => {
            render_cognitive_sentinel_subtab(ui, api, state, elapsed);
        }
        CognitiveSubTab::AlwaysOnIntent => {
            if let Some(a) = render_always_on_intent_subtab(ui, state, elapsed) {
                action = Some(a);
            }
        }
    }

    action
}

fn render_cognitive_sentinel_subtab(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut PanelsState,
    elapsed: f32,
) {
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
                paint_icon(
                    ui.painter(),
                    ir.center(),
                    14.0,
                    IconKind::Error,
                    tp.semantic_err,
                    elapsed,
                );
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
            ui.label(bold_text(
                "HMM 5 态归一化概率分布",
                type_scale::CAPTION,
                tp.text_primary,
            ));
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
                ui.label(bold_text(
                    "活跃主题词:",
                    type_scale::MICRO,
                    tp.text_secondary,
                ));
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
                        render_semantic_accent_card(ui, col, false, |ui| {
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

fn render_always_on_intent_subtab(
    ui: &mut Ui,
    state: &mut PanelsState,
    elapsed: f32,
) -> Option<AlwaysOnIntentAction> {
    let tp = active_palette();
    let mut action: Option<AlwaysOnIntentAction> = None;

    if !state.always_on_intent.loaded && !state.always_on_intent.busy {
        state.always_on_intent.busy = true;
        action = Some(AlwaysOnIntentAction::Refresh);
    }

    let dom_code = state.always_on_intent.current_mood_label().to_string();
    let dom_zh = state.always_on_intent.current_mood_zh();
    let dom_col = emotion_color(&dom_code);

    // 1. 统一页头
    workspace_header(
        ui,
        &tp,
        IconKind::Sparkles,
        "常驻主动意图与情绪池工作台",
        "Always-On Intent v2.5 · 实时情绪态势监控 · 一键历史情绪校准 · 逐规则正交情绪池锁控",
        dom_col,
        elapsed,
        |ui| {
            if action_pill_button(
                ui,
                Some(IconKind::Galaxy),
                "打开 Web 完整工坊",
                tp.accent_primary,
                false,
                elapsed,
            )
            .clicked()
            {
                state.pending_open_url = Some("/api/p/always-on-intent/ui".to_string());
            }
            if action_pill_button(
                ui,
                Some(IconKind::RefreshSync),
                if state.always_on_intent.busy {
                    "同步中..."
                } else {
                    "刷新状态"
                },
                tp.accent_secondary,
                false,
                elapsed,
            )
            .clicked()
                && !state.always_on_intent.busy
            {
                state.always_on_intent.busy = true;
                action = Some(AlwaysOnIntentAction::Refresh);
            }
        },
    );
    ui.add_space(10.0);

    // 若插件未启用或离线，优雅渲染引导卡片（绝不白屏或崩溃）
    if state.always_on_intent.plugin_offline {
        let reason = state
            .always_on_intent
            .offline_reason
            .clone()
            .unwrap_or_else(|| {
                "后端尚未挂载 always-on-intent 插件路由，或插件当前处于停用状态。".to_string()
            });
        block_card(ui, &tp, Some(tp.semantic_warn), |ui| {
            ui.horizontal_wrapped(|ui| {
                let (ir, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
                paint_icon(
                    ui.painter(),
                    ir.center(),
                    16.0,
                    IconKind::PluginCube,
                    tp.semantic_warn,
                    elapsed,
                );
                ui.label(bold_text(
                    "主动意图插件未启用或暂未就绪",
                    type_scale::SUBTITLE,
                    tp.text_primary,
                ));
                semantic_badge(ui, &tp, "优雅离线态", tp.semantic_warn);
            });
            ui.add_space(6.0);
            ui.label(
                RichText::new(reason)
                    .size(type_scale::CAPTION)
                    .color(tp.text_secondary),
            );
            ui.add_space(6.0);
            ui.label(
                RichText::new(
                    "你可以在「插件工坊」启用 always-on-intent (v2.5)，或点击下方按钮重新探测连接。",
                )
                .size(type_scale::MICRO)
                .color(tp.text_muted),
            );
            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                if action_pill_button(
                    ui,
                    Some(IconKind::RefreshSync),
                    "重新探测连接",
                    tp.accent_primary,
                    true,
                    elapsed,
                )
                .clicked()
                    && !state.always_on_intent.busy
                {
                    state.always_on_intent.busy = true;
                    action = Some(AlwaysOnIntentAction::Refresh);
                }
                if action_pill_button(
                    ui,
                    Some(IconKind::PluginCube),
                    "前往插件工坊",
                    tp.accent_secondary,
                    false,
                    elapsed,
                )
                .clicked()
                {
                    state.pending_open_tab = Some("plugins".to_string());
                }
                if action_pill_button(
                    ui,
                    Some(IconKind::Galaxy),
                    "打开 Web 完整工坊",
                    tp.text_secondary,
                    false,
                    elapsed,
                )
                .clicked()
                {
                    state.pending_open_url = Some("/api/p/always-on-intent/ui".to_string());
                }
            });
        });
        return action;
    }

    // 1.5 冷启动未初始化引导卡片（零门槛激活）
    if state.always_on_intent.loaded && !state.always_on_intent.initialized {
        block_card(ui, &tp, Some(tp.accent_highlight), |ui| {
            ui.horizontal_wrapped(|ui| {
                let (ir, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
                paint_icon(
                    ui.painter(),
                    ir.center(),
                    15.0,
                    IconKind::Sparkles,
                    tp.accent_highlight,
                    elapsed,
                );
                ui.label(bold_text(
                    "一键冷启动初始化",
                    type_scale::SUBTITLE,
                    tp.text_primary,
                ));
                semantic_badge(ui, &tp, "尚未初始化", tp.semantic_warn);
            });
            ui.add_space(6.0);
            ui.label(
                RichText::new(
                    "选择一套初始陪伴档位即可立即建立规则书、启动桌面传感器并激活情绪演化闭环。",
                )
                .size(type_scale::CAPTION)
                .color(tp.text_secondary),
            );
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                for &(preset_id, label, desc) in &INIT_PROFILE_PRESETS {
                    let active = state.always_on_intent.init_preset_choice == preset_id;
                    if interactive_chip(ui, &tp, label, active, tp.accent_highlight)
                        .on_hover_text(desc)
                        .clicked()
                    {
                        state.always_on_intent.init_preset_choice = preset_id.to_string();
                    }
                }
                let chosen = state.always_on_intent.init_preset_choice.clone();
                if action_pill_button(
                    ui,
                    Some(IconKind::Play),
                    if state.always_on_intent.busy {
                        "初始化中..."
                    } else {
                        "一键冷启动初始化"
                    },
                    tp.accent_highlight,
                    !state.always_on_intent.busy,
                    elapsed,
                )
                .clicked()
                    && !state.always_on_intent.busy
                {
                    state.always_on_intent.busy = true;
                    action = Some(AlwaysOnIntentAction::InitProfile { preset: chosen });
                }
            });
        });
        ui.add_space(10.0);
    }

    // 2. 顶部情绪态势 KPI 四卡
    let valence = state.always_on_intent.mood_valence;
    let arousal = state.always_on_intent.mood_arousal;
    let intensity_pct = (state.always_on_intent.mood_intensity * 100.0).clamp(0.0, 100.0);
    let mood_sub =
        format!("{dom_code} · 效价 {valence:+.2} / 唤醒 {arousal:+.2} / 强度 {intensity_pct:.0}%");
    let emotion_on = state.always_on_intent.emotion_enabled;
    let preset_sub = preset_label_zh(&state.always_on_intent.preset_label);
    let total_rules = state.always_on_intent.rules.len();
    let rules_val = if total_rules > 0 {
        format!(
            "{} / {} 条启用",
            state.always_on_intent.rules_count, total_rules
        )
    } else {
        format!("{} 条活跃", state.always_on_intent.rules_count)
    };
    let sensor_sub = if state.always_on_intent.sensor_summary.trim().is_empty() {
        if state.always_on_intent.sensor_enabled {
            "桌面传感器运行中".to_string()
        } else {
            "桌面传感器已暂停".to_string()
        }
    } else {
        truncate_chars(&state.always_on_intent.sensor_summary, 24)
    };
    let cal_val = state
        .always_on_intent
        .last_calibrated_at
        .as_deref()
        .map(short_iso)
        .unwrap_or_else(|| "尚未校准".to_string());
    let cal_sub = if state.always_on_intent.calibration_busy {
        "正在分析本地会话历史...".to_string()
    } else if !state.always_on_intent.emotion_timeline.is_empty() {
        format!(
            "演化轨 {} 条 · 近期 {} 次",
            state.always_on_intent.emotion_timeline.len(),
            state.always_on_intent.recent_emotions.len()
        )
    } else if state.always_on_intent.recent_emotions.is_empty() {
        "支持随时基于历史重校".to_string()
    } else {
        format!(
            "近期触发 {} 次情绪",
            state.always_on_intent.recent_emotions.len()
        )
    };

    ui.columns(4, |cols| {
        render_kpi_glass_tile(
            &mut cols[0],
            IconKind::Sparkles,
            "当前主导情绪",
            dom_zh,
            &mood_sub,
            dom_col,
            elapsed,
        );
        render_kpi_glass_tile(
            &mut cols[1],
            IconKind::VitalPulse,
            "情绪引擎开关",
            if emotion_on { "已启用" } else { "已暂停" },
            preset_sub,
            if emotion_on {
                tp.semantic_ok
            } else {
                tp.text_muted
            },
            elapsed,
        );
        render_kpi_glass_tile(
            &mut cols[2],
            IconKind::Layers,
            "活跃规则与传感器",
            &rules_val,
            &sensor_sub,
            if state.always_on_intent.sensor_enabled {
                tp.accent_secondary
            } else {
                tp.text_muted
            },
            elapsed,
        );
        render_kpi_glass_tile(
            &mut cols[3],
            IconKind::RefreshSync,
            "最近情绪校准",
            &cal_val,
            &cal_sub,
            tp.accent_primary,
            elapsed,
        );
    });
    ui.add_space(10.0);

    // 3. 原生操作栏（情绪引擎开关 + 桌面传感器开关 + 刷新状态 + 一键历史情绪校准 + 手动实时探测 + 情绪气质预设）
    block_card(ui, &tp, Some(tp.accent_primary), |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
            let mut next_emotion_on = state.always_on_intent.emotion_enabled;
            let sw = toggle_pill_switch(ui, &mut next_emotion_on, "情绪引擎开关", tp.semantic_ok);
            if sw.clicked() && !state.always_on_intent.busy {
                state.always_on_intent.emotion_enabled = next_emotion_on;
                state.always_on_intent.busy = true;
                action = Some(AlwaysOnIntentAction::ToggleEmotion(next_emotion_on));
            }

            let mut next_sensor_on = state.always_on_intent.sensor_enabled;
            let sw_sensor =
                toggle_pill_switch(ui, &mut next_sensor_on, "桌面传感器", tp.accent_secondary);
            if sw_sensor.clicked() && !state.always_on_intent.busy {
                state.always_on_intent.sensor_enabled = next_sensor_on;
                state.always_on_intent.busy = true;
                action = Some(AlwaysOnIntentAction::ToggleSensor(next_sensor_on));
            }

            if action_pill_button(
                ui,
                Some(IconKind::RefreshSync),
                if state.always_on_intent.busy {
                    "刷新中..."
                } else {
                    "刷新状态"
                },
                tp.accent_secondary,
                false,
                elapsed,
            )
            .clicked()
                && !state.always_on_intent.busy
            {
                state.always_on_intent.busy = true;
                action = Some(AlwaysOnIntentAction::Refresh);
            }

            if action_pill_button(
                ui,
                Some(IconKind::Sparkles),
                if state.always_on_intent.calibration_busy {
                    "校准中..."
                } else {
                    "一键历史情绪校准"
                },
                tp.accent_highlight,
                !state.always_on_intent.calibration_busy,
                elapsed,
            )
            .clicked()
                && !state.always_on_intent.calibration_busy
            {
                state.always_on_intent.calibration_busy = true;
                action = Some(AlwaysOnIntentAction::RunCalibrate);
            }

            if action_pill_button(
                ui,
                Some(IconKind::Play),
                "手动采样桌面传感器",
                tp.accent_primary,
                false,
                elapsed,
            )
            .on_hover_text("向后端发送 probeNow=true 立即探测前台桌面窗口")
            .clicked()
                && !state.always_on_intent.busy
            {
                state.always_on_intent.busy = true;
                action = Some(AlwaysOnIntentAction::ProbeDesktopNow);
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let state_text = if state.always_on_intent.initialized {
                    if state.always_on_intent.auto_bootstrapped {
                        "已自动冷启动"
                    } else {
                        "状态机运行中"
                    }
                } else {
                    "待冷启动初始化"
                };
                status_beacon(
                    ui,
                    state_text,
                    if state.always_on_intent.initialized {
                        tp.semantic_ok
                    } else {
                        tp.semantic_warn
                    },
                    state.always_on_intent.initialized,
                    elapsed,
                );
            });
        });

        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
            ui.label(bold_text(
                "情绪气质预设:",
                type_scale::MICRO,
                tp.text_secondary,
            ));
            let cur_preset = state.always_on_intent.preset_label.clone();
            for &(code, zh) in &EMOTION_BIAS_PRESETS {
                let active = cur_preset.eq_ignore_ascii_case(code);
                if interactive_chip(ui, &tp, zh, active, tp.accent_highlight)
                    .on_hover_text(preset_label_zh(code))
                    .clicked()
                    && !active
                    && !state.always_on_intent.busy
                {
                    state.always_on_intent.preset_label = code.to_string();
                    state.always_on_intent.busy = true;
                    action = Some(AlwaysOnIntentAction::SetEmotionPreset(code.to_string()));
                }
            }
        });

        if !state.always_on_intent.recent_emotions.is_empty() {
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(bold_text(
                    "近期情绪轨迹:",
                    type_scale::MICRO,
                    tp.text_secondary,
                ));
                for code in state.always_on_intent.recent_emotions.iter().rev().take(8) {
                    semantic_badge(
                        ui,
                        &tp,
                        &format!("{} ({code})", emotion_code_label_zh(code)),
                        emotion_color(code),
                    );
                }
            });
        }

        if let Some((msg, ok)) = state.always_on_intent.notice.as_ref() {
            ui.add_space(8.0);
            let col = if *ok { tp.semantic_ok } else { tp.semantic_err };
            Frame::NONE
                .fill(palette::mix_color(tp.surface_2, col, 0.14, 230))
                .stroke(Stroke::new(1.0_f32, palette::with_alpha(col, 155)))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        let (ir, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                        paint_icon(
                            ui.painter(),
                            ir.center(),
                            13.0,
                            if *ok { IconKind::Check } else { IconKind::Warn },
                            col,
                            elapsed,
                        );
                        ui.label(
                            RichText::new(msg)
                                .size(type_scale::CAPTION)
                                .color(tp.text_primary),
                        );
                    });
                });
        }
    });
    ui.add_space(10.0);

    // 4. 下方滚动区：近期对话情绪演化轨 + 主动意图规则列表 + 逐规则情绪池矩阵
    ScrollArea::vertical()
        .id_salt("always_on_intent_pools_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            // 4A. 近期对话情绪演化轨（emotionTimeline 最近 8 条）
            block_card(ui, &tp, Some(dom_col), |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(bold_text(
                        "近期对话情绪演化轨",
                        type_scale::SUBTITLE,
                        tp.text_primary,
                    ));
                    semantic_badge(
                        ui,
                        &tp,
                        &format!("{} 条实时记录", state.always_on_intent.emotion_timeline.len()),
                        dom_col,
                    );
                    if let Some(src) = state.always_on_intent.live_last_source.as_deref() {
                        semantic_badge(
                            ui,
                            &tp,
                            &format!("最新来源: {}", emotion_source_label_zh(src)),
                            tp.accent_secondary,
                        );
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if let Some(reason) = state.always_on_intent.live_last_reason.as_deref() {
                            ui.label(
                                RichText::new(truncate_chars(reason, 42))
                                    .size(type_scale::MICRO)
                                    .color(tp.text_muted),
                            );
                        } else {
                            ui.label(
                                RichText::new("真实对话、校准与预设变更将实时驱动效价/唤醒度演化")
                                    .size(type_scale::MICRO)
                                    .color(tp.text_muted),
                            );
                        }
                    });
                });
                ui.add_space(8.0);

                if state.always_on_intent.emotion_timeline.is_empty() {
                    render_empty_glass_notice(
                        ui,
                        IconKind::Sparkles,
                        "暂未记录对话驱动的情绪演化轨迹。在对话工作台进行自然对话或执行「一键历史情绪校准」后，此处将实时呈现每一步效价、唤醒度与触发来源。",
                        dom_col,
                        elapsed,
                    );
                } else {
                    for pt in state.always_on_intent.emotion_timeline.iter().rev().take(8) {
                        let col = emotion_color(&pt.emotion);
                        render_semantic_accent_card(ui, col, false, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                                let zh_label = if pt.emotion_zh.trim().is_empty() {
                                    emotion_code_label_zh(&pt.emotion)
                                } else {
                                    pt.emotion_zh.as_str()
                                };
                                semantic_badge(
                                    ui,
                                    &tp,
                                    &format!("{zh_label} ({})", pt.emotion),
                                    col,
                                );
                                ui.label(mono_meta(
                                    format!(
                                        "效价 {:+.2} / 唤醒 {:+.2} / 强度 {:.0}%",
                                        pt.mood_valence,
                                        pt.mood_arousal,
                                        (pt.intensity * 100.0).clamp(0.0, 100.0)
                                    ),
                                    type_scale::MICRO,
                                    tp.text_secondary,
                                ));
                                semantic_badge(
                                    ui,
                                    &tp,
                                    emotion_source_label_zh(&pt.source),
                                    tp.accent_secondary,
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(mono_meta(
                                        short_iso(&pt.at),
                                        type_scale::MICRO,
                                        tp.text_muted,
                                    ));
                                });
                            });
                            if !pt.reason.trim().is_empty() {
                                ui.add_space(3.0);
                                ui.label(
                                    RichText::new(truncate_chars(&pt.reason, 120))
                                        .size(type_scale::MICRO)
                                        .color(tp.text_secondary),
                                );
                            }
                        });
                        ui.add_space(4.0);
                    }
                }
            });
            ui.add_space(10.0);

            // 4B. 主动意图规则列表（含勿扰规则，支持一键启停与删除）
            block_card(ui, &tp, Some(tp.accent_secondary), |ui| {
                let total_r = state.always_on_intent.rules.len();
                let enabled_r = state
                    .always_on_intent
                    .rules
                    .iter()
                    .filter(|r| r.enabled)
                    .count();
                ui.horizontal_wrapped(|ui| {
                    ui.label(bold_text(
                        "主动意图规则列表",
                        type_scale::SUBTITLE,
                        tp.text_primary,
                    ));
                    semantic_badge(
                        ui,
                        &tp,
                        &format!("{enabled_r} / {total_r} 条启用"),
                        tp.accent_secondary,
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new("含静默勿扰边界规则 · 行内支持一键启停与安全删除")
                                .size(type_scale::MICRO)
                                .color(tp.text_muted),
                        );
                    });
                });
                ui.add_space(8.0);

                if state.always_on_intent.rules.is_empty() {
                    render_empty_glass_notice(
                        ui,
                        IconKind::Layers,
                        "当前规则书为空。若尚未初始化，可点击顶部「一键冷启动初始化」生成默认陪伴与勿扰规则。",
                        tp.accent_secondary,
                        elapsed,
                    );
                } else {
                    let busy = state.always_on_intent.busy;
                    let rules_snapshot: Vec<AlwaysOnRuleRow> =
                        state.always_on_intent.rules.clone();
                    for rule in &rules_snapshot {
                        let is_silent = rule.outreach.eq_ignore_ascii_case("OUT_SILENT");
                        let row_col = if !rule.enabled {
                            tp.text_muted
                        } else if is_silent {
                            tp.semantic_warn
                        } else if rule.pinned {
                            tp.accent_highlight
                        } else {
                            tp.accent_secondary
                        };
                        render_semantic_accent_card(ui, row_col, false, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                                ui.label(bold_text(
                                    truncate_chars(&rule.title, 34),
                                    type_scale::CAPTION,
                                    if rule.enabled {
                                        tp.text_primary
                                    } else {
                                        tp.text_muted
                                    },
                                ));
                                ui.label(mono_meta(&rule.id, type_scale::MICRO, tp.text_muted));
                                semantic_badge(
                                    ui,
                                    &tp,
                                    domain_label_zh(&rule.domain),
                                    tp.accent_secondary,
                                );
                                semantic_badge(
                                    ui,
                                    &tp,
                                    outreach_label_zh(&rule.outreach),
                                    if is_silent {
                                        tp.semantic_warn
                                    } else {
                                        tp.semantic_ok
                                    },
                                );
                                ui.label(mono_meta(
                                    format!("P{}", rule.priority),
                                    type_scale::MICRO,
                                    tp.text_muted,
                                ));
                                if rule.pinned {
                                    semantic_badge(ui, &tp, "置顶", tp.accent_highlight);
                                }

                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    let confirming = state
                                        .always_on_intent
                                        .confirm_delete_rule_id
                                        .as_deref()
                                        == Some(rule.id.as_str());
                                    if confirming {
                                        if action_pill_button(
                                            ui,
                                            None,
                                            "取消",
                                            tp.text_secondary,
                                            false,
                                            elapsed,
                                        )
                                        .clicked()
                                        {
                                            state.always_on_intent.confirm_delete_rule_id = None;
                                        }
                                        if action_pill_button(
                                            ui,
                                            Some(IconKind::Warn),
                                            "确认删除",
                                            tp.semantic_err,
                                            true,
                                            elapsed,
                                        )
                                        .clicked()
                                            && !busy
                                        {
                                            state.always_on_intent.confirm_delete_rule_id = None;
                                            state.always_on_intent.busy = true;
                                            action = Some(AlwaysOnIntentAction::DeleteRule(
                                                rule.id.clone(),
                                            ));
                                        }
                                    } else if action_pill_button(
                                        ui,
                                        None,
                                        "删除",
                                        tp.semantic_err,
                                        false,
                                        elapsed,
                                    )
                                    .clicked()
                                        && !busy
                                    {
                                        state.always_on_intent.confirm_delete_rule_id =
                                            Some(rule.id.clone());
                                    }

                                    let mut next_en = rule.enabled;
                                    let sw_rule = toggle_pill_switch(
                                        ui,
                                        &mut next_en,
                                        if rule.enabled { "已启用" } else { "已暂停" },
                                        tp.semantic_ok,
                                    );
                                    if sw_rule.clicked() && !busy {
                                        state.always_on_intent.busy = true;
                                        action = Some(AlwaysOnIntentAction::ToggleRule {
                                            id: rule.id.clone(),
                                            enabled: next_en,
                                        });
                                    }
                                });
                            });
                        });
                        ui.add_space(5.0);
                    }
                }
            });
            ui.add_space(10.0);

            // 4C. 逐规则情绪池矩阵
            block_card(ui, &tp, Some(dom_col), |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(bold_text(
                        "逐规则情绪池矩阵",
                        type_scale::SUBTITLE,
                        tp.text_primary,
                    ));
                    semantic_badge(
                        ui,
                        &tp,
                        &format!("{} 条情绪池", state.always_on_intent.emotion_pools.len()),
                        dom_col,
                    );
                    let locked_cnt = state
                        .always_on_intent
                        .emotion_pools
                        .iter()
                        .filter(|r| r.locked)
                        .count();
                    if locked_cnt > 0 {
                        semantic_badge(
                            ui,
                            &tp,
                            &format!("已锁定 {locked_cnt} 条"),
                            tp.semantic_warn,
                        );
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new("5 大正交语用簇去重 · 锁定后免疫 12h 审计覆盖")
                                .size(type_scale::MICRO)
                                .color(tp.text_muted),
                        );
                    });
                });
                ui.add_space(8.0);

                if state.always_on_intent.emotion_pools.is_empty() {
                    let empty_msg = if state.always_on_intent.busy {
                        "正在拉取常驻主动意图状态与逐规则情绪池快照，请稍候..."
                    } else {
                        "当前暂无非静默规则的情绪池快照。点击上方「刷新状态」或前往 Web 完整工坊配置规则后将在此实时呈现。"
                    };
                    render_empty_glass_notice(
                        ui,
                        IconKind::Sparkles,
                        empty_msg,
                        tp.accent_secondary,
                        elapsed,
                    );
                } else {
                    let busy = state.always_on_intent.busy;
                    let pools_snapshot: Vec<EmotionPoolRow> =
                        state.always_on_intent.emotion_pools.clone();
                    for row in &pools_snapshot {
                        if let Some(row_act) = render_emotion_pool_card(ui, &tp, row, busy, elapsed)
                        {
                            state.always_on_intent.busy = true;
                            action = Some(row_act);
                        }
                        ui.add_space(8.0);
                    }
                }
            });
        });

    action
}

fn render_emotion_pool_card(
    ui: &mut Ui,
    tp: &crate::theme::ThemePalette,
    row: &EmotionPoolRow,
    busy: bool,
    elapsed: f32,
) -> Option<AlwaysOnIntentAction> {
    let mut act: Option<AlwaysOnIntentAction> = None;
    let card_accent = if row.is_urgent {
        tp.semantic_err
    } else if row.locked {
        tp.semantic_warn
    } else {
        row.candidates
            .first()
            .map(|c| emotion_color(&c.emotion))
            .unwrap_or(tp.accent_secondary)
    };

    render_semantic_accent_card(ui, card_accent, false, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(bold_text(
                truncate_chars(&row.rule_name, 36),
                type_scale::BODY,
                tp.text_primary,
            ));
            ui.label(mono_meta(&row.rule_id, type_scale::MICRO, tp.text_muted));
            semantic_badge(ui, tp, domain_label_zh(&row.domain), tp.accent_secondary);
            semantic_badge(
                ui,
                tp,
                if row.locked {
                    "已锁定"
                } else {
                    "自动演化"
                },
                if row.locked {
                    tp.semantic_warn
                } else {
                    tp.semantic_ok
                },
            );
            semantic_badge(ui, tp, pool_source_label_zh(&row.source), tp.text_secondary);
            if row.is_urgent {
                semantic_badge(ui, tp, "紧急安全护栏", tp.semantic_err);
            }
            if let Some(last) = row.last_emitted.as_deref() {
                semantic_badge(
                    ui,
                    tp,
                    &format!("上次: {}", emotion_code_label_zh(last)),
                    emotion_color(last),
                );
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if action_pill_button(
                    ui,
                    Some(IconKind::RefreshSync),
                    "重置池",
                    tp.text_secondary,
                    false,
                    elapsed,
                )
                .clicked()
                    && !busy
                {
                    act = Some(AlwaysOnIntentAction::ResetRulePool(row.rule_id.clone()));
                }

                let lock_lbl = if row.locked {
                    "解锁情绪池"
                } else {
                    "锁定情绪池"
                };
                if action_pill_button(
                    ui,
                    Some(IconKind::Lock),
                    lock_lbl,
                    if row.locked {
                        tp.semantic_ok
                    } else {
                        tp.semantic_warn
                    },
                    false,
                    elapsed,
                )
                .clicked()
                    && !busy
                {
                    act = Some(AlwaysOnIntentAction::ToggleRuleLock {
                        rule_id: row.rule_id.clone(),
                        locked: !row.locked,
                    });
                }
            });
        });

        ui.add_space(8.0);
        if row.candidates.is_empty() {
            ui.label(
                RichText::new("该规则暂未分配候选情绪项，将按人格档案动态回退。")
                    .size(type_scale::MICRO)
                    .color(tp.text_muted),
            );
        } else {
            for cand in &row.candidates {
                let col = emotion_color(&cand.emotion);
                let pct = (cand.weight * 100.0).clamp(0.0, 100.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.allocate_ui(vec2(148.0, 18.0), |ui| {
                        ui.horizontal(|ui| {
                            ui.label(bold_text(
                                emotion_code_label_zh(&cand.emotion),
                                type_scale::MICRO,
                                col,
                            ));
                            ui.label(mono_meta(&cand.emotion, type_scale::MICRO, tp.text_muted));
                        });
                    });
                    ui.allocate_ui(vec2(52.0, 18.0), |ui| {
                        ui.label(mono_meta(format!("{pct:.0}%"), type_scale::MICRO, col));
                    });
                    draw_aurora_progress(ui, cand.weight, col, 8.0);
                });
                ui.add_space(4.0);
            }
        }
    });

    act
}
