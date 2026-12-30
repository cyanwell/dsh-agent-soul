use super::{is_clean_model_id, suggest_dpapi_key_ref, SettingsPanelState};
use crate::soul_gfx::{self, SdfSurfaceStyle};
use crate::theme::{active_palette, active_theme, palette, type_scale};
use crate::ui_kit::{action_pill_button, IconKind};
use egui::{
    pos2, vec2, Align, Color32, CornerRadius, Frame, Layout, Margin, Rect, RichText, Sense, Shape,
    Stroke, Ui,
};

pub(super) fn themed_modal_frame() -> Frame {
    let tp = active_palette();
    Frame::NONE
        .fill(tp.bg_glass_strong)
        .corner_radius(CornerRadius::same(14))
        .stroke(Stroke::new(1.0_f32, tp.border_glow))
        .inner_margin(Margin::symmetric(18, 16))
}

pub(super) fn collect_model_suggestions(state: &SettingsPanelState) -> Vec<String> {
    let mut out = Vec::new();
    // 优先合并当前表单中刚新增/探测到的 managed_models，保证新增模型立刻可见、可一键全局选用
    for m in &state.managed_models {
        let clean = m.trim();
        if is_clean_model_id(clean) && !out.iter().any(|x| x == clean) {
            out.push(clean.to_string());
        }
    }
    if let Some(p) = state
        .providers
        .iter()
        .find(|x| x.id == state.selected_provider)
    {
        for m in &p.models {
            let clean = m.trim();
            if is_clean_model_id(clean) && !out.iter().any(|x| x == clean) {
                out.push(clean.to_string());
            }
        }
    }
    for m in &state.models {
        let keep = state.selected_provider.is_empty()
            || m.provider.eq_ignore_ascii_case(&state.selected_provider);
        if keep {
            let val = if is_clean_model_id(&m.model) {
                m.model.trim()
            } else {
                m.id.trim()
            };
            if is_clean_model_id(val) && !out.iter().any(|x| x == val) {
                out.push(val.to_string());
            }
        }
    }
    out
}

pub(crate) fn glass_section_box(ui: &mut Ui, accent: Color32, add_contents: impl FnOnce(&mut Ui)) {
    // 去盒化扁平分区：用轻磨砂无框底雾 + 左侧 2.5px 语义丝 + 底部 1px 缝合虚线替代重型闭合盒卡
    let tp = active_palette();
    let cr = if tp.use_chamfer {
        CornerRadius::same(2)
    } else {
        CornerRadius::same(tp.chip_radius().max(6))
    };
    let inner = Frame::NONE
        .fill(palette::with_alpha(
            tp.surface_1,
            if tp.is_light { 222 } else { 184 },
        ))
        .corner_radius(cr)
        .inner_margin(Margin {
            left: 16,
            right: 14,
            top: 12,
            bottom: 12,
        })
        .show(ui, |ui| {
            ui.set_min_width((ui.available_width() - 4.0).max(160.0));
            add_contents(ui);
        });
    let r = inner.response.rect;
    ui.painter().rect_filled(
        Rect::from_min_size(
            pos2(r.left() + 2.0, r.top() + 8.0),
            vec2(2.5, (r.height() - 16.0).max(12.0)),
        ),
        CornerRadius::same(1),
        palette::with_alpha(accent, 196),
    );
    ui.add_space(4.0);
    crate::ui_kit::stitch_divider(ui, &tp);
}

pub(super) fn render_provider_id_field(ui: &mut Ui, state: &mut SettingsPanelState) {
    let changed = labeled_input_box(
        ui,
        "供应商标识",
        &mut state.selected_provider,
        "例如 deepseek-exclusive / openai / anthropic / ollama",
        false,
    );
    if changed {
        state.llm_form_dirty = true;
        let cur_ref = state.api_key_ref.trim();
        if cur_ref.is_empty() || cur_ref.starts_with("dpapi:") {
            state.api_key_ref =
                suggest_dpapi_key_ref(state.selected_provider.trim()).unwrap_or_default();
        }
    }
}

pub(super) fn render_key_slot_field(ui: &mut Ui, state: &mut SettingsPanelState) {
    if labeled_input_box(
        ui,
        "安全密钥槽位（系统自动隔离保管）",
        &mut state.api_key_ref,
        "自动生成独立加密槽位；本地免密端点可留空",
        false,
    ) {
        state.llm_form_dirty = true;
    }
}

