use super::ui_helpers::{glass_section_box, mini_chip};
use super::{format_token_shorthand, SettingsPanelState, SoulMechanismsDraft};
use crate::api::ApiHub;
use crate::theme::{active_palette, type_scale};
use crate::ui_kit::{action_pill_button, toggle_pill_switch, IconKind};
use egui::{vec2, Align, Color32, Frame, Layout, Margin, RichText, Stroke, Ui};
use serde_json::Value;
use std::collections::BTreeMap;

pub(super) fn render_soul_mechanisms_tab(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut SettingsPanelState,
    elapsed: f32,
) {
    let tp = active_palette();

    // 顶部操作条
    glass_section_box(ui, tp.semantic_ok, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(crate::ui_kit::bold_text(
                "灵魂机制 · 换气与自治",
                type_scale::TITLE,
                tp.text_primary,
            ));
            crate::ui_kit::semantic_badge(ui, &tp, "核心安全网 · 全参数可控", tp.semantic_ok);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if action_pill_button(
                    ui,
                    Some(IconKind::Check),
                    if state.saving_soul_mech {
                        "写入生效中..."
                    } else {
                        "保存生效"
                    },
                    tp.accent_primary,
                    !state.saving_soul_mech,
                    elapsed,
                )
                .on_hover_text("将本页变更的灵魂机制参数原子写入 Core 并触发热重载")
                .clicked()
                    && !state.saving_soul_mech
                {
                    let patch = state.soul_mech.build_patch();
                    if patch.is_empty() {
                        state.last_error =
                            Some("当前所有灵魂机制参数与运行值一致，无需重复保存".to_string());
                    } else {
                        state.saving_soul_mech = true;
                        state.last_error = None;
                        api.save_config(Value::Object(patch));
                    }
                }
                ui.add_space(6.0);
                if action_pill_button(
                    ui,
                    Some(IconKind::RefreshSync),
                    "恢复推荐默认",
                    tp.text_secondary,
                    true,
                    elapsed,
                )
                .on_hover_text("将本页 4 组参数恢复为推荐稳态默认值（需点「保存生效」落盘）")
                .clicked()
                {
                    state.soul_mech.reset_recommended_defaults();
                }
            });
        });
        ui.add_space(4.0);
        ui.label(
            RichText::new("这里集中控制 AgentSoul 独有的三档肺活量水位、换气压缩、退化守门、自主思考以及 ECHO / HMM / 《墨》记忆引擎。")
                .size(crate::theme::scaled_px(type_scale::CAPTION))
                .color(tp.text_secondary),
        );
    });

    ui.add_space(10.0);

    // ── 卡片 ①：换气与上下文压缩 ────────────────────────────────────────────
    glass_section_box(ui, tp.accent_primary, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(crate::ui_kit::bold_text(
                "1. 换气与上下文压缩",
                type_scale::BODY,
                tp.text_primary,
            ));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if mini_chip(
                    ui,
                    if state.soul_mech.show_adv_huanqi {
                        "收起高级微调"
                    } else {
                        "高级微调"
                    },
                    state.soul_mech.show_adv_huanqi,
                    tp.text_secondary,
                )
                .clicked()
                {
                    state.soul_mech.show_adv_huanqi = !state.soul_mech.show_adv_huanqi;
                }
            });
        });
        ui.add_space(6.0);

        ui.horizontal_wrapped(|ui| {
            toggle_pill_switch(
                ui,
                &mut state.soul_mech.huanqi_enabled,
                "启用自动换气器官 (organs.huanqi.enabled)",
                tp.semantic_ok,
            );
            render_mech_hot_badge(ui, &state.soul_mech, "organs.huanqi.enabled");
            ui.add_space(10.0);
            toggle_pill_switch(
                ui,
                &mut state.soul_mech.huanqi_process_guard,
                "过程复读熔断 (huanqi.processGuard)",
                tp.accent_highlight,
            );
            render_mech_hot_badge(ui, &state.soul_mech, "huanqi.processGuard");
        });

        ui.add_space(8.0);
        render_mech_ratio_slider(
            ui,
            &state.soul_mech.hot_reload_by_key,
            "context.watermark.warn",
            "温和水位线 (warn)",
            &mut state.soul_mech.watermark_warn,
            0.30..=0.85,
            tp.semantic_info,
        );
        render_mech_ratio_slider(
            ui,
            &state.soul_mech.hot_reload_by_key,
            "context.watermark.alert",
            "预警水位线 (alert)",
            &mut state.soul_mech.watermark_alert,
            0.45..=0.92,
            tp.semantic_warn,
        );
        render_mech_ratio_slider(
            ui,
            &state.soul_mech.hot_reload_by_key,
            "context.watermark.emergency",
            "紧急水位线 (emergency)",
            &mut state.soul_mech.watermark_emergency,
            0.60..=0.98,
            tp.semantic_err,
        );
        // 保持三档水位单调递增
        if state.soul_mech.watermark_alert < state.soul_mech.watermark_warn + 0.05 {
            state.soul_mech.watermark_alert = (state.soul_mech.watermark_warn + 0.05).min(0.92);
        }
        if state.soul_mech.watermark_emergency < state.soul_mech.watermark_alert + 0.05 {
            state.soul_mech.watermark_emergency =
                (state.soul_mech.watermark_alert + 0.05).min(0.98);
        }

        render_mech_ratio_slider(
            ui,
            &state.soul_mech.hot_reload_by_key,
            "context.compactWatermarkRatio",
            "自动压缩触发线 (compactWatermarkRatio)",
            &mut state.soul_mech.compact_watermark_ratio,
            0.40..=0.95,
            tp.accent_primary,
        );
        render_mech_ratio_slider(
            ui,
            &state.soul_mech.hot_reload_by_key,
            "context.compactRatio",
            "单次裁切比例 (compactRatio)",
            &mut state.soul_mech.compact_ratio,
            0.15..=0.85,
            tp.accent_secondary,
        );

        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            render_mech_u32_control(
                ui,
                &state.soul_mech.hot_reload_by_key,
                "context.keepTailFrames",
                "尾部保留帧",
                &mut state.soul_mech.keep_tail_frames,
                2..=48,
                "帧",
            );
            ui.add_space(12.0);
            render_mech_u32_control(
                ui,
                &state.soul_mech.hot_reload_by_key,
                "context.maxFrames",
                "单会话最大帧数",
                &mut state.soul_mech.max_frames,
                12..=300,
                "帧",
            );
        });

        if state.soul_mech.show_adv_huanqi {
            ui.add_space(6.0);
            ui.separator();
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                render_mech_u64_control(
                    ui,
                    &state.soul_mech.hot_reload_by_key,
                    "context.maxTokens",
                    "上下文 Token 上限",
                    &mut state.soul_mech.max_tokens,
                    8192..=1_500_000,
                    "tok",
                );
                ui.add_space(10.0);
                render_mech_u64_control(
                    ui,
                    &state.soul_mech.hot_reload_by_key,
                    "context.windowTokens",
                    "默认窗口估值",
                    &mut state.soul_mech.window_tokens,
                    8192..=2_097_152,
                    "tok",
                );
            });
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                render_mech_u32_control(
                    ui,
                    &state.soul_mech.hot_reload_by_key,
                    "organs.huanqi.stallThreshold",
                    "卡顿判定阈值",
                    &mut state.soul_mech.stall_threshold,
                    1..=20,
                    "次",
                );
                ui.add_space(10.0);
                render_mech_ratio_slider(
                    ui,
                    &state.soul_mech.hot_reload_by_key,
                    "organs.huanqi.containmentMin",
                    "复读包含度阈值 (containmentMin)",
                    &mut state.soul_mech.containment_min,
                    0.50..=0.99,
                    tp.accent_secondary,
                );
                ui.add_space(10.0);
                render_mech_u32_control(
                    ui,
                    &state.soul_mech.hot_reload_by_key,
                    "organs.huanqi.autoPatrolMinutes",
                    "自动巡检周期",
                    &mut state.soul_mech.auto_patrol_minutes,
                    1..=120,
                    "分",
                );
            });
        }
    });

    ui.add_space(10.0);

    // ── 卡片 ②：退化守门与工具约束 ──────────────────────────────────────────
    glass_section_box(ui, tp.semantic_warn, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(crate::ui_kit::bold_text(
                "2. 退化守门与工具约束",
                type_scale::BODY,
                tp.text_primary,
            ));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if mini_chip(
                    ui,
                    if state.soul_mech.show_adv_degradation {
                        "收起高级微调"
                    } else {
                        "高级微调"
                    },
                    state.soul_mech.show_adv_degradation,
                    tp.text_secondary,
                )
                .clicked()
                {
                    state.soul_mech.show_adv_degradation = !state.soul_mech.show_adv_degradation;
                }
            });
        });
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            render_mech_u32_control(
                ui,
                &state.soul_mech.hot_reload_by_key,
                "organs.degradation.watchAt",
                "观察预警计数 (watchAt)",
                &mut state.soul_mech.deg_watch_at,
                1..=15,
                "轮",
            );
            ui.add_space(12.0);
            render_mech_u32_control(
                ui,
                &state.soul_mech.hot_reload_by_key,
                "organs.degradation.interveneAt",
                "介入干预计数 (interveneAt)",
                &mut state.soul_mech.deg_intervene_at,
                2..=30,
                "轮",
            );
            ui.add_space(12.0);
            render_mech_u32_control(
                ui,
                &state.soul_mech.hot_reload_by_key,
                "organs.degradation.breakZeroStreak",
                "零有效输出熔断",
                &mut state.soul_mech.deg_break_zero_streak,
                1..=15,
                "连击",
            );
        });
        if state.soul_mech.show_adv_degradation {
            ui.add_space(6.0);
            ui.separator();
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                render_mech_u32_control(
                    ui,
                    &state.soul_mech.hot_reload_by_key,
                    "organs.degradation.lowOutputTokens",
                    "低输出 Token 阈值",
                    &mut state.soul_mech.deg_low_output_tokens,
                    8..=1024,
                    "tok",
                );
                ui.add_space(12.0);
                ui.label(
                    RichText::new("同回合增长倍数下限:")
                        .size(crate::theme::scaled_px(type_scale::CAPTION))
                        .color(tp.text_secondary),
                );
                let g_lbl = format!("{:.1}x", state.soul_mech.deg_same_turn_growth_min);
                crate::theme_center::themed_range_slider(
                    ui,
                    &tp,
                    &mut state.soul_mech.deg_same_turn_growth_min,
                    1.0,
                    12.0,
                    0.1,
                    &g_lbl,
                    tp.semantic_warn,
                );
                render_mech_hot_badge(ui, &state.soul_mech, "organs.degradation.sameTurnGrowthMin");
            });
        }
    });

    ui.add_space(10.0);

    // ── 卡片 ③：自主思考 (Autonomy) ─────────────────────────────────────────
    glass_section_box(ui, tp.accent_secondary, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(crate::ui_kit::bold_text(
                "3. 自主思考 (Autonomy)",
                type_scale::BODY,
                tp.text_primary,
            ));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if mini_chip(
                    ui,
                    if state.soul_mech.show_adv_autonomy {
                        "收起高级微调"
                    } else {
                        "高级微调"
                    },
                    state.soul_mech.show_adv_autonomy,
                    tp.text_secondary,
                )
                .clicked()
                {
                    state.soul_mech.show_adv_autonomy = !state.soul_mech.show_adv_autonomy;
                }
            });
        });
        ui.add_space(4.0);
        ui.label(
            RichText::new("默认关闭；建议先明确适用会话与每日上限后再按需开启。")
                .size(crate::theme::scaled_px(type_scale::CAPTION))
                .color(tp.text_muted),
        );
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
            toggle_pill_switch(
                ui,
                &mut state.soul_mech.autonomy_enabled,
                "启用空闲自主思考 (autonomy.enabled)",
                tp.accent_secondary,
            );
            render_mech_hot_badge(ui, &state.soul_mech, "autonomy.enabled");
        });
        ui.add_space(5.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
            toggle_pill_switch(
                ui,
                &mut state.soul_mech.autonomy_push_to_host,
                "自主产出推送宿主 (autonomy.pushToHost)",
                tp.accent_primary,
            );
            render_mech_hot_badge(ui, &state.soul_mech, "autonomy.pushToHost");
        });
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
            render_mech_u32_control(
                ui,
                &state.soul_mech.hot_reload_by_key,
                "autonomy.idleThresholdMinutes",
                "空闲触发阈值",
                &mut state.soul_mech.autonomy_idle_threshold_min,
                1..=360,
                "分",
            );
            render_mech_u32_control(
                ui,
                &state.soul_mech.hot_reload_by_key,
                "autonomy.maxRunsPerDay",
                "每日上限",
                &mut state.soul_mech.autonomy_max_runs_per_day,
                1..=200,
                "次",
            );
        });
        if state.soul_mech.show_adv_autonomy {
            ui.add_space(6.0);
            ui.separator();
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
                render_mech_u32_control(
                    ui,
                    &state.soul_mech.hot_reload_by_key,
                    "autonomy.warmupMinutes",
                    "启动预热缓冲",
                    &mut state.soul_mech.autonomy_warmup_min,
                    0..=60,
                    "分",
                );
            });
            ui.add_space(5.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
                ui.label(
                    RichText::new("勿扰静默时段 (quietHours):")
                        .size(crate::theme::scaled_px(type_scale::CAPTION))
                        .color(tp.text_secondary),
                );
                let qh_id = ui.make_persistent_id("soul_mech_quiet_hours");
                let qh_focused = ui.memory(|m| m.has_focus(qh_id));
                Frame::NONE
                    .fill(tp.bg_input)
                    .stroke(Stroke::new(
                        if qh_focused { 1.4_f32 } else { 1.0_f32 },
                        if qh_focused {
                            tp.accent_primary
                        } else {
                            tp.border_glass
                        },
                    ))
                    .corner_radius(tp.badge_radius())
                    .inner_margin(Margin::symmetric(7, 3))
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut state.soul_mech.autonomy_quiet_hours)
                                .id(qh_id)
                                .text_color(tp.text_primary)
                                .frame(false)
                                .hint_text("如 2, 7 或 02:00-07:00（留空关闭）")
                                .desired_width(156.0),
                        );
                    });
                render_mech_hot_badge(ui, &state.soul_mech, "autonomy.quietHours");
            });
        }
    });

    ui.add_space(10.0);

    // ── 卡片 ④：ECHO / HMM 与《墨》记忆（含 aurabot.engine 切换）──────────────
    glass_section_box(ui, tp.accent_highlight, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(crate::ui_kit::bold_text(
                "4. ECHO / HMM 与《墨》记忆",
                type_scale::BODY,
                tp.text_primary,
            ));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if mini_chip(
                    ui,
                    if state.soul_mech.show_adv_memory {
                        "收起高级微调"
                    } else {
                        "高级微调"
                    },
                    state.soul_mech.show_adv_memory,
                    tp.text_secondary,
                )
                .clicked()
                {
                    state.soul_mech.show_adv_memory = !state.soul_mech.show_adv_memory;
                }
            });
        });
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            toggle_pill_switch(
                ui,
                &mut state.soul_mech.echo_live_enabled,
                "ECHO 实时增量 (echoLive.enabled)",
                tp.accent_highlight,
            );
            render_mech_hot_badge(ui, &state.soul_mech, "echoLive.enabled");
            ui.add_space(8.0);
            toggle_pill_switch(
                ui,
                &mut state.soul_mech.index_auto_sync,
                "索引自动同步 (index.autoSync)",
                tp.accent_secondary,
            );
            render_mech_hot_badge(ui, &state.soul_mech, "index.autoSync");
        });
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            toggle_pill_switch(
                ui,
                &mut state.soul_mech.hmm_enabled,
                "HMM 认知状态机 (hmm.enabled)",
                tp.accent_primary,
            );
            render_mech_hot_badge(ui, &state.soul_mech, "hmm.enabled");
            ui.add_space(8.0);
            toggle_pill_switch(
                ui,
                &mut state.soul_mech.ledger_enabled,
                "SQLite 《墨》台账 (ledger.enabled)",
                tp.semantic_ok,
            );
            render_mech_hot_badge(ui, &state.soul_mech, "ledger.enabled");
        });
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new("Aurabot 社交引擎 (aurabot.engine):")
                    .size(crate::theme::scaled_px(type_scale::CAPTION))
                    .color(tp.text_secondary),
            );
            for (eng, lbl) in [
                ("rust", "纯 Rust 原生引擎 (推荐)"),
                ("auto", "自动 (Rust 优先)"),
            ] {
                if mini_chip(
                    ui,
                    lbl,
                    state.soul_mech.aurabot_engine.eq_ignore_ascii_case(eng),
                    tp.accent_highlight,
                )
                .clicked()
                {
                    state.soul_mech.aurabot_engine = eng.to_string();
                }
            }
            render_mech_hot_badge(ui, &state.soul_mech, "aurabot.engine");
        });
        if state.soul_mech.show_adv_memory {
            ui.add_space(6.0);
            ui.separator();
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                render_mech_u32_control(
                    ui,
                    &state.soul_mech.hot_reload_by_key,
                    "echoLive.intervalSec",
                    "ECHO 刷新间隔",
                    &mut state.soul_mech.echo_live_interval_sec,
                    3..=300,
                    "秒",
                );
                ui.add_space(10.0);
                render_mech_u32_control(
                    ui,
                    &state.soul_mech.hot_reload_by_key,
                    "index.intervalMin",
                    "索引同步周期",
                    &mut state.soul_mech.index_interval_min,
                    1..=180,
                    "分",
                );
                ui.add_space(10.0);
                ui.label(
                    RichText::new("HMM 里程碑跃迁阈值:")
                        .size(crate::theme::scaled_px(type_scale::CAPTION))
                        .color(tp.text_secondary),
                );
                let hmm_lbl = format!("{:.2}", state.soul_mech.hmm_milestone_delta_threshold);
                crate::theme_center::themed_range_slider(
                    ui,
                    &tp,
                    &mut state.soul_mech.hmm_milestone_delta_threshold,
                    0.05,
                    0.95,
                    0.05,
                    &hmm_lbl,
                    tp.accent_primary,
                );
                render_mech_hot_badge(ui, &state.soul_mech, "hmm.milestoneDeltaThreshold");
            });
        }
    });
}

