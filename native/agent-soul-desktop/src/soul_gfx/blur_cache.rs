//! `soul_gfx::blur_cache` —— 双层脏区缓存 3 级金字塔 Dual-Kawase 真毛玻璃管线：
//! - **L1 静态舞台模糊 (`ensure_l1_stage_backdrop_blur`)**：仅当 `(ThemeId, source_tex_hash, screen_w, screen_h, veil_rgba, blur_offset)`
//!   变化时，零拷贝读取 `gl_painter.texture(bg_tex_id)` 执行 `W/2 -> W/4 -> W/8 -> W/4 -> W/2` 5-tap Down + 8-tap Up 模糊；
//!   日常 60fps **0 次 FBO 切换、0 次 Blit、0 次 Callback**！
//! - **L2 Cinema Rack Focus 模态景深快照 (`paint_rack_focus_backdrop`)**：弹窗从关变开首帧（`modal_epoch` 变化）
//!   `blit_framebuffer`（内置 MSAA 1:1 Resolve 兼容保护）抓取一次主屏并跑 Dual-Kawase，后续帧单 Quad 叠加电影暗角。

use crate::soul_gfx::batch::SharedQuadGeometry;
use crate::soul_gfx::gl_state::{is_gl_ready, FastCallbackGuard};
use crate::soul_gfx::shaders::SoulGfxPrograms;
use crate::soul_gfx::with_global_gl_engine;
use crate::theme::{palette, ThemeId, ThemePalette};
use crate::ui_assets::compute_cover_uv;
use eframe::glow::{self, HasContext};
use egui::{pos2, Color32, CornerRadius, Painter, Rect, Shape, TextureId};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

/// L1 静态舞台模糊脏区键。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct L1BlurKey {
    pub theme: ThemeId,
    pub source_tex_hash: u64,
    pub screen_w: u32,
    pub screen_h: u32,
    pub veil_rgba: [u8; 4],
    pub blur_offset_milli: u32,
}

impl L1BlurKey {
    pub fn fast_hash(&self) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mut mix = |v: u64| {
            h ^= v;
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        };
        mix(self.theme.slot_index() as u64 + 1);
        mix(self.source_tex_hash);
        mix(((self.screen_w as u64) << 32) | (self.screen_h as u64));
        mix(u32::from_le_bytes(self.veil_rgba) as u64);
        mix(self.blur_offset_milli as u64);
        if h == 0 {
            1
        } else {
            h
        }
    }
}

static LAST_SUBMITTED_L1_HASH: AtomicU64 = AtomicU64::new(0);
static MODAL_RACK_FOCUS_EPOCH: AtomicU64 = AtomicU64::new(1);

/// 每次模态弹窗（如 `Ctrl+K` Command Palette 或灵境六层诊断模态）从关闭变为打开时调用，推进 L2 快照纪元。
#[inline]
pub fn bump_modal_rack_focus_epoch() -> u64 {
    MODAL_RACK_FOCUS_EPOCH.fetch_add(1, Ordering::Relaxed) + 1
}

#[inline]
pub fn current_modal_rack_focus_epoch() -> u64 {
    MODAL_RACK_FOCUS_EPOCH.load(Ordering::Relaxed)
}

#[inline]
pub fn reset_l1_submitted_hash() {
    LAST_SUBMITTED_L1_HASH.store(0, Ordering::Relaxed);
}

#[inline]
pub fn hash_egui_texture_id(tex_id: Option<TextureId>) -> u64 {
    match tex_id {
        None => 0,
        Some(TextureId::Managed(id)) => 0x1000_0000_0000_0000 ^ id,
        Some(TextureId::User(id)) => 0x2000_0000_0000_0000 ^ id,
    }
}

pub struct PyramidLevel {
    pub fbo: glow::Framebuffer,
    pub tex: glow::Texture,
    pub w: u32,
    pub h: u32,
}

