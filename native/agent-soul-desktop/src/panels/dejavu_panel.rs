use super::{
    draw_aurora_progress, render_chip_badge, render_empty_glass_notice, render_inline_icon,
    render_kpi_glass_tile, render_panel_header, render_section_title, themed_glass_card,
    truncate_chars, DejaVuSubTab, PanelsState,
};
use crate::api::ApiHub;
use crate::models::DejaVuCard;
use crate::theme::{active_palette, palette, scaled_px, type_scale};
use crate::ui_kit::{action_pill_button, status_beacon, IconKind};
use egui::{
    pos2, vec2, Align, Align2, CornerRadius, FontId, Layout, Rect, RichText,
    ScrollArea, Sense, Stroke, TextEdit, Ui,
};
use serde_json::json;

fn host_label_zh(host: &str) -> &'static str {
    match host {
        "antigravity" => "Antigravity",
        "dsh" => "DSH",
        "soul" => "AgentSoul",
        "any" => "任意宿主",
        _ => "未知宿主",
    }
}

fn short_time(iso: &str) -> String {
    let s = iso.trim();
    if s.chars().count() >= 16 {
        crate::panels::safe_char_slice(s, 5, 16).replace('T', " ")
    } else if s.is_empty() {
        "-".to_string()
    } else {
        s.to_string()
    }
}

pub fn render_dejavu_panel(ui: &mut Ui, api: &ApiHub, state: &mut PanelsState, elapsed: f32) {
    let tp = active_palette();

    if !state.dejavu_loaded {
        state.dejavu_loaded = true;
        api.fetch_dejavu_status();
        api.fetch_dejavu_cards();
        api.fetch_dejavu_continuity_status();
        api.fetch_dejavu_seeds();
        api.fetch_dejavu_events(80);
    }

    render_panel_header(
        ui,
        IconKind::EyeDejaVu,
        "既视感 3.0 认识卡与新会话初始化中枢",
        "本地 BGE-CLS 低延迟认识卡召回 / G7 冲突状态机 / 新会话一次性真实记忆装填",
        crate::theme::active_palette().semantic_ok,
        elapsed,
        |ui| {
            if action_pill_button(
                ui,
                Some(IconKind::RefreshSync),
                "刷新",
                tp.accent_secondary,
                false,
                elapsed,
            )
            .clicked()
            {
                api.fetch_dejavu_status();
                api.fetch_dejavu_cards();
                api.fetch_dejavu_continuity_status();
                api.fetch_dejavu_seeds();
                api.fetch_dejavu_events(80);
            }
            if action_pill_button(
                ui,
                Some(IconKind::Sparkles),
                if state.dejavu_busy {
                    "执行中..."
                } else {
                    "立即提炼一轮"
                },
                crate::theme::active_palette().semantic_warn,
                !state.dejavu_busy,
                elapsed,
            )
            .clicked()
                && !state.dejavu_busy
            {
                state.dejavu_busy = true;
                api.dejavu_post_action("tick", "/api/p/dejavu/tick", json!({}));
            }
            if action_pill_button(
                ui,
                Some(IconKind::Galaxy),
                "打开 Web 面板",
                tp.accent_primary,
                false,
                elapsed,
            )
            .clicked()
            {
                state.pending_open_url = Some("/api/p/dejavu/ui".to_string());
            }
        },
    );
    ui.add_space(10.0);

    if let Some(err) = state.dejavu_error.as_deref() {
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
                        RichText::new(format!("既视感接口异常: {err}"))
                            .size(12.5)
                            .color(crate::theme::active_palette().semantic_err),
                    );
                });
            },
        );
        ui.add_space(8.0);
    }

    // 顶部 4 格 KPI 概览
    let (active_n, arch_n, seeds_n, events_n, dev_txt, loaded_n, worker_txt, llm_txt) =
        match &state.dejavu_status {
            Some(st) => {
                let eng = st.engine.as_ref();
                let wk = st.worker.as_ref();
                (
                    st.counts.active,
                    st.counts.archived,
                    st.counts.seeds,
                    st.counts.events,
                    eng.map(|e| e.device.to_uppercase())
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| "待预热".to_string()),
                    eng.map(|e| e.active_cards_loaded).unwrap_or(0),
                    wk.map(|w| {
                        if w.running {
                            "提炼中".to_string()
                        } else if w.enabled {
                            format!("值守 ({} 轮)", w.stats.rounds)
                        } else {
                            "未启动".to_string()
                        }
                    })
                    .unwrap_or_else(|| "-".to_string()),
                    wk.map(|w| {
                        if w.llm_ready {
                            "内置 LLM 就绪".to_string()
                        } else {
                            "内置 LLM 未就绪".to_string()
                        }
                    })
                    .unwrap_or_else(|| "-".to_string()),
                )
            }
            None => (
                0,
                0,
                0,
                0,
                "-".to_string(),
                0,
                "-".to_string(),
                "-".to_string(),
            ),
        };

    let (armed, arm_sub) = match &state.dejavu_continuity {
        Some(c) if c.arm.armed => {
            let rem = c
                .remaining_sec
                .map(|s| format!("剩 {} 分钟", (s.div_ceil(60)).max(1)))
                .unwrap_or_else(|| "长期有效".to_string());
            (
                true,
                format!("{} / {}", host_label_zh(&c.arm.target_host), rem),
            )
        }
        _ => (false, "默认待命不自动注入".to_string()),
    };

    let draw = |ui: &mut Ui, tile_i: usize| match tile_i {
        0 => {
        render_kpi_glass_tile(
            ui,
            IconKind::EyeDejaVu,
            "活跃认识卡",
            &format!("{active_n}"),
            &format!("已归档 {arch_n} 张"),
            crate::theme::active_palette().semantic_ok,
            elapsed,
        );
        }
        1 => {
        render_kpi_glass_tile(
            ui,
            IconKind::Sparkles,
            "新会话记忆初始化",
            if armed { "已装填" } else { "待命" },
            &arm_sub,
            if armed {
                crate::theme::active_palette().semantic_warn
            } else {
                tp.accent_secondary
            },
            elapsed,
        );
        }
        2 => {
        render_kpi_glass_tile(
            ui,
            IconKind::DualCoreShield,
            "本地向量引擎",
            &dev_txt,
            &format!("常驻向量 {loaded_n} 张卡"),
            tp.accent_primary,
            elapsed,
        );
        }
        _ => {
        render_kpi_glass_tile(
            ui,
            IconKind::Layers,
            "异步提炼与孵化",
            &worker_txt,
            &format!("{llm_txt} / 种子 {seeds_n} / 审计 {events_n}"),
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

    ui.add_space(10.0);

    // 无框轻底雾 + 2px 底光刃子页切换条（清零旧版 nav_pill_button 框中框）
    let tp = active_palette();
    let font_px = scaled_px(type_scale::CAPTION);
    let strip = ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
        for sub in DejaVuSubTab::ALL {
            let active = state.dejavu_sub_tab == sub;
            let accent = sub.accent();
            let font = FontId::proportional(font_px);
            let galley = ui
                .painter()
                .layout_no_wrap(sub.label_zh().to_string(), font.clone(), tp.text_primary);
            let w = (galley.size().x + 20.0).max(64.0);
            let (rect, resp) = ui.allocate_exact_size(vec2(w, 29.0), Sense::click());
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if ui.is_rect_visible(rect) {
                if active || resp.hovered() {
                    ui.painter().rect_filled(
                        rect,
                        CornerRadius::same(3),
                        palette::with_alpha(accent, if active { 20 } else { 10 }),
                    );
                }
                ui.painter().text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    sub.label_zh(),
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
                if resp.has_focus() {
                    crate::ui_kit::paint_focus_ring(ui.painter(), rect, 3.0, &tp);
                }
            }
            if resp.clicked() {
                state.dejavu_sub_tab = sub;
                match sub {
                    DejaVuSubTab::Cards => api.fetch_dejavu_cards(),
                    DejaVuSubTab::Continuity => api.fetch_dejavu_continuity_status(),
                    DejaVuSubTab::SeedsEvents => {
                        api.fetch_dejavu_seeds();
                        api.fetch_dejavu_events(80);
                    }
                }
            }
        }
    });
    let sr = strip.response.rect;
    ui.painter().line_segment(
        [pos2(sr.left(), sr.bottom() + 1.0), pos2(sr.right(), sr.bottom() + 1.0)],
        Stroke::new(0.75_f32, palette::with_alpha(tp.hairline, 130)),
    );

    ui.add_space(10.0);

    match state.dejavu_sub_tab {
        DejaVuSubTab::Cards => render_dejavu_cards_tab(ui, api, state, elapsed),
        DejaVuSubTab::Continuity => render_dejavu_continuity_tab(ui, api, state, elapsed),
        DejaVuSubTab::SeedsEvents => render_dejavu_seeds_events_tab(ui, api, state, elapsed),
    }
}

