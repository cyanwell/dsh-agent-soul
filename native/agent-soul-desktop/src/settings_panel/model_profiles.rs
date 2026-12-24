use super::ui_helpers::mini_chip;
use super::{is_clean_model_id, ModelProfileEditorDraft, SettingsPanelState};
use crate::api::ApiHub;
use crate::theme::{active_palette, palette, type_scale};
use crate::ui_kit::{action_pill_button, toggle_pill_switch, IconKind};
use egui::{vec2, Frame, Margin, RichText, Stroke, Ui};

const CTX_WINDOW_PRESETS: &[(&str, &str)] = &[
    ("64K", "64K"),
    ("128K", "128K"),
    ("256K", "256K"),
    ("512K", "512K"),
    ("1M", "1M"),
];

const MAX_TOKENS_PRESETS: &[(&str, &str)] = &[
    ("4K", "4K"),
    ("8K", "8K"),
    ("16K", "16K"),
    ("32K", "32K"),
    ("64K", "64K"),
];

const ALL_REASONING_EFFORTS: &[&str] = &["minimal", "low", "medium", "high", "max", "xhigh"];

/// Wave 2 · Track 3：逐模型能力精细自定义区（接入 `SpringPool` 顺滑展开）。
pub(super) fn render_provider_model_profiles_editor(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut SettingsPanelState,
    elapsed: f32,
) {
    let tp = active_palette();
    let mut visible_models: Vec<String> = state
        .managed_models
        .iter()
        .map(|s| s.trim())
        .filter(|s| is_clean_model_id(s))
        .map(str::to_string)
        .collect();
    let cur_m = state.model.trim();
    if visible_models.is_empty() && is_clean_model_id(cur_m) {
        visible_models.push(cur_m.to_string());
    }
    if visible_models.is_empty() {
        return;
    }

    ui.add_space(12.0);
    ui.separator();
    ui.add_space(8.0);

    ui.horizontal_wrapped(|ui| {
        ui.label(crate::ui_kit::bold_text(
            format!("逐模型能力精细自定义 ({} 个)", visible_models.len()),
            type_scale::BODY,
            tp.text_primary,
        ));
        crate::ui_kit::semantic_badge(ui, &tp, "热生效", tp.semantic_ok);
        ui.scope(|ui| {
            if action_pill_button(
                ui,
                Some(IconKind::Check),
                if state.saving_model_profiles {
                    "保存中..."
                } else {
                    "保存模型配置 (热生效)"
                },
                tp.accent_primary,
                !state.saving_model_profiles && !state.selected_provider.trim().is_empty(),
                elapsed,
            )
            .on_hover_text("将所有模型的视觉/窗口/输出/思考档位配置落盘并热生效")
            .clicked()
                && !state.saving_model_profiles
                && !state.selected_provider.trim().is_empty()
            {
                state.save_structured_provider_models(api);
            }
        });
    });

    ui.add_space(4.0);
    ui.label(
        RichText::new("点击任意模型旁的「配置」可展开编辑多模态视觉、上下文窗口、最大输出与思考强度挡位（仅已编辑模型会落盘覆写）。")
            .size(crate::theme::scaled_px(type_scale::CAPTION))
            .color(tp.text_muted),
    );
    ui.add_space(6.0);

    // 模型搜索过滤栏（解除 24 条静默截断，支持即时检索与展开全部）
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
        Frame::NONE
            .fill(tp.bg_input)
            .stroke(Stroke::new(1.0_f32, tp.border_glass))
            .corner_radius(tp.badge_radius())
            .inner_margin(Margin::symmetric(8, 4))
            .show(ui, |ui| {
                // 防止 horizontal_wrapped 行尾可用宽度过窄时输入框被挤压，放不下则整框换行。
                ui.set_min_width(240.0);
                ui.add(
                    egui::TextEdit::singleline(&mut state.model_profile_search)
                        .frame(false)
                        .hint_text("搜索模型 ID（例如 claude / gemini / deepseek）")
                        .desired_width(240.0),
                );
            });
        if !state.model_profile_search.trim().is_empty()
            && mini_chip(ui, "清空筛选", false, tp.text_secondary).clicked()
        {
            state.model_profile_search.clear();
        }
    });
    ui.add_space(6.0);

    let search_q = state.model_profile_search.trim().to_ascii_lowercase();
    let filtered_models: Vec<String> = if search_q.is_empty() {
        visible_models
    } else {
        visible_models
            .into_iter()
            .filter(|m| m.to_ascii_lowercase().contains(&search_q))
            .collect()
    };

    if filtered_models.is_empty() {
        ui.label(
            RichText::new("没有匹配当前关键词的模型，请调整搜索条件或点击「清空筛选」。")
                .size(crate::theme::scaled_px(type_scale::CAPTION))
                .color(tp.text_muted),
        );
        return;
    }

    const COLLAPSED_MODEL_LIMIT: usize = 24;
    let total_filtered = filtered_models.len();
    let display_limit =
        if state.model_profiles_expanded_all || total_filtered <= COLLAPSED_MODEL_LIMIT {
            total_filtered
        } else {
            COLLAPSED_MODEL_LIMIT
        };

    let dt = ui.ctx().input(|i| i.stable_dt).clamp(0.001, 0.05);

    for mid in filtered_models.iter().take(display_limit) {
        ui.push_id(mid, |ui| {
            state
                .model_profile_drafts
                .entry(mid.clone())
                .or_insert_with(|| {
                    if let Some(probed) = state.probed_model_profiles.get(mid) {
                        ModelProfileEditorDraft::from_profile(probed)
                    } else {
                        ModelProfileEditorDraft::fallback_for_id(mid)
                    }
                });

            let mut is_expanded = state.expanded_model_config.as_deref() == Some(mid.as_str());
            let spring_key = format!("model_cfg::{mid}");
            let target = if is_expanded { 1.0 } else { 0.0 };
            let open_t = state.model_config_springs.animate(
                &spring_key,
                target,
                0.0,
                crate::ui_motion::SpringConfig::DRAWER_SLIDE,
            );

            let is_active_model = state.model == *mid;
            let row_fill = if is_expanded {
                palette::mix_color(tp.surface_2, tp.accent_primary, 0.09, 236)
            } else if is_active_model {
                palette::mix_color(tp.surface_2, tp.semantic_ok, 0.07, 224)
            } else {
                palette::with_alpha(tp.surface_2, 200)
            };
            let row_stroke = if is_expanded {
                palette::with_alpha(tp.accent_primary, 170)
            } else {
                palette::with_alpha(tp.hairline, 155)
            };

            Frame::NONE
                .fill(row_fill)
                .stroke(Stroke::new(1.0_f32, row_stroke))
                .corner_radius(tp.chip_radius())
                .inner_margin(Margin::symmetric(10, 7))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    let (vision_on, ctx_txt, max_txt, reasoning_on, has_ov) = {
                        let Some(d) = state.model_profile_drafts.get(mid) else {
                            return;
                        };
                        (
                            d.supports_vision,
                            d.context_window_text.clone(),
                            d.max_tokens_text.clone(),
                            d.supports_reasoning,
                            d.has_custom_override,
                        )
                    };

                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                        let is_global_def =
                            state.is_global_default_model(&state.selected_provider, mid);
                        if mini_chip(ui, mid, is_active_model, tp.semantic_ok)
                            .on_hover_text("填入上方模型框")
                            .clicked()
                        {
                            state.model = mid.clone();
                            state.llm_form_dirty = true;
                        }
                        if is_global_def {
                            crate::ui_kit::semantic_badge(ui, &tp, "全局默认", tp.semantic_ok);
                        } else if mini_chip(ui, "设为全局默认", false, tp.accent_primary)
                            .on_hover_text("立即将该模型设为全局默认，所有新会话自动使用")
                            .clicked()
                            && !state.saving_config
                        {
                            state.set_global_default_model(api, mid);
                        }
                        if vision_on {
                            crate::ui_kit::semantic_badge(ui, &tp, "视觉", tp.accent_highlight);
                        }
                        crate::ui_kit::semantic_badge(
                            ui,
                            &tp,
                            &format!("窗口 {ctx_txt}"),
                            tp.accent_secondary,
                        );
                        crate::ui_kit::semantic_badge(
                            ui,
                            &tp,
                            &format!("输出 {max_txt}"),
                            tp.text_secondary,
                        );
                        if reasoning_on {
                            crate::ui_kit::semantic_badge(ui, &tp, "思考", tp.accent_primary);
                        }
                        if has_ov {
                            crate::ui_kit::semantic_badge(ui, &tp, "已覆写", tp.semantic_info);
                        }
                        ui.scope(|ui| {
                            if mini_chip(
                                ui,
                                if is_expanded { "收起" } else { "配置" },
                                is_expanded,
                                tp.accent_primary,
                            )
                            .clicked()
                            {
                                is_expanded = !is_expanded;
                                state.expanded_model_config =
                                    if is_expanded { Some(mid.clone()) } else { None };
                                state
                                    .model_config_springs
                                    .set_target(&spring_key, if is_expanded { 1.0 } else { 0.0 });
                                ui.ctx().request_repaint();
                            }
                        });
                    });

                    if is_expanded || open_t > 0.02 {
                        let alpha_scale = if is_expanded {
                            open_t.clamp(0.15, 1.0)
                        } else {
                            open_t.clamp(0.0, 1.0)
                        };
                        ui.add_space(6.0 * alpha_scale);
                        ui.separator();
                        ui.add_space(6.0 * alpha_scale);

                        let mut reset_to_default = false;
                        let mut save_now = false;
                        let mut edited_custom = false;

                        if let Some(draft) = state.model_profile_drafts.get_mut(mid) {
                            // 1) 多模态图片识别开关
                            ui.horizontal_wrapped(|ui| {
                                if toggle_pill_switch(
                                    ui,
                                    &mut draft.supports_vision,
                                    "多模态图片识别 (supportsVision)",
                                    tp.accent_highlight,
                                )
                                .changed()
                                {
                                    draft.has_custom_override = true;
                                    edited_custom = true;
                                }
                                ui.label(
                                    RichText::new(if draft.supports_vision {
                                        "模态: text + image（允许贴图与拖拽发图）"
                                    } else {
                                        "模态: text（发图前将在输入舱提示门禁）"
                                    })
                                    .size(crate::theme::scaled_px(type_scale::CAPTION))
                                    .color(tp.text_muted),
                                );
                            });

                            ui.add_space(6.0);
                            // 2) 上下文窗口 Context Window
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = vec2(5.0, 4.0);
                                ui.label(
                                    RichText::new("上下文窗口:")
                                        .size(crate::theme::scaled_px(type_scale::CAPTION))
                                        .color(tp.text_secondary),
                                );
                                for &(lbl, val) in CTX_WINDOW_PRESETS {
                                    let active =
                                        draft.context_window_text.trim().eq_ignore_ascii_case(val);
                                    if mini_chip(ui, lbl, active, tp.accent_secondary).clicked() {
                                        draft.context_window_text = val.to_string();
                                        draft.context_window_source = "user".to_string();
                                        draft.has_custom_override = true;
                                        edited_custom = true;
                                    }
                                }
                                Frame::NONE
                                    .fill(tp.bg_input)
                                    .stroke(Stroke::new(1.0_f32, tp.border_glass))
                                    .corner_radius(tp.badge_radius())
                                    .inner_margin(Margin::symmetric(7, 3))
                                    .show(ui, |ui| {
                                        ui.set_min_width(92.0);
                                        if ui
                                            .add(
                                                egui::TextEdit::singleline(
                                                    &mut draft.context_window_text,
                                                )
                                                .frame(false)
                                                .hint_text("如 256K / 1M / 200000")
                                                .desired_width(92.0),
                                            )
                                            .changed()
                                        {
                                            draft.context_window_source = "user".to_string();
                                            draft.has_custom_override = true;
                                            edited_custom = true;
                                        }
                                    });
                                let src_zh = match draft.context_window_source.as_str() {
                                    "upstream" => "来源: 上游探测",
                                    "user" => "来源: 手动覆写",
                                    _ => "来源: 默认",
                                };
                                ui.label(
                                    RichText::new(src_zh)
                                        .size(crate::theme::scaled_px(type_scale::CAPTION))
                                        .color(tp.text_muted),
                                );
                            });

                            ui.add_space(6.0);
                            // 3) 最大输出 Token
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = vec2(5.0, 4.0);
                                ui.label(
                                    RichText::new("最大输出 Token:")
                                        .size(crate::theme::scaled_px(type_scale::CAPTION))
                                        .color(tp.text_secondary),
                                );
                                for &(lbl, val) in MAX_TOKENS_PRESETS {
                                    let active =
                                        draft.max_tokens_text.trim().eq_ignore_ascii_case(val);
                                    if mini_chip(ui, lbl, active, tp.accent_primary).clicked() {
                                        draft.max_tokens_text = val.to_string();
                                        draft.has_custom_override = true;
                                        edited_custom = true;
                                    }
                                }
                                Frame::NONE
                                    .fill(tp.bg_input)
                                    .stroke(Stroke::new(1.0_f32, tp.border_glass))
                                    .corner_radius(tp.badge_radius())
                                    .inner_margin(Margin::symmetric(7, 3))
                                    .show(ui, |ui| {
                                        ui.set_min_width(82.0);
                                        if ui
                                            .add(
                                                egui::TextEdit::singleline(
                                                    &mut draft.max_tokens_text,
                                                )
                                                .frame(false)
                                                .hint_text("如 16K / 8192")
                                                .desired_width(82.0),
                                            )
                                            .changed()
                                        {
                                            draft.has_custom_override = true;
                                            edited_custom = true;
                                        }
                                    });
                            });

                            ui.add_space(6.0);
                            // 4) 思考强度挡位预选 + 跨上游关思考兼容
                            ui.horizontal_wrapped(|ui| {
                                if toggle_pill_switch(
                                    ui,
                                    &mut draft.supports_reasoning,
                                    "支持思考强度挡位 (supportsReasoning)",
                                    tp.accent_primary,
                                )
                                .changed()
                                {
                                    draft.has_custom_override = true;
                                    edited_custom = true;
                                    if draft.supports_reasoning
                                        && draft.reasoning_efforts.is_empty()
                                    {
                                        draft.reasoning_efforts =
                                            vec!["low".into(), "medium".into(), "high".into()];
                                        draft.default_reasoning_effort = "medium".to_string();
                                    }
                                }
                                if toggle_pill_switch(
                                    ui,
                                    &mut draft.disable_thinking_compat,
                                    "跨上游关思考兼容 (disableThinkingCompat)",
                                    tp.semantic_warn,
                                )
                                .on_hover_text(
                                    "关闭思考时兼容中转站/异构上游，自动移除不识别的 thinking 参数",
                                )
                                .changed()
                                {
                                    draft.has_custom_override = true;
                                    edited_custom = true;
                                }
                            });

                            if draft.supports_reasoning {
                                ui.add_space(5.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = vec2(5.0, 4.0);
                                    ui.label(
                                        RichText::new("可用挡位 (多选):")
                                            .size(crate::theme::scaled_px(type_scale::CAPTION))
                                            .color(tp.text_secondary),
                                    );
                                    for &eff in ALL_REASONING_EFFORTS {
                                        let on = draft.reasoning_efforts.iter().any(|x| x == eff);
                                        if mini_chip(ui, eff, on, tp.accent_secondary).clicked() {
                                            if on {
                                                draft.reasoning_efforts.retain(|x| x != eff);
                                            } else {
                                                draft.reasoning_efforts.push(eff.to_string());
                                            }
                                            draft.has_custom_override = true;
                                            edited_custom = true;
                                        }
                                    }
                                });
                                ui.add_space(4.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = vec2(5.0, 4.0);
                                    ui.label(
                                        RichText::new("默认挡位:")
                                            .size(crate::theme::scaled_px(type_scale::CAPTION))
                                            .color(tp.text_secondary),
                                    );
                                    let choices: Vec<String> = if draft.reasoning_efforts.is_empty()
                                    {
                                        vec![
                                            "off".into(),
                                            "low".into(),
                                            "medium".into(),
                                            "high".into(),
                                        ]
                                    } else {
                                        let mut v = vec!["off".to_string()];
                                        v.extend(draft.reasoning_efforts.clone());
                                        v
                                    };
                                    for eff in &choices {
                                        let is_def = draft.default_reasoning_effort == *eff;
                                        if mini_chip(ui, eff, is_def, tp.accent_primary).clicked() {
                                            draft.default_reasoning_effort = eff.clone();
                                            draft.has_custom_override = true;
                                            edited_custom = true;
                                        }
                                    }
                                });
                            }

                            ui.add_space(8.0);
                            ui.horizontal_wrapped(|ui| {
                                if action_pill_button(
                                    ui,
                                    Some(IconKind::RefreshSync),
                                    "恢复默认",
                                    tp.text_secondary,
                                    true,
                                    elapsed,
                                )
                                .on_hover_text("还原为上游探测或默认能力预设")
                                .clicked()
                                {
                                    reset_to_default = true;
                                }
                                if action_pill_button(
                                    ui,
                                    Some(IconKind::Check),
                                    "保存模型配置 (热生效)",
                                    tp.semantic_ok,
                                    !state.saving_model_profiles,
                                    elapsed,
                                )
                                .clicked()
                                    && !state.saving_model_profiles
                                {
                                    save_now = true;
                                }
                            });
                        }

                        if edited_custom {
                            state.cleared_model_overrides.remove(mid);
                        }
                        if reset_to_default {
                            state.reset_model_profile_to_default(mid);
                        }
                        if save_now {
                            state.save_structured_provider_models(api);
                        }
                    }
                });
            ui.add_space(5.0);
        });
    }

    if total_filtered > COLLAPSED_MODEL_LIMIT {
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            let toggle_label = if state.model_profiles_expanded_all {
                format!("收起列表 (仅显示前 {COLLAPSED_MODEL_LIMIT} 个)")
            } else {
                format!("展开全部 (共 {total_filtered} 个模型)")
            };
            if action_pill_button(
                ui,
                None,
                &toggle_label,
                tp.accent_secondary,
                false,
                elapsed,
            )
            .clicked()
            {
                state.model_profiles_expanded_all = !state.model_profiles_expanded_all;
            }
            if !state.model_profiles_expanded_all {
                ui.label(
                    RichText::new(format!(
                        "当前已展示 {display_limit} / {total_filtered} 个模型，也可使用上方搜索框快速定位"
                    ))
                    .size(crate::theme::scaled_px(type_scale::CAPTION))
                    .color(tp.text_muted),
                );
            }
        });
    }

    state
        .model_config_springs
        .tick_and_request_repaint(ui.ctx(), dt);
}
