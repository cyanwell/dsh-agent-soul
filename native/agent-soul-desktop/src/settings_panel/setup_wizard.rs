use super::hosts_and_pairing_tab::{build_host_mcp_snippet, resolve_five_hosts};
use super::ui_helpers::{labeled_input_box, mini_badge, mini_chip, summary_line};
use super::SettingsPanelState;
use crate::api::ApiHub;
use crate::models::{HarnessesResponse, HostLinkState};
use crate::soul_gfx;
use crate::theme::{active_palette, palette};
use crate::ui_kit::{
    action_pill_button, paint_glass_panel, paint_icon, paint_radial_glow, toggle_pill_switch,
    IconKind,
};
use egui::{
    pos2, vec2, Align, Align2, CornerRadius, FontId, Frame, Id, Layout, Margin, Order, Rect,
    RichText, ScrollArea, Sense, Stroke, Ui,
};

// ═════════════════════════════════════════════════════════════════════════════
// 首启 3 步无脑引导覆盖层 (render_setup_wizard_overlay)
// ═════════════════════════════════════════════════════════════════════════════

/// 渲染首启 3 步无脑引导暗玻璃模态覆盖层（步骤：`1 配置模型` / `2 宿主一键接入` / `3 启程`）。
pub fn render_setup_wizard_overlay(
    ctx: &egui::Context,
    api: &ApiHub,
    state: &mut SettingsPanelState,
    harnesses: Option<&HarnessesResponse>,
    elapsed: f32,
) {
    let pop_t = crate::ui_motion::animate_bool(
        ctx,
        Id::new("agentsoul_setup_wizard_pop"),
        state.wizard_open,
        if state.wizard_open { 0.18 } else { 0.12 },
    );
    if !state.wizard_open && pop_t <= 0.01 {
        return;
    }
    let (modal_opacity, modal_scale, modal_dy) = crate::ui_kit::modal_pop_anim_values(pop_t);

    let tp = active_palette();
    let screen = ctx.screen_rect();
    egui::Area::new(Id::new("agentsoul_setup_wizard_overlay"))
        .order(Order::Foreground)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            // 渐进 Cinema Rack Focus 景深暗幕 + 居中双色极光径向大晕
            let _backdrop = ui.allocate_rect(screen, Sense::click());
            soul_gfx::paint_rack_focus_backdrop_alpha(ui.painter(), screen, &tp, modal_opacity);
            ui.multiply_opacity(modal_opacity);
            let modal_w = (screen.width() * 0.72).clamp(540.0, 748.0) * modal_scale;
            let modal_h = (screen.height() * 0.78).clamp(450.0, 610.0) * modal_scale;
            let modal_rect = Rect::from_center_size(
                screen.center() + vec2(0.0, modal_dy),
                vec2(modal_w, modal_h),
            );
            let wiz_breath = crate::ui_motion::motion_pulse(elapsed as f64, 1.4);
            paint_radial_glow(
                ui.painter(),
                modal_rect.center() + vec2(-modal_w * 0.22, -modal_h * 0.24),
                modal_w * 0.52,
                tp.accent_highlight,
                (16.0 + 10.0 * wiz_breath) as u8,
            );
            paint_radial_glow(
                ui.painter(),
                modal_rect.center() + vec2(modal_w * 0.24, modal_h * 0.22),
                modal_w * 0.48,
                tp.accent_primary,
                (14.0 + 9.0 * (1.0 - wiz_breath)) as u8,
            );

            paint_glass_panel(
                ui.painter(),
                modal_rect,
                20.0,
                tp.bg_glass_strong,
                tp.accent_highlight,
                true,
            );

            let mut m_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(modal_rect.shrink(26.0))
                    .layout(Layout::top_down(Align::Min)),
            );

            // 顶栏：发光星核品牌标识 + 关闭跳过
            m_ui.horizontal(|ui| {
                let (ir, _) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::hover());
                paint_radial_glow(ui.painter(), ir.center(), 18.0, tp.accent_highlight, 48);
                paint_icon(
                    ui.painter(),
                    ir.center(),
                    23.0,
                    IconKind::BrandOrb,
                    tp.accent_highlight,
                    elapsed,
                );
                ui.add_space(4.0);
                ui.label(crate::ui_kit::bold_text(
                    "AgentSoul v4 首启 3 步引导",
                    16.0,
                    tp.text_primary,
                ));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if action_pill_button(
                        ui,
                        Some(IconKind::Close),
                        "稍后再说",
                        tp.text_secondary,
                        false,
                        elapsed,
                    )
                    .clicked()
                    {
                        state.wizard_open = false;
                    }
                });
            });

            m_ui.add_space(16.0);

            // 带连线圆点的 3 步发光进度轨（已完成翠青勾 / 当前冰蓝呼吸光环 / 待进行暗灰）
            render_wizard_stepper(&mut m_ui, state.wizard_step, elapsed);
            m_ui.add_space(16.0);

            // 中部滚动内容区
            let body_h = (m_ui.available_height() - 48.0).max(200.0);
            let body_rect =
                Rect::from_min_size(m_ui.cursor().min, vec2(m_ui.available_width(), body_h));
            {
                let mut body_ui = m_ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(body_rect)
                        .layout(Layout::top_down(Align::Min)),
                );
                ScrollArea::vertical().scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
                    .id_salt("setup_wizard_step_scroll")
                    .auto_shrink([false; 2])
                    .show(&mut body_ui, |ui| match state.wizard_step {
                        0 => render_wizard_step_model(ui, api, state, elapsed),
                        1 => render_wizard_step_hosts(ui, state, harnesses, elapsed),
                        _ => render_wizard_step_launch(ui, state, harnesses, elapsed),
                    });
            }
            m_ui.allocate_rect(body_rect, Sense::hover());

            m_ui.add_space(10.0);

            // 底部导航按钮条
            m_ui.horizontal(|ui| {
                if state.wizard_step > 0
                    && action_pill_button(ui, None, "上一步", tp.text_secondary, false, elapsed)
                        .clicked()
                {
                    state.wizard_step = state.wizard_step.saturating_sub(1);
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if state.wizard_step < 2 {
                        if action_pill_button(
                            ui,
                            Some(IconKind::ChevronRight),
                            "下一步",
                            crate::theme::active_palette().semantic_ok,
                            true,
                            elapsed,
                        )
                        .clicked()
                        {
                            if state.wizard_step == 0
                                && (!state.base_url.trim().is_empty()
                                    || !state.model.trim().is_empty()
                                    || !state.api_key_input.trim().is_empty()
                                    || state.keyless)
                            {
                                state.saving_wizard = true;
                                let payload = state.build_wizard_llm_payload();
                                api.save_setup(payload);
                            }
                            state.wizard_step += 1;
                        }
                    } else if action_pill_button(
                        ui,
                        Some(IconKind::Sparkles),
                        if state.saving_wizard {
                            "正在完成..."
                        } else {
                            "完成并启程"
                        },
                        crate::theme::active_palette().semantic_ok,
                        true,
                        elapsed,
                    )
                    .clicked()
                        && !state.saving_wizard
                    {
                        state.saving_wizard = true;
                        let payload = state.build_wizard_llm_payload();
                        api.complete_setup(Some(payload));
                    }
                });
            });
        });
}

