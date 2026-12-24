use super::{
    draw_aurora_progress, filter_chip, format_bytes_human, ledger_type_color, ledger_type_label,
    paint_hmm_phase_dot_matrix, render_chip_badge, render_empty_glass_notice,
    render_hmm_phase_glow_badge, render_icon_disc, render_inline_icon, render_kpi_glass_tile,
    render_mini_stat, render_section_title, render_semantic_accent_card, themed_glass_card,
    truncate_chars, EchoSubTab, HmmDeliveryRecord, HmmSessionWindow, HmmWindowPhase, PanelsState,
};
use crate::api::ApiHub;
use crate::models::{HmmPushedItem, HmmTraceStep};
use crate::theme::{active_palette, palette};
use crate::ui_kit::{action_pill_button, status_beacon, IconKind};
use egui::{
    pos2, vec2, CornerRadius, Frame, Margin, RichText, ScrollArea, Sense, Stroke, Ui,
};

// ════════════════════════════════════════════════════════════════════════════
// 子页 4：HMM 推理窗口 + 候选《墨》一键审核队列
// ════════════════════════════════════════════════════════════════════════════

pub(super) fn render_echo_hmm_subtab(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut PanelsState,
    elapsed: f32,
) {
    let tp = active_palette();
    state.sync_hmm_windows();
    if super::pulse_review::render(ui, api, &mut state.pulse_review) {
        return;
    }

    // 首次进入 HMM 子页按需懒加载候选《墨》审核队列
    if !state.hmm_candidates_loaded && !state.hmm_candidates_busy {
        state.hmm_candidates_loaded = true;
        state.hmm_candidates_busy = true;
        state.hmm_candidates_error = None;
        api.fetch_hmm_candidates();
    }

    ScrollArea::vertical()
        .id_salt("echo_hmm_scroll")
        .auto_shrink([false; 2])
        .show(ui, |ui| {
            // 顶部双列：左侧对话观测输入台，右侧实时话题连贯度与脉冲仪
            ui.columns(2, |cols| {
                themed_glass_card(&mut cols[0], Some(tp.accent_primary), |ui| {
                    render_section_title(
                        ui,
                        IconKind::Sparkles,
                        "会话级 HMM 观测输入",
                        tp.accent_primary,
                        elapsed,
                    );
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("会话 ID:").size(12.0).color(tp.text_muted));
                        ui.add(
                            egui::TextEdit::singleline(&mut state.hmm_session_id)
                                .hint_text("如 desktop-live")
                                .desired_width(180.0)
                                .margin(Margin::symmetric(8, 5)),
                        );
                    });
                    ui.add_space(6.0);
                    ui.add(
                        egui::TextEdit::multiline(&mut state.hmm_input_text)
                            .hint_text("输入本轮对话或话题文本，喂入 HMM 图脉冲观察临时权重累积与 Top-1 主动推送…")
                            .desired_rows(3)
                            .desired_width(f32::INFINITY)
                            .margin(Margin::symmetric(10, 8)),
                    );
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        let can_obs = !state.hmm_busy && !state.hmm_input_text.trim().is_empty();
                        if action_pill_button(
                            ui,
                            Some(IconKind::Play),
                            if state.hmm_busy {
                                "脉冲扩散中…"
                            } else {
                                "喂入一轮观测"
                            },
                            tp.accent_primary,
                            can_obs,
                            elapsed,
                        )
                        .clicked()
                            && can_obs
                        {
                            state.hmm_busy = true;
                            state.hmm_error = None;
                            let sid = if state.hmm_session_id.trim().is_empty() {
                                "desktop-live".to_string()
                            } else {
                                state.hmm_session_id.trim().to_string()
                            };
                            api.observe_hmm(sid, state.hmm_input_text.trim().to_string());
                        }

                        if action_pill_button(
                            ui,
                            Some(IconKind::RefreshSync),
                            "重置权重",
                            crate::theme::active_palette().semantic_warn,
                            false,
                            elapsed,
                        )
                        .clicked()
                            && !state.hmm_busy
                        {
                            let sid = if state.hmm_session_id.trim().is_empty() {
                                "desktop-live".to_string()
                            } else {
                                state.hmm_session_id.trim().to_string()
                            };
                            if let Some(win) = state.hmm_windows.get_mut(&sid) {
                                win.phase = HmmWindowPhase::Unloaded;
                                win.active_ptr = None;
                                win.active_node_id = None;
                                win.active_weight = None;
                                win.active_snippet = None;
                                win.active_chain.clear();
                                let cur_turn = win.turn;
                                let cur_ver = win.stage_version;
                                win.push_history(HmmDeliveryRecord {
                                    turn: cur_turn,
                                    stage_version: cur_ver,
                                    phase: HmmWindowPhase::Unloaded,
                                    ptr: None,
                                    node_id: None,
                                    weight: None,
                                    snippet: None,
                                    note: "手动重置临时权重并回收窗口".to_string(),
                                });
                            }
                            api.reset_hmm(sid);
                        }

                        if action_pill_button(
                            ui,
                            Some(IconKind::Layers),
                            "同步会话态",
                            tp.accent_secondary,
                            false,
                            elapsed,
                        )
                        .clicked()
                        {
                            api.fetch_hmm_state(None);
                            state.hmm_candidates_busy = true;
                            api.fetch_hmm_candidates();
                        }
                    });
                });

                // 右侧：实时话题连贯度仪表卡
                let obs = state.hmm_last_observe.as_ref();
                let continuity = obs.map(|o| o.continuity).unwrap_or(0.0);
                let shifted = obs.map(|o| o.topic_shifted).unwrap_or(false);
                let cont_col = if shifted {
                    crate::theme::active_palette().semantic_warn
                } else if continuity >= 0.4 {
                    crate::theme::active_palette().semantic_ok
                } else {
                    tp.accent_secondary
                };
                themed_glass_card(&mut cols[1], Some(cont_col), |ui| {
                    ui.horizontal_wrapped(|ui| {
                        render_section_title(
                            ui,
                            IconKind::VitalPulse,
                            "话题连贯度与临时权重场",
                            cont_col,
                            elapsed,
                        );
                        ui.scope(|ui| {
                            if let Some(o) = obs {
                                status_beacon(
                                    ui,
                                    if o.topic_shifted {
                                        "话题转移·已回收旧场"
                                    } else {
                                        "话题驻留·权重累积"
                                    },
                                    cont_col,
                                    !o.topic_shifted,
                                    elapsed,
                                );
                            }
                        });
                    });
                    ui.add_space(8.0);

                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new("实时话题连贯度")
                                .size(12.0)
                                .color(tp.text_secondary),
                        );
                        ui.scope(|ui| {
                            ui.label(
                                crate::ui_kit::bold_text(format!(
                                    "{:.0}%",
                                    (continuity * 100.0).clamp(0.0, 100.0)
                                ), 14.0, cont_col),
                            );
                        });
                    });
                    ui.add_space(4.0);
                    draw_aurora_progress(ui, continuity as f32, cont_col, 8.0);
                    ui.add_space(8.0);

                    if let Some(o) = obs {
                        ui.horizontal_wrapped(|ui| {
                            render_chip_badge(
                                ui,
                                &format!("轮次 Turn {}", o.turn),
                                tp.accent_secondary,
                            );
                            render_chip_badge(
                                ui,
                                &format!("纪元 Epoch {}", o.topic_epoch),
                                tp.accent_primary,
                            );
                            render_chip_badge(
                                ui,
                                &format!("活跃节点 {}", o.active_node_count),
                                crate::theme::active_palette().semantic_ok,
                            );
                            render_chip_badge(
                                ui,
                                &format!("已回收 {}", o.reclaimed),
                                crate::theme::active_palette().semantic_warn,
                            );
                            if let Some(ms) = o.ms {
                                render_chip_badge(ui, &format!("{ms}ms"), tp.text_muted);
                            }
                        });
                        if !o.terms.is_empty() {
                            ui.add_space(6.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new("提取词项:").size(12.0).color(tp.text_muted),
                                );
                                for t in o.terms.iter().take(8) {
                                    render_chip_badge(ui, t, crate::theme::active_palette().accent_highlight);
                                }
                            });
                        }
                    } else if let Some(st) = &state.hmm_state {
                        ui.label(
                            RichText::new(format!(
                                "当前内存驻留活跃会话 {} 个（上限 {}）；在左侧喂入 2 轮相关话题即可观察 Top-1 聚焦推送。",
                                st.sessions.len(),
                                st.config
                                    .as_ref()
                                    .and_then(|c| c.min_turns_for_push)
                                    .unwrap_or(2)
                            ))
                            .size(12.0)
                            .color(tp.text_secondary),
                        );
                    } else {
                        ui.label(
                            RichText::new("等待同步 /api/echo/hmm/state 或在左侧喂入观测文本…")
                                .size(12.0)
                                .color(tp.text_muted),
                        );
                    }
                });
            });

            if let Some(err) = state.hmm_error.as_deref() {
                ui.add_space(8.0);
                themed_glass_card(ui, Some(crate::theme::active_palette().semantic_err), |ui| {
                    ui.horizontal(|ui| {
                        render_inline_icon(ui, IconKind::Error, 14.0, crate::theme::active_palette().semantic_err, elapsed);
                        ui.label(RichText::new(err).size(12.5).color(crate::theme::active_palette().semantic_err));
                    });
                });
            }

            // ── 高亮微光 Top-1 主动推送主推卡 ───────────────────────────────
            let active_push: Option<HmmPushedItem> = state
                .hmm_last_observe
                .as_ref()
                .and_then(|o| o.pushed.clone())
                .or_else(|| {
                    state
                        .hmm_state
                        .as_ref()
                        .and_then(|s| s.last_pushed.clone())
                });

            if let Some(pushed) = active_push {
                ui.add_space(12.0);
                render_hmm_top1_push_card(ui, api, state, &pushed, elapsed);
            }

            // ── v2.0.0 新增核心区：HMM 候选《墨》一键审核队列 ──────────────
            ui.add_space(12.0);
            render_hmm_candidates_queue_card(ui, api, state, elapsed);

            ui.add_space(12.0);

            // ── 下方双栏：Top 候选热度榜 + 活跃 HMM 会话列表 ───────────────
            let push_threshold = state
                .hmm_state
                .as_ref()
                .and_then(|s| s.config.as_ref())
                .and_then(|c| c.push_threshold)
                .unwrap_or(0.72);
            let candidates = state
                .hmm_last_observe
                .as_ref()
                .map(|o| o.top_candidates.clone())
                .filter(|v| !v.is_empty())
                .or_else(|| state.hmm_state.as_ref().map(|s| s.hot_nodes.clone()))
                .unwrap_or_default();

            let sessions = state
                .hmm_state
                .as_ref()
                .map(|s| s.sessions.clone())
                .unwrap_or_default();

            ui.columns(2, |cols| {
                themed_glass_card(&mut cols[0], Some(tp.accent_secondary), |ui| {
                    ui.set_min_width(ui.available_width());
                    render_section_title(
                        ui,
                        IconKind::Layers,
                        &format!("Top 候选热度榜（推送阈值 {push_threshold:.2}）"),
                        tp.accent_secondary,
                        elapsed,
                    );
                    ui.add_space(8.0);
                    if candidates.is_empty() {
                        ui.label(
                            RichText::new(
                                "暂无候选激活节点，连续喂入同话题观测后将展示图扩散热度。",
                            )
                            .size(12.0)
                            .color(tp.text_muted),
                        );
                    } else {
                        for (idx, c) in candidates.iter().enumerate() {
                            let ratio =
                                (c.ephemeral_weight / push_threshold.max(0.1)).clamp(0.0, 1.0)
                                    as f32;
                            let col = if c.ephemeral_weight >= push_threshold {
                                crate::theme::active_palette().semantic_ok
                            } else {
                                tp.accent_secondary
                            };
                            ui.horizontal_wrapped(|ui| {
                                render_chip_badge(ui, &format!("#{}", idx + 1), col);
                                let ptr_txt = c.ptr.as_deref().unwrap_or(&c.node_id).to_string();
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&ptr_txt)
                                            .monospace()
                                            .size(12.0)
                                            .color(tp.text_primary),
                                    )
                                    .truncate(),
                                )
                                .on_hover_text(&ptr_txt);
                                ui.scope(|ui| {
                                    ui.label(
                                        RichText::new(format!(
                                            "w={:.3} · {} 轮",
                                            c.ephemeral_weight, c.turns_accumulated
                                        ))
                                        .size(12.0)
                                        .color(col),
                                    );
                                });
                            });
                            ui.add_space(3.0);
                            draw_aurora_progress(ui, ratio, col, 5.0);
                            ui.add_space(6.0);
                        }
                    }
                });

                themed_glass_card(&mut cols[1], Some(crate::theme::active_palette().accent_highlight), |ui| {
                    ui.set_min_width(ui.available_width());
                    render_section_title(
                        ui,
                        IconKind::FederationMesh,
                        &format!("活跃 HMM 会话态 ({})", sessions.len()),
                        crate::theme::active_palette().accent_highlight,
                        elapsed,
                    );
                    ui.add_space(8.0);
                    if sessions.is_empty() {
                        ui.label(
                            RichText::new(
                                "当前没有驻留中的 HMM 会话，喂入第一轮观测后将自动创建。",
                            )
                            .size(12.0)
                            .color(tp.text_muted),
                        );
                    } else {
                        for sess in &sessions {
                            let is_cur = sess.session_id == state.hmm_session_id;
                            let win_phase = state
                                .hmm_windows
                                .get(&sess.session_id)
                                .map(|w| w.phase)
                                .unwrap_or(HmmWindowPhase::Observing);
                            let stage_v = state
                                .hmm_windows
                                .get(&sess.session_id)
                                .map(|w| w.stage_version)
                                .unwrap_or(0);
                            Frame::NONE
                                .fill(palette::mix_color(
                                    tp.bg_input,
                                    crate::theme::active_palette().accent_highlight,
                                    if is_cur { 0.12 } else { 0.02 },
                                    210,
                                ))
                                .stroke(Stroke::new(
                                    1.0_f32,
                                    if is_cur {
                                        palette::with_alpha(crate::theme::active_palette().accent_highlight, 145)
                                    } else {
                                        palette::with_alpha(tp.border_glass, 120)
                                    },
                                ))
                                .corner_radius(CornerRadius::same(10))
                                .inner_margin(Margin::symmetric(10, 7))
                                .show(ui, |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        let short_sid = if sess.session_id.chars().count() > 22 {
                                            let prefix: String =
                                                sess.session_id.chars().take(18).collect();
                                            format!("{prefix}…")
                                        } else {
                                            sess.session_id.clone()
                                        };
                                        ui.add(
                                            egui::Label::new(crate::ui_kit::mono_meta(
                                                &short_sid,
                                                12.0,
                                                tp.text_primary,
                                            ))
                                            .truncate(),
                                        )
                                        .on_hover_text(&sess.session_id);
                                        render_chip_badge(
                                            ui,
                                            win_phase.label_zh(),
                                            win_phase.color(),
                                        );
                                        render_chip_badge(
                                            ui,
                                            &format!("stageVersion v{stage_v}"),
                                            tp.accent_primary,
                                        );
                                        render_chip_badge(
                                            ui,
                                            &format!("T{}", sess.turn),
                                            tp.accent_secondary,
                                        );
                                        if action_pill_button(
                                            ui,
                                            Some(IconKind::ChevronRight),
                                            if is_cur { "当前" } else { "观察" },
                                            crate::theme::active_palette().accent_highlight,
                                            is_cur,
                                            elapsed,
                                        )
                                        .clicked()
                                        {
                                            state.hmm_session_id = sess.session_id.clone();
                                            api.fetch_hmm_state(Some(
                                                sess.session_id.clone(),
                                            ));
                                        }
                                    });
                                    if let Some(ptr) = sess.last_pushed_ptr.as_deref() {
                                        ui.label(
                                            RichText::new(format!(
                                                "活跃门牌: {ptr} · 节点 {} · 推送 {} · 采纳 {}",
                                                sess.active_node_count,
                                                sess.total_pushes,
                                                sess.total_acks
                                            ))
                                            .monospace()
                                            .size(12.0)
                                            .color(tp.accent_primary),
                                        );
                                    }
                                });
                            ui.add_space(5.0);
                        }
                    }
                });
            });

            // ── 全宽：活跃会话独立观察与投递窗口 ─────────────────────────────
            ui.add_space(12.0);
            render_hmm_session_windows_board(ui, api, state, elapsed);
        });
}