impl PyramidLevel {
    unsafe fn create(gl: &glow::Context, w: u32, h: u32) -> Result<Self, String> {
        let fbo = gl
            .create_framebuffer()
            .map_err(|e| format!("create_framebuffer failed: {e}"))?;
        let tex = match gl.create_texture() {
            Ok(t) => t,
            Err(e) => {
                gl.delete_framebuffer(fbo);
                return Err(format!("create_texture failed: {e}"));
            }
        };

        gl.bind_texture(glow::TEXTURE_2D, Some(tex));
        gl.tex_parameter_i32(
            glow::TEXTURE_2D,
            glow::TEXTURE_MIN_FILTER,
            glow::LINEAR as i32,
        );
        gl.tex_parameter_i32(
            glow::TEXTURE_2D,
            glow::TEXTURE_MAG_FILTER,
            glow::LINEAR as i32,
        );
        gl.tex_parameter_i32(
            glow::TEXTURE_2D,
            glow::TEXTURE_WRAP_S,
            glow::CLAMP_TO_EDGE as i32,
        );
        gl.tex_parameter_i32(
            glow::TEXTURE_2D,
            glow::TEXTURE_WRAP_T,
            glow::CLAMP_TO_EDGE as i32,
        );
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::RGBA8 as i32,
            w as i32,
            h as i32,
            0,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            glow::PixelUnpackData::Slice(None),
        );

        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
        gl.framebuffer_texture_2d(
            glow::FRAMEBUFFER,
            glow::COLOR_ATTACHMENT0,
            glow::TEXTURE_2D,
            Some(tex),
            0,
        );
        let status = gl.check_framebuffer_status(glow::FRAMEBUFFER);
        gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        gl.bind_texture(glow::TEXTURE_2D, None);

        if status != glow::FRAMEBUFFER_COMPLETE {
            gl.delete_framebuffer(fbo);
            gl.delete_texture(tex);
            return Err(format!("incomplete blur FBO: 0x{status:X}"));
        }

        Ok(Self { fbo, tex, w, h })
    }

    unsafe fn resize(&mut self, gl: &glow::Context, w: u32, h: u32) {
        if self.w == w && self.h == h {
            return;
        }
        self.w = w;
        self.h = h;
        gl.bind_texture(glow::TEXTURE_2D, Some(self.tex));
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::RGBA8 as i32,
            w as i32,
            h as i32,
            0,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            glow::PixelUnpackData::Slice(None),
        );
        gl.bind_texture(glow::TEXTURE_2D, None);
    }

    unsafe fn destroy(self, gl: &glow::Context) {
        gl.delete_framebuffer(self.fbo);
        gl.delete_texture(self.tex);
    }
}

/// 3 级金字塔 (`W/2`, `W/4`, `W/8`) 离屏 FBO 容器。
#[derive(Default)]
pub struct BlurPyramid {
    pub levels: [Option<PyramidLevel>; 3],
    msaa_resolve: Option<PyramidLevel>,
}

#[inline]
fn capture_dimensions_valid(width: u32, height: u32) -> bool { width >= 2 && height >= 2 }

#[cfg(test)]
mod capture_dimension_tests {
    #[test]
    fn rejects_zero_and_one_pixel_dimensions() {
        assert!(!super::capture_dimensions_valid(0, 200));
        assert!(!super::capture_dimensions_valid(200, 0));
        assert!(!super::capture_dimensions_valid(1, 1));
        assert!(super::capture_dimensions_valid(2, 2));
    }
}

impl BlurPyramid {
    pub unsafe fn ensure_allocated(
        &mut self,
        gl: &glow::Context,
        screen_w: u32,
        screen_h: u32,
    ) -> Result<(), String> {
        let dims = [
            (
                (screen_w / 2).clamp(16, 2048),
                (screen_h / 2).clamp(16, 2048),
            ),
            ((screen_w / 4).clamp(8, 1024), (screen_h / 4).clamp(8, 1024)),
            ((screen_w / 8).clamp(4, 512), (screen_h / 8).clamp(4, 512)),
        ];
        for (idx, &(tw, th)) in dims.iter().enumerate() {
            match &mut self.levels[idx] {
                Some(lvl) => {
                    if lvl.w.abs_diff(tw) > 2 || lvl.h.abs_diff(th) > 2 {
                        lvl.resize(gl, tw, th);
                    }
                }
                None => {
                    self.levels[idx] = Some(PyramidLevel::create(gl, tw, th)?);
                }
            }
        }
        Ok(())
    }

    #[inline]
    pub fn output_texture(&self) -> Option<glow::Texture> {
        self.levels[0].as_ref().map(|l| l.tex)
    }

