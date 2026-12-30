use crate::soul_gfx::{self, BlurSourceLayer, SdfSurfaceStyle, SurfaceRole};
use crate::theme::{
    active_motion_mode, active_palette, active_theme, bold_family_for, font_family_bold,
    font_family_serif, font_scale, palette, scaled_px, serif_family_for, type_scale, MotionMode,
    ThemeId, ThemePalette,
};
use crate::ui_motion;
use egui::epaint::{Mesh, Vertex, WHITE_UV};
use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Layout, Margin,
    Painter, Pos2, Rect, Response, RichText, Sense, Shape, Stroke, StrokeKind, Ui,
};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

// ═════════════════════════════════════════════════════════════════════════════
// 三阶排印原语（真 Bold / 展示 Serif / 等宽遥测 Mono · 严格对齐 6 档 Type Scale）
// ═════════════════════════════════════════════════════════════════════════════

/// 真 Bold 字重富文本（自动使用 `FontFamily::Name("Bold")`，自动响应 `font_scale`）。
#[allow(dead_code)]
#[inline]
pub fn bold_text(s: impl Into<String>, size: f32, color: Color32) -> RichText {
    RichText::new(s.into())
        .font(FontId::new(
            scaled_px(size.max(type_scale::MICRO)),
            font_family_bold(),
        ))
        .color(color)
}

/// Safe while a new renderer is still registering the application's fonts.
pub fn scoped_bold(ui: &Ui, text:impl Into<String>, size:f32, color:Color32)->RichText {
    RichText::new(text.into()).font(FontId::new(
        scaled_px(size.max(type_scale::MICRO)),bold_family_for(ui.ctx()),
    )).color(color)
}

/// 展示衬线标题富文本（自动使用 `FontFamily::Name("Serif")`，自动响应 `font_scale`）。
#[allow(dead_code)]
#[inline]
pub fn serif_heading(s: impl Into<String>, size: f32, color: Color32) -> RichText {
    RichText::new(s.into())
        .font(FontId::new(
            scaled_px(size.max(type_scale::SUBTITLE)),
            font_family_serif(),
        ))
        .color(color)
}

/// 等宽代码 / 遥测指标富文本（自动响应 `font_scale`）。
#[allow(dead_code)]
#[inline]
pub fn mono_meta(s: impl Into<String>, size: f32, color: Color32) -> RichText {
    RichText::new(s.into())
        .font(FontId::monospace(scaled_px(size.max(type_scale::MICRO))))
        .color(color)
}

/// 非代码的 tabular 元信息：比例字体 + 11.5px 硬地板，避免中文标签被误用等宽体。
#[allow(dead_code)]
pub fn tabular_meta(s: impl Into<String>, size: f32, color: Color32) -> RichText {
    RichText::new(s.into())
        .font(FontId::proportional(scaled_px(size.max(type_scale::MICRO))))
        .color(color)
}

// ═════════════════════════════════════════════════════════════════════════════
// v2.2 统一规范组件（Raycast 键帽 / Warp 对象化卡片 / 唯一徽章 / 唯一芯片 / 唯一页头）
// ═════════════════════════════════════════════════════════════════════════════

/// Raycast 硬件键帽（微渐变顶面 + 1px 迎光顶高光 + 2px 底部沉影 + 等宽键帽字，自适应字号缩放）。
pub fn kbd_chip(ui: &mut Ui, tp: &ThemePalette, keys: &str) {
    let s = font_scale();
    let font = FontId::monospace(scaled_px(type_scale::MICRO));
    let galley = ui
        .painter()
        .layout_no_wrap(keys.to_string(), font, tp.text_secondary);
    let w = (galley.size().x + 12.0 * s).max(22.0 * s).ceil();
    let h = (galley.size().y + 7.0).max(21.0 * s).ceil();
    let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let r_u8 = tp.badge_radius().min(5);
        let r = r_u8 as f32;
        let cr = CornerRadius::same(r_u8);

        // 底部 2px 物理沉影底座
        let base_shadow = rect.translate(vec2(0.0, 1.5));
        p.rect_filled(
            base_shadow,
            cr,
            if tp.is_light {
                palette::mix_color(tp.surface_3, tp.text_primary, 0.14, 210)
            } else {
                palette::with_alpha(tp.bg_deep, 235)
            },
        );

        // 键帽顶面竖向微渐变
        let top_c = if tp.is_light {
            tp.surface_4
        } else {
            tp.surface_3
        };
        let bot_c = if tp.is_light {
            tp.surface_2
        } else {
            tp.surface_1
        };
        p.add(build_rounded_vertical_gradient_shape(rect, r, top_c, bot_c));

        // 1px 外框与顶部 1px 迎光高光细丝
        p.rect_stroke(
            rect,
            cr,
            Stroke::new(1.0_f32, tp.hairline),
            StrokeKind::Inside,
        );
        if rect.width() > 10.0 {
            p.add(build_fading_hairline_shape(
                rect.left() + 3.0,
                rect.right() - 3.0,
                rect.top() + 1.0,
                1.0,
                palette::with_alpha(tp.specular_rim, if tp.is_light { 210 } else { 96 }),
            ));
        }

        let text_pos = pos2(
            rect.center().x - galley.size().x * 0.5,
            rect.center().y - galley.size().y * 0.5 - 0.5,
        );
        p.galley(text_pos, galley, tp.text_secondary);
    }
}

/// 在 `KineticMonolith` 主题四角绘制精密工业方括号 `[ ]` 装饰角标。
#[allow(dead_code)]
pub fn paint_chamfer_brackets(painter: &Painter, rect: Rect, color: Color32, arm: f32) {
    let a = arm.clamp(4.0, 14.0);
    let st = Stroke::new(1.25_f32, color);
    let inset = rect.shrink(1.5);
    // 左上
    painter.add(Shape::line(
        vec![
            pos2(inset.left(), inset.top() + a),
            inset.left_top(),
            pos2(inset.left() + a, inset.top()),
        ],
        st,
    ));
    // 右上
    painter.add(Shape::line(
        vec![
            pos2(inset.right() - a, inset.top()),
            inset.right_top(),
            pos2(inset.right(), inset.top() + a),
        ],
        st,
    ));
    // 右下
    painter.add(Shape::line(
        vec![
            pos2(inset.right(), inset.bottom() - a),
            inset.right_bottom(),
            pos2(inset.right() - a, inset.bottom()),
        ],
        st,
    ));
    // 左下
    painter.add(Shape::line(
        vec![
            pos2(inset.left() + a, inset.bottom()),
            inset.left_bottom(),
            pos2(inset.left(), inset.bottom() - a),
        ],
        st,
    ));
}

/// 在 `ObsidianPrism` (01 玄曜棱镜) 非 10px 斜切的对角微角（左上与右下 `3px` 角）绘制极克制 7px 精密 L 形角标，
/// 严格避让右上与左下 10px 45° 斜切边，绝不压边穿帮。
pub fn paint_obsidian_micro_brackets(painter: &Painter, rect: Rect, color: Color32, arm: f32) {
    if rect.width() < 20.0 || rect.height() < 16.0 {
        return;
    }
    let a = arm
        .clamp(4.0, 12.0)
        .min(rect.width() * 0.25)
        .min(rect.height() * 0.35);
    let st = Stroke::new(1.2_f32, color);
    let inset = rect.shrink(1.5);
    // 左上微角 L 形角标（3px 微切对角）
    painter.add(Shape::line(
        vec![
            pos2(inset.left(), inset.top() + a),
            inset.left_top(),
            pos2(inset.left() + a, inset.top()),
        ],
        st,
    ));
    // 右下微角 L 形角标（3px 微切对角）
    painter.add(Shape::line(
        vec![
            pos2(inset.right(), inset.bottom() - a),
            inset.right_bottom(),
            pos2(inset.right() - a, inset.bottom()),
        ],
        st,
    ));
}

/// 七曜主题控件语义角色（驱动 `paint_themed_control_surface` 自动切换七曜专属轮廓骨相）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlRole {
    Standard,
    PrimaryCta,
    NavItem,
    SubtleTab,
    DangerCta,
}

/// 统一主题控件绘制原语：
/// - 导航/子页签（`NavItem` / `SubtleTab`）全主题统一采用 HORIZON「无框轻底雾 + 底部 2px 内嵌光刃 + 柔和外溢光晕」，彻底消除“框中框”；
/// - 按钮与交互表面严格读取单一开关 `tp.use_chamfer` 决定 45° 切角或圆角/液璃轮廓，圆角/液璃模式下零切角。
#[allow(clippy::too_many_arguments)]
pub fn paint_themed_control_surface(
    painter: &Painter,
    rect: Rect,
    tp: &ThemePalette,
    role: ControlRole,
    accent: Color32,
    active: bool,
    hovered: bool,
    radius_override: Option<f32>,
) {
    for sh in build_themed_control_surface_shapes(
        rect,
        tp,
        role,
        accent,
        active,
        hovered,
        radius_override,
    ) {
        painter.add(sh);
    }
}

/// 次世代 ION 星潮全站通用液态光学胶囊（带 L1 背景模糊折射、3 通道 Cauchy 色散缘、弯月高光与点击冲击波）。
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_ion_liquid_pill(
    painter: &Painter,
    rect: Rect,
    tp: &ThemePalette,
    accent: Color32,
    active: bool,
    hovered: bool,
    pressed: bool,
    radius_override: Option<f32>,
) -> Color32 {
    let inset = if pressed && active_motion_mode() == MotionMode::Full {
        0.9
    } else {
        0.0
    };
    let draw_r = rect.shrink(inset);
    if draw_r.width() < 2.0 || draw_r.height() < 2.0 {
        return tp.text_primary;
    }
    let radius = radius_override.unwrap_or_else(|| (draw_r.height() * 0.42).min(12.0));
    let focus_solid = crate::ion::is_focus_solid_canvas(crate::theme::active_ion_window_mode());
    let off_or_lite = crate::theme::is_low_power_lite_mode()
        || active_motion_mode() == MotionMode::Off
        || focus_solid;
    let hov_k = if hovered { 1.0_f32 } else { 0.0 };
    let ylw = crate::ion::ION_TACTICAL_YELLOW;
    let ylw_ink = crate::ion::ION_TACTICAL_INK;
    let chamfer_sz = (draw_r.height() * 0.28).clamp(5.0, 9.5);
    let corner_micro = (chamfer_sz * 0.26).clamp(1.2, 2.5);
    let fill_base = if active {
        if hovered { Color32::from_rgb(0xFF, 0xEC, 0x4A) } else { ylw }
    } else if hovered {
        palette::mix_color(tp.bg_elevated, accent, 0.24, if focus_solid { 255 } else { 222 })
    } else {
        palette::mix_color(Color32::from_rgb(0x07, 0x15, 0x29), accent, 0.07, if focus_solid { 255 } else { 206 })
    };
    let hover_pos = painter.ctx().input(|i| i.pointer.hover_pos());
    let mut style = SdfSurfaceStyle::from_theme(
        tp,
        Some(radius),
        Some(fill_base),
        Some(if active { ylw } else { accent }),
        None,
        true,
        hover_pos,
    );
    style.shape = soul_gfx::ClipShape::Chamfer45 {
        corners: [chamfer_sz, corner_micro, chamfer_sz, corner_micro],
    };
    style.border_width = if active { 1.15 } else if hovered { 1.25 } else { 0.95 };
    style.border_color = if active {
        ylw
    } else {
        palette::with_alpha(accent, if hovered { 228 } else { 132 })
    };
    style.border_color_alt = if active {
        palette::with_alpha(Color32::WHITE, 210)
    } else {
        palette::with_alpha(tp.accent_secondary, if hovered { 224 } else { 122 })
    };
    style.dual_rail_glow = if off_or_lite {
        0.0
    } else if active {
        0.30
    } else {
        0.16 + 0.28 * hov_k
    };
    style.shadow_blur = if off_or_lite {
        0.0
    } else if active {
        10.0
    } else {
        6.0 + 4.0 * hov_k
    };
    style.shadow_offset = vec2(0.0, if active { 2.5 } else { 2.0 });
    style.shadow_color = palette::with_alpha(
        if active { ylw } else { tp.bg_deep },
        if active { 46 } else { 98 },
    );
    if !off_or_lite {
        style = style.with_inner_l1_glass(tp, if active { 0.42 } else { 0.92 });
        style.caustic_gain = if active { 0.55 } else { 0.78 + 0.22 * hov_k };
        style.ion_tactical_ticks = if !active && (hovered || (draw_r.width() >= 96.0 && draw_r.height() >= 28.0)) {
            0.84
        } else {
            0.0
        };
        style.glass_gloss = 0.88;
        style.top_border_boost = 1.0;
    }
    soul_gfx::paint_sdf_surface(painter, draw_r, &style);
    if !off_or_lite && draw_r.width() > 22.0 {
        let pad_l = chamfer_sz + 2.0;
        let pad_r = corner_micro + 2.0;
        painter.line_segment(
            [
                pos2(draw_r.left() + pad_l, draw_r.top() + 1.0),
                pos2(draw_r.right() - pad_r, draw_r.top() + 1.0),
            ],
            Stroke::new(
                1.0_f32,
                palette::with_alpha(Color32::WHITE, if active || hovered { 196 } else { 116 }),
            ),
        );
    }
    if active {
        ylw_ink
    } else {
        tp.text_primary
    }
}

#[allow(clippy::too_many_arguments)]
fn build_themed_control_surface_shapes(
    rect: Rect,
    tp: &ThemePalette,
    role: ControlRole,
    accent: Color32,
    active: bool,
    hovered: bool,
    radius_override: Option<f32>,
) -> Vec<Shape> {
    if rect.width() < 2.0 || rect.height() < 2.0 {
        return Vec::new();
    }
    let mut shapes = Vec::with_capacity(6);
    let cta_col = if role == ControlRole::DangerCta {
        tp.semantic_err
    } else {
        accent
    };
    let is_nav = matches!(role, ControlRole::NavItem | ControlRole::SubtleTab);
    let is_cta = matches!(role, ControlRole::PrimaryCta | ControlRole::DangerCta);

    if crate::ion::active(tp) {
        let focus_solid = crate::ion::is_focus_solid_canvas(crate::theme::active_ion_window_mode());
        let off_or_lite = crate::theme::is_low_power_lite_mode()
            || active_motion_mode() == MotionMode::Off
            || focus_solid;
        if !active && !hovered && is_nav {
            let y = rect.bottom() - 1.0;
            shapes.push(Shape::line_segment(
                [
                    pos2(rect.left() + rect.width() * 0.28, y),
                    pos2(rect.right() - rect.width() * 0.28, y),
                ],
                Stroke::new(1.0_f32, palette::with_alpha(tp.specular_rim, 44)),
            ));
            return shapes;
        }
        let rad = radius_override.unwrap_or_else(|| (rect.height() * 0.46).min(16.0));
        let alpha = if active {
            228
        } else if hovered {
            204
        } else {
            168
        };
        let tint = if active {
            0.24
        } else if hovered {
            0.14
        } else {
            0.06
        };
        let base = palette::mix_color(tp.bg_elevated, cta_col, tint, alpha);
        let mut st = SdfSurfaceStyle::from_theme(
            tp,
            Some(rad),
            Some(base),
            Some(cta_col),
            None,
            true,
            None,
        );
        st.shape = soul_gfx::ClipShape::RoundedRect { radius: rad };
        st.border_width = if active || hovered { 1.15 } else { 0.88 };
        st.border_color = palette::with_alpha(cta_col, if active { 220 } else if hovered { 180 } else { 88 });
        st.border_color_alt = palette::with_alpha(tp.accent_secondary, if active || hovered { 186 } else { 84 });
        st.dual_rail_glow = if off_or_lite { 0.0 } else if active { 0.28 } else if hovered { 0.18 } else { 0.08 };
        if !off_or_lite {
            st = st.with_inner_l1_glass(tp, 0.82);
            st.caustic_gain = if active { 0.86 } else { 0.64 };
            st.ion_tactical_ticks = if rect.width() >= 96.0 && rect.height() >= 28.0 { 0.56 } else { 0.0 };
        }
        shapes.extend(soul_gfx::build_sdf_surface_shapes(rect, &st));
        if is_nav && active {
            let size = vec2((rect.width() * 0.36).clamp(14., 42.), 2.2);
            let b = Rect::from_center_size(pos2(rect.center().x, rect.bottom() - 1.5), size);
            shapes.push(Shape::rect_filled(b, CornerRadius::same(2), cta_col));
            shapes.push(Shape::circle_filled(pos2(rect.center().x, rect.bottom() - 1.5), 2.8, Color32::WHITE));
        }
        return shapes;
    }

    // ── A. 导航 / 子页签统一 HORIZON 光学语言：无框轻底雾 + 底部 2px 内嵌光刃 + 柔和外溢光晕（ST-LG-3 / LG-002） ──
    if is_nav {
        if !active && !hovered {
            return shapes;
        }
        let fog_fill = if active {
            if tp.is_light {
                palette::mix_color(tp.surface_1, cta_col, 0.09, 150)
            } else {
                palette::mix_color(tp.bg_elevated, cta_col, 0.14, 148)
            }
        } else if tp.is_light {
            palette::mix_color(tp.surface_2, cta_col, 0.05, 112)
        } else {
            palette::mix_color(tp.surface_2, cta_col, 0.07, 96)
        };

        // 形状严格服从单一开关 tp.use_chamfer，且零外描边（杜绝“框中框”）
        if tp.use_chamfer {
            let cut = (rect.height() * 0.24).clamp(3.0, 6.0);
            let corners = if tp.id == ThemeId::AstrolabeLattice {
                [cut, cut, cut, cut]
            } else {
                [1.5, cut, 1.5, cut]
            };
            let mut st = SdfSurfaceStyle::from_theme(
                tp,
                None,
                Some(fog_fill),
                Some(cta_col),
                None,
                false,
                None,
            );
            st.shape = soul_gfx::ClipShape::Chamfer45 { corners };
            st.fill_top = fog_fill;
            st.fill_bottom = fog_fill;
            st.border_width = 0.0;
            st.border_color = Color32::TRANSPARENT;
            st.border_color_alt = Color32::TRANSPARENT;
            st.double_border_inset = 0.0;
            st.shadow_blur = 0.0;
            st.shadow_color = Color32::TRANSPARENT;
            st.shimmer_strength = 0.0;
            st.refraction_strength = 0.0;
            st.blur_layer = soul_gfx::BlurSourceLayer::None;
            shapes.extend(soul_gfx::build_sdf_surface_shapes(rect, &st));
        } else {
            let is_editorial = matches!(
                tp.id,
                ThemeId::NeoCeladonEditorial | ThemeId::SunlitConservatory
            );
            let default_r = if is_editorial {
                if tp.id == ThemeId::NeoCeladonEditorial {
                    4.0_f32
                } else {
                    6.0_f32
                }
            } else {
                (rect.height() * 0.36).clamp(6.0, 11.0)
            };
            let r = radius_override
                .unwrap_or(default_r)
                .clamp(0.0, rect.height() * 0.5);
            shapes.push(Shape::rect_filled(
                rect,
                CornerRadius::same(r.round() as u8),
                fog_fill,
            ));
        }

        let blade_cr = if tp.use_chamfer {
            CornerRadius::ZERO
        } else {
            CornerRadius::same(1)
        };

        if active {
            let corner_inset = rect.height().min(20.0);
            let max_w = (rect.width() - corner_inset).max(12.0);
            let bar_w = if role == ControlRole::NavItem {
                (rect.width() * 0.46).clamp(14.0, max_w)
            } else {
                (rect.width() * 0.42).clamp(12.0, max_w)
            };
            // 1) 底部 1.5px 居中细光刃（严格内收于胶囊圆角内，彻底移除 5px 梯形外溢光晕）
            let blade_rect = Rect::from_center_size(
                pos2(rect.center().x, rect.bottom() - 1.5),
                vec2(bar_w, 1.5),
            );
            shapes.push(Shape::rect_filled(
                blade_rect,
                blade_cr,
                palette::with_alpha(cta_col, 236),
            ));
            // 2) 居中极细镜面高光芯（完全落于 1.5px 光刃内部，零压脚）
            if bar_w >= 16.0 {
                let core_rect = Rect::from_center_size(
                    pos2(rect.center().x, rect.bottom() - 1.5),
                    vec2((bar_w * 0.46).max(8.0), 0.75),
                );
                shapes.push(Shape::rect_filled(
                    core_rect,
                    blade_cr,
                    palette::mix_color(
                        cta_col,
                        tp.specular_rim,
                        0.55,
                        if tp.is_light { 155 } else { 205 },
                    ),
                ));
            }
        } else {
            // 悬停预热微光刃
            let hov_w = (rect.width() * 0.36).clamp(10.0, (rect.width() - 12.0).max(10.0));
            let hov_bar = Rect::from_center_size(
                pos2(rect.center().x, rect.bottom() - 1.5),
                vec2(hov_w, 1.2),
            );
            shapes.push(Shape::rect_filled(
                hov_bar,
                blade_cr,
                palette::with_alpha(cta_col, 138),
            ));
        }
        return shapes;
    }

    // ── B. 按钮与常规交互表面：严格以 `tp.use_chamfer` 为唯一几何真相源（ST-LG-2 / LG-001） ──
    if tp.use_chamfer {
        if tp.id == ThemeId::AstrolabeLattice {
            let cut = radius_override
                .filter(|&v| v > 0.5 && v <= 6.5)
                .unwrap_or(6.0)
                .min(rect.height() * 0.34);
            let fill = if is_cta {
                palette::mix_color(
                    tp.bg_elevated,
                    cta_col,
                    if hovered { 0.24 } else { 0.17 },
                    232,
                )
            } else {
                let tint = if active {
                    0.14
                } else if hovered {
                    0.08
                } else {
                    0.02
                };
                palette::mix_color(tp.bg_glass_strong, cta_col, tint, 214)
            };
            let stroke_col = if is_cta || active {
                palette::mix_color(
                    tp.accent_primary,
                    cta_col,
                    0.45,
                    if hovered { 232 } else { 196 },
                )
            } else if hovered {
                palette::with_alpha(tp.accent_primary, 168)
            } else {
                palette::with_alpha(tp.accent_primary, 112)
            };
            let mut st = SdfSurfaceStyle::from_theme(
                tp,
                None,
                Some(fill),
                Some(cta_col),
                if is_cta { Some(cta_col) } else { None },
                is_cta || active,
                None,
            );
            st.shape = soul_gfx::ClipShape::Chamfer45 {
                corners: [cut, cut, cut, cut],
            };
            st.border_width = 0.8;
            st.border_color = stroke_col;
            st.double_border_inset = 0.0;
            st.shadow_blur = 0.0;
            st.shadow_color = Color32::TRANSPARENT;
            st.refraction_strength = 0.0;
            st.blur_layer = soul_gfx::BlurSourceLayer::None;
            shapes.extend(soul_gfx::build_sdf_surface_shapes(rect, &st));
        } else {
            let cut = if is_cta {
                (rect.height() * 0.30).clamp(4.5, 9.0)
            } else {
                (rect.height() * 0.24).clamp(3.5, 7.0)
            };
            let fill = if is_cta {
                let tint = if hovered { 0.30 } else { 0.22 };
                palette::mix_color(tp.bg_elevated, cta_col, tint, 238)
            } else {
                let tint = if active {
                    0.15
                } else if hovered {
                    0.09
                } else {
                    0.0
                };
                palette::mix_color(tp.bg_glass_strong, cta_col, tint, 224)
            };
            let left_bar = if is_cta {
                Some(cta_col)
            } else if active {
                Some(palette::with_alpha(cta_col, 210))
            } else {
                None
            };
            let mut st = SdfSurfaceStyle::from_theme(
                tp,
                None,
                Some(fill),
                Some(cta_col),
                left_bar,
                is_cta || hovered,
                None,
            );
            st.shape = soul_gfx::ClipShape::Chamfer45 {
                corners: [2.0, cut, 2.0, cut],
            };
            st.left_bar_width = if is_cta {
                4.0
            } else if active {
                2.5
            } else {
                0.0
            };
            st.border_width = if is_cta { 1.15 } else { 1.0 };
            st.border_color = if is_cta {
                palette::with_alpha(cta_col, if hovered { 244 } else { 205 })
            } else if active || hovered {
                palette::with_alpha(cta_col, if active { 196 } else { 165 })
            } else {
                tp.hairline
            };
            st.shadow_blur = 0.0;
            st.shadow_color = Color32::TRANSPARENT;
            st.refraction_strength = 0.0;
            st.blur_layer = soul_gfx::BlurSourceLayer::None;
            if is_cta && hovered {
                st.dual_rail_glow = 0.28;
            }
            shapes.extend(soul_gfx::build_sdf_surface_shapes(rect, &st));
        }
    } else if matches!(
        tp.id,
        ThemeId::NeoCeladonEditorial | ThemeId::SunlitConservatory
    ) {
        // 03 天青宋韵 & 08 白昼温室：4px/6px 宣纸细墨方钮
        let max_r = if tp.id == ThemeId::NeoCeladonEditorial {
            4.0_f32
        } else {
            6.0_f32
        };
        let r = radius_override
            .map(|v| v.clamp(0.0, max_r))
            .unwrap_or(max_r);
        let cr = CornerRadius::same(r.round() as u8);
        let fill = if is_cta {
            let tint = if hovered { 0.17 } else { 0.12 };
            palette::mix_color(tp.surface_1, cta_col, tint, 248)
        } else if active {
            palette::mix_color(tp.surface_1, cta_col, 0.10, 246)
        } else if hovered {
            palette::mix_color(tp.surface_2, cta_col, 0.06, 244)
        } else {
            palette::with_alpha(tp.surface_1, 242)
        };
        let border_w = if is_cta {
            0.9_f32
        } else if hovered || active {
            0.8_f32
        } else {
            0.7_f32
        };
        let border_col = if is_cta {
            palette::with_alpha(cta_col, if hovered { 220 } else { 176 })
        } else if active || hovered {
            palette::mix_color(tp.hairline, cta_col, if active { 0.72 } else { 0.48 }, 210)
        } else {
            tp.hairline
        };
        shapes.push(Shape::rect_filled(rect, cr, fill));
        shapes.push(Shape::rect_stroke(
            rect,
            cr,
            Stroke::new(border_w, border_col),
            StrokeKind::Inside,
        ));
        if is_cta && rect.height() >= 14.0 {
            let bar_r = Rect::from_min_max(
                pos2(rect.left() + 1.0, rect.top() + 3.5),
                pos2(rect.left() + 3.4, rect.bottom() - 3.5),
            );
            shapes.push(Shape::rect_filled(bar_r, CornerRadius::same(1), cta_col));
        }
    } else {
        // 全部圆角 / 液璃模式（零切角）：精致圆角渐变磨砂按钮 + 1px 发丝边 + 顶棱微高光
        let default_r = if tp.floating_island_chrome {
            (rect.height() * 0.5).min(14.0)
        } else {
            (rect.height() * 0.40).min(10.0)
        };
        let r = radius_override
            .unwrap_or(default_r)
            .clamp(0.0, rect.height() * 0.5);
        let cr = CornerRadius::same(r.round() as u8);

        if is_cta && hovered {
            shapes.push(Shape::rect_filled(
                rect.expand(1.2),
                CornerRadius::same((r.round() as u8).saturating_add(1)),
                palette::with_alpha(cta_col, 24),
            ));
        }

        let fill = if is_cta {
            let tint = if hovered { 0.26 } else { 0.18 };
            palette::mix_color(
                tp.bg_elevated,
                cta_col,
                tint,
                if tp.is_light { 244 } else { 224 },
            )
        } else {
            let tint = if active {
                0.14
            } else if hovered {
                0.09
            } else {
                0.02
            };
            palette::mix_color(
                tp.bg_glass_strong,
                cta_col,
                tint,
                if tp.is_light { 236 } else { 202 },
            )
        };

        let [_, _, _, fa] = fill.to_srgba_unmultiplied();
        let top_c = palette::shift_rgb(fill, 5, 6, 9, fa);
        let bot_c = palette::shift_rgb(fill, -2, -2, -1, fa);
        shapes.push(build_rounded_vertical_gradient_shape(rect, r, top_c, bot_c));

        let border_col = if is_cta {
            palette::with_alpha(cta_col, if hovered { 222 } else { 172 })
        } else if active {
            palette::with_alpha(cta_col, if hovered { 205 } else { 176 })
        } else if hovered {
            palette::mix_color(tp.border_glass, cta_col, 0.52, 168)
        } else {
            palette::with_alpha(tp.border_glass, 148)
        };
        shapes.push(Shape::rect_stroke(
            rect,
            cr,
            Stroke::new(1.0_f32, border_col),
            StrokeKind::Inside,
        ));

        if rect.width() > 22.0 && (is_cta || active || hovered) {
            let inset = (r * 0.65).clamp(5.0, rect.width() * 0.24);
            let rim_a = if is_cta {
                if hovered {
                    82
                } else {
                    58
                }
            } else if active {
                68
            } else {
                36
            };
            shapes.push(build_fading_hairline_shape(
                rect.left() + inset,
                rect.right() - inset,
                rect.top() + 1.0,
                1.0,
                palette::mix_color(tp.specular_rim, cta_col, 0.28, rim_a),
            ));
        }
    }

    shapes
}

