#[allow(unused_imports)]
use super::*;
pub(super) fn render_model_picker_modal(
    ctx: &egui::Context,
    api: &ApiHub,
    state: &mut ChatPanelState,
    elapsed: f32,
) {
    let tp = active_palette();
    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        state.model_picker_open = false;
        return;
    }

    let screen = ctx.screen_rect();
    let w = (screen.width() - 48.0).clamp(320.0, 520.0);
    let pos = pos2(screen.center().x - w * 0.5, (screen.top() + 86.0).max(24.0));

    egui::Area::new(Id::new("workspace_model_picker"))
        .order(Order::Tooltip)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            ui.set_width(w);
            let m_slot = ui.painter().add(Shape::Noop);
            let m_inner = Frame::NONE.inner_margin(Margin::same(14)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(bold_text(
                        "选择会话模型与思考强度",
                        type_scale::SUBTITLE,
                        tp.text_primary,
                    ));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if crate::ui_kit::micro_pill_button(ui, "关闭", tp.text_secondary, false)
                            .clicked()
                        {
                            state.model_picker_open = false;
                        }
                        if interactive_chip(
                            ui,
                            &tp,
                            if state.sync_model_to_global {
                                "同步全局默认: 开"
                            } else {
                                "同步全局默认: 关"
                            },
                            state.sync_model_to_global,
                            tp.semantic_ok,
                        )
                        .on_hover_text("开启后，点选任意内置或自定义模型会同时设为全局默认，新会话自动沿用")
                        .clicked()
                        {
                            state.sync_model_to_global = !state.sync_model_to_global;
                        }
                    });
                });

                ui.add_space(8.0);
                let supports_r = state.current_model_supports_reasoning();
                ui.horizontal_wrapped(|ui| {
                    ui.label(bold_text("思考强度:", type_scale::CAPTION, tp.text_secondary));
                    for &(val, zh) in &REASONING_EFFORT_OPTIONS {
                        let active = state.effective_reasoning_effort() == val;
                        let disabled = supports_r == Some(false) && val != "off";
                        ui.add_enabled_ui(!disabled, |ui| {
                            if interactive_chip(ui, &tp, zh, active, tp.accent_primary).clicked() {
                                state.reasoning_effort = val.to_string();
                                state.commit_session_model_change(api);
                            }
                        });
                    }
                });

                ui.add_space(8.0);
                ScrollArea::vertical()
                    .id_salt("ws_model_picker_scroll")
                    .max_height(320.0)
                    .show(ui, |ui| {
                        let Some(catalog) = state.selectable_models.clone() else {
                            ui.label(
                                RichText::new(if state.models_loading {
                                    "正在读取可用模型目录..."
                                } else {
                                    "暂无可用模型目录"
                                })
                                .size(type_scale::CAPTION)
                                .color(tp.text_muted),
                            );
                            return;
                        };

                        for grp in &catalog.providers {
                            ui.label(bold_text(
                                &grp.name,
                                type_scale::CAPTION,
                                tp.accent_highlight,
                            ));
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = vec2(6.0, 5.0);
                                for m in &grp.models {
                                    let is_cur = state.selected_model.as_deref()
                                        == Some(m.model.as_str())
                                        && state
                                            .selected_provider
                                            .as_deref()
                                            .map(|p| p == m.provider)
                                            .unwrap_or(true);
                                    let lbl = if m.configured {
                                        m.name.clone()
                                    } else {
                                        format!("{} (未配)", m.name)
                                    };
                                    if interactive_chip(
                                        ui,
                                        &tp,
                                        &lbl,
                                        is_cur,
                                        if m.configured {
                                            tp.accent_secondary
                                        } else {
                                            tp.text_muted
                                        },
                                    )
                                    .clicked()
                                    {
                                        if m.configured {
                                            state.select_configured_model(
                                                m.provider.clone(),
                                                m.model.clone(),
                                                m.supports_reasoning,
                                            );
                                            state.commit_session_model_change(api);
                                            if state.sync_model_to_global
                                                || state.selected_session_id.is_none()
                                            {
                                                api.save_config(serde_json::json!({
                                                    "llm.provider": m.provider,
                                                    "llm.model": m.model,
                                                }));
                                            }
                                            state.model_picker_open = false;
                                        } else {
                                            state.pending_open_settings = Some((
                                                Some(m.provider.clone()),
                                                format!("请先为供应商 {} 配置 API Key", grp.name),
                                            ));
                                            state.model_picker_open = false;
                                        }
                                    }
                                }
                            });
                            ui.add_space(6.0);
                        }
                    });
            });
            let mst = SdfSurfaceStyle::from_theme(
                &tp,
                None,
                Some(tp.bg_glass_strong),
                Some(tp.accent_secondary),
                None,
                true,
                None,
            );
            soul_gfx::paint_sdf_surface_into_slot(
                ui.painter(),
                m_slot,
                m_inner.response.rect,
                &mst,
            );
        });
    let _ = elapsed;
}