/// v2.0.0 新增：HMM 候选《墨》一键审核队列（支持 accept / dismiss 与 promise 安全红线提示）。
fn render_hmm_candidates_queue_card(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut PanelsState,
    elapsed: f32,
) {
    let tp = active_palette();
    let pending_cnt = state
        .hmm_candidates
        .as_ref()
        .map(|c| {
            let live = c
                .candidates
                .iter()
                .filter(|x| x.status.is_empty() || x.status == "pending")
                .count();
            live.max(c.pending_count)
        })
        .unwrap_or(0);
    let total_cnt = state
        .hmm_candidates
        .as_ref()
        .map(|c| c.candidates.len())
        .unwrap_or(0);

    let mut decide_req: Option<(String, &'static str)> = None;
    let mut open_ptr_req: Option<String> = None;

    themed_glass_card(
        ui,
        Some(crate::theme::active_palette().accent_highlight),
        |ui| {
            ui.horizontal_wrapped(|ui| {
                render_section_title(
                    ui,
                    IconKind::InkLedger,
                    "候选《墨》一键审核队列 (/api/echo/hmm/candidates)",
                    crate::theme::active_palette().accent_highlight,
                    elapsed,
                );
                render_chip_badge(
                    ui,
                    &format!("待审核 {pending_cnt}"),
                    if pending_cnt > 0 {
                        crate::theme::active_palette().semantic_warn
                    } else {
                        crate::theme::active_palette().semantic_ok
                    },
                );
                if filter_chip(
                    ui,
                    "仅看待审核",
                    Some(pending_cnt as u64),
                    !state.hmm_candidate_show_all,
                    crate::theme::active_palette().accent_highlight,
                    elapsed,
                )
                .clicked()
                {
                    state.hmm_candidate_show_all = false;
                }
                if filter_chip(
                    ui,
                    "全部候选",
                    Some(total_cnt as u64),
                    state.hmm_candidate_show_all,
                    tp.accent_secondary,
                    elapsed,
                )
                .clicked()
                {
                    state.hmm_candidate_show_all = true;
                }

                ui.scope(|ui| {
                    if action_pill_button(
                        ui,
                        Some(IconKind::RefreshSync),
                        if state.hmm_candidates_busy {
                            "拉取中…"
                        } else {
                            "刷新候选队列"
                        },
                        tp.accent_secondary,
                        false,
                        elapsed,
                    )
                    .clicked()
                        && !state.hmm_candidates_busy
                    {
                        state.hmm_candidates_busy = true;
                        state.hmm_candidates_error = None;
                        api.fetch_hmm_candidates();
                    }
                });
            });

            // 最近一次审核决策回执（尤其原样呈现后端 promise 拒写安全红线提示）
            if let Some(dec) = &state.hmm_candidate_last_decide {
                ui.add_space(7.0);
                let is_promise_guard = dec.code.as_deref() == Some("PROMISE_HUMAN_REQUIRED");
                let col = if dec.ok {
                    crate::theme::active_palette().semantic_ok
                } else if is_promise_guard {
                    crate::theme::active_palette().semantic_err
                } else {
                    crate::theme::active_palette().semantic_warn
                };
                Frame::NONE
                    .fill(palette::mix_color(tp.bg_input, col, 0.14, 228))
                    .stroke(Stroke::new(1.1_f32, palette::with_alpha(col, 175)))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            render_inline_icon(
                                ui,
                                if dec.ok {
                                    IconKind::Check
                                } else if is_promise_guard {
                                    IconKind::Lock
                                } else {
                                    IconKind::Warn
                                },
                                14.0,
                                col,
                                elapsed,
                            );
                            if let Some(code) = dec.code.as_deref().filter(|s| !s.is_empty()) {
                                render_chip_badge(ui, code, col);
                            }
                            if dec.ok {
                                let row_tag = dec
                                    .ledger_row
                                    .as_ref()
                                    .map(|r| format!("已采纳落库 墨:{}", r.row_id))
                                    .or_else(|| {
                                        dec.candidate
                                            .as_ref()
                                            .and_then(|c| c.ledger_row_id)
                                            .map(|id| format!("已采纳落库 墨:{id}"))
                                    })
                                    .unwrap_or_else(|| {
                                        if dec.decision.as_deref() == Some("dismiss") {
                                            "已搁置忽略该候选《墨》".to_string()
                                        } else {
                                            "候选《墨》审核已生效".to_string()
                                        }
                                    });
                                ui.label(
                                    RichText::new(row_tag)
                                        .size(12.5)
                                        .color(crate::theme::active_palette().semantic_ok),
                                );
                            } else {
                                let msg = dec
                                    .error
                                    .as_deref()
                                    .or(dec.reason.as_deref())
                                    .unwrap_or("审核决策被后端安全策略拒绝");
                                ui.label(crate::ui_kit::bold_text(msg, 12.5, col));
                            }
                        });
                    });
            }

            if let Some(err) = state.hmm_candidates_error.as_deref() {
                ui.add_space(6.0);
                ui.label(
                    RichText::new(format!("候选《墨》队列异常: {err}"))
                        .size(12.0)
                        .color(crate::theme::active_palette().semantic_err),
                );
            }

            ui.add_space(8.0);

            let items = state
                .hmm_candidates
                .as_ref()
                .map(|r| r.candidates.as_slice())
                .unwrap_or(&[]);

            let visible: Vec<_> = items
                .iter()
                .filter(|c| {
                    state.hmm_candidate_show_all || c.status.is_empty() || c.status == "pending"
                })
                .collect();

            if visible.is_empty() {
                render_empty_glass_notice(
                    ui,
                    IconKind::InkLedger,
                    if state.hmm_candidates_busy {
                        "正在从后端拉取自动提炼的候选《墨》审核队列…"
                    } else {
                        "当前暂无待审核候选《墨》；HMM 在跨轮/跨平台高置信收敛后会自动提炼候选条目送入此审核队列。"
                    },
                    crate::theme::active_palette().accent_highlight,
                    elapsed,
                );
                return;
            }

            for cand in visible {
                let ty_col = ledger_type_color(&cand.r#type);
                let is_pending = cand.status.is_empty() || cand.status == "pending";
                let is_busy_this =
                    state.hmm_candidate_deciding_id.as_deref() == Some(cand.id.as_str());
                render_semantic_accent_card(ui, ty_col, is_pending && cand.cross_platform, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        let zh = ledger_type_label(&cand.r#type);
                        render_chip_badge(ui, &format!("{} {zh}", cand.r#type), ty_col);
                        if let Some(conf) = cand.confidence {
                            let pct = (conf * 100.0).clamp(0.0, 100.0);
                            render_chip_badge(
                                ui,
                                &format!("置信度 {pct:.0}%"),
                                if conf >= 0.85 {
                                    crate::theme::active_palette().semantic_ok
                                } else {
                                    tp.accent_secondary
                                },
                            );
                        }
                        if cand.cross_platform {
                            render_chip_badge(
                                ui,
                                "跨平台汇聚",
                                crate::theme::active_palette().seal_red,
                            );
                        }
                        let st_lbl = match cand.status.as_str() {
                            "accepted" => {
                                ("已采纳落库", crate::theme::active_palette().semantic_ok)
                            }
                            "dismissed" => ("已搁置忽略", tp.text_muted),
                            _ => (
                                "待审核 pending",
                                crate::theme::active_palette().semantic_warn,
                            ),
                        };
                        render_chip_badge(ui, st_lbl.0, st_lbl.1);
                        if let Some(rid) = cand.ledger_row_id {
                            render_chip_badge(
                                ui,
                                &format!("墨:{rid}"),
                                crate::theme::active_palette().accent_highlight,
                            );
                        }
                        if !cand.session_id.is_empty() {
                            ui.label(
                                RichText::new(format!("会话 {}", cand.session_id))
                                    .monospace()
                                    .size(12.0)
                                    .color(tp.text_muted),
                            );
                        }

                        ui.scope(|ui| {
                            if is_pending {
                                if action_pill_button(
                                    ui,
                                    Some(IconKind::Close),
                                    "搁置忽略",
                                    tp.text_secondary,
                                    false,
                                    elapsed,
                                )
                                .clicked()
                                    && !is_busy_this
                                {
                                    decide_req = Some((cand.id.clone(), "dismiss"));
                                }
                                if action_pill_button(
                                    ui,
                                    Some(IconKind::Check),
                                    if is_busy_this {
                                        "提交中…"
                                    } else {
                                        "一键采纳落库"
                                    },
                                    crate::theme::active_palette().semantic_ok,
                                    !is_busy_this,
                                    elapsed,
                                )
                                .clicked()
                                    && !is_busy_this
                                {
                                    decide_req = Some((cand.id.clone(), "accept"));
                                }
                            }
                            if let Some(ptr) = cand
                                .primary_ptr
                                .as_deref()
                                .or(cand.r#ref.as_deref())
                                .filter(|s| !s.trim().is_empty())
                            {
                                if action_pill_button(
                                    ui,
                                    Some(IconKind::Layers),
                                    "原文",
                                    tp.accent_secondary,
                                    false,
                                    elapsed,
                                )
                                .clicked()
                                {
                                    open_ptr_req = Some(ptr.to_string());
                                }
                            }
                        });
                    });

                    ui.add_space(5.0);
                    ui.label(RichText::new(&cand.text).size(12.5).color(tp.text_primary));

                    if cand.r#type == "promise" && is_pending {
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                        render_inline_icon(ui, IconKind::Lock, 12.5, crate::theme::active_palette().semantic_err, elapsed);
                        ui.label(
                            RichText::new(
                                "安全红线提示: promise 类型受人签双闸硬保护，后端决策接口将拒绝自动落库。",
                            )
                            .size(12.0)
                            .color(crate::theme::active_palette().semantic_err),
                        );
                    });
                    }

                    ui.add_space(5.0);
                    ui.horizontal_wrapped(|ui| {
                        if let Some(ptr) =
                            cand.primary_ptr.as_deref().filter(|s| !s.trim().is_empty())
                        {
                            ui.label(
                                RichText::new(format!("primary_ptr: {ptr}"))
                                    .monospace()
                                    .size(12.0)
                                    .color(crate::theme::active_palette().semantic_ok),
                            );
                        }
                        if let Some(feel) = cand.feel.as_deref().filter(|s| !s.trim().is_empty()) {
                            ui.label(
                                RichText::new(format!("感受: {feel}"))
                                    .size(12.0)
                                    .color(crate::theme::active_palette().seal_red),
                            );
                        }
                        for term in cand.source_terms.iter().take(6) {
                            render_chip_badge(ui, term, tp.accent_secondary);
                        }
                    });
                });
                ui.add_space(6.0);
            }
        },
    );

    if let Some((cid, action)) = decide_req {
        state.hmm_candidate_deciding_id = Some(cid.clone());
        state.hmm_candidates_error = None;
        api.decide_hmm_candidate(cid, action.to_string());
    }
    if let Some(ptr) = open_ptr_req {
        state.echo_sub_tab = EchoSubTab::Search;
        state.open_echo_evidence(api,ptr,None);
    }
}

