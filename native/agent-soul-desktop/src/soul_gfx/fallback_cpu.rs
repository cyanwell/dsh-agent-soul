//! `soul_gfx::fallback_cpu` —— 无头测试 (`cargo test`) 与无 GL Stencil 环境的高精多边形 CPU Mesh 渲染引擎。
//!
//! 精确支持 `ClipShape::RoundedRect`、`ClipShape::Chamfer45`（四角独立 45° 斜切）与 `ClipShape::Hexagon`（尖顶/平顶），
//! 输出包含柔和阴影、垂直渐变凸多边形、受斜切边界约束的左侧 3px 语义色柱、亚像素外描边、内缩双细线与顶部迎光高光。

use crate::soul_gfx::{ClipShape, SdfSurfacePassMode, SdfSurfaceStyle};
use crate::theme::palette;
use egui::epaint::{Mesh, Vertex, WHITE_UV};
use egui::{pos2, Color32, CornerRadius, Pos2, Rect, Shape, Stroke};
use std::f32::consts::{FRAC_PI_2, PI};

/// 生成任意 `ClipShape` 在给定 `rect` 内的顺时针闭合外轮廓顶点序列。
pub fn build_shape_perimeter_points(rect: Rect, shape: ClipShape) -> Vec<Pos2> {
    let w = rect.width().max(1.0);
    let h = rect.height().max(1.0);

    match shape {
        ClipShape::RoundedRect { radius } => {
            let r = radius.clamp(0.0, (w * 0.5).min(h * 0.5));
            if r <= 0.5 {
                return vec![
                    rect.left_top(),
                    rect.right_top(),
                    rect.right_bottom(),
                    rect.left_bottom(),
                ];
            }
            let segs = 6usize;
            let mut pts = Vec::with_capacity(4 * (segs + 1));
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
                for i in 0..=segs {
                    let a = a0 + (a1 - a0) * (i as f32 / segs as f32);
                    pts.push(pos2(cc.x + a.cos() * r, cc.y + a.sin() * r));
                }
            }
            pts
        }

        ClipShape::Chamfer45 { corners } => {
            let max_c = (w * 0.46).min(h * 0.46);
            let tl = corners[0].clamp(0.0, max_c);
            let tr = corners[1].clamp(0.0, max_c);
            let br = corners[2].clamp(0.0, max_c);
            let bl = corners[3].clamp(0.0, max_c);

            let mut pts = Vec::with_capacity(8);
            // 左上
            if tl > 0.25 {
                pts.push(pos2(rect.left(), rect.top() + tl));
                pts.push(pos2(rect.left() + tl, rect.top()));
            } else {
                pts.push(rect.left_top());
            }
            // 右上
            if tr > 0.25 {
                pts.push(pos2(rect.right() - tr, rect.top()));
                pts.push(pos2(rect.right(), rect.top() + tr));
            } else {
                pts.push(rect.right_top());
            }
            // 右下
            if br > 0.25 {
                pts.push(pos2(rect.right(), rect.bottom() - br));
                pts.push(pos2(rect.right() - br, rect.bottom()));
            } else {
                pts.push(rect.right_bottom());
            }
            // 左下
            if bl > 0.25 {
                pts.push(pos2(rect.left() + bl, rect.bottom()));
                pts.push(pos2(rect.left(), rect.bottom() - bl));
            } else {
                pts.push(rect.left_bottom());
            }
            pts
        }

        ClipShape::Hexagon { pointy_top } => {
            let cx = rect.center().x;
            let cy = rect.center().y;
            if pointy_top {
                let y_q1 = rect.top() + h * 0.25;
                let y_q3 = rect.bottom() - h * 0.25;
                vec![
                    pos2(cx, rect.top()),
                    pos2(rect.right(), y_q1),
                    pos2(rect.right(), y_q3),
                    pos2(cx, rect.bottom()),
                    pos2(rect.left(), y_q3),
                    pos2(rect.left(), y_q1),
                ]
            } else {
                let x_q1 = rect.left() + w * 0.25;
                let x_q3 = rect.right() - w * 0.25;
                vec![
                    pos2(x_q1, rect.top()),
                    pos2(x_q3, rect.top()),
                    pos2(rect.right(), cy),
                    pos2(x_q3, rect.bottom()),
                    pos2(x_q1, rect.bottom()),
                    pos2(rect.left(), cy),
                ]
            }
        }
    }
}

