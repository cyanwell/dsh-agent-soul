use super::ui_helpers::{mini_chip, themed_modal_frame};
use super::{
    is_clean_model_id, is_valid_custom_provider_id, normalize_custom_provider_id,
    SettingsPanelState, MAX_SYNCED_PROVIDER_MODELS,
};
use crate::api::ApiHub;
use crate::theme::{active_palette, palette};
use crate::ui_kit::{action_pill_button, toggle_pill_switch, IconKind};
use egui::{
    pos2, vec2, Align, Align2, CornerRadius, CursorIcon, FontId, Frame, Layout, Margin, Order,
    RichText, ScrollArea, Sense, Stroke, StrokeKind, Ui,
};

/// 4 主题高对比模型芯片（默认模型带主题高亮边框与底色，普通模型用玻璃卡片底色，点击移除）。
fn render_removable_model_chip(ui: &mut Ui, model: &str, is_default: bool) -> egui::Response {
    let tp = active_palette();
    let label = if is_default {
        format!("{model} (默认)")
    } else {
        model.to_string()
    };
    let text_col = if is_default {
        tp.text_primary
    } else {
        tp.text_secondary
    };
    let galley = ui
        .painter()
        .layout_no_wrap(label, FontId::proportional(12.0), text_col);
    let (rect, resp) = ui.allocate_exact_size(galley.size() + vec2(18.0, 9.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let cr = CornerRadius::same(9);
        let accent = if is_default {
            tp.accent_primary
        } else {
            tp.accent_secondary
        };
        let fill = if resp.hovered() {
            palette::mix_color(
                tp.bg_elevated,
                crate::theme::active_palette().semantic_warn,
                0.20,
                238,
            )
        } else if is_default {
            palette::mix_color(tp.bg_elevated, accent, 0.22, 236)
        } else {
            palette::with_alpha(tp.bg_card, 224)
        };
        let bd = if resp.hovered() {
            palette::with_alpha(crate::theme::active_palette().semantic_warn, 190)
        } else if is_default {
            palette::with_alpha(accent, 190)
        } else {
            palette::with_alpha(tp.border_glass, 140)
        };
        p.rect_filled(rect, cr, fill);
        p.rect_stroke(rect, cr, Stroke::new(1.0_f32, bd), StrokeKind::Inside);
        p.galley(
            pos2(
                rect.center().x - galley.size().x * 0.5,
                rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            text_col,
        );
    }
    resp.on_hover_text("点击移除该模型")
}

/// 新增 / 编辑自定义供应商弹窗（支持按协议探测可用模型、多选/全选、手动添加，完全适配 4 主题）。
pub(super) fn render_custom_provider_modal(
    ctx: &egui::Context,
    api: &ApiHub,
    state: &mut SettingsPanelState,
    elapsed: f32,
) {
    let tp = active_palette();
    let mut open = true;
    let mut submit = false;
    let mut cancel = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));

    egui::Window::new("custom_provider_form")
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .order(Order::Foreground)
        .frame(themed_modal_frame())
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .open(&mut open)
        .show(ctx, |ui| {
            ui.set_min_width(420.0);
            ui.set_max_width(480.0);
            let max_h = (ctx.screen_rect().height() - 120.0).clamp(320.0, 600.0);
            ScrollArea::vertical().scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
                .id_salt("custom_provider_form_scroll")
                .max_height(max_h)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(3.0, 16.0), Sense::hover());
                        ui.painter()
                            .rect_filled(r, CornerRadius::same(2), tp.accent_highlight);
                        ui.add_space(6.0);
                        ui.label(crate::ui_kit::bold_text(
                            if state.editing_custom_id.is_some() {
                                "编辑自定义供应商"
                            } else {
                                "新增自定义供应商"
                            },
                            16.0,
                            tp.text_primary,
                        ));
                    });
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(if state.editing_custom_id.is_some() {
                            "修改后点击保存立即生效；API Key 留空则沿用已保存凭据。"
                        } else {
                            "保存后将作为自定义卡片加入供应商列表，并可立即切换为当前生效供应商。"
                        })
                        .size(12.0)
                        .color(tp.text_muted),
                    );
                    ui.add_space(10.0);

                    let themed_field = |ui: &mut Ui,
                                        id_key: &str,
                                        label: &str,
                                        hint: &str,
                                        buf: &mut String,
                                        password: bool| {
                        ui.label(RichText::new(label).size(12.0).color(tp.text_secondary));
                        ui.add_space(3.0);
                        let te_id = ui.make_persistent_id(id_key);
                        let focused = ui.memory(|m| m.has_focus(te_id));
                        let stroke = if focused {
                            Stroke::new(1.4_f32, tp.accent_primary)
                        } else {
                            Stroke::new(1.0_f32, tp.border_glass)
                        };
                        Frame::NONE
                            .fill(tp.bg_input)
                            .stroke(stroke)
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::symmetric(9, 6))
                            .show(ui, |ui| {
                                ui.add(
                                    egui::TextEdit::singleline(buf)
                                        .id(te_id)
                                        .text_color(tp.text_primary)
                                        .frame(false)
                                        .password(password)
                                        .hint_text(hint)
                                        .desired_width(f32::INFINITY),
                                );
                            });
                        ui.add_space(8.0);
                    };

                    if state.editing_custom_id.is_some() {
                        ui.label(
                            RichText::new("ID（编辑时不可更改）")
                                .size(12.0)
                                .color(tp.text_secondary),
                        );
                        ui.add_space(3.0);
                        ui.label(
                            RichText::new(state.custom_form_id.as_str())
                                .size(12.5)
                                .monospace()
                                .color(tp.accent_secondary),
                        );
                        ui.add_space(8.0);
                    } else {
                        themed_field(
                            ui,
                            "custom_prov_id",
                            "ID（唯一标识，自动规范为小写字母/数字/连字符，留空按名称推导）",
                            "例如 my-relay（可留空自动推导）",
                            &mut state.custom_form_id,
                            false,
                        );
                    }
                    themed_field(
                        ui,
                        "custom_prov_name",
                        "显示名称",
                        "例如 自定义中转站 / MyRelay",
                        &mut state.custom_form_name,
                        false,
                    );
                    themed_field(
                        ui,
                        "custom_prov_base_url",
                        "Base URL",
                        "https://api.example.com/v1",
                        &mut state.custom_form_base_url,
                        false,
                    );
                    themed_field(
                        ui,
                        "custom_prov_api_key",
                        if state.editing_custom_id.is_some() {
                            "API Key（留空表示沿用已保存凭据）"
                        } else {
                            "API Key（免 Key 本地端点可留空）"
                        },
                        "输入 API Key...",
                        &mut state.custom_form_api_key,
                        true,
                    );

                    ui.label(
                        RichText::new("接口协议")
                            .size(12.0)
                            .color(tp.text_secondary),
                    );
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        for pr in ["openai", "anthropic", "gemini"] {
                            let active = state.custom_form_protocol.eq_ignore_ascii_case(pr);
                            if mini_chip(ui, pr, active, tp.accent_secondary).clicked() {
                                state.custom_form_protocol = pr.to_string();
                            }
                        }
                    });
                    ui.add_space(9.0);

                    // 模型清单与按协议探测可用模型
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("模型清单（首个为默认模型）")
                                .size(12.0)
                                .color(tp.text_secondary),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let lbl = if state.probe_state == 1 {
                                "获取中..."
                            } else {
                                "获取可用模型"
                            };
                            if action_pill_button(
                                ui,
                                Some(IconKind::RefreshSync),
                                lbl,
                                tp.accent_primary,
                                state.probe_state != 1,
                                elapsed,
                            )
                            .on_hover_text("按当前协议向端点探测可用模型列表")
                            .clicked()
                                && state.probe_state != 1
                            {
                                state.probe_state = 1;
                                state.probe_error = None;
                                api.probe_models(
                                    state.custom_form_base_url.trim().to_string(),
                                    state.custom_form_api_key.trim().to_string(),
                                    state.custom_form_protocol.clone(),
                                    state.custom_form_id.trim().to_string(),
                                );
                            }
                        });
                    });
                    ui.add_space(4.0);

                    match state.probe_state {
                        2 => {
                            if state.probed_models.is_empty() {
                                ui.label(
                                    RichText::new("端点未返回模型，可在下方手动添加。")
                                        .size(12.0)
                                        .color(crate::theme::active_palette().semantic_warn),
                                );
                            } else {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(format!(
                                            "探测到 {} 个模型",
                                            state.probed_models.len()
                                        ))
                                        .size(12.0)
                                        .color(tp.text_muted),
                                    );
                                    ui.add_space(6.0);
                                    let all_selected = !state.probed_models.is_empty()
                                        && state
                                            .probed_models
                                            .iter()
                                            .all(|m| state.custom_form_models.contains(m));
                                    let chip = if all_selected {
                                        "取消全选"
                                    } else {
                                        "全选"
                                    };
                                    if mini_chip(ui, chip, all_selected, tp.accent_secondary)
                                        .clicked()
                                    {
                                        if all_selected {
                                            state.custom_form_models.clear();
                                        } else {
                                            state.custom_form_models = state.probed_models.clone();
                                        }
                                    }
                                });
                                ui.add_space(4.0);
                                ScrollArea::vertical().scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
                                    .id_salt("probe_models_scroll")
                                    .max_height(140.0)
                                    .show(ui, |ui| {
                                        for m in state.probed_models.clone() {
                                            let mut on = state.custom_form_models.contains(&m);
                                            if crate::ui_kit::toggle_pill_switch(
                                                ui,
                                                &mut on,
                                                m.as_str(),
                                                tp.accent_primary,
                                            )
                                            .changed()
                                            {
                                                if on {
                                                    if !state.custom_form_models.contains(&m) {
                                                        state.custom_form_models.push(m);
                                                    }
                                                } else {
                                                    state.custom_form_models.retain(|x| x != &m);
                                                }
                                            }
                                        }
                                    });
                            }
                        }
                        3 => {
                            let msg = state
                                .probe_error
                                .clone()
                                .unwrap_or_else(|| "探测失败".to_string());
                            ui.label(
                                RichText::new(msg)
                                    .size(12.0)
                                    .color(crate::theme::active_palette().semantic_warn),
                            );
                            ui.label(
                                RichText::new("也可直接在下方手动填写模型名称。")
                                    .size(12.0)
                                    .color(tp.text_muted),
                            );
                        }
                        _ => {}
                    }

                    if !state.custom_form_models.is_empty() {
                        ui.add_space(6.0);
                        let mut remove_idx: Option<usize> = None;
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(5.0, 5.0);
                            for (i, m) in state.custom_form_models.iter().enumerate() {
                                if render_removable_model_chip(ui, m, i == 0).clicked() {
                                    remove_idx = Some(i);
                                }
                            }
                        });
                        if let Some(i) = remove_idx {
                            if i < state.custom_form_models.len() {
                                state.custom_form_models.remove(i);
                            }
                        }
                    }

                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        let man_id = ui.make_persistent_id("custom_prov_manual_model");
                        let man_focused = ui.memory(|m| m.has_focus(man_id));
                        Frame::NONE
                            .fill(tp.bg_input)
                            .stroke(Stroke::new(
                                if man_focused { 1.4_f32 } else { 1.0_f32 },
                                if man_focused {
                                    tp.accent_primary
                                } else {
                                    tp.border_glass
                                },
                            ))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::symmetric(9, 6))
                            .show(ui, |ui| {
                                ui.add(
                                    egui::TextEdit::singleline(&mut state.custom_form_model)
                                        .id(man_id)
                                        .text_color(tp.text_primary)
                                        .frame(false)
                                        .hint_text("手动输入模型名，例如 gpt-4o / deepseek-chat")
                                        .desired_width(260.0),
                                );
                            });
                        ui.add_space(6.0);
                        if action_pill_button(
                            ui,
                            None,
                            "添加",
                            tp.accent_secondary,
                            !state.custom_form_model.trim().is_empty(),
                            elapsed,
                        )
                        .clicked()
                        {
                            let m = state.custom_form_model.trim().to_string();
                            if is_clean_model_id(&m) && !state.custom_form_models.contains(&m) {
                                state.custom_form_models.push(m);
                            }
                            state.custom_form_model.clear();
                        }
                    });

                    ui.add_space(8.0);
                    toggle_pill_switch(
                        ui,
                        &mut state.custom_form_activate_on_save,
                        "保存后立即设为当前生效供应商",
                        tp.semantic_ok,
                    );

                    if let Some(err) = &state.custom_form_error {
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new(err.as_str())
                                .size(12.0)
                                .color(crate::theme::active_palette().semantic_err),
                        );
                    }

                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        let save_lbl = if state.custom_form_saving {
                            "保存中..."
                        } else {
                            "保存"
                        };
                        if action_pill_button(
                            ui,
                            Some(IconKind::Check),
                            save_lbl,
                            tp.accent_highlight,
                            !state.custom_form_saving,
                            elapsed,
                        )
                        .clicked()
                            && !state.custom_form_saving
                        {
                            submit = true;
                        }
                        ui.add_space(8.0);
                        if action_pill_button(ui, None, "取消", tp.text_secondary, false, elapsed)
                            .clicked()
                            && !state.custom_form_saving
                        {
                            cancel = true;
                        }
                    });
                });
        });

    if (cancel || !open) && !state.custom_form_saving {
        state.custom_form_open = false;
        state.editing_custom_id = None;
        state.custom_form_error = None;
        return;
    }
    if submit {
        let name = state.custom_form_name.trim().to_string();
        let id = if state.editing_custom_id.is_some() {
            state.custom_form_id.trim().to_string()
        } else {
            let norm = normalize_custom_provider_id(&state.custom_form_id, &name);
            if !norm.is_empty() {
                state.custom_form_id = norm.clone();
            }
            norm
        };
        let base = state.custom_form_base_url.trim().to_string();
        let proto = state.custom_form_protocol.clone();
        let key = state.custom_form_api_key.trim().to_string();
        let mut models: Vec<String> = state
            .custom_form_models
            .iter()
            .map(|s| s.trim())
            .filter(|s| is_clean_model_id(s))
            .map(str::to_string)
            .collect();
        let manual = state.custom_form_model.trim().to_string();
        if is_clean_model_id(&manual) && !models.contains(&manual) {
            models.push(manual);
        }
        models.truncate(MAX_SYNCED_PROVIDER_MODELS);
        let existing_default = state
            .editing_custom_id
            .as_deref()
            .and_then(|eid| state.providers.iter().find(|p| p.id == eid))
            .map(|p| p.default_model.trim().to_string())
            .filter(|dm| !dm.is_empty() && models.iter().any(|m| m == dm));
        let default_model = existing_default
            .or_else(|| models.first().cloned())
            .unwrap_or_default();

        let err: Option<String> = if id.is_empty() {
            Some(
                "无法从输入或名称推导出英文/数字 ID，请在 ID 栏填入如 my-relay 的小写英文标识"
                    .to_string(),
            )
        } else if !is_valid_custom_provider_id(&id) {
            Some(
                "ID 须以小写字母或数字开头，仅含小写字母、数字、下划线或连字符，且不超过 48 个字符"
                    .to_string(),
            )
        } else if name.is_empty() {
            Some("显示名称不能为空".to_string())
        } else if !base.starts_with("http://") && !base.starts_with("https://") {
            Some("Base URL 必须以 http:// 或 https:// 开头".to_string())
        } else if models.is_empty() {
            Some("请至少添加一个模型（可点击「获取可用模型」或手动输入）".to_string())
        } else {
            None
        };

        if let Some(e) = err {
            state.custom_form_error = Some(e);
        } else {
            // 保持弹窗打开并进入保存态，待服务端明确返回 ok: true 再关闭并清空，失败时完整保留输入
            state.custom_form_error = None;
            state.custom_form_saving = true;
            state.pending_activate_custom_provider = if state.custom_form_activate_on_save {
                Some((
                    id.clone(),
                    proto.clone(),
                    base.clone(),
                    default_model.clone(),
                ))
            } else {
                None
            };
            api.save_custom_provider(id, name, proto, base, default_model, models, key);
        }
    }
}