pub(super) fn render_preset_picker_modal(
    ctx: &egui::Context,
    api: &ApiHub,
    state: &mut ChatPanelState,
    elapsed: f32,
) {
    let tp = active_palette();
    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        state.preset_picker_open = false;
        return;
    }

    let screen = ctx.screen_rect();
    let w = (screen.width() - 48.0).clamp(320.0, 500.0);
    let pos = pos2(screen.center().x - w * 0.5, (screen.top() + 86.0).max(24.0));

    egui::Area::new(Id::new("workspace_preset_picker"))
        .order(Order::Tooltip)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            ui.set_width(w);
            let p_slot = ui.painter().add(Shape::Noop);
            let p_inner = Frame::NONE.inner_margin(Margin::same(14)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(bold_text(
                        "切换会话运行预设 (Preset)",
                        type_scale::SUBTITLE,
                        tp.text_primary,
                    ));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if crate::ui_kit::micro_pill_button(ui, "关闭", tp.text_secondary, false)
                            .clicked()
                        {
                            state.preset_picker_open = false;
                        }
                        if crate::ui_kit::micro_pill_button(
                            ui,
                            if state.presets_loading { "刷新中..." } else { "刷新" },
                            tp.accent_secondary,
                            false,
                        )
                        .clicked()
                            && !state.presets_loading
                        {
                            state.presets_loading = true;
                            api.fetch_harness_presets();
                        }
                    });
                });

                ui.add_space(6.0);
                ui.label(
                    RichText::new(
                        "内置 5 套预设与自定义预设按会话即时生效；只读安全模式会强制禁用 PTC 与一切写工具。",
                    )
                    .size(type_scale::CAPTION)
                    .color(tp.text_muted),
                );
                ui.add_space(8.0);

                ScrollArea::vertical()
                    .id_salt("workspace_preset_picker_scroll")
                    .max_height(340.0)
                    .show(ui, |ui| {
                        if state.harness_presets.is_empty() {
                            ui.label(
                                RichText::new(if state.presets_loading {
                                    "正在读取 Harness Preset 目录..."
                                } else {
                                    "暂未获取到 Preset 列表，请点击右上角「刷新」重试。"
                                })
                                .size(type_scale::CAPTION)
                                .color(tp.text_muted),
                            );
                            return;
                        }

                        let presets = state.harness_presets.clone();
                        for p in &presets {
                            let is_active = state.active_preset_id == p.id;
                            let is_ro = p.is_readonly();
                            let card_col = if is_active {
                                if is_ro {
                                    tp.semantic_warn
                                } else {
                                    tp.accent_primary
                                }
                            } else if is_ro {
                                tp.semantic_warn
                            } else {
                                tp.accent_secondary
                            };
                            let fill = if is_active {
                                palette::mix_color(tp.surface_2, card_col, 0.14, 236)
                            } else {
                                palette::with_alpha(tp.surface_2, 206)
                            };
                            let resp = Frame::NONE
                                .fill(fill)
                                .stroke(Stroke::new(
                                    if is_active { 1.4_f32 } else { 1.0_f32 },
                                    palette::with_alpha(
                                        card_col,
                                        if is_active { 210 } else { 95 },
                                    ),
                                ))
                                .corner_radius(CornerRadius::same(if tp.use_chamfer { 3 } else { 9 }))
                                .inner_margin(Margin::symmetric(10, 8))
                                .show(ui, |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.spacing_mut().item_spacing = vec2(6.0, 3.0);
                                        let disp_name = if p.name.trim().is_empty() {
                                            p.id.as_str()
                                        } else {
                                            p.name.as_str()
                                        };
                                        ui.label(bold_text(
                                            disp_name,
                                            type_scale::CAPTION,
                                            tp.text_primary,
                                        ));
                                        ui.label(mono_meta(
                                            &p.id,
                                            type_scale::CAPTION,
                                            tp.text_muted,
                                        ));
                                        if !p.badge.trim().is_empty() {
                                            semantic_badge(ui, &tp, &p.badge, card_col);
                                        }
                                        semantic_badge(
                                            ui,
                                            &tp,
                                            if p.builtin { "内置" } else { "自定义" },
                                            tp.text_secondary,
                                        );
                                        if is_ro {
                                            semantic_badge(ui, &tp, "只读安全", tp.semantic_warn);
                                        } else if p.ptc.enabled {
                                            semantic_badge(ui, &tp, "默认开 PTC", tp.semantic_ok);
                                        } else {
                                            semantic_badge(ui, &tp, "默认关 PTC", tp.text_muted);
                                        }
                                        if is_active {
                                            semantic_badge(ui, &tp, "当前生效", tp.accent_highlight);
                                        }
                                    });
                                    if !p.description.trim().is_empty() {
                                        ui.add_space(4.0);
                                        ui.label(
                                            RichText::new(truncate_chars(&p.description, 120))
                                                .size(type_scale::CAPTION)
                                                .color(tp.text_secondary),
                                        );
                                    }
                                })
                                .response
                                .interact(Sense::click());
                            if resp.hovered() {
                                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                            }
                            if resp.clicked() && !state.preset_switching {
                                state.commit_preset_change(api, Some(p.id.clone()), None);
                                state.preset_picker_open = false;
                            }
                            ui.add_space(6.0);
                        }
                    });
            });
            let pst = SdfSurfaceStyle::from_theme(
                &tp,
                None,
                Some(tp.bg_glass_strong),
                Some(tp.accent_primary),
                None,
                true,
                None,
            );
            soul_gfx::paint_sdf_surface_into_slot(ui.painter(), p_slot, p_inner.response.rect, &pst);
        });
    let _ = elapsed;
}