    /// 执行 `src_tex -> W/2 -> W/4 -> W/8 -> W/4 -> W/2` 5-tap Down + 8-tap Up Dual-Kawase 模糊。
    #[allow(clippy::too_many_arguments)]
    pub unsafe fn run_dual_kawase(
        &self,
        gl: &glow::Context,
        progs: &SoulGfxPrograms,
        quad: &SharedQuadGeometry,
        src_tex: glow::Texture,
        cover_uv: [f32; 4],
        veil_rgba: [f32; 4],
        flip_y: bool,
        blur_offset: f32,
    ) -> Option<glow::Texture> {
        let l0 = self.levels[0].as_ref()?;
        let l1 = self.levels[1].as_ref()?;
        let l2 = self.levels[2].as_ref()?;

        gl.disable(glow::SCISSOR_TEST);
        gl.disable(glow::BLEND);
        gl.disable(glow::DEPTH_TEST);
        gl.disable(glow::CULL_FACE);
        gl.disable(glow::STENCIL_TEST);
        gl.active_texture(glow::TEXTURE0);

        let eff_offset = blur_offset.clamp(0.5, 4.0);

        // ── 3 级 5-tap Downsample ──────────────────────────────────────────
        gl.use_program(Some(progs.down_prog));
        if let Some(loc) = &progs.down_u.tex {
            gl.uniform_1_i32(Some(loc), 0);
        }
        if let Some(loc) = &progs.down_u.offset {
            gl.uniform_1_f32(Some(loc), eff_offset);
        }

        // Down 0: src_tex -> l0 (W/2)
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(l0.fbo));
        gl.viewport(0, 0, l0.w as i32, l0.h as i32);
        gl.bind_texture(glow::TEXTURE_2D, Some(src_tex));
        if let Some(loc) = &progs.down_u.halfpixel {
            gl.uniform_2_f32(Some(loc), 0.5 / l0.w as f32, 0.5 / l0.h as f32);
        }
        if let Some(loc) = &progs.down_u.flip_y {
            gl.uniform_1_f32(Some(loc), if flip_y { 1.0 } else { 0.0 });
        }
        if let Some(loc) = &progs.down_u.cover_uv {
            gl.uniform_4_f32(
                Some(loc),
                cover_uv[0],
                cover_uv[1],
                cover_uv[2],
                cover_uv[3],
            );
        }
        if let Some(loc) = &progs.down_u.veil {
            gl.uniform_4_f32(
                Some(loc),
                veil_rgba[0],
                veil_rgba[1],
                veil_rgba[2],
                veil_rgba[3],
            );
        }
        quad.draw(gl);

        // 后续级无需二次翻转或叠加薄纱
        if let Some(loc) = &progs.down_u.flip_y {
            gl.uniform_1_f32(Some(loc), 0.0);
        }
        if let Some(loc) = &progs.down_u.cover_uv {
            gl.uniform_4_f32(Some(loc), 0.0, 0.0, 1.0, 1.0);
        }
        if let Some(loc) = &progs.down_u.veil {
            gl.uniform_4_f32(Some(loc), 0.0, 0.0, 0.0, 0.0);
        }

