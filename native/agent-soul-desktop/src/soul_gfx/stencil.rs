//! `soul_gfx::stencil` —— 硬件 8-bit OpenGL Stencil 栈式异形裁切容器 (`with_sdf_clipped_surface`)。
//!
//! 工作机制：
//! - 利用 `egui_glow` 不触碰 `STENCIL_TEST` 的管线特性：
//!   1. **Pass 1（进入容器）**：首次探测并缓存 `STENCIL_BITS >= 8`；在局部 Scissor 框内清零（`depth == 0`）或递增
//!      （`depth > 0`）Stencil 缓冲至 `depth + 1`，同时绘制 SDF 阴影、渐变基体与毛玻璃折射底；离开回调前保持
//!      `STENCIL_TEST` 开启且 `glStencilFunc(GL_EQUAL, depth + 1, 0xFF)`、`glStencilMask(0x00)`！
//!   2. **中间层 (`add_contents`)**：`egui` 正常绘制任意文本、代码块、图表与贴图，自动获得像素级 45° 斜切角/六边形硬件裁切！
//!   3. **Pass 2（退出容器）**：递减或关闭 `STENCIL_TEST`（`depth == 0` 时直接 `glDisable(GL_STENCIL_TEST)`），
//!      并在最上方压顶绘制抗锯齿 3px 色柱、外描边、内缩双金线与迎光高光，彻底消除 Stencil 二值裁切锯齿！
//! - 无头测试或无 8-bit Stencil 环境自动无感回退至 `fallback_cpu` 双阶段多边形包裹。

use crate::soul_gfx::fallback_cpu::build_sdf_surface_cpu_shapes;
use crate::soul_gfx::gl_state::{
    cached_has_8bit_stencil, is_gl_ready, probe_stencil_8bit_once, FastCallbackGuard,
};
use crate::soul_gfx::{
    emit_gl_sdf_draw, shadow_pad_points, with_global_gl_engine, SdfSurfacePassMode, SdfSurfaceStyle,
};
use eframe::glow::{self, HasContext};
use egui::{Margin, Rect, Shape, Ui, UiBuilder};
use std::cell::Cell;
use std::sync::Arc;

thread_local! {
    static UI_STENCIL_DEPTH: Cell<u8> = const { Cell::new(0) };
}