fn is_mech_key_hot_reload(hot_map: &BTreeMap<String, bool>, key: &str) -> bool {
    if let Some(&b) = hot_map.get(key) {
        return b;
    }
    !matches!(key, "aurabot.engine" | "ledger.enabled")
}

fn render_mech_hot_badge(ui: &mut Ui, draft: &SoulMechanismsDraft, key: &str) {
    render_mech_hot_badge_map(ui, &draft.hot_reload_by_key, key);
}

fn render_mech_hot_badge_map(ui: &mut Ui, hot_map: &BTreeMap<String, bool>, key: &str) {
    let tp = active_palette();
    if is_mech_key_hot_reload(hot_map, key) {
        crate::ui_kit::semantic_badge(ui, &tp, "热生效", tp.semantic_ok);
    } else {
        crate::ui_kit::semantic_badge(ui, &tp, "需重启", tp.semantic_warn);
    }
}

fn render_mech_ratio_slider(
    ui: &mut Ui,
    hot_map: &BTreeMap<String, bool>,
    key: &str,
    label: &str,
    val: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    accent: Color32,
) {
    let tp = active_palette();
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(format!("{label}:"))
                .size(crate::theme::scaled_px(type_scale::CAPTION))
                .color(tp.text_secondary),
        );
        let pct_lbl = format!("{:.0}%", *val * 100.0);
        crate::theme_center::themed_range_slider(
            ui,
            &tp,
            val,
            *range.start(),
            *range.end(),
            0.01,
            &pct_lbl,
            accent,
        );
        render_mech_hot_badge_map(ui, hot_map, key);
    });
}