fn render_hmm_session_windows_board(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut PanelsState,
    elapsed: f32,
) {
    let tp = active_palette();
    let windows: Vec<HmmSessionWindow> = state.hmm_windows.values().cloned().collect();
    let mut open_ptr_req: Option<String> = None;
    let mut focus_sid_req: Option<String> = None;

    themed_glass_card(ui, Some(tp.accent_primary), |ui| {
        ui.horizontal_wrapped(|ui| {
            render_section_title(
                ui,
                IconKind::Layers,
                &format!("活跃会话独立观察与投递窗口 ({} 窗口)", windows.len()),
                tp.accent_primary,
                elapsed,
            );
        });
        ui.add_space(5.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
            for phase in [
                HmmWindowPhase::Observing,
                HmmWindowPhase::Loaded,
                HmmWindowPhase::Held,
                HmmWindowPhase::Updated,
                HmmWindowPhase::Unloaded,
            ] {
                render_chip_badge(ui, phase.label_zh(), phase.color());
            }
        });
        ui.add_space(8.0);

        if windows.is_empty() {
            render_empty_glass_notice(
                ui,
                IconKind::Sparkles,
                "暂无活跃会话观察窗口；喂入一轮观测或点击「同步会话态」后，将为每个会话独立展示窗口态、stageVersion、activeChain 与最近投递历史。",
                tp.accent_primary,
                elapsed,
            );
            return;
        }

        for win in &windows {
            let phase_col = win.phase.color();
            let is_cur = win.session_id == state.hmm_session_id;
            render_semantic_accent_card(ui, phase_col, is_cur, |ui| {
                ui.horizontal_wrapped(|ui| {
                    render_hmm_phase_glow_badge(ui, win.phase, elapsed);
                    ui.add(
                        egui::Label::new(crate::ui_kit::mono_meta(
                            &win.session_id,
                            12.0,
                            tp.text_primary,
                        ))
                        .truncate(),
                    )
                    .on_hover_text(&win.session_id);
                    render_chip_badge(
                        ui,
                        &format!("stageVersion v{}", win.stage_version),
                        tp.accent_primary,
                    );
                    render_chip_badge(
                        ui,
                        &format!("Turn {} · Epoch {}", win.turn, win.topic_epoch),
                        tp.accent_secondary,
                    );
                    render_chip_badge(
                        ui,
                        &format!(
                            "活跃节点 {} · 推送 {} · 采纳 {} · 回收 {}",
                            win.active_node_count,
                            win.total_pushes,
                            win.total_acks,
                            win.total_reclaimed
                        ),
                        tp.text_secondary,
                    );

                    if let Some(ptr) = win.active_ptr.as_deref() {
                        if action_pill_button(
                            ui,
                            Some(IconKind::Layers),
                            "展开一手原文",
                            crate::theme::active_palette().semantic_ok,
                            false,
                            elapsed,
                        )
                        .clicked()
                        {
                            open_ptr_req = Some(ptr.to_string());
                        }
                    }
                    if !is_cur
                        && action_pill_button(
                            ui,
                            Some(IconKind::ChevronRight),
                            "聚焦此会话",
                            phase_col,
                            false,
                            elapsed,
                        )
                        .clicked()
                    {
                        focus_sid_req = Some(win.session_id.clone());
                    }
                });

                ui.add_space(6.0);
                paint_hmm_phase_dot_matrix(ui, win.phase, elapsed);
                ui.add_space(8.0);

                ui.columns(2, |cols| {
                    Frame::NONE
                        .fill(palette::with_alpha(tp.bg_card, 210))
                        .stroke(Stroke::new(
                            1.0_f32,
                            palette::with_alpha(tp.border_glass, 120),
                        ))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::same(10))
                        .show(&mut cols[0], |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.label(crate::ui_kit::bold_text(
                                    "当前已装载 activeChain",
                                    11.0,
                                    crate::theme::active_palette().semantic_ok,
                                ));
                                if let Some(w) = win.active_weight {
                                    render_chip_badge(
                                        ui,
                                        &format!("权重 {w:.3}"),
                                        tp.accent_primary,
                                    );
                                }
                            });
                            ui.add_space(5.0);

                            if let Some(ptr) = win.active_ptr.as_deref() {
                                let anchor_line = format!(
                                    "锚点门牌: {ptr} ({})",
                                    win.active_node_id.as_deref().unwrap_or("node")
                                );
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&anchor_line)
                                            .monospace()
                                            .size(12.0)
                                            .color(tp.accent_secondary),
                                    )
                                    .truncate(),
                                )
                                .on_hover_text(&anchor_line);
                                if let Some(snip) = win.active_snippet.as_deref() {
                                    ui.add_space(3.0);
                                    ui.label(
                                        RichText::new(truncate_chars(snip, 120))
                                            .size(12.0)
                                            .color(tp.text_primary),
                                    );
                                }
                                if !win.active_chain.is_empty() {
                                    ui.add_space(6.0);
                                    ui.horizontal_wrapped(|ui| {
                                        for (s_idx, st) in win.active_chain.iter().enumerate() {
                                            if s_idx > 0 {
                                                render_inline_icon(
                                                    ui,
                                                    IconKind::ChevronRight,
                                                    10.0,
                                                    tp.text_muted,
                                                    elapsed,
                                                );
                                            }
                                            let tag = format!(
                                                "T{} {} {}",
                                                st.turn,
                                                st.kind,
                                                st.ptr.as_deref().unwrap_or(&st.node_id)
                                            );
                                            let sc = if st.kind == "seed" {
                                                crate::theme::active_palette().semantic_ok
                                            } else {
                                                tp.accent_secondary
                                            };
                                            render_chip_badge(ui, &truncate_chars(&tag, 28), sc);
                                        }
                                    });
                                } else {
                                    ui.add_space(4.0);
                                    ui.label(
                                        RichText::new(
                                            "已锁定单锚点链，下轮脉冲到达时自动展开多跳轨迹。",
                                        )
                                        .size(12.0)
                                        .color(tp.text_muted),
                                    );
                                }
                            } else {
                                let empty_hint = match win.phase {
                                    HmmWindowPhase::Unloaded => {
                                        "旧场已回收卸载 (unloaded)，当前上下文零残留。"
                                    }
                                    _ => "观察累积中 (observing)，尚未跨过装载阈值。",
                                };
                                ui.label(RichText::new(empty_hint).size(12.0).color(tp.text_muted));
                            }

                            if !win.active_terms.is_empty() {
                                ui.add_space(5.0);
                                ui.label(
                                    RichText::new(format!(
                                        "驻留话题词: {}",
                                        win.active_terms
                                            .iter()
                                            .take(6)
                                            .cloned()
                                            .collect::<Vec<_>>()
                                            .join(" · ")
                                    ))
                                    .size(12.0)
                                    .color(crate::theme::active_palette().accent_highlight),
                                );
                            }
                        });

                    Frame::NONE
                        .fill(palette::with_alpha(tp.bg_card, 210))
                        .stroke(Stroke::new(
                            1.0_f32,
                            palette::with_alpha(tp.border_glass, 120),
                        ))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::same(10))
                        .show(&mut cols[1], |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.label(crate::ui_kit::bold_text(
                                format!("最近投递历史 ({} 条)", win.history.len()),
                                11.0,
                                tp.accent_secondary,
                            ));
                            ui.add_space(5.0);
                            if win.history.is_empty() {
                                ui.label(
                                    RichText::new("尚未发生窗口投递事件。")
                                        .size(12.0)
                                        .color(tp.text_muted),
                                );
                            } else {
                                for rec in win.history.iter().take(4) {
                                    ui.horizontal_wrapped(|ui| {
                                        render_chip_badge(
                                            ui,
                                            &format!("v{} T{}", rec.stage_version, rec.turn),
                                            tp.text_secondary,
                                        );
                                        render_chip_badge(
                                            ui,
                                            rec.phase.label_zh(),
                                            rec.phase.color(),
                                        );
                                        if let Some(p) = rec.ptr.as_deref() {
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(truncate_chars(p, 26))
                                                        .monospace()
                                                        .size(12.0)
                                                        .color(
                                                            crate::theme::active_palette()
                                                                .semantic_ok,
                                                        ),
                                                )
                                                .truncate(),
                                            )
                                            .on_hover_text(p);
                                        } else if let Some(nid) = rec.node_id.as_deref() {
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(nid)
                                                        .monospace()
                                                        .size(12.0)
                                                        .color(tp.accent_secondary),
                                                )
                                                .truncate(),
                                            )
                                            .on_hover_text(nid);
                                        }
                                        if let Some(w) = rec.weight {
                                            render_chip_badge(
                                                ui,
                                                &format!("w={w:.2}"),
                                                tp.accent_primary,
                                            );
                                        }
                                    });
                                    ui.label(
                                        RichText::new(&rec.note)
                                            .size(12.0)
                                            .color(tp.text_secondary),
                                    );
                                    if let Some(snip) = rec.snippet.as_deref() {
                                        ui.label(
                                            RichText::new(truncate_chars(snip, 78))
                                                .size(12.0)
                                                .color(tp.text_muted),
                                        );
                                    }
                                    ui.add_space(3.0);
                                }
                            }
                        });
                });
            });
            ui.add_space(8.0);
        }
    });

    if let Some(sid) = focus_sid_req {
        state.hmm_session_id = sid.clone();
        api.fetch_hmm_state(Some(sid));
    }
    if let Some(ptr) = open_ptr_req {
        state.echo_sub_tab = EchoSubTab::Search;
        state.open_echo_evidence(api,ptr,None);
    }
}

