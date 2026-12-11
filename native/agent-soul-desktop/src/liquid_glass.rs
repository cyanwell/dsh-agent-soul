//! AgentSoulNative `liquid_glass` 兼容桥接层 —— 底层 100% 统一委托至 `crate::soul_gfx` 纯 Rust OpenGL 3.3 引擎。
//!
//! - `enable_gl_if_present` / `destroy_gl_resources` / `is_gl_liquid_glass_available` 直接联通 `soul_gfx`；
//! - `paint_liquid_glass_panel` / `paint_liquid_glass_panel_into_slot` / `build_liquid_glass_panel_shapes`
//!   自动按当前 `ThemePalette` 派生 `SdfSurfaceStyle`（支持 45° 非对称斜切、20px 液态真毛玻璃 L1 折射、
//!   0.5px 宣纸乌丝栏、香槟金内缩双框、迎光高光扫掠与无头测试高精多边形 CPU 回退）。

use crate::soul_gfx::{self, SdfSurfaceStyle};
use crate::theme::{ThemePalette, palette};
use egui::{Color32, CornerRadius, Painter, Pos2, Rect, Shape, pos2, vec2};

// ── AgentSoul v2.6 / v3.2 HORIZON & P3R GPU/CPU 美学渲染原语直接透出 ───────
#[allow(unused_imports)]
pub use crate::soul_gfx::aesthetics::{
    MoodBeamState, paint_composer_role_beam, paint_horizon_event_horizon_backdrop,
    paint_horizon_island_lightblade, paint_mood_border_beam, paint_p3r_diagonal_wipe,
    paint_p3r_prism_wipe, paint_rack_focus_scrim,
};

/// 查询当前进程是否启用了 `soul_gfx` OpenGL 3.3 硬件着色器通道。
#[allow(dead_code)]
#[inline]
pub fn is_gl_liquid_glass_available() -> bool {
    soul_gfx::is_gl_available()
}

/// 启动阶段激活 `soul_gfx` GL 硬件加速标志（幂等）。
#[inline]
pub fn enable_gl_if_present(cc: &eframe::CreationContext<'_>) -> bool {
    soul_gfx::enable_gl_if_present(cc)
}

/// 在 `eframe::App::on_exit(Some(gl))` 中安全释放全部 GL 资源（幂等）。
#[inline]
pub fn destroy_gl_resources(gl: &eframe::glow::Context) {
    soul_gfx::destroy_gl_resources(gl);
}

/// 构造双层物理阴影图元：全部批处理进 `egui` 单一 GPU Draw Call，零 `glGetIntegerv` 管线停顿。
pub fn build_sdf_shadow_shapes(
    rect: Rect,
    rounding: f32,
    contact_alpha: f32,
    ambient_alpha: f32,
    tint: Color32,
) -> Vec<Shape> {
    if rect.width() < 2.0 || rect.height() < 2.0 {
        return Vec::new();
    }
    let ca = contact_alpha.clamp(0.0, 1.0);
    let aa = ambient_alpha.clamp(0.0, 1.0);
    if ca <= 0.001 && aa <= 0.001 {
        return Vec::new();
    }
    build_cpu_sdf_shadow_shapes(rect, rounding, ca, aa, tint)
}

#[allow(dead_code)]
pub fn paint_sdf_shadow(
    painter: &Painter,
    rect: Rect,
    rounding: f32,
    contact_alpha: f32,
    ambient_alpha: f32,
    tint: Color32,
) {
    for sh in build_sdf_shadow_shapes(rect, rounding, contact_alpha, ambient_alpha, tint) {
        painter.add(sh);
    }
}

/// 构造真·Liquid Glass / 七曜自适应 SDF 光学面板图元（统一走 `soul_gfx::build_sdf_surface_shapes`）。
pub fn build_liquid_glass_panel_shapes(
    rect: Rect,
    rounding: f32,
    tp: &ThemePalette,
    accent: Option<Color32>,
    mouse_pos: Option<Pos2>,
) -> Vec<Shape> {
    if rect.width() < 2.0 || rect.height() < 2.0 {
        return Vec::new();
    }
    let radius_override = if rounding <= 0.5 || (rounding - 14.0).abs() < 0.6 {
        None
    } else {
        Some(rounding)
    };
    let hover_local = mouse_pos.filter(|&m| rect.expand(56.0).contains(m));
    let style = SdfSurfaceStyle::from_theme(
        tp,
        radius_override,
        None,
        accent,
        None,
        true,
        hover_local,
    );
    soul_gfx::build_sdf_surface_shapes(rect, &style)
}

/// 将七曜自适应 SDF 光学玻璃面板填入已预留的底层 `ShapeIdx` 插槽。
pub fn paint_liquid_glass_panel_into_slot(
    painter: &Painter,
    slot: egui::layers::ShapeIdx,
    rect: Rect,
    rounding: f32,
    tp: &ThemePalette,
    accent: Option<Color32>,
    mouse_pos: Option<Pos2>,
) {
    let shapes = build_liquid_glass_panel_shapes(rect, rounding, tp, accent, mouse_pos);
    painter.set(slot, Shape::Vec(shapes));
}