/// 构建 CPU 高精多边形图元列表（支持分段 PassMode，供 Stencil 回退直接包裹子内容）。
pub fn build_sdf_surface_cpu_shapes(
    rect: Rect,
    style: &SdfSurfaceStyle,
    mode: SdfSurfacePassMode,
) -> Vec<Shape> {
    if rect.width() < 2.0 || rect.height() < 2.0 {
        return Vec::new();
    }

    let mut out = Vec::with_capacity(8);
    let outline = build_shape_perimeter_points(rect, style.shape);
    if outline.len() < 3 {
        return out;
    }

    // ── 1. 阴影与基体填充阶段 ───────────────────────────────────────────────
    if mode != SdfSurfacePassMode::BorderAndRimOnly {
        if style.shadow_color.a() > 2 && style.shadow_blur > 0.5 {
            let base_a = style.shadow_color.a() as f32;
            let far_r = rect
                .expand(style.shadow_blur * 0.42)
                .translate(style.shadow_offset);
            let near_r = rect
                .expand(style.shadow_blur * 0.16)
                .translate(style.shadow_offset * 0.55);
            let far_pts = build_shape_perimeter_points(far_r, style.shape);
            let near_pts = build_shape_perimeter_points(near_r, style.shape);
            out.push(build_solid_polygon_mesh(
                far_r.center(),
                &far_pts,
                palette::with_alpha(style.shadow_color, (base_a * 0.45).clamp(0.0, 200.0) as u8),
            ));
            out.push(build_solid_polygon_mesh(
                near_r.center(),
                &near_pts,
                palette::with_alpha(style.shadow_color, (base_a * 0.72).clamp(0.0, 230.0) as u8),
            ));
        }

        // 垂直渐变主体凸扇形 Mesh
        out.push(build_vertical_gradient_polygon_mesh(
            rect,
            &outline,
            style.fill_top,
            style.fill_bottom,
        ));

        // 终末地 TacticalHud 纯算术 24px 微点阵 CPU 回退（严控顶点数，零纹理采样）
        if style.hud_grid_alpha > 0.001 && rect.width() >= 24.0 && rect.height() >= 24.0 {
            let dot_col = palette::mix_color(
                style.specular_rim,
                style.accent_color,
                0.25,
                (style.hud_grid_alpha.clamp(0.0, 0.35) * 255.0).round() as u8,
            );
            if dot_col.a() > 0 {
                let inset = 12.0_f32;
                let cols = (((rect.width() - inset * 2.0) / 24.0).floor().max(0.0) as usize).min(24);
                let rows = (((rect.height() - inset * 2.0) / 24.0).floor().max(0.0) as usize).min(16);
                for r_idx in 0..=rows {
                    let y = rect.top() + inset + r_idx as f32 * 24.0;
                    if y >= rect.bottom() - 4.0 {
                        break;
                    }
                    for c_idx in 0..=cols {
                        let x = rect.left() + inset + c_idx as f32 * 24.0;
                        if x >= rect.right() - 4.0 {
                            break;
                        }
                        out.push(Shape::circle_filled(pos2(x, y), 0.9, dot_col));
                    }
                }
            }
        }
    }

    // ── 2. 左侧 3px 抗锯齿色柱、内缩双细线、外描边与顶部迎光高光阶段 ─────────
    if mode != SdfSurfacePassMode::ShadowAndFillOnly {
        if style.left_bar_width > 0.2 && style.left_bar_color.a() > 2 {
            let inset_y = match style.shape {
                ClipShape::RoundedRect { radius } => radius.clamp(2.0, 14.0) * 0.72,
                ClipShape::Chamfer45 { corners } => corners[0].max(corners[3]).max(2.0) + 1.0,
                ClipShape::Hexagon { pointy_top } => {
                    if pointy_top {
                        rect.height() * 0.26
                    } else {
                        rect.height() * 0.42
                    }
                }
            };
            let y0 = (rect.top() + inset_y).min(rect.center().y - 1.0);
            let y1 = (rect.bottom() - inset_y).max(rect.center().y + 1.0);
            if y1 > y0 + 2.0 {
                let bar_rect = Rect::from_min_max(
                    pos2(rect.left() + 0.5, y0),
                    pos2((rect.left() + style.left_bar_width).min(rect.right()), y1),
                );
                out.push(Shape::rect_filled(
                    bar_rect,
                    CornerRadius::same(1),
                    style.left_bar_color,
                ));
            }
        }

        // 内缩双细线（如 AstrolabeLattice 3.5px 香槟金双框）
        if style.double_border_inset > 0.5 && style.double_border_color.a() > 2 {
            let inner_r = rect.shrink(style.double_border_inset);
            if inner_r.width() > 4.0 && inner_r.height() > 4.0 {
                let inner_shape = shrink_clip_shape(style.shape, style.double_border_inset);
                let inner_pts = build_shape_perimeter_points(inner_r, inner_shape);
                out.push(Shape::closed_line(
                    inner_pts,
                    Stroke::new(0.8_f32, style.double_border_color),
                ));
            }
        }

        // 顶部迎光高光细丝
        if style.shimmer_strength > 0.02 && rect.width() > 16.0 {
            let inset_x = match style.shape {
                ClipShape::RoundedRect { radius } => (radius * 0.7).min(rect.width() * 0.25),
                ClipShape::Chamfer45 { corners } => corners[0].max(corners[1]).max(3.0),
                ClipShape::Hexagon { .. } => rect.width() * 0.26,
            };
            let x0 = rect.left() + inset_x;
            let x1 = rect.right() - inset_x;
            if x1 > x0 + 4.0 {
                let rim_a = ((if style.is_light { 168.0 } else { 92.0 }) * style.shimmer_strength)
                    .clamp(0.0, 235.0) as u8;
                out.push(build_fading_top_rim(
                    x0,
                    x1,
                    rect.top() + 1.0,
                    palette::with_alpha(style.specular_rim, rim_a),
                ));
            }
        }

        // 单次 45° 精密扫光带 CPU 回退（仅在 0.001..0.999 弹簧活跃区间绘制）
        if style.sweep_progress.is_finite()
            && style.sweep_progress > 0.001
            && style.sweep_progress < 0.999
            && rect.width() > 24.0
            && rect.height() > 16.0
        {
            let p = style.sweep_progress.clamp(0.0, 1.0);
            let env = (p * PI).sin();
            let sweep_a = (env * if style.is_light { 36.0 } else { 54.0 }).clamp(0.0, 72.0) as u8;
            if sweep_a > 2 {
                let sweep_col = palette::mix_color(
                    style.accent_color,
                    style.specular_rim,
                    0.45,
                    sweep_a,
                );
                let cx = rect.left() + rect.width() * (-0.1 + 1.2 * p);
                let half_span = (rect.height() * 0.42).min(rect.width() * 0.35);
                let p0 = pos2(
                    (cx + half_span).clamp(rect.left() + 4.0, rect.right() - 4.0),
                    rect.top() + 2.0,
                );
                let p1 = pos2(
                    (cx - half_span).clamp(rect.left() + 4.0, rect.right() - 4.0),
                    rect.bottom() - 2.0,
                );
                out.push(Shape::line_segment([p0, p1], Stroke::new(8.0_f32, sweep_col)));
            }
        }

        // 双色光轨外辉光与外轮廓描边（兼容对角线双光轨与亚像素细线）
        let has_dual_rail = style.border_color_alt.a() > 2;
        if style.dual_rail_glow > 0.01 && (style.border_color.a() > 2 || has_dual_rail) {
            let glow_scale = style.dual_rail_glow.clamp(0.0, 2.0);
            let outer_pts = build_shape_perimeter_points(rect.expand(2.5), style.shape);
            if has_dual_rail {
                push_dual_rail_outline(
                    &mut out,
                    rect,
                    &outer_pts,
                    style.border_color_alt,
                    style.border_color,
                    (3.4 * glow_scale).clamp(1.5, 6.0),
                    0.22 * glow_scale,
                );
            } else {
                let ga =
                    ((style.border_color.a() as f32) * 0.22 * glow_scale).clamp(0.0, 96.0) as u8;
                out.push(Shape::closed_line(
                    outer_pts,
                    Stroke::new(
                        (3.4 * glow_scale).clamp(1.5, 6.0),
                        palette::with_alpha(style.border_color, ga),
                    ),
                ));
            }
        }

        if style.border_width > 0.05 && (style.border_color.a() > 2 || has_dual_rail) {
            let eff_w = style.border_width.max(0.6);
            if has_dual_rail {
                push_dual_rail_outline(
                    &mut out,
                    rect,
                    &outline,
                    style.border_color_alt,
                    style.border_color,
                    eff_w,
                    1.0,
                );
            } else {
                out.push(Shape::closed_line(
                    outline,
                    Stroke::new(eff_w, style.border_color),
                ));
            }
        }

        // ION × 终末地四角精密光学微角标（CPU 回退路径保持一致视觉语言与降级守卫）
        if style.ion_tactical_ticks > 0.05
            && !crate::theme::is_low_power_lite_mode()
            && !crate::ion::is_focus_solid_canvas(crate::theme::active_ion_window_mode())
            && crate::theme::active_motion_mode() != crate::theme::MotionMode::Off
            && rect.width() > 48.0
            && rect.height() > 28.0
        {
            let inset = 5.5_f32;
            let arm = 5.2_f32;
            let ta = (style.ion_tactical_ticks.clamp(0.0, 1.0) * if style.is_light { 110.0 } else { 190.0 }) as u8;
            let y_col = Color32::from_rgba_unmultiplied(0xFF, 0xE1, 0x00, ta);
            let c_col = Color32::from_rgba_unmultiplied(0x55, 0xF4, 0xF1, ta);
            let corners = [
                (pos2(rect.left() + inset, rect.top() + inset), 1.0_f32, 1.0_f32, y_col),
                (pos2(rect.right() - inset, rect.top() + inset), -1.0_f32, 1.0_f32, c_col),
                (pos2(rect.left() + inset, rect.bottom() - inset), 1.0_f32, -1.0_f32, c_col),
                (pos2(rect.right() - inset, rect.bottom() - inset), -1.0_f32, -1.0_f32, y_col),
            ];
            for (pt, sx, sy, col) in corners {
                out.push(Shape::line_segment([pt, pt + egui::vec2(arm * sx, 0.0)], Stroke::new(1.0_f32, col)));
                out.push(Shape::line_segment([pt, pt + egui::vec2(0.0, arm * sy)], Stroke::new(1.0_f32, col)));
            }
        }
    }

    out
}