fn render_hmm_top1_push_card(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut PanelsState,
    pushed: &HmmPushedItem,
    elapsed: f32,
) {
    let tp = active_palette();
    let pulse = 0.5 + 0.5 * (elapsed * 2.4).sin();
    let glow_accent = palette::mix_color(
        crate::theme::active_palette().semantic_ok,
        tp.accent_primary,
        pulse * 0.45,
        255,
    );

    themed_glass_card(ui, Some(glow_accent), |ui| {
        ui.horizontal_wrapped(|ui| {
            render_icon_disc(
                ui,
                IconKind::Sparkles,
                crate::theme::active_palette().semantic_ok,
                30.0,
                elapsed,
            );
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.horizontal_wrapped(|ui| {
                    status_beacon(
                        ui,
                        "Top-1 聚焦主动推送触发",
                        crate::theme::active_palette().semantic_ok,
                        true,
                        elapsed,
                    );
                    render_chip_badge(
                        ui,
                        &format!("临时权重 {:.3}", pushed.ephemeral_weight),
                        tp.accent_primary,
                    );
                    render_chip_badge(
                        ui,
                        &format!("连续 {} 轮汇聚", pushed.turns_accumulated),
                        tp.accent_secondary,
                    );
                });
                ui.label(
                    RichText::new(format!(
                        "门牌 {} · 节点 {}",
                        pushed.ptr.as_deref().unwrap_or("—"),
                        pushed.node_id
                    ))
                    .monospace()
                    .size(12.0)
                    .color(crate::theme::active_palette().semantic_ok),
                );
            });

            ui.scope(|ui| {
                if pushed.acknowledged {
                    status_beacon(
                        ui,
                        "已采纳",
                        crate::theme::active_palette().semantic_ok,
                        false,
                        elapsed,
                    );
                } else if action_pill_button(
                    ui,
                    Some(IconKind::Check),
                    if state.hmm_ack_busy {
                        "采纳中…"
                    } else {
                        "显式采纳 (+1)"
                    },
                    crate::theme::active_palette().semantic_ok,
                    true,
                    elapsed,
                )
                .clicked()
                    && !state.hmm_ack_busy
                {
                    state.hmm_ack_busy = true;
                    api.ack_hmm_from_user_click(
                        state.hmm_session_id.clone(),
                        pushed.ptr.clone(),
                        Some(pushed.node_id.clone()),
                        pushed.sid.clone(),
                    );
                }

                if let Some(ptr) = pushed.ptr.as_deref() {
                    if action_pill_button(
                        ui,
                        Some(IconKind::Layers),
                        "展开一手原文",
                        tp.accent_secondary,
                        false,
                        elapsed,
                    )
                    .clicked()
                    {
                        state.echo_sub_tab = EchoSubTab::Search;
                        state.open_echo_evidence(api,ptr.to_string(),pushed.sid.clone());
                    }
                }
            });
        });

        ui.add_space(10.0);

        Frame::NONE
            .fill(palette::mix_color(
                tp.bg_input,
                crate::theme::active_palette().semantic_ok,
                0.08,
                224,
            ))
            .stroke(Stroke::new(
                1.0_f32,
                palette::with_alpha(crate::theme::active_palette().semantic_ok, 118),
            ))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                let txt = pushed
                    .snippet
                    .as_deref()
                    .unwrap_or("(该图节点暂无摘要片段，可点击右上角展开一手原文)");
                ui.label(RichText::new(txt).size(12.5).color(tp.text_primary));
            });

        if !pushed.reasoning_trace.is_empty() {
            ui.add_space(12.0);
            render_section_title(
                ui,
                IconKind::Layers,
                &format!("推理溯源链 ({} 步图脉冲轨迹)", pushed.reasoning_trace.len()),
                tp.accent_primary,
                elapsed,
            );
            ui.add_space(8.0);
            render_hmm_reasoning_timeline(ui, &pushed.reasoning_trace);
        }
    });
}

