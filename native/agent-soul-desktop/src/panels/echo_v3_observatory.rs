// native/agent-soul-desktop/src/panels/echo_v3_observatory.rs
// AgentSoul v3.0 ECHO 神经观测台（反射弧透视 / 微观适应度生态位 / Darwin-ECHO 进化实验室）
// 独立模块化组件，严格遵循 active_palette() 与 >= 11px 字号规范，100% 适配全部 20 主题。

use super::{render_chip_badge, render_section_title, themed_glass_card, PanelsState};
use crate::api::ApiHub;
use crate::theme::{active_palette, palette, type_scale};
use crate::ui_kit::{action_pill_button, IconKind};
use egui::{vec2, Align, CornerRadius, FontId, Frame, Layout, Margin, RichText, ScrollArea, Stroke, Ui};
use serde_json::{json, Value};

#[derive(Debug, Clone)]
pub struct EchoV3ObservatoryState {
    pub loaded: bool,
    pub loading: bool,
    pub snapshot: Option<Value>,
    pub last_error: Option<String>,
    pub recall_query: String,
    pub recall_stage: String,
    pub recall_busy: bool,
    pub recall_result: Option<Value>,
    pub action_busy: bool,
    pub action_message: Option<String>,
}

impl Default for EchoV3ObservatoryState {
    fn default() -> Self {
        Self {
            loaded: false,
            loading: false,
            snapshot: None,
            last_error: None,
            recall_query: String::new(),
            recall_stage: "auto".to_string(),
            recall_busy: false,
            recall_result: None,
            action_busy: false,
            action_message: None,
        }
    }
}