        // Down 1: l0 -> l1 (W/4)
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(l1.fbo));
        gl.viewport(0, 0, l1.w as i32, l1.h as i32);
        gl.bind_texture(glow::TEXTURE_2D, Some(l0.tex));
        if let Some(loc) = &progs.down_u.halfpixel {
            gl.uniform_2_f32(Some(loc), 0.5 / l1.w as f32, 0.5 / l1.h as f32);
        }
        quad.draw(gl);

        // Down 2: l1 -> l2 (W/8)
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(l2.fbo));
        gl.viewport(0, 0, l2.w as i32, l2.h as i32);
        gl.bind_texture(glow::TEXTURE_2D, Some(l1.tex));
        if let Some(loc) = &progs.down_u.halfpixel {
            gl.uniform_2_f32(Some(loc), 0.5 / l2.w as f32, 0.5 / l2.h as f32);
        }
        quad.draw(gl);

        // ── 2 级 8-tap Upsample ────────────────────────────────────────────
        gl.use_program(Some(progs.up_prog));
        if let Some(loc) = &progs.up_u.tex {
            gl.uniform_1_i32(Some(loc), 0);
        }
        if let Some(loc) = &progs.up_u.offset {
            gl.uniform_1_f32(Some(loc), eff_offset);
        }

        // Up 0: l2 -> l1 (W/4)
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(l1.fbo));
        gl.viewport(0, 0, l1.w as i32, l1.h as i32);
        gl.bind_texture(glow::TEXTURE_2D, Some(l2.tex));
        if let Some(loc) = &progs.up_u.halfpixel {
            gl.uniform_2_f32(Some(loc), 0.5 / l2.w as f32, 0.5 / l2.h as f32);
        }
        quad.draw(gl);

        // Up 1: l1 -> l0 (W/2)
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(l0.fbo));
        gl.viewport(0, 0, l0.w as i32, l0.h as i32);
        gl.bind_texture(glow::TEXTURE_2D, Some(l1.tex));
        if let Some(loc) = &progs.up_u.halfpixel {
            gl.uniform_2_f32(Some(loc), 0.5 / l1.w as f32, 0.5 / l1.h as f32);
        }
        quad.draw(gl);

        Some(l0.tex)
    }

    /// 从当前主屏幕（兼容 MSAA 4x 多采样默认缓冲）抓取一次快照并执行 Dual-Kawase 模糊。
    pub unsafe fn capture_screen_and_blur(
        &mut self,
        gl: &glow::Context,
        read_fbo: Option<glow::Framebuffer>,
        screen_w: u32,
        screen_h: u32,
        progs: &SoulGfxPrograms,
        quad: &SharedQuadGeometry,
        blur_offset: f32,
    ) -> Option<glow::Texture> {
        if !capture_dimensions_valid(screen_w, screen_h) { return None; }
        self.ensure_allocated(gl, screen_w, screen_h).ok()?;
        let l0_fbo = self.levels[0].as_ref()?.fbo;
        let l0_w = self.levels[0].as_ref()?.w;
        let l0_h = self.levels[0].as_ref()?.h;

        gl.disable(glow::SCISSOR_TEST);
        let _ = gl.get_error();

        // 优先尝试直接 Blit 到 W/2；若主屏开启了 MSAA 4x 导致跨尺寸 Blit 返回 INVALID_OPERATION，
        // 自动惰性启用 1:1 单采样 Resolve FBO 中转，100% 兼容 NVIDIA / AMD / Intel 全系驱动！
        // Probe before binding either target so the sample query cannot disturb READ/DRAW bindings.
        let samples = super::gl_state::probe_default_fbo_samples_once(gl);
        let must_resolve = read_fbo.is_none() && samples != Some(0) && samples != Some(1);
        let src_for_kawase = if must_resolve {
            let sw = screen_w;
            let sh = screen_h;
            match &mut self.msaa_resolve {
                Some(res) => res.resize(gl, sw, sh),
                None => self.msaa_resolve = PyramidLevel::create(gl, sw, sh).ok(),
            }
            let res = self.msaa_resolve.as_ref()?;
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, read_fbo);
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(res.fbo));
            gl.blit_framebuffer(0, 0, screen_w as i32, screen_h as i32, 0, 0, sw as i32, sh as i32, glow::COLOR_BUFFER_BIT, glow::NEAREST);
            if gl.get_error() != glow::NO_ERROR { return None; }
            res.tex
        } else {
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, read_fbo);
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(l0_fbo));
            gl.blit_framebuffer(0, 0, screen_w as i32, screen_h as i32, 0, 0, l0_w as i32, l0_h as i32, glow::COLOR_BUFFER_BIT, glow::LINEAR);
            if gl.get_error() != glow::NO_ERROR { return None; }
            self.levels[0].as_ref()?.tex
        };

        // 若已直接 Blit 到 l0_tex，为了避免读写同一纹理反馈环，从 l0 -> l1 -> l2 -> l1 -> l0 跑后 4 步；
        // 若经由 msaa_resolve.tex，则跑完整 5 步！
        let l0_tex = self.levels[0].as_ref()?.tex;
        if src_for_kawase == l0_tex {
            self.run_kawase_from_l0(gl, progs, quad, blur_offset)
        } else {
            self.run_dual_kawase(
                gl,
                progs,
                quad,
                src_for_kawase,
                [0.0, 0.0, 1.0, 1.0],
                [0.0, 0.0, 0.0, 0.0],
                false,
                blur_offset,
            )
        }
    }

    unsafe fn run_kawase_from_l0(
        &self,
        gl: &glow::Context,
        progs: &SoulGfxPrograms,
        quad: &SharedQuadGeometry,
        blur_offset: f32,
    ) -> Option<glow::Texture> {
        let l0 = self.levels[0].as_ref()?;
        let l1 = self.levels[1].as_ref()?;
        let l2 = self.levels[2].as_ref()?;

        gl.disable(glow::SCISSOR_TEST);
        gl.disable(glow::BLEND);
        gl.disable(glow::DEPTH_TEST);
        gl.disable(glow::CULL_FACE);
        gl.disable(glow::STENCIL_TEST);
        gl.active_texture(glow::TEXTURE0);

        let eff_offset = blur_offset.clamp(0.5, 4.0);
        gl.use_program(Some(progs.down_prog));
        if let Some(loc) = &progs.down_u.tex {
            gl.uniform_1_i32(Some(loc), 0);
        }
        if let Some(loc) = &progs.down_u.offset {
            gl.uniform_1_f32(Some(loc), eff_offset);
        }
        if let Some(loc) = &progs.down_u.flip_y {
            gl.uniform_1_f32(Some(loc), 0.0);
        }
        if let Some(loc) = &progs.down_u.cover_uv {
            gl.uniform_4_f32(Some(loc), 0.0, 0.0, 1.0, 1.0);
        }
        if let Some(loc) = &progs.down_u.veil {
            gl.uniform_4_f32(Some(loc), 0.0, 0.0, 0.0, 0.0);
        }

        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(l1.fbo));
        gl.viewport(0, 0, l1.w as i32, l1.h as i32);
        gl.bind_texture(glow::TEXTURE_2D, Some(l0.tex));
        if let Some(loc) = &progs.down_u.halfpixel {
            gl.uniform_2_f32(Some(loc), 0.5 / l1.w as f32, 0.5 / l1.h as f32);
        }
        quad.draw(gl);

        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(l2.fbo));
        gl.viewport(0, 0, l2.w as i32, l2.h as i32);
        gl.bind_texture(glow::TEXTURE_2D, Some(l1.tex));
        if let Some(loc) = &progs.down_u.halfpixel {
            gl.uniform_2_f32(Some(loc), 0.5 / l2.w as f32, 0.5 / l2.h as f32);
        }
        quad.draw(gl);

        gl.use_program(Some(progs.up_prog));
        if let Some(loc) = &progs.up_u.tex {
            gl.uniform_1_i32(Some(loc), 0);
        }
        if let Some(loc) = &progs.up_u.offset {
            gl.uniform_1_f32(Some(loc), eff_offset);
        }

        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(l1.fbo));
        gl.viewport(0, 0, l1.w as i32, l1.h as i32);
        gl.bind_texture(glow::TEXTURE_2D, Some(l2.tex));
        if let Some(loc) = &progs.up_u.halfpixel {
            gl.uniform_2_f32(Some(loc), 0.5 / l2.w as f32, 0.5 / l2.h as f32);
        }
        quad.draw(gl);

        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(l0.fbo));
        gl.viewport(0, 0, l0.w as i32, l0.h as i32);
        gl.bind_texture(glow::TEXTURE_2D, Some(l1.tex));
        if let Some(loc) = &progs.up_u.halfpixel {
            gl.uniform_2_f32(Some(loc), 0.5 / l1.w as f32, 0.5 / l1.h as f32);
        }
        quad.draw(gl);

        Some(l0.tex)
    }

    #[allow(dead_code)]
    pub unsafe fn clear_to_color(
        &self,
        gl: &glow::Context,
        rgba: [f32; 4],
    ) -> Option<glow::Texture> {
        let l0 = self.levels[0].as_ref()?;
        gl.disable(glow::SCISSOR_TEST);
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(l0.fbo));
        gl.viewport(0, 0, l0.w as i32, l0.h as i32);
        gl.clear_color(rgba[0], rgba[1], rgba[2], rgba[3]);
        gl.clear(glow::COLOR_BUFFER_BIT);
        Some(l0.tex)
    }

    /// 无静态壁纸时以 3 点低饱和氛围星云着色器渲染 `l0` 并执行 Dual-Kawase 柔化（缓存命中后静息 0Hz）。
    #[allow(clippy::too_many_arguments)]
    pub unsafe fn render_nebula_fallback_and_blur(
        &self,
        gl: &glow::Context,
        progs: &SoulGfxPrograms,
        quad: &SharedQuadGeometry,
        bg_void: [f32; 3],
        accent_primary: [f32; 3],
        accent_secondary: [f32; 3],
        accent_warm: [f32; 3],
        is_light: bool,
        blur_offset: f32,
    ) -> Option<glow::Texture> {
        let l0 = self.levels[0].as_ref()?;
        gl.disable(glow::SCISSOR_TEST);
        gl.disable(glow::BLEND);
        gl.disable(glow::DEPTH_TEST);
        gl.disable(glow::CULL_FACE);
        gl.disable(glow::STENCIL_TEST);

        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(l0.fbo));
        gl.viewport(0, 0, l0.w as i32, l0.h as i32);
        gl.use_program(Some(progs.nebula_prog));
        if let Some(loc) = &progs.nebula_u.bg_void {
            gl.uniform_3_f32(Some(loc), bg_void[0], bg_void[1], bg_void[2]);
        }
        if let Some(loc) = &progs.nebula_u.accent_primary {
            gl.uniform_3_f32(
                Some(loc),
                accent_primary[0],
                accent_primary[1],
                accent_primary[2],
            );
        }
        if let Some(loc) = &progs.nebula_u.accent_secondary {
            gl.uniform_3_f32(
                Some(loc),
                accent_secondary[0],
                accent_secondary[1],
                accent_secondary[2],
            );
        }
        if let Some(loc) = &progs.nebula_u.accent_warm {
            gl.uniform_3_f32(Some(loc), accent_warm[0], accent_warm[1], accent_warm[2]);
        }
        if let Some(loc) = &progs.nebula_u.is_light {
            gl.uniform_1_f32(Some(loc), if is_light { 1.0 } else { 0.0 });
        }
        quad.draw(gl);

        self.run_kawase_from_l0(gl, progs, quad, blur_offset)
    }

    pub unsafe fn destroy(&mut self, gl: &glow::Context) {
        for slot in &mut self.levels {
            if let Some(lvl) = slot.take() {
                lvl.destroy(gl);
            }
        }
        if let Some(res) = self.msaa_resolve.take() {
            res.destroy(gl);
        }
    }
}