fn render_hmm_reasoning_timeline(ui: &mut Ui, steps: &[HmmTraceStep]) {
    let tp = active_palette();
    for (idx, step) in steps.iter().enumerate() {
        let is_last = idx + 1 == steps.len();
        let col = match step.kind.as_str() {
            "seed" => crate::theme::active_palette().semantic_ok,
            "spread-1hop" => tp.accent_secondary,
            _ => tp.accent_primary,
        };
        let kind_zh = match step.kind.as_str() {
            "seed" => "种子激活",
            "spread-1hop" => "一跳扩散",
            "spread-2hop" => "二跳汇聚",
            other => other,
        };

        ui.horizontal_top(|ui| {
            let (axis_r, _) = ui.allocate_exact_size(vec2(24.0, 56.0), Sense::hover());
            let p = ui.painter();
            let node_c = pos2(axis_r.center().x, axis_r.top() + 14.0);
            if idx > 0 {
                p.line_segment(
                    [pos2(node_c.x, axis_r.top()), pos2(node_c.x, node_c.y - 6.0)],
                    Stroke::new(1.5_f32, palette::with_alpha(col, 130)),
                );
            }
            if !is_last {
                p.line_segment(
                    [
                        pos2(node_c.x, node_c.y + 6.0),
                        pos2(node_c.x, axis_r.bottom() + 8.0),
                    ],
                    Stroke::new(1.5_f32, palette::with_alpha(tp.accent_secondary, 105)),
                );
            }
            p.circle_filled(node_c, 8.0, palette::with_alpha(col, 42));
            p.circle_filled(node_c, 4.2, col);
            p.circle_filled(node_c, 1.8, crate::theme::active_palette().specular_rim);

            Frame::NONE
                .fill(palette::with_alpha(tp.bg_input, 190))
                .stroke(Stroke::new(1.0_f32, palette::with_alpha(col, 85)))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::symmetric(10, 7))
                .show(ui, |ui| {
                    ui.set_min_width((ui.available_width() - 4.0).max(200.0));
                    ui.horizontal_wrapped(|ui| {
                        render_chip_badge(ui, &format!("步骤 {}", idx + 1), tp.text_secondary);
                        render_chip_badge(ui, &format!("Turn {}", step.turn), tp.accent_secondary);
                        render_chip_badge(ui, kind_zh, col);
                        if let Some(d) = step.delta {
                            render_chip_badge(
                                ui,
                                &format!("+{d:.3}"),
                                crate::theme::active_palette().semantic_ok,
                            );
                        }
                        if let Some(edge) = step.via_edge.as_deref() {
                            let ew = step
                                .edge_weight
                                .map(|w| format!(" ({w:.2})"))
                                .unwrap_or_default();
                            render_chip_badge(ui, &format!("边 {edge}{ew}"), tp.accent_primary);
                        }
                        if let Some(ptr) = step.ptr.as_deref() {
                            ui.label(
                                RichText::new(ptr)
                                    .monospace()
                                    .size(12.0)
                                    .color(tp.text_secondary),
                            );
                        }
                    });
                    if !step.terms.is_empty() {
                        ui.label(
                            RichText::new(format!("触发词: {}", step.terms.join(" / ")))
                                .size(12.0)
                                .color(crate::theme::active_palette().accent_highlight),
                        );
                    }
                    if let Some(snip) = step.snippet.as_deref() {
                        ui.label(
                            RichText::new(truncate_chars(snip, 140))
                                .size(12.0)
                                .color(tp.text_primary),
                        );
                    }
                });
        });
        ui.add_space(4.0);
    }
}