fn render_wizard_stepper(ui: &mut Ui, step: u8, elapsed: f32) {
    let tp = active_palette();
    let steps = ["1 配置模型", "2 宿主一键接入", "3 启程"];
    let total_w = ui.available_width().max(320.0);
    let (rect, _) = ui.allocate_exact_size(vec2(total_w, 64.0), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }

    let p = ui.painter();
    let tray_accent = if step >= 2 {
        crate::theme::active_palette().semantic_ok
    } else {
        tp.accent_secondary
    };
    p.rect_filled(
        rect,
        CornerRadius::same(6),
        palette::with_alpha(tp.surface_1, if tp.is_light { 228 } else { 196 }),
    );
    p.line_segment(
        [rect.left_top(), rect.right_top()],
        Stroke::new(1.0_f32, palette::with_alpha(tray_accent, 140)),
    );
    p.line_segment(
        [rect.left_bottom(), rect.right_bottom()],
        Stroke::new(0.75_f32, palette::with_alpha(tp.hairline, 120)),
    );

    let pad_x = (total_w * 0.16).clamp(52.0, 96.0);
    let span = (total_w - pad_x * 2.0).max(120.0);
    let node_y = rect.top() + 23.0;
    let label_y = rect.bottom() - 13.0;

    let centers = [
        pos2(rect.left() + pad_x, node_y),
        pos2(rect.left() + pad_x + span * 0.5, node_y),
        pos2(rect.left() + pad_x + span, node_y),
    ];

    // 2 段纯矢量发光轨道连线（已完成翠青亮线带柔晕 / 未完成深空细轨）
    for i in 0..2 {
        let a = centers[i] + vec2(15.0, 0.0);
        let b = centers[i + 1] - vec2(15.0, 0.0);
        if b.x <= a.x {
            continue;
        }
        let seg_done = (i as u8) < step;
        if seg_done {
            p.line_segment(
                [a, b],
                Stroke::new(
                    5.0_f32,
                    palette::with_alpha(crate::theme::active_palette().semantic_ok, 38),
                ),
            );
            p.line_segment(
                [a, b],
                Stroke::new(2.0_f32, crate::theme::active_palette().semantic_ok),
            );
        } else {
            p.line_segment(
                [a, b],
                Stroke::new(1.6_f32, palette::with_alpha(tp.border_glass, 175)),
            );
        }
    }

    // 3 枚圆形步骤节点（已完成翠青勾 / 当前冰蓝呼吸光环 / 待进行暗灰）
    let pulse = 0.5 + 0.5 * (elapsed * 3.0).sin();
    for (idx, title) in steps.iter().enumerate() {
        let i = idx as u8;
        let done = i < step;
        let active = i == step;
        let c = centers[idx];

        if active {
            p.circle_filled(
                c,
                16.0 + pulse * 4.2,
                palette::with_alpha(tp.accent_secondary, (40.0 + 26.0 * pulse) as u8),
            );
            p.circle_stroke(
                c,
                13.8 + pulse * 2.2,
                Stroke::new(1.15_f32, palette::with_alpha(tp.accent_secondary, 150)),
            );
        } else if done {
            p.circle_filled(
                c,
                14.5,
                palette::with_alpha(crate::theme::active_palette().semantic_ok, 42),
            );
        }

        let (fill, border_col) = if done {
            (
                palette::mix_color(
                    tp.bg_elevated,
                    crate::theme::active_palette().semantic_ok,
                    0.40,
                    245,
                ),
                crate::theme::active_palette().semantic_ok,
            )
        } else if active {
            (
                palette::mix_color(tp.bg_elevated, tp.accent_secondary, 0.34, 245),
                tp.accent_secondary,
            )
        } else {
            (tp.bg_card, tp.border_glass)
        };

        p.circle_filled(c, 11.2, fill);
        p.circle_stroke(c, 11.2, Stroke::new(1.3_f32, border_col));

        if done {
            paint_icon(p, c, 12.0, IconKind::Check, tp.text_primary, elapsed);
        } else {
            p.text(
                c,
                Align2::CENTER_CENTER,
                (idx + 1).to_string(),
                FontId::proportional(12.0),
                if active {
                    tp.text_primary
                } else {
                    tp.text_muted
                },
            );
        }

        let lbl_col = if active {
            tp.text_primary
        } else if done {
            crate::theme::active_palette().semantic_ok
        } else {
            tp.text_muted
        };
        p.text(
            pos2(c.x, label_y),
            Align2::CENTER_CENTER,
            *title,
            FontId::proportional(12.5),
            lbl_col,
        );
    }
}