fn render_dejavu_cards_tab(ui: &mut Ui, api: &ApiHub, state: &mut PanelsState, elapsed: f32) {
    let tp = active_palette();

    ScrollArea::vertical()
        .id_salt("dejavu_cards_scroll")
        .auto_shrink([false; 2])
        .show(ui, |ui| {
            // 1. 在线沙盒召回测试卡
            themed_glass_card(ui, Some(crate::theme::active_palette().semantic_ok), |ui| {
                render_section_title(
                    ui,
                    IconKind::SearchEcho,
                    "BGE-CLS 既视感沙盒召回测试",
                    crate::theme::active_palette().semantic_ok,
                    elapsed,
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let resp = ui.add(
                        TextEdit::singleline(&mut state.dejavu_recall_input)
                            .desired_width((ui.available_width() - 250.0).max(200.0))
                            .hint_text("输入一句用户发言，实测 FilterV2 过滤与认识卡向量召回..."),
                    );
                    crate::ui_kit::toggle_pill_switch(
                        ui,
                        &mut state.dejavu_recall_dry_run,
                        "干跑 (不记冷却)",
                        tp.semantic_ok,
                    );
                    let trigger = action_pill_button(
                        ui,
                        Some(IconKind::Play),
                        if state.dejavu_recall_busy {
                            "召回中..."
                        } else {
                            "测试召回"
                        },
                        crate::theme::active_palette().semantic_ok,
                        !state.dejavu_recall_busy,
                        elapsed,
                    )
                    .clicked()
                        || (resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
                    if trigger
                        && !state.dejavu_recall_busy
                        && !state.dejavu_recall_input.trim().is_empty()
                    {
                        state.dejavu_recall_busy = true;
                        api.test_dejavu_recall(
                            state.dejavu_recall_input.trim().to_string(),
                            state.dejavu_recall_dry_run,
                        );
                    }
                });

                if let Some(res) = &state.dejavu_recall_result {
                    ui.add_space(6.0);
                    if res.hit {
                        ui.horizontal_wrapped(|ui| {
                            render_chip_badge(ui, "命中", crate::theme::active_palette().semantic_ok);
                            render_chip_badge(
                                ui,
                                &format!(
                                    "s1={:.3} / z={:.2} / {}ms",
                                    res.score.unwrap_or(0.0),
                                    res.z.unwrap_or(0.0),
                                    res.ms.unwrap_or(0)
                                ),
                                tp.accent_secondary,
                            );
                        });
                        if let Some(hint) = res.hint.as_deref() {
                            ui.add_space(3.0);
                            ui.label(
                                RichText::new(hint)
                                    .monospace()
                                    .size(12.5)
                                    .color(crate::theme::active_palette().semantic_info),
                            );
                        }
                    } else {
                        let reason = res.reason.as_deref().unwrap_or("below_threshold");
                        let top_info = res
                            .top
                            .as_ref()
                            .map(|t| format!(" | 候选: {} (s1={:.3}, z={:.2})", t.topic, t.s1, t.z))
                            .unwrap_or_default();
                        ui.horizontal_wrapped(|ui| {
                            render_chip_badge(ui, "未命中", crate::theme::active_palette().semantic_warn);
                            ui.label(
                                RichText::new(format!(
                                    "原因: {reason}{top_info} | {}ms",
                                    res.ms.unwrap_or(0)
                                ))
                                .size(12.0)
                                .color(tp.text_secondary),
                            );
                        });
                    }
                }
            });

            ui.add_space(10.0);

            // 2. 筛选工具条 + 新建认识卡按钮
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    TextEdit::singleline(&mut state.dejavu_search)
                        .desired_width(220.0)
                        .hint_text("筛选主题、正文或边界..."),
                );
                for (key, label) in [
                    ("active", "活跃卡"),
                    ("status", "动态 status"),
                    ("belief", "长期 belief"),
                    ("warn", "冲突预警"),
                    ("archived", "已归档"),
                ] {
                    let sel = state.dejavu_filter == key;
                    if action_pill_button(ui, None, label, tp.accent_secondary, sel, elapsed)
                        .clicked()
                    {
                        state.dejavu_filter = key.to_string();
                    }
                }
                ui.scope(|ui| {
                    if action_pill_button(
                        ui,
                        Some(IconKind::Sparkles),
                        if state.dejavu_form_open {
                            "收起编辑表单"
                        } else {
                            "新建认识卡"
                        },
                        tp.accent_primary,
                        !state.dejavu_form_open,
                        elapsed,
                    )
                    .clicked()
                    {
                        if state.dejavu_form_open {
                            state.dejavu_form_open = false;
                        } else {
                            state.dejavu_form_open = true;
                            state.dejavu_edit_id.clear();
                            state.dejavu_edit_topic.clear();
                            state.dejavu_edit_kind = "status".to_string();
                            state.dejavu_edit_scope.clear();
                            state.dejavu_edit_text.clear();
                        }
                    }
                });
            });

            // 3. 新建 / 编辑认识卡表单
            if state.dejavu_form_open {
                ui.add_space(8.0);
                themed_glass_card(ui, Some(tp.accent_primary), |ui| {
                    let title = if state.dejavu_edit_id.is_empty() {
                        "新建认识卡"
                    } else {
                        "编辑认识卡"
                    };
                    render_section_title(ui, IconKind::InkLedger, title, tp.accent_primary, elapsed);
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("主题:").size(12.5).color(tp.text_secondary));
                        ui.add(
                            TextEdit::singleline(&mut state.dejavu_edit_topic)
                                .desired_width(220.0)
                                .hint_text("例如 阳台水培薄荷"),
                        );
                        ui.label(RichText::new("类型:").size(12.5).color(tp.text_secondary));
                        for (k, lbl) in [("status", "动态 status"), ("belief", "长期 belief")] {
                            let active = state.dejavu_edit_kind == k;
                            if action_pill_button(ui, None, lbl, crate::theme::active_palette().accent_highlight, active, elapsed)
                                .clicked()
                            {
                                state.dejavu_edit_kind = k.to_string();
                            }
                        }
                    });
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("边界:").size(12.5).color(tp.text_secondary));
                        ui.add(
                            TextEdit::singleline(&mut state.dejavu_edit_scope)
                                .desired_width((ui.available_width() - 60.0).max(220.0))
                                .hint_text("定义记录范围（记什么、不记什么）"),
                        );
                    });
                    ui.add_space(4.0);
                    ui.label(RichText::new("当前最新认识 (建议 30-65 字):").size(12.5).color(tp.text_secondary));
                    ui.add(
                        TextEdit::multiline(&mut state.dejavu_edit_text)
                            .desired_rows(2)
                            .desired_width(ui.available_width()),
                    );
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if action_pill_button(
                            ui,
                            Some(IconKind::Check),
                            "保存并重算向量",
                            crate::theme::active_palette().semantic_ok,
                            !state.dejavu_busy,
                            elapsed,
                        )
                        .clicked()
                            && !state.dejavu_busy
                            && !state.dejavu_edit_topic.trim().is_empty()
                            && !state.dejavu_edit_text.trim().is_empty()
                        {
                            state.dejavu_busy = true;
                            let mut payload = json!({
                                "topic": state.dejavu_edit_topic.trim(),
                                "cardKind": state.dejavu_edit_kind,
                                "scope": state.dejavu_edit_scope.trim(),
                                "currentText": state.dejavu_edit_text.trim(),
                            });
                            if !state.dejavu_edit_id.trim().is_empty() {
                                payload["cardId"] = json!(state.dejavu_edit_id.trim());
                            }
                            api.dejavu_post_action("upsert", "/api/p/dejavu/cards/upsert", payload);
                            state.dejavu_form_open = false;
                        }
                        if action_pill_button(
                            ui,
                            Some(IconKind::Close),
                            "取消",
                            tp.text_muted,
                            false,
                            elapsed,
                        )
                        .clicked()
                        {
                            state.dejavu_form_open = false;
                        }
                    });
                });
            }

            ui.add_space(10.0);

            // 4. 认识卡网格
            let q = state.dejavu_search.trim().to_lowercase();
            let filter_key = state.dejavu_filter.clone();
            let filtered: Vec<DejaVuCard> = state
                .dejavu_cards
                .iter()
                .filter(|c| {
                    let is_arch = c.status == "archived";
                    match filter_key.as_str() {
                        "archived" => {
                            if !is_arch {
                                return false;
                            }
                        }
                        "status" => {
                            if is_arch || c.card_kind != "status" {
                                return false;
                            }
                        }
                        "belief" => {
                            if is_arch || c.card_kind != "belief" {
                                return false;
                            }
                        }
                        "warn" => {
                            let th = if c.threshold > 0.1 { c.threshold } else { 3.5 };
                            if is_arch || c.pending_text.is_empty() || c.conflict_score < th * 0.5 {
                                return false;
                            }
                        }
                        _ => {
                            if is_arch {
                                return false;
                            }
                        }
                    }
                    if !q.is_empty() {
                        let hay = format!(
                            "{} {} {} {}",
                            c.topic, c.current_text, c.scope, c.card_id
                        )
                        .to_lowercase();
                        if !hay.contains(&q) {
                            return false;
                        }
                    }
                    true
                })
                .cloned()
                .collect();

            if filtered.is_empty() {
                render_empty_glass_notice(
                    ui,
                    IconKind::EyeDejaVu,
                    "当前筛选条件下没有认识卡。可点击右上角「新建认识卡」或运行 Day 0 冷启动工具导入。",
                    crate::theme::active_palette().semantic_ok,
                    elapsed,
                );
                return;
            }

            let mut pick_card: Option<String> = None;
            let mut edit_card: Option<DejaVuCard> = None;
            let mut toggle_status: Option<(String, &'static str)> = None;
            let mut rollback_req: Option<(String, i64)> = None;
            let mut toggle_hist_id: Option<String> = None;

            for pair in filtered.chunks(2) {
                ui.columns(pair.len(), |cols| {
                    for (idx, card) in pair.iter().enumerate() {
                        let th = if card.threshold > 0.1 {
                            card.threshold
                        } else {
                            3.5
                        };
                        let ratio = (card.conflict_score / th).clamp(0.0, 1.0) as f32;
                        let is_warn = card.status != "archived"
                            && !card.pending_text.is_empty()
                            && card.conflict_score >= th * 0.5;
                        let is_picked = state.dejavu_init_picked_cards.contains(&card.card_id);
                        let accent = if is_warn {
                            crate::theme::active_palette().semantic_warn
                        } else if is_picked {
                            crate::theme::active_palette().accent_highlight
                        } else if card.card_kind == "belief" {
                            tp.accent_primary
                        } else {
                            crate::theme::active_palette().semantic_ok
                        };

                        themed_glass_card(&mut cols[idx], Some(accent), |ui| {
                            ui.horizontal(|ui| {
                                let meta_line = format!(
                                    "{} | 确认 {} 次 | 更新 {}",
                                    card.card_id,
                                    card.confirm_count,
                                    short_time(&card.updated_at)
                                );
                                let meta_w = (ui.available_width() - 96.0).max(80.0);
                                ui.scope(|ui| {
                                    ui.set_max_width(meta_w);
                                    ui.vertical(|ui| {
                                        ui.add(
                                            egui::Label::new(crate::ui_kit::bold_text(
                                                &card.topic,
                                                14.0,
                                                tp.text_primary,
                                            ))
                                            .truncate(),
                                        )
                                        .on_hover_text(&card.topic);
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&meta_line)
                                                    .size(12.0)
                                                    .color(tp.text_muted),
                                            )
                                            .truncate(),
                                        )
                                        .on_hover_text(&meta_line);
                                    });
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    render_chip_badge(
                                        ui,
                                        if card.card_kind == "belief" {
                                            "长期 belief"
                                        } else {
                                            "动态 status"
                                        },
                                        accent,
                                    );
                                });
                            });

                            ui.add_space(5.0);
                            ui.label(
                                RichText::new(&card.current_text)
                                    .size(12.5)
                                    .color(tp.text_primary),
                            );
                            if !card.scope.is_empty() {
                                ui.add_space(3.0);
                                ui.label(
                                    RichText::new(format!("边界: {}", card.scope))
                                        .size(12.0)
                                        .color(tp.text_muted),
                                );
                            }

                            ui.add_space(5.0);
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(if is_warn {
                                        "冲突累积槽 (预警)"
                                    } else {
                                        "冲突累积槽"
                                    })
                                    .size(12.0)
                                    .color(if is_warn {
                                        crate::theme::active_palette().semantic_warn
                                    } else {
                                        tp.text_muted
                                    }),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(
                                        RichText::new(format!(
                                            "{:.2} / {:.2}",
                                            card.conflict_score, th
                                        ))
                                        .monospace()
                                        .size(12.0)
                                        .color(tp.text_secondary),
                                    );
                                });
                            });
                            draw_aurora_progress(
                                ui,
                                ratio,
                                if is_warn {
                                    crate::theme::active_palette().semantic_warn
                                } else {
                                    crate::theme::active_palette().semantic_ok
                                },
                                5.5,
                            );

                            if !card.pending_text.is_empty() {
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new(format!("待定新动向: {}", card.pending_text))
                                        .size(12.0)
                                        .color(crate::theme::active_palette().semantic_warn),
                                );
                            }

                            if !card.evidence_ptrs.is_empty() {
                                ui.add_space(4.0);
                                ui.horizontal_wrapped(|ui| {
                                    for ptr in card.evidence_ptrs.iter().take(2) {
                                        render_chip_badge(
                                            ui,
                                            &truncate_chars(ptr, 34),
                                            crate::theme::active_palette().semantic_info,
                                        );
                                    }
                                });
                            }

                            ui.add_space(6.0);
                            ui.horizontal_wrapped(|ui| {
                                if card.status != "archived"
                                    && action_pill_button(
                                        ui,
                                        None,
                                        if is_picked {
                                            "已选初始化"
                                        } else {
                                            "+ 用来初始化"
                                        },
                                        crate::theme::active_palette().accent_highlight,
                                        is_picked,
                                        elapsed,
                                    )
                                    .clicked()
                                {
                                    pick_card = Some(card.card_id.clone());
                                }
                                if action_pill_button(
                                    ui,
                                    None,
                                    "编辑",
                                    tp.accent_secondary,
                                    false,
                                    elapsed,
                                )
                                .clicked()
                                {
                                    edit_card = Some(card.clone());
                                }
                                if card.status == "archived" {
                                    if action_pill_button(
                                        ui,
                                        None,
                                        "重新激活",
                                        crate::theme::active_palette().semantic_ok,
                                        true,
                                        elapsed,
                                    )
                                    .clicked()
                                    {
                                        toggle_status = Some((card.card_id.clone(), "active"));
                                    }
                                } else if action_pill_button(
                                    ui,
                                    None,
                                    "归档",
                                    tp.text_muted,
                                    false,
                                    elapsed,
                                )
                                .clicked()
                                {
                                    toggle_status = Some((card.card_id.clone(), "archived"));
                                }
                                if !card.history.is_empty() {
                                    let opened = state.dejavu_expanded_history.as_deref()
                                        == Some(card.card_id.as_str());
                                    if action_pill_button(
                                        ui,
                                        None,
                                        &format!("历史 ({})", card.history.len()),
                                        crate::theme::active_palette().semantic_warn,
                                        opened,
                                        elapsed,
                                    )
                                    .clicked()
                                    {
                                        toggle_hist_id = Some(card.card_id.clone());
                                    }
                                }
                            });

                            if state.dejavu_expanded_history.as_deref()
                                == Some(card.card_id.as_str())
                                && !card.history.is_empty()
                            {
                                ui.add_space(6.0);
                                for h in card.history.iter().take(5) {
                                    ui.horizontal(|ui| {
                                        ui.vertical(|ui| {
                                            ui.label(
                                                RichText::new(truncate_chars(&h.text, 64))
                                                    .size(12.0)
                                                    .color(tp.text_secondary),
                                            );
                                            ui.label(
                                                RichText::new(format!(
                                                    "{} | 截止 {}",
                                                    h.reason,
                                                    short_time(&h.valid_until)
                                                ))
                                                .size(12.0)
                                                .color(tp.text_muted),
                                            );
                                        });
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            if action_pill_button(
                                                ui,
                                                None,
                                                "回滚此版",
                                                crate::theme::active_palette().semantic_warn,
                                                false,
                                                elapsed,
                                            )
                                            .clicked()
                                            {
                                                rollback_req = Some((card.card_id.clone(), h.id));
                                            }
                                        });
                                    });
                                }
                            }
                        });
                    }
                });
                ui.add_space(8.0);
            }

            if let Some(cid) = pick_card {
                if !state.dejavu_init_picked_cards.contains(&cid) {
                    if state.dejavu_init_picked_cards.len() >= 3 {
                        state.dejavu_init_picked_cards.remove(0);
                    }
                    state.dejavu_init_picked_cards.push(cid);
                }
                state.dejavu_init_mode = "cards".to_string();
                state.dejavu_sub_tab = DejaVuSubTab::Continuity;
                trigger_continuity_preview(api, state);
            }
            if let Some(card) = edit_card {
                state.dejavu_form_open = true;
                state.dejavu_edit_id = card.card_id;
                state.dejavu_edit_topic = card.topic;
                state.dejavu_edit_kind = card.card_kind;
                state.dejavu_edit_scope = card.scope;
                state.dejavu_edit_text = card.current_text;
            }
            if let Some((cid, st)) = toggle_status {
                state.dejavu_busy = true;
                api.dejavu_post_action(
                    "archive",
                    "/api/p/dejavu/cards/archive",
                    json!({ "cardId": cid, "status": st }),
                );
            }
            if let Some((cid, hid)) = rollback_req {
                state.dejavu_busy = true;
                api.dejavu_post_action(
                    "rollback",
                    "/api/p/dejavu/cards/rollback",
                    json!({ "cardId": cid, "historyId": hid }),
                );
            }
            if let Some(cid) = toggle_hist_id {
                if state.dejavu_expanded_history.as_deref() == Some(cid.as_str()) {
                    state.dejavu_expanded_history = None;
                } else {
                    state.dejavu_expanded_history = Some(cid);
                }
            }
        });
}