/// 在主工作区首层调用：仅当 L1 脏区键发生变化时提交 1 次 Dual-Kawase 舞台背景预模糊。
/// 日常静息/打字/滚动帧中哈希命中，**0 次 Callback、0 次 FBO 切换、0 次 Blit**！
#[allow(clippy::too_many_arguments)]
pub fn ensure_l1_stage_backdrop_blur(
    painter: &Painter,
    screen_rect: Rect,
    theme: ThemeId,
    bg_tex_id: Option<TextureId>,
    bg_img_size: Option<[usize; 2]>,
    veil_color: Color32,
    blur_offset: f32,
) {
    if crate::theme::is_low_power_lite_mode()
        || !is_gl_ready()
        || screen_rect.width() < 32.0
        || screen_rect.height() < 32.0
    {
        return;
    }

    let ppp = painter.ctx().pixels_per_point().max(0.5);
    let sw = (screen_rect.width() * ppp).round().max(32.0) as u32;
    let sh = (screen_rect.height() * ppp).round().max(32.0) as u32;
    let veil_rgba = veil_color.to_srgba_unmultiplied();
    let key = L1BlurKey {
        theme,
        source_tex_hash: hash_egui_texture_id(bg_tex_id),
        screen_w: sw,
        screen_h: sh,
        veil_rgba,
        blur_offset_milli: (blur_offset.clamp(0.5, 4.0) * 1000.0).round() as u32,
    };

    let key_hash = key.fast_hash();
    if LAST_SUBMITTED_L1_HASH.load(Ordering::Relaxed) == key_hash {
        // 脏区未变：日常 60fps 直接跳过，零 GPU 状态切换！
        return;
    }
    LAST_SUBMITTED_L1_HASH.store(key_hash, Ordering::Relaxed);

    let cover = bg_img_size
        .map(|sz| compute_cover_uv(screen_rect, sz, 0.5, 0.5))
        .unwrap_or_else(|| Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)));
    let cover_arr = [cover.left(), cover.top(), cover.width(), cover.height()];
    let veil_f = [
        veil_rgba[0] as f32 / 255.0,
        veil_rgba[1] as f32 / 255.0,
        veil_rgba[2] as f32 / 255.0,
        veil_rgba[3] as f32 / 255.0,
    ];
    let tp_neb = theme.palette();
    let to_rgb_f = |c: Color32| -> [f32; 3] {
        let [r, g, b, _] = c.to_srgba_unmultiplied();
        [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0]
    };
    let neb_bg = to_rgb_f(tp_neb.bg_void);
    let neb_p = to_rgb_f(tp_neb.accent_primary);
    let neb_s = to_rgb_f(tp_neb.accent_secondary);
    let neb_w = to_rgb_f(tp_neb.accent_warm);
    let neb_light = tp_neb.is_light;

    let cb = egui::PaintCallback {
        rect: screen_rect,
        callback: Arc::new(eframe::egui_glow::CallbackFn::new(
            move |info, gl_painter| {
                let gl = gl_painter.gl();
                let restore_fbo = gl_painter.intermediate_fbo();
                let vp = info.viewport_in_pixels();
                let clip = info.clip_rect_in_pixels();
                if vp.width_px <= 0 || vp.height_px <= 0 || clip.width_px <= 0 || clip.height_px <= 0 { return; }
                let src_native = bg_tex_id.and_then(|id| gl_painter.texture(id));
                let [px_w, px_h] = info.screen_size_px;
                if px_w < 16 || px_h < 16 {
                    return;
                }
                unsafe {
                    let _guard = FastCallbackGuard::new(gl, restore_fbo);
                    with_global_gl_engine(gl, |eng| {
                        if eng.l1_cached_key == Some(key)
                            && eng.l1_pyramid.output_texture().is_some()
                        {
                            return;
                        }
                        if eng.l1_pyramid.ensure_allocated(gl, px_w, px_h).is_ok() {
                            if let Some(src_tex) = src_native {
                                let _ = eng.l1_pyramid.run_dual_kawase(
                                    gl,
                                    &eng.programs,
                                    &eng.quad,
                                    src_tex,
                                    cover_arr,
                                    veil_f,
                                    true,
                                    blur_offset,
                                );
                            } else {
                                let _ = eng.l1_pyramid.render_nebula_fallback_and_blur(
                                    gl,
                                    &eng.programs,
                                    &eng.quad,
                                    neb_bg,
                                    neb_p,
                                    neb_s,
                                    neb_w,
                                    neb_light,
                                    blur_offset,
                                );
                            }
                            eng.l1_cached_key = Some(key);
                        }
                    });
                }
            },
        )),
    };
    painter.add(Shape::Callback(cb));
}