fn render_wizard_step_model(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut SettingsPanelState,
    elapsed: f32,
) {
    let tp = active_palette();
    ui.label(
        RichText::new("选择云端供应商或本地免 Key 模型，几秒钟完成大脑接线")
            .size(12.5)
            .color(tp.text_secondary),
    );
    ui.add_space(8.0);

    if !state.providers.is_empty() {
        let snapshot = state.providers.clone();
        ui.horizontal_wrapped(|ui| {
            for p in snapshot.iter().take(10) {
                let name = if p.name.is_empty() {
                    p.id.as_str()
                } else {
                    p.name.as_str()
                };
                if mini_chip(
                    ui,
                    name,
                    state.selected_provider == p.id,
                    tp.accent_secondary,
                )
                .clicked()
                {
                    state.select_provider(p, api);
                }
            }
        });
        ui.add_space(10.0);
    }

    ui.horizontal_wrapped(|ui| {
        for pr in ["openai", "anthropic", "gemini"] {
            if mini_chip(
                ui,
                pr,
                state.protocol.eq_ignore_ascii_case(pr),
                tp.accent_secondary,
            )
            .clicked()
            {
                state.protocol = pr.to_string();
            }
        }
        toggle_pill_switch(
            ui,
            &mut state.keyless,
            "本地免 Key 模式",
            crate::theme::active_palette().accent_highlight,
        );
    });
    ui.add_space(8.0);

    ui.columns(2, |cols| {
        labeled_input_box(
            &mut cols[0],
            "Base URL",
            &mut state.base_url,
            "例如 https://api.deepseek.com",
            false,
        );
        labeled_input_box(
            &mut cols[1],
            "Model",
            &mut state.model,
            "例如 deepseek-chat",
            false,
        );
    });

    if !state.keyless {
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("API Key (安全掩码输入)")
                    .size(12.0)
                    .color(tp.text_secondary),
            );
            if mini_chip(
                ui,
                if state.show_api_key {
                    "隐藏"
                } else {
                    "显示"
                },
                state.show_api_key,
                crate::theme::active_palette().semantic_warn,
            )
            .clicked()
            {
                state.show_api_key = !state.show_api_key;
            }
        });
        ui.add_space(3.0);
        Frame::NONE
            .fill(tp.bg_input)
            .stroke(Stroke::new(1.0_f32, tp.border_glass))
            .corner_radius(CornerRadius::same(9))
            .inner_margin(Margin::symmetric(10, 7))
            .show(ui, |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut state.api_key_input)
                        .frame(false)
                        .password(!state.show_api_key)
                        .hint_text(if state.has_saved_key {
                            "已配置 (留空沿用当前密钥)"
                        } else {
                            "输入模型 API Key"
                        })
                        .desired_width(f32::INFINITY),
                );
            });
    }

    ui.add_space(10.0);
    if action_pill_button(
        ui,
        Some(IconKind::Check),
        if state.saving_wizard {
            "保存中..."
        } else {
            "立即保存模型配置"
        },
        tp.accent_secondary,
        false,
        elapsed,
    )
    .clicked()
        && !state.saving_wizard
    {
        state.saving_wizard = true;
        let payload = state.build_wizard_llm_payload();
        api.save_setup(payload);
    }
}