fn trigger_continuity_preview(api: &ApiHub, state: &mut PanelsState) {
    state.dejavu_preview_busy = true;
    api.preview_dejavu_continuity(json!({
        "mode": state.dejavu_init_mode,
        "sessionId": state.dejavu_init_session_id,
        "cardIds": state.dejavu_init_picked_cards,
        "turns": state.dejavu_init_turns,
        "maxChars": state.dejavu_init_max_chars,
        "includeOverview": state.dejavu_init_include_overview,
    }));
}

fn render_dejavu_continuity_tab(ui: &mut Ui, api: &ApiHub, state: &mut PanelsState, elapsed: f32) {
    let tp = active_palette();

    ScrollArea::vertical()
        .id_salt("dejavu_continuity_scroll")
        .auto_shrink([false; 2])
        .show(ui, |ui| {
            // 已装填横幅
            if let Some(c) = state.dejavu_continuity.clone() {
                if c.arm.armed {
                    let rem = c
                        .remaining_sec
                        .map(|s| format!("{} 分钟", s.div_ceil(60).max(1)))
                        .unwrap_or_else(|| "长期有效".to_string());
                    themed_glass_card(
                        ui,
                        Some(crate::theme::active_palette().semantic_warn),
                        |ui| {
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.label(crate::ui_kit::bold_text(
                                        "已装填：仅对下一个符合条件的真实人类新会话注入一次",
                                        14.0,
                                        crate::theme::active_palette().semantic_warn,
                                    ));
                                    ui.label(
                                        RichText::new(format!(
                                            "目标宿主: {} | 来源: {} | 约 {} tokens | 剩余: {}",
                                            host_label_zh(&c.arm.target_host),
                                            c.arm.source_summary,
                                            c.arm.est_tokens,
                                            rem
                                        ))
                                        .size(12.0)
                                        .color(tp.text_secondary),
                                    );
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if action_pill_button(
                                        ui,
                                        Some(IconKind::Close),
                                        "撤回装填",
                                        crate::theme::active_palette().semantic_warn,
                                        false,
                                        elapsed,
                                    )
                                    .clicked()
                                        && !state.dejavu_busy
                                    {
                                        state.dejavu_busy = true;
                                        api.dejavu_post_action(
                                            "disarm",
                                            "/api/p/dejavu/continuity/disarm",
                                            json!({}),
                                        );
                                    }
                                });
                            });
                        },
                    );
                    ui.add_space(10.0);
                }
            }

            // 左右双栏：配置 vs 所见即所得预览
            ui.columns(2, |cols| {
                themed_glass_card(&mut cols[0], Some(tp.accent_secondary), |ui| {
                    render_section_title(
                        ui,
                        IconKind::Sparkles,
                        "1. 选择新会话初始化来源",
                        tp.accent_secondary,
                        elapsed,
                    );
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        for (m, lbl) in [
                            ("latest_tail", "最近主会话热尾"),
                            ("cards", "指定认识卡主题"),
                            ("session", "指定历史主会话"),
                        ] {
                            let sel = state.dejavu_init_mode == m;
                            if action_pill_button(
                                ui,
                                None,
                                lbl,
                                crate::theme::active_palette().semantic_ok,
                                sel,
                                elapsed,
                            )
                            .clicked()
                            {
                                state.dejavu_init_mode = m.to_string();
                                trigger_continuity_preview(api, state);
                            }
                        }
                    });
                    ui.add_space(8.0);

                    if state.dejavu_init_mode == "cards" {
                        ui.label(
                            RichText::new("已选认识卡 (最多 3 张，可在卡片页点「+ 用来初始化」):")
                                .size(12.0)
                                .color(tp.text_secondary),
                        );
                        let mut remove_id: Option<String> = None;
                        ui.horizontal_wrapped(|ui| {
                            if state.dejavu_init_picked_cards.is_empty() {
                                ui.label(
                                    RichText::new("尚未选择认识卡")
                                        .size(12.0)
                                        .color(tp.text_muted),
                                );
                            } else {
                                for cid in &state.dejavu_init_picked_cards {
                                    let topic = state
                                        .dejavu_cards
                                        .iter()
                                        .find(|x| &x.card_id == cid)
                                        .map(|x| x.topic.as_str())
                                        .unwrap_or(cid.as_str());
                                    if action_pill_button(
                                        ui,
                                        Some(IconKind::Close),
                                        topic,
                                        crate::theme::active_palette().accent_highlight,
                                        true,
                                        elapsed,
                                    )
                                    .clicked()
                                    {
                                        remove_id = Some(cid.clone());
                                    }
                                }
                            }
                        });
                        if let Some(rm) = remove_id {
                            state.dejavu_init_picked_cards.retain(|x| x != &rm);
                        }
                        ui.add_space(4.0);
                    }

                    if state.dejavu_init_mode == "session" {
                        let mains = state
                            .dejavu_continuity
                            .as_ref()
                            .map(|c| c.main_sessions.clone())
                            .unwrap_or_default();
                        if state.dejavu_init_session_id.is_empty() {
                            if let Some(first) = mains.first() {
                                state.dejavu_init_session_id = first.session_id.clone();
                            }
                        }
                        let sel_label = truncate_chars(&state.dejavu_init_session_id, 32);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("选择历史主会话")
                                    .size(crate::theme::type_scale::CAPTION)
                                    .color(tp.text_secondary),
                            );
                            crate::ui_kit::styled_dropdown(
                                ui,
                                "dejavu_init_main_session_dd",
                                &sel_label,
                                280.0,
                                tp.accent_primary,
                                |ui, close| {
                                    for m in &mains {
                                        let lbl = format!(
                                            "[{}] {} ({}轮) {}",
                                            host_label_zh(&m.host),
                                            short_time(m.last_at.as_deref().unwrap_or("")),
                                            m.clean_turns,
                                            truncate_chars(&m.last_user_preview, 24)
                                        );
                                        let is_sel = state.dejavu_init_session_id == m.session_id;
                                        if crate::ui_kit::styled_dropdown_option(
                                            ui,
                                            &lbl,
                                            is_sel,
                                            tp.accent_primary,
                                        )
                                        .clicked()
                                        {
                                            state.dejavu_init_session_id = m.session_id.clone();
                                            *close = true;
                                        }
                                    }
                                },
                            );
                        });
                        ui.add_space(6.0);
                    }

                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new("目标宿主:")
                                .size(12.0)
                                .color(tp.text_secondary),
                        );
                        for (h, lbl) in [
                            ("any", "任意宿主"),
                            ("antigravity", "Antigravity"),
                            ("dsh", "DSH"),
                            ("soul", "AgentSoul"),
                        ] {
                            let sel = state.dejavu_init_target_host == h;
                            if action_pill_button(ui, None, lbl, tp.accent_primary, sel, elapsed)
                                .clicked()
                            {
                                state.dejavu_init_target_host = h.to_string();
                            }
                        }
                    });
                    ui.add_space(6.0);

                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new("热尾轮数:")
                                .size(12.0)
                                .color(tp.text_secondary),
                        );
                        crate::ui_kit::styled_stepper(
                            ui,
                            &mut state.dejavu_init_turns,
                            1..=8,
                            1.0,
                            "",
                            tp.accent_primary,
                        );
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new("字数预算:")
                                .size(12.0)
                                .color(tp.text_secondary),
                        );
                        crate::ui_kit::styled_stepper(
                            ui,
                            &mut state.dejavu_init_max_chars,
                            800..=4500,
                            100.0,
                            "",
                            tp.accent_secondary,
                        );
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new("TTL(分):")
                                .size(12.0)
                                .color(tp.text_secondary),
                        );
                        crate::ui_kit::styled_stepper(
                            ui,
                            &mut state.dejavu_init_ttl_min,
                            0..=720,
                            10.0,
                            "",
                            tp.accent_highlight,
                        );
                    });
                    ui.add_space(6.0);
                    crate::ui_kit::toggle_pill_switch(
                        ui,
                        &mut state.dejavu_init_include_overview,
                        "附带近期活跃主线底图 (最多 6 张动态认识卡)",
                        tp.accent_primary,
                    );
                    ui.add_space(10.0);

                    ui.horizontal_wrapped(|ui| {
                        if action_pill_button(
                            ui,
                            Some(IconKind::RefreshSync),
                            if state.dejavu_preview_busy {
                                "拉取中..."
                            } else {
                                "生成 / 刷新预览"
                            },
                            tp.accent_secondary,
                            false,
                            elapsed,
                        )
                        .clicked()
                            && !state.dejavu_preview_busy
                        {
                            trigger_continuity_preview(api, state);
                        }
                        if action_pill_button(
                            ui,
                            Some(IconKind::Check),
                            "确认装填给下一个新会话",
                            crate::theme::active_palette().semantic_warn,
                            !state.dejavu_busy,
                            elapsed,
                        )
                        .clicked()
                            && !state.dejavu_busy
                        {
                            state.dejavu_busy = true;
                            let custom = state.dejavu_preview_text.trim().to_string();
                            let mut payload = json!({
                                "mode": state.dejavu_init_mode,
                                "targetHost": state.dejavu_init_target_host,
                                "sessionId": state.dejavu_init_session_id,
                                "cardIds": state.dejavu_init_picked_cards,
                                "turns": state.dejavu_init_turns,
                                "maxChars": state.dejavu_init_max_chars,
                                "includeOverview": state.dejavu_init_include_overview,
                                "ttlMinutes": state.dejavu_init_ttl_min,
                                "sourceSummary": state.dejavu_preview_summary,
                            });
                            if !custom.is_empty() {
                                payload["customText"] = json!(custom);
                            }
                            api.dejavu_post_action("arm", "/api/p/dejavu/continuity/arm", payload);
                        }
                    });
                });

                themed_glass_card(
                    &mut cols[1],
                    Some(crate::theme::active_palette().semantic_ok),
                    |ui| {
                        ui.horizontal(|ui| {
                            render_section_title(
                                ui,
                                IconKind::InkLedger,
                                "2. 注入内容实时预览 (装填前可编辑)",
                                crate::theme::active_palette().semantic_ok,
                                elapsed,
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if state.dejavu_preview_tokens > 0 {
                                    render_chip_badge(
                                        ui,
                                        &format!(
                                            "{} 字 / ~{} tok",
                                            state.dejavu_preview_text.chars().count(),
                                            state.dejavu_preview_tokens
                                        ),
                                        crate::theme::active_palette().semantic_info,
                                    );
                                }
                            });
                        });
                        if !state.dejavu_preview_summary.is_empty() {
                            ui.label(
                                RichText::new(format!("来源: {}", state.dejavu_preview_summary))
                                    .size(12.0)
                                    .color(tp.text_muted),
                            );
                        }
                        ui.add_space(6.0);
                        ui.add(
                            TextEdit::multiline(&mut state.dejavu_preview_text)
                                .desired_rows(12)
                                .desired_width(ui.available_width())
                                .hint_text("点击左侧「生成 / 刷新预览」拉取真实对话原文与认识..."),
                        );
                    },
                );
            });

            ui.add_space(12.0);

            // 消费审计日志
            themed_glass_card(
                ui,
                Some(crate::theme::active_palette().accent_highlight),
                |ui| {
                    render_section_title(
                        ui,
                        IconKind::Layers,
                        "新会话初始化消费审计日志",
                        crate::theme::active_palette().accent_highlight,
                        elapsed,
                    );
                    ui.add_space(6.0);
                    let logs = state
                        .dejavu_continuity
                        .as_ref()
                        .map(|c| c.logs.as_slice())
                        .unwrap_or(&[]);
                    if logs.is_empty() {
                        ui.label(
                            RichText::new("暂无新会话初始化消费记录")
                                .size(12.5)
                                .color(tp.text_muted),
                        );
                    } else {
                        for l in logs.iter().take(15) {
                            ui.horizontal_wrapped(|ui| {
                                render_chip_badge(ui, &short_time(&l.at), tp.text_muted);
                                render_chip_badge(
                                    ui,
                                    host_label_zh(&l.host),
                                    crate::theme::active_palette().semantic_ok,
                                );
                                ui.label(
                                    RichText::new(truncate_chars(&l.session_id, 22))
                                        .monospace()
                                        .size(12.0)
                                        .color(tp.text_secondary),
                                );
                                ui.label(
                                    RichText::new(format!(
                                        "{} ({}字 / ~{} tok)",
                                        truncate_chars(&l.source_summary, 36),
                                        l.chars,
                                        l.est_tokens
                                    ))
                                    .size(12.0)
                                    .color(tp.text_primary),
                                );
                            });
                            ui.add_space(3.0);
                        }
                    }
                },
            );
        });
}