pub(crate) fn labeled_input_box(
    ui: &mut Ui,
    label: &str,
    buf: &mut String,
    hint: &str,
    secret: bool,
) -> bool {
    let tp = active_palette();
    let mut changed = false;
    ui.vertical(|ui| {
        ui.label(RichText::new(label).size(12.0).color(tp.text_secondary));
        ui.add_space(3.0);
        let te_id = ui.make_persistent_id(("labeled_input_box", label));
        let focused = ui.memory(|m| m.has_focus(te_id));
        Frame::NONE
            .fill(tp.bg_input)
            .stroke(Stroke::new(
                if focused { 1.4_f32 } else { 1.0_f32 },
                if focused {
                    tp.accent_primary
                } else {
                    tp.border_glass
                },
            ))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(9, 6))
            .show(ui, |ui| {
                if ui
                    .add(
                        egui::TextEdit::singleline(buf)
                            .id(te_id)
                            .text_color(tp.text_primary)
                            .frame(false)
                            .password(secret)
                            .hint_text(hint)
                            .desired_width(f32::INFINITY),
                    )
                    .changed()
                {
                    changed = true;
                }
            });
    });
    changed
}

pub(crate) fn mini_badge(ui: &mut Ui, text: &str, color: Color32) {
    let tp = active_palette();
    crate::ui_kit::semantic_badge(ui, &tp, text, color);
}

pub(crate) fn mini_chip(ui: &mut Ui, label: &str, active: bool, accent: Color32) -> egui::Response {
    let tp = active_palette();
    crate::ui_kit::interactive_chip(ui, &tp, label, active, accent)
}

pub(super) fn summary_line(ui: &mut Ui, key: &str, val: &str, val_col: Color32) {
    let tp = active_palette();
    ui.horizontal(|ui| {
        ui.label(RichText::new(key).size(12.5).color(tp.text_muted));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(crate::ui_kit::bold_text(val, 12.5, val_col));
        });
    });
    ui.add_space(4.0);
}

pub(super) fn truncate_chars(s: &str, max_chars: usize) -> String {
    let clean = s.replace('\r', "");
    let mut out = String::new();
    for (i, ch) in clean.chars().enumerate() {
        if i >= max_chars {
            out.push_str("...");
            break;
        }
        out.push(ch);
    }
    out
}

// ═════════════════════════════════════════════════════════════════════════════
// 紧凑外观摘要条（52px 一行，取代旧版重复 8 主题大卡画廊，点击直达主题中心）
// ═════════════════════════════════════════════════════════════════════════════

pub(super) fn render_compact_theme_summary_bar(ui: &mut Ui, state: &mut SettingsPanelState, elapsed: f32) {
    let cur = active_theme();
    let tp = active_palette();
    let (font_scale, motion_mode) =
        crate::theme::with_active_theme_overrides(|ov| (ov.font_scale, ov.motion_mode));
    let swatches = [
        tp.surface_0,
        tp.accent_primary,
        tp.accent_secondary,
        tp.accent_warm,
    ];
    let slot = ui.painter().add(Shape::Noop);
    let inner = Frame::NONE
        .inner_margin(Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.set_min_height(32.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                // 4 枚主题色票圆珠
                for sw in swatches {
                    let (sr, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                    ui.painter().circle_filled(sr.center(), 6.0, sw);
                    ui.painter().circle_stroke(
                        sr.center(),
                        6.0,
                        Stroke::new(1.0_f32, palette::with_alpha(tp.text_primary, 130)),
                    );
                }
                ui.label(crate::ui_kit::bold_text(
                    format!("当前外观 · {}", cur.display_name()),
                    type_scale::CAPTION,
                    tp.text_primary,
                ));
                let meta = format!(
                    "字号 {:.0}% · 动效 {:?}",
                    font_scale * 100.0,
                    motion_mode
                );
                ui.label(
                    RichText::new(meta)
                        .size(crate::theme::scaled_px(type_scale::CAPTION))
                        .color(tp.text_muted),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if action_pill_button(
                        ui,
                        Some(IconKind::Sparkles),
                        "前往主题中心",
                        tp.accent_primary,
                        true,
                        elapsed,
                    )
                    .on_hover_text(
                        "在原生主题中心切换旗舰皮肤、实时试穿与五维混搭微调 (Ctrl+Shift+T)",
                    )
                    .clicked()
                    {
                        state.open_theme_center();
                    }
                });
            });
        });

    let rect = inner.response.rect;
    let fill = palette::mix_color(
        tp.bg_glass_strong,
        tp.accent_primary,
        if tp.is_light { 0.03 } else { 0.05 },
        if tp.is_light { 244 } else { 226 },
    );
    let mut st = crate::ui_kit::apply_embedded_relief(
        SdfSurfaceStyle::from_theme(
            &tp,
            None,
            Some(fill),
            Some(tp.accent_primary),
            Some(tp.accent_primary),
            false,
            None,
        ),
        &tp,
    );
    if crate::ion::active(&tp) {
        st.shape = crate::soul_gfx::ClipShape::Chamfer45 {
            corners: [9.0, 2.0, 9.0, 2.0],
        };
        st.ion_tactical_ticks = 0.80;
    }
    soul_gfx::paint_sdf_surface_into_slot(ui.painter(), slot, rect, &st);
}