/// 在硬件 8-bit Stencil 异形裁切表面内渲染任意 `egui` 子内容（支持最多 16 层嵌套；无 GL 自动回退 CPU 多边形）。
pub fn with_sdf_clipped_surface<R>(
    ui: &mut Ui,
    rect: Rect,
    style: &SdfSurfaceStyle,
    inner_margin: Margin,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> R {
    let can_try_gl_stencil = is_gl_ready() && cached_has_8bit_stencil() != Some(false);
    let depth = UI_STENCIL_DEPTH.with(|c| c.get());

    if !can_try_gl_stencil || depth >= 16 || rect.width() < 4.0 || rect.height() < 4.0 {
        return render_cpu_fallback_clipped(ui, rect, style, inner_margin, add_contents);
    }

    let pad_pt = shadow_pad_points(style);
    let outer_rect = rect.expand(pad_pt);
    let style_p1 = *style;
    let style_p2 = *style;
    let inner_rect_val = rect;

    // ── Pass 1: 写入局部 Stencil 掩码 (depth -> depth + 1) + 绘制阴影与渐变折射底 ──
    let cb_enter = egui::PaintCallback {
        rect: outer_rect,
        callback: Arc::new(eframe::egui_glow::CallbackFn::new(
            move |info, gl_painter| {
                let gl = gl_painter.gl();
                let restore_fbo = gl_painter.intermediate_fbo();
                let vp = info.viewport_in_pixels();
                let clip = info.clip_rect_in_pixels();
                if vp.width_px <= 0 || vp.height_px <= 0 || clip.width_px <= 0 || clip.height_px <= 0 { return; }
                unsafe {
                    let _guard = FastCallbackGuard::new(gl, restore_fbo);
                    if !probe_stencil_8bit_once(gl) {
                        // 若运行期首次发现无 8-bit Stencil，仍绘制完整 SDF 底板，不开启 STENCIL_TEST
                        with_global_gl_engine(gl, |eng| {
                            emit_gl_sdf_draw(
                                gl,
                                eng,
                                &info,
                                inner_rect_val,
                                &style_p1,
                                SdfSurfacePassMode::ShadowAndFillOnly,
                                false,
                            );
                        });
                        return;
                    }

                    let clip = info.clip_rect_in_pixels();
                    gl.enable(glow::SCISSOR_TEST);
                    gl.scissor(
                        clip.left_px,
                        clip.from_bottom_px,
                        clip.width_px,
                        clip.height_px,
                    );

                    // 1) 先正常绘制外扩阴影与底板填充（不受内部 Stencil 限制）
                    if depth == 0 {
                        gl.disable(glow::STENCIL_TEST);
                        gl.clear_stencil(0);
                        gl.stencil_mask(0xFF);
                        gl.clear(glow::STENCIL_BUFFER_BIT);
                        gl.stencil_mask(0x00);
                    } else {
                        gl.enable(glow::STENCIL_TEST);
                        gl.stencil_func(glow::EQUAL, depth as i32, 0xFF);
                        gl.stencil_mask(0x00);
                    }

                    with_global_gl_engine(gl, |eng| {
                        emit_gl_sdf_draw(
                            gl,
                            eng,
                            &info,
                            inner_rect_val,
                            &style_p1,
                            SdfSurfacePassMode::ShadowAndFillOnly,
                            false,
                        );

                        // 2) 仅对 SDF 内部像素 (d <= 0.0) 递增 Stencil 为 depth + 1（关闭颜色写）
                        gl.enable(glow::STENCIL_TEST);
                        gl.color_mask(false, false, false, false);
                        gl.stencil_mask(0xFF);
                        gl.stencil_func(glow::EQUAL, depth as i32, 0xFF);
                        gl.stencil_op(glow::KEEP, glow::KEEP, glow::INCR);

                        emit_gl_sdf_draw(
                            gl,
                            eng,
                            &info,
                            inner_rect_val,
                            &style_p1,
                            SdfSurfacePassMode::ShadowAndFillOnly,
                            true,
                        );

                        // 3) 锁定 Stencil 掩码供后续 egui 子图元硬件裁切！
                        gl.color_mask(true, true, true, true);
                        gl.stencil_mask(0x00);
                        gl.stencil_func(glow::EQUAL, (depth + 1) as i32, 0xFF);
                        gl.stencil_op(glow::KEEP, glow::KEEP, glow::KEEP);
                    });
                }
            },
        )),
    };
    ui.painter().add(Shape::Callback(cb_enter));

    // ── 中间层：在 Stencil 保护下渲染任意 egui 子控件 ─────────────────────────
    UI_STENCIL_DEPTH.with(|c| c.set(depth + 1));
    let content_rect = rect - inner_margin;
    let out = ui.scope_builder(UiBuilder::new().max_rect(content_rect), |child_ui| {
        child_ui.set_clip_rect(rect.intersect(child_ui.clip_rect()));
        add_contents(child_ui)
    });
    UI_STENCIL_DEPTH.with(|c| c.set(depth));

    // ── Pass 2: 弹出 Stencil 层级 + 压顶绘制抗锯齿色柱、双细线与外描边 ────────
    let cb_exit = egui::PaintCallback {
        rect: outer_rect,
        callback: Arc::new(eframe::egui_glow::CallbackFn::new(
            move |info, gl_painter| {
                let gl = gl_painter.gl();
                let restore_fbo = gl_painter.intermediate_fbo();
                let vp = info.viewport_in_pixels();
                let clip = info.clip_rect_in_pixels();
                if vp.width_px <= 0 || vp.height_px <= 0 || clip.width_px <= 0 || clip.height_px <= 0 { return; }
                unsafe {
                    let _guard = FastCallbackGuard::new(gl, restore_fbo);
                    let has_st = cached_has_8bit_stencil() == Some(true);
                    with_global_gl_engine(gl, |eng| {
                        if has_st {
                            if depth == 0 {
                                gl.disable(glow::STENCIL_TEST);
                                gl.stencil_mask(0x00);
                            } else {
                                // 嵌套情况：将内部 depth + 1 递减回外层 depth
                                gl.enable(glow::STENCIL_TEST);
                                gl.color_mask(false, false, false, false);
                                gl.stencil_mask(0xFF);
                                gl.stencil_func(glow::EQUAL, (depth + 1) as i32, 0xFF);
                                gl.stencil_op(glow::KEEP, glow::KEEP, glow::DECR);
                                emit_gl_sdf_draw(
                                    gl,
                                    eng,
                                    &info,
                                    inner_rect_val,
                                    &style_p2,
                                    SdfSurfacePassMode::ShadowAndFillOnly,
                                    true,
                                );
                                gl.color_mask(true, true, true, true);
                                gl.stencil_mask(0x00);
                                gl.stencil_func(glow::EQUAL, depth as i32, 0xFF);
                                gl.stencil_op(glow::KEEP, glow::KEEP, glow::KEEP);
                            }
                        }

                        // 压顶绘制抗锯齿 3px 色柱、内缩双细线与外描边
                        emit_gl_sdf_draw(
                            gl,
                            eng,
                            &info,
                            inner_rect_val,
                            &style_p2,
                            SdfSurfacePassMode::BorderAndRimOnly,
                            false,
                        );
                    });
                }
            },
        )),
    };
    ui.painter().add(Shape::Callback(cb_exit));

    out.inner
}

fn render_cpu_fallback_clipped<R>(
    ui: &mut Ui,
    rect: Rect,
    style: &SdfSurfaceStyle,
    inner_margin: Margin,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> R {
    for sh in build_sdf_surface_cpu_shapes(rect, style, SdfSurfacePassMode::ShadowAndFillOnly) {
        ui.painter().add(sh);
    }
    let content_rect = rect - inner_margin;
    let res = ui.scope_builder(UiBuilder::new().max_rect(content_rect), |child_ui| {
        child_ui.set_clip_rect(rect.intersect(child_ui.clip_rect()));
        add_contents(child_ui)
    });
    for sh in build_sdf_surface_cpu_shapes(rect, style, SdfSurfacePassMode::BorderAndRimOnly) {
        ui.painter().add(sh);
    }
    res.inner
}
