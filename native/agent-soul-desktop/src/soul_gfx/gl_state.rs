//! `soul_gfx::gl_state` —— 零日常 `glGetIntegerv` 开销的 OpenGL 3.3 状态守卫与 8-bit Stencil 硬件能力单次探测缓存。

use eframe::glow::{self, HasContext};
use std::sync::atomic::{AtomicBool, AtomicI8, Ordering};

/// 进程级标记：当前窗口是否拥有活跃的 `glow` OpenGL 上下文。
static GL_BACKEND_PRESENT: AtomicBool = AtomicBool::new(false);
/// 若着色器编译或 VAO 创建失败，自动熔断回退至 `fallback_cpu`，永不重复报错或黑屏。
static GL_PIPELINE_FAILED: AtomicBool = AtomicBool::new(false);
/// 硬件 Stencil 位数单次探测三态缓存：`0` = 尚未探测，`1` = `>= 8 bits`，`-1` = `< 8 bits`。
static STENCIL_8BIT_CAP: AtomicI8 = AtomicI8::new(0);
/// Default framebuffer sample count cache: 0 unknown, -1 unavailable/single-sample, positive count.
static DEFAULT_FBO_SAMPLES: AtomicI8 = AtomicI8::new(0);

#[inline]
pub fn set_gl_backend_present(present: bool) {
    GL_PIPELINE_FAILED.store(false, Ordering::Relaxed);
    if !present {
        STENCIL_8BIT_CAP.store(0, Ordering::Relaxed);
        DEFAULT_FBO_SAMPLES.store(0, Ordering::Relaxed);
    }
    GL_BACKEND_PRESENT.store(present, Ordering::Relaxed);
}

#[inline]
pub fn mark_gl_pipeline_failed() {
    GL_PIPELINE_FAILED.store(true, Ordering::Relaxed);
}

#[inline]
pub fn is_gl_ready() -> bool {
    GL_BACKEND_PRESENT.load(Ordering::Relaxed) && !GL_PIPELINE_FAILED.load(Ordering::Relaxed)
}

#[inline]
pub fn cached_has_8bit_stencil() -> Option<bool> {
    match STENCIL_8BIT_CAP.load(Ordering::Relaxed) {
        1 => Some(true),
        -1 => Some(false),
        _ => None,
    }
}

/// 整个进程生命周期仅在首次 GL 回调中探测 1 次默认帧缓冲区的 Stencil 位数，日常每帧 **0 次 `glGetIntegerv`**！
///
/// # Safety
/// 必须在持有当前线程有效 OpenGL 上下文的回调内调用。
pub unsafe fn probe_stencil_8bit_once(gl: &glow::Context) -> bool {
    match STENCIL_8BIT_CAP.load(Ordering::Relaxed) {
        1 => return true,
        -1 => return false,
        _ => {}
    }

    // OpenGL 3.3 Core Profile 标准查询默认帧缓冲 (0) 的 GL_STENCIL 附件位数
    gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, None);
    let _ = gl.get_error();
    let mut bits = gl.get_framebuffer_attachment_parameter_i32(
        glow::DRAW_FRAMEBUFFER,
        glow::STENCIL,
        glow::FRAMEBUFFER_ATTACHMENT_STENCIL_SIZE,
    );
    if gl.get_error() != glow::NO_ERROR || bits <= 0 {
        // 兼容 Compatibility Profile / 部分驱动实现
        let legacy_bits = gl.get_parameter_i32(glow::STENCIL_BITS);
        if gl.get_error() == glow::NO_ERROR && legacy_bits > bits {
            bits = legacy_bits;
        }
    }

    let ok = bits >= 8;
    STENCIL_8BIT_CAP.store(if ok { 1 } else { -1 }, Ordering::Relaxed);
    ok
}

/// 零 `glGetIntegerv` 管线停顿的极速 RAII OpenGL 回调守卫：
///
/// 利用 `egui_glow::Painter::paint_primitives` 在每次 `Callback` 结束后自动调用 `prepare_painting`
/// 恢复 Program / VAO / VBO / EBO / ActiveTexture / Blend / Scissor / Viewport / Cull / Depth 的特性，
/// 本守卫仅在 `Drop` 时通过纯写指令复位 `egui_glow` 未触碰的离屏 FBO、ColorMask 与 Stencil 写掩码。
pub struct FastCallbackGuard<'a> {
    gl: &'a glow::Context,
    restore_fbo: Option<glow::Framebuffer>,
}

impl<'a> FastCallbackGuard<'a> {
    #[inline]
    pub fn new(gl: &'a glow::Context, restore_fbo: Option<glow::Framebuffer>) -> Self {
        Self { gl, restore_fbo }
    }
}

impl Drop for FastCallbackGuard<'_> {
    fn drop(&mut self) {
        unsafe {
            self.gl
                .bind_framebuffer(glow::FRAMEBUFFER, self.restore_fbo);
            self.gl.color_mask(true, true, true, true);
            self.gl.stencil_mask(0x00);
            self.gl.active_texture(glow::TEXTURE0);
            self.gl.bind_texture(glow::TEXTURE_2D, None);
            self.gl.bind_vertex_array(None);
        }
    }
}

/// Probe default framebuffer MSAA once per active GL backend. Does not alter framebuffer bindings.
/// Returns `None` when the query fails, `Some(0|1)` for single-sample, or the sample count.
pub unsafe fn probe_default_fbo_samples_once(gl: &glow::Context) -> Option<i32> {
    let cached = DEFAULT_FBO_SAMPLES.load(Ordering::Relaxed);
    if cached != 0 { return Some(cached.max(0) as i32); }
    let _ = gl.get_error();
    let samples = gl.get_parameter_i32(glow::SAMPLES);
    let ok = gl.get_error() == glow::NO_ERROR && samples >= 0;
    DEFAULT_FBO_SAMPLES.store(if ok && samples > 1 { samples.clamp(2, i8::MAX as i32) as i8 } else { -1 }, Ordering::Relaxed);
    if ok { Some(samples) } else { None }
}