/// 切入纯白极简低功耗模式时主动释放 L1/L2 Dual-Kawase 离屏模糊金字塔的 OpenGL FBO 与 RGBA8 纹理，立即归还显存。
pub fn purge_gl_blur_caches_on_next_frame(painter: &Painter, anchor: Rect) {
    reset_l1_submitted_hash();
    if !is_gl_ready() {
        return;
    }
    let tiny_rect = Rect::from_min_size(anchor.min, egui::vec2(1.0, 1.0));
    let cb = egui::PaintCallback {
        rect: tiny_rect,
        callback: Arc::new(eframe::egui_glow::CallbackFn::new(
            move |info, gl_painter| {
                let gl = gl_painter.gl();
                let restore_fbo = gl_painter.intermediate_fbo();
                let vp = info.viewport_in_pixels();
                let clip = info.clip_rect_in_pixels();
                if vp.width_px <= 0 || vp.height_px <= 0 || clip.width_px <= 0 || clip.height_px <= 0 { return; }
                unsafe {
                    let _guard = FastCallbackGuard::new(gl, restore_fbo);
                    with_global_gl_engine(gl, |eng| {
                        eng.l1_pyramid.destroy(gl);
                        eng.l1_cached_key = None;
                        eng.l2_pyramid.destroy(gl);
                        eng.l2_cached_epoch = 0;
                        eng.l2_cached_size = [0, 0];
                    });
                }
            },
        )),
    };
    painter.add(Shape::Callback(cb));
}