/// 直接绘制七曜自适应 SDF 光学玻璃面板。
pub fn paint_liquid_glass_panel(
    painter: &Painter,
    rect: Rect,
    rounding: f32,
    tp: &ThemePalette,
    mouse_pos: Option<Pos2>,
) {
    for sh in build_liquid_glass_panel_shapes(rect, rounding, tp, None, mouse_pos) {
        painter.add(sh);
    }
}

fn build_cpu_sdf_shadow_shapes(
    rect: Rect,
    rounding: f32,
    contact_alpha: f32,
    ambient_alpha: f32,
    tint: Color32,
) -> Vec<Shape> {
    let mut out = Vec::with_capacity(3);
    let r = rounding.clamp(0.0, 44.0).round() as u8;
    if ambient_alpha > 0.005 {
        let a_far = (ambient_alpha * 110.0).clamp(0.0, 180.0) as u8;
        let a_mid = (ambient_alpha * 165.0).clamp(0.0, 210.0) as u8;
        out.push(Shape::rect_filled(
            rect.expand2(vec2(6.0, 7.0)).translate(vec2(0.0, 7.0)),
            CornerRadius::same(r.saturating_add(6)),
            palette::with_alpha(tint, a_far),
        ));
        out.push(Shape::rect_filled(
            rect.expand2(vec2(3.0, 3.8)).translate(vec2(0.0, 4.0)),
            CornerRadius::same(r.saturating_add(3)),
            palette::with_alpha(tint, a_mid),
        ));
    }
    if contact_alpha > 0.005 {
        let a_contact = (contact_alpha * 220.0).clamp(0.0, 235.0) as u8;
        out.push(Shape::rect_filled(
            rect.expand2(vec2(1.0, 1.5)).translate(vec2(0.0, 2.0)),
            CornerRadius::same(r.saturating_add(1)),
            palette::with_alpha(tint, a_contact),
        ));
    }
    out
}

/// 生成对称 45° 斜切角八边形顶点（保留兼容辅助 API）。
#[allow(dead_code)]
pub fn chamfered_rect_points(rect: Rect, chamfer_px: f32) -> Vec<Pos2> {
    let c = chamfer_px
        .max(0.0)
        .min(rect.width() * 0.45)
        .min(rect.height() * 0.45);
    vec![
        pos2(rect.left() + c, rect.top()),
        pos2(rect.right() - c, rect.top()),
        pos2(rect.right(), rect.top() + c),
        pos2(rect.right(), rect.bottom() - c),
        pos2(rect.right() - c, rect.bottom()),
        pos2(rect.left() + c, rect.bottom()),
        pos2(rect.left(), rect.bottom() - c),
        pos2(rect.left(), rect.top() + c),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::ThemeId;
    use egui::RawInput;

    #[test]
    fn liquid_glass_headless_cpu_fallback_renders_all_seven_themes_safely() {
        assert!(!is_gl_liquid_glass_available());
        for theme in ThemeId::ALL {
            let tp = theme.palette();
            let ctx = egui::Context::default();
            let out = ctx.run(RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let rect = Rect::from_min_size(pos2(24.0, 24.0), vec2(260.0, 140.0));
                    paint_liquid_glass_panel(
                        ui.painter(),
                        rect,
                        14.0,
                        &tp,
                        Some(pos2(90.0, 70.0)),
                    );
                });
            });
            assert!(
                !out.shapes.is_empty(),
                "CPU SDF glass fallback must emit shapes for {:?}",
                theme
            );
        }
    }

    #[test]
    fn chamfered_rect_produces_valid_octagon() {
        let rect = Rect::from_min_size(pos2(10.0, 20.0), vec2(120.0, 60.0));
        let pts = chamfered_rect_points(rect, 6.0);
        assert_eq!(pts.len(), 8);
        assert_eq!(pts[0], pos2(16.0, 20.0));
        assert_eq!(pts[1], pos2(124.0, 20.0));
        assert_eq!(pts[2], pos2(130.0, 26.0));
    }

    #[test]
    fn v26_reexported_aesthetics_headless_smoke() {
        let ctx = egui::Context::default();
        let out = ctx.run(RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let r = Rect::from_min_size(pos2(16.0, 16.0), vec2(320.0, 180.0));
                paint_mood_border_beam(
                    ui.painter(),
                    r,
                    18.0,
                    MoodBeamState::Curious,
                    0.8,
                    crate::theme::MotionMode::Full,
                );
                paint_horizon_event_horizon_backdrop(
                    ui.painter(),
                    r,
                    &ThemeId::HorizonVoid.palette(),
                    0.2,
                    0.8,
                    crate::theme::MotionMode::Reduced,
                );
                paint_p3r_diagonal_wipe(
                    ui.painter(),
                    r,
                    0.4,
                    Color32::from_rgb(0x49, 0xE6, 0xFF),
                    Color32::from_rgb(0xE1, 0x1D, 0x48),
                );
                paint_rack_focus_scrim(ui.painter(), r, 0.75, true);
            });
        });
        assert!(!out.shapes.is_empty());
    }
}