fn push_dual_rail_outline(
    out: &mut Vec<Shape>,
    rect: Rect,
    pts: &[Pos2],
    alt_col: Color32,
    main_col: Color32,
    width: f32,
    alpha_scale: f32,
) {
    if pts.len() < 2 {
        return;
    }
    let center = rect.center();
    let half_w = (rect.width() * 0.5).max(1.0);
    let half_h = (rect.height() * 0.5).max(1.0);
    let [ar, ag, ab, aa] = alt_col.to_srgba_unmultiplied();
    let [br, bg, bb, ba] = main_col.to_srgba_unmultiplied();
    let n = pts.len();
    for i in 0..n {
        let p0 = pts[i];
        let p1 = pts[(i + 1) % n];
        let mx = (p0.x + p1.x) * 0.5 - center.x;
        let my = (p0.y + p1.y) * 0.5 - center.y;
        let rail_t = ((mx / half_w + my / half_h) * 0.35 + 0.5).clamp(0.0, 1.0);
        let inv = 1.0 - rail_t;
        let r = (ar as f32 * inv + br as f32 * rail_t).round() as u8;
        let g = (ag as f32 * inv + bg as f32 * rail_t).round() as u8;
        let b = (ab as f32 * inv + bb as f32 * rail_t).round() as u8;
        let a = ((aa as f32 * inv + ba as f32 * rail_t) * alpha_scale)
            .clamp(0.0, 255.0)
            .round() as u8;
        if a > 1 {
            out.push(Shape::line_segment(
                [p0, p1],
                Stroke::new(width, Color32::from_rgba_unmultiplied(r, g, b, a)),
            ));
        }
    }
}