fn render_mech_u32_control(
    ui: &mut Ui,
    hot_map: &BTreeMap<String, bool>,
    key: &str,
    label: &str,
    val: &mut u32,
    range: std::ops::RangeInclusive<u32>,
    suffix: &str,
) {
    let tp = active_palette();
    let min_v = *range.start();
    let max_v = *range.end();
    let step: u32 = if max_v - min_v >= 100 { 5 } else { 1 };
    ui.label(
        RichText::new(format!("{label}:"))
            .size(crate::theme::scaled_px(type_scale::CAPTION))
            .color(tp.text_secondary),
    );
    if mini_chip(ui, "-", false, tp.text_secondary).clicked() {
        *val = val.saturating_sub(step).max(min_v);
    }
    ui.label(crate::ui_kit::mono_meta(
        format!("{} {suffix}", *val),
        type_scale::CAPTION,
        tp.text_primary,
    ));
    if mini_chip(ui, "+", false, tp.accent_primary).clicked() {
        *val = val.saturating_add(step).min(max_v);
    }
    render_mech_hot_badge_map(ui, hot_map, key);
}

fn render_mech_u64_control(
    ui: &mut Ui,
    hot_map: &BTreeMap<String, bool>,
    key: &str,
    label: &str,
    val: &mut u64,
    range: std::ops::RangeInclusive<u64>,
    suffix: &str,
) {
    let tp = active_palette();
    let min_v = *range.start();
    let max_v = *range.end();
    let step: u64 = 16_384;
    ui.label(
        RichText::new(format!("{label}:"))
            .size(crate::theme::scaled_px(type_scale::CAPTION))
            .color(tp.text_secondary),
    );
    if mini_chip(ui, "-16K", false, tp.text_secondary).clicked() {
        *val = val.saturating_sub(step).max(min_v);
    }
    ui.label(crate::ui_kit::mono_meta(
        format!("{} {suffix}", format_token_shorthand(*val)),
        type_scale::CAPTION,
        tp.text_primary,
    ));
    if mini_chip(ui, "+16K", false, tp.accent_primary).clicked() {
        *val = val.saturating_add(step).min(max_v);
    }
    render_mech_hot_badge_map(ui, hot_map, key);
}