/// Warp 对象化内容卡片（全仓唯一规范卡片原语，底层统一贯通 `soul_gfx` Single-Pass 万能 SDF 着色器）：
/// - 随当前七曜 `ThemeSpec` 自动呈现非对称 45° 斜切角、20px 液态真毛玻璃折射、0.5px 宣纸乌丝栏、
///   香槟金内缩双框、奶油纸卡或暖烟玻璃，以及左侧 3px 抗锯齿语义色柱与主题微仪轨角标；
/// - 无头测试 / 非 GL 环境优雅回退至 `soul_gfx::fallback_cpu` 高精多边形 Mesh。
#[allow(dead_code)]
pub fn block_card(
    ui: &mut Ui,
    tp: &ThemePalette,
    accent: Option<Color32>,
    add_contents: impl FnOnce(&mut Ui),
) {
    // TideArc 蓝图纸面扁平模式（仅在未显式指定七大表面材质工艺时启用；
    // 一旦用户在五维深度工坊选定具体材质工艺，立即穿透走完整 SDF + 工艺微饰管线）。
    if crate::theme::is_tide_arc_shell()
        && crate::theme::active_surface_style_override().is_none()
        && !crate::ion::active(tp)
    {
        let tokens = crate::tide_r2::ArcBlueprintTokens::from_palette(
            tp,
            tp.id == ThemeId::TideLetterR2,
        );
        let bg_slot = ui.painter().add(Shape::Noop);
        let inner = Frame::NONE
            .inner_margin(Margin::symmetric(14, 12))
            .show(ui, add_contents);
        let rect = inner.response.rect;
        let mut shapes = Vec::with_capacity(4);
        shapes.push(Shape::rect_filled(
            rect,
            CornerRadius::ZERO,
            palette::with_alpha(tokens.surface_clean, if tokens.is_light { 244 } else { 232 }),
        ));
        shapes.push(Shape::line_segment(
            [rect.left_top(), rect.right_top()],
            Stroke::new(1.0_f32, palette::with_alpha(tokens.hairline_muted, 170)),
        ));
        shapes.push(Shape::line_segment(
            [rect.left_bottom(), rect.right_bottom()],
            Stroke::new(0.65_f32, palette::with_alpha(tokens.hairline_muted, 88)),
        ));
        if let Some(acc) = accent {
            shapes.push(Shape::rect_filled(
                Rect::from_min_size(rect.left_top(), vec2(16.0, 2.5)),
                CornerRadius::ZERO,
                acc,
            ));
        }
        ui.painter().set(bg_slot, Shape::Vec(shapes));
        return;
    }

    let bg_slot = ui.painter().add(Shape::Noop);
    let inner = Frame::NONE
        .inner_margin(Margin::same(14))
        .show(ui, add_contents);
    let rect = inner.response.rect;
    let accent_col = accent.unwrap_or(tp.accent_primary);
    let hover_pos = ui
        .ctx()
        .input(|i| i.pointer.hover_pos())
        .filter(|&m| rect.expand(56.0).contains(m));
    let left_bar = accent.map(|c| palette::with_alpha(c, if tp.is_light { 196 } else { 216 }));
    let (eff_surface, mut style) = crate::theme::with_active_theme_overrides(|ov| {
        (
            crate::theme::effective_surface_style(tp, ov),
            SdfSurfaceStyle::from_theme_with_overrides(
                tp, ov, None, None, accent, left_bar, true, hover_pos,
            ),
        )
    });
    if crate::ion::active(tp) {
        // ION 星潮次世代液态光学卡片：受控 L1 折射模糊 + 焦散色散棱镜缘 + 边缘微露珠 + 四角光学微角标
        style.left_bar_color = left_bar.unwrap_or_else(|| {
            palette::with_alpha(tp.accent_primary, if tp.is_light { 112 } else { 156 })
        });
        style.left_bar_width = 2.2;
        style.shape = soul_gfx::ClipShape::RoundedRect { radius: 18. };
        let hov_card = hover_pos.is_some_and(|m| rect.contains(m));
        style.border_color = palette::with_alpha(
            tp.accent_primary,
            if hov_card { 218 } else { 142 },
        );
        style.border_color_alt = palette::with_alpha(
            tp.accent_secondary,
            if hov_card { 202 } else { 126 },
        );
        style.border_width = if hov_card { 1.15 } else { 0.95 };
        if !crate::theme::is_low_power_lite_mode()
            && !crate::ion::is_focus_solid_canvas(crate::theme::active_ion_window_mode())
            && active_motion_mode() != MotionMode::Off
        {
            style = style.with_inner_l1_glass(tp, 0.92);
            style.caustic_gain = if hov_card { 0.94 } else { 0.78 };
            style.ion_tactical_ticks = 0.78;
            style.dual_rail_glow = if hov_card { 0.34 } else { 0.14 };
            style.glass_gloss = 0.88;
            style.top_border_boost = 0.95;
            style.shadow_blur = if hov_card { 16.0 } else { 10.0 };
        } else {
            style = apply_embedded_relief(style, tp);
            style.border_color = palette::with_alpha(tp.hairline, 110);
            style.dual_rail_glow = 0.0;
        }
    } else if !tp.is_light && !tp.use_chamfer && hover_pos.is_none_or(|m| !rect.contains(m)) {
        style.border_color = palette::with_alpha(tp.hairline, 70);
        style.border_width = style.border_width.min(0.85);
    }
    if !crate::ion::active(tp) {
        style = apply_embedded_relief(style, tp);
    }
    let mut reticle_expand = 0.0_f32;
    if eff_surface == crate::theme::SurfaceStyleOverride::TacticalHud
        && !crate::theme::is_low_power_lite_mode()
    {
        let motion_mode = active_motion_mode();
        let is_hovered = hover_pos.is_some_and(|m| rect.contains(m));
        let card_id = inner.response.id;
        let (snap_val, _) = ui_motion::spring_value(
            ui.ctx(),
            card_id.with("endfield_hud_snap"),
            if is_hovered { 1.0 } else { 0.0 },
            0.0,
            ui_motion::SpringConfig::INSTRUMENT_SNAP,
            motion_mode,
        );
        reticle_expand = snap_val * 2.4;

        let prev_hov_id = card_id.with("endfield_hud_prev_hov");
        let was_hovered = ui
            .ctx()
            .data(|d| d.get_temp::<bool>(prev_hov_id).unwrap_or(false));
        if is_hovered != was_hovered {
            ui.ctx().data_mut(|d| d.insert_temp(prev_hov_id, is_hovered));
        }
        let sweep_id = card_id.with("endfield_hud_sweep");
        if is_hovered && !was_hovered && motion_mode == MotionMode::Full {
            ui.ctx().data_mut(|d| {
                d.insert_temp(
                    sweep_id,
                    ui_motion::SpringState::new_with_channel(
                        0.0,
                        1.0,
                        ui_motion::SpringConfig::SCANLINE_SWEEP,
                        ui_motion::MotionChannel::OpacityOrColor,
                    ),
                );
            });
        }
        let (sweep_val, sweep_active) = ui_motion::spring_value(
            ui.ctx(),
            sweep_id,
            1.0,
            1.0,
            ui_motion::SpringConfig::SCANLINE_SWEEP,
            motion_mode,
        );
        if sweep_active {
            style = style.with_sweep_progress(sweep_val);
        }
    }
    soul_gfx::paint_sdf_surface_into_slot(ui.painter(), bg_slot, rect, &style);
    if style.blur_layer != BlurSourceLayer::None {
        paint_fresnel_top_edge(ui.painter(), rect, tp.card_radius, tp);
    }
    let elapsed = ui.ctx().input(|i| i.time as f32);
    soul_gfx::stage_widgets::paint_surface_style_craft_overlay_with_expand(
        ui.painter(),
        rect,
        tp,
        eff_surface,
        elapsed,
        reticle_expand,
    );
    // ST-LG-2 / LG-001: 卡片角标/斜切装饰严格读取 tp.use_chamfer，圆角/液璃模式下零切角、零 `- //` 装饰
    if tp.use_chamfer && tp.id == ThemeId::ObsidianPrism {
        paint_obsidian_micro_brackets(
            ui.painter(),
            rect,
            palette::with_alpha(accent_col, 172),
            7.0,
        );
    } else if accent.is_some()
        && rect.width() >= 180.0
        && rect.height() >= 46.0
        && crate::theme::active_surface_style_override().is_none()
        && tp.id != ThemeId::IonTide
        // 终末地工业遥测仅挂在顶层大容器（>= 420x140），小卡片减负不再刷满刻度。
        && (tp.id != ThemeId::EndfieldIndustrial
            || (rect.width() >= 420.0 && rect.height() >= 140.0))
        && (tp.use_chamfer || !matches!(tp.id, ThemeId::P3rReload | ThemeId::ObsidianPrism))
    {
        soul_gfx::stage_widgets::paint_card_theme_ornament(ui.painter(), rect, tp, elapsed);
    }
}

/// JOUSKA 蓝图分区标题原语（`| 标题 / 副标` + 1px 底线；Classic 模式自动平滑融合）。
pub fn section_header(
    ui: &mut Ui,
    tp: &ThemePalette,
    code: &str,
    title: &str,
    subtitle: &str,
    accent: Color32,
) {
    let tokens = crate::tide_r2::ArcBlueprintTokens::from_palette(
        tp,
        tp.id == ThemeId::TideLetterR2,
    );
    let is_arc = crate::theme::is_tide_arc_shell();
    let reveal_id = ui.make_persistent_id(("jouska_section_hdr", code, title));
    let focus_solid = crate::ion::is_focus_solid_canvas(crate::theme::active_ion_window_mode());
    let motion = active_motion_mode();
    let reveal_seq = if is_arc && motion == MotionMode::Full && !focus_solid && !crate::theme::is_low_power_lite_mode() {
        1
    } else {
        0
    };
    if reveal_seq == 0 {
        ui_motion::oneshot_reset_instant(ui.ctx(), reveal_id, 0);
    }
    let reveal_p = ui_motion::oneshot_progress(ui.ctx(), reveal_id, reveal_seq, ui_motion::ION_SCENE_SEC);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 7.0;
        let (bar_r, _) = ui.allocate_exact_size(vec2(3.0, 15.0), Sense::hover());
        ui.painter().rect_filled(bar_r, CornerRadius::ZERO, accent);
        if !code.is_empty() {
            ui.label(
                RichText::new(code)
                    .font(FontId::monospace(scaled_px(type_scale::CAPTION)))
                    .color(if is_arc { tokens.steel_decor } else { tp.text_muted }),
            );
        }
        ui.label(
            RichText::new(title)
                .font(FontId::new(
                    scaled_px(type_scale::BODY),
                    bold_family_for(ui.ctx()),
                ))
                .color(if is_arc {
                    tokens.ink_primary
                } else {
                    tp.text_primary
                }),
        );
        if !subtitle.is_empty() {
            ui.label(
                RichText::new("/")
                    .size(scaled_px(type_scale::CAPTION))
                    .color(if is_arc { tokens.steel_decor } else { tp.hairline }),
            );
            ui.label(
                RichText::new(subtitle)
                    .size(scaled_px(type_scale::CAPTION))
                    .color(if is_arc { tokens.ink_secondary } else { tp.text_secondary }),
            );
        }
    });
    if is_arc {
        let w = ui.available_width().max(80.0);
        let (line_r, _) = ui.allocate_exact_size(vec2(w, 4.0), Sense::hover());
        let span = (line_r.width() * (0.25 + 0.75 * reveal_p)).min(line_r.width());
        ui.painter().line_segment(
            [pos2(line_r.left(), line_r.center().y), pos2(line_r.left() + span, line_r.center().y)],
            Stroke::new(0.8_f32, palette::with_alpha(tokens.hairline_muted, 145)),
        );
    }
}

/// ION 120ms 按压微缩视觉矩形（`0.982x` 居中缩放，仅缩绘制矩形绝不改动布局，静息 0Hz；`Reduced/Off/Focus` 返回原矩形）。
#[inline]
fn visual_press_scale_factor(press_t: f32, mode: MotionMode, focus_solid: bool) -> f32 {
    if mode == MotionMode::Full && !focus_solid {
        1.0 - 0.018 * press_t.clamp(0.0, 1.0)
    } else {
        1.0
    }
}

fn visual_press_rect(ctx: &egui::Context, id: egui::Id, rect: Rect, pressed: bool) -> Rect {
    let mode = active_motion_mode();
    let focus_solid = crate::ion::is_focus_solid_canvas(crate::theme::active_ion_window_mode());
    let eff_mode = if focus_solid { MotionMode::Off } else { mode };
    let (p_val, _) = ui_motion::spring_value(
        ctx,
        id.with("ion_press_scale"),
        if pressed { 1.0 } else { 0.0 },
        0.0,
        ui_motion::SpringConfig::MICRO_HOVER,
        eff_mode,
    );
    let scale = visual_press_scale_factor(p_val, mode, focus_solid);
    if (scale - 1.0).abs() < 0.0005 {
        return rect;
    }
    Rect::from_center_size(rect.center(), rect.size() * scale)
}

/// ION 按钮/芯片悬停光标追随微光（`Full` 且非 Focus 启用，`Reduced` 保持纯底色明度回应，`Off/Focus` 静默）。
fn paint_cursor_gleam(
    painter: &Painter,
    rect: Rect,
    accent: Color32,
    hover_pos: Option<Pos2>,
    hov_t: f32,
    is_light: bool,
) {
    if active_motion_mode() != MotionMode::Full
        || crate::ion::is_focus_solid_canvas(crate::theme::active_ion_window_mode())
        || hov_t <= 0.02
    {
        return;
    }
    let Some(cursor) = hover_pos.filter(|m| rect.contains(*m)) else {
        return;
    };
    let clipped = painter.with_clip_rect(rect);
    let gleam_r = rect.width().max(rect.height()).clamp(28.0, 96.0) * 0.65;
    let alpha = ((if is_light { 16.0 } else { 24.0 }) * hov_t).round() as u8;
    paint_radial_glow(&clipped, cursor, gleam_r, accent, alpha);
    let edge_half = (rect.width() * 0.28).clamp(14.0, 44.0);
    let x0 = (cursor.x - edge_half).max(rect.left() + 3.0);
    let x1 = (cursor.x + edge_half).min(rect.right() - 3.0);
    if x1 - x0 > 6.0 {
        paint_fading_hairline(
            &clipped,
            x0,
            x1,
            rect.top() + 0.8,
            1.0,
            palette::with_alpha(accent, (92.0 * hov_t) as u8),
        );
    }
}

/// 玻璃主题统一激活外层 L1 舞台奶油模糊与柔和菲涅耳高光（严守 ST-LG-1 折射 `<= 0.06`、Focus 0 模糊纯实底、低功耗纯白 0 模糊与纸面主题无模糊）。
pub(crate) fn apply_l1_glass_if_enabled(
    mut style: SdfSurfaceStyle,
    tp: &ThemePalette,
    min_blur_mix: f32,
) -> SdfSurfaceStyle {
    if crate::theme::is_low_power_lite_mode()
        || crate::ion::is_focus_solid_canvas(crate::theme::active_ion_window_mode())
        || active_motion_mode() == MotionMode::Off
    {
        style.surface_role = SurfaceRole::Solid;
        style.blur_layer = BlurSourceLayer::None;
        style.blur_mix = 0.0;
        style.refraction_strength = 0.0;
        style.shadow_blur = 0.0;
        return style;
    }
    let eff = crate::theme::active_effective_surface_style(tp);
    let glass_surface = matches!(
        eff,
        crate::theme::SurfaceStyleOverride::Glass
            | crate::theme::SurfaceStyleOverride::LiquidGlass
            | crate::theme::SurfaceStyleOverride::DoubleRim
            | crate::theme::SurfaceStyleOverride::Chamfer
    );
    if !glass_surface {
        return style;
    }
    style = style.with_outer_l1_glass(tp);
    if style.blur_layer == BlurSourceLayer::None {
        return style;
    }
    style.surface_role = SurfaceRole::FloatingChrome;
    style.blur_layer = BlurSourceLayer::L1StageBackdrop;
    style.blur_mix = style.blur_mix.max(min_blur_mix.clamp(0.0, 0.56));
    style.refraction_strength = style.refraction_strength.clamp(0.0, 0.06);
    style.glass_gloss = style.glass_gloss.max(0.82);
    style.top_border_boost = style.top_border_boost.max(0.90);
    style.shimmer_strength = style.shimmer_strength.max(0.28);
    style
}

/// Playbook v4 `LG-002` 光学纠偏：嵌套业务卡强制走 `SurfaceRole::EmbeddedRelief`（关闭二次 L1 模糊与大外影，
/// 保持暗底 `alpha >= 204` / 亮底 `>= 236` 高对比磨砂浮雕面 + 接触影 `<= 3.5px`，消除双层模糊发糊与滚动切影）。
pub(crate) fn apply_embedded_relief(
    mut style: SdfSurfaceStyle,
    tp: &ThemePalette,
) -> SdfSurfaceStyle {
    style.surface_role = SurfaceRole::EmbeddedRelief;
    style.blur_layer = BlurSourceLayer::None;
    style.blur_mix = 0.0;
    style.refraction_strength = 0.0;
    style.ion_frost = 0.0;
    style.shadow_blur = style.shadow_blur.min(3.5);
    style.shadow_offset = vec2(0.0, 1.0);
    let has_glass = tp.glass_refraction > 0.005
        && !crate::theme::is_low_power_lite_mode()
        && !crate::ion::is_focus_solid_canvas(crate::theme::active_ion_window_mode());
    style.glass_gloss = if has_glass { 0.35 } else { 0.0 };
    style.top_border_boost = if has_glass { 0.65 } else { 0.0 };
    let min_alpha = if tp.is_light { 236 } else { 204 };
    for c in [&mut style.fill_top, &mut style.fill_bottom] {
        if c.a() > 0 && c.a() < min_alpha {
            *c = Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), min_alpha);
        }
    }
    style
}

/// 去盒化三件套 #1：渐隐标题轨（`01` 等宽编号 + 标题 + 副标 + 向右渐隐 1px 细线，对标 `xingshu/ui/qq.html:112-115`）。
#[allow(dead_code)]
pub fn fading_section_header(
    ui: &mut Ui,
    tp: &ThemePalette,
    code: &str,
    title: &str,
    sub: &str,
) {
    if crate::theme::is_tide_arc_shell() {
        section_header(ui, tp, code, title, sub, tp.accent_primary);
        return;
    }
    let cap_px = scaled_px(type_scale::CAPTION);
    let title_px = scaled_px(13.5);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        if !code.is_empty() {
            ui.label(
                RichText::new(code)
                    .font(FontId::monospace(cap_px))
                    .color(tp.text_muted),
            );
        }
        ui.label(
            RichText::new(title)
                .font(FontId::new(title_px, bold_family_for(ui.ctx())))
                .color(tp.text_primary),
        );
        if !sub.is_empty() {
            ui.label(
                RichText::new(sub)
                    .size(cap_px)
                    .color(tp.text_secondary),
            );
        }
        let rem_w = ui.available_width();
        if rem_w >= 28.0 {
            let (line_r, _) = ui.allocate_exact_size(vec2(rem_w, 16.0), Sense::hover());
            let y = line_r.center().y;
            let mut mesh = Mesh::default();
            let c_left = palette::with_alpha(tp.hairline, if tp.is_light { 165 } else { 135 });
            let c_right = Color32::TRANSPARENT;
            mesh.vertices.push(Vertex { pos: pos2(line_r.left(), y - 0.5), uv: WHITE_UV, color: c_left });
            mesh.vertices.push(Vertex { pos: pos2(line_r.right(), y - 0.5), uv: WHITE_UV, color: c_right });
            mesh.vertices.push(Vertex { pos: pos2(line_r.right(), y + 0.5), uv: WHITE_UV, color: c_right });
            mesh.vertices.push(Vertex { pos: pos2(line_r.left(), y + 0.5), uv: WHITE_UV, color: c_left });
            mesh.add_triangle(0, 1, 2);
            mesh.add_triangle(0, 2, 3);
            ui.painter().add(Shape::mesh(mesh));
        }
    });
}

/// 去盒化三件套 #2：通体状态轨（单条通透底带 + `alpha 10%` 淡竖线切分 + 等宽数字，消灭 KPI 卡片套娃）。
#[allow(dead_code)]
pub fn unified_status_rail(
    ui: &mut Ui,
    tp: &ThemePalette,
    items: &[(&str, &str, &str, Color32)],
) {
    if items.is_empty() {
        return;
    }
    if crate::theme::is_tide_arc_shell() {
        let mapped: Vec<(&str, &str, &str, Option<Color32>)> = items
            .iter()
            .map(|&(label, value, sub, accent)| (label, value, sub, Some(accent)))
            .collect();
        blueprint_kpi_strip(ui, tp, &mapped);
        return;
    }
    let avail_w = ui.available_width().max(240.0);
    let cols = if avail_w >= 540.0 {
        items.len().min(6)
    } else {
        items.len().min(2)
    };
    let rows = (items.len() + cols - 1) / cols;
    let row_h = 54.0_f32;
    let total_h = row_h * rows as f32;
    let (rect, _) = ui.allocate_exact_size(vec2(avail_w, total_h), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let p = ui.painter();
    let cr = if tp.use_chamfer {
        CornerRadius::same(2)
    } else {
        CornerRadius::same(tp.chip_radius().max(6))
    };
    p.rect_filled(
        rect,
        cr,
        palette::with_alpha(tp.surface_1, if tp.is_light { 228 } else { 196 }),
    );
    p.rect_stroke(
        rect,
        cr,
        Stroke::new(0.8_f32, palette::with_alpha(tp.hairline, if tp.is_light { 130 } else { 88 })),
        StrokeKind::Inside,
    );
    let cell_w = rect.width() / cols as f32;
    let cap_px = scaled_px(type_scale::CAPTION);
    let val_px = scaled_px(15.5);
    for (idx, (label, value, sub, accent)) in items.iter().enumerate() {
        let col = idx % cols;
        let row = idx / cols;
        let cell = Rect::from_min_size(
            pos2(rect.left() + col as f32 * cell_w, rect.top() + row as f32 * row_h),
            vec2(cell_w, row_h),
        );
        if col > 0 {
            p.line_segment(
                [pos2(cell.left(), cell.top() + 10.0), pos2(cell.left(), cell.bottom() - 10.0)],
                Stroke::new(0.75_f32, palette::with_alpha(tp.hairline, 44)),
            );
        }
        if row > 0 {
            p.line_segment(
                [pos2(cell.left() + 8.0, cell.top()), pos2(cell.right() - 8.0, cell.top())],
                Stroke::new(0.75_f32, palette::with_alpha(tp.hairline, 44)),
            );
        }
        let dot_c = pos2(cell.left() + 13.0, cell.top() + 15.0);
        p.circle_filled(dot_c, 3.0, *accent);
        p.text(
            pos2(cell.left() + 21.0, cell.top() + 15.0),
            Align2::LEFT_CENTER,
            *label,
            FontId::proportional(cap_px),
            tp.text_muted,
        );
        p.text(
            pos2(cell.left() + 12.0, cell.top() + 36.0),
            Align2::LEFT_CENTER,
            *value,
            FontId::monospace(val_px),
            *accent,
        );
        if !sub.is_empty() && cell_w >= 148.0 {
            p.text(
                pos2(cell.right() - 10.0, cell.top() + 36.0),
                Align2::RIGHT_CENTER,
                *sub,
                FontId::proportional(cap_px),
                tp.text_secondary,
            );
        }
    }
}

/// ION `640ms` (`ION_RING_SEC`) 单次扩散星金完成涟漪（`#FFCC80`，半径 `1.0x → 1.85x`，alpha `0.65 → 0.0`；`t <= 0 || t >= 1` 静默 0Hz）。
pub fn paint_star_gold_ripple(painter: &Painter, center: Pos2, base_r: f32, t: f32) {
    const _: f32 = ui_motion::ION_RING_SEC;
    if t <= 0.001 || t >= 0.999 || base_r <= 1.0 {
        return;
    }
    let eased = ui_motion::cubic_ion_ease(t);
    let r = base_r * (1.0 + 0.85 * eased);
    let alpha = ((1.0 - eased) * 0.65 * 255.0).round().clamp(0.0, 255.0) as u8;
    if alpha == 0 {
        return;
    }
    let gold = Color32::from_rgba_unmultiplied(0xFF, 0xCC, 0x80, alpha);
    painter.circle_stroke(center, r, Stroke::new((1.8 * (1.0 - 0.5 * eased)).max(0.8), gold));
}

/// 1px 顶部柔和菲涅耳高光边（仅玻璃面激活时调用，提升暗底液璃通透立体感）。
pub(crate) fn paint_fresnel_top_edge(painter: &Painter, rect: Rect, radius: f32, tp: &ThemePalette) {
    let inset = radius.clamp(4.0, 14.0);
    let x0 = rect.left() + inset;
    let x1 = rect.right() - inset;
    if x1 - x0 < 12.0 {
        return;
    }
    let a = if tp.is_light { 74 } else { 48 };
    paint_fading_hairline(
        painter,
        x0,
        x1,
        rect.top() + 0.8,
        1.0,
        palette::with_alpha(tp.specular_rim, a),
    );
}

/// 左侧目录/记忆轨真 L1 玻璃底板样式（玻璃主题走 L1 奶油模糊+菲涅耳边；Focus/低功耗/纸面自动回退净底）。
pub(crate) fn l1_glass_rail_style(tp: &ThemePalette, hover_pos: Option<Pos2>) -> SdfSurfaceStyle {
    let fill = palette::with_alpha(
        tp.surface_0,
        if tp.is_light {
            224
        } else if crate::ion::active(tp) {
            158
        } else {
            196
        },
    );
    let mut style = crate::theme::with_active_theme_overrides(|ov| {
        SdfSurfaceStyle::from_theme_with_overrides(
            tp,
            ov,
            Some(6.0),
            Some(fill),
            None,
            None,
            false,
            hover_pos,
        )
    });
    style.border_color = palette::with_alpha(tp.hairline, if tp.is_light { 105 } else { 72 });
    style.border_width = 0.8;
    let mut s = apply_l1_glass_if_enabled(style, tp, 0.36);
    if crate::ion::active(tp)
        && s.blur_layer != soul_gfx::BlurSourceLayer::None
        && !crate::theme::is_low_power_lite_mode()
        && !crate::ion::is_focus_solid_canvas(crate::theme::active_ion_window_mode())
        && active_motion_mode() != MotionMode::Off
    {
        s.shape = soul_gfx::ClipShape::Chamfer45 { corners: [12.0, 2.5, 12.0, 2.5] };
        s.border_color = palette::with_alpha(tp.accent_primary, 152);
        s.border_color_alt = palette::with_alpha(tp.accent_secondary, 134);
        s.border_width = 1.05;
        s.dual_rail_glow = 0.20;
        s.caustic_gain = 0.88;
        s.ion_tactical_ticks = 0.88;
        s.refraction_strength = tp.glass_refraction.clamp(0.0, 0.06);
        s.blur_mix = s.blur_mix.max(0.42);
    }
    if s.surface_role == SurfaceRole::FloatingChrome {
        s.surface_role = SurfaceRole::OuterShell;
        s.shadow_blur = 0.0;
    }
    s
}

/// 145ms `SNAPPY_TAB` 竖向滑动光刃形状生成（写入预留 `ShapeIdx` 占位槽，轻底雾与 3px 光刃在文字下方丝滑追随；`Focus / Off` 0ms 瞬切，静息 0Hz）。
pub(crate) fn build_sliding_vertical_blade_shapes(
    ui: &Ui,
    id: egui::Id,
    target_rect: Rect,
    accent: Color32,
) -> Vec<Shape> {
    let mode = active_motion_mode();
    let focus_solid = crate::ion::is_focus_solid_canvas(crate::theme::active_ion_window_mode());
    let eff_mode = if focus_solid { MotionMode::Off } else { mode };
    let (y_val, _) = ui_motion::spring_value(
        ui.ctx(),
        id.with("blade_y"),
        target_rect.top(),
        target_rect.top(),
        ui_motion::SpringConfig::SNAPPY_TAB,
        eff_mode,
    );
    let (h_val, _) = ui_motion::spring_value(
        ui.ctx(),
        id.with("blade_h"),
        target_rect.height(),
        target_rect.height(),
        ui_motion::SpringConfig::SNAPPY_TAB,
        eff_mode,
    );
    let draw_h = h_val.max(12.0);
    let mist_rect = Rect::from_min_size(
        pos2(target_rect.left(), y_val),
        vec2(target_rect.width(), draw_h),
    );
    let tp_now = active_palette();
    if crate::ion::active(&tp_now) && eff_mode != MotionMode::Off {
        let ylw = crate::ion::ION_TACTICAL_YELLOW;
        let lag_dy = (target_rect.top() - y_val).abs();
        let neck_stretch = (lag_dy * 0.65).clamp(0.0, 56.0);
        let pts = soul_gfx::fallback_cpu::build_shape_perimeter_points(
            mist_rect,
            soul_gfx::ClipShape::Chamfer45 { corners: [7.0, 1.5, 7.0, 1.5] },
        );
        let mut shapes = vec![
            Shape::convex_polygon(
                pts,
                palette::with_alpha(accent, 34),
                Stroke::new(0.85_f32, palette::with_alpha(accent, 128)),
            ),
            Shape::rect_filled(
                Rect::from_min_size(
                    pos2(mist_rect.left(), mist_rect.top() + 3.0),
                    vec2(3.2, (draw_h - 6.0).max(8.0)),
                ),
                CornerRadius::same(1),
                ylw,
            ),
        ];
        // Smooth-Min 粘连拉伸水珠颈 + 分裂微珠（切换 Tab 瞬间拉伸，落地融回 0Hz）
        if neck_stretch > 2.0 {
            let dir = (target_rect.top() - y_val).signum();
            let mid_x = mist_rect.left() + 1.6;
            let anchor_y = y_val + draw_h * 0.5;
            let trail_y = anchor_y + dir * neck_stretch;
            shapes.push(Shape::line_segment(
                [pos2(mid_x, anchor_y), pos2(mid_x, trail_y)],
                Stroke::new(4.2_f32, palette::with_alpha(accent, 118)),
            ));
            shapes.push(Shape::circle_filled(
                pos2(mid_x, trail_y),
                (3.8 - (neck_stretch / 56.0) * 1.6).max(1.8),
                palette::with_alpha(ylw, 210),
            ));
            shapes.push(Shape::circle_filled(
                pos2(mid_x + 4.5, anchor_y + dir * neck_stretch * 0.55),
                2.0,
                palette::with_alpha(Color32::WHITE, 195),
            ));
        }
        return shapes;
    }
    vec![
        Shape::rect_filled(mist_rect, CornerRadius::same(4), palette::with_alpha(accent, 22)),
        Shape::rect_filled(
            Rect::from_min_size(
                pos2(mist_rect.left(), mist_rect.top() + 3.0),
                vec2(3.0, (draw_h - 6.0).max(8.0)),
            ),
            CornerRadius::same(1),
            accent,
        ),
    ]
}

/// JOUSKA 切角主操作按钮（TideArc 壳采用右斜切实心强调色 + 矢量菱形微标，Classic 壳走统一主题 CTA）。
pub fn primary_button(
    ui: &mut Ui,
    _tp: &ThemePalette,
    label: &str,
    accent: Color32,
) -> Response {
    if !crate::theme::is_tide_arc_shell() {
        return action_pill_button(ui, None, label, accent, true, 0.0);
    }
    let s = font_scale();
    let fsize = scaled_px(12.5);
    let font = FontId::new(fsize, bold_family_for(ui.ctx()));
    let fg = crate::theme::contrast_on(accent);
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, fg);
    let diamond_slot = 14.0;
    let w = (galley.size().x + diamond_slot + 24.0).ceil();
    let h = (galley.size().y + 11.0).max(28.0 * s).ceil();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let hov = ui_motion::animate_bool(
        ui.ctx(),
        resp.id.with("pbtn_hov"),
        resp.hovered(),
        ui_motion::ION_FEEDBACK_SEC,
    );
    let ring_id = resp.id.with("pbtn_ring");
    let seq_id = resp.id.with("pbtn_ring_seq");
    let mut ring_seq = ui.ctx().data(|d| d.get_temp::<u64>(seq_id).unwrap_or(0));
    if resp.clicked() {
        ring_seq = ring_seq.wrapping_add(1).max(1);
        ui.ctx().data_mut(|d| d.insert_temp(seq_id, ring_seq));
    }
    if resp.secondary_clicked()
        || ui.ctx().input(|i| i.key_pressed(egui::Key::Escape))
        || crate::theme::is_low_power_lite_mode()
        || crate::ion::is_focus_solid_canvas(crate::theme::active_ion_window_mode())
    {
        ui_motion::oneshot_reset_instant(ui.ctx(), ring_id, ring_seq);
    }
    let ring_t = ui_motion::oneshot_ring_progress(ui.ctx(), ring_id, ring_seq);
    let draw_rect = visual_press_rect(ui.ctx(), resp.id, rect, resp.is_pointer_button_down_on());
    if ui.is_rect_visible(rect) {
        if crate::ion::active(_tp) {
            let p = ui.painter();
            let fg_ion = paint_ion_liquid_pill(
                p,
                draw_rect,
                _tp,
                accent,
                true,
                resp.hovered(),
                resp.is_pointer_button_down_on(),
                None,
            );
            let total_content_w = diamond_slot + galley.size().x;
            let start_x = draw_rect.center().x - total_content_w * 0.5 - 1.5;
            let dc = pos2(start_x + 4.0, draw_rect.center().y);
            let dr = 3.6;
            p.add(Shape::convex_polygon(
                vec![
                    pos2(dc.x, dc.y - dr),
                    pos2(dc.x + dr, dc.y),
                    pos2(dc.x, dc.y + dr),
                    pos2(dc.x - dr, dc.y),
                ],
                Color32::from_rgb(0xFF, 0xE1, 0x00),
                Stroke::NONE,
            ));
            p.galley(
                pos2(start_x + diamond_slot, draw_rect.center().y - galley.size().y * 0.5),
                galley,
                fg_ion,
            );
            if ring_t > 0.001 && ring_t < 0.999 {
                paint_star_gold_ripple(p, draw_rect.center(), (draw_rect.height() * 0.52).max(9.0), ring_t);
            }
            if resp.has_focus() {
                paint_focus_ring(p, rect, (rect.height() * 0.46).min(16.0), _tp);
            }
            return resp;
        }
        let cut = (draw_rect.height() * 0.24).clamp(4.0, 7.0);
        let poly = vec![
            draw_rect.left_top(),
            draw_rect.right_top(),
            pos2(draw_rect.right() - cut, draw_rect.bottom()),
            draw_rect.left_bottom(),
        ];
        let bg = palette::mix_color(accent, fg, 0.12 * hov, 255);
        let p = ui.painter();
        p.add(Shape::convex_polygon(poly, bg, Stroke::NONE));
        let hover_pos = ui.ctx().input(|i| i.pointer.hover_pos());
        paint_cursor_gleam(p, draw_rect, fg, hover_pos, hov, _tp.is_light);
        let total_content_w = diamond_slot + galley.size().x;
        let start_x = draw_rect.center().x - total_content_w * 0.5 - 1.5;
        let dc = pos2(start_x + 4.0, draw_rect.center().y);
        let dr = 3.6;
        p.add(Shape::convex_polygon(
            vec![
                pos2(dc.x, dc.y - dr),
                pos2(dc.x + dr, dc.y),
                pos2(dc.x, dc.y + dr),
                pos2(dc.x - dr, dc.y),
            ],
            fg,
            Stroke::NONE,
        ));
        p.galley(
            pos2(start_x + diamond_slot, draw_rect.center().y - galley.size().y * 0.5),
            galley,
            fg,
        );
        if ring_t > 0.001 && ring_t < 0.999 {
            paint_star_gold_ripple(p, draw_rect.center(), (draw_rect.height() * 0.48).max(8.0), ring_t);
        }
        if resp.has_focus() {
            paint_focus_ring(p, rect, 2.0, _tp);
        }
    }
    resp
}