/// 绘制 L2 Cinema Rack Focus 模态一次性景深模糊快照 + 径向暗角背景（不透明度 1.0 兼容入口）。
#[allow(dead_code)]
pub fn paint_rack_focus_backdrop(painter: &Painter, screen_rect: Rect, tp: &ThemePalette) {
    paint_rack_focus_backdrop_alpha(painter, screen_rect, tp, 1.0);
}

/// 绘制支持平滑渐进不透明度 `alpha` (`0.0..=1.0`) 的 L2 Cinema Rack Focus 景深模糊暗幕。
pub fn paint_rack_focus_backdrop_alpha(
    painter: &Painter,
    screen_rect: Rect,
    tp: &ThemePalette,
    alpha: f32,
) {
    let a = if alpha.is_finite() {
        alpha.clamp(0.0, 1.0)
    } else {
        1.0
    };
    if a <= 0.005 || screen_rect.width() < 16.0 || screen_rect.height() < 16.0 {
        return;
    }

    if crate::theme::is_low_power_lite_mode() || !is_gl_ready() {
        // 低功耗模式 / 无头或非 GL 环境优雅回退：随 alpha 渐进的纯色半透明遮罩（零 FBO / 零模糊开销）
        let max_a = if tp.is_light { 126.0 } else { 172.0 };
        painter.rect_filled(
            screen_rect,
            CornerRadius::ZERO,
            palette::with_alpha(tp.bg_deep, (max_a * a).round() as u8),
        );
        return;
    }

    let epoch = current_modal_rack_focus_epoch();
    let tint_base = if tp.is_light {
        tp.surface_0
    } else {
        tp.bg_deep
    };
    let [tr, tg, tb, _] = tint_base.to_srgba_unmultiplied();
    let tint_alpha = (if tp.is_light { 0.42_f32 } else { 0.56_f32 }) * a;
    let tint_vec = [
        tr as f32 / 255.0,
        tg as f32 / 255.0,
        tb as f32 / 255.0,
        tint_alpha,
    ];
    let vignette = (if tp.is_light { 0.35_f32 } else { 0.68_f32 }) * a;

    let cb = egui::PaintCallback {
        rect: screen_rect,
        callback: Arc::new(eframe::egui_glow::CallbackFn::new(
            move |info, gl_painter| {
                let gl = gl_painter.gl();
                let restore_fbo = gl_painter.intermediate_fbo();
                let vp = info.viewport_in_pixels();
                let clip = info.clip_rect_in_pixels();
                if vp.width_px <= 0 || vp.height_px <= 0 || clip.width_px <= 0 || clip.height_px <= 0 { return; }
                let [sw, sh] = info.screen_size_px;
                if sw < 16 || sh < 16 {
                    return;
                }
                unsafe {
                    let _guard = FastCallbackGuard::new(gl, restore_fbo);
                    with_global_gl_engine(gl, |eng| {
                        if eng.l2_cached_epoch != epoch || eng.l2_cached_size != [sw, sh] {
                            if eng
                                .l2_pyramid
                                .capture_screen_and_blur(
                                    gl,
                                    restore_fbo,
                                    sw,
                                    sh,
                                    &eng.programs,
                                    &eng.quad,
                                    2.45,
                                )
                                .is_some()
                            {
                                eng.l2_cached_epoch = epoch;
                                eng.l2_cached_size = [sw, sh];
                            }
                        }

                        let Some(blur_tex) = eng.l2_pyramid.output_texture() else {
                            return;
                        };

                        gl.bind_framebuffer(glow::FRAMEBUFFER, restore_fbo);
                        let vp = info.viewport_in_pixels();
                        let clip = info.clip_rect_in_pixels();
                        gl.viewport(vp.left_px, vp.from_bottom_px, vp.width_px, vp.height_px);
                        gl.enable(glow::SCISSOR_TEST);
                        gl.scissor(
                            clip.left_px,
                            clip.from_bottom_px,
                            clip.width_px,
                            clip.height_px,
                        );
                        if a < 0.995 {
                            gl.enable(glow::BLEND);
                            gl.blend_func(glow::SRC_ALPHA, glow::ONE_MINUS_SRC_ALPHA);
                        } else {
                            gl.disable(glow::BLEND);
                        }
                        gl.disable(glow::DEPTH_TEST);
                        gl.disable(glow::CULL_FACE);

                        gl.use_program(Some(eng.programs.rack_prog));
                        gl.active_texture(glow::TEXTURE0);
                        gl.bind_texture(glow::TEXTURE_2D, Some(blur_tex));
                        if let Some(loc) = &eng.programs.rack_u.blur_tex {
                            gl.uniform_1_i32(Some(loc), 0);
                        }
                        if let Some(loc) = &eng.programs.rack_u.tint {
                            gl.uniform_4_f32(
                                Some(loc),
                                tint_vec[0],
                                tint_vec[1],
                                tint_vec[2],
                                tint_vec[3],
                            );
                        }
                        if let Some(loc) = &eng.programs.rack_u.vignette {
                            gl.uniform_1_f32(Some(loc), vignette);
                        }
                        if let Some(loc) = &eng.programs.rack_u.alpha {
                            gl.uniform_1_f32(Some(loc), a);
                        }
                        eng.quad.draw(gl);
                    });
                }
            },
        )),
    };
    painter.add(Shape::Callback(cb));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn l1_blur_key_hash_changes_on_any_dimension_or_theme_delta() {
        let base = L1BlurKey {
            theme: ThemeId::AbyssalBiolume,
            source_tex_hash: 42,
            screen_w: 1920,
            screen_h: 1080,
            veil_rgba: [5, 12, 24, 96],
            blur_offset_milli: 1500,
        };
        let mut diff_theme = base;
        diff_theme.theme = ThemeId::SpatialAstralStudy;
        assert_ne!(base.fast_hash(), diff_theme.fast_hash());

        let mut diff_size = base;
        diff_size.screen_w = 1921;
        assert_ne!(base.fast_hash(), diff_size.fast_hash());
    }

    #[test]
    fn modal_rack_focus_epoch_monotonically_advances() {
        let e0 = current_modal_rack_focus_epoch();
        let e1 = bump_modal_rack_focus_epoch();
        let e2 = bump_modal_rack_focus_epoch();
        assert!(e1 > e0);
        assert_eq!(e2, e1 + 1);
    }
}