pub(super) fn render_prompt_preview_modal(ctx: &egui::Context, state: &mut ChatPanelState, elapsed: f32) {
    let tp = active_palette();
    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        state.prompt_modal_open = false;
        return;
    }

    let screen = ctx.screen_rect();
    let w = (screen.width() - 60.0).clamp(360.0, 680.0);
    let pos = pos2(screen.center().x - w * 0.5, (screen.top() + 72.0).max(24.0));

    egui::Area::new(Id::new("workspace_prompt_preview"))
        .order(Order::Tooltip)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            ui.set_width(w);
            let p_slot = ui.painter().add(Shape::Noop);
            let p_inner = Frame::NONE.inner_margin(Margin::same(14)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(bold_text(
                        "系统提示词预览",
                        type_scale::SUBTITLE,
                        tp.text_primary,
                    ));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if crate::ui_kit::micro_pill_button(ui, "关闭", tp.text_secondary, false)
                            .clicked()
                        {
                            state.prompt_modal_open = false;
                        }
                        if let Some(p) = &state.prompt_preview {
                            let copied = state.prompt_copied_until > elapsed;
                            if crate::ui_kit::micro_pill_button(
                                ui,
                                if copied { "已复制" } else { "复制全文" },
                                tp.accent_primary,
                                !copied,
                            )
                            .clicked()
                            {
                                ui.ctx().copy_text(p.head.clone());
                                state.prompt_copied_until = elapsed + 1.6;
                            }
                        }
                    });
                });
                ui.add_space(8.0);
                ScrollArea::vertical()
                    .id_salt("ws_prompt_preview_scroll")
                    .max_height(420.0)
                    .show(ui, |ui| {
                        if state.prompt_loading {
                            ui.label(mono_meta(
                                "正在读取系统提示词...",
                                type_scale::CAPTION,
                                tp.text_muted,
                            ));
                        } else if let Some(err) = &state.prompt_error {
                            ui.label(mono_meta(err, type_scale::CAPTION, tp.semantic_err));
                        } else if let Some(p) = &state.prompt_preview {
                            ui.label(mono_meta(&p.head, type_scale::CAPTION, tp.text_primary));
                        }
                    });
            });
            let pst = SdfSurfaceStyle::from_theme(
                &tp,
                None,
                Some(tp.bg_glass_strong),
                Some(tp.accent_primary),
                None,
                true,
                None,
            );
            soul_gfx::paint_sdf_surface_into_slot(
                ui.painter(),
                p_slot,
                p_inner.response.rect,
                &pst,
            );
        });
}

pub(super) fn render_image_lightbox_modal(ctx: &egui::Context, state: &mut ChatPanelState) {
    let tp = active_palette();
    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        state.preview_lightbox = None;
        return;
    }
    let Some(lb) = state.preview_lightbox else {
        return;
    };
    let tex_info = match lb {
        ImageLightbox::Pending(idx) => state
            .pending_images
            .get(idx)
            .map(|p| (p.thumb.id(), p.thumb_size)),
        ImageLightbox::Message { hash, size } => {
            state.peek_cached_chat_texture(hash).map(|t| (t.id(), size))
        }
    };
    let Some((tex_id, sz)) = tex_info else {
        state.preview_lightbox = None;
        return;
    };

    let screen = ctx.screen_rect();
    egui::Area::new(Id::new("workspace_image_lightbox"))
        .order(Order::Tooltip)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let (rect, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter().rect_filled(
                rect,
                CornerRadius::ZERO,
                palette::with_alpha(tp.bg_deep, 210),
            );
            let max_w = (screen.width() * 0.86).max(200.0);
            let max_h = (screen.height() * 0.82).max(200.0);
            let iw = sz[0].max(1) as f32;
            let ih = sz[1].max(1) as f32;
            let scale = (max_w / iw).min(max_h / ih).min(1.5);
            let img_rect = Rect::from_center_size(screen.center(), vec2(iw * scale, ih * scale));
            paint_rounded_image(
                ui.painter(),
                img_rect,
                tex_id,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                12.0,
                Color32::WHITE,
            );
            ui.painter().rect_stroke(
                img_rect,
                CornerRadius::same(12),
                Stroke::new(1.5_f32, tp.accent_highlight),
                StrokeKind::Inside,
            );
            if resp.clicked() {
                state.preview_lightbox = None;
            }
        });
}