/// 删除自定义供应商二次确认弹窗（4 主题琉璃皮肤）。
pub(super) fn render_confirm_remove_provider_modal(
    ctx: &egui::Context,
    api: &ApiHub,
    state: &mut SettingsPanelState,
    elapsed: f32,
) {
    let Some(id) = state.pending_remove_provider.clone() else {
        return;
    };
    let tp = active_palette();
    let mut decision: Option<bool> =
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            Some(false)
        } else {
            None
        };

    egui::Window::new("confirm_remove_provider")
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .frame(themed_modal_frame())
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_max_width(348.0);
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(3.0, 16.0), Sense::hover());
                ui.painter().rect_filled(
                    r,
                    CornerRadius::same(2),
                    crate::theme::active_palette().semantic_warn,
                );
                ui.add_space(6.0);
                ui.label(crate::ui_kit::bold_text(
                    "删除自定义供应商",
                    16.0,
                    tp.text_primary,
                ));
            });
            ui.add_space(10.0);
            ui.label(
                RichText::new(format!("确定移除自定义供应商「{id}」？"))
                    .size(12.5)
                    .color(tp.text_primary),
            );
            ui.add_space(5.0);
            ui.label(
                RichText::new("将从 llm.providers 配置中移除该条目，并同步刷新可选模型目录。")
                    .size(12.0)
                    .color(tp.text_muted),
            );
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                if action_pill_button(
                    ui,
                    None,
                    "确认删除",
                    crate::theme::active_palette().semantic_warn,
                    true,
                    elapsed,
                )
                .clicked()
                {
                    decision = Some(true);
                }
                ui.add_space(8.0);
                if action_pill_button(ui, None, "取消", tp.text_secondary, false, elapsed).clicked()
                {
                    decision = Some(false);
                }
            });
        });

    match decision {
        Some(true) => {
            api.remove_custom_provider(id);
            state.pending_remove_provider = None;
        }
        Some(false) => state.pending_remove_provider = None,
        None => {}
    }
}