/// JOUSKA 01/02/03/04 编号等宽 KPI 横带（告别沉重灰圆角套娃框，严守 G-028 栅格纪律）。
pub fn blueprint_kpi_strip(
    ui: &mut Ui,
    tp: &ThemePalette,
    items: &[(&str, &str, &str, Option<Color32>)],
) {
    let strip_id = ui.make_persistent_id("jouska_blueprint_kpi_strip");
    if items.is_empty() {
        ui_motion::oneshot_reset_instant(ui.ctx(), strip_id, 0);
        return;
    }
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    items.len().hash(&mut hasher);
    for (lbl, val, _, _) in items {
        lbl.hash(&mut hasher);
        val.hash(&mut hasher);
    }
    let fp = hasher.finish();
    let fp_id = strip_id.with("fp");
    let seq_id = strip_id.with("seq");
    let (prev_fp, mut seq) = ui.ctx().data_mut(|d| {
        let prev = d.get_temp::<u64>(fp_id);
        let s = d.get_temp::<u64>(seq_id).unwrap_or(0);
        d.insert_temp(fp_id, fp);
        (prev, s)
    });
    if let Some(old_fp) = prev_fp {
        if old_fp != fp {
            seq = seq.wrapping_add(1).max(1);
            ui.ctx().data_mut(|d| d.insert_temp(seq_id, seq));
        }
    }
    if active_motion_mode() == MotionMode::Off
        || crate::theme::is_low_power_lite_mode()
        || crate::ion::is_focus_solid_canvas(crate::theme::active_ion_window_mode())
    {
        ui_motion::oneshot_reset_instant(ui.ctx(), strip_id, seq);
    }
    let reveal_p = ui_motion::oneshot_progress(ui.ctx(), strip_id, seq, ui_motion::ION_RECALL_SEC);

    let tokens = crate::tide_r2::ArcBlueprintTokens::from_palette(
        tp,
        tp.id == ThemeId::TideLetterR2,
    );
    let count = items.len();
    let total_w = ui.available_width().max(240.0);
    let col_w = total_w / count as f32;
    let h = 68.0;
    let (rect, _) = ui.allocate_exact_size(vec2(total_w, h), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::ZERO, tokens.surface_clean);
    p.line_segment(
        [rect.left_top(), rect.right_top()],
        Stroke::new(1.0_f32, palette::with_alpha(tokens.hairline_muted, 175)),
    );
    p.line_segment(
        [rect.left_bottom(), rect.right_bottom()],
        Stroke::new(0.75_f32, palette::with_alpha(tokens.hairline_muted, 120)),
    );
    for (idx, (label, value, sub, accent_opt)) in items.iter().enumerate() {
        let cell = Rect::from_min_size(pos2(rect.left() + idx as f32 * col_w, rect.top()), vec2(col_w, h));
        if idx > 0 {
            p.line_segment(
                [pos2(cell.left(), cell.top() + 10.0), pos2(cell.left(), cell.bottom() - 10.0)],
                Stroke::new(0.75_f32, palette::with_alpha(tokens.hairline_muted, 125)),
            );
        }
        let acc = accent_opt.unwrap_or(tokens.accent);
        p.rect_filled(
            Rect::from_min_size(cell.left_top(), vec2((14.0 * reveal_p).max(4.0), 2.5)),
            CornerRadius::ZERO,
            acc,
        );
        p.text(
            pos2(cell.left() + 12.0, cell.top() + 16.0),
            Align2::LEFT_CENTER,
            format!("{:02}  {label}", idx + 1),
            FontId::monospace(scaled_px(type_scale::CAPTION)),
            tokens.steel_decor,
        );
        p.text(
            pos2(cell.left() + 12.0, cell.top() + 38.0),
            Align2::LEFT_CENTER,
            *value,
            FontId::monospace(scaled_px(18.0)),
            tokens.ink_primary,
        );
        if !sub.is_empty() {
            p.text(
                pos2(cell.left() + 12.0, cell.bottom() - 11.0),
                Align2::LEFT_CENTER,
                *sub,
                FontId::proportional(scaled_px(type_scale::CAPTION)),
                tokens.ink_secondary,
            );
        }
    }
}

/// 硬件 8-bit GL Stencil 栈式异形裁切内容卡片：内部任意文本、图表、图片均受 45° 斜切或圆角 SDF 像素级裁切。
#[allow(dead_code)]
pub fn clipped_block_card<R>(
    ui: &mut Ui,
    rect: Rect,
    tp: &ThemePalette,
    accent: Option<Color32>,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> R {
    let hover_pos = ui
        .ctx()
        .input(|i| i.pointer.hover_pos())
        .filter(|&m| rect.expand(56.0).contains(m));
    let left_bar = accent.map(|c| palette::with_alpha(c, if tp.is_light { 196 } else { 216 }));
    let (eff_surface, style) = crate::theme::with_active_theme_overrides(|ov| {
        (
            crate::theme::effective_surface_style(tp, ov),
            SdfSurfaceStyle::from_theme_with_overrides(
                tp, ov, None, None, accent, left_bar, true, hover_pos,
            ),
        )
    });
    let ret = soul_gfx::with_sdf_clipped_surface(ui, rect, &style, Margin::same(14), add_contents);
    let elapsed = ui.ctx().input(|i| i.time as f32);
    soul_gfx::stage_widgets::paint_surface_style_craft_overlay(
        ui.painter(),
        rect,
        tp,
        eff_surface,
        elapsed,
    );
    ret
}

/// 唯一规范语义徽章（原子单控件绘制，避免 `horizontal_wrapped` 下被压成竖排文字条；八曜对比度与圆角自适应）。
#[allow(dead_code)]
pub fn semantic_badge(ui: &mut Ui, tp: &ThemePalette, label: &str, color: Color32) {
    let bg = palette::mix_color(
        tp.surface_1,
        color,
        if tp.is_light { 0.10 } else { 0.14 },
        if tp.is_light { 240 } else { 222 },
    );
    let border = palette::with_alpha(color, if tp.is_light { 136 } else { 122 });
    let cr = CornerRadius::same(tp.badge_radius());
    let fam = bold_family_for(ui.ctx());
    let font = FontId::new(scaled_px(type_scale::MICRO), fam);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, color);
    let size = vec2(
        (galley.size().x + 16.0).ceil(),
        (galley.size().y + 6.0).max(20.0).ceil(),
    );
    let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        p.rect_filled(rect, cr, bg);
        p.rect_stroke(rect, cr, Stroke::new(1.0_f32, border), StrokeKind::Inside);
        p.galley(
            pos2(rect.left() + 8.0, rect.center().y - galley.size().y * 0.5),
            galley,
            color,
        );
    }
    let _ = resp;
}

/// 唯一规范可交互筛选/切换芯片（统一悬停阻尼、字号缩放自适应与八曜高对比态）。
pub fn interactive_chip(
    ui: &mut Ui,
    tp: &ThemePalette,
    label: &str,
    active: bool,
    accent: Color32,
) -> Response {
    let s = font_scale();
    let fsize = scaled_px(type_scale::CAPTION);
    let font = if active {
        FontId::new(fsize, bold_family_for(ui.ctx()))
    } else {
        FontId::proportional(fsize)
    };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, Color32::PLACEHOLDER);
    let w = (galley.size().x + 18.0).ceil();
    let h = (galley.size().y + 10.0).max(24.0 * s).ceil();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let hov = ui_motion::animate_bool(
        ui.ctx(),
        resp.id.with("ichip_hov"),
        resp.hovered(),
        ui_motion::ION_FEEDBACK_SEC,
    );
    let component = crate::theme::active_ui_preset().style_for(tp.id.as_str());
    let act = ui_motion::animate_bool(ui.ctx(), resp.id.with("ichip_act"), active, f32::from(component.motion_ms) / 1000.0);
    let draw_rect = visual_press_rect(ui.ctx(), resp.id, rect, resp.is_pointer_button_down_on());

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        if crate::ion::active(tp) {
            let text_col = paint_ion_liquid_pill(
                p,
                draw_rect,
                tp,
                accent,
                active,
                resp.hovered(),
                resp.is_pointer_button_down_on(),
                Some((draw_rect.height() * 0.48).min(14.0)),
            );
            p.galley(
                pos2(
                    draw_rect.center().x - galley.size().x * 0.5,
                    draw_rect.center().y - galley.size().y * 0.5,
                ),
                galley,
                text_col,
            );
            if resp.has_focus() {
                paint_focus_ring(p, rect, (draw_rect.height() * 0.48).min(14.0), tp);
            }
            return resp;
        }
        let cr = CornerRadius::same(tp.chip_radius().min(component.radius as u8));
        let mix_t = (0.16 * act + 0.08 * hov).clamp(0.0, 0.28);
        let fill = palette::mix_color(
            tp.surface_2,
            accent,
            mix_t,
            if tp.is_light { 242 } else { 228 },
        );
        let stroke_col = palette::mix_color(
            tp.hairline,
            accent,
            (0.75 * act + 0.45 * hov).clamp(0.0, 1.0),
            if active { 210 } else { 150 },
        );
        p.rect_filled(draw_rect, cr, fill);
        let hover_pos = ui.ctx().input(|i| i.pointer.hover_pos());
        paint_cursor_gleam(p, draw_rect, accent, hover_pos, hov, tp.is_light);
        p.rect_stroke(
            draw_rect,
            cr,
            Stroke::new(1.0_f32, stroke_col),
            StrokeKind::Inside,
        );

        let text_col = if active {
            if tp.is_light {
                accent
            } else {
                tp.text_primary
            }
        } else {
            palette::mix_color(tp.text_secondary, tp.text_primary, hov * 0.7, 255)
        };
        p.galley(
            pos2(
                draw_rect.center().x - galley.size().x * 0.5,
                draw_rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            text_col,
        );
        if resp.has_focus() {
            paint_focus_ring(p, rect, tp.chip_radius() as f32, &tp);
        }
    }
    resp
}

/// 唯一规范工作台页头（优先挂载 16 枚精灵图集高清徽章，无头环境自动回退纯矢量图标；浅色系启用展示衬线标题）。
#[allow(dead_code)]
pub fn workspace_header(
    ui: &mut Ui,
    tp: &ThemePalette,
    icon: IconKind,
    title: &str,
    subtitle: &str,
    accent: Color32,
    elapsed: f32,
    actions: impl FnOnce(&mut Ui),
) {
    block_card(ui, tp, Some(accent), |ui| {
        ui.horizontal_wrapped(|ui| {
            let (ir, _) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::hover());
            let cr = CornerRadius::same(if tp.use_chamfer { 4 } else { 9 });
            ui.painter()
                .rect_filled(ir, cr, palette::mix_color(tp.surface_2, accent, 0.14, 232));
            ui.painter().rect_stroke(
                ir,
                cr,
                Stroke::new(1.0_f32, palette::with_alpha(accent, 130)),
                StrokeKind::Inside,
            );
            let painted_badge = icon.canonical_badge_id().is_some_and(|badge_id| {
                crate::ui_assets::paint_context_atlas_badge(
                    ui.ctx(),
                    ui.painter(),
                    ir.shrink(3.0),
                    badge_id,
                    4.0,
                    Color32::WHITE,
                )
            });
            if !painted_badge {
                paint_icon(ui.painter(), ir.center(), 16.0, icon, accent, elapsed);
            }

            ui.add_space(4.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                if tp.archetype().prefers_serif_headings() {
                    let fam = serif_family_for(ui.ctx());
                    ui.label(
                        RichText::new(title)
                            .font(FontId::new(type_scale::TITLE, fam))
                            .color(tp.text_primary),
                    );
                } else {
                    let fam = bold_family_for(ui.ctx());
                    ui.label(
                        RichText::new(title)
                            .font(FontId::new(type_scale::TITLE, fam))
                            .color(tp.text_primary),
                    );
                }
                if !subtitle.is_empty() {
                    ui.label(
                        RichText::new(subtitle)
                            .size(type_scale::CAPTION)
                            .color(tp.text_secondary),
                    );
                }
            });

            // horizontal_wrapped 内嵌 right_to_left 会破坏换行计算，改用 wrap 感知的分配区。
            ui.allocate_ui_with_layout(
                ui.available_size_before_wrap(),
                Layout::right_to_left(Align::Center),
                actions,
            );
        });
    });
}

/// A single 40px toolbar that combines a concise title, frameless tabs, and trailing actions.
pub fn compact_toolbar_header(
    ui: &mut Ui,
    tp: &ThemePalette,
    icon: IconKind,
    title: &str,
    tabs: &[(&str, bool, Color32)],
    accent: Color32,
    elapsed: f32,
    actions: impl FnOnce(&mut Ui),
) -> Option<usize> {
    let available = ui.available_width();
    if available <= 16.0 {
        drop(actions);
        return None;
    }
    let has_toolbar_space = available >= 320.0;
    let width = available;
    let (rect, _) = ui.allocate_exact_size(vec2(width, 40.0), Sense::hover());
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.shrink2(vec2(4.0, 1.0)))
            .layout(Layout::left_to_right(Align::Center)),
    );
    child.spacing_mut().item_spacing.x = 6.0;
    let (ir, _) = child.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
    paint_icon(child.painter(), ir.center(), 16.0, icon, accent, elapsed);
    child.label(bold_text(title, 15.5, tp.text_primary));
    child.add_space(4.0);
    let mut selected = None;
    let mut active_tab_rect = None;
    if has_toolbar_space && !tabs.is_empty() {
        child.painter().line_segment(
            [
                pos2(child.cursor().left(), rect.top() + 10.0),
                pos2(child.cursor().left(), rect.bottom() - 10.0),
            ],
            Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 130)),
        );
        child.add_space(2.0);
        for (idx, (label, active, tab_accent)) in tabs.iter().enumerate() {
            let tab_px = crate::theme::scaled_px(12.5);
            let font = if *active {
                FontId::new(tab_px, bold_family_for(child.ctx()))
            } else {
                FontId::proportional(tab_px)
            };
            let galley = child.painter().layout_no_wrap(
                (*label).to_owned(),
                font,
                if *active {
                    tp.text_primary
                } else {
                    tp.text_secondary
                },
            );
            let w = galley.size().x + 14.0;
            let (tab_rect, response) = child.allocate_exact_size(vec2(w, 30.0), Sense::click());
            if response.hovered() {
                child.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            if child.is_rect_visible(tab_rect) {
                if *active {
                    active_tab_rect = Some(tab_rect);
                    child.painter().rect_filled(
                        tab_rect.shrink2(vec2(1.0, 0.0)),
                        CornerRadius::same(5),
                        palette::with_alpha(*tab_accent, if tp.is_light { 22 } else { 28 }),
                    );
                }
                child.painter().galley(
                    pos2(
                        tab_rect.center().x - galley.size().x * 0.5,
                        tab_rect.center().y - galley.size().y * 0.5,
                    ),
                    galley,
                    if *active {
                        tp.text_primary
                    } else {
                        tp.text_secondary
                    },
                );
            }
            if response.on_hover_text(*label).clicked() {
                selected = Some(idx);
            }
            if idx + 1 < tabs.len() {
                child.add_space(1.0);
            }
        }
    }
    if has_toolbar_space {
        child.with_layout(Layout::right_to_left(Align::Center), actions);
    } else {
        drop(actions);
    }
    if let Some(target) = active_tab_rect {
        let motion = active_motion_mode();
        let id = egui::Id::new(("toolbar_light_blade", title));
        let mut springs = ui
            .ctx()
            .data(|d| d.get_temp::<(ui_motion::SpringState, ui_motion::SpringState)>(id));
        let (mut left, mut width) = springs.take().unwrap_or_else(|| {
            let mut l = ui_motion::SpringState::new(
                target.left() + 5.0,
                target.left() + 5.0,
                ui_motion::SpringConfig::SNAPPY_TAB,
            );
            let mut w = ui_motion::SpringState::new(
                (target.width() - 10.0).max(8.0),
                (target.width() - 10.0).max(8.0),
                ui_motion::SpringConfig::SNAPPY_TAB,
            );
            l.snap(target.left() + 5.0);
            w.snap((target.width() - 10.0).max(8.0));
            (l, w)
        });
        let goal_left = target.left() + 5.0;
        let goal_width = (target.width() - 10.0).max(8.0);
        let clock_id = id.with("clock");
        let now = std::time::Instant::now();
        let was_settled = left.settled && width.settled;
        left.set_target(goal_left);
        width.set_target(goal_width);
        let moving = if motion == MotionMode::Full {
            let dt = if was_settled {
                0.0
            } else {
                let wall_dt = ui
                    .ctx()
                    .data(|d| d.get_temp::<Option<std::time::Instant>>(clock_id).flatten())
                    .map(|last| now.saturating_duration_since(last).as_secs_f32())
                    .unwrap_or(0.0);
                if wall_dt >= 1.0e-4 {
                    wall_dt
                } else {
                    ui.input(|i| {
                        if i.unstable_dt.is_finite() && i.unstable_dt > 0.0 {
                            i.unstable_dt
                        } else {
                            i.stable_dt
                        }
                    })
                    .max(0.0)
                }
            };
            left.step_with_mode(dt, motion) | width.step_with_mode(dt, motion)
        } else {
            left.snap(goal_left);
            width.snap(goal_width);
            false
        };
        ui.ctx().data_mut(|d| {
            d.insert_temp(id, (left, width));
            if moving {
                d.insert_temp(clock_id, Some(now));
            } else {
                d.insert_temp(clock_id, Option::<std::time::Instant>::None);
            }
        });
        if moving {
            crate::frame_scheduler::request_repaint_after_if_visible(
                ui.ctx(),
                crate::frame_scheduler::TARGET_FRAME_PERIOD,
            );
        }
        let blade = Rect::from_min_size(
            pos2(left.value, target.bottom() - 2.0),
            vec2(width.value, 2.0),
        );
        child.painter().rect_filled(
            blade.expand(2.0),
            CornerRadius::same(2),
            palette::with_alpha(accent, 34),
        );
        child
            .painter()
            .rect_filled(blade, CornerRadius::same(1), accent);
    }
    if !tp.archetype().is_editorial_paper()
        && !crate::theme::is_low_power_lite_mode()
        && !crate::ion::is_focus_solid_canvas(crate::theme::active_ion_window_mode())
    {
        soul_gfx::aesthetics::paint_horizon_island_lightblade(
            ui.painter(),
            rect,
            accent,
            tp.accent_secondary,
            (tp.id == ThemeId::P3rReload).then_some(tp.decor_seal),
            elapsed,
            active_motion_mode(),
        );
    } else {
        ui.painter().line_segment(
            [rect.left_bottom(), rect.right_bottom()],
            Stroke::new(
                0.75_f32,
                palette::with_alpha(tp.hairline, if tp.is_light { 190 } else { 125 }),
            ),
        );
    }
    selected
}

/// 计算 Toast 末尾 140ms 滑出淡隐退场参数 `(exit_dx, exit_alpha)`（`Reduced` 纯 90ms 淡出零位移，`Off/Focus` 0ms 瞬切）。
#[inline]
fn toast_exit_anim(remaining_sec: f32, mode: MotionMode, focus_solid: bool) -> (f32, f32) {
    if focus_solid || mode == MotionMode::Off {
        return if remaining_sec <= 0.0 { (0.0, 0.0) } else { (0.0, 1.0) };
    }
    let window = if mode == MotionMode::Full { 0.14 } else { 0.09 };
    if remaining_sec >= window {
        return (0.0, 1.0);
    }
    let t = (1.0 - (remaining_sec.max(0.0) / window)).clamp(0.0, 1.0);
    let ease = t * t;
    let dx = if mode == MotionMode::Full { 22.0 * ease } else { 0.0 };
    (dx, (1.0 - ease).clamp(0.0, 1.0))
}

/// Draw a non-blocking notification above the content without changing panel layout.
pub fn render_floating_toast_layer(ctx: &egui::Context, message: &str, ok: bool) {
    render_floating_toast_layer_timed(ctx, message, ok, 1.0);
}

/// 带剩余时长感知的真 L1 液态玻璃悬浮 Toast（含入场弹簧 + 末尾 140ms 滑出淡隐退场）。
pub fn render_floating_toast_layer_timed(
    ctx: &egui::Context,
    message: &str,
    ok: bool,
    remaining_sec: f32,
) {
    let tp = active_palette();
    let accent = if ok { tp.semantic_ok } else { tp.semantic_err };
    let motion = active_motion_mode();
    let focus_solid = crate::ion::is_focus_solid_canvas(crate::theme::active_ion_window_mode());
    let eff_motion = if focus_solid { MotionMode::Off } else { motion };
    let id = egui::Id::new("global_floating_toast_motion");
    let mut state = ctx.data(|d| d.get_temp::<(String, ui_motion::SpringState)>(id));
    let mut slide = match state.take() {
        Some((old, spring)) if old == message => spring,
        _ => {
            let mut spring =
                ui_motion::SpringState::new(28.0, 0.0, ui_motion::SpringConfig::SNAPPY_TAB);
            if !ok {
                // 错误通知走 < 60ms 抢占旁路，零滑入延迟立即呈现
                spring.snap(0.0);
            } else {
                spring.snap(28.0);
            }
            spring
        }
    };
    let clock_id = id.with("clock");
    let now = std::time::Instant::now();
    let was_settled = slide.settled;
    slide.set_target(0.0);
    let error_preempt = !ok && remaining_sec > ui_motion::ION_ERROR_PREEMPT_SEC;
    let moving = if eff_motion == MotionMode::Full && !error_preempt {
        let dt = if was_settled {
            0.0
        } else {
            let wall_dt = ctx
                .data(|d| d.get_temp::<Option<std::time::Instant>>(clock_id).flatten())
                .map(|last| now.saturating_duration_since(last).as_secs_f32())
                .unwrap_or(0.0);
            if wall_dt >= 1.0e-4 {
                wall_dt
            } else {
                ctx.input(|i| {
                    if i.unstable_dt.is_finite() && i.unstable_dt > 0.0 {
                        i.unstable_dt
                    } else {
                        i.stable_dt
                    }
                })
                .max(0.0)
            }
        };
        slide.step_with_mode(dt, eff_motion)
    } else {
        slide.snap(0.0);
        if !ok || remaining_sec <= 0.0 {
            ui_motion::oneshot_reset_instant(ctx, id.with("toast_preempt"), 1);
        }
        false
    };
    ctx.data_mut(|d| {
        d.insert_temp(id, (message.to_string(), slide));
        if moving {
            d.insert_temp(clock_id, Some(now));
        } else {
            d.insert_temp(clock_id, Option::<std::time::Instant>::None);
        }
    });
    let (exit_dx, exit_alpha) = toast_exit_anim(remaining_sec, motion, focus_solid);
    if moving || (exit_alpha < 0.999 && exit_alpha > 0.001) {
        crate::frame_scheduler::request_repaint_after_if_visible(
            ctx,
            crate::frame_scheduler::TARGET_FRAME_PERIOD,
        );
    }
    let dx = (if eff_motion == MotionMode::Full {
        slide.value
    } else {
        0.0
    }) + exit_dx;
    let enter_alpha = (1.0 - slide.value / 28.0).clamp(0.0, 1.0);
    let alpha = (enter_alpha * exit_alpha).clamp(0.0, 1.0);
    if alpha <= 0.01 {
        return;
    }
    egui::Area::new(egui::Id::new("global_floating_toast"))
        .order(egui::Order::Foreground)
        .anchor(egui::Align2::RIGHT_BOTTOM, vec2(-16.0 + dx, -42.0))
        .interactable(false)
        .show(ctx, |ui| {
            ui.set_opacity(alpha);
            let bg_slot = ui.painter().add(Shape::Noop);
            let inner = Frame::NONE
                .inner_margin(Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_max_width(420.0);
                    ui.horizontal(|ui| {
                        let (ir, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                        paint_icon(
                            ui.painter(),
                            ir.center(),
                            13.0,
                            if ok { IconKind::Check } else { IconKind::Warn },
                            accent,
                            0.0,
                        );
                        ui.label(bold_text(message, type_scale::CAPTION, tp.text_primary));
                    });
                });
            let rect = inner.response.rect;
            let fill = palette::mix_color(
                tp.surface_2,
                accent,
                0.12,
                if tp.is_light { 232 } else { 208 },
            );
            let mut style = crate::theme::with_active_theme_overrides(|ov| {
                SdfSurfaceStyle::from_theme_with_overrides(
                    &tp,
                    ov,
                    Some(10.0),
                    Some(fill),
                    Some(accent),
                    Some(palette::with_alpha(accent, 220)),
                    true,
                    None,
                )
            });
            style.border_color = palette::with_alpha(accent, if tp.is_light { 165 } else { 150 });
            style = apply_l1_glass_if_enabled(style, &tp, 0.40);
            soul_gfx::paint_sdf_surface_into_slot(ui.painter(), bg_slot, rect, &style);
            if style.blur_layer != BlurSourceLayer::None {
                paint_fresnel_top_edge(ui.painter(), rect, 10.0, &tp);
            }
        });
}

/// 全量纯矢量图标枚举（零 Emoji / 零生僻 Unicode，永不出现 Windows 豆腐块 `□`）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IconKind {
    BrandOrb,
    Galaxy,
    Butterfly,
    VitalPulse,
    SearchEcho,
    InkLedger,
    PluginCube,
    DualCoreShield,
    FederationMesh,
    RefreshSync,
    Sparkles,
    Check,
    Warn,
    Error,
    Play,
    Close,
    ChevronRight,
    Lock,
    Layers,
    Whale,
    ArkShield,
    EyeDejaVu,
    CommitteeGroup,
    MoonGlass,
    CeladonLeaf,
    VoiceWave,
    FloatingPet,
}

impl IconKind {
    pub const ALL: [Self; 27] = [
        Self::BrandOrb,
        Self::Galaxy,
        Self::Butterfly,
        Self::VitalPulse,
        Self::SearchEcho,
        Self::InkLedger,
        Self::PluginCube,
        Self::DualCoreShield,
        Self::FederationMesh,
        Self::RefreshSync,
        Self::Sparkles,
        Self::Check,
        Self::Warn,
        Self::Error,
        Self::Play,
        Self::Close,
        Self::ChevronRight,
        Self::Lock,
        Self::Layers,
        Self::Whale,
        Self::ArkShield,
        Self::EyeDejaVu,
        Self::CommitteeGroup,
        Self::MoonGlass,
        Self::CeladonLeaf,
        Self::VoiceWave,
        Self::FloatingPet,
    ];

    /// 映射至 `assets/v22/atlas-badges-*.png` 中 16 枚标准徽章 ID，确保全站 16 枚徽章 100% 盘活。
    pub fn canonical_badge_id(self) -> Option<&'static str> {
        match self {
            Self::BrandOrb | Self::Butterfly => Some("whale_core"),
            Self::Whale => Some("deep_whale_song"),
            Self::MoonGlass => Some("astral_study"),
            Self::CeladonLeaf => Some("ru_celadon"),
            Self::Layers => Some("kinetic_monolith"),
            Self::Galaxy => Some("compass_astrolabe"),
            Self::Sparkles => Some("inspiration_spark"),
            Self::FederationMesh => Some("agent_fleet"),
            Self::EyeDejaVu => Some("crescent_wave_moon"),
            Self::SearchEcho => Some("echo_constellation"),
            Self::InkLedger => Some("cinnabar_seal_hun"),
            Self::CommitteeGroup => Some("obsidian_inkstone"),
            Self::VitalPulse => Some("jade_pendant"),
            Self::PluginCube => Some("ink_brush_quill"),
            Self::ArkShield | Self::DualCoreShield | Self::Lock => Some("security_shield"),
            Self::VoiceWave | Self::FloatingPet => Some("lantern_warmth"),
            Self::RefreshSync
            | Self::Check
            | Self::Warn
            | Self::Error
            | Self::Play
            | Self::Close
            | Self::ChevronRight => None,
        }
    }
}