fn shrink_clip_shape(shape: ClipShape, delta: f32) -> ClipShape {
    match shape {
        ClipShape::RoundedRect { radius } => ClipShape::RoundedRect {
            radius: (radius - delta).max(0.0),
        },
        ClipShape::Chamfer45 { corners } => ClipShape::Chamfer45 {
            corners: [
                (corners[0] - delta * 0.5).max(0.0),
                (corners[1] - delta * 0.5).max(0.0),
                (corners[2] - delta * 0.5).max(0.0),
                (corners[3] - delta * 0.5).max(0.0),
            ],
        },
        ClipShape::Hexagon { pointy_top } => ClipShape::Hexagon { pointy_top },
    }
}

fn build_solid_polygon_mesh(center: Pos2, pts: &[Pos2], color: Color32) -> Shape {
    let mut mesh = Mesh::default();
    mesh.vertices.push(Vertex {
        pos: center,
        uv: WHITE_UV,
        color,
    });
    for &p in pts {
        mesh.vertices.push(Vertex {
            pos: p,
            uv: WHITE_UV,
            color,
        });
    }
    let n = pts.len() as u32;
    for i in 0..n {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    Shape::mesh(mesh)
}

fn build_vertical_gradient_polygon_mesh(
    rect: Rect,
    pts: &[Pos2],
    top_col: Color32,
    bot_col: Color32,
) -> Shape {
    let mut mesh = Mesh::default();
    let inv_h = 1.0 / rect.height().max(1.0);
    let [tr, tg, tb, ta] = top_col.to_srgba_unmultiplied();
    let [br, bg, bb, ba] = bot_col.to_srgba_unmultiplied();
    let lerp_rgba = |t: f32| -> Color32 {
        let k = t.clamp(0.0, 1.0);
        let inv = 1.0 - k;
        Color32::from_rgba_unmultiplied(
            (tr as f32 * inv + br as f32 * k).round() as u8,
            (tg as f32 * inv + bg as f32 * k).round() as u8,
            (tb as f32 * inv + bb as f32 * k).round() as u8,
            (ta as f32 * inv + ba as f32 * k).round() as u8,
        )
    };

    mesh.vertices.push(Vertex {
        pos: rect.center(),
        uv: WHITE_UV,
        color: lerp_rgba(0.5),
    });
    for &pt in pts {
        let ty = ((pt.y - rect.top()) * inv_h).clamp(0.0, 1.0);
        mesh.vertices.push(Vertex {
            pos: pt,
            uv: WHITE_UV,
            color: lerp_rgba(ty),
        });
    }
    let n = pts.len() as u32;
    for i in 0..n {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    Shape::mesh(mesh)
}

fn build_fading_top_rim(x0: f32, x1: f32, y: f32, center_col: Color32) -> Shape {
    let xm = (x0 + x1) * 0.5;
    let half = 0.55_f32;
    let mut mesh = Mesh::default();
    mesh.vertices.push(Vertex {
        pos: pos2(x0, y - half),
        uv: WHITE_UV,
        color: Color32::TRANSPARENT,
    });
    mesh.vertices.push(Vertex {
        pos: pos2(xm, y - half),
        uv: WHITE_UV,
        color: center_col,
    });
    mesh.vertices.push(Vertex {
        pos: pos2(x1, y - half),
        uv: WHITE_UV,
        color: Color32::TRANSPARENT,
    });
    mesh.vertices.push(Vertex {
        pos: pos2(x0, y + half),
        uv: WHITE_UV,
        color: Color32::TRANSPARENT,
    });
    mesh.vertices.push(Vertex {
        pos: pos2(xm, y + half),
        uv: WHITE_UV,
        color: center_col,
    });
    mesh.vertices.push(Vertex {
        pos: pos2(x1, y + half),
        uv: WHITE_UV,
        color: Color32::TRANSPARENT,
    });
    mesh.add_triangle(0, 1, 4);
    mesh.add_triangle(0, 4, 3);
    mesh.add_triangle(1, 2, 5);
    mesh.add_triangle(1, 5, 4);
    Shape::mesh(mesh)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::soul_gfx::aesthetics::{
        paint_composer_role_beam, paint_horizon_island_lightblade, paint_rack_focus_scrim,
    };
    use crate::soul_gfx::gl_state::is_gl_ready;
    use crate::theme::{MotionMode, ThemeId};
    use egui::{vec2, RawInput};
    use std::time::Duration;

    fn assert_zero_hz_idle(out: &egui::FullOutput, label: &str) {
        let delay = out
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map(|v| v.repaint_delay)
            .unwrap_or(Duration::MAX);
        assert_eq!(
            delay, Duration::MAX,
            "{label} must preserve 0Hz idle (never call request_repaint), got delay={delay:?}"
        );
    }

    #[test]
    fn cpu_smoke_awakened_aesthetics_primitives_and_0hz_idle() {
        assert!(!is_gl_ready(), "unit tests must exercise CPU fallback path");

        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(960.0, 600.0));
        let card = Rect::from_min_size(pos2(60.0, 120.0), vec2(420.0, 140.0));
        let island = Rect::from_min_size(pos2(160.0, 12.0), vec2(480.0, 34.0));
        let make_raw = |time_s: f64| RawInput {
            screen_rect: Some(screen),
            time: Some(time_s),
            ..Default::default()
        };

        let ctx = egui::Context::default();
        // 预热 egui Context 首两帧自动布局重绘
        let _ = ctx.run(make_raw(0.0), |_| {});
        let _ = ctx.run(make_raw(0.02), |_| {});

        let ion = ThemeId::IonTide.palette();
        let p3r = ThemeId::P3rReload.palette();

        // 1. 三个已唤醒原语在 Full / Reduced / Off 全档位均安全输出 CPU 图元且 0Hz 静止
        for (idx, mode) in [MotionMode::Full, MotionMode::Reduced, MotionMode::Off]
            .into_iter()
            .enumerate()
        {
            let out = ctx.run(make_raw(0.10 + idx as f64 * 0.05), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let p = ui.painter();
                    paint_rack_focus_scrim(p, screen, 0.80, false);
                    paint_rack_focus_scrim(p, screen, 0.45, true);
                    paint_horizon_island_lightblade(
                        p,
                        island,
                        p3r.accent_primary,
                        p3r.accent_secondary,
                        Some(p3r.decor_seal),
                        1.25,
                        mode,
                    );
                    paint_composer_role_beam(
                        p,
                        card,
                        14.0,
                        ion.accent_primary,
                        ion.accent_secondary,
                        0.85,
                        1.25,
                        mode,
                    );
                });
            });
            assert!(
                !out.shapes.is_empty(),
                "CPU fallback primitives must emit shapes under {mode:?}"
            );
            assert_zero_hz_idle(&out, &format!("awakened_primitives_{mode:?}"));
        }

        // 2. 边界静默输入（progress=0 / focus=0 / 过窄尺寸）安全退出且维持 0Hz idle
        let out_idle = ctx.run(make_raw(0.50), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let p = ui.painter();
                paint_rack_focus_scrim(p, screen, 0.0, false);
                paint_horizon_island_lightblade(
                    p,
                    Rect::from_min_size(pos2(0.0, 0.0), vec2(24.0, 10.0)),
                    ion.accent_primary,
                    ion.accent_secondary,
                    None,
                    0.0,
                    MotionMode::Off,
                );
                paint_composer_role_beam(
                    p,
                    card,
                    12.0,
                    ion.accent_primary,
                    ion.accent_secondary,
                    0.0,
                    0.0,
                    MotionMode::Off,
                );
            });
        });
        assert_zero_hz_idle(&out_idle, "awakened_primitives_settled_or_zero");

        // 3. 核对基础 SDF 多边形 CPU Mesh 回退（RoundedRect / Chamfer45 / Hexagon）
        let tp = ThemeId::EndfieldIndustrial.palette();
        let style = SdfSurfaceStyle::from_theme(&tp, None, None, Some(tp.accent_primary), None, true, None);
        let shapes = build_sdf_surface_cpu_shapes(card, &style, SdfSurfacePassMode::AllInOne);
        assert!(!shapes.is_empty());
    }
}