fn render_dejavu_seeds_events_tab(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut PanelsState,
    elapsed: f32,
) {
    let tp = active_palette();

    ScrollArea::vertical()
        .id_salt("dejavu_seeds_events_scroll")
        .auto_shrink([false; 2])
        .show(ui, |ui| {
            ui.columns(2, |cols| {
                themed_glass_card(
                    &mut cols[0],
                    Some(crate::theme::active_palette().accent_highlight),
                    |ui| {
                        render_section_title(
                            ui,
                            IconKind::Sparkles,
                            &format!("种子孵化池 ({})", state.dejavu_seeds.len()),
                            crate::theme::active_palette().accent_highlight,
                            elapsed,
                        );
                        ui.add_space(6.0);
                        if state.dejavu_seeds.is_empty() {
                            ui.label(
                                RichText::new(
                                    "孵化池为空（新话题跨 2 个不同会话复现后自动转正为认识卡）",
                                )
                                .size(12.0)
                                .color(tp.text_muted),
                            );
                        } else {
                            let mut del_seed: Option<String> = None;
                            for s in &state.dejavu_seeds {
                                ui.horizontal(|ui| {
                                    ui.vertical(|ui| {
                                        ui.label(crate::ui_kit::bold_text(
                                            &s.seed_topic,
                                            12.5,
                                            tp.text_primary,
                                        ));
                                        ui.label(
                                            RichText::new(&s.note)
                                                .size(12.0)
                                                .color(tp.text_secondary),
                                        );
                                        ui.label(
                                            RichText::new(format!(
                                                "{} | {}",
                                                short_time(&s.created_at),
                                                truncate_chars(&s.trigger_ptr, 36)
                                            ))
                                            .monospace()
                                            .size(12.0)
                                            .color(tp.text_muted),
                                        );
                                    });
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if action_pill_button(
                                            ui,
                                            Some(IconKind::Close),
                                            "删除",
                                            crate::theme::active_palette().semantic_err,
                                            false,
                                            elapsed,
                                        )
                                        .clicked()
                                        {
                                            del_seed = Some(s.seed_id.clone());
                                        }
                                    });
                                });
                                ui.separator();
                            }
                            if let Some(sid) = del_seed {
                                state.dejavu_busy = true;
                                api.dejavu_post_action(
                                    "seed_delete",
                                    "/api/p/dejavu/seeds/delete",
                                    json!({ "seedId": sid }),
                                );
                            }
                        }
                    },
                );

                themed_glass_card(
                    &mut cols[1],
                    Some(crate::theme::active_palette().semantic_warn),
                    |ui| {
                        render_section_title(
                            ui,
                            IconKind::Layers,
                            &format!("G7 冲突与提炼审计日志 ({})", state.dejavu_events.len()),
                            crate::theme::active_palette().semantic_warn,
                            elapsed,
                        );
                        ui.add_space(6.0);
                        if state.dejavu_events.is_empty() {
                            ui.label(
                                RichText::new("暂无异步提炼审计事件")
                                    .size(12.0)
                                    .color(tp.text_muted),
                            );
                        } else {
                            for e in state.dejavu_events.iter().take(25) {
                                let col = if e.action == "flip" {
                                    crate::theme::active_palette().semantic_warn
                                } else if e.action == "incubate_new_card" {
                                    crate::theme::active_palette().semantic_ok
                                } else {
                                    tp.accent_secondary
                                };
                                ui.horizontal_wrapped(|ui| {
                                    status_beacon(ui, &e.action, col, e.action == "flip", elapsed);
                                    ui.label(
                                        RichText::new(format!(
                                            "{} | {} | {}/{} | +{:.2} -> {:.2}/T={:.2}",
                                            short_time(&e.at),
                                            e.card_id,
                                            e.eff_relation,
                                            e.hardness,
                                            e.delta_score,
                                            e.score_after,
                                            e.threshold
                                        ))
                                        .monospace()
                                        .size(12.0)
                                        .color(tp.text_secondary),
                                    );
                                });
                                if !e.candidate.is_empty() {
                                    ui.label(
                                        RichText::new(truncate_chars(&e.candidate, 80))
                                            .size(12.0)
                                            .color(tp.text_primary),
                                    );
                                }
                                ui.add_space(4.0);
                            }
                        }
                    },
                );
            });
        });
}