/// Wave 9 P1-21：零依赖纯 Rust 静态净化 SVG 图标矢量绘制器。
/// 支持 `<svg viewBox>` 坐标映射与 `<circle>` / `<ellipse>` / `<rect>` / `<line>` / `<polyline>` / `<polygon>` / `<path>`
/// (`M/m/L/l/H/h/V/v/C/c/Q/q/Z/z`) 原语，严格尊重 `currentColor` 与显式颜色，返回是否成功绘制至少一个图元。
pub fn paint_sanitized_svg_icon(
    painter: &Painter,
    center: Pos2,
    size: f32,
    svg_xml: &str,
    color: Color32,
) -> bool {
    if !size.is_finite() || size <= 1.0 || svg_xml.trim().is_empty() {
        return false;
    }

    let mut vb = (0.0_f32, 0.0_f32, 24.0_f32, 24.0_f32);
    let mut root_fill: Option<Option<Color32>> = None;
    let mut root_stroke: Option<Option<Color32>> = None;
    let mut root_stroke_w: f32 = 2.0;

    let mut drawn_shapes = 0usize;
    let mut tags_processed = 0usize;
    let bytes = svg_xml.as_bytes();
    let mut idx = 0usize;

    let mut scale = size / 24.0;
    let mut origin = pos2(center.x - size * 0.5, center.y - size * 0.5);

    let recompute_transform = |vb_in: (f32, f32, f32, f32)| -> (f32, Pos2) {
        let vw = vb_in.2.abs().max(1e-3);
        let vh = vb_in.3.abs().max(1e-3);
        let s = (size / vw).min(size / vh);
        let draw_w = vw * s;
        let draw_h = vh * s;
        let ox = center.x - draw_w * 0.5 - vb_in.0 * s;
        let oy = center.y - draw_h * 0.5 - vb_in.1 * s;
        (s, pos2(ox, oy))
    };

    while idx < bytes.len() && tags_processed < 256 {
        let Some(open_rel) = svg_xml[idx..].find('<') else {
            break;
        };
        let open_pos = idx + open_rel;
        let Some(close_rel) = svg_xml[open_pos..].find('>') else {
            break;
        };
        let close_pos = open_pos + close_rel;
        let tag_raw = svg_xml[open_pos + 1..close_pos].trim();
        idx = close_pos + 1;
        if tag_raw.is_empty()
            || tag_raw.starts_with('/')
            || tag_raw.starts_with('!')
            || tag_raw.starts_with('?')
        {
            continue;
        }
        tags_processed += 1;

        let tag_body = tag_raw.trim_end_matches('/').trim();
        let tag_name_end = tag_body
            .find(|c: char| c.is_ascii_whitespace())
            .unwrap_or(tag_body.len());
        let tag_name = tag_body[..tag_name_end].to_ascii_lowercase();
        let attrs = &tag_body[tag_name_end..];

        if tag_name == "svg" {
            if let Some(vb_str) = svg_parse_attr(attrs, "viewBox") {
                let nums = svg_parse_numbers(vb_str);
                if nums.len() >= 4 && nums[2] > 0.0 && nums[3] > 0.0 {
                    vb = (nums[0], nums[1], nums[2], nums[3]);
                }
            } else {
                let w = svg_parse_attr(attrs, "width").and_then(svg_parse_first_f32);
                let h = svg_parse_attr(attrs, "height").and_then(svg_parse_first_f32);
                if let (Some(wv), Some(hv)) = (w, h) {
                    if wv > 0.0 && hv > 0.0 {
                        vb = (0.0, 0.0, wv, hv);
                    }
                }
            }
            let (s, o) = recompute_transform(vb);
            scale = s;
            origin = o;
            if let Some(f) = svg_parse_attr(attrs, "fill") {
                root_fill = svg_parse_color(f, color);
            }
            if let Some(st) = svg_parse_attr(attrs, "stroke") {
                root_stroke = svg_parse_color(st, color);
            }
            if let Some(sw) = svg_parse_attr(attrs, "stroke-width").and_then(svg_parse_first_f32) {
                if sw.is_finite() && sw > 0.0 {
                    root_stroke_w = sw;
                }
            }
            continue;
        }

        let elem_opacity = svg_parse_attr(attrs, "opacity")
            .and_then(svg_parse_first_f32)
            .unwrap_or(1.0)
            .clamp(0.0, 1.0);
        if elem_opacity <= 0.01 {
            continue;
        }
        let apply_alpha = |c: Color32| -> Color32 {
            let a = ((c.a() as f32) * elem_opacity).round().clamp(0.0, 255.0) as u8;
            Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
        };

        let fill_col: Option<Color32> =
            match svg_parse_attr(attrs, "fill").and_then(|v| svg_parse_color(v, color)) {
                Some(c) => c.map(apply_alpha),
                None => match root_fill {
                    Some(c) => c.map(apply_alpha),
                    None => {
                        // 若根元素与本元素均未声明 fill 但声明了 stroke，按线性图标默认不填充
                        if svg_parse_attr(attrs, "stroke").is_some()
                            || matches!(root_stroke, Some(Some(_)))
                        {
                            None
                        } else {
                            Some(apply_alpha(color))
                        }
                    }
                },
            };
        let stroke_col: Option<Color32> =
            match svg_parse_attr(attrs, "stroke").and_then(|v| svg_parse_color(v, color)) {
                Some(c) => c.map(apply_alpha),
                None => match root_stroke {
                    Some(c) => c.map(apply_alpha),
                    None => None,
                },
            };
        let stroke_w = svg_parse_attr(attrs, "stroke-width")
            .and_then(svg_parse_first_f32)
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or(root_stroke_w);
        let stroke = stroke_col.map(|sc| Stroke::new((stroke_w * scale).clamp(0.8, 4.5), sc));
        let map_pt = |x: f32, y: f32| -> Pos2 { pos2(origin.x + x * scale, origin.y + y * scale) };

        match tag_name.as_str() {
            "circle" => {
                let cx = svg_parse_attr(attrs, "cx")
                    .and_then(svg_parse_first_f32)
                    .unwrap_or(0.0);
                let cy = svg_parse_attr(attrs, "cy")
                    .and_then(svg_parse_first_f32)
                    .unwrap_or(0.0);
                let r = svg_parse_attr(attrs, "r")
                    .and_then(svg_parse_first_f32)
                    .unwrap_or(0.0);
                if r > 0.0 {
                    let c = map_pt(cx, cy);
                    let rs = (r * scale).max(0.5);
                    if let Some(fc) = fill_col {
                        painter.circle_filled(c, rs, fc);
                        drawn_shapes += 1;
                    }
                    if let Some(st) = stroke {
                        painter.circle_stroke(c, rs, st);
                        drawn_shapes += 1;
                    }
                }
            }
            "ellipse" => {
                let cx = svg_parse_attr(attrs, "cx")
                    .and_then(svg_parse_first_f32)
                    .unwrap_or(0.0);
                let cy = svg_parse_attr(attrs, "cy")
                    .and_then(svg_parse_first_f32)
                    .unwrap_or(0.0);
                let rx = svg_parse_attr(attrs, "rx")
                    .and_then(svg_parse_first_f32)
                    .unwrap_or(0.0);
                let ry = svg_parse_attr(attrs, "ry")
                    .and_then(svg_parse_first_f32)
                    .unwrap_or(0.0);
                if rx > 0.0 && ry > 0.0 {
                    let pts = ellipse_points(map_pt(cx, cy), rx * scale, ry * scale, 0.0, 24);
                    if let Some(fc) = fill_col {
                        painter.add(Shape::convex_polygon(pts.clone(), fc, Stroke::NONE));
                        drawn_shapes += 1;
                    }
                    if let Some(st) = stroke {
                        painter.add(Shape::closed_line(pts, st));
                        drawn_shapes += 1;
                    }
                }
            }
            "rect" => {
                let x = svg_parse_attr(attrs, "x")
                    .and_then(svg_parse_first_f32)
                    .unwrap_or(0.0);
                let y = svg_parse_attr(attrs, "y")
                    .and_then(svg_parse_first_f32)
                    .unwrap_or(0.0);
                let w = svg_parse_attr(attrs, "width")
                    .and_then(svg_parse_first_f32)
                    .unwrap_or(0.0);
                let h = svg_parse_attr(attrs, "height")
                    .and_then(svg_parse_first_f32)
                    .unwrap_or(0.0);
                let rx = svg_parse_attr(attrs, "rx")
                    .or_else(|| svg_parse_attr(attrs, "ry"))
                    .and_then(svg_parse_first_f32)
                    .unwrap_or(0.0)
                    .max(0.0);
                if w > 0.0 && h > 0.0 {
                    let rect = Rect::from_min_max(map_pt(x, y), map_pt(x + w, y + h));
                    let cr = CornerRadius::same((rx * scale).round().clamp(0.0, 255.0) as u8);
                    if let Some(fc) = fill_col {
                        painter.rect_filled(rect, cr, fc);
                        drawn_shapes += 1;
                    }
                    if let Some(st) = stroke {
                        painter.rect_stroke(rect, cr, st, StrokeKind::Middle);
                        drawn_shapes += 1;
                    }
                }
            }
            "line" => {
                let x1 = svg_parse_attr(attrs, "x1")
                    .and_then(svg_parse_first_f32)
                    .unwrap_or(0.0);
                let y1 = svg_parse_attr(attrs, "y1")
                    .and_then(svg_parse_first_f32)
                    .unwrap_or(0.0);
                let x2 = svg_parse_attr(attrs, "x2")
                    .and_then(svg_parse_first_f32)
                    .unwrap_or(0.0);
                let y2 = svg_parse_attr(attrs, "y2")
                    .and_then(svg_parse_first_f32)
                    .unwrap_or(0.0);
                let line_st = stroke.unwrap_or_else(|| {
                    Stroke::new((stroke_w * scale).clamp(0.8, 4.5), apply_alpha(color))
                });
                painter.line_segment([map_pt(x1, y1), map_pt(x2, y2)], line_st);
                drawn_shapes += 1;
            }
            "polyline" | "polygon" => {
                if let Some(pts_str) = svg_parse_attr(attrs, "points") {
                    let nums = svg_parse_numbers(pts_str);
                    let mut pts = Vec::with_capacity(nums.len() / 2);
                    for pair in nums.chunks_exact(2).take(256) {
                        pts.push(map_pt(pair[0], pair[1]));
                    }
                    if pts.len() >= 2 {
                        let closed = tag_name == "polygon";
                        if closed && pts.len() >= 3 {
                            if let Some(fc) = fill_col {
                                painter.add(Shape::convex_polygon(pts.clone(), fc, Stroke::NONE));
                                drawn_shapes += 1;
                            }
                        }
                        if let Some(st) = stroke {
                            if closed {
                                painter.add(Shape::closed_line(pts, st));
                            } else {
                                painter.add(Shape::line(pts, st));
                            }
                            drawn_shapes += 1;
                        }
                    }
                }
            }
            "path" => {
                if let Some(d_str) = svg_parse_attr(attrs, "d") {
                    let subpaths = svg_parse_path_subpaths(d_str);
                    for (raw_pts, closed) in subpaths {
                        if raw_pts.len() < 2 {
                            continue;
                        }
                        let pts: Vec<Pos2> =
                            raw_pts.into_iter().map(|(x, y)| map_pt(x, y)).collect();
                        if closed && pts.len() >= 3 {
                            if let Some(fc) = fill_col {
                                painter.add(Shape::convex_polygon(pts.clone(), fc, Stroke::NONE));
                                drawn_shapes += 1;
                            }
                        }
                        if let Some(st) = stroke {
                            if closed {
                                painter.add(Shape::closed_line(pts, st));
                            } else {
                                painter.add(Shape::line(pts, st));
                            }
                            drawn_shapes += 1;
                        } else if !closed && fill_col.is_some() {
                            if let Some(fc) = fill_col {
                                painter.add(Shape::line(
                                    pts,
                                    Stroke::new((stroke_w * scale).clamp(0.8, 4.5), fc),
                                ));
                                drawn_shapes += 1;
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }

    drawn_shapes > 0
}

fn svg_parse_attr<'a>(attrs: &'a str, name: &str) -> Option<&'a str> {
    let bytes = attrs.as_bytes();
    let name_bytes = name.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let key_start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && bytes[i] != b'='
            && bytes[i] != b'/'
        {
            i += 1;
        }
        let key_end = i;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            continue;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let quote = bytes[i];
        if quote != b'"' && quote != b'\'' {
            while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            continue;
        }
        i += 1;
        let val_start = i;
        while i < bytes.len() && bytes[i] != quote {
            i += 1;
        }
        let val_end = i;
        if i < bytes.len() {
            i += 1;
        }
        if key_end - key_start == name_bytes.len()
            && attrs[key_start..key_end].eq_ignore_ascii_case(name)
        {
            return Some(attrs[val_start..val_end].trim());
        }
    }
    None
}

fn svg_parse_first_f32(s: &str) -> Option<f32> {
    svg_parse_numbers(s).into_iter().next()
}

fn svg_parse_numbers(s: &str) -> Vec<f32> {
    let mut out = Vec::new();
    let bytes = s.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() && out.len() < 512 {
        while i < bytes.len()
            && !(bytes[i].is_ascii_digit()
                || bytes[i] == b'-'
                || bytes[i] == b'+'
                || bytes[i] == b'.')
        {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let start = i;
        if bytes[i] == b'-' || bytes[i] == b'+' {
            i += 1;
        }
        let mut seen_dot = false;
        while i < bytes.len() {
            if bytes[i].is_ascii_digit() {
                i += 1;
            } else if bytes[i] == b'.' && !seen_dot {
                seen_dot = true;
                i += 1;
            } else {
                break;
            }
        }
        if i < bytes.len() && (bytes[i] == b'e' || bytes[i] == b'E') {
            let exp_mark = i;
            i += 1;
            if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
                i += 1;
            }
            let dig_start = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            if dig_start == i {
                i = exp_mark;
            }
        }
        if let Ok(v) = s[start..i].parse::<f32>() {
            if v.is_finite() {
                out.push(v);
            }
        } else {
            i += 1;
        }
    }
    out
}

#[cfg(test)]
#[test]
    fn svg_hex_parser_rejects_non_ascii_without_panicking() { assert!(svg_parse_color("#é00", Color32::WHITE).is_none()); }
fn svg_parse_color(raw: &str, current: Color32) -> Option<Option<Color32>> {
    let s = raw.trim();
    if s.eq_ignore_ascii_case("none") || s.eq_ignore_ascii_case("transparent") {
        return Some(None);
    }
    if s.eq_ignore_ascii_case("currentcolor") {
        return Some(Some(current));
    }
    if let Some(hex) = s.strip_prefix('#') {
        if !hex.is_ascii() { return None; }
        if hex.len() == 3 {
            let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
            let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
            let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
            return Some(Some(Color32::from_rgb(r, g, b)));
        }
        if hex.len() == 6 {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            return Some(Some(Color32::from_rgb(r, g, b)));
        }
        if hex.len() == 8 {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
            return Some(Some(Color32::from_rgba_unmultiplied(r, g, b, a)));
        }
    }
    if let Some(inner) = s
        .strip_prefix("rgb(")
        .or_else(|| s.strip_prefix("RGB("))
        .and_then(|rest| rest.strip_suffix(')'))
    {
        let nums = svg_parse_numbers(inner);
        if nums.len() >= 3 {
            return Some(Some(Color32::from_rgb(
                nums[0].round().clamp(0.0, 255.0) as u8,
                nums[1].round().clamp(0.0, 255.0) as u8,
                nums[2].round().clamp(0.0, 255.0) as u8,
            )));
        }
    }
    None
}

fn svg_parse_path_subpaths(d: &str) -> Vec<(Vec<(f32, f32)>, bool)> {
    let mut subpaths: Vec<(Vec<(f32, f32)>, bool)> = Vec::new();
    let mut cur_pts: Vec<(f32, f32)> = Vec::new();
    let mut cur = (0.0_f32, 0.0_f32);
    let mut start_pt = (0.0_f32, 0.0_f32);
    let mut total_pts = 0usize;

    let bytes = d.as_bytes();
    let mut i = 0usize;
    let mut cmd: Option<u8> = None;

    let next_num = |i: &mut usize| -> Option<f32> {
        while *i < bytes.len() && (bytes[*i].is_ascii_whitespace() || bytes[*i] == b',') {
            *i += 1;
        }
        if *i >= bytes.len() {
            return None;
        }
        let b = bytes[*i];
        if !(b.is_ascii_digit() || b == b'-' || b == b'+' || b == b'.') {
            return None;
        }
        let st = *i;
        if b == b'-' || b == b'+' {
            *i += 1;
        }
        let mut dot = false;
        while *i < bytes.len() {
            if bytes[*i].is_ascii_digit() {
                *i += 1;
            } else if bytes[*i] == b'.' && !dot {
                dot = true;
                *i += 1;
            } else {
                break;
            }
        }
        if *i < bytes.len() && (bytes[*i] == b'e' || bytes[*i] == b'E') {
            let em = *i;
            *i += 1;
            if *i < bytes.len() && (bytes[*i] == b'+' || bytes[*i] == b'-') {
                *i += 1;
            }
            let ds = *i;
            while *i < bytes.len() && bytes[*i].is_ascii_digit() {
                *i += 1;
            }
            if ds == *i {
                *i = em;
            }
        }
        d[st..*i].parse::<f32>().ok().filter(|v| v.is_finite())
    };

    while i < bytes.len() && total_pts < 2048 {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b',') {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        if bytes[i].is_ascii_alphabetic() {
            cmd = Some(bytes[i]);
            i += 1;
        }
        let Some(c) = cmd else {
            i += 1;
            continue;
        };
        match c {
            b'M' | b'm' => {
                let (Some(x), Some(y)) = (next_num(&mut i), next_num(&mut i)) else {
                    break;
                };
                if !cur_pts.is_empty() {
                    subpaths.push((std::mem::take(&mut cur_pts), false));
                }
                cur = if c == b'm' {
                    (cur.0 + x, cur.1 + y)
                } else {
                    (x, y)
                };
                start_pt = cur;
                cur_pts.push(cur);
                total_pts += 1;
                cmd = Some(if c == b'm' { b'l' } else { b'L' });
            }
            b'L' | b'l' => {
                let (Some(x), Some(y)) = (next_num(&mut i), next_num(&mut i)) else {
                    break;
                };
                cur = if c == b'l' {
                    (cur.0 + x, cur.1 + y)
                } else {
                    (x, y)
                };
                cur_pts.push(cur);
                total_pts += 1;
            }
            b'H' | b'h' => {
                let Some(x) = next_num(&mut i) else { break };
                cur.0 = if c == b'h' { cur.0 + x } else { x };
                cur_pts.push(cur);
                total_pts += 1;
            }
            b'V' | b'v' => {
                let Some(y) = next_num(&mut i) else { break };
                cur.1 = if c == b'v' { cur.1 + y } else { y };
                cur_pts.push(cur);
                total_pts += 1;
            }
            b'Q' | b'q' => {
                let (Some(cx), Some(cy), Some(x), Some(y)) = (
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                ) else {
                    break;
                };
                let p0 = cur;
                let p1 = if c == b'q' {
                    (cur.0 + cx, cur.1 + cy)
                } else {
                    (cx, cy)
                };
                let p2 = if c == b'q' {
                    (cur.0 + x, cur.1 + y)
                } else {
                    (x, y)
                };
                for step in 1..=8 {
                    let t = step as f32 / 8.0;
                    let mt = 1.0 - t;
                    let px = mt * mt * p0.0 + 2.0 * mt * t * p1.0 + t * t * p2.0;
                    let py = mt * mt * p0.1 + 2.0 * mt * t * p1.1 + t * t * p2.1;
                    cur_pts.push((px, py));
                    total_pts += 1;
                }
                cur = p2;
            }
            b'C' | b'c' => {
                let (Some(x1), Some(y1), Some(x2), Some(y2), Some(x), Some(y)) = (
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                ) else {
                    break;
                };
                let p0 = cur;
                let p1 = if c == b'c' {
                    (cur.0 + x1, cur.1 + y1)
                } else {
                    (x1, y1)
                };
                let p2 = if c == b'c' {
                    (cur.0 + x2, cur.1 + y2)
                } else {
                    (x2, y2)
                };
                let p3 = if c == b'c' {
                    (cur.0 + x, cur.1 + y)
                } else {
                    (x, y)
                };
                for step in 1..=8 {
                    let t = step as f32 / 8.0;
                    let mt = 1.0 - t;
                    let px = mt * mt * mt * p0.0
                        + 3.0 * mt * mt * t * p1.0
                        + 3.0 * mt * t * t * p2.0
                        + t * t * t * p3.0;
                    let py = mt * mt * mt * p0.1
                        + 3.0 * mt * mt * t * p1.1
                        + 3.0 * mt * t * t * p2.1
                        + t * t * t * p3.1;
                    cur_pts.push((px, py));
                    total_pts += 1;
                }
                cur = p3;
            }
            b'Z' | b'z' => {
                if !cur_pts.is_empty() {
                    subpaths.push((std::mem::take(&mut cur_pts), true));
                }
                cur = start_pt;
                cmd = None;
            }
            _ => {
                // 不支持的命令跳过其后紧跟数字
                if next_num(&mut i).is_none() {
                    cmd = None;
                }
            }
        }
    }
    if !cur_pts.is_empty() {
        subpaths.push((cur_pts, false));
    }
    subpaths
}

/// 纯矢量绘制抗锯齿图标（全部使用 `egui::Painter` 几何原语，尺寸与基线精确对齐；
/// 若当前动态主题对 `kind` 声明了经净化审核的 SVG 图标覆写，优先走 `paint_sanitized_svg_icon` 真实绘制）
pub fn paint_icon(
    painter: &Painter,
    center: Pos2,
    size: f32,
    kind: IconKind,
    color: Color32,
    elapsed: f32,
) {
    if let Some(svg_xml) = crate::theme::active_theme_icon_svg(kind) {
        if paint_sanitized_svg_icon(painter, center, size, &svg_xml, color) {
            return;
        }
    }
    let tp = active_palette();
    let glint = if tp.is_light {
        tp.text_primary
    } else {
        tp.specular_rim
    };
    let r = (size * 0.5).max(3.0);
    let sw = (size * 0.095).clamp(1.25, 2.2);
    let stroke = Stroke::new(sw, color);
    let soft_stroke = Stroke::new((sw * 0.8).max(1.0), palette::with_alpha(color, 130));

    match kind {
        IconKind::BrandOrb => {
            // 发光星核 + 倾斜星环 + 微旋轨道光粒
            let pulse = 1.0 + (elapsed * 2.2).sin() * 0.08;
            painter.circle_filled(center, r * 0.96, palette::with_alpha(color, 26));
            painter.circle_filled(center, r * 0.58 * pulse, palette::with_alpha(color, 72));
            painter.circle_filled(center, r * 0.34, color);
            painter.circle_filled(
                center + vec2(-r * 0.11, -r * 0.11),
                (r * 0.12).max(1.0),
                glint,
            );
            // 倾斜椭圆星环
            let ring_pts = ellipse_points(center, r * 0.92, r * 0.38, -0.46, 28);
            painter.add(Shape::closed_line(
                ring_pts,
                Stroke::new(
                    (sw * 0.85).max(1.1),
                    palette::with_alpha(tp.semantic_info, 210),
                ),
            ));
            // 沿环微旋轨道粒子
            let theta = elapsed * 1.15;
            let orb = ellipse_point(center, r * 0.92, r * 0.38, -0.46, theta);
            painter.circle_filled(orb, (r * 0.24).max(2.0), palette::with_alpha(glint, 70));
            painter.circle_filled(orb, (r * 0.13).max(1.3), glint);
        }

        IconKind::Galaxy => {
            // 双交叉倾斜椭圆星轨 + 核球 + 两颗卫星
            let ring_a = ellipse_points(center, r * 0.92, r * 0.42, -0.52, 24);
            let ring_b = ellipse_points(center, r * 0.82, r * 0.36, 0.72, 24);
            painter.add(Shape::closed_line(
                ring_a,
                Stroke::new(sw * 0.85, palette::with_alpha(color, 200)),
            ));
            painter.add(Shape::closed_line(ring_b, soft_stroke));
            painter.circle_filled(center, r * 0.25, color);
            let s1 = ellipse_point(center, r * 0.92, r * 0.42, -0.52, elapsed * 0.8 + 0.5);
            let s2 = ellipse_point(center, r * 0.82, r * 0.36, 0.72, -elapsed * 0.65 + 2.4);
            painter.circle_filled(s1, (r * 0.14).max(1.4), glint);
            painter.circle_filled(s2, (r * 0.12).max(1.2), color);
        }

        IconKind::Butterfly => {
            // 对称优雅晶蝶双翼（上翼 + 下翼 + 蝶身 + 微幅呼吸振翅）
            let flap = 0.88 + 0.12 * (elapsed * 3.6).sin().abs();
            let wing_fill = palette::with_alpha(color, 74);
            let wing_stroke = Stroke::new((sw * 0.85).max(1.1), color);

            let lu = vec![
                center + vec2(-r * 0.08, 0.0),
                center + vec2(-r * 0.88 * flap, -r * 0.76),
                center + vec2(-r * 0.94 * flap, -r * 0.06),
                center + vec2(-r * 0.22 * flap, r * 0.12),
            ];
            let ru = vec![
                center + vec2(r * 0.08, 0.0),
                center + vec2(r * 0.88 * flap, -r * 0.76),
                center + vec2(r * 0.94 * flap, -r * 0.06),
                center + vec2(r * 0.22 * flap, r * 0.12),
            ];
            let ll = vec![
                center + vec2(-r * 0.10, r * 0.10),
                center + vec2(-r * 0.68 * flap, r * 0.24),
                center + vec2(-r * 0.46 * flap, r * 0.80),
                center + vec2(-r * 0.10, r * 0.42),
            ];
            let rl = vec![
                center + vec2(r * 0.10, r * 0.10),
                center + vec2(r * 0.68 * flap, r * 0.24),
                center + vec2(r * 0.46 * flap, r * 0.80),
                center + vec2(r * 0.10, r * 0.42),
            ];
            painter.add(Shape::convex_polygon(lu, wing_fill, wing_stroke));
            painter.add(Shape::convex_polygon(ru, wing_fill, wing_stroke));
            painter.add(Shape::convex_polygon(
                ll,
                palette::with_alpha(color, 46),
                soft_stroke,
            ));
            painter.add(Shape::convex_polygon(
                rl,
                palette::with_alpha(color, 46),
                soft_stroke,
            ));
            // 蝶身与微触角
            painter.line_segment(
                [center + vec2(0.0, -r * 0.42), center + vec2(0.0, r * 0.54)],
                Stroke::new((sw * 1.05).max(1.4), glint),
            );
            painter.line_segment(
                [
                    center + vec2(0.0, -r * 0.42),
                    center + vec2(-r * 0.26, -r * 0.78),
                ],
                soft_stroke,
            );
            painter.line_segment(
                [
                    center + vec2(0.0, -r * 0.42),
                    center + vec2(r * 0.26, -r * 0.78),
                ],
                soft_stroke,
            );
        }

        IconKind::VitalPulse => {
            // 锐利心电折线波形 + 末端脉冲点
            let pts = vec![
                center + vec2(-r * 0.92, r * 0.08),
                center + vec2(-r * 0.48, r * 0.08),
                center + vec2(-r * 0.28, -r * 0.24),
                center + vec2(-r * 0.08, r * 0.42),
                center + vec2(r * 0.18, -r * 0.72),
                center + vec2(r * 0.42, r * 0.28),
                center + vec2(r * 0.60, r * 0.08),
                center + vec2(r * 0.88, r * 0.08),
            ];
            painter.add(Shape::line(pts, stroke));
            let tip = center + vec2(r * 0.88, r * 0.08);
            painter.circle_filled(tip, (r * 0.22).max(2.0), palette::with_alpha(color, 72));
            painter.circle_filled(tip, (r * 0.12).max(1.3), glint);
        }

        IconKind::SearchEcho => {
            // 放大镜圆环 + 内弧高光 + 45° 手柄
            let lens_c = center + vec2(-r * 0.18, -r * 0.18);
            let lens_r = r * 0.56;
            painter.circle_filled(lens_c, lens_r, palette::with_alpha(color, 26));
            painter.circle_stroke(lens_c, lens_r, stroke);
            // 内高光弧
            let arc = arc_points(lens_c, lens_r * 0.62, PI * 1.12, PI * 1.52, 8);
            painter.add(Shape::line(
                arc,
                Stroke::new(1.0_f32, palette::with_alpha(glint, 150)),
            ));
            // 手柄
            let h0 = lens_c + vec2(lens_r * 0.72, lens_r * 0.72);
            let h1 = center + vec2(r * 0.84, r * 0.84);
            painter.line_segment([h0, h1], Stroke::new(sw * 1.25, color));
        }

        IconKind::InkLedger => {
            // 砚墨水滴轮廓 + 内部柔光书签折痕
            let mut drop_pts = Vec::with_capacity(20);
            drop_pts.push(center + vec2(0.0, -r * 0.88));
            for i in 0..=14 {
                let t = i as f32 / 14.0;
                let a = -0.18 + t * (PI + 0.36);
                let px = center.x + a.cos() * r * 0.64;
                let py = center.y + r * 0.20 + a.sin() * r * 0.66;
                drop_pts.push(pos2(px, py));
            }
            painter.add(Shape::convex_polygon(
                drop_pts.clone(),
                palette::with_alpha(color, 44),
                Stroke::NONE,
            ));
            painter.add(Shape::closed_line(drop_pts, stroke));
            // 内折微光弧
            let glint_arc = arc_points(center + vec2(0.0, r * 0.20), r * 0.34, 0.35, 1.35, 8);
            painter.add(Shape::line(
                glint_arc,
                Stroke::new(1.0_f32, palette::with_alpha(glint, 170)),
            ));
        }

        IconKind::PluginCube => {
            // 等距六边形晶块（外六边形 + Y 字三棱线 + 顶面浅光填充）
            let mut hex = Vec::with_capacity(6);
            for i in 0..6 {
                let a = -FRAC_PI_2 + i as f32 * (TAU / 6.0);
                hex.push(center + vec2(a.cos() * r * 0.88, a.sin() * r * 0.88));
            }
            let top_face = vec![hex[0], hex[1], center, hex[5]];
            painter.add(Shape::convex_polygon(
                top_face,
                palette::with_alpha(color, 52),
                Stroke::NONE,
            ));
            painter.add(Shape::closed_line(hex.clone(), stroke));
            painter.line_segment([center, hex[1]], soft_stroke);
            painter.line_segment([center, hex[5]], soft_stroke);
            painter.line_segment([center, hex[3]], stroke);
            painter.circle_filled(center, (r * 0.13).max(1.3), glint);
        }

        IconKind::DualCoreShield => {
            // 典雅盾牌外框 + 双核共振双节点
            let shield = vec![
                center + vec2(0.0, -r * 0.88),
                center + vec2(r * 0.78, -r * 0.56),
                center + vec2(r * 0.68, r * 0.22),
                center + vec2(0.0, r * 0.90),
                center + vec2(-r * 0.68, r * 0.22),
                center + vec2(-r * 0.78, -r * 0.56),
            ];
            painter.add(Shape::convex_polygon(
                shield.clone(),
                palette::with_alpha(color, 34),
                Stroke::NONE,
            ));
            painter.add(Shape::closed_line(shield, stroke));
            // 内部双核节点与桥接
            let left_n = center + vec2(-r * 0.26, -r * 0.02);
            let right_n = center + vec2(r * 0.26, -r * 0.02);
            painter.line_segment([left_n, right_n], soft_stroke);
            painter.circle_filled(left_n, (r * 0.15).max(1.5), color);
            painter.circle_filled(right_n, (r * 0.15).max(1.5), glint);
        }

        IconKind::FederationMesh => {
            // 三节点星网互联
            let n0 = center + vec2(0.0, -r * 0.74);
            let n1 = center + vec2(-r * 0.74, r * 0.56);
            let n2 = center + vec2(r * 0.74, r * 0.56);
            painter.line_segment([n0, n1], soft_stroke);
            painter.line_segment([n1, n2], soft_stroke);
            painter.line_segment([n2, n0], soft_stroke);
            // 中心汇聚虚影点
            painter.circle_filled(
                center + vec2(0.0, r * 0.12),
                (r * 0.10).max(1.1),
                palette::with_alpha(color, 130),
            );
            let node_fill = tp.surface_1;
            for (idx, p) in [n0, n1, n2].into_iter().enumerate() {
                painter.circle_filled(p, r * 0.26, node_fill);
                painter.circle_stroke(p, r * 0.26, stroke);
                if idx == 0 {
                    painter.circle_filled(p, (r * 0.11).max(1.2), glint);
                }
            }
        }

        IconKind::RefreshSync => {
            // 双 135° 圆弧 + 两端锐利矢量箭头
            let rr = r * 0.76;
            let arc1 = arc_points(center, rr, -PI * 0.82, -PI * 0.08, 12);
            let arc2 = arc_points(center, rr, PI * 0.18, PI * 0.92, 12);
            painter.add(Shape::line(arc1.clone(), stroke));
            painter.add(Shape::line(arc2.clone(), stroke));
            if let Some(&tip1) = arc1.last() {
                painter.add(Shape::line(
                    vec![
                        tip1 + vec2(-r * 0.28, -r * 0.04),
                        tip1,
                        tip1 + vec2(-r * 0.02, -r * 0.30),
                    ],
                    stroke,
                ));
            }
            if let Some(&tip2) = arc2.last() {
                painter.add(Shape::line(
                    vec![
                        tip2 + vec2(r * 0.28, r * 0.04),
                        tip2,
                        tip2 + vec2(r * 0.02, r * 0.30),
                    ],
                    stroke,
                ));
            }
        }

        IconKind::Sparkles => {
            // 四角星芒（纯多边形几何，取代容易变豆腐块的 `✦`）+ 右上小星
            paint_four_point_star(painter, center + vec2(-r * 0.12, r * 0.08), r * 0.78, color);
            paint_four_point_star(
                painter,
                center + vec2(r * 0.56, -r * 0.52),
                r * 0.34,
                palette::with_alpha(glint, 210),
            );
        }

        IconKind::Check => {
            let pts = vec![
                center + vec2(-r * 0.68, r * 0.04),
                center + vec2(-r * 0.18, r * 0.56),
                center + vec2(r * 0.74, -r * 0.52),
            ];
            painter.add(Shape::line(pts, Stroke::new(sw * 1.15, color)));
        }

        IconKind::Warn => {
            let tri = vec![
                center + vec2(0.0, -r * 0.84),
                center + vec2(r * 0.86, r * 0.70),
                center + vec2(-r * 0.86, r * 0.70),
            ];
            painter.add(Shape::convex_polygon(
                tri.clone(),
                palette::with_alpha(color, 36),
                Stroke::NONE,
            ));
            painter.add(Shape::closed_line(tri, stroke));
            painter.line_segment(
                [center + vec2(0.0, -r * 0.30), center + vec2(0.0, r * 0.20)],
                stroke,
            );
            painter.circle_filled(center + vec2(0.0, r * 0.44), (r * 0.11).max(1.2), color);
        }

        IconKind::Error => {
            painter.circle_filled(center, r * 0.84, palette::with_alpha(color, 32));
            painter.circle_stroke(center, r * 0.84, stroke);
            let d = r * 0.38;
            painter.line_segment([center + vec2(-d, -d), center + vec2(d, d)], stroke);
            painter.line_segment([center + vec2(d, -d), center + vec2(-d, d)], stroke);
        }

        IconKind::Play => {
            let tri = vec![
                center + vec2(-r * 0.42, -r * 0.68),
                center + vec2(r * 0.76, 0.0),
                center + vec2(-r * 0.42, r * 0.68),
            ];
            painter.add(Shape::convex_polygon(tri, color, Stroke::NONE));
        }

        IconKind::Close => {
            let d = r * 0.56;
            painter.line_segment([center + vec2(-d, -d), center + vec2(d, d)], stroke);
            painter.line_segment([center + vec2(d, -d), center + vec2(-d, d)], stroke);
        }

        IconKind::ChevronRight => {
            paint_chevron_rotated(painter, center, size, 0.0, color);
        }

        IconKind::Lock => {
            let body =
                Rect::from_center_size(center + vec2(0.0, r * 0.26), vec2(r * 1.32, r * 1.02));
            painter.rect_filled(body, CornerRadius::same(3), palette::with_alpha(color, 36));
            painter.rect_stroke(body, CornerRadius::same(3), stroke, StrokeKind::Inside);
            // U 形锁梁
            let arch = arc_points(center + vec2(0.0, -r * 0.24), r * 0.42, PI, TAU, 10);
            painter.add(Shape::line(arch, stroke));
            painter.circle_filled(body.center(), (r * 0.14).max(1.3), color);
        }

        IconKind::Layers => {
            // 三层等距叠层菱形（代表 Soul 层次架构）
            let top = vec![
                center + vec2(0.0, -r * 0.80),
                center + vec2(r * 0.84, -r * 0.34),
                center + vec2(0.0, r * 0.12),
                center + vec2(-r * 0.84, -r * 0.34),
            ];
            painter.add(Shape::convex_polygon(
                top.clone(),
                palette::with_alpha(color, 52),
                Stroke::NONE,
            ));
            painter.add(Shape::closed_line(top, stroke));
            let mid = vec![
                center + vec2(-r * 0.82, r * 0.08),
                center + vec2(0.0, r * 0.50),
                center + vec2(r * 0.82, r * 0.08),
            ];
            let bot = vec![
                center + vec2(-r * 0.78, r * 0.44),
                center + vec2(0.0, r * 0.86),
                center + vec2(r * 0.78, r * 0.44),
            ];
            painter.add(Shape::line(mid, stroke));
            painter.add(Shape::line(bot, soft_stroke));
        }

        IconKind::Whale => {
            // 流畅深海鲸尾与灵动小鲸剪影（双世界 Theme B 标志，零豆腐块）
            let wag = (elapsed * 2.6).sin() * r * 0.08;
            let body_c = center + vec2(r * 0.12, r * 0.08);
            let body_pts = ellipse_points(body_c, r * 0.68, r * 0.44, -0.10, 16);
            painter.add(Shape::convex_polygon(
                body_pts.clone(),
                palette::with_alpha(color, 58),
                Stroke::NONE,
            ));
            painter.add(Shape::closed_line(body_pts, stroke));

            // 优雅翘起的分叉鲸尾鳍
            let tail_root = center + vec2(-r * 0.50, r * 0.10);
            let tail_mid = center + vec2(-r * 0.82, -r * 0.14 + wag);
            let fluke_up = center + vec2(-r * 0.96, -r * 0.58 + wag);
            let fluke_dn = center + vec2(-r * 0.98, r * 0.18 + wag);
            painter.add(Shape::convex_polygon(
                vec![tail_root, tail_mid, fluke_up],
                palette::with_alpha(color, 86),
                Stroke::new((sw * 0.85).max(1.0), color),
            ));
            painter.add(Shape::convex_polygon(
                vec![tail_root, tail_mid, fluke_dn],
                palette::with_alpha(color, 64),
                Stroke::new((sw * 0.85).max(1.0), color),
            ));

            // 浅海沫腹弧与灵动小眼眸 + 头顶双水花
            let belly = arc_points(
                body_c + vec2(r * 0.08, r * 0.05),
                r * 0.36,
                0.25,
                PI * 0.85,
                8,
            );
            painter.add(Shape::line(
                belly,
                Stroke::new(1.0_f32, palette::with_alpha(glint, 165)),
            ));
            painter.circle_filled(
                body_c + vec2(r * 0.32, -r * 0.06),
                (r * 0.13).max(1.3),
                glint,
            );
            let spout_base = body_c + vec2(r * 0.12, -r * 0.46);
            painter.line_segment(
                [spout_base, spout_base + vec2(-r * 0.16, -r * 0.34)],
                soft_stroke,
            );
            painter.line_segment(
                [spout_base, spout_base + vec2(r * 0.18, -r * 0.32)],
                soft_stroke,
            );
            painter.circle_filled(
                spout_base + vec2(r * 0.20, -r * 0.36),
                (r * 0.09).max(1.0),
                glint,
            );
        }

        IconKind::ArkShield => {
            // 灵魂方舟菱形护盾（外菱盾 + 内部方舟弧线 + 中心星核）
            let diamond = vec![
                center + vec2(0.0, -r * 0.90),
                center + vec2(r * 0.82, -r * 0.14),
                center + vec2(r * 0.56, r * 0.56),
                center + vec2(0.0, r * 0.92),
                center + vec2(-r * 0.56, r * 0.56),
                center + vec2(-r * 0.82, -r * 0.14),
            ];
            painter.add(Shape::convex_polygon(
                diamond.clone(),
                palette::with_alpha(color, 38),
                Stroke::NONE,
            ));
            painter.add(Shape::closed_line(diamond, stroke));

            // 内部灵魂方舟船弧 + 护佑星芒
            let ark_hull = arc_points(center + vec2(0.0, r * 0.02), r * 0.46, 0.22, PI - 0.22, 10);
            painter.add(Shape::line(
                ark_hull,
                Stroke::new((sw * 0.95).max(1.1), glint),
            ));
            painter.line_segment(
                [
                    center + vec2(-r * 0.40, r * 0.12),
                    center + vec2(r * 0.40, r * 0.12),
                ],
                soft_stroke,
            );
            paint_four_point_star(
                painter,
                center + vec2(0.0, -r * 0.24),
                r * 0.28,
                palette::with_alpha(glint, 230),
            );
        }

        IconKind::EyeDejaVu => {
            // 既视感纯矢量双弧慧眼 + 呼吸虹膜光环 + 高光瞳点
            let mut upper = Vec::with_capacity(13);
            let mut lower = Vec::with_capacity(13);
            for i in 0..=12 {
                let t = i as f32 / 12.0;
                let x = -r * 0.90 + t * r * 1.80;
                let arch = (t * PI).sin() * r * 0.58;
                upper.push(center + vec2(x, -arch));
                lower.push(center + vec2(x, arch));
            }
            let mut eye_poly = upper.clone();
            for p in lower.iter().rev().skip(1) {
                eye_poly.push(*p);
            }
            painter.add(Shape::convex_polygon(
                eye_poly,
                palette::with_alpha(color, 34),
                Stroke::NONE,
            ));
            painter.add(Shape::line(upper, stroke));
            painter.add(Shape::line(lower, stroke));
            let pulse = 1.0 + (elapsed * 2.0).sin() * 0.06;
            painter.circle_filled(center, r * 0.34 * pulse, palette::with_alpha(color, 95));
            painter.circle_stroke(center, r * 0.34 * pulse, stroke);
            painter.circle_filled(
                center + vec2(-r * 0.10, -r * 0.08),
                (r * 0.12).max(1.2),
                glint,
            );
        }

        IconKind::CommitteeGroup => {
            // 智能体委员会纯矢量三席圆桌议事徽章（主席中枢 + 左右委员 + 联动星弧）
            let head_c = center + vec2(0.0, -r * 0.34);
            let head_l = center + vec2(-r * 0.56, -r * 0.14);
            let head_r = center + vec2(r * 0.56, -r * 0.14);

            // 左右委员肩弧与头部
            painter.circle_filled(head_l, r * 0.21, palette::with_alpha(color, 46));
            painter.circle_stroke(head_l, r * 0.21, soft_stroke);
            let sh_l = arc_points(
                center + vec2(-r * 0.56, r * 0.56),
                r * 0.34,
                PI * 1.12,
                PI * 1.88,
                8,
            );
            painter.add(Shape::line(sh_l, soft_stroke));

            painter.circle_filled(head_r, r * 0.21, palette::with_alpha(color, 46));
            painter.circle_stroke(head_r, r * 0.21, soft_stroke);
            let sh_r = arc_points(
                center + vec2(r * 0.56, r * 0.56),
                r * 0.34,
                PI * 1.12,
                PI * 1.88,
                8,
            );
            painter.add(Shape::line(sh_r, soft_stroke));

            // 中心主席头部与肩弧（前景突出）
            painter.circle_filled(head_c, r * 0.28, palette::with_alpha(color, 72));
            painter.circle_stroke(head_c, r * 0.28, stroke);
            let sh_c = arc_points(
                center + vec2(0.0, r * 0.64),
                r * 0.44,
                PI * 1.14,
                PI * 1.86,
                10,
            );
            painter.add(Shape::line(sh_c, stroke));
            painter.circle_filled(head_c + vec2(0.0, -r * 0.03), (r * 0.09).max(1.1), glint);
        }

        IconKind::MoonGlass => {
            // 星穹月光弯月 + 晶莹星点（液态玻璃主题标志）
            let outer_arc = arc_points(center, r * 0.80, 0.45, TAU - 0.85, 16);
            let inner_arc = arc_points(
                center + vec2(r * 0.34, -r * 0.22),
                r * 0.64,
                0.78,
                TAU - 1.18,
                14,
            );
            painter.circle_filled(center, r * 0.90, palette::with_alpha(color, 26));
            painter.add(Shape::line(outer_arc, stroke));
            painter.add(Shape::line(inner_arc, soft_stroke));
            let star_c = center + vec2(r * 0.46, -r * 0.44);
            let tw = 0.86 + 0.14 * (elapsed * 2.8).sin();
            paint_four_point_star(painter, star_c, r * 0.34 * tw, color);
        }

        IconKind::CeladonLeaf => {
            // 宋青瓷玉叶双弧 + 脉络细丝（浅色月白青釉主题标志）
            let mut leaf = Vec::with_capacity(18);
            for i in 0..=8 {
                let t = i as f32 / 8.0;
                let a = -PI * 0.72 + t * PI * 0.94;
                leaf.push(center + vec2(a.cos() * r * 0.86 - r * 0.08, a.sin() * r * 0.78));
            }
            for i in (0..=8).rev() {
                let t = i as f32 / 8.0;
                let a = PI * 0.22 + (1.0 - t) * PI * 0.94;
                leaf.push(center + vec2(a.cos() * r * 0.56 + r * 0.08, a.sin() * r * 0.62));
            }
            painter.add(Shape::convex_polygon(
                vec![
                    center + vec2(r * 0.68, -r * 0.68),
                    center + vec2(r * 0.34, r * 0.42),
                    center + vec2(-r * 0.68, r * 0.68),
                    center + vec2(-r * 0.34, -r * 0.42),
                ],
                palette::with_alpha(color, 44),
                stroke,
            ));
            let _ = leaf;
            painter.line_segment(
                [
                    center + vec2(-r * 0.62, r * 0.62),
                    center + vec2(r * 0.54, -r * 0.54),
                ],
                soft_stroke,
            );
            painter.circle_filled(
                center + vec2(r * 0.18, -r * 0.18),
                (r * 0.14).max(1.2),
                color,
            );
        }

        IconKind::VoiceWave => {
            // 5 柱灵动声纹（伴随语音朗读与流式口型光环）
            let bars: [(f32, f32); 5] = [
                (-0.74, 0.34 + 0.14 * (elapsed * 4.5).sin().abs()),
                (-0.37, 0.62 + 0.20 * (elapsed * 5.2 + 0.8).sin().abs()),
                (0.0, 0.84 + 0.14 * (elapsed * 4.9 + 1.5).sin().abs()),
                (0.37, 0.58 + 0.22 * (elapsed * 5.6 + 2.3).sin().abs()),
                (0.74, 0.32 + 0.16 * (elapsed * 4.1 + 3.1).sin().abs()),
            ];
            for (xf, hf) in bars {
                let x = center.x + xf * r;
                let hh = r * hf;
                painter.line_segment(
                    [pos2(x, center.y - hh), pos2(x, center.y + hh)],
                    Stroke::new((sw * 1.15).max(1.4), color),
                );
            }
        }

        IconKind::FloatingPet => {
            // 独立悬浮灵窗 + 中心星芒（透明悬浮桌宠切换标志）
            let win = Rect::from_center_size(center, vec2(r * 1.56, r * 1.32));
            painter.rect_filled(win, CornerRadius::same(4), palette::with_alpha(color, 34));
            painter.rect_stroke(win, CornerRadius::same(4), stroke, StrokeKind::Inside);
            painter.circle_filled(
                pos2(win.right() - r * 0.24, win.top() + r * 0.24),
                (r * 0.14).max(1.2),
                color,
            );
            paint_four_point_star(painter, center + vec2(-r * 0.08, r * 0.08), r * 0.36, color);
        }
    }
}

/// 纯矢量可平滑旋转折叠箭头（`open_t`: `0.0` = 朝右，`1.0` = 顺时针旋转 90° 朝下；零豆腐块风险）。
pub fn paint_chevron_rotated(
    painter: &Painter,
    center: Pos2,
    size: f32,
    open_t: f32,
    color: Color32,
) {
    let r = (size * 0.5).max(3.0);
    let sw = (size * 0.12).clamp(1.25, 2.0);
    let angle = open_t.clamp(0.0, 1.0) * FRAC_PI_2;
    let ca = angle.cos();
    let sa = angle.sin();
    let rot = |dx: f32, dy: f32| -> Pos2 {
        pos2(center.x + dx * ca - dy * sa, center.y + dx * sa + dy * ca)
    };
    let pts = vec![
        rot(-r * 0.28, -r * 0.54),
        rot(r * 0.34, 0.0),
        rot(-r * 0.28, r * 0.54),
    ];
    painter.add(Shape::line(pts, Stroke::new(sw, color)));
}

/// 绘制七曜自适应 SDF 光学玻璃面板（统一贯通 `soul_gfx::paint_sdf_surface`）
pub fn paint_glass_panel(
    painter: &Painter,
    rect: Rect,
    radius: f32,
    fill: Color32,
    accent: Color32,
    top_shimmer: bool,
) {
    if rect.width() <= 1.0 || rect.height() <= 1.0 {
        return;
    }
    let tp = active_palette();
    let eff_fill = resolve_themed_fill(fill);
    let radius_override = if radius <= 0.5 || (radius - 14.0).abs() < 0.6 {
        None
    } else {
        Some(radius)
    };
    let hover_pos = painter
        .ctx()
        .input(|i| i.pointer.hover_pos())
        .filter(|&m| rect.expand(56.0).contains(m));
    let acc = if top_shimmer { Some(accent) } else { None };
    let mut style = SdfSurfaceStyle::from_theme(
        &tp,
        radius_override,
        Some(eff_fill),
        acc,
        None,
        top_shimmer,
        hover_pos,
    );
    if crate::ion::active(&tp)
        && !crate::theme::is_low_power_lite_mode()
        && !crate::ion::is_focus_solid_canvas(crate::theme::active_ion_window_mode())
        && active_motion_mode() != MotionMode::Off
    {
        style = style.with_inner_l1_glass(&tp, 0.88);
        style.shape = soul_gfx::ClipShape::Chamfer45 {
            corners: [9.0, 2.0, 9.0, 2.0],
        };
        if !tp.is_light {
            let [tr, tg, tb, ta] = style.fill_top.to_srgba_unmultiplied();
            let [br, bg, bb, ba] = style.fill_bottom.to_srgba_unmultiplied();
            style.fill_top = Color32::from_rgba_unmultiplied(tr, tg, tb, ta.min(182));
            style.fill_bottom = Color32::from_rgba_unmultiplied(br, bg, bb, ba.min(182));
        }
        style.caustic_gain = 0.82;
        style.ion_tactical_ticks = 0.85;
        style.dual_rail_glow = 0.22;
    } else {
        style = apply_embedded_relief(style, &tp);
    }
    soul_gfx::paint_sdf_surface(painter, rect, &style);
}

/// 将七曜自适应 SDF 光学玻璃面板写入预留占位槽（内容自动覆盖其上，尺寸严格自适应）。
pub fn paint_glass_panel_into_slot(
    painter: &Painter,
    slot: egui::layers::ShapeIdx,
    rect: Rect,
    radius: f32,
    fill: Color32,
    accent: Color32,
    top_shimmer: bool,
) {
    let shapes = build_glass_panel_shapes(rect, radius, fill, accent, top_shimmer);
    painter.set(slot, Shape::Vec(shapes));
}

/// 绘制深空内凹暗玻璃托盘底座（仅测试/历史兼容保留，业务面板改用无框光刃或 `paint_pill_tray_into_slot`）。
#[cfg(test)]
#[allow(dead_code)]
pub fn paint_pill_tray(painter: &Painter, rect: Rect, radius: f32, accent: Color32) {
    for shape in build_pill_tray_shapes(rect, radius, accent) {
        painter.add(shape);
    }
}

/// 将深空内凹暗玻璃托盘写入预留占位槽。
pub fn paint_pill_tray_into_slot(
    painter: &Painter,
    slot: egui::layers::ShapeIdx,
    rect: Rect,
    radius: f32,
    accent: Color32,
) {
    painter.set(
        slot,
        Shape::Vec(build_pill_tray_shapes(rect, radius, accent)),
    );
}

/// 七曜主题智能底色映射：当外部面板仍传入经典 `palette::BG_*` 常量时，
/// 自动平滑折射为当前主题 `ThemePalette` 对应的底色，确保七曜全站浑然一体。
#[inline]
fn resolve_themed_fill(fill: Color32) -> Color32 {
    let theme = active_theme();
    let tp = active_palette();
    if fill == palette::BG_GLASS {
        tp.bg_glass
    } else if fill == palette::BG_GLASS_STRONG {
        tp.bg_glass_strong
    } else if fill == palette::BG_CARD {
        tp.bg_card
    } else if fill == palette::BG_ELEVATED {
        tp.bg_elevated
    } else if fill == palette::BG_INPUT {
        tp.bg_input
    } else if fill == palette::BG_CHROME {
        tp.bg_chrome
    } else if fill == palette::BG_TRAY {
        tp.bg_tray
    } else if fill == palette::BG_VOID {
        tp.bg_void
    } else if theme.is_light() {
        let [r, g, b, a] = fill.to_srgba_unmultiplied();
        let luma = 0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32;
        if luma < 110.0 {
            palette::mix_color(tp.bg_card, fill, 0.08, a.max(226))
        } else {
            fill
        }
    } else {
        let [_, _, _, a] = fill.to_srgba_unmultiplied();
        palette::mix_color(fill, tp.bg_card, 0.38, a)
    }
}

/// 全站统一氛围底光（实时响应七曜旗舰主题）。
pub fn paint_ambient_panel_backdrop(painter: &Painter, rect: Rect, accent: Color32, elapsed: f32) {
    if rect.width() < 24.0 || rect.height() < 24.0 {
        return;
    }

    let theme = active_theme();
    let tp = active_palette();
    let is_light = theme.is_light();
    let min_dim = rect.width().min(rect.height());
    let max_dim = rect.width().max(rect.height());

    // 1. 四角极低透明缓慢呼吸径向极光/月晕/青釉水波/暖暮余晖（严格响应 MotionMode）
    let breath_a = ui_motion::motion_pulse(elapsed as f64, 0.46);
    let breath_b = ui_motion::motion_pulse(elapsed as f64 + 5.5, 0.38);
    let breath_c = ui_motion::motion_pulse(elapsed as f64 + 12.6, 0.34);

    let primary_glow = match theme {
        ThemeId::AbyssalBiolume => palette::mix_color(tp.accent_primary, accent, 0.35, 255),
        ThemeId::ObsidianPrism => {
            palette::mix_color(tp.accent_primary, tp.accent_secondary, 0.35, 255)
        }
        ThemeId::SpatialAstralStudy | ThemeId::IonTide => {
            palette::mix_color(tp.accent_primary, accent, 0.45, 255)
        }
        ThemeId::NeoCeladonEditorial => {
            palette::mix_color(tp.accent_primary, tp.accent_highlight, 0.40, 255)
        }
        ThemeId::SunlitConservatory => {
            palette::mix_color(tp.accent_primary, tp.accent_warm, 0.35, 255)
        }
        ThemeId::AstrolabeLattice => {
            palette::mix_color(tp.accent_primary, tp.accent_secondary, 0.38, 255)
        }
        ThemeId::GoldenDuskStudy => {
            palette::mix_color(tp.accent_primary, tp.accent_warm, 0.42, 255)
        }
        ThemeId::GeminiStarcat => {
            palette::mix_color(tp.accent_primary, tp.accent_secondary, 0.36, 255)
        }
        ThemeId::P3rReload => palette::mix_color(tp.accent_primary, tp.decor_seal, 0.24, 255),
        ThemeId::HorizonPorcelain | ThemeId::HorizonVoid | ThemeId::TideLetterR2 => {
            palette::mix_color(tp.accent_primary, tp.accent_secondary, 0.38, 255)
        }
        ThemeId::EndfieldIndustrial => {
            palette::mix_color(tp.accent_primary, tp.border_glass, 0.45, 255)
        }
        ThemeId::WeaveLinenDay | ThemeId::WeaveIndigoNight => {
            palette::mix_color(tp.accent_primary, tp.accent_secondary, 0.36, 255)
        }
    };
    let tl_alpha = if is_light {
        (14.0 + 6.0 * breath_a).round() as u8
    } else if tp.use_chamfer {
        (7.0 + 4.0 * breath_a).round() as u8
    } else {
        (10.0 + 6.0 * breath_a).round() as u8
    };
    paint_radial_glow(
        painter,
        pos2(
            rect.left() + rect.width() * 0.08,
            rect.top() + rect.height() * 0.06,
        ),
        (max_dim * 0.48).clamp(180.0, 520.0),
        primary_glow,
        tl_alpha,
    );

    let sec_col = match theme {
        ThemeId::AbyssalBiolume => {
            palette::mix_color(tp.accent_highlight, tp.accent_secondary, 0.40, 255)
        }
        ThemeId::ObsidianPrism => {
            palette::mix_color(tp.accent_secondary, tp.accent_primary, 0.42, 255)
        }
        ThemeId::SpatialAstralStudy | ThemeId::IonTide => {
            palette::mix_color(accent, tp.accent_secondary, 0.45, 255)
        }
        ThemeId::NeoCeladonEditorial => {
            palette::mix_color(tp.accent_secondary, tp.accent_primary, 0.45, 255)
        }
        ThemeId::SunlitConservatory => {
            palette::mix_color(tp.accent_secondary, tp.accent_primary, 0.42, 255)
        }
        ThemeId::AstrolabeLattice => {
            palette::mix_color(tp.accent_secondary, tp.accent_highlight, 0.40, 255)
        }
        ThemeId::GoldenDuskStudy => {
            palette::mix_color(tp.accent_secondary, tp.accent_primary, 0.40, 255)
        }
        ThemeId::GeminiStarcat => {
            palette::mix_color(tp.accent_secondary, tp.accent_highlight, 0.44, 255)
        }
        ThemeId::P3rReload => palette::mix_color(tp.accent_secondary, tp.accent_primary, 0.35, 255),
        ThemeId::HorizonPorcelain | ThemeId::HorizonVoid | ThemeId::TideLetterR2 => {
            palette::mix_color(tp.accent_secondary, tp.accent_highlight, 0.40, 255)
        }
        ThemeId::EndfieldIndustrial => {
            palette::mix_color(tp.accent_secondary, tp.border_glass, 0.42, 255)
        }
        ThemeId::WeaveLinenDay | ThemeId::WeaveIndigoNight => {
            palette::mix_color(tp.accent_secondary, tp.accent_warm, 0.38, 255)
        }
    };
    let br_alpha = if is_light {
        (12.0 + 5.0 * breath_b).round() as u8
    } else if tp.use_chamfer {
        (6.0 + 3.5 * breath_b).round() as u8
    } else {
        (8.0 + 5.0 * breath_b).round() as u8
    };
    paint_radial_glow(
        painter,
        pos2(
            rect.right() - rect.width() * 0.08,
            rect.bottom() - rect.height() * 0.06,
        ),
        (max_dim * 0.44).clamp(160.0, 480.0),
        sec_col,
        br_alpha,
    );

    let tr_col = match theme {
        ThemeId::AbyssalBiolume => {
            palette::mix_color(tp.accent_secondary, tp.accent_primary, 0.35, 255)
        }
        ThemeId::ObsidianPrism => {
            palette::mix_color(tp.accent_secondary, tp.accent_warm, 0.25, 255)
        }
        ThemeId::SpatialAstralStudy | ThemeId::IonTide => {
            palette::mix_color(tp.accent_primary, accent, 0.35, 255)
        }
        ThemeId::NeoCeladonEditorial => {
            palette::mix_color(tp.accent_highlight, tp.accent_secondary, 0.35, 255)
        }
        ThemeId::SunlitConservatory => {
            palette::mix_color(tp.accent_highlight, tp.accent_primary, 0.35, 255)
        }
        ThemeId::AstrolabeLattice => {
            palette::mix_color(tp.accent_primary, tp.accent_warm, 0.30, 255)
        }
        ThemeId::GoldenDuskStudy => {
            palette::mix_color(tp.accent_highlight, tp.accent_warm, 0.36, 255)
        }
        ThemeId::GeminiStarcat => {
            palette::mix_color(tp.accent_highlight, tp.accent_primary, 0.38, 255)
        }
        ThemeId::P3rReload => palette::mix_color(tp.accent_highlight, tp.decor_seal, 0.22, 255),
        ThemeId::HorizonPorcelain | ThemeId::HorizonVoid | ThemeId::TideLetterR2 => {
            palette::mix_color(tp.accent_primary, tp.accent_warm, 0.24, 255)
        }
        ThemeId::EndfieldIndustrial => {
            palette::mix_color(tp.accent_primary, tp.accent_secondary, 0.32, 255)
        }
        ThemeId::WeaveLinenDay | ThemeId::WeaveIndigoNight => {
            palette::mix_color(tp.accent_warm, tp.accent_primary, 0.35, 255)
        }
    };
    let tr_alpha = if is_light {
        (9.0 + 4.0 * breath_c).round() as u8
    } else {
        (6.0 + 3.5 * breath_c).round() as u8
    };
    paint_radial_glow(
        painter,
        pos2(
            rect.right() - rect.width() * 0.14,
            rect.top() + rect.height() * 0.10,
        ),
        (min_dim * 0.42).clamp(120.0, 340.0),
        tr_col,
        tr_alpha,
    );

    let bl_col = match theme {
        ThemeId::AbyssalBiolume => {
            palette::mix_color(tp.accent_primary, tp.accent_highlight, 0.28, 255)
        }
        ThemeId::ObsidianPrism => {
            palette::mix_color(tp.accent_primary, tp.accent_secondary, 0.35, 255)
        }
        ThemeId::SpatialAstralStudy | ThemeId::IonTide => {
            palette::mix_color(tp.semantic_info, accent, 0.30, 255)
        }
        ThemeId::NeoCeladonEditorial => {
            palette::mix_color(tp.accent_primary, tp.accent_warm, 0.18, 255)
        }
        ThemeId::SunlitConservatory => {
            palette::mix_color(tp.accent_primary, tp.accent_secondary, 0.28, 255)
        }
        ThemeId::AstrolabeLattice => {
            palette::mix_color(tp.accent_secondary, tp.accent_primary, 0.32, 255)
        }
        ThemeId::GoldenDuskStudy => {
            palette::mix_color(tp.accent_warm, tp.accent_secondary, 0.30, 255)
        }
        ThemeId::GeminiStarcat => {
            palette::mix_color(tp.semantic_info, tp.accent_secondary, 0.36, 255)
        }
        ThemeId::P3rReload => palette::mix_color(tp.accent_primary, tp.accent_secondary, 0.35, 255),
        ThemeId::HorizonPorcelain | ThemeId::HorizonVoid | ThemeId::TideLetterR2 => {
            palette::mix_color(tp.semantic_info, tp.accent_secondary, 0.32, 255)
        }
        ThemeId::EndfieldIndustrial => {
            palette::mix_color(tp.accent_secondary, tp.accent_primary, 0.28, 255)
        }
        ThemeId::WeaveLinenDay | ThemeId::WeaveIndigoNight => {
            palette::mix_color(tp.accent_primary, tp.accent_warm, 0.30, 255)
        }
    };
    let bl_alpha = if is_light {
        (9.0 + 4.0 * (1.0 - breath_a)).round() as u8
    } else {
        (6.0 + 3.0 * (1.0 - breath_a)).round() as u8
    };
    paint_radial_glow(
        painter,
        pos2(
            rect.left() + rect.width() * 0.14,
            rect.bottom() - rect.height() * 0.10,
        ),
        (min_dim * 0.38).clamp(110.0, 320.0),
        bl_col,
        bl_alpha,
    );

    // 2. 极细天球星盘 / 深海鎏金潮汐背景弧线
    let clipped = painter.with_clip_rect(rect);
    if theme == ThemeId::AstrolabeLattice {
        soul_gfx::stage_widgets::paint_astrolabe_brass_arcs(
            &clipped,
            rect,
            tp.accent_primary,
            tp.accent_secondary,
            elapsed,
        );
    }
    let arc_center_tr = pos2(rect.right() + min_dim * 0.16, rect.top() - min_dim * 0.12);
    let arc_r1 = (min_dim * 0.68).clamp(180.0, 620.0);
    let arc_r2 = arc_r1 * 0.74;
    let pts1 = arc_points(arc_center_tr, arc_r1, PI * 0.56, PI * 1.06, 44);
    let pts2 = arc_points(arc_center_tr, arc_r2, PI * 0.58, PI * 1.04, 36);
    clipped.add(Shape::line(
        pts1,
        Stroke::new(0.85_f32, palette::with_alpha(primary_glow, 18)),
    ));
    clipped.add(Shape::line(
        pts2,
        Stroke::new(0.75_f32, palette::with_alpha(tp.text_primary, 12)),
    ));

    let arc_center_bl = pos2(rect.left() - min_dim * 0.22, rect.bottom() + min_dim * 0.20);
    let arc_r3 = (min_dim * 0.62).clamp(160.0, 560.0);
    let pts3 = arc_points(arc_center_bl, arc_r3, -PI * 0.42, -PI * 0.04, 36);
    clipped.add(Shape::line(
        pts3,
        Stroke::new(0.8_f32, palette::with_alpha(sec_col, 16)),
    ));

    let dot_a_ang = PI * 0.78 + (elapsed * 0.08).sin() * 0.08;
    let dot_a = pos2(
        arc_center_tr.x + dot_a_ang.cos() * arc_r1,
        arc_center_tr.y + dot_a_ang.sin() * arc_r1,
    );
    let dot_b_ang = -PI * 0.24 + (elapsed * 0.07 + 1.2).cos() * 0.07;
    let dot_b = pos2(
        arc_center_bl.x + dot_b_ang.cos() * arc_r3,
        arc_center_bl.y + dot_b_ang.sin() * arc_r3,
    );
    let p_a = (20.0 + 16.0 * breath_a) as u8;
    let p_b = (18.0 + 14.0 * breath_b) as u8;
    clipped.circle_filled(dot_a, 3.8, palette::with_alpha(primary_glow, p_a / 2));
    clipped.circle_filled(dot_a, 1.5, palette::with_alpha(tp.text_primary, p_a));
    clipped.circle_filled(dot_b, 3.4, palette::with_alpha(sec_col, p_b / 2));
    clipped.circle_filled(dot_b, 1.3, palette::with_alpha(tp.text_primary, p_b));

    // 3. JOUSKA 8 时段自然光影微晕（MotionMode::Off / 低功耗纯白自动静默，透明度严控 <= 11% 保 AAA 可读性）
    if active_motion_mode() != MotionMode::Off && !crate::theme::is_low_power_lite_mode() {
        let hour = current_circadian_hour();
        let (sky_tint, sky_alpha, lantern_tint, lantern_alpha) =
            circadian_light_for_hour(hour, is_light);
        if sky_alpha > 0 {
            paint_radial_glow(
                &clipped,
                pos2(rect.center().x, rect.top() + rect.height() * 0.04),
                (max_dim * 0.65).clamp(220.0, 680.0),
                sky_tint,
                sky_alpha,
            );
        }
        if lantern_alpha > 0 {
            paint_radial_glow(
                &clipped,
                pos2(rect.right() - rect.width() * 0.12, rect.bottom() - rect.height() * 0.12),
                (min_dim * 0.44).clamp(150.0, 420.0),
                lantern_tint,
                lantern_alpha,
            );
        }
    }
}

/// JOUSKA 8 时段自然光影色温与暖灯微晕查询（`0..24` 时）：
/// 返回 `(sky_tint, sky_alpha <= 24, lantern_tint, lantern_alpha <= 28)`，总叠加严格 `<= 12%`。
pub fn circadian_light_for_hour(hour: u32, is_light: bool) -> (Color32, u8, Color32, u8) {
    let h = hour % 24;
    let (sky_rgb, sky_a, lantern_a): ((u8, u8, u8), u8, u8) = match h {
        // predawn (0..=4)
        0..=4 => ((38, 66, 128), if is_light { 10 } else { 14 }, if is_light { 12 } else { 24 }),
        // dawn (5..=6)
        5..=6 => ((232, 168, 124), if is_light { 18 } else { 14 }, if is_light { 14 } else { 20 }),
        // morning (7..=10)
        7..=10 => ((245, 224, 178), if is_light { 16 } else { 10 }, if is_light { 6 } else { 8 }),
        // noon (11..=13)
        11..=13 => ((214, 232, 248), if is_light { 12 } else { 8 }, 4),
        // afternoon (14..=16)
        14..=16 => ((242, 210, 164), if is_light { 16 } else { 10 }, if is_light { 8 } else { 10 }),
        // dusk (17..=18)
        17..=18 => ((238, 152, 98), if is_light { 20 } else { 16 }, if is_light { 16 } else { 22 }),
        // evening (19..=21)
        19..=21 => ((74, 108, 172), if is_light { 12 } else { 16 }, if is_light { 16 } else { 26 }),
        // midnight (22..=23)
        _ => ((32, 54, 108), if is_light { 10 } else { 16 }, if is_light { 14 } else { 28 }),
    };
    (
        Color32::from_rgb(sky_rgb.0, sky_rgb.1, sky_rgb.2),
        sky_a.min(24),
        Color32::from_rgb(0xF2, 0xBE, 0x6B),
        lantern_a.min(28),
    )
}

#[inline]
fn current_circadian_hour() -> u32 {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    // 默认东八区近似本地小时，无第三方时区依赖且纯安全 Rust
    (((secs / 3600) + 8) % 24) as u32
}

/// GPU 硬件平滑径向辉光（24 段三角扇，中心 `center_alpha` 平滑衰减至外缘 0）。
pub fn paint_radial_glow(
    painter: &Painter,
    center: Pos2,
    radius: f32,
    color: Color32,
    center_alpha: u8,
) {
    if radius <= 1.0 || center_alpha == 0 {
        return;
    }
    let segs = 28usize;
    let mut mesh = Mesh::default();
    mesh.vertices.push(Vertex {
        pos: center,
        uv: WHITE_UV,
        color: palette::with_alpha(color, center_alpha),
    });
    for i in 0..segs {
        let th = (i as f32 / segs as f32) * TAU;
        mesh.vertices.push(Vertex {
            pos: pos2(center.x + th.cos() * radius, center.y + th.sin() * radius),
            uv: WHITE_UV,
            color: Color32::TRANSPARENT,
        });
    }
    for i in 0..segs {
        let cur = 1 + i as u32;
        let next = 1 + ((i + 1) % segs) as u32;
        mesh.add_triangle(0, cur, next);
    }
    painter.add(Shape::mesh(mesh));
}

/// 绘制两端渐隐至透明的 1px 极光流光细线（横向）。
pub fn paint_fading_hairline(
    painter: &Painter,
    x0: f32,
    x1: f32,
    y: f32,
    thickness: f32,
    center_color: Color32,
) {
    if x1 - x0 < 4.0 || thickness <= 0.1 {
        return;
    }
    painter.add(build_fading_hairline_shape(
        x0,
        x1,
        y,
        thickness,
        center_color,
    ));
}

/// JOUSKA 织我 1px 虚线缝合分隔线（`6px` 虚段 + `4px` 间隙，告别死板实线）。
#[allow(dead_code)]
pub fn paint_stitch_divider(
    painter: &Painter,
    x0: f32,
    x1: f32,
    y: f32,
    tp: &ThemePalette,
) {
    if x1 - x0 < 6.0 {
        return;
    }
    let col = if tp.is_light {
        Color32::from_rgba_unmultiplied(126, 94, 64, 92)
    } else {
        Color32::from_rgba_unmultiplied(196, 176, 148, 76)
    };
    let mut x = x0;
    while x < x1 {
        let seg_end = (x + 6.0).min(x1);
        painter.line_segment([pos2(x, y), pos2(seg_end, y)], Stroke::new(1.0_f32, col));
        x += 10.0;
    }
}

/// 在当前布局流中绘制一条 JOUSKA 虚线缝合分隔线。
#[allow(dead_code)]
pub fn stitch_divider(ui: &mut Ui, tp: &ThemePalette) {
    let w = ui.available_width().max(48.0);
    let (r, _) = ui.allocate_exact_size(vec2(w, 8.0), Sense::hover());
    paint_stitch_divider(ui.painter(), r.left(), r.right(), r.center().y, tp);
}

/// Playbook v4 `G-034` / JOUSKA W3C Focus-Visible：2.5px 高对比度键盘焦点外环（对比度 `>= 3:1`）。
pub fn paint_focus_ring(painter: &Painter, rect: Rect, radius: f32, tp: &ThemePalette) {
    let focus_col = if tp.is_light {
        Color32::from_rgb(0x9A, 0x67, 0x1F)
    } else {
        tp.accent_highlight
    };
    let ring_rect = rect.expand(2.5);
    painter.rect_stroke(
        ring_rect,
        CornerRadius::same((radius + 2.0).clamp(2.0, 20.0) as u8),
        Stroke::new(2.5_f32, focus_col),
        StrokeKind::Outside,
    );
}

/// 绘制上下两端渐隐至透明的竖向极光能量细丝（用于助手气泡与抽屉左沿高光）。
#[allow(dead_code)]
pub fn paint_vertical_fading_hairline(
    painter: &Painter,
    x: f32,
    y0: f32,
    y1: f32,
    thickness: f32,
    center_color: Color32,
) {
    if y1 - y0 < 6.0 || thickness <= 0.1 {
        return;
    }
    let half = thickness * 0.5;
    let ym = (y0 + y1) * 0.5;
    let edge = Color32::TRANSPARENT;
    let mut mesh = Mesh::default();
    mesh.vertices.push(Vertex {
        pos: pos2(x - half, y0),
        uv: WHITE_UV,
        color: edge,
    });
    mesh.vertices.push(Vertex {
        pos: pos2(x + half, y0),
        uv: WHITE_UV,
        color: edge,
    });
    mesh.vertices.push(Vertex {
        pos: pos2(x - half, ym),
        uv: WHITE_UV,
        color: center_color,
    });
    mesh.vertices.push(Vertex {
        pos: pos2(x + half, ym),
        uv: WHITE_UV,
        color: center_color,
    });
    mesh.vertices.push(Vertex {
        pos: pos2(x - half, y1),
        uv: WHITE_UV,
        color: edge,
    });
    mesh.vertices.push(Vertex {
        pos: pos2(x + half, y1),
        uv: WHITE_UV,
        color: edge,
    });
    mesh.add_triangle(0, 1, 3);
    mesh.add_triangle(0, 3, 2);
    mesh.add_triangle(2, 3, 5);
    mesh.add_triangle(2, 5, 4);
    painter.add(Shape::mesh(mesh));
}

pub(crate) fn build_fading_hairline_shape(
    x0: f32,
    x1: f32,
    y: f32,
    thickness: f32,
    center_color: Color32,
) -> Shape {
    let half = thickness * 0.5;
    let xm = (x0 + x1) * 0.5;
    let edge = Color32::TRANSPARENT;
    let mut mesh = Mesh::default();
    mesh.vertices.push(Vertex {
        pos: pos2(x0, y - half),
        uv: WHITE_UV,
        color: edge,
    });
    mesh.vertices.push(Vertex {
        pos: pos2(xm, y - half),
        uv: WHITE_UV,
        color: center_color,
    });
    mesh.vertices.push(Vertex {
        pos: pos2(x1, y - half),
        uv: WHITE_UV,
        color: edge,
    });
    mesh.vertices.push(Vertex {
        pos: pos2(x0, y + half),
        uv: WHITE_UV,
        color: edge,
    });
    mesh.vertices.push(Vertex {
        pos: pos2(xm, y + half),
        uv: WHITE_UV,
        color: center_color,
    });
    mesh.vertices.push(Vertex {
        pos: pos2(x1, y + half),
        uv: WHITE_UV,
        color: edge,
    });
    mesh.add_triangle(0, 1, 4);
    mesh.add_triangle(0, 4, 3);
    mesh.add_triangle(1, 2, 5);
    mesh.add_triangle(1, 5, 4);
    Shape::mesh(mesh)
}

/// 构建严格圆角矩形轮廓的竖向双色微渐变 GPU Mesh（凸多边形三角扇，圆角平滑零尖角溢出）。
fn build_rounded_vertical_gradient_shape(
    rect: Rect,
    radius: f32,
    top_color: Color32,
    bot_color: Color32,
) -> Shape {
    let w = rect.width();
    let h = rect.height();
    let r = radius.clamp(0.0, (w * 0.5).min(h * 0.5));
    if w < 4.0 || h < 4.0 {
        return Shape::rect_filled(rect, CornerRadius::same(r.round() as u8), top_color);
    }

    let segs_per_corner = if r > 1.5 { 5usize } else { 1usize };
    let mut perimeter = Vec::with_capacity(segs_per_corner * 4 + 4);

    let corners = [
        (pos2(rect.right() - r, rect.top() + r), -FRAC_PI_2, 0.0_f32),
        (
            pos2(rect.right() - r, rect.bottom() - r),
            0.0_f32,
            FRAC_PI_2,
        ),
        (pos2(rect.left() + r, rect.bottom() - r), FRAC_PI_2, PI),
        (pos2(rect.left() + r, rect.top() + r), PI, PI + FRAC_PI_2),
    ];

    for (cc, a0, a1) in corners {
        for i in 0..=segs_per_corner {
            let t = i as f32 / segs_per_corner as f32;
            let a = a0 + (a1 - a0) * t;
            perimeter.push(pos2(cc.x + a.cos() * r, cc.y + a.sin() * r));
        }
    }

    let [tr, tg, tb, ta] = top_color.to_srgba_unmultiplied();
    let [br, bg, bb, ba] = bot_color.to_srgba_unmultiplied();
    let lerp_col = |t: f32| -> Color32 {
        let k = t.clamp(0.0, 1.0);
        let inv = 1.0 - k;
        Color32::from_rgba_unmultiplied(
            (tr as f32 * inv + br as f32 * k).round() as u8,
            (tg as f32 * inv + bg as f32 * k).round() as u8,
            (tb as f32 * inv + bb as f32 * k).round() as u8,
            (ta as f32 * inv + ba as f32 * k).round() as u8,
        )
    };

    let mut mesh = Mesh::default();
    let center = rect.center();
    mesh.vertices.push(Vertex {
        pos: center,
        uv: WHITE_UV,
        color: lerp_col(0.5),
    });

    let inv_h = 1.0 / h.max(1.0);
    for &pt in &perimeter {
        let ty = (pt.y - rect.top()) * inv_h;
        mesh.vertices.push(Vertex {
            pos: pt,
            uv: WHITE_UV,
            color: lerp_col(ty),
        });
    }

    let n = perimeter.len();
    for i in 0..n {
        let cur = 1 + i as u32;
        let next = 1 + ((i + 1) % n) as u32;
        mesh.add_triangle(0, cur, next);
    }

    Shape::mesh(mesh)
}

fn build_pill_tray_shapes(rect: Rect, radius: f32, accent: Color32) -> Vec<Shape> {
    if rect.width() <= 1.0 || rect.height() <= 1.0 {
        return Vec::new();
    }
    let tp = active_palette();
    let mut shapes = Vec::with_capacity(6);

    // ST-LG-2 / LG-001: 页签托盘严格以 tp.use_chamfer 为单一形状开关，圆角/液璃模式下零切角
    if tp.use_chamfer {
        if tp.id == ThemeId::AstrolabeLattice {
            let cut = (rect.height() * 0.24).clamp(4.0, 6.0);
            let mut st = SdfSurfaceStyle::from_theme(
                &tp,
                None,
                Some(tp.bg_tray),
                Some(accent),
                None,
                false,
                None,
            );
            st.shape = soul_gfx::ClipShape::Chamfer45 {
                corners: [cut, cut, cut, cut],
            };
            st.border_width = 0.8;
            st.border_color = palette::with_alpha(tp.accent_primary, 132);
            st.double_border_inset = 0.0;
            st.shadow_blur = 0.0;
            st.shadow_color = Color32::TRANSPARENT;
            st.refraction_strength = 0.0;
            st.blur_layer = soul_gfx::BlurSourceLayer::None;
            shapes.extend(soul_gfx::build_sdf_surface_shapes(rect, &st));
        } else {
            let cut = (rect.height() * 0.24).clamp(4.0, 8.0);
            let mut st = SdfSurfaceStyle::from_theme(
                &tp,
                None,
                Some(tp.bg_tray),
                Some(accent),
                None,
                false,
                None,
            );
            st.shape = soul_gfx::ClipShape::Chamfer45 {
                corners: [2.0, cut, 2.0, cut],
            };
            st.border_width = 0.9;
            st.border_color = palette::mix_color(tp.hairline, accent, 0.22, 168);
            st.shadow_blur = 0.0;
            st.shadow_color = Color32::TRANSPARENT;
            st.refraction_strength = 0.0;
            st.blur_layer = soul_gfx::BlurSourceLayer::None;
            shapes.extend(soul_gfx::build_sdf_surface_shapes(rect, &st));
        }
    } else if matches!(
        tp.id,
        ThemeId::NeoCeladonEditorial | ThemeId::SunlitConservatory
    ) {
        // 03 天青宋韵 & 08 白昼温室：极清雅宣纸/手账页签基条 + 0.7px 乌丝栏底线
        let max_r = if tp.id == ThemeId::NeoCeladonEditorial {
            4.0_f32
        } else {
            6.0_f32
        };
        let cr = CornerRadius::same(radius.clamp(0.0, max_r).round() as u8);
        shapes.push(Shape::rect_filled(
            rect,
            cr,
            palette::with_alpha(tp.surface_2, 148),
        ));
        shapes.push(Shape::line_segment(
            [
                pos2(rect.left() + 2.0, rect.bottom() - 0.5),
                pos2(rect.right() - 2.0, rect.bottom() - 0.5),
            ],
            Stroke::new(0.7_f32, palette::with_alpha(tp.hairline, 195)),
        ));
    } else {
        // 全部圆角 / 液璃模式：通透圆角磨砂托盘（零切角）
        let eff_r = radius.clamp(0.0, rect.height() * 0.5);
        let r_u8 = eff_r.round() as u8;
        let cr = CornerRadius::same(r_u8);
        let [_, _, _, alpha] = tp.bg_tray.to_srgba_unmultiplied();
        let top_col = palette::shift_rgb(tp.bg_tray, -2, -2, -1, alpha);
        let bot_col = palette::shift_rgb(tp.bg_tray, 3, 4, 7, alpha);
        shapes.push(build_rounded_vertical_gradient_shape(
            rect, eff_r, top_col, bot_col,
        ));

        let border = palette::mix_color(tp.border_glass, accent, 0.22, 142);
        shapes.push(Shape::rect_stroke(
            rect,
            cr,
            Stroke::new(1.0_f32, border),
            StrokeKind::Inside,
        ));

        if rect.width() > 28.0 && rect.height() > 10.0 {
            let inset = (eff_r * 0.72).min(rect.width() * 0.2);
            shapes.push(build_fading_hairline_shape(
                rect.left() + inset,
                rect.right() - inset,
                rect.bottom() - 0.8,
                1.0,
                palette::mix_color(tp.specular_rim, accent, 0.28, 46),
            ));
        }
    }

    shapes
}

fn build_glass_panel_shapes(
    rect: Rect,
    radius: f32,
    fill: Color32,
    accent: Color32,
    top_shimmer: bool,
) -> Vec<Shape> {
    if rect.width() <= 1.0 || rect.height() <= 1.0 {
        return Vec::new();
    }
    let tp = active_palette();
    let eff_fill = resolve_themed_fill(fill);
    let radius_override = if radius <= 0.5 || (radius - 14.0).abs() < 0.6 {
        None
    } else {
        Some(radius)
    };
    let acc = if top_shimmer { Some(accent) } else { None };
    let mut style = SdfSurfaceStyle::from_theme(
        &tp,
        radius_override,
        Some(eff_fill),
        acc,
        None,
        top_shimmer,
        None,
    );
    if crate::ion::active(&tp)
        && !crate::theme::is_low_power_lite_mode()
        && !crate::ion::is_focus_solid_canvas(crate::theme::active_ion_window_mode())
        && active_motion_mode() != MotionMode::Off
    {
        style = style.with_inner_l1_glass(&tp, 0.88);
        style.shape = soul_gfx::ClipShape::Chamfer45 {
            corners: [9.0, 2.0, 9.0, 2.0],
        };
        if !tp.is_light {
            let [tr, tg, tb, ta] = style.fill_top.to_srgba_unmultiplied();
            let [br, bg, bb, ba] = style.fill_bottom.to_srgba_unmultiplied();
            style.fill_top = Color32::from_rgba_unmultiplied(tr, tg, tb, ta.min(182));
            style.fill_bottom = Color32::from_rgba_unmultiplied(br, bg, bb, ba.min(182));
        }
        style.caustic_gain = 0.82;
        style.ion_tactical_ticks = 0.85;
        style.dual_rail_glow = 0.22;
    } else {
        style = apply_embedded_relief(style, &tp);
    }
    soul_gfx::build_sdf_surface_shapes(rect, &style)
}

/// 统一主题光学容器卡片（完整响应七大表面材质工艺 `SurfaceStyleOverride` 与 `paint_surface_style_craft_overlay`）
#[allow(dead_code)]
pub fn glass_card(ui: &mut Ui, accent: Option<Color32>, add_contents: impl FnOnce(&mut Ui)) {
    let tp = active_palette();
    let eff_surface = crate::theme::active_effective_surface_style(&tp);
    let bg_slot = ui.painter().add(Shape::Noop);
    let inner = Frame::NONE
        .inner_margin(Margin::same(14))
        .show(ui, add_contents);
    let rect = inner.response.rect;
    let fill = accent
        .map(|c| palette::mix_color(tp.bg_card, c, 0.05, if tp.is_light { 236 } else { 220 }))
        .unwrap_or_else(|| {
            palette::with_alpha(tp.bg_glass_strong, if tp.is_light { 234 } else { 208 })
        });
    let hover_pos = ui
        .ctx()
        .input(|i| i.pointer.hover_pos())
        .filter(|&m| rect.expand(56.0).contains(m));
    let mut style = crate::theme::with_active_theme_overrides(|ov| {
        SdfSurfaceStyle::from_theme_with_overrides(
            &tp,
            ov,
            None,
            Some(fill),
            accent,
            None,
            false,
            hover_pos,
        )
    });
    if !tp.is_light && !tp.use_chamfer && hover_pos.is_none_or(|m| !rect.contains(m)) {
        style.border_color = palette::with_alpha(tp.hairline, 68);
        style.border_width = style.border_width.min(0.85);
    }
    // LG-002 光学纠偏：内嵌卡片采用磨砂浮雕面，零二次模糊折射与大外影
    style = apply_embedded_relief(style, &tp);
    soul_gfx::paint_sdf_surface_into_slot(ui.painter(), bg_slot, rect, &style);
    let elapsed = ui.ctx().input(|i| i.time as f32);
    soul_gfx::stage_widgets::paint_surface_style_craft_overlay(
        ui.painter(),
        rect,
        &tp,
        eff_surface,
        elapsed,
    );
}

/// 旗舰级顶栏导航按钮（随 `font_scale` 自适应撑开，全面接入八曜主题变形系统）
pub fn nav_pill_button(
    ui: &mut Ui,
    icon: IconKind,
    label: &str,
    active: bool,
    accent: Color32,
    elapsed: f32,
) -> Response {
    let tp = active_palette();
    let s = font_scale();
    let fsize = scaled_px(12.0);
    let font = if active {
        FontId::new(fsize, bold_family_for(ui.ctx()))
    } else {
        FontId::proportional(fsize)
    };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, Color32::PLACEHOLDER);
    let icon_sz = (13.5 * s).clamp(11.5, 17.0);
    let pad_l = 9.5_f32;
    let gap = 5.5_f32;
    let pad_r = 10.5_f32;
    let w = (pad_l + icon_sz + gap + galley.size().x + pad_r).ceil();
    let h = (galley.size().y + 12.0).max(28.0 * s).ceil();

    let (rect, response) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let hov = ui_motion::animate_bool(
        ui.ctx(),
        response.id.with("nav_hov"),
        response.hovered(),
        0.14,
    );
    let act = ui_motion::animate_bool(ui.ctx(), response.id.with("nav_act"), active, 0.18);

    if ui.is_rect_visible(rect) {
        let rect = visual_press_rect(
            ui.ctx(),
            response.id.with("nav_press"),
            rect,
            response.is_pointer_button_down_on(),
        );
        let p = ui.painter();
        paint_themed_control_surface(
            p,
            rect,
            &tp,
            ControlRole::NavItem,
            accent,
            active,
            response.hovered(),
            None,
        );
        if response.has_focus() {
            paint_focus_ring(p, rect, tp.chip_radius() as f32, &tp);
        }
        let hover_pos = ui.ctx().input(|i| i.pointer.hover_pos());
        paint_cursor_gleam(p, rect, accent, hover_pos, hov, tp.is_light);

        let icon_mix = (act + 0.58 * hov * (1.0 - act)).clamp(0.0, 1.0);
        let icon_col = palette::mix_color(tp.text_secondary, accent, icon_mix, 255);
        let text_col = if active {
            if tp.is_light {
                accent
            } else {
                tp.text_primary
            }
        } else {
            palette::mix_color(
                tp.text_secondary,
                tp.text_primary,
                (hov * 0.85 + act).clamp(0.0, 1.0),
                255,
            )
        };

        let content_cy = rect.center().y - 1.0;
        let icon_center = pos2(rect.left() + pad_l + icon_sz * 0.5, content_cy);
        paint_icon(p, icon_center, icon_sz, icon, icon_col, elapsed);

        let text_pos = pos2(
            rect.left() + pad_l + icon_sz + gap,
            content_cy - galley.size().y * 0.5,
        );
        p.galley(text_pos, galley, text_col);
    }

    response
}

/// 精确测量单个顶栏弹簧导航胶囊的真实宽度（与 `nav_pill_button_in_tray` 100% 同源公式，零漂移）。
pub fn measure_nav_pill_in_tray_width(ui: &Ui, label: &str, active: bool, compact: bool) -> f32 {
    let s = font_scale();
    let font_sz = scaled_px(if compact { 11.5 } else { 12.0 });
    let font = if active {
        FontId::new(font_sz, bold_family_for(ui.ctx()))
    } else {
        FontId::proportional(font_sz)
    };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, Color32::WHITE);
    let icon_sz = (if compact { 12.5_f32 } else { 13.5_f32 } * s).clamp(11.0, 17.0);
    let pad_l = if compact { 7.0_f32 } else { 9.5_f32 };
    let gap = if compact { 4.2_f32 } else { 5.5_f32 };
    let pad_r = if compact { 7.5_f32 } else { 10.0_f32 };
    (pad_l + icon_sz + gap + galley.size().x + pad_r).ceil()
}

/// 精确测量 `action_pill_button` 的真实宽度（与绘制路径 100% 同源）。
pub fn measure_action_pill_width(ui: &Ui, has_icon: bool, label: &str, primary: bool) -> f32 {
    let s = font_scale();
    let fsize = scaled_px(12.5);
    let font = if primary {
        FontId::new(fsize, bold_family_for(ui.ctx()))
    } else {
        FontId::proportional(fsize)
    };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, Color32::WHITE);
    let icon_sz = if has_icon {
        (13.5 * s).clamp(11.5, 17.0)
    } else {
        0.0
    };
    let gap = if has_icon && !label.is_empty() {
        6.0_f32
    } else {
        0.0
    };
    let pad_x = if label.is_empty() { 8.0_f32 } else { 11.5_f32 };
    (pad_x * 2.0 + icon_sz + gap + galley.size().x).ceil()
}