pub fn render_echo_v3_observatory_subtab(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut PanelsState,
    elapsed: f32,
) {
    let tp = active_palette();

    if !state.echo_v3.loaded && !state.echo_v3.loading {
        state.echo_v3.loaded = true;
        state.echo_v3.loading = true;
        api.fetch_echo_v3_observatory();
    }

    ScrollArea::vertical()
        .id_salt("echo_v3_observatory_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            // ── 顶部哲学横幅 + 刷新 ───────────────────────────────────────────
            themed_glass_card(ui, Some(tp.accent_primary), |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new("ECHO v3.0 神经观测台 · 反射弧 / 适应度 / Darwin 进化")
                                .font(FontId::new(15.5, crate::theme::font_family_bold()))
                                .color(tp.text_primary),
                        );
                        ui.label(
                            RichText::new("全忆永不删（Lossless Total Recall）· 自然选择只裁决主动唤起权，原话永久可按门牌回溯")
                                .size(type_scale::CAPTION)
                                .color(tp.text_secondary),
                        );
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if action_pill_button(
                            ui,
                            Some(IconKind::RefreshSync),
                            if state.echo_v3.loading { "同步中..." } else { "刷新观测态" },
                            tp.accent_primary,
                            false,
                            elapsed,
                        )
                        .clicked()
                            && !state.echo_v3.loading
                        {
                            state.echo_v3.loading = true;
                            api.fetch_echo_v3_observatory();
                        }
                    });
                });

                if let Some(err) = &state.echo_v3.last_error {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(format!("观测接口提示：{err}"))
                            .size(type_scale::MICRO)
                            .color(tp.semantic_err),
                    );
                }
                if let Some(msg) = &state.echo_v3.action_message {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(msg)
                            .size(type_scale::MICRO)
                            .color(tp.semantic_ok),
                    );
                }
            });

            ui.add_space(10.0);

            let snap = state.echo_v3.snapshot.clone();
            let status = snap.as_ref().and_then(|v| v.get("status"));
            let counters = status.and_then(|s| s.get("counters"));
            let fit_counts = status.and_then(|s| s.get("fitness"));
            let fitness_obj = snap.as_ref().and_then(|v| v.get("fitness"));
            let darwin_obj = snap.as_ref().and_then(|v| v.get("darwin"));
            let traces_arr = snap
                .as_ref()
                .and_then(|v| v.get("traces"))
                .and_then(|t| t.get("traces"))
                .and_then(|a| a.as_array());

            // ── 1. 六格 KPI 神经遥测概览 ───────────────────────────────────────
            let l0_cnt = counters.and_then(|c| c.get("l0ShortCircuits")).and_then(Value::as_u64).unwrap_or(0);
            let l1_cnt = counters.and_then(|c| c.get("l1Recalls")).and_then(Value::as_u64).unwrap_or(0);
            let l2_cnt = counters.and_then(|c| c.get("l2DeepRecalls")).and_then(Value::as_u64).unwrap_or(0);
            let abstain_cnt = counters.and_then(|c| c.get("cragAbstain")).and_then(Value::as_u64).unwrap_or(0);
            let total_cnt = counters.and_then(|c| c.get("totalRecalls")).and_then(Value::as_u64).unwrap_or(0);
            let dedup_cnt = counters.and_then(|c| c.get("dedupedByActivePtrs")).and_then(Value::as_u64).unwrap_or(0);
            let cold_in_cnt = counters.and_then(|c| c.get("coldPageIns")).and_then(Value::as_u64).unwrap_or(0);
            let l0_pool_cnt = fit_counts.and_then(|f| f.get("l0Reflex")).and_then(Value::as_u64).unwrap_or(0);
            let l2_pool_cnt = fit_counts.and_then(|f| f.get("l2Dormant")).and_then(Value::as_u64).unwrap_or(0);
            let abs_pct = if total_cnt > 0 { (abstain_cnt * 100) / total_cnt } else { 0 };

            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                let kpis = [
                    ("L0 脊髓短路", format!("{l0_cnt}"), "<5ms 确定性直达", tp.semantic_ok),
                    ("L1 直觉召回", format!("{l1_cnt}"), "四路 RRF + CRAG", tp.accent_primary),
                    ("L2 海马深潜", format!("{l2_cnt}"), "按需 ONNX 精排", tp.accent_secondary),
                    ("CRAG 降噪弃权", format!("{abstain_cnt} ({abs_pct}%)"), "宁缺毋滥闭嘴", tp.semantic_warn),
                    ("换气去重 / 回页", format!("{dedup_cnt} / {cold_in_cnt}"), "双向虚拟内存契约", tp.semantic_info),
                    ("金牌 / 休眠池", format!("{l0_pool_cnt} / {l2_pool_cnt}"), "微观自然选择", tp.accent_highlight),
                ];
                for (title, val, sub, col) in kpis {
                    Frame::NONE
                        .fill(palette::with_alpha(tp.surface_2, 215))
                        .stroke(Stroke::new(1.0_f32, palette::with_alpha(col, 95)))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::symmetric(12, 9))
                        .show(ui, |ui| {
                            ui.set_min_width(142.0);
                            ui.label(RichText::new(title).size(type_scale::MICRO).color(tp.text_muted));
                            ui.label(
                                RichText::new(val)
                                    .font(FontId::new(17.0, crate::theme::font_family_bold()))
                                    .color(col),
                            );
                            ui.label(RichText::new(sub).size(type_scale::MICRO).color(tp.text_secondary));
                        });
                }
            });

            ui.add_space(10.0);

            // ── 2. 交互式 L0/L1/L2 反射弧透视测试 ─────────────────────────────
            themed_glass_card(ui, Some(tp.accent_secondary), |ui| {
                render_section_title(ui, IconKind::SearchEcho, "L0 / L1 / L2 三级神经反射弧透视查询", tp.accent_secondary, elapsed);
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut state.echo_v3.recall_query)
                            .desired_width(340.0)
                            .hint_text("输入问题测试反射弧分流与 CRAG（例：ECONNREFUSED 3002 / budgetRatio）…"),
                    );
                    for (code, label) in [("auto", "自动 L0/L1"), ("L0", "仅 L0"), ("L2", "L2 深潜")] {
                        let active = state.echo_v3.recall_stage == code;
                        if ui.selectable_label(active, RichText::new(label).size(type_scale::CAPTION)).clicked() {
                            state.echo_v3.recall_stage = code.to_string();
                        }
                    }
                    let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if (action_pill_button(
                        ui,
                        Some(IconKind::SearchEcho),
                        if state.echo_v3.recall_busy { "透视中..." } else { "透视测试" },
                        tp.accent_secondary,
                        true,
                        elapsed,
                    )
                    .clicked()
                        || enter)
                        && !state.echo_v3.recall_busy
                        && !state.echo_v3.recall_query.trim().is_empty()
                    {
                        state.echo_v3.recall_busy = true;
                        api.run_echo_v3_recall(
                            state.echo_v3.recall_query.trim().to_string(),
                            state.echo_v3.recall_stage.clone(),
                        );
                    }
                });

                if let Some(res) = &state.echo_v3.recall_result {
                    ui.add_space(8.0);
                    let stage = res.get("stage").and_then(Value::as_str).unwrap_or("-");
                    let verdict = res.get("verdict").and_then(Value::as_str).unwrap_or("-");
                    let conf = res.get("confidence").and_then(Value::as_f64).unwrap_or(0.0);
                    let ms = res.get("ms").and_then(Value::as_u64).unwrap_or(0);
                    ui.horizontal_wrapped(|ui| {
                        render_chip_badge(ui, &format!("阶段 {stage}"), tp.accent_primary);
                        let vc = match verdict {
                            "high" => tp.semantic_ok,
                            "ambiguous" => tp.semantic_warn,
                            _ => tp.text_muted,
                        };
                        render_chip_badge(ui, &format!("CRAG {verdict} ({conf:.2})"), vc);
                        render_chip_badge(ui, &format!("耗时 {ms}ms"), tp.semantic_info);
                    });

                    if let Some(items) = res.get("results").and_then(Value::as_array) {
                        if items.is_empty() {
                            let reason = res
                                .get("abstainReason")
                                .and_then(Value::as_str)
                                .unwrap_or("CRAG 判定证据不足，已静默弃权（0 噪音）");
                            ui.add_space(4.0);
                            ui.label(RichText::new(reason).size(type_scale::CAPTION).color(tp.text_muted));
                        } else {
                            for (idx, it) in items.iter().take(4).enumerate() {
                                let ptr = it.get("ptr").and_then(Value::as_str).unwrap_or("-");
                                let sc = it.get("score").and_then(Value::as_f64).unwrap_or(0.0);
                                let snip = it.get("snippet").and_then(Value::as_str).unwrap_or("");
                                ui.add_space(4.0);
                                Frame::NONE
                                    .fill(palette::with_alpha(tp.surface_1, 210))
                                    .stroke(Stroke::new(1.0_f32, palette::with_alpha(tp.text_muted, 65)))
                                    .corner_radius(CornerRadius::same(8))
                                    .inner_margin(Margin::symmetric(10, 7))
                                    .show(ui, |ui| {
                                        ui.label(
                                            RichText::new(format!("#{}  {}  ·  score {:.4}", idx + 1, ptr, sc))
                                                .size(type_scale::MICRO)
                                                .color(tp.accent_secondary),
                                        );
                                        ui.label(
                                            RichText::new(snip.chars().take(180).collect::<String>())
                                                .size(type_scale::CAPTION)
                                                .color(tp.text_primary),
                                        );
                                    });
                            }
                        }
                    }
                }
            });

            ui.add_space(10.0);

            // ── 3. 微观适应度生态位双栏（L0 金牌池 | L2 休眠池） ──────────────
            let l0_items = fitness_obj
                .and_then(|f| f.get("l0Reflex"))
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let l2_items = fitness_obj
                .and_then(|f| f.get("l2Dormant"))
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();

            ui.columns(2, |cols| {
                themed_glass_card(&mut cols[0], Some(tp.semantic_ok), |ui| {
                    render_section_title(ui, IconKind::Sparkles, &format!("L0 金牌记忆池 ({})", l0_items.len()), tp.semantic_ok, elapsed);
                    ui.add_space(6.0);
                    if l0_items.is_empty() {
                        ui.label(RichText::new("暂无晋升的 L0 金牌记忆（随对话采纳自动晋升）").size(type_scale::CAPTION).color(tp.text_muted));
                    } else {
                        for it in l0_items.iter().take(8) {
                            let id = it.get("id").and_then(Value::as_str).unwrap_or("-").to_string();
                            let fval = it.get("fitness").and_then(Value::as_f64).unwrap_or(0.0);
                            let wins = it.get("wins").and_then(Value::as_u64).unwrap_or(0);
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(format!("{id}  (f={fval:.2}, 胜={wins})")).size(type_scale::MICRO).color(tp.text_primary));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if crate::ui_kit::micro_pill_button(ui, "休眠", tp.text_muted, false).clicked()
                                        && !state.echo_v3.action_busy
                                    {
                                        state.echo_v3.action_busy = true;
                                        api.echo_v3_fitness_action(id.clone(), "dormant".to_string());
                                    }
                                });
                            });
                        }
                    }
                });

                themed_glass_card(&mut cols[1], Some(tp.accent_highlight), |ui| {
                    render_section_title(ui, IconKind::Layers, &format!("L2 休眠降噪池 ({})", l2_items.len()), tp.accent_highlight, elapsed);
                    ui.add_space(6.0);
                    if l2_items.is_empty() {
                        ui.label(RichText::new("暂无沉降休眠的噪声记忆").size(type_scale::CAPTION).color(tp.text_muted));
                    } else {
                        for it in l2_items.iter().take(8) {
                            let id = it.get("id").and_then(Value::as_str).unwrap_or("-").to_string();
                            let fval = it.get("fitness").and_then(Value::as_f64).unwrap_or(0.0);
                            let miss = it.get("missStreak").and_then(Value::as_u64).unwrap_or(0);
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(format!("{id}  (f={fval:.2}, 忽略={miss})")).size(type_scale::MICRO).color(tp.text_primary));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if crate::ui_kit::micro_pill_button(ui, "一键唤醒", tp.semantic_ok, false).clicked()
                                        && !state.echo_v3.action_busy
                                    {
                                        state.echo_v3.action_busy = true;
                                        api.echo_v3_fitness_action(id.clone(), "wake".to_string());
                                    }
                                });
                            });
                        }
                    }
                });
            });

            ui.add_space(10.0);

            // ── 4. Darwin-ECHO 权重竞争进化实验室 ──────────────────────────────
            themed_glass_card(ui, Some(tp.accent_primary), |ui| {
                let gen = darwin_obj.and_then(|d| d.get("generation")).and_then(Value::as_u64).unwrap_or(0);
                let src = darwin_obj.and_then(|d| d.get("source")).and_then(Value::as_str).unwrap_or("default");
                let mut auto_weekly = darwin_obj
                    .and_then(|d| d.get("policy"))
                    .and_then(|p| p.get("autoWeeklyEnabled"))
                    .and_then(Value::as_bool)
                    .unwrap_or(false);

                render_section_title(ui, IconKind::VitalPulse, &format!("Darwin-ECHO 权重竞争进化实验室 · Gen #{gen} ({src})"), tp.accent_primary, elapsed);
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(10.0, 6.0);
                    if crate::ui_kit::toggle_pill_switch(
                        ui,
                        &mut auto_weekly,
                        "每周空闲自动进化（默认关闭，强脱敏上限 20 题）",
                        tp.accent_primary,
                    )
                    .changed()
                        && !state.echo_v3.action_busy
                    {
                        state.echo_v3.action_busy = true;
                        api.echo_v3_darwin_action(
                            "/api/echo/darwin/policy",
                            json!({ "autoWeeklyEnabled": auto_weekly }),
                        );
                    }
                    if action_pill_button(
                        ui,
                        Some(IconKind::Sparkles),
                        if state.echo_v3.action_busy { "执行中..." } else { "离线 6 代进化" },
                        tp.accent_primary,
                        true,
                        elapsed,
                    )
                    .clicked()
                        && !state.echo_v3.action_busy
                    {
                        state.echo_v3.action_busy = true;
                        api.echo_v3_darwin_action(
                            "/api/echo/darwin/evolve",
                            json!({ "generations": 6, "withLlmJudge": false }),
                        );
                    }
                    if action_pill_button(
                        ui,
                        Some(IconKind::RefreshSync),
                        "一键回滚上一代",
                        tp.semantic_warn,
                        false,
                        elapsed,
                    )
                    .clicked()
                        && !state.echo_v3.action_busy
                    {
                        state.echo_v3.action_busy = true;
                        api.echo_v3_darwin_action("/api/echo/darwin/rollback", json!({}));
                    }
                });
            });

            ui.add_space(10.0);

            // ── 5. 最近反射弧决策流（echo_trace） ──────────────────────────────
            themed_glass_card(ui, Some(tp.semantic_info), |ui| {
                render_section_title(ui, IconKind::RefreshSync, "最近反射弧决策流 (echo_trace)", tp.semantic_info, elapsed);
                ui.add_space(6.0);
                match traces_arr {
                    Some(arr) if !arr.is_empty() => {
                        for tr in arr.iter().take(12) {
                            let stg = tr.get("stage").and_then(Value::as_str).unwrap_or("-");
                            let vd = tr.get("verdict").and_then(Value::as_str).unwrap_or("-");
                            let qp = tr.get("queryPreview").and_then(Value::as_str).unwrap_or("");
                            let ms = tr.get("ms").and_then(Value::as_u64).unwrap_or(0);
                            let rc = tr.get("returnedCount").and_then(Value::as_u64).unwrap_or(0);
                            ui.horizontal(|ui| {
                                render_chip_badge(ui, stg, tp.accent_primary);
                                render_chip_badge(ui, vd, if vd == "high" { tp.semantic_ok } else { tp.text_muted });
                                ui.label(RichText::new(qp.chars().take(64).collect::<String>()).size(type_scale::CAPTION).color(tp.text_primary));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(RichText::new(format!("{ms}ms · 命中 {rc}")).size(type_scale::MICRO).color(tp.text_muted));
                                });
                            });
                        }
                    }
                    _ => {
                        ui.label(RichText::new("暂无反射弧决策流记录，可在上方点击「透视测试」或在对话中自然触发。").size(type_scale::CAPTION).color(tp.text_muted));
                    }
                }
            });
        });
}