// ════════════════════════════════════════════════════════════════════════════
// 子页 5：索引与自动同步控制台
// ════════════════════════════════════════════════════════════════════════════

pub(super) fn render_echo_index_sync_subtab(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut PanelsState,
    elapsed: f32,
) {
    let tp = active_palette();
    ScrollArea::vertical()
        .id_salt("echo_index_sync_scroll")
        .auto_shrink([false; 2])
        .show(ui, |ui| {
            themed_glass_card(ui, Some(crate::theme::active_palette().semantic_ok), |ui| {
                ui.horizontal_wrapped(|ui| {
                    render_section_title(
                        ui,
                        IconKind::RefreshSync,
                        "ECHO 权威索引与自动增量同步控制台",
                        crate::theme::active_palette().semantic_ok,
                        elapsed,
                    );
                    ui.scope(|ui| {
                        if action_pill_button(
                            ui,
                            Some(IconKind::RefreshSync),
                            "刷新索引快照",
                            tp.accent_secondary,
                            false,
                            elapsed,
                        )
                        .clicked()
                        {
                            api.fetch_echo_authority();
                            api.fetch_echo_live();
                            api.fetch_index_status();
                        }
                        if action_pill_button(
                            ui,
                            Some(IconKind::Play),
                            if state.index_sync_busy {
                                "增量同步运行中…"
                            } else {
                                "一键触发增量同步"
                            },
                            crate::theme::active_palette().semantic_ok,
                            !state.index_sync_busy,
                            elapsed,
                        )
                        .clicked()
                            && !state.index_sync_busy
                        {
                            state.index_sync_busy = true;
                            state.index_error = None;
                            api.trigger_index_sync();
                        }
                    });
                });

                if let Some(trig) = &state.index_last_trigger {
                    ui.add_space(8.0);
                    let ok = trig.ok || trig.started;
                    let col = if ok {
                        crate::theme::active_palette().semantic_ok
                    } else {
                        crate::theme::active_palette().semantic_warn
                    };
                    Frame::NONE
                        .fill(palette::mix_color(tp.bg_input, col, 0.12, 224))
                        .stroke(Stroke::new(1.0_f32, palette::with_alpha(col, 145)))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::symmetric(12, 7))
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                render_chip_badge(
                                    ui,
                                    if ok { "增量同步已触发" } else { "触发回执" },
                                    col,
                                );
                                let detail = trig
                                    .reason
                                    .as_deref()
                                    .or(trig.detail.as_deref())
                                    .or(trig.error.as_deref())
                                    .or(trig.hint.as_deref())
                                    .unwrap_or("已向 Core 发送 POST /api/index/sync");
                                ui.label(RichText::new(detail).size(12.0).color(tp.text_primary));
                            });
                        });
                }

                if let Some(err) = state.index_error.as_deref() {
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(format!("索引同步异常: {err}"))
                            .size(12.0)
                            .color(crate::theme::active_palette().semantic_err),
                    );
                }
            });

            ui.add_space(10.0);

            let sources = state.echo_authority.as_ref().and_then(|a| a.sources.as_ref());
            let source_rows = sources
                .and_then(|s| s.rows.as_ref())
                .map(|r| r.as_slice())
                .unwrap_or(&[]);
            let aligned_opt = sources.and_then(|s| s.aligned);
            let idx_st = state.index_status.as_ref();
            let live_st = state.echo_live.as_ref();

            let draw = |ui: &mut Ui, tile_i: usize| match tile_i {
                0 => {
                let (align_val, align_col) = match aligned_opt {
                    Some(true) => ("FTS 已对齐", crate::theme::active_palette().semantic_ok),
                    Some(false) => ("待对齐", crate::theme::active_palette().semantic_warn),
                    None => ("待同步", tp.text_muted),
                };
                render_kpi_glass_tile(
                    ui,
                    IconKind::Check,
                    "权威源与 FTS 对齐",
                    align_val,
                    &format!("权威源 {} 路", source_rows.len()),
                    align_col,
                    elapsed,
                );
                }
                1 => {
                let sched_val = match idx_st {
                    Some(s) if s.running => "正在同步",
                    Some(s) if s.enabled => "自动守护开启",
                    Some(_) => "定时同步关闭",
                    None => "待同步",
                };
                let sched_sub = match idx_st {
                    Some(s) => format!(
                        "累计 {} 轮 · 周期 {}m · 耗时 {}",
                        s.runs,
                        s.interval_min.unwrap_or(0),
                        s.last_duration_ms
                            .map(|m| format!("{m}ms"))
                            .unwrap_or_else(|| "—".into())
                    ),
                    None => "GET /api/index/status".to_string(),
                };
                render_kpi_glass_tile(
                    ui,
                    IconKind::RefreshSync,
                    "自动索引守护",
                    sched_val,
                    &sched_sub,
                    tp.accent_secondary,
                    elapsed,
                );
                }
                2 => {
                let db_val = idx_st
                    .map(|s| {
                        if s.db_exists {
                            format_bytes_human(s.db_bytes)
                        } else {
                            "未建立".to_string()
                        }
                    })
                    .unwrap_or_else(|| "待同步".to_string());
                let lock_sub = match idx_st.and_then(|s| s.write_lock.as_ref()) {
                    Some(wl) if wl.locked => format!(
                        "写锁占用 ({})",
                        wl.holder
                            .as_ref()
                            .and_then(|h| h.owner.as_deref())
                            .unwrap_or("active")
                    ),
                    Some(_) => "写锁空闲 · 可安全读写".to_string(),
                    None => "等待读锁状态".to_string(),
                };
                render_kpi_glass_tile(
                    ui,
                    IconKind::Lock,
                    "meta.sqlite 体积与锁",
                    &db_val,
                    &lock_sub,
                    tp.accent_primary,
                    elapsed,
                );
                }
                _ => {
                let live_val = match live_st {
                    Some(l) if l.running == Some(true) => "增量运行中",
                    Some(l) if l.enabled == Some(true) => "实时监听就绪",
                    Some(_) => "未启用",
                    None => "待同步",
                };
                let live_sub = match live_st.and_then(|l| l.stats.as_ref()) {
                    Some(st) => format!(
                        "轮次 {} · 导入 {} · 代数 {}",
                        st.rounds.unwrap_or(0),
                        st.imported.unwrap_or(0),
                        st.last_generation.unwrap_or(0)
                    ),
                    None => "GET /api/echo-live".to_string(),
                };
                render_kpi_glass_tile(
                    ui,
                    IconKind::Sparkles,
                    "实时增量 echo-live",
                    live_val,
                    &live_sub,
                    crate::theme::active_palette().accent_highlight,
                    elapsed,
                );
                }
            };
            let cols_n = if ui.available_width() < 580.0 { 2usize } else { 4usize };
            let mut tile_i = 0usize;
            while tile_i < 4 {
                ui.columns(cols_n, |cols| {
                    for c in 0..cols_n {
                        if tile_i + c < 4 {
                            draw(&mut cols[c], tile_i + c);
                        }
                    }
                });
                tile_i += cols_n;
            }

            ui.add_space(12.0);

            ui.columns(2, |cols| {
                themed_glass_card(&mut cols[0], Some(tp.accent_secondary), |ui| {
                    ui.set_min_width(ui.available_width());
                    render_section_title(
                        ui,
                        IconKind::Layers,
                        "权威源快照明细 (v4log / log)",
                        tp.accent_secondary,
                        elapsed,
                    );
                    ui.add_space(8.0);

                    if let Some(issue) = state
                        .echo_authority
                        .as_ref()
                        .and_then(|a| a.issue.as_deref())
                        .filter(|s| !s.trim().is_empty())
                    {
                        render_chip_badge(ui, &format!("告警: {issue}"), crate::theme::active_palette().semantic_warn);
                        ui.add_space(6.0);
                    }

                    if source_rows.is_empty() {
                        render_empty_glass_notice(
                            ui,
                            IconKind::Layers,
                            "点击「刷新索引快照」拉取 GET /api/echo/authority-view 权威源词条、摘要与 FTS 对齐数据。",
                            tp.accent_secondary,
                            elapsed,
                        );
                    } else {
                        for row in source_rows {
                            let is_aligned = row.aligned.unwrap_or(false);
                            let col = if is_aligned {
                                crate::theme::active_palette().semantic_ok
                            } else {
                                crate::theme::active_palette().semantic_warn
                            };
                            let sid = row.source_id.as_deref().unwrap_or("unknown");
                            let ns = row.namespace.as_deref().unwrap_or("main");
                            let cnts = row.counts.as_ref();
                            let words = cnts.and_then(|c| c.words).unwrap_or(0);
                            let words_fts = cnts.and_then(|c| c.words_fts).unwrap_or(words);
                            let summaries = cnts.and_then(|c| c.summaries).unwrap_or(0);
                            let summaries_fts =
                                cnts.and_then(|c| c.summaries_fts).unwrap_or(summaries);

                            Frame::NONE
                                .fill(palette::mix_color(tp.bg_input, col, 0.05, 215))
                                .stroke(Stroke::new(1.0_f32, palette::with_alpha(col, 118)))
                                .corner_radius(CornerRadius::same(11))
                                .inner_margin(Margin::same(11))
                                .show(ui, |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(
                                            crate::ui_kit::mono_meta(sid, 12.5, tp.text_primary),
                                        );
                                        render_chip_badge(
                                            ui,
                                            &format!("ns:{ns}"),
                                            tp.accent_secondary,
                                        );
                                        if let Some(st) = row.state.as_deref() {
                                            render_chip_badge(ui, st, tp.accent_primary);
                                        }
                                        if let Some(gen_n) = row.generation {
                                            render_chip_badge(
                                                ui,
                                                &format!("代次 G{gen_n}"),
                                                crate::theme::active_palette().accent_highlight,
                                            );
                                        }
                                        ui.scope(|ui| {
                                            status_beacon(
                                                ui,
                                                if is_aligned {
                                                    "FTS 已对齐"
                                                } else {
                                                    "FTS 未对齐"
                                                },
                                                col,
                                                is_aligned,
                                                elapsed,
                                            );
                                        });
                                    });
                                    ui.add_space(6.0);
                                    ui.columns(3, |c| {
                                        render_mini_stat(
                                            &mut c[0],
                                            "词条 / FTS",
                                            &format!("{words} / {words_fts}"),
                                            tp.accent_secondary,
                                        );
                                        render_mini_stat(
                                            &mut c[1],
                                            "摘要 / FTS",
                                            &format!("{summaries} / {summaries_fts}"),
                                            tp.accent_primary,
                                        );
                                        render_mini_stat(
                                            &mut c[2],
                                            "游标 seq",
                                            &row.cursor_seq
                                                .map(|v| v.to_string())
                                                .unwrap_or_else(|| "—".into()),
                                            crate::theme::active_palette().semantic_ok,
                                        );
                                    });
                                    ui.add_space(4.0);
                                    ui.label(
                                        RichText::new(format!(
                                            "版本 {} · 导入时间 {}",
                                            row.source_version.as_deref().unwrap_or("—"),
                                            row.imported_at
                                                .as_deref()
                                                .or(row.built_at.as_deref())
                                                .unwrap_or("—")
                                        ))
                                        .size(12.0)
                                        .color(tp.text_muted),
                                    );
                                });
                            ui.add_space(7.0);
                        }
                    }
                });

                themed_glass_card(&mut cols[1], Some(crate::theme::active_palette().accent_highlight), |ui| {
                    ui.set_min_width(ui.available_width());
                    render_section_title(
                        ui,
                        IconKind::VitalPulse,
                        "增量同步遥测与执行日志",
                        crate::theme::active_palette().accent_highlight,
                        elapsed,
                    );
                    ui.add_space(8.0);

                    let sync_stats = state
                        .echo_authority
                        .as_ref()
                        .and_then(|a| a.sync.as_ref())
                        .and_then(|s| s.stats.as_ref())
                        .or_else(|| live_st.and_then(|l| l.stats.as_ref()));

                    if let Some(ss) = sync_stats {
                        ui.columns(3, |c| {
                            render_mini_stat(
                                &mut c[0],
                                "最近同步代数",
                                &ss.last_generation
                                    .map(|g| format!("G{g}"))
                                    .unwrap_or_else(|| "—".into()),
                                crate::theme::active_palette().semantic_ok,
                            );
                            render_mini_stat(
                                &mut c[1],
                                "最近增量耗时",
                                &ss.last_ms
                                    .map(|m| format!("{m}ms"))
                                    .unwrap_or_else(|| "—".into()),
                                tp.accent_secondary,
                            );
                            render_mini_stat(
                                &mut c[2],
                                "最近导入词条",
                                &ss.last_words
                                    .map(|w| w.to_string())
                                    .unwrap_or_else(|| "—".into()),
                                tp.accent_primary,
                            );
                        });
                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            render_chip_badge(
                                ui,
                                &format!("总轮次 {}", ss.rounds.unwrap_or(0)),
                                tp.text_secondary,
                            );
                            render_chip_badge(
                                ui,
                                &format!("导入 {}", ss.imported.unwrap_or(0)),
                                crate::theme::active_palette().semantic_ok,
                            );
                            render_chip_badge(
                                ui,
                                &format!("无变化 {}", ss.unchanged.unwrap_or(0)),
                                tp.accent_secondary,
                            );
                            let fail = ss.failed.unwrap_or(0);
                            render_chip_badge(
                                ui,
                                &format!("失败 {fail}"),
                                if fail > 0 {
                                    crate::theme::active_palette().semantic_err
                                } else {
                                    tp.text_muted
                                },
                            );
                            if let Some(code) = ss.last_code.as_deref() {
                                render_chip_badge(ui, code, crate::theme::active_palette().accent_highlight);
                            }
                        });
                        if let Some(at) = ss.last_at.as_deref() {
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(format!("最近增量时间: {at}"))
                                    .size(12.0)
                                    .color(tp.text_muted),
                            );
                        }
                    }

                    if let Some(ist) = idx_st {
                        ui.add_space(10.0);
                        ui.label(
                            crate::ui_kit::bold_text("后台全量/增量脚本执行器 (/api/index/status)", 11.0, tp.text_primary),
                        );
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(format!(
                                "上次启动: {} · 完成: {} · 退出码: {}",
                                ist.last_started_at.as_deref().unwrap_or("—"),
                                ist.last_finished_at.as_deref().unwrap_or("—"),
                                ist.last_exit_code
                                    .map(|c| c.to_string())
                                    .unwrap_or_else(|| "—".into())
                            ))
                            .size(12.0)
                            .color(tp.text_secondary),
                        );
                        if let Some(reason) = ist.last_reason.as_deref() {
                            ui.label(
                                RichText::new(format!("触发原因: {reason}"))
                                    .size(12.0)
                                    .color(tp.text_muted),
                            );
                        }
                        if let Some(sum) =
                            ist.last_summary.as_deref().filter(|s| !s.trim().is_empty())
                        {
                            ui.add_space(4.0);
                            Frame::NONE
                                .fill(palette::with_alpha(tp.bg_input, 200))
                                .stroke(Stroke::new(
                                    1.0_f32,
                                    palette::with_alpha(tp.border_glass, 120),
                                ))
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::same(8))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new(truncate_chars(sum, 260))
                                            .monospace()
                                            .size(12.0)
                                            .color(tp.text_primary),
                                    );
                                });
                        }
                        if let Some(err) = ist.last_error.as_deref().or(ist.error.as_deref()) {
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(format!("最近错误: {err}"))
                                    .size(12.0)
                                    .color(crate::theme::active_palette().semantic_err),
                            );
                        }
                        if let Some(off) = ist.schedule_off_reason.as_deref() {
                            ui.label(
                                RichText::new(format!("定时关闭说明: {off}"))
                                    .size(12.0)
                                    .color(crate::theme::active_palette().semantic_warn),
                            );
                        }
                    } else if sync_stats.is_none() {
                        render_empty_glass_notice(
                            ui,
                            IconKind::RefreshSync,
                            "等待同步 /api/index/status 与 /api/echo-live 遥测数据。",
                            crate::theme::active_palette().accent_highlight,
                            elapsed,
                        );
                    }
                });
            });
        });
}