/// 顶栏弹簧滑动胶囊专用导航按钮（激活底板由外层流体弹簧指示器统一绘制，悬停走八曜主题变形系统）。
pub fn nav_pill_button_in_tray(
    ui: &mut Ui,
    icon: IconKind,
    label: &str,
    active: bool,
    accent: Color32,
    compact: bool,
    elapsed: f32,
) -> Response {
    let tp = active_palette();
    let s = font_scale();
    let font_sz = scaled_px(if compact { 11.5 } else { 12.0 });
    let font = if active {
        FontId::new(font_sz, bold_family_for(ui.ctx()))
    } else {
        FontId::proportional(font_sz)
    };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, Color32::PLACEHOLDER);
    let icon_sz = (if compact { 12.5_f32 } else { 13.5_f32 } * s).clamp(11.0, 17.0);
    let pad_l = if compact { 7.0_f32 } else { 9.5_f32 };
    let gap = if compact { 4.2_f32 } else { 5.5_f32 };
    let pad_r = if compact { 7.5_f32 } else { 10.0_f32 };
    let w = (pad_l + icon_sz + gap + galley.size().x + pad_r).ceil();
    let h = (galley.size().y + 12.0).max(28.0 * s).ceil();

    let (rect, response) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let hov = ui_motion::animate_bool(
        ui.ctx(),
        response.id.with("tnav_hov"),
        response.hovered(),
        0.14,
    );
    let act = ui_motion::animate_bool(ui.ctx(), response.id.with("tnav_act"), active, 0.16);

    if ui.is_rect_visible(rect) {
        let rect = visual_press_rect(
            ui.ctx(),
            response.id.with("tnav_press"),
            rect,
            response.is_pointer_button_down_on(),
        );
        let p = ui.painter();
        // 非激活态悬停时按七曜主题变形系统绘制悬停指示，激活态由外层弹簧槽统一承托
        if !active && response.hovered() {
            paint_themed_control_surface(
                p,
                rect,
                &tp,
                ControlRole::NavItem,
                accent,
                false,
                true,
                None,
            );
        }
        if response.has_focus() {
            paint_focus_ring(p, rect, tp.chip_radius() as f32, &tp);
        }
        let hover_pos = ui.ctx().input(|i| i.pointer.hover_pos());
        paint_cursor_gleam(p, rect, accent, hover_pos, hov, tp.is_light);

        let icon_mix = (act + 0.58 * hov * (1.0 - act)).clamp(0.0, 1.0);
        let icon_col = palette::mix_color(tp.text_secondary, accent, icon_mix, 255);
        let text_col = if active {
            if tp.is_light {
                accent
            } else {
                tp.text_primary
            }
        } else {
            palette::mix_color(
                tp.text_secondary,
                tp.text_primary,
                (hov * 0.85 + act).clamp(0.0, 1.0),
                255,
            )
        };

        let content_cy = rect.center().y - 1.0;
        let icon_center = pos2(rect.left() + pad_l + icon_sz * 0.5, content_cy);
        paint_icon(p, icon_center, icon_sz, icon, icon_col, elapsed);

        let text_pos = pos2(
            rect.left() + pad_l + icon_sz + gap,
            content_cy - galley.size().y * 0.5,
        );
        p.galley(text_pos, galley, text_col);
    }

    response
}