fn render_wizard_step_hosts(
    ui: &mut Ui,
    state: &mut SettingsPanelState,
    harnesses: Option<&HarnessesResponse>,
    elapsed: f32,
) {
    let tp = active_palette();
    ui.label(
        RichText::new("将 AgentSoul v4 长期记忆与工具一键接入你常用的 AI 平台宿主")
            .size(12.5)
            .color(tp.text_secondary),
    );
    ui.add_space(10.0);

    for (id, name, desc, link_state) in resolve_five_hosts(harnesses) {
        let (col, st_lbl) = match link_state {
            HostLinkState::Connected => (crate::theme::active_palette().semantic_ok, "已接入"),
            HostLinkState::InstalledOnly => {
                (crate::theme::active_palette().semantic_warn, "已安装")
            }
            HostLinkState::NotInstalled => (tp.text_muted, "未安装"),
        };
        Frame::NONE
            .fill(palette::mix_color(tp.bg_card, col, 0.05, 224))
            .stroke(Stroke::new(1.0_f32, palette::with_alpha(col, 115)))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::symmetric(12, 9))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(crate::ui_kit::bold_text(name, 12.5, tp.text_primary));
                            mini_badge(ui, st_lbl, col);
                        });
                        ui.label(RichText::new(desc).size(12.0).color(tp.text_secondary));
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let wcopy_key = Id::new(("wiz_host_mcp_copied", id));
                        let copied_until: f32 = ui
                            .ctx()
                            .data(|d| d.get_temp::<f32>(wcopy_key).unwrap_or(-1.0));
                        let just_copied = elapsed < copied_until;
                        if action_pill_button(
                            ui,
                            Some(if just_copied {
                                IconKind::Check
                            } else {
                                IconKind::PluginCube
                            }),
                            if just_copied {
                                "已复制"
                            } else {
                                "复制 MCP 配置"
                            },
                            if just_copied {
                                crate::theme::active_palette().semantic_ok
                            } else {
                                tp.accent_secondary
                            },
                            just_copied,
                            elapsed,
                        )
                        .clicked()
                        {
                            ui.ctx().copy_text(build_host_mcp_snippet(id));
                            ui.ctx()
                                .data_mut(|d| d.insert_temp(wcopy_key, elapsed + 2.2));
                            state.copied_hint =
                                Some((format!("已复制 {name} 的 MCP 接入配置"), elapsed + 2.5));
                        }
                    });
                });
            });
        ui.add_space(6.0);
    }
}