/// 「同步模型」管理弹窗：按协议探测当前端点可用模型，支持全选/多选/手动增删并保存至当前供应商（4 主题适配）。
pub(super) fn render_sync_models_modal(
    ctx: &egui::Context,
    api: &ApiHub,
    state: &mut SettingsPanelState,
    elapsed: f32,
) {
    let tp = active_palette();
    let mut close = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    let mut save = false;

    egui::Window::new("sync_model_modal")
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .frame(themed_modal_frame())
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_min_width(440.0);
            ui.set_max_width(560.0);
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(3.0, 16.0), Sense::hover());
                ui.painter()
                    .rect_filled(r, CornerRadius::same(2), tp.accent_highlight);
                ui.add_space(6.0);
                ui.label(crate::ui_kit::bold_text(
                    "管理快捷模型",
                    16.0,
                    tp.text_primary,
                ));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if action_pill_button(ui, None, "关闭", tp.text_secondary, false, elapsed)
                        .clicked()
                    {
                        close = true;
                    }
                    ui.add_space(6.0);
                    if action_pill_button(
                        ui,
                        Some(IconKind::Check),
                        "保存",
                        tp.accent_highlight,
                        true,
                        elapsed,
                    )
                    .on_hover_text("将当前模型清单保存到该供应商配置")
                    .clicked()
                    {
                        save = true;
                    }
                });
            });
            ui.add_space(6.0);
            ui.label(
                RichText::new(format!(
                    "管理「{}」的快捷模型清单；保存后将同步更新设置页与对话模型选择器。",
                    if state.selected_provider.trim().is_empty() {
                        "(未选中供应商)"
                    } else {
                        state.selected_provider.as_str()
                    }
                ))
                .size(12.0)
                .color(tp.text_muted),
            );
            ui.add_space(10.0);

            ui.label(
                RichText::new(format!("当前清单 · {} 个", state.managed_models.len()))
                    .size(12.0)
                    .color(tp.text_secondary),
            );
            ui.add_space(4.0);
            if state.managed_models.is_empty() {
                ui.label(
                    RichText::new("暂无已选模型，可从下方探测结果勾选或手动添加。")
                        .size(12.0)
                        .color(tp.text_muted),
                );
            } else {
                let mut remove_idx: Option<usize> = None;
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(5.0, 5.0);
                    for (i, m) in state.managed_models.iter().enumerate() {
                        if render_removable_model_chip(ui, m, i == 0).clicked() {
                            remove_idx = Some(i);
                        }
                    }
                });
                if let Some(i) = remove_idx {
                    if i < state.managed_models.len() {
                        state.managed_models.remove(i);
                    }
                }
            }

            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("端点可用模型")
                        .size(12.0)
                        .color(tp.text_secondary),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let lbl = if state.sync_state == 1 {
                        "拉取中..."
                    } else {
                        "刷新"
                    };
                    if action_pill_button(
                        ui,
                        Some(IconKind::RefreshSync),
                        lbl,
                        tp.accent_secondary,
                        state.sync_state != 1,
                        elapsed,
                    )
                    .on_hover_text("重新向当前端点探测可用模型")
                    .clicked()
                        && state.sync_state != 1
                    {
                        state.sync_state = 1;
                        state.sync_error = None;
                        api.probe_models(
                            state.base_url.trim().to_string(),
                            state.api_key_input.trim().to_string(),
                            state.protocol.clone(),
                            state.selected_provider.clone(),
                        );
                    }
                });
            });
            ui.add_space(4.0);

            match state.sync_state {
                1 => {
                    ui.label(
                        RichText::new("正在向端点探测可用模型列表…")
                            .size(12.0)
                            .color(tp.accent_secondary),
                    );
                }
                2 => {
                    if state.sync_models.is_empty() {
                        ui.label(
                            RichText::new("端点未返回模型，可在下方手动添加。")
                                .size(12.0)
                                .color(crate::theme::active_palette().semantic_warn),
                        );
                    } else {
                        let all_in = state
                            .sync_models
                            .iter()
                            .all(|m| state.managed_models.contains(m));
                        ui.horizontal(|ui| {
                            if mini_chip(
                                ui,
                                if all_in {
                                    "全部移除"
                                } else {
                                    "全部加入"
                                },
                                all_in,
                                tp.accent_secondary,
                            )
                            .clicked()
                            {
                                if all_in {
                                    let probed = state.sync_models.clone();
                                    state.managed_models.retain(|m| !probed.contains(m));
                                } else {
                                    for m in state.sync_models.clone() {
                                        if !state.managed_models.contains(&m) {
                                            state.managed_models.push(m);
                                        }
                                    }
                                }
                            }
                        });
                        ui.add_space(4.0);
                        ScrollArea::vertical().scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
                            .id_salt("managed_models_scroll")
                            .max_height(180.0)
                            .show(ui, |ui| {
                                for m in state.sync_models.clone() {
                                    let mut on = state.managed_models.contains(&m);
                                    if crate::ui_kit::toggle_pill_switch(
                                        ui,
                                        &mut on,
                                        m.as_str(),
                                        tp.accent_primary,
                                    )
                                    .changed()
                                    {
                                        if on {
                                            if !state.managed_models.contains(&m) {
                                                state.managed_models.push(m);
                                            }
                                        } else {
                                            state.managed_models.retain(|x| x != &m);
                                        }
                                    }
                                }
                            });
                    }
                }
                3 => {
                    let msg = state
                        .sync_error
                        .clone()
                        .unwrap_or_else(|| "拉取失败".to_string());
                    ui.label(
                        RichText::new(msg)
                            .size(12.0)
                            .color(crate::theme::active_palette().semantic_warn),
                    );
                }
                _ => {}
            }

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                Frame::NONE
                    .fill(tp.bg_input)
                    .stroke(Stroke::new(1.0_f32, tp.border_glass))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(9, 6))
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut state.managed_model_input)
                                .frame(false)
                                .hint_text("手动添加模型名称...")
                                .desired_width(260.0),
                        );
                    });
                ui.add_space(6.0);
                if action_pill_button(
                    ui,
                    None,
                    "添加",
                    tp.accent_secondary,
                    !state.managed_model_input.trim().is_empty(),
                    elapsed,
                )
                .clicked()
                {
                    let m = state.managed_model_input.trim().to_string();
                    if !m.is_empty() && !state.managed_models.contains(&m) {
                        state.managed_models.push(m);
                    }
                    state.managed_model_input.clear();
                }
            });
        });

    if save {
        state.save_structured_provider_models(api);
        state.sync_modal_open = false;
    } else if close {
        state.sync_modal_open = false;
    }
}