/// 将流体弹簧滑动激活指示器写入预留槽位（全面按七曜主题变形系统切换：玄曜光条 / 宣纸底线 / 星象菱框 / 液璃胶囊）。
pub fn paint_spring_nav_capsule_into_slot(
    painter: &Painter,
    slot: egui::layers::ShapeIdx,
    rect: Rect,
    accent: Color32,
) {
    if rect.width() < 8.0 || rect.height() < 8.0 {
        painter.set(slot, Shape::Noop);
        return;
    }
    let tp = active_palette();
    let shapes = build_themed_control_surface_shapes(
        rect,
        &tp,
        ControlRole::NavItem,
        accent,
        true,
        false,
        None,
    );
    painter.set(slot, Shape::Vec(shapes));
}

/// 旗舰级操作按钮（全面按八曜主题变形系统切换轮廓骨相，自适应字号缩放，保持原签名 100% 兼容）
pub fn action_pill_button(
    ui: &mut Ui,
    icon: Option<IconKind>,
    label: &str,
    accent: Color32,
    primary: bool,
    elapsed: f32,
) -> Response {
    action_pill_button_enabled(ui, icon, label, accent, primary, true, elapsed)
}

pub fn action_pill_button_enabled(
    ui: &mut Ui,
    icon: Option<IconKind>,
    label: &str,
    accent: Color32,
    primary: bool,
    enabled: bool,
    elapsed: f32,
) -> Response {
    let tp = active_palette();
    let s = font_scale();
    let fsize = scaled_px(12.5);
    let font = if primary {
        FontId::new(fsize, bold_family_for(ui.ctx()))
    } else {
        FontId::proportional(fsize)
    };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, Color32::PLACEHOLDER);
    let icon_sz = if icon.is_some() {
        (13.5 * s).clamp(11.5, 17.0)
    } else {
        0.0
    };
    let gap = if icon.is_some() && !label.is_empty() {
        6.0_f32
    } else {
        0.0
    };
    let pad_x = if label.is_empty() { 8.0_f32 } else { 11.5_f32 };
    let w = (pad_x * 2.0 + icon_sz + gap + galley.size().x).ceil();
    let h = (galley.size().y + 12.0).max(28.0 * s).ceil();

    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(vec2(w, h), sense);
    if enabled && response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let hov = ui_motion::animate_bool(
        ui.ctx(),
        response.id.with("act_hov"),
        response.hovered(),
        ui_motion::ION_FEEDBACK_SEC,
    );
    let draw_rect = visual_press_rect(
        ui.ctx(),
        response.id,
        rect,
        enabled && response.is_pointer_button_down_on(),
    );

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let hover_pos = ui.ctx().input(|i| i.pointer.hover_pos());
        if crate::theme::is_tide_arc_shell() && !crate::ion::active(&tp) {
            if primary && enabled && icon.is_none() {
                return primary_button(ui, &tp, label, accent);
            }
            // TideArc 蓝图纸面按钮：主操作为切角实心高对比，次操作为干净无套娃扁平纸面（G-053）
            let tokens = crate::tide_r2::ArcBlueprintTokens::from_palette(
                &tp,
                tp.id == ThemeId::TideLetterR2,
            );
            let paint_accent = if enabled { accent } else { tokens.hairline_muted };
            if primary && enabled {
                let cut = (draw_rect.height() * 0.22).clamp(4.0, 6.5);
                let fg = crate::theme::contrast_on(paint_accent);
                let bg = palette::mix_color(paint_accent, fg, 0.12 * hov, 255);
                p.add(Shape::convex_polygon(
                    vec![
                        draw_rect.left_top(),
                        draw_rect.right_top(),
                        pos2(draw_rect.right() - cut, draw_rect.bottom()),
                        draw_rect.left_bottom(),
                    ],
                    bg,
                    Stroke::NONE,
                ));
                paint_cursor_gleam(p, draw_rect, fg, hover_pos, hov, tp.is_light);
                let mut cursor_x = draw_rect.left() + pad_x;
                if let Some(kind) = icon {
                    let ic = pos2(cursor_x + icon_sz * 0.5, draw_rect.center().y);
                    paint_icon(p, ic, icon_sz, kind, fg, elapsed);
                    cursor_x += icon_sz + gap;
                }
                if !label.is_empty() {
                    p.galley(
                        pos2(cursor_x, draw_rect.center().y - galley.size().y * 0.5),
                        galley,
                        fg,
                    );
                }
            } else {
                let bg = if !enabled {
                    palette::with_alpha(tokens.paper, 180)
                } else if response.hovered() {
                    tokens.hover_tint
                } else {
                    tokens.surface_clean
                };
                let border = if !enabled {
                    palette::with_alpha(tokens.hairline_muted, 110)
                } else if response.hovered() {
                    paint_accent
                } else {
                    palette::with_alpha(tokens.hairline_muted, 165)
                };
                p.rect_filled(draw_rect, CornerRadius::same(1), bg);
                if enabled {
                    paint_cursor_gleam(p, draw_rect, paint_accent, hover_pos, hov, tp.is_light);
                }
                p.rect_stroke(draw_rect, CornerRadius::same(1), Stroke::new(1.0_f32, border), StrokeKind::Inside);
                let fg = if !enabled {
                    tokens.hairline_muted
                } else if response.hovered() {
                    paint_accent
                } else {
                    tokens.ink_primary
                };
                let mut cursor_x = rect.left() + pad_x;
                if let Some(kind) = icon {
                    let ic = pos2(cursor_x + icon_sz * 0.5, rect.center().y);
                    paint_icon(p, ic, icon_sz, kind, fg, elapsed);
                    cursor_x += icon_sz + gap;
                }
                if !label.is_empty() {
                    p.galley(
                        pos2(cursor_x, rect.center().y - galley.size().y * 0.5),
                        galley,
                        fg,
                    );
                }
            }
            return response;
        }
        if crate::ion::active(&tp) && enabled {
            let fg = paint_ion_liquid_pill(
                p,
                draw_rect,
                &tp,
                accent,
                primary,
                response.hovered(),
                response.is_pointer_button_down_on(),
                None,
            );
            let mut x = draw_rect.left() + pad_x;
            if let Some(kind) = icon {
                paint_icon(
                    p,
                    pos2(x + icon_sz * 0.5, draw_rect.center().y),
                    icon_sz,
                    kind,
                    fg,
                    elapsed,
                );
                x += icon_sz + gap;
            }
            if !label.is_empty() {
                p.galley(
                    pos2(x, draw_rect.center().y - galley.size().y * 0.5),
                    galley,
                    fg,
                );
            }
            if response.has_focus() {
                paint_focus_ring(p, rect, (rect.height() * 0.46).min(16.0), &tp);
            }
            return response;
        }
        if crate::ion::active(&tp) && primary && enabled {
            let fg = crate::ion::key(p, rect, accent, hov, response.is_pointer_button_down_on());
            let mut x = rect.left() + pad_x;
            if let Some(kind) = icon {
                paint_icon(
                    p,
                    pos2(x + icon_sz * 0.5, rect.center().y),
                    icon_sz,
                    kind,
                    fg,
                    elapsed,
                );
                x += icon_sz + gap;
            }
            if !label.is_empty() {
                p.galley(pos2(x, rect.center().y - galley.size().y * 0.5), galley, fg);
            }
            return response;
        }
        // 终末纪元 · Endfield 主 CTA：高对比实心斜切钮 + 基于实底背景动态计算的 WCAG 对比前景文字
        if tp.id == ThemeId::EndfieldIndustrial && primary && enabled && accent != tp.semantic_err && accent != tp.seal_red {
            let cut = (rect.height() * 0.28).clamp(4.0, 8.0);
            let bg = if response.hovered() {
                palette::mix_color(accent, Color32::WHITE, 0.14, 255)
            } else {
                accent
            };
            let fg = crate::theme::contrast_on(bg);
            let pts = soul_gfx::fallback_cpu::build_shape_perimeter_points(
                rect,
                soul_gfx::ClipShape::Chamfer45 {
                    corners: [2.0, cut, 2.0, cut],
                },
            );
            p.add(Shape::convex_polygon(pts, bg, Stroke::NONE));
            let mut cursor_x = rect.left() + pad_x;
            if let Some(kind) = icon {
                let ic = pos2(cursor_x + icon_sz * 0.5, rect.center().y);
                paint_icon(p, ic, icon_sz, kind, fg, elapsed);
                cursor_x += icon_sz + gap;
            }
            if !label.is_empty() {
                p.galley(
                    pos2(cursor_x, rect.center().y - galley.size().y * 0.5),
                    galley,
                    fg,
                );
            }
            return response;
        }
        let role = if primary {
            if accent == tp.semantic_err || accent == tp.seal_red {
                ControlRole::DangerCta
            } else {
                ControlRole::PrimaryCta
            }
        } else {
            ControlRole::Standard
        };
        let paint_accent = if enabled { accent } else { tp.text_muted };
        paint_themed_control_surface(
            p,
            draw_rect,
            &tp,
            role,
            paint_accent,
            primary && enabled,
            response.hovered(),
            None,
        );
        if enabled {
            paint_cursor_gleam(p, draw_rect, paint_accent, hover_pos, hov, tp.is_light);
        }

        let mut cursor_x = draw_rect.left() + pad_x;
        if let Some(kind) = icon {
            let ic = pos2(cursor_x + icon_sz * 0.5, draw_rect.center().y);
            let icon_col = if !enabled {
                tp.text_muted
            } else if primary {
                if tp.is_light {
                    accent
                } else {
                    palette::mix_color(accent, tp.text_primary, 0.18 * hov, 255)
                }
            } else {
                palette::mix_color(tp.text_secondary, accent, 0.30 + 0.70 * hov, 255)
            };
            paint_icon(p, ic, icon_sz, kind, icon_col, elapsed);
            cursor_x += icon_sz + gap;
        }
        if !label.is_empty() {
            let text_col = if !enabled {
                tp.text_muted
            } else if primary {
                if tp.is_light {
                    accent
                } else {
                    tp.text_primary
                }
            } else {
                palette::mix_color(tp.text_secondary, tp.text_primary, 0.55 + 0.45 * hov, 255)
            };
            p.galley(
                pos2(cursor_x, draw_rect.center().y - galley.size().y * 0.5),
                galley,
                text_col,
            );
        }
        if response.has_focus() {
            paint_focus_ring(p, rect, tp.chip_radius() as f32, &tp);
        }
    }

    response
}