fn render_wizard_step_launch(
    ui: &mut Ui,
    state: &SettingsPanelState,
    harnesses: Option<&HarnessesResponse>,
    elapsed: f32,
) {
    let tp = active_palette();
    ui.vertical_centered(|ui| {
        ui.add_space(12.0);
        let (ir, _) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::hover());
        paint_icon(
            ui.painter(),
            ir.center(),
            40.0,
            IconKind::Sparkles,
            crate::theme::active_palette().semantic_ok,
            elapsed,
        );
        ui.add_space(8.0);
        ui.label(crate::ui_kit::bold_text(
            "一切准备就绪，即将启程",
            16.0,
            tp.text_primary,
        ));
        ui.add_space(6.0);
        ui.label(
            RichText::new("以下为本次首启向导配置核对，后续随时可在设置页精细微调")
                .size(12.5)
                .color(tp.text_secondary),
        );
    });

    ui.add_space(14.0);
    Frame::NONE
        .fill(tp.bg_input)
        .stroke(Stroke::new(1.0_f32, tp.border_glass))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            let model_disp = if state.model.trim().is_empty() {
                "稍后在设置页配置".to_string()
            } else {
                format!("{} ({})", state.model.trim(), state.protocol)
            };
            let key_disp = if state.keyless {
                "本地免 Key 模式"
            } else if state.has_saved_key || !state.api_key_input.trim().is_empty() {
                "已就绪 (安全托管)"
            } else {
                "尚未填写"
            };
            let connected = harnesses.map(|h| h.connected_count).unwrap_or(0);
            let installed = harnesses.map(|h| h.installed_count).unwrap_or(0);

            summary_line(
                ui,
                "对话模型",
                &model_disp,
                crate::theme::active_palette().semantic_ok,
            );
            summary_line(
                ui,
                "鉴权凭据",
                key_disp,
                crate::theme::active_palette().semantic_info,
            );
            summary_line(
                ui,
                "平台宿主",
                &format!("已接入 {connected} 个 · 本机检测到 {installed} 个"),
                crate::theme::active_palette().accent_secondary,
            );
            summary_line(
                ui,
                "ECHO 增量同步",
                if state.echo_sync_enabled {
                    "开启"
                } else {
                    "关闭"
                },
                crate::theme::active_palette().accent_highlight,
            );
        });
}