fn render_status_beacon_inner(
    ui: &mut Ui,
    label: &str,
    color: Color32,
    pulsing: bool,
    elapsed: f32,
    clickable: bool,
) -> Response {
    let tp = active_palette();
    let s = font_scale();
    let font = FontId::proportional(scaled_px(type_scale::CAPTION));
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, Color32::PLACEHOLDER);
    let w = (10.0 + 10.0 + 6.0 + galley.size().x + 11.0).ceil();
    let h = (galley.size().y + 10.0).max(26.0 * s).ceil();
    let sense = if clickable {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(vec2(w, h), sense);
    if clickable && response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let radius_hint = if tp.is_light {
            Some(4.0)
        } else if tp.use_chamfer {
            None
        } else {
            Some(13.0)
        };
        paint_themed_control_surface(
            p,
            rect,
            &tp,
            ControlRole::Standard,
            color,
            pulsing,
            clickable && response.hovered(),
            radius_hint,
        );

        let dot_c = pos2(rect.left() + 14.0, rect.center().y);
        if pulsing {
            let phase = ui_motion::motion_pulse(elapsed as f64, 2.6);
            let halo_r = 5.0 + phase * 2.8;
            let halo_a = (76.0 * (1.0 - phase * 0.65)) as u8;
            p.circle_filled(dot_c, halo_r, palette::with_alpha(color, halo_a));
        } else {
            p.circle_filled(dot_c, 4.8, palette::with_alpha(color, 38));
        }
        p.circle_filled(dot_c, 3.1, color);
        let glint = if tp.is_light {
            tp.surface_4
        } else {
            tp.text_primary
        };
        p.circle_filled(dot_c + vec2(-0.7, -0.7), 1.0, glint);

        let text_col = if tp.is_light {
            palette::mix_color(tp.text_primary, color, 0.30, 255)
        } else {
            palette::mix_color(tp.text_primary, color, 0.28, 255)
        };
        p.galley(
            pos2(rect.left() + 24.0, rect.center().y - galley.size().y * 0.5),
            galley,
            text_col,
        );
    }

    response
}

/// 呼吸发光状态胶囊（左侧脉冲光点 + 七曜主题自适应表面标签）
pub fn status_beacon(ui: &mut Ui, label: &str, color: Color32, pulsing: bool, elapsed: f32) {
    let _ = render_status_beacon_inner(ui, label, color, pulsing, elapsed, false);
}

/// 可点击呼吸发光状态胶囊按钮（供顶栏内核状态唤起 L2 双光轨诊断弹窗，七曜自动变形）
#[cfg(test)]
pub fn status_beacon_button(
    ui: &mut Ui,
    label: &str,
    color: Color32,
    pulsing: bool,
    elapsed: f32,
) -> Response {
    render_status_beacon_inner(ui, label, color, pulsing, elapsed, true)
}

/// 平滑抗锯齿发光环形仪表（支持任意 0.0..=1.0 比例、中心主值与标题，双世界自适应）
pub fn paint_metric_ring(
    painter: &Painter,
    center: Pos2,
    radius: f32,
    ratio: f32,
    color: Color32,
    thickness: f32,
    title: &str,
    value: &str,
) {
    let tp = active_palette();
    let clamped = ratio.clamp(0.0, 1.0);
    let r = radius.max(12.0);
    let th = thickness.clamp(2.0, r * 0.45);

    painter.circle_stroke(
        center,
        r,
        Stroke::new(th, palette::with_alpha(tp.border_glass, 145)),
    );

    if clamped > 0.005 {
        let start = -FRAC_PI_2;
        let end = start + clamped * TAU;
        let segs = ((clamped * 48.0).ceil() as usize).clamp(8, 56);
        let pts = arc_points(center, r, start, end, segs);

        painter.add(Shape::line(
            pts.clone(),
            Stroke::new(th + 4.2, palette::with_alpha(color, 36)),
        ));
        painter.add(Shape::line(pts.clone(), Stroke::new(th, color)));

        if let Some(&tip) = pts.last() {
            painter.circle_filled(tip, th * 0.95, palette::with_alpha(color, 80));
            painter.circle_filled(tip, th * 0.52, tp.text_primary);
        }
    }

    let val_sz = (r * 0.40).clamp(type_scale::MICRO, 18.0);
    let title_sz = (r * 0.25).clamp(type_scale::MICRO, type_scale::CAPTION);
    painter.text(
        center + vec2(0.0, -r * 0.14),
        Align2::CENTER_CENTER,
        value,
        FontId::new(val_sz, bold_family_for(painter.ctx())),
        tp.text_primary,
    );
    painter.text(
        center + vec2(0.0, r * 0.28),
        Align2::CENTER_CENTER,
        title,
        FontId::proportional(title_sz),
        tp.text_muted,
    );
}

/// 带柔和渐变面积填充与末端发光点的实时火花折线图
pub fn paint_sparkline(painter: &Painter, rect: Rect, values: &[f32], color: Color32) {
    if rect.width() < 8.0 || rect.height() < 6.0 {
        return;
    }
    let tp = active_palette();

    let mid_y = rect.center().y;
    painter.line_segment(
        [pos2(rect.left(), mid_y), pos2(rect.right(), mid_y)],
        Stroke::new(0.75_f32, palette::with_alpha(tp.border_glass, 88)),
    );

    if values.len() < 2 {
        // Playbook v4 G-063 / 盲审定稿 #2：待采样/离线状态严禁绘制伪曲线或实心满线，改绘 1px 虚线基线
        let y = rect.bottom() - 5.0;
        let dash_col = palette::with_alpha(tp.text_muted, 138);
        let mut x = rect.left() + 2.0;
        let end_x = rect.right() - 2.0;
        while x < end_x {
            let seg = (x + 5.0).min(end_x);
            painter.line_segment([pos2(x, y), pos2(seg, y)], Stroke::new(1.0_f32, dash_col));
            x += 9.0;
        }
        return;
    }

    let mut min_v = f32::INFINITY;
    let mut max_v = f32::NEG_INFINITY;
    for &v in values {
        if v.is_finite() {
            min_v = min_v.min(v);
            max_v = max_v.max(v);
        }
    }
    if !min_v.is_finite() || !max_v.is_finite() {
        return;
    }
    let span = (max_v - min_v).max(1.0);
    let pad_y = 3.0_f32;
    let usable_h = (rect.height() - pad_y * 2.0).max(2.0);
    let n = values.len();

    let mut pts = Vec::with_capacity(n);
    for (i, &v) in values.iter().enumerate() {
        let tx = i as f32 / (n - 1) as f32;
        let ty = ((v - min_v) / span).clamp(0.0, 1.0);
        let x = rect.left() + tx * rect.width();
        let y = rect.bottom() - pad_y - ty * usable_h;
        pts.push(pos2(x, y));
    }

    let mut mesh = Mesh::default();
    let top_col = palette::with_alpha(color, 64);
    let bot_col = palette::with_alpha(color, 4);
    for (i, &pt) in pts.iter().enumerate() {
        let idx = (i * 2) as u32;
        mesh.vertices.push(Vertex {
            pos: pt,
            uv: WHITE_UV,
            color: top_col,
        });
        mesh.vertices.push(Vertex {
            pos: pos2(pt.x, rect.bottom()),
            uv: WHITE_UV,
            color: bot_col,
        });
        if i + 1 < pts.len() {
            mesh.add_triangle(idx, idx + 1, idx + 2);
            mesh.add_triangle(idx + 2, idx + 1, idx + 3);
        }
    }
    painter.add(Shape::mesh(mesh));
    painter.add(Shape::line(pts.clone(), Stroke::new(1.6_f32, color)));

    if let Some(&last) = pts.last() {
        painter.circle_filled(last, 5.2, palette::with_alpha(color, 64));
        painter.circle_filled(last, 2.5, tp.text_primary);
    }
}

/// 底部 Soul 六层一镜到底快捷胶囊（随 `font_scale` 自适应，全面接入八曜主题变形系统）
pub fn layer_dock_pill(
    ui: &mut Ui,
    label: &str,
    status_color: Color32,
    active: bool,
    accent: Color32,
    elapsed: f32,
) -> Response {
    let tp = active_palette();
    let s = font_scale();
    let fsize = scaled_px(11.5);
    let font = if active {
        FontId::new(fsize, bold_family_for(ui.ctx()))
    } else {
        FontId::proportional(fsize)
    };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, Color32::PLACEHOLDER);
    let w = (9.0 + 6.5 + 5.5 + galley.size().x + 10.0).ceil();
    let h = (galley.size().y + 7.0).max(21.0 * s).ceil();

    let (rect, response) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let hov = ui_motion::animate_bool(
        ui.ctx(),
        response.id.with("dock_hov"),
        response.hovered(),
        0.14,
    );
    let act = ui_motion::animate_bool(ui.ctx(), response.id.with("dock_act"), active, 0.18);

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        paint_themed_control_surface(
            p,
            rect,
            &tp,
            ControlRole::SubtleTab,
            accent,
            active,
            response.hovered(),
            None,
        );

        let dot_c = pos2(rect.left() + 12.0, rect.center().y);
        if active {
            let pulse = ui_motion::motion_pulse(elapsed as f64, 3.0);
            p.circle_filled(
                dot_c,
                4.6 + pulse * 1.6,
                palette::with_alpha(status_color, 44),
            );
        } else {
            p.circle_filled(
                dot_c,
                3.8 + hov * 0.8,
                palette::with_alpha(status_color, (30.0 + 24.0 * hov) as u8),
            );
        }
        p.circle_filled(dot_c, 2.3, status_color);
        let glint = if tp.is_light {
            tp.surface_4
        } else {
            tp.text_primary
        };
        p.circle_filled(dot_c + vec2(-0.6, -0.6), 0.8, glint);

        let text_col = if active {
            if tp.is_light {
                accent
            } else {
                tp.text_primary
            }
        } else {
            palette::mix_color(
                tp.text_secondary,
                tp.text_primary,
                (hov * 0.85 + act).clamp(0.0, 1.0),
                255,
            )
        };
        p.galley(
            pos2(rect.left() + 19.5, rect.center().y - galley.size().y * 0.5),
            galley,
            text_col,
        );
    }

    response
}

/// 精致迷你滑动开关（实时响应八曜色板与字号缩放）
pub fn toggle_pill_switch(ui: &mut Ui, on: &mut bool, label: &str, accent: Color32) -> Response {
    let tp = active_palette();
    let s = font_scale();
    let font = FontId::proportional(scaled_px(type_scale::CAPTION));
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, tp.text_secondary);
    let track_w = 28.0_f32;
    let track_h = 16.0_f32;
    let w = (8.0 + track_w + 7.0 + galley.size().x + 9.0).ceil();
    let h = (galley.size().y + 10.0).max(26.0 * s).ceil();

    let (rect, mut response) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }

    let anim = ui_motion::animate_bool(ui.ctx(), response.id.with("sw_on"), *on, 0.14);
    let hov = ui_motion::animate_bool(
        ui.ctx(),
        response.id.with("sw_hov"),
        response.hovered(),
        0.12,
    );

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let cr = CornerRadius::same(13);
        let bg = palette::mix_color(tp.bg_glass_strong, accent, 0.06 * anim + 0.04 * hov, 210);
        let bd = palette::mix_color(tp.border_glass, accent, 0.35 * anim + 0.25 * hov, 145);
        p.rect_filled(rect, cr, bg);
        p.rect_stroke(rect, cr, Stroke::new(1.0_f32, bd), StrokeKind::Inside);

        let track_rect = Rect::from_min_size(
            pos2(rect.left() + 7.0, rect.center().y - track_h * 0.5),
            vec2(track_w, track_h),
        );
        let track_fill = palette::mix_color(tp.bg_input, accent, 0.36 * anim, 240);
        let track_bd = palette::mix_color(tp.border_glass, accent, 0.72 * anim, 190);
        p.rect_filled(track_rect, CornerRadius::same(8), track_fill);
        p.rect_stroke(
            track_rect,
            CornerRadius::same(8),
            Stroke::new(1.0_f32, track_bd),
            StrokeKind::Inside,
        );

        let knob_x = track_rect.left() + 8.0 + anim * (track_w - 16.0);
        let knob_c = pos2(knob_x, track_rect.center().y);
        if anim > 0.1 {
            p.circle_filled(
                knob_c,
                6.4,
                palette::with_alpha(accent, (64.0 * anim) as u8),
            );
        }
        p.circle_filled(
            knob_c,
            4.8,
            palette::mix_color(tp.text_secondary, tp.text_primary, anim, 255),
        );

        let txt_col = palette::mix_color(
            tp.text_secondary,
            tp.text_primary,
            anim * 0.7 + hov * 0.3,
            255,
        );
        p.galley(
            pos2(
                track_rect.right() + 7.0,
                rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            txt_col,
        );
    }

    response
}

/// 审计文本是否不含 Windows `msyh.ttc` 易乱码（豆腐块 `□`）的 Unicode Emoji / 装饰符号。
///
/// 返回 `true` 表示安全洁净（0 豆腐块风险）；返回 `false` 表示检出易乱码符号。
/// 注：允许中文汉字、ASCII、全角中文标点与系统字体原生支持的罗马数字 `Ⅰ–Ⅵ` (`U+2160..=U+216B`)。
pub fn check_text_no_tofu_symbols(text: &str) -> bool {
    const FORBIDDEN_CHARS: &[char] = &[
        '✦', '✧', '⌕', '🛡', '🦋', '🌌', '↻', '⇄', '↔', '♥', '♡', '⚡', '🔍', '📸', '⚠', '●', '○',
        '★', '☆', '✨', '🔥', '💡', '🎯', '🚀', '⚙', '❖', '◆', '◇', '■', '□',
    ];

    for ch in text.chars() {
        if FORBIDDEN_CHARS.contains(&ch) {
            return false;
        }
        let cp = ch as u32;
        // 拦截高风险 Emoji、Misc Technical、Dingbats、Arrows(除常见外)、Misc Symbols 与 Variation Selector
        let is_high_risk_block = matches!(
            cp,
            0x2190..=0x21FF   // Arrows (↻ ⇄ ↔ 等)
            | 0x2300..=0x23FF // Misc Technical (⌕ ⚙ 等)
            | 0x25A0..=0x25FF // Geometric Shapes (● ○ ◆ □ 等)
            | 0x2600..=0x27BF // Misc Symbols & Dingbats (✦ ✧ ♥ ⚡ ⚠ ✨ 等)
            | 0x2B00..=0x2BFF // Misc Symbols and Arrows
            | 0xFE00..=0xFE0F // Variation Selectors (Emoji 变体选择符)
            | 0x1F000..=0x1FAFF // Supplemental Emoji & Pictographs (🦋 🌌 🛡 🔍 📸 等)
        );
        if is_high_risk_block {
            return false;
        }
    }
    true
}

// ── 内部矢量几何辅助 ────────────────────────────────────────────────────────

fn ellipse_point(c: Pos2, rx: f32, ry: f32, tilt: f32, theta: f32) -> Pos2 {
    let lx = theta.cos() * rx;
    let ly = theta.sin() * ry;
    let ct = tilt.cos();
    let st = tilt.sin();
    pos2(c.x + lx * ct - ly * st, c.y + lx * st + ly * ct)
}

fn ellipse_points(c: Pos2, rx: f32, ry: f32, tilt: f32, segs: usize) -> Vec<Pos2> {
    let mut pts = Vec::with_capacity(segs);
    for i in 0..segs {
        let th = (i as f32 / segs as f32) * TAU;
        pts.push(ellipse_point(c, rx, ry, tilt, th));
    }
    pts
}

fn arc_points(c: Pos2, r: f32, start: f32, end: f32, segs: usize) -> Vec<Pos2> {
    let n = segs.max(2);
    let mut pts = Vec::with_capacity(n + 1);
    for i in 0..=n {
        let th = start + (end - start) * (i as f32 / n as f32);
        pts.push(pos2(c.x + th.cos() * r, c.y + th.sin() * r));
    }
    pts
}

fn paint_four_point_star(painter: &Painter, c: Pos2, r: f32, color: Color32) {
    // 凹四角星用两个交叉窄菱形绘制，避免 convex_polygon 凹多边形问题
    let w = r * 0.28;
    let vert = vec![
        c + vec2(0.0, -r),
        c + vec2(w, 0.0),
        c + vec2(0.0, r),
        c + vec2(-w, 0.0),
    ];
    let horiz = vec![
        c + vec2(-r, 0.0),
        c + vec2(0.0, -w),
        c + vec2(r, 0.0),
        c + vec2(0.0, w),
    ];
    let tp = active_palette();
    let core_col = if tp.is_light {
        tp.text_primary
    } else {
        tp.specular_rim
    };
    painter.add(Shape::convex_polygon(vert, color, Stroke::NONE));
    painter.add(Shape::convex_polygon(horiz, color, Stroke::NONE));
    painter.circle_filled(c, (w * 0.55).max(1.0), core_col);
}

// ═════════════════════════════════════════════════════════════════════════════
// v2.2 统一规范交互控件（替代全部原生 egui Slider / DragValue / ComboBox / small_button）
// ═════════════════════════════════════════════════════════════════════════════

/// 精致微胶囊按钮（全仓替代裸 `ui.small_button`，全面接入八曜主题变形系统、字号缩放与 WCAG 高对比度）。
pub fn micro_pill_button(ui: &mut Ui, label: &str, accent: Color32, primary: bool) -> Response {
    let tp = active_palette();
    let s = font_scale();
    let fam = if primary {
        bold_family_for(ui.ctx())
    } else {
        egui::FontFamily::Proportional
    };
    let font = FontId::new(scaled_px(type_scale::CAPTION), fam);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, Color32::PLACEHOLDER);
    let w = (galley.size().x + 16.0).ceil();
    let h = (galley.size().y + 8.0).max(22.0 * s).ceil();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let component = crate::theme::active_ui_preset().style_for(tp.id.as_str());
    let hov = ui_motion::animate_bool(ui.ctx(), resp.id.with("mpill_hov"), resp.hovered(), f32::from(component.motion_ms)*0.00075);
    if ui.is_rect_visible(rect) {
        let rect = if crate::ion::active(&tp) {
            visual_press_rect(
                ui.ctx(),
                resp.id.with("mpill_press"),
                rect,
                resp.is_pointer_button_down_on(),
            )
        } else {
            rect
        };
        let p = ui.painter();
        if crate::theme::is_tide_arc_shell() {
            let tokens = crate::tide_r2::ArcBlueprintTokens::from_palette(
                &tp,
                tp.id == ThemeId::TideLetterR2,
            );
            if primary {
                let cut = (rect.height() * 0.22).clamp(3.0, 5.5);
                let fg = crate::theme::contrast_on(accent);
                let bg = if resp.hovered() {
                    palette::mix_color(accent, fg, 0.12, 255)
                } else {
                    accent
                };
                p.add(Shape::convex_polygon(
                    vec![
                        rect.left_top(),
                        rect.right_top(),
                        pos2(rect.right() - cut, rect.bottom()),
                        rect.left_bottom(),
                    ],
                    bg,
                    Stroke::NONE,
                ));
                p.galley(
                    pos2(
                        rect.center().x - galley.size().x * 0.5,
                        rect.center().y - galley.size().y * 0.5,
                    ),
                    galley,
                    fg,
                );
            } else {
                let bg = if resp.hovered() {
                    tokens.hover_tint
                } else {
                    tokens.surface_clean
                };
                let border = if resp.hovered() {
                    accent
                } else {
                    palette::with_alpha(tokens.hairline_muted, 160)
                };
                p.rect_filled(rect, CornerRadius::same(1), bg);
                p.rect_stroke(
                    rect,
                    CornerRadius::same(1),
                    Stroke::new(1.0_f32, border),
                    StrokeKind::Inside,
                );
                let fg = if resp.hovered() {
                    accent
                } else {
                    tokens.ink_primary
                };
                p.galley(
                    pos2(
                        rect.center().x - galley.size().x * 0.5,
                        rect.center().y - galley.size().y * 0.5,
                    ),
                    galley,
                    fg,
                );
            }
            return resp;
        }
        let role = if primary {
            if accent == tp.semantic_err || accent == tp.seal_red {
                ControlRole::DangerCta
            } else {
                ControlRole::PrimaryCta
            }
        } else {
            ControlRole::Standard
        };
        let radius_hint = if tp.is_light {
            Some(4.0)
        } else if tp.use_chamfer {
            None
        } else {
            Some(7.0)
        };
        paint_themed_control_surface(
            p,
            rect,
            &tp,
            role,
            accent,
            primary,
            resp.hovered(),
            radius_hint,
        );
        let hover_pos = ui.ctx().input(|i| i.pointer.hover_pos());
        paint_cursor_gleam(p, rect, accent, hover_pos, hov, tp.is_light);
        let text_col = if primary {
            if tp.is_light {
                accent
            } else {
                tp.text_primary
            }
        } else {
            palette::mix_color(tp.text_secondary, tp.text_primary, hov * 0.8, 255)
        };
        p.galley(
            pos2(
                rect.center().x - galley.size().x * 0.5,
                rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            text_col,
        );
        if resp.has_focus() {
            paint_focus_ring(p, rect, tp.chip_radius() as f32, &tp);
        }
    }
    resp
}

/// 精致定制滑块（全仓替代原生 `egui::Slider`）：4px 光学细轨道 + 主题填充条 + 悬停微放大旋钮。
pub fn styled_slider<Num: egui::emath::Numeric>(
    ui: &mut Ui,
    value: &mut Num,
    range: std::ops::RangeInclusive<Num>,
    width: f32,
    accent: Color32,
) -> Response {
    let tp = active_palette();
    let min_v = range.start().to_f64();
    let max_v = range.end().to_f64();
    let span = (max_v - min_v).max(1e-9);
    let mut cur = value.to_f64().clamp(min_v, max_v);

    let w = width.max(96.0);
    let h = 24.0_f32;
    let (rect, mut resp) = ui.allocate_exact_size(vec2(w, h), Sense::click_and_drag());
    if resp.hovered() || resp.dragged() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let pad_x = 8.0_f32;
    let track_x0 = rect.left() + pad_x;
    let track_x1 = (rect.right() - pad_x).max(track_x0 + 4.0);
    let track_w = (track_x1 - track_x0).max(1.0);

    if resp.clicked() || resp.dragged() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let t = ((pos.x - track_x0) / track_w).clamp(0.0, 1.0) as f64;
            let raw = min_v + t * span;
            let next = if Num::INTEGRAL { raw.round() } else { raw };
            let next_num = Num::from_f64(next.clamp(min_v, max_v));
            if (next_num.to_f64() - cur).abs() > 1e-9 {
                *value = next_num;
                cur = value.to_f64();
                resp.mark_changed();
            }
        }
    }

    let hov = ui_motion::animate_bool(
        ui.ctx(),
        resp.id.with("sslider_hov"),
        resp.hovered() || resp.dragged(),
        0.12,
    );
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let cy = rect.center().y;
        let track_r = Rect::from_min_max(pos2(track_x0, cy - 2.5), pos2(track_x1, cy + 2.5));
        p.rect_filled(
            track_r,
            CornerRadius::same(3),
            palette::mix_color(tp.surface_3, tp.hairline, 0.35, 220),
        );

        let frac = ((cur - min_v) / span).clamp(0.0, 1.0) as f32;
        let knob_x = track_x0 + track_w * frac;
        if knob_x > track_x0 + 1.0 {
            let fill_r = Rect::from_min_max(pos2(track_x0, cy - 2.5), pos2(knob_x, cy + 2.5));
            p.rect_filled(fill_r, CornerRadius::same(3), accent);
        }

        let knob_c = pos2(knob_x, cy);
        let knob_rad = 6.2 + hov * 1.4;
        if hov > 0.05 {
            p.circle_filled(
                knob_c,
                knob_rad + 4.0,
                palette::with_alpha(accent, (38.0 * hov) as u8),
            );
        }
        let knob_fill = if tp.is_light {
            tp.surface_4
        } else {
            tp.text_primary
        };
        p.circle_filled(knob_c, knob_rad, knob_fill);
        p.circle_stroke(knob_c, knob_rad, Stroke::new(1.8_f32, accent));
    }
    resp
}

/// 精致数值步进器（全仓替代原生 `egui::DragValue`）：玻璃槽 + 纯矢量 `-` / `+` + 支持拖拽微调。
pub fn styled_stepper<Num: egui::emath::Numeric>(
    ui: &mut Ui,
    value: &mut Num,
    range: std::ops::RangeInclusive<Num>,
    step: f64,
    suffix: &str,
    accent: Color32,
) -> Response {
    let tp = active_palette();
    let min_v = range.start().to_f64();
    let max_v = range.end().to_f64();
    let cur_v = value.to_f64().clamp(min_v, max_v);
    let step_v = step.max(if Num::INTEGRAL { 1.0 } else { 0.1 });

    let label_txt = if Num::INTEGRAL {
        format!("{}{}", cur_v.round() as i64, suffix)
    } else {
        format!("{:.1}{}", cur_v, suffix)
    };
    let font = FontId::monospace(type_scale::MICRO);
    let galley = ui
        .painter()
        .layout_no_wrap(label_txt, font, tp.text_primary);
    let val_w = (galley.size().x + 16.0).max(56.0);
    let btn_w = 22.0_f32;
    let total_w = (btn_w * 2.0 + val_w).ceil();
    let h = 24.0_f32;

    let (rect, mut resp) = ui.allocate_exact_size(vec2(total_w, h), Sense::click_and_drag());
    let minus_rect = Rect::from_min_size(rect.min, vec2(btn_w, h));
    let plus_rect = Rect::from_min_size(pos2(rect.right() - btn_w, rect.top()), vec2(btn_w, h));
    let mid_rect = Rect::from_min_max(
        pos2(minus_rect.right(), rect.top()),
        pos2(plus_rect.left(), rect.bottom()),
    );

    if resp.hovered() {
        if let Some(pos) = ui.ctx().input(|i| i.pointer.hover_pos()) {
            if minus_rect.contains(pos) || plus_rect.contains(pos) {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            } else {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
            }
        }
    }

    let mut next_v = cur_v;
    if resp.clicked() {
        if let Some(pos) = resp.interact_pointer_pos() {
            if minus_rect.contains(pos) {
                next_v = (cur_v - step_v).clamp(min_v, max_v);
            } else if plus_rect.contains(pos) {
                next_v = (cur_v + step_v).clamp(min_v, max_v);
            }
        }
    } else if resp.dragged() {
        let dx = resp.drag_delta().x as f64;
        if dx.abs() > 0.25 {
            let delta = (dx * 0.25) * step_v;
            next_v = (cur_v + delta).clamp(min_v, max_v);
        }
    }

    let clamped_num = Num::from_f64(if Num::INTEGRAL {
        next_v.round()
    } else {
        next_v
    });
    if (clamped_num.to_f64() - cur_v).abs() > 1e-9 {
        *value = clamped_num;
        resp.mark_changed();
    }

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let cr = CornerRadius::same(if tp.use_chamfer { 3 } else { 7 });
        p.rect_filled(rect, cr, tp.bg_input);
        let bd = if resp.hovered() || resp.dragged() {
            palette::with_alpha(accent, 185)
        } else {
            tp.hairline
        };
        p.rect_stroke(rect, cr, Stroke::new(1.0_f32, bd), StrokeKind::Inside);

        // 分割细线
        let div_st = Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 150));
        p.line_segment(
            [
                pos2(minus_rect.right(), rect.top() + 4.0),
                pos2(minus_rect.right(), rect.bottom() - 4.0),
            ],
            div_st,
        );
        p.line_segment(
            [
                pos2(plus_rect.left(), rect.top() + 4.0),
                pos2(plus_rect.left(), rect.bottom() - 4.0),
            ],
            div_st,
        );

        // 纯矢量 `-` 与 `+` 符号（零字符偏差）
        let hover_pos = ui.ctx().input(|i| i.pointer.hover_pos());
        let minus_col = if cur_v <= min_v + 1e-9 {
            tp.text_muted
        } else if hover_pos.is_some_and(|hp| minus_rect.contains(hp)) {
            accent
        } else {
            tp.text_secondary
        };
        let plus_col = if cur_v >= max_v - 1e-9 {
            tp.text_muted
        } else if hover_pos.is_some_and(|hp| plus_rect.contains(hp)) {
            accent
        } else {
            tp.text_secondary
        };
        let mc = minus_rect.center();
        p.line_segment(
            [pos2(mc.x - 4.0, mc.y), pos2(mc.x + 4.0, mc.y)],
            Stroke::new(1.4_f32, minus_col),
        );
        let pc = plus_rect.center();
        p.line_segment(
            [pos2(pc.x - 4.0, pc.y), pos2(pc.x + 4.0, pc.y)],
            Stroke::new(1.4_f32, plus_col),
        );
        p.line_segment(
            [pos2(pc.x, pc.y - 4.0), pos2(pc.x, pc.y + 4.0)],
            Stroke::new(1.4_f32, plus_col),
        );

        // 中央数值文本
        p.galley(
            pos2(
                mid_rect.center().x - galley.size().x * 0.5,
                mid_rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            tp.text_primary,
        );
    }

    resp
}

/// 精致液态玻璃下拉选择器（全仓替代原生 `egui::ComboBox`）：
/// 胶囊触发器 + 旋转矢量箭头 + `liquid_glass` 弹出菜单，点击选项或外部即收起。
pub fn styled_dropdown(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash,
    selected_label: &str,
    width: f32,
    accent: Color32,
    add_options: impl FnOnce(&mut Ui, &mut bool),
) -> Response {
    let tp = active_palette();
    let popup_id = ui.make_persistent_id(id_salt);
    let mut is_open = ui
        .ctx()
        .data(|d| d.get_temp::<bool>(popup_id).unwrap_or(false));

    let s = font_scale();
    let w = width.max(120.0);
    let h = (28.0 * s).ceil();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if resp.clicked() {
        is_open = !is_open;
    }

    let open_t = ui_motion::animate_bool(
        ui.ctx(),
        popup_id.with("rot"),
        is_open,
        ui_motion::ION_TRANSITION_SEC,
    );
    let hov = ui_motion::animate_bool(
        ui.ctx(),
        popup_id.with("hov"),
        resp.hovered(),
        ui_motion::ION_FEEDBACK_SEC,
    );

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let cr = CornerRadius::same(tp.chip_radius());
        if crate::ion::active(&tp) {
            let _ = paint_ion_liquid_pill(
                p,
                rect,
                &tp,
                accent,
                is_open,
                resp.hovered(),
                resp.is_pointer_button_down_on(),
                Some((rect.height() * 0.46).min(14.0)),
            );
        } else {
            let fill = palette::mix_color(
                tp.bg_input,
                accent,
                (0.06 * hov + 0.08 * open_t).clamp(0.0, 0.18),
                if tp.is_light { 244 } else { 232 },
            );
            let bd = if is_open || resp.hovered() {
                palette::with_alpha(accent, 195)
            } else {
                tp.hairline
            };
            p.rect_filled(rect, cr, fill);
            p.rect_stroke(rect, cr, Stroke::new(1.0_f32, bd), StrokeKind::Inside);
        }

        let text_clip = Rect::from_min_max(
            pos2(rect.left() + 10.0, rect.top() + 2.0),
            pos2(
                (rect.right() - 24.0).max(rect.left() + 16.0),
                rect.bottom() - 2.0,
            ),
        );
        let galley = p.layout_no_wrap(
            selected_label.to_string(),
            FontId::proportional(scaled_px(type_scale::CAPTION)),
            tp.text_primary,
        );
        p.with_clip_rect(text_clip).galley(
            pos2(text_clip.left(), rect.center().y - galley.size().y * 0.5),
            galley,
            tp.text_primary,
        );

        paint_chevron_rotated(
            p,
            pos2(rect.right() - 13.0, rect.center().y),
            4.2,
            open_t,
            if is_open { accent } else { tp.text_secondary },
        );
    }

    if is_open {
        let mut close_now = false;
        if ui.ctx().input(|i| i.key_pressed(egui::Key::Escape)) {
            close_now = true;
            ui_motion::oneshot_reset_instant(ui.ctx(), popup_id.with("scrim_seq"), 1);
        }
        let screen = ui.ctx().screen_rect();
        let pop_w = w.min((screen.width() - 24.0).max(140.0));
        let pop_x = rect.left().clamp(
            screen.left() + 8.0,
            (screen.right() - pop_w - 8.0).max(screen.left() + 8.0),
        );
        let pop_y = (rect.bottom() + 4.0).min((screen.bottom() - 160.0).max(screen.top() + 8.0));
        let mouse_pos = ui.ctx().input(|i| i.pointer.hover_pos());

        if !close_now
            && open_t > 0.02
            && !crate::theme::is_low_power_lite_mode()
            && !crate::ion::is_focus_solid_canvas(crate::theme::active_ion_window_mode())
        {
            egui::Area::new(popup_id.with("scrim"))
                .order(egui::Order::Foreground)
                .interactable(false)
                .fixed_pos(screen.left_top())
                .show(ui.ctx(), |ui| {
                    ui.set_clip_rect(screen);
                    soul_gfx::aesthetics::paint_rack_focus_scrim(
                        ui.painter(),
                        screen,
                        0.18 * open_t,
                        tp.is_light,
                    );
                });
        }

        let area_resp = egui::Area::new(popup_id.with("menu"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos2(pop_x, pop_y))
            .show(ui.ctx(), |ui| {
                ui.set_min_width(pop_w);
                ui.set_max_width(pop_w);
                let slot = ui.painter().add(Shape::Noop);
                let inner = Frame::NONE.inner_margin(Margin::same(6)).show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt(popup_id.with("scroll"))
                        .max_height(260.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            add_options(ui, &mut close_now);
                        });
                });
                crate::liquid_glass::paint_liquid_glass_panel_into_slot(
                    ui.painter(),
                    slot,
                    inner.response.rect,
                    if tp.use_chamfer { 0.0 } else { 10.0 },
                    &tp,
                    Some(accent),
                    mouse_pos,
                );
            });

        if ui.ctx().input(|i| i.pointer.any_click()) {
            if let Some(pos) = ui.ctx().input(|i| i.pointer.interact_pos()) {
                if !area_resp.response.rect.contains(pos) && !rect.contains(pos) {
                    close_now = true;
                }
            }
        }
        if close_now {
            is_open = false;
        }
    }

    ui.ctx().data_mut(|d| d.insert_temp(popup_id, is_open));
    resp
}

/// 精致下拉菜单选项行（配套 `styled_dropdown` 使用）。
pub fn styled_dropdown_option(
    ui: &mut Ui,
    label: &str,
    selected: bool,
    accent: Color32,
) -> Response {
    let tp = active_palette();
    let s = font_scale();
    let w = ui.available_width().max(100.0);
    let h = (26.0 * s).ceil();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let cr = CornerRadius::same(tp.badge_radius());
        if selected {
            p.rect_filled(
                rect,
                cr,
                palette::mix_color(tp.surface_2, accent, 0.16, 236),
            );
        } else if resp.hovered() {
            p.rect_filled(rect, cr, palette::with_alpha(tp.surface_3, 210));
        }
        let fam = if selected {
            bold_family_for(ui.ctx())
        } else {
            egui::FontFamily::Proportional
        };
        let col = if selected {
            if tp.is_light {
                accent
            } else {
                tp.text_primary
            }
        } else {
            tp.text_secondary
        };
        let galley = p.layout_no_wrap(
            label.to_string(),
            FontId::new(scaled_px(type_scale::MICRO + 0.5), fam),
            col,
        );
        p.with_clip_rect(rect.shrink2(vec2(8.0, 2.0))).galley(
            pos2(rect.left() + 8.0, rect.center().y - galley.size().y * 0.5),
            galley,
            col,
        );
    }
    resp
}

// ═════════════════════════════════════════════════════════════════════════════
// L2 统一模态壳（ModalPop 弹簧缩放/淡入 + 渐进 Cinema Rack Focus 景深暗幕）
// ═════════════════════════════════════════════════════════════════════════════

/// 根据归一化弹簧进度 `pop_t` (`0.0..=1.0`) 与当前 `MotionMode` 计算模态 `(opacity, scale, offset_y)`。
/// 遵循 JOUSKA 0ms 瞬收规则（`t <= 0.01` 立即归零无拖影）与稳态落锁（`t >= 0.995` 零残余偏移）。
#[inline]
pub fn modal_pop_anim_values(pop_t: f32) -> (f32, f32, f32) {
    let t = pop_t.clamp(0.0, 1.0);
    if t <= 0.01 {
        return (0.0, 1.0, 0.0);
    }
    if t >= 0.995 {
        return (1.0, 1.0, 0.0);
    }
    match active_motion_mode() {
        MotionMode::Full => {
            // A lightly damped spring with a restrained 1.2% settle, avoiding
            // the abrupt stop of a linear scale interpolation.
            let decay = (-7.0 * t).exp();
            let spring =
                (1.0 - decay * ((10.0 * t).cos() + 0.7 * (10.0 * t).sin())).clamp(0.0, 1.012);
            let opacity = t * t * (3.0 - 2.0 * t);
            (opacity, 0.96 + 0.04 * spring, (1.0 - spring) * 8.0)
        }
        MotionMode::Reduced => (t, 1.0, 0.0),
        MotionMode::Off => (1.0, 1.0, 0.0),
    }
}

/// JOUSKA `dsh-splash.css` Rule 2 + Playbook v4 `G-050` 转场守恒封装：
/// - `error_preempt = true`：错误/超时态 `<60ms` (`ION_ERROR_PREEMPT_SEC`) 旁路过渡立即完整呈现；
/// - `elapsed_ms >= 580.0` (`ION_CONCURRENT_CAP_SEC`)：并发负载硬帽，强制完成揭幕落稳，绝不拖延阻塞交互。
#[allow(dead_code)]
#[inline]
pub fn modal_pop_anim_capped(pop_t: f32, elapsed_ms: f32, error_preempt: bool) -> (f32, f32, f32) {
    if pop_t <= 0.01 {
        return (0.0, 1.0, 0.0);
    }
    let preempt_ms = ui_motion::ION_ERROR_PREEMPT_SEC * 1000.0;
    let cap_ms = ui_motion::ION_CONCURRENT_CAP_SEC * 1000.0;
    if error_preempt || (elapsed_ms < preempt_ms && error_preempt) || elapsed_ms >= cap_ms {
        return (1.0, 1.0, 0.0);
    }
    modal_pop_anim_values(pop_t)
}

/// 统一 L2 模态壳：提供渐进景深暗幕、背景点击关闭、Esc 关闭以及 `ModalPop` 弹簧入场/退场动画。
/// 返回 `true` 表示用户触发了关闭（点击遮罩或按 `Esc`）。
#[allow(dead_code)]
pub fn show_themed_modal(
    ctx: &egui::Context,
    id: egui::Id,
    tp: &ThemePalette,
    pop_t: f32,
    width: f32,
    max_height: f32,
    accent: Color32,
    allow_esc: bool,
    add_contents: impl FnOnce(&mut Ui),
) -> bool {
    let now_s = ctx.input(|i| i.time);
    let start_id = id.with("modal_open_started_at");
    let elapsed_ms = if pop_t <= 0.01 {
        ctx.data_mut(|d| d.remove::<f64>(start_id));
        0.0_f32
    } else {
        let start_s = ctx.data_mut(|d| *d.get_temp_mut_or(start_id, now_s));
        ((now_s - start_s).max(0.0) * 1000.0) as f32
    };
    let (opacity, scale, offset_y) = modal_pop_anim_capped(pop_t, elapsed_ms, false);
    if opacity <= 0.01 {
        return false;
    }

    let screen = ctx.screen_rect();
    let mut close_requested = false;
    if allow_esc && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        close_requested = true;
    }

    // 1. 渐进景深模糊暗幕 + 遮罩点击拦截
    egui::Area::new(id.with("backdrop"))
        .order(egui::Order::Foreground)
        .fixed_pos(screen.left_top())
        .show(ctx, |ui| {
            let (bg_rect, bg_resp) = ui.allocate_exact_size(screen.size(), Sense::click());
            soul_gfx::aesthetics::paint_rack_focus_scrim(ui.painter(), bg_rect, opacity, tp.is_light);
            if bg_resp.clicked() && opacity > 0.25 {
                close_requested = true;
            }
        });
    if close_requested {
        ui_motion::oneshot_reset_instant(ctx, id.with("modal_preempt"), 1);
    }

    // 2. 居中有界模态卡片本体
    let modal_w = (width * scale).min((screen.width() - 32.0).max(280.0));
    let modal_h = max_height.min((screen.height() - 48.0).max(200.0));
    egui::Area::new(id.with("surface"))
        .order(egui::Order::Foreground)
        .anchor(Align2::CENTER_CENTER, vec2(0.0, offset_y))
        .show(ctx, |ui| {
            ui.multiply_opacity(opacity);
            let bg_slot = ui.painter().add(Shape::Noop);
            let inner = Frame::NONE.inner_margin(Margin::same(18)).show(ui, |ui| {
                ui.set_width(modal_w);
                ui.set_max_height(modal_h);
                add_contents(ui);
            });
            let rect = inner.response.rect;
            let fill = palette::with_alpha(tp.bg_glass_strong, if tp.is_light { 248 } else { 236 });
            let style =
                SdfSurfaceStyle::from_theme(tp, None, Some(fill), Some(accent), None, true, None);
            soul_gfx::paint_sdf_surface_into_slot(ui.painter(), bg_slot, rect, &style);
        });

    close_requested
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::set_active_theme;

    #[test]
    fn themed_control_surface_and_widgets_render_across_all_seven_themes() {
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(pos2(12.0, 12.0), vec2(128.0, 28.0));
        let roles = [
            ControlRole::Standard,
            ControlRole::PrimaryCta,
            ControlRole::NavItem,
            ControlRole::SubtleTab,
            ControlRole::DangerCta,
        ];

        for theme in ThemeId::ALL {
            let tp = theme.palette();
            for role in roles {
                let s_active = build_themed_control_surface_shapes(
                    rect,
                    &tp,
                    role,
                    tp.accent_primary,
                    true,
                    false,
                    None,
                );
                assert!(
                    !s_active.is_empty(),
                    "active surface must emit shapes for {:?} / {:?}",
                    theme,
                    role
                );
                let s_hover = build_themed_control_surface_shapes(
                    rect,
                    &tp,
                    role,
                    tp.accent_primary,
                    false,
                    true,
                    None,
                );
                assert!(
                    !s_hover.is_empty(),
                    "hovered surface must emit shapes for {:?} / {:?}",
                    theme,
                    role
                );
            }
            let tray = build_pill_tray_shapes(rect, 12.0, tp.accent_primary);
            assert!(
                !tray.is_empty(),
                "pill tray must emit shapes for {:?}",
                theme
            );
            // 验证 HORIZON 导航选中态彻底无外描边（消除框中框）
            if !tp.use_chamfer {
                let nav_shapes = build_themed_control_surface_shapes(
                    rect,
                    &tp,
                    ControlRole::NavItem,
                    tp.accent_primary,
                    true,
                    false,
                    None,
                );
                let has_outer_stroke = nav_shapes.iter().any(|sh| match sh {
                    Shape::Rect(r) => r.stroke.width > 0.05,
                    _ => false,
                });
                assert!(
                    !has_outer_stroke,
                    "HORIZON nav tab must not draw outer box border (no box-in-box) for {:?}",
                    theme
                );
            }
        }

        // 无头测试全套升级控件（含 status_beacon_button 与 01 玄曜微角角标）
        for theme in ThemeId::ALL {
            set_active_theme(theme);
            let tp = theme.palette();
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(960.0, 640.0))),
                ..Default::default()
            };
            let out = ctx.run(raw, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    block_card(ui, &tp, Some(tp.accent_primary), |ui| {
                        ui.horizontal(|ui| {
                            let _ = nav_pill_button(
                                ui,
                                IconKind::Galaxy,
                                "灵境",
                                true,
                                tp.accent_primary,
                                1.0,
                            );
                            let _ = nav_pill_button_in_tray(
                                ui,
                                IconKind::Butterfly,
                                "对话",
                                false,
                                tp.accent_secondary,
                                false,
                                1.0,
                            );
                            let _ = action_pill_button(
                                ui,
                                Some(IconKind::Sparkles),
                                "执行",
                                tp.accent_primary,
                                true,
                                1.0,
                            );
                            let _ =
                                action_pill_button(ui, None, "取消", tp.semantic_err, true, 1.0);
                            let beacon_resp = status_beacon_button(
                                ui,
                                "Core :7310 · 9ms",
                                tp.semantic_ok,
                                true,
                                1.0,
                            );
                            assert!(beacon_resp.rect.width() > 40.0);
                            status_beacon(ui, "就绪", tp.semantic_info, false, 1.0);
                            let _ = layer_dock_pill(
                                ui,
                                "记忆",
                                tp.semantic_ok,
                                true,
                                tp.accent_primary,
                                1.0,
                            );
                            let _ = micro_pill_button(ui, "刷新", tp.accent_primary, true);
                        });
                    });
                    let slot = ui.painter().add(Shape::Noop);
                    paint_spring_nav_capsule_into_slot(
                        ui.painter(),
                        slot,
                        Rect::from_min_size(pos2(20.0, 120.0), vec2(96.0, 28.0)),
                        tp.accent_primary,
                    );
                    let tray_slot = ui.painter().add(Shape::Noop);
                    paint_pill_tray_into_slot(
                        ui.painter(),
                        tray_slot,
                        Rect::from_min_size(pos2(20.0, 160.0), vec2(260.0, 34.0)),
                        14.0,
                        tp.accent_primary,
                    );
                });
            });
            assert!(!out.shapes.is_empty());
        }
        set_active_theme(ThemeId::default());
    }

    #[test]
    fn wave9_p1_21_paint_icon_renders_active_theme_svg_override_and_falls_back() {
        let ctx = egui::Context::default();
        let custom_svg = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\"><circle cx=\"12\" cy=\"12\" r=\"8\"/><path d=\"M4 12 L20 12 M12 4 Q18 12 12 20 Z\"/></svg>";

        // 1) 注入主题 SVG 覆写后，正式 paint_icon 必须直接消费并向 Painter 提交自定义图元
        let mut overrides = std::collections::HashMap::new();
        overrides.insert(IconKind::Galaxy, custom_svg.to_string());
        crate::theme::set_active_theme_icon_svgs(overrides);

        let target_color = Color32::from_rgb(0x2E, 0xE6, 0xB8);
        let mut svg_rendered_ok = false;
        let out_custom = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                svg_rendered_ok = paint_sanitized_svg_icon(
                    ui.painter(),
                    pos2(40.0, 40.0),
                    24.0,
                    custom_svg,
                    target_color,
                );
                paint_icon(
                    ui.painter(),
                    pos2(90.0, 40.0),
                    24.0,
                    IconKind::Galaxy,
                    target_color,
                    0.0,
                );
            });
        });
        assert!(
            svg_rendered_ok,
            "paint_sanitized_svg_icon 应成功绘制自定义 SVG"
        );

        let count_matching_circles = |shapes: &[egui::epaint::ClippedShape]| -> usize {
            fn walk(shape: &Shape, target: Color32) -> usize {
                match shape {
                    Shape::Circle(c) if c.stroke.color == target => 1,
                    Shape::Vec(list) => list.iter().map(|s| walk(s, target)).sum(),
                    _ => 0,
                }
            }
            shapes.iter().map(|cs| walk(&cs.shape, target_color)).sum()
        };
        let count_matching_paths = |shapes: &[egui::epaint::ClippedShape]| -> usize {
            fn walk(shape: &Shape, target: Color32) -> usize {
                match shape {
                    Shape::Path(p) if p.stroke.color == egui::epaint::ColorMode::Solid(target) => 1,
                    Shape::Vec(list) => list.iter().map(|s| walk(s, target)).sum(),
                    _ => 0,
                }
            }
            shapes.iter().map(|cs| walk(&cs.shape, target_color)).sum()
        };

        // 两次调用（直接调用 + 经正式 paint_icon 消费缓存）应至少提交 2 个目标色描边圆和 4 条目标色路径
        assert!(
            count_matching_circles(&out_custom.shapes) >= 2,
            "paint_icon 必须将主题 SVG <circle> 提交给 Painter，实测={}",
            count_matching_circles(&out_custom.shapes)
        );
        assert!(
            count_matching_paths(&out_custom.shapes) >= 4,
            "paint_icon 必须将主题 SVG <path> 提交给 Painter，实测={}",
            count_matching_paths(&out_custom.shapes)
        );

        // 2) 清空主题 SVG 覆写后，正式 paint_icon 无缝回退内置矢量绘制
        crate::theme::set_active_theme_icon_svgs(std::collections::HashMap::new());
        let out_fallback = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                paint_icon(
                    ui.painter(),
                    pos2(90.0, 40.0),
                    24.0,
                    IconKind::Galaxy,
                    target_color,
                    0.0,
                );
            });
        });
        assert!(!out_fallback.shapes.is_empty());
    }

    #[test]
    fn tide_arc_blueprint_components_render_across_all_12_themes() {
        let _guard = crate::theme::TEST_GLOBAL_THEME_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let prev_theme = crate::theme::active_theme();
        let prev_shell = crate::theme::active_desktop_shell_mode();
        crate::theme::set_active_desktop_shell_mode(crate::theme::DesktopShellMode::TideArc);
        let ctx = egui::Context::default();
        for theme in ThemeId::ALL {
            set_active_theme(theme);
            let tp = theme.palette();
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(960.0, 640.0))),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        section_header(ui, &tp, "01", "通信航线", "选择站点查看信箱", tp.accent_primary);
                        blueprint_kpi_strip(
                            ui,
                            &tp,
                            &[
                                ("状态", "92%", "健康", Some(tp.semantic_ok)),
                                ("宿主", "1/5", "在线", None),
                                ("延迟", "19ms", "采样", None),
                                ("记忆", "995", "索引", None),
                            ],
                        );
                        block_card(ui, &tp, Some(tp.accent_primary), |ui| {
                            let _ = primary_button(ui, &tp, "刷新体征", tp.accent_primary);
                            let _ = action_pill_button(ui, None, "次操作", tp.accent_primary, false, 0.0);
                        });
                    });
                },
            );
            assert!(!out.shapes.is_empty(), "TideArc blueprint components failed on {theme:?}");
        }
        crate::theme::set_active_desktop_shell_mode(prev_shell);
        set_active_theme(prev_theme);
    }
}

/// Foreground companions already provide a live figure. Their background
/// uses a small gradient mesh, a lunar halo and a still reflection instead
/// of scaling the illustrated portrait underneath the actor.
pub fn paint_ion_sky(painter: &Painter, rect: Rect, wide: bool) {
    if rect.width() < 12. || rect.height() < 12. {
        return;
    }
    let p = active_palette();
    let w = rect.width();
    let h = rect.height();
    let center = pos2(
        rect.left() + w * if wide { 0.715 } else { 0.53 },
        rect.top() + h * if wide { 0.34 } else { 0.44 },
    );
    let unit = w.min(h);
    let mut sky = Mesh::default();
    for (t, ink) in [
        (0.0, p.bg_void),
        (
            0.30,
            palette::mix_color(p.surface_0, p.accent_secondary, 0.065, 255),
        ),
        (
            0.62,
            palette::mix_color(p.surface_0, p.accent_secondary, 0.20, 255),
        ),
        (
            0.63,
            palette::mix_color(p.surface_0, p.accent_primary, 0.13, 255),
        ),
        (0.64, p.surface_1),
        (0.86, p.surface_0),
        (1.0, p.bg_void),
    ] {
        let y = rect.top() + t * h;
        let n = sky.vertices.len() as u32;
        sky.colored_vertex(pos2(rect.left(), y), ink);
        sky.colored_vertex(pos2(rect.right(), y), ink);
        if n >= 2 {
            sky.add_triangle(n - 2, n - 1, n);
            sky.add_triangle(n - 1, n + 1, n);
        }
    }
    let painter = painter.with_clip_rect(rect);
    painter.add(Shape::mesh(sky));
    let halo = unit * if wide { 0.47 } else { 0.72 };
    let mut glow = Mesh::default();
    glow.colored_vertex(center, palette::with_alpha(p.accent_secondary, 88));
    for i in 0..=64u32 {
        let a = TAU * (i as f32 / 64.);
        glow.colored_vertex(center + vec2(a.cos(), a.sin()) * halo, Color32::TRANSPARENT);
        if i > 0 {
            glow.add_triangle(0, i, i + 1);
        }
    }
    painter.add(Shape::mesh(glow));
    // Stable star positions: no random flicker, resampling or background timer.
    let count = if wide { 148 } else { 56 };
    for i in 0..count {
        let x = ((i * 67 + i * i * 57 + 19) % 991) as f32 / 991.;
        let y = ((i * 89 + i * i * 23 + 71) % 881) as f32 / 881.;
        let point = pos2(rect.left() + w * x, rect.top() + h * y * 0.607);
        let a = if i % 9 == 0 { 156 } else { 72 };
        let ink = if i % 7 == 0 {
            p.accent_warm
        } else {
            p.accent_highlight
        };
        painter.circle_filled(
            point,
            if i % 9 == 0 { 1.25 } else { 0.7 },
            palette::with_alpha(ink, a),
        );
    }
    for (radius, alpha) in [(0.68, 60), (0.72, 28)] {
        painter.circle_stroke(
            center,
            halo * radius,
            Stroke::new(0.85_f32, palette::with_alpha(p.accent_highlight, alpha)),
        );
    }
    let shine = rect.left() + w * if wide { 0.515 } else { 0.20 };
    for i in 1..54 {
        let t = i as f32 / 54.;
        let y = rect.top() + (0.64 + 0.35 * t * t) * h;
        let x = shine + (i as f32 * 7.27).sin() * unit * (0.02 + t * 0.18);
        let len = unit * (0.016 + 0.049 * (i as f32 * 1.71).sin().abs());
        let ink = if i % 3 == 0 {
            p.accent_primary
        } else {
            p.accent_secondary
        };
        painter.line_segment(
            [pos2(x - len, y), pos2(x + len, y)],
            Stroke::new(0.9_f32, palette::with_alpha(ink, (88.0 * (1. - t)) as u8)),
        );
    }
}

/// ION, D4 F4 A4 C5 E5 D5. The interval and the pitch of each note are
/// shared with mobile. No idle timer after the end of the phrase.
const ION_BEATS: [f32; 6] = [0., 0.75, 1.5, 2., 3.25, 4.];
const ION_SEMITONES: [f32; 6] = [0., 3., 7., 10., 14., 12.];
const ION_PHRASE_MS: f32 = 1880.0;

fn ion_attack(elapsed_ms: f32, i: usize, mode: MotionMode) -> f32 {
    if mode != MotionMode::Full {
        return 1.0;
    }
    ((elapsed_ms - ION_BEATS[i] * (60000.0 / 144.0)) / 210.0).clamp(0.0, 1.0)
}

pub fn paint_ion_signature(ui: &Ui, rect: Rect, salt: &'static str) {
    if rect.width() < 54. || rect.height() < 14. || !ui.is_rect_visible(rect) {
        return;
    }
    let mode = active_motion_mode();
    let t = if mode == MotionMode::Full {
        let id = ui.make_persistent_id(salt);
        let now = ui.input(|i| i.time);
        let start = ui.data_mut(|d| *d.get_temp_mut_or_insert_with::<f64>(id, || now));
        let delta_ms = ((now - start).max(0.0) * 1000.0) as f32;
        if delta_ms < ION_PHRASE_MS {
            crate::frame_scheduler::request_repaint_after_if_visible(
                ui.ctx(),
                crate::frame_scheduler::MEDIUM_FRAME_PERIOD,
            );
        }
        delta_ms
    } else {
        ION_PHRASE_MS
    };
    let tp = active_palette();
    let painter = ui.painter().with_clip_rect(rect);
    let rail = rect.shrink(5.0);
    let mut previous = None;
    for i in 0..6 {
        let p = pos2(
            rail.left() + rail.width() * ION_BEATS[i] / 4.0,
            rail.bottom() - rail.height() * ION_SEMITONES[i] / 14.0,
        );
        let phase = ion_attack(t, i, mode);
        let ripple = 4.0 * phase * (1.0 - phase);
        let ink = if i == 5 {
            tp.accent_warm
        } else {
            tp.accent_primary
        };
        if let Some(a) = previous {
            painter.line_segment(
                [a, p],
                Stroke::new(
                    1.1_f32,
                    palette::with_alpha(ink, (44.0 + 118.0 * phase) as u8),
                ),
            );
        }
        if ripple > 0.0 {
            painter.circle_filled(p, 5.0, palette::with_alpha(ink, (80.0 * ripple) as u8));
        }
        painter.circle_filled(
            p,
            1.3 + phase,
            palette::with_alpha(ink, (85.0 + 170.0 * phase) as u8),
        );
        previous = Some(p);
    }
}

#[cfg(test)]
mod ion_phrase_tests {
    use super::*;
    #[test]
    fn ion_stops_after_one_phrase_and_skips_motion_when_requested() {
        for i in 0..6 {
            let t = ION_BEATS[i] * 60000.0 / 144.0;
            assert!(ion_attack(t - 1., i, MotionMode::Full) < 0.001);
            assert_eq!(ion_attack(ION_PHRASE_MS, i, MotionMode::Full), 1.);
            assert_eq!(ion_attack(0., i, MotionMode::Reduced), 1.);
            assert_eq!(ion_attack(0., i, MotionMode::Off), 1.);
        }
    }

    #[test]
    fn jouska_circadian_light_and_modal_caps_stay_within_bounds() {
        for hour in 0..24 {
            for is_light in [false, true] {
                let (_sky, sky_a, _lan, lan_a) = circadian_light_for_hour(hour, is_light);
                assert!(sky_a <= 24, "hour={hour} sky_a={sky_a} exceeds 9.5% cap");
                assert!(lan_a <= 28, "hour={hour} lantern_a={lan_a} exceeds 11% cap");
            }
        }
        // 0ms 瞬收
        assert_eq!(modal_pop_anim_capped(0.0, 0.0, false), (0.0, 1.0, 0.0));
        // 错误抢占旁路立现
        assert_eq!(modal_pop_anim_capped(0.15, 30.0, true), (1.0, 1.0, 0.0));
        // G-050 580ms 并发硬帽强制落稳
        assert_eq!(modal_pop_anim_capped(0.32, 580.0, false), (1.0, 1.0, 0.0));
        // ION 120ms 按压微缩 0.982x 仅在 Full 非 Focus 生效
        assert!((visual_press_scale_factor(1.0, MotionMode::Full, false) - 0.982).abs() < 1e-4);
        assert_eq!(visual_press_scale_factor(1.0, MotionMode::Reduced, false), 1.0);
        assert_eq!(visual_press_scale_factor(1.0, MotionMode::Full, true), 1.0);
        // Toast 140ms 柔和滑出退场（Reduced 零位移纯淡出 / Off 瞬切）
        let (dx_full, a_full) = toast_exit_anim(0.07, MotionMode::Full, false);
        assert!(dx_full > 0.0 && a_full > 0.0 && a_full < 1.0);
        let (dx_red, a_red) = toast_exit_anim(0.045, MotionMode::Reduced, false);
        assert_eq!(dx_red, 0.0);
        assert!(a_red > 0.0 && a_red < 1.0);
        assert_eq!(toast_exit_anim(0.05, MotionMode::Off, false), (0.0, 1.0));
        // LG-002 内嵌卡片严格走 EmbeddedRelief（零二次模糊、折射为 0、接触影 <= 3.5）
        let tp = ThemeId::IonTide.palette();
        let raw = SdfSurfaceStyle::from_theme(&tp, None, None, None, None, false, None)
            .with_outer_l1_glass(&tp);
        let relief = apply_embedded_relief(raw, &tp);
        assert_eq!(relief.surface_role, SurfaceRole::EmbeddedRelief);
        assert_eq!(relief.blur_layer, BlurSourceLayer::None);
        assert_eq!(relief.blur_mix, 0.0);
        assert_eq!(relief.refraction_strength, 0.0);
        assert!(relief.shadow_blur <= 3.5);
    }

    #[test]
    fn semantic_badge_stays_single_line_in_narrow_horizontal_wrapped() {
        let ctx = egui::Context::default();
        let tp = ThemeId::EndfieldIndustrial.palette();
        let mut badge_heights = Vec::new();
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(260.0, 400.0))),
            ..Default::default()
        };
        let _ = ctx.run(raw, |ctx| {
            crate::theme::ensure_custom_font_families(ctx);
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.set_max_width(220.0);
                let row_resp = ui.horizontal_wrapped(|ui| {
                    for label in [
                        "ECHO-Pulse: 只读待采样 · 屏蔽 0",
                        "Huanqi 纪元: e#1 · 前缀锁定",
                        "Durability 1-Hop: 0 活 / 0 撤 (stable:0)",
                    ] {
                        let y0 = ui.cursor().top();
                        let start = ui.next_widget_position();
                        semantic_badge(ui, &tp, label, tp.semantic_ok);
                        let end = ui.min_rect().bottom();
                        let _ = (y0, start);
                        badge_heights.push(end - ui.max_rect().top());
                    }
                });
                let total_h = row_resp.response.rect.height();
                assert!(
                    total_h <= 120.0,
                    "semantic_badge 集合在 220px 宽内必须干净换行，不能塌陷成竖排长条: total_h={total_h}"
                );
            });
        });
        assert_eq!(badge_heights.len(), 3);
    }
}
