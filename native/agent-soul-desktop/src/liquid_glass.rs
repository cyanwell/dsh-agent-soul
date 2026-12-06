//! AgentSoulNative v2.2 OpenGL 3.3 真·Liquid Glass 光学玻璃 & SDF 双层物理阴影引擎。
//!
//! 设计架构：
//! - 基于 `eframe::egui_glow::CallbackFn` + GLSL 330 core 着色器实现两项核心原语：
//!   1. `paint_sdf_shadow`：单 Pass 圆角矩形 SDF 物理接触影 + 漫反射环境轻影；
//!   2. `paint_liquid_glass_panel`：光学液态玻璃（支持 45° 微切角 / 圆角 SDF + 1.5px 迎光面方向性
//!      Specular Rim 高光描边 + 鼠标邻近微光扫掠 + 4% 无缝微颗粒抖动噪声 + 可选离屏 FBO
//!      Dual-Kawase 模糊折射采样）。
//! - 严格 RAII `GlStateGuard`：进入任意 GL 回调时完整快照 `egui_glow` 的 VAO/VBO/Program/FBO/
//!   ActiveTexture/Texture2D/Blend/Viewport/Scissor/Depth/Cull 状态，`Drop` 时 100% 原样恢复；
//! - 自动安全回退：在无头测试（`cargo test`）、非 GL 渲染器或 FBO/着色器编译失败环境下自动
//!   无感回退至高精 CPU 圆角/切角 Mesh 光学玻璃与双层软阴影，保证 **0 崩、0 黑屏**。

use crate::theme::{palette, ThemePalette};
use eframe::glow::{self, HasContext};
use egui::epaint::{Mesh, Vertex, WHITE_UV};
use egui::{
    pos2, vec2, Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke, StrokeKind,
};
use std::f32::consts::{FRAC_PI_2, PI};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// 运行期标记主视口是否成功初始化了 OpenGL 3.3 Liquid Glass 管线。
static GL_LIQUID_GLASS_ENABLED: AtomicBool = AtomicBool::new(false);

/// 查询当前进程是否启用了 OpenGL 3.3 Liquid Glass 硬件着色器通道。
pub fn is_gl_liquid_glass_available() -> bool {
    GL_LIQUID_GLASS_ENABLED.load(Ordering::Relaxed)
}

/// 进程级惰性 GL 资源句柄：首次进入 `egui_glow::CallbackFn` 时在共享 GL 上下文中编译着色器，
/// `on_exit(Some(gl))` 中由 `destroy_gl_resources(gl)` 完整销毁，零显存泄漏。
static GLOBAL_GL_RESOURCES: Mutex<Option<LiquidGlassGlResources>> = Mutex::new(None);
static GLOBAL_GL_FAILED: AtomicBool = AtomicBool::new(false);

/// 启动阶段激活 GL 硬件加速标志（当 `cc.gl.is_some()` 时启用，首次渲染帧惰性编译着色器）。
pub fn enable_gl_if_present(cc: &eframe::CreationContext<'_>) -> bool {
    let ok = cc.gl.is_some();
    GLOBAL_GL_FAILED.store(false, Ordering::Relaxed);
    GL_LIQUID_GLASS_ENABLED.store(ok, Ordering::Relaxed);
    ok
}

/// 在 `eframe::App::on_exit(Some(gl))` 中安全释放全部 GLSL Program、VAO、VBO 与 FBO。
pub fn destroy_gl_resources(gl: &glow::Context) {
    GL_LIQUID_GLASS_ENABLED.store(false, Ordering::Relaxed);
    if let Ok(mut guard) = GLOBAL_GL_RESOURCES.lock() {
        if let Some(res) = guard.take() {
            res.destroy(gl);
        }
    }
}

// ═════════════════════════════════════════════════════════════════════════════
// 严格 RAII OpenGL 状态守卫 (`GlStateGuard`)
// ═════════════════════════════════════════════════════════════════════════════

/// 离开 `egui_glow::CallbackFn` 前 100% 恢复 `egui_glow` 的全部 OpenGL 状态。
pub struct GlStateGuard<'a> {
    gl: &'a glow::Context,
    program: Option<glow::Program>,
    vao: Option<glow::VertexArray>,
    vbo: Option<glow::Buffer>,
    fbo: Option<glow::Framebuffer>,
    active_texture: u32,
    texture_2d: Option<glow::Texture>,
    viewport: [i32; 4],
    scissor_box: [i32; 4],
    scissor_enabled: bool,
    blend_enabled: bool,
    blend_src_rgb: u32,
    blend_dst_rgb: u32,
    blend_src_alpha: u32,
    blend_dst_alpha: u32,
    blend_eq_rgb: u32,
    blend_eq_alpha: u32,
    depth_enabled: bool,
    cull_enabled: bool,
}

impl<'a> GlStateGuard<'a> {
    /// 捕获当前 GL 上下文的关键渲染管线状态。
    ///
    /// # Safety
    /// 必须在持有当前线程有效 OpenGL 上下文的回调内调用。
    pub unsafe fn capture(gl: &'a glow::Context) -> Self {
        let mut viewport = [0i32; 4];
        gl.get_parameter_i32_slice(glow::VIEWPORT, &mut viewport);
        let mut scissor_box = [0i32; 4];
        gl.get_parameter_i32_slice(glow::SCISSOR_BOX, &mut scissor_box);

        let cur_prog = gl.get_parameter_i32(glow::CURRENT_PROGRAM) as u32;
        let cur_vao = gl.get_parameter_i32(glow::VERTEX_ARRAY_BINDING) as u32;
        let cur_vbo = gl.get_parameter_i32(glow::ARRAY_BUFFER_BINDING) as u32;
        let cur_fbo = gl.get_parameter_i32(glow::FRAMEBUFFER_BINDING) as u32;
        let active_texture = gl.get_parameter_i32(glow::ACTIVE_TEXTURE) as u32;
        let cur_tex = gl.get_parameter_i32(glow::TEXTURE_BINDING_2D) as u32;

        Self {
            gl,
            program: std::num::NonZeroU32::new(cur_prog).map(glow::NativeProgram),
            vao: std::num::NonZeroU32::new(cur_vao).map(glow::NativeVertexArray),
            vbo: std::num::NonZeroU32::new(cur_vbo).map(glow::NativeBuffer),
            fbo: std::num::NonZeroU32::new(cur_fbo).map(glow::NativeFramebuffer),
            active_texture,
            texture_2d: std::num::NonZeroU32::new(cur_tex).map(glow::NativeTexture),
            viewport,
            scissor_box,
            scissor_enabled: gl.is_enabled(glow::SCISSOR_TEST),
            blend_enabled: gl.is_enabled(glow::BLEND),
            blend_src_rgb: gl.get_parameter_i32(glow::BLEND_SRC_RGB) as u32,
            blend_dst_rgb: gl.get_parameter_i32(glow::BLEND_DST_RGB) as u32,
            blend_src_alpha: gl.get_parameter_i32(glow::BLEND_SRC_ALPHA) as u32,
            blend_dst_alpha: gl.get_parameter_i32(glow::BLEND_DST_ALPHA) as u32,
            blend_eq_rgb: gl.get_parameter_i32(glow::BLEND_EQUATION_RGB) as u32,
            blend_eq_alpha: gl.get_parameter_i32(glow::BLEND_EQUATION_ALPHA) as u32,
            depth_enabled: gl.is_enabled(glow::DEPTH_TEST),
            cull_enabled: gl.is_enabled(glow::CULL_FACE),
        }
    }
}

impl Drop for GlStateGuard<'_> {
    fn drop(&mut self) {
        unsafe {
            self.gl.bind_framebuffer(glow::FRAMEBUFFER, self.fbo);
            self.gl.use_program(self.program);
            self.gl.bind_vertex_array(self.vao);
            self.gl.bind_buffer(glow::ARRAY_BUFFER, self.vbo);
            self.gl.active_texture(self.active_texture);
            self.gl.bind_texture(glow::TEXTURE_2D, self.texture_2d);
            self.gl.viewport(
                self.viewport[0],
                self.viewport[1],
                self.viewport[2],
                self.viewport[3],
            );
            self.gl.scissor(
                self.scissor_box[0],
                self.scissor_box[1],
                self.scissor_box[2],
                self.scissor_box[3],
            );
            set_gl_cap(self.gl, glow::SCISSOR_TEST, self.scissor_enabled);
            set_gl_cap(self.gl, glow::BLEND, self.blend_enabled);
            self.gl.blend_func_separate(
                self.blend_src_rgb,
                self.blend_dst_rgb,
                self.blend_src_alpha,
                self.blend_dst_alpha,
            );
            self.gl
                .blend_equation_separate(self.blend_eq_rgb, self.blend_eq_alpha);
            set_gl_cap(self.gl, glow::DEPTH_TEST, self.depth_enabled);
            set_gl_cap(self.gl, glow::CULL_FACE, self.cull_enabled);
        }
    }
}

#[inline]
unsafe fn set_gl_cap(gl: &glow::Context, cap: u32, enabled: bool) {
    if enabled {
        gl.enable(cap);
    } else {
        gl.disable(cap);
    }
}

// ═════════════════════════════════════════════════════════════════════════════
// GLSL 330 core 着色器与可选离屏 Dual-Kawase FBO 模糊折射管线
// ═════════════════════════════════════════════════════════════════════════════

const VERT_FULLSCREEN_QUAD: &str = r#"#version 330 core
layout (location = 0) in vec2 a_pos;
out vec2 v_uv;
void main() {
    v_uv = a_pos * 0.5 + 0.5;
    gl_Position = vec4(a_pos, 0.0, 1.0);
}
"#;

const FRAG_SDF_SHADOW: &str = r#"#version 330 core
in vec2 v_uv;
out vec4 frag_color;

uniform vec2 u_total_size;
uniform vec2 u_box_size;
uniform float u_radius;
uniform float u_chamfer;
uniform float u_contact_alpha;
uniform float u_ambient_alpha;
uniform vec3 u_tint;

float sd_round_box(vec2 p, vec2 b, float r) {
    vec2 q = abs(p) - b + vec2(r);
    return min(max(q.x, q.y), 0.0) + length(max(q, 0.0)) - r;
}

float sd_chamfer_box(vec2 p, vec2 b, float c) {
    vec2 q = abs(p) - b;
    float d_rect = max(q.x, q.y);
    float d_diag = (q.x + q.y + c) * 0.70710678;
    return max(d_rect, d_diag);
}

void main() {
    vec2 px = (v_uv - 0.5) * u_total_size;
    // 接触影向下微偏 2px，环境漫反射影向下偏 6px
    vec2 half_b = u_box_size * 0.5;
    float d_contact = (u_chamfer > 0.5)
        ? sd_chamfer_box(px - vec2(0.0, -2.0), half_b, u_chamfer)
        : sd_round_box(px - vec2(0.0, -2.0), half_b, u_radius);
    float d_ambient = (u_chamfer > 0.5)
        ? sd_chamfer_box(px - vec2(0.0, -6.5), half_b, u_chamfer)
        : sd_round_box(px - vec2(0.0, -6.5), half_b, u_radius);

    float contact = exp(-max(d_contact, 0.0) * max(d_contact, 0.0) / 18.0) * u_contact_alpha;
    float ambient = exp(-max(d_ambient, 0.0) * max(d_ambient, 0.0) / 220.0) * u_ambient_alpha;
    float alpha = clamp(contact + ambient, 0.0, 0.92);
    frag_color = vec4(u_tint * alpha, alpha);
}
"#;

const FRAG_LIQUID_GLASS: &str = r#"#version 330 core
in vec2 v_uv;
out vec4 frag_color;

uniform vec2 u_size;
uniform float u_radius;
uniform float u_chamfer;
uniform vec4 u_fill;
uniform vec3 u_accent;
uniform vec3 u_rim;
uniform vec2 u_mouse;
uniform float u_has_mouse;
uniform float u_is_light;
uniform float u_has_bg_tex;
uniform sampler2D u_bg_tex;

float sd_round_box(vec2 p, vec2 b, float r) {
    vec2 q = abs(p) - b + vec2(r);
    return min(max(q.x, q.y), 0.0) + length(max(q, 0.0)) - r;
}

float sd_chamfer_box(vec2 p, vec2 b, float c) {
    vec2 q = abs(p) - b;
    float d_rect = max(q.x, q.y);
    float d_diag = (q.x + q.y + c) * 0.70710678;
    return max(d_rect, d_diag);
}

float hash12(vec2 p) {
    vec3 p3 = fract(vec3(p.xyx) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

void main() {
    // 统一成 UI 坐标系：左上 (0,0)，右下 u_size
    vec2 local_px = vec2(v_uv.x * u_size.x, (1.0 - v_uv.y) * u_size.y);
    vec2 p = local_px - u_size * 0.5;
    vec2 half_b = u_size * 0.5;

    float d = (u_chamfer > 0.5)
        ? sd_chamfer_box(p, half_b, u_chamfer)
        : sd_round_box(p, half_b, u_radius);

    float aa = 1.0 - smoothstep(-0.75, 0.75, d);
    if (aa <= 0.001) {
        discard;
    }

    // 1. 垂直微光学渐变基体
    float vy = clamp(local_px.y / max(u_size.y, 1.0), 0.0, 1.0);
    vec3 base_col = u_fill.rgb;
    float top_lift = (u_is_light > 0.5) ? 0.025 : 0.032;
    base_col += vec3(top_lift) * (1.0 - vy) - vec3(0.012) * vy;
    base_col = mix(base_col, u_accent, (1.0 - vy) * ((u_is_light > 0.5) ? 0.03 : 0.055));

    // 可选离屏 Dual-Kawase 模糊折射混合
    if (u_has_bg_tex > 0.5) {
        vec2 edge_dir = normalize(p + vec2(0.0001));
        float edge_zone = smoothstep(-14.0, 0.0, d);
        vec2 refract_uv = clamp(v_uv + edge_dir * edge_zone * 0.012, vec2(0.002), vec2(0.998));
        vec3 bg_blur = texture(u_bg_tex, refract_uv).rgb;
        float glass_mix = (u_is_light > 0.5) ? 0.22 : 0.28;
        base_col = mix(base_col, bg_blur, glass_mix);
    }

    // 2. 1.5px 迎光面方向性 Specular Rim 高光描边（左上 35° 光源）
    float rim_mask = smoothstep(-2.0, -0.5, d) * (1.0 - smoothstep(-0.2, 0.8, d));
    vec2 n_approx = normalize(p / max(half_b, vec2(1.0)) + vec2(0.0001));
    float dir_light = clamp(dot(n_approx, normalize(vec2(-0.62, -0.78))) * 0.5 + 0.5, 0.0, 1.0);
    float rim_strength = (u_is_light > 0.5) ? (0.28 + 0.42 * dir_light) : (0.14 + 0.44 * dir_light);
    base_col = mix(base_col, u_rim, rim_mask * rim_strength);

    // 3. 鼠标邻近微光扫掠 (Specular Hover Sweep)
    if (u_has_mouse > 0.5) {
        float dist = length(local_px - u_mouse);
        float sweep = exp(-dist * dist / (140.0 * 140.0));
        float sweep_gain = (u_is_light > 0.5) ? 0.07 : 0.14;
        base_col += mix(u_accent, u_rim, 0.45) * (sweep * sweep_gain);
        // 鼠标靠近边界时增强迎光描边
        base_col += u_accent * (rim_mask * sweep * 0.35);
    }

    // 4. 4% 屏幕空间高频微颗粒噪声（消除色带 + 宣纸/磨砂质感）
    float grain = (hash12(gl_FragCoord.xy) - 0.5) * 0.04;
    base_col = clamp(base_col + vec3(grain), 0.0, 1.0);

    float out_a = clamp(u_fill.a * aa, 0.0, 1.0);
    frag_color = vec4(base_col * out_a, out_a);
}
"#;

const FRAG_KAWASE_BLUR: &str = r#"#version 330 core
in vec2 v_uv;
out vec4 frag_color;
uniform sampler2D u_tex;
uniform vec2 u_half_pixel;
uniform float u_offset;
void main() {
    vec2 o = u_half_pixel * u_offset;
    vec4 sum = texture(u_tex, v_uv) * 4.0;
    sum += texture(u_tex, v_uv - o);
    sum += texture(u_tex, v_uv + o);
    sum += texture(u_tex, v_uv + vec2(o.x, -o.y));
    sum += texture(u_tex, v_uv - vec2(o.x, -o.y));
    frag_color = sum / 8.0;
}
"#;

struct LiquidGlassGlResources {
    shadow_prog: glow::Program,
    glass_prog: glow::Program,
    blur_prog: Option<glow::Program>,
    vao: glow::VertexArray,
    vbo: glow::Buffer,
    fbo_a: Option<(glow::Framebuffer, glow::Texture, i32, i32)>,
    fbo_b: Option<(glow::Framebuffer, glow::Texture, i32, i32)>,
}

impl LiquidGlassGlResources {
    fn new(gl: &glow::Context) -> Result<Self, String> {
        unsafe {
            let shadow_prog = compile_program(gl, VERT_FULLSCREEN_QUAD, FRAG_SDF_SHADOW)?;
            let glass_prog = match compile_program(gl, VERT_FULLSCREEN_QUAD, FRAG_LIQUID_GLASS) {
                Ok(p) => p,
                Err(e) => {
                    gl.delete_program(shadow_prog);
                    return Err(e);
                }
            };
            let blur_prog = compile_program(gl, VERT_FULLSCREEN_QUAD, FRAG_KAWASE_BLUR).ok();

            let vao = gl
                .create_vertex_array()
                .map_err(|e| format!("create_vertex_array failed: {e}"))?;
            let vbo = gl
                .create_buffer()
                .map_err(|e| format!("create_buffer failed: {e}"))?;

            let quad: [f32; 12] = [
                -1.0, -1.0, 1.0, -1.0, 1.0, 1.0, -1.0, -1.0, 1.0, 1.0, -1.0, 1.0,
            ];
            let bytes = std::slice::from_raw_parts(
                quad.as_ptr() as *const u8,
                std::mem::size_of_val(&quad),
            );
            gl.bind_vertex_array(Some(vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes, glow::STATIC_DRAW);
            gl.enable_vertex_attrib_array(0);
            gl.vertex_attrib_pointer_f32(0, 2, glow::FLOAT, false, 8, 0);
            gl.bind_buffer(glow::ARRAY_BUFFER, None);
            gl.bind_vertex_array(None);

            Ok(Self {
                shadow_prog,
                glass_prog,
                blur_prog,
                vao,
                vbo,
                fbo_a: None,
                fbo_b: None,
            })
        }
    }

    /// 按面板尺寸确保两个半分辨率离屏 FBO，执行 2-pass Dual-Kawase 模糊折射；失败则静默返回 `None`。
    unsafe fn capture_and_blur_backdrop(
        &mut self,
        gl: &glow::Context,
        src_x: i32,
        src_y: i32,
        src_w: i32,
        src_h: i32,
        cur_fbo: Option<glow::Framebuffer>,
    ) -> Option<glow::Texture> {
        let blur_prog = self.blur_prog?;
        if src_w < 32 || src_h < 32 || src_w > 4096 || src_h > 4096 {
            return None;
        }
        let bw = (src_w / 2).max(16);
        let bh = (src_h / 2).max(16);

        ensure_fbo(gl, &mut self.fbo_a, bw, bh)?;
        ensure_fbo(gl, &mut self.fbo_b, bw, bh)?;

        let (fbo_a, tex_a, _, _) = self.fbo_a?;
        let (fbo_b, tex_b, _, _) = self.fbo_b?;

        // 1. 从当前默认/主帧缓冲 blit 到半分辨率 FBO A
        gl.bind_framebuffer(glow::READ_FRAMEBUFFER, cur_fbo);
        gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(fbo_a));
        gl.blit_framebuffer(
            src_x,
            src_y,
            src_x + src_w,
            src_y + src_h,
            0,
            0,
            bw,
            bh,
            glow::COLOR_BUFFER_BIT,
            glow::LINEAR,
        );

        // 2. Dual-Kawase Pass 1: A -> B
        gl.disable(glow::SCISSOR_TEST);
        gl.disable(glow::BLEND);
        gl.viewport(0, 0, bw, bh);
        gl.use_program(Some(blur_prog));
        gl.bind_vertex_array(Some(self.vao));
        gl.active_texture(glow::TEXTURE0);
        if let Some(loc) = gl.get_uniform_location(blur_prog, "u_tex") {
            gl.uniform_1_i32(Some(&loc), 0);
        }
        if let Some(loc) = gl.get_uniform_location(blur_prog, "u_half_pixel") {
            gl.uniform_2_f32(Some(&loc), 0.5 / bw as f32, 0.5 / bh as f32);
        }

        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo_b));
        gl.bind_texture(glow::TEXTURE_2D, Some(tex_a));
        if let Some(loc) = gl.get_uniform_location(blur_prog, "u_offset") {
            gl.uniform_1_f32(Some(&loc), 1.5);
        }
        gl.draw_arrays(glow::TRIANGLES, 0, 6);

        // 3. Dual-Kawase Pass 2: B -> A
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo_a));
        gl.bind_texture(glow::TEXTURE_2D, Some(tex_b));
        if let Some(loc) = gl.get_uniform_location(blur_prog, "u_offset") {
            gl.uniform_1_f32(Some(&loc), 2.5);
        }
        gl.draw_arrays(glow::TRIANGLES, 0, 6);

        gl.bind_framebuffer(glow::FRAMEBUFFER, cur_fbo);
        Some(tex_a)
    }

    fn destroy(mut self, gl: &glow::Context) {
        unsafe {
            if let Some((fbo, tex, _, _)) = self.fbo_a.take() {
                gl.delete_framebuffer(fbo);
                gl.delete_texture(tex);
            }
            if let Some((fbo, tex, _, _)) = self.fbo_b.take() {
                gl.delete_framebuffer(fbo);
                gl.delete_texture(tex);
            }
            if let Some(p) = self.blur_prog.take() {
                gl.delete_program(p);
            }
            gl.delete_program(self.shadow_prog);
            gl.delete_program(self.glass_prog);
            gl.delete_buffer(self.vbo);
            gl.delete_vertex_array(self.vao);
        }
    }
}

unsafe fn ensure_fbo(
    gl: &glow::Context,
    slot: &mut Option<(glow::Framebuffer, glow::Texture, i32, i32)>,
    w: i32,
    h: i32,
) -> Option<()> {
    if let Some((_, _, cw, ch)) = *slot {
        if cw == w && ch == h {
            return Some(());
        }
    }
    if let Some((old_fbo, old_tex, _, _)) = slot.take() {
        gl.delete_framebuffer(old_fbo);
        gl.delete_texture(old_tex);
    }
    let fbo = gl.create_framebuffer().ok()?;
    let tex = gl.create_texture().ok()?;
    gl.bind_texture(glow::TEXTURE_2D, Some(tex));
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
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
        w,
        h,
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
        return None;
    }
    *slot = Some((fbo, tex, w, h));
    Some(())
}

unsafe fn compile_program(
    gl: &glow::Context,
    vert_src: &str,
    frag_src: &str,
) -> Result<glow::Program, String> {
    let vs = gl.create_shader(glow::VERTEX_SHADER)?;
    gl.shader_source(vs, vert_src);
    gl.compile_shader(vs);
    if !gl.get_shader_compile_status(vs) {
        let log = gl.get_shader_info_log(vs);
        gl.delete_shader(vs);
        return Err(format!("vertex shader error: {log}"));
    }

    let fs = gl.create_shader(glow::FRAGMENT_SHADER)?;
    gl.shader_source(fs, frag_src);
    gl.compile_shader(fs);
    if !gl.get_shader_compile_status(fs) {
        let log = gl.get_shader_info_log(fs);
        gl.delete_shader(vs);
        gl.delete_shader(fs);
        return Err(format!("fragment shader error: {log}"));
    }

    let prog = gl.create_program()?;
    gl.attach_shader(prog, vs);
    gl.attach_shader(prog, fs);
    gl.link_program(prog);
    gl.detach_shader(prog, vs);
    gl.detach_shader(prog, fs);
    gl.delete_shader(vs);
    gl.delete_shader(fs);
    if !gl.get_program_link_status(prog) {
        let log = gl.get_program_info_log(prog);
        gl.delete_program(prog);
        return Err(format!("program link error: {log}"));
    }
    Ok(prog)
}

#[inline]
fn color_to_rgb_f32(c: Color32) -> [f32; 3] {
    let [r, g, b, _] = c.to_srgba_unmultiplied();
    [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0]
}

#[inline]
fn color_to_rgba_f32(c: Color32) -> [f32; 4] {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    [
        r as f32 / 255.0,
        g as f32 / 255.0,
        b as f32 / 255.0,
        a as f32 / 255.0,
    ]
}

// ═════════════════════════════════════════════════════════════════════════════
// 公开绘制 API（GL 硬件加速优先 + CPU 高精 Mesh 自动无感回退）
// ═════════════════════════════════════════════════════════════════════════════

/// 绘制单 Pass SDF 双层物理阴影（近场接触影 + 远场漫反射环境轻影）。
/// - 当 OpenGL 3.3 可用时提交 GLSL `sdf_shadow` 回调（自动 RAII 恢复全部 GL 状态）；
/// - 否则自动无缝回退到高精 CPU 双层柔化阴影。
/// 构造 SDF 双层物理阴影图元（GL 可用时为硬件 Shader Callback，否则为高精 CPU 软影）。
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

    if is_gl_liquid_glass_available() && !GLOBAL_GL_FAILED.load(Ordering::Relaxed) {
        let pad = 22.0_f32;
        let outer = rect.expand(pad);
        let rgb = color_to_rgb_f32(tint);
        let box_w = rect.width();
        let box_h = rect.height();
        let total_w = outer.width();
        let total_h = outer.height();
        let radius = rounding.clamp(0.0, (box_w * 0.5).min(box_h * 0.5));

        let cb = egui::PaintCallback {
            rect: outer,
            callback: Arc::new(eframe::egui_glow::CallbackFn::new(
                move |info, gl_painter| {
                    let gl = gl_painter.gl();
                    let vp = info.viewport_in_pixels();
                    if vp.width_px <= 0 || vp.height_px <= 0 {
                        return;
                    }
                    unsafe {
                        let _guard = GlStateGuard::capture(gl);
                        let Ok(mut res_guard) = GLOBAL_GL_RESOURCES.lock() else {
                            return;
                        };
                        if res_guard.is_none() {
                            match LiquidGlassGlResources::new(gl) {
                                Ok(r) => *res_guard = Some(r),
                                Err(_) => {
                                    GLOBAL_GL_FAILED.store(true, Ordering::Relaxed);
                                    return;
                                }
                            }
                        }
                        let Some(res) = res_guard.as_ref() else {
                            return;
                        };

                        let clip = info.clip_rect_in_pixels();
                        gl.enable(glow::SCISSOR_TEST);
                        gl.scissor(clip.left_px, clip.from_bottom_px, clip.width_px, clip.height_px);
                        gl.viewport(vp.left_px, vp.from_bottom_px, vp.width_px, vp.height_px);
                        gl.disable(glow::DEPTH_TEST);
                        gl.disable(glow::CULL_FACE);
                        gl.enable(glow::BLEND);
                        gl.blend_func_separate(
                            glow::ONE,
                            glow::ONE_MINUS_SRC_ALPHA,
                            glow::ONE,
                            glow::ONE_MINUS_SRC_ALPHA,
                        );

                        gl.use_program(Some(res.shadow_prog));
                        let ppp = info.pixels_per_point.max(0.5);
                        if let Some(loc) = gl.get_uniform_location(res.shadow_prog, "u_total_size") {
                            gl.uniform_2_f32(Some(&loc), total_w * ppp, total_h * ppp);
                        }
                        if let Some(loc) = gl.get_uniform_location(res.shadow_prog, "u_box_size") {
                            gl.uniform_2_f32(Some(&loc), box_w * ppp, box_h * ppp);
                        }
                        if let Some(loc) = gl.get_uniform_location(res.shadow_prog, "u_radius") {
                            gl.uniform_1_f32(Some(&loc), radius * ppp);
                        }
                        if let Some(loc) = gl.get_uniform_location(res.shadow_prog, "u_chamfer") {
                            gl.uniform_1_f32(Some(&loc), 0.0);
                        }
                        if let Some(loc) = gl.get_uniform_location(res.shadow_prog, "u_contact_alpha") {
                            gl.uniform_1_f32(Some(&loc), ca);
                        }
                        if let Some(loc) = gl.get_uniform_location(res.shadow_prog, "u_ambient_alpha") {
                            gl.uniform_1_f32(Some(&loc), aa);
                        }
                        if let Some(loc) = gl.get_uniform_location(res.shadow_prog, "u_tint") {
                            gl.uniform_3_f32(Some(&loc), rgb[0], rgb[1], rgb[2]);
                        }
                        gl.bind_vertex_array(Some(res.vao));
                        gl.draw_arrays(glow::TRIANGLES, 0, 6);
                    }
                },
            )),
        };
        return vec![Shape::Callback(cb)];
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

/// 构造真·Liquid Glass 光学玻璃面板图元（可用于直接绘制或填入底层 `bg_slot`，绝不遮挡子内容）。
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

    let shadow_tint = if tp.is_light {
        Color32::from_rgb(0x18, 0x24, 0x22)
    } else {
        tp.bg_deep
    };
    let (contact_a, ambient_a) = if tp.is_light {
        (0.11, 0.08)
    } else {
        (0.42, 0.24)
    };
    let mut shapes = build_sdf_shadow_shapes(rect, rounding, contact_a, ambient_a, shadow_tint);
    let accent_col = accent.unwrap_or(tp.accent_primary);

    if is_gl_liquid_glass_available() && !GLOBAL_GL_FAILED.load(Ordering::Relaxed) {
        let base_fill = accent
            .map(|c| {
                palette::mix_color(
                    tp.bg_glass_strong,
                    c,
                    if tp.is_light { 0.025 } else { 0.045 },
                    tp.bg_glass_strong.a(),
                )
            })
            .unwrap_or(tp.bg_glass_strong);
        let fill_rgba = color_to_rgba_f32(base_fill);
        let accent_rgb = color_to_rgb_f32(accent_col);
        let rim_rgb = color_to_rgb_f32(tp.specular_rim);
        let is_light_f = if tp.is_light { 1.0_f32 } else { 0.0_f32 };
        let chamfer = if tp.use_chamfer { tp.chamfer_px } else { 0.0 };
        let radius = rounding.clamp(0.0, (rect.width() * 0.5).min(rect.height() * 0.5));
        let local_mouse = mouse_pos.map(|m| vec2(m.x - rect.left(), m.y - rect.top()));
        let w = rect.width();
        let h = rect.height();

        let cb = egui::PaintCallback {
            rect,
            callback: Arc::new(eframe::egui_glow::CallbackFn::new(
                move |info, gl_painter| {
                    let gl = gl_painter.gl();
                    let vp = info.viewport_in_pixels();
                    if vp.width_px <= 0 || vp.height_px <= 0 {
                        return;
                    }
                    unsafe {
                        let guard = GlStateGuard::capture(gl);
                        let cur_fbo = guard.fbo;
                        let Ok(mut res_guard) = GLOBAL_GL_RESOURCES.lock() else {
                            return;
                        };
                        if res_guard.is_none() {
                            match LiquidGlassGlResources::new(gl) {
                                Ok(r) => *res_guard = Some(r),
                                Err(_) => {
                                    GLOBAL_GL_FAILED.store(true, Ordering::Relaxed);
                                    return;
                                }
                            }
                        }
                        let Some(res) = res_guard.as_mut() else {
                            return;
                        };

                        let blurred_tex = res.capture_and_blur_backdrop(
                            gl,
                            vp.left_px,
                            vp.from_bottom_px,
                            vp.width_px,
                            vp.height_px,
                            cur_fbo,
                        );

                        let clip = info.clip_rect_in_pixels();
                        gl.enable(glow::SCISSOR_TEST);
                        gl.scissor(clip.left_px, clip.from_bottom_px, clip.width_px, clip.height_px);
                        gl.viewport(vp.left_px, vp.from_bottom_px, vp.width_px, vp.height_px);
                        gl.disable(glow::DEPTH_TEST);
                        gl.disable(glow::CULL_FACE);
                        gl.enable(glow::BLEND);
                        gl.blend_func_separate(
                            glow::ONE,
                            glow::ONE_MINUS_SRC_ALPHA,
                            glow::ONE,
                            glow::ONE_MINUS_SRC_ALPHA,
                        );

                        gl.use_program(Some(res.glass_prog));
                        let ppp = info.pixels_per_point.max(0.5);
                        if let Some(loc) = gl.get_uniform_location(res.glass_prog, "u_size") {
                            gl.uniform_2_f32(Some(&loc), w * ppp, h * ppp);
                        }
                        if let Some(loc) = gl.get_uniform_location(res.glass_prog, "u_radius") {
                            gl.uniform_1_f32(Some(&loc), radius * ppp);
                        }
                        if let Some(loc) = gl.get_uniform_location(res.glass_prog, "u_chamfer") {
                            gl.uniform_1_f32(Some(&loc), chamfer * ppp);
                        }
                        if let Some(loc) = gl.get_uniform_location(res.glass_prog, "u_fill") {
                            gl.uniform_4_f32(
                                Some(&loc),
                                fill_rgba[0],
                                fill_rgba[1],
                                fill_rgba[2],
                                fill_rgba[3],
                            );
                        }
                        if let Some(loc) = gl.get_uniform_location(res.glass_prog, "u_accent") {
                            gl.uniform_3_f32(Some(&loc), accent_rgb[0], accent_rgb[1], accent_rgb[2]);
                        }
                        if let Some(loc) = gl.get_uniform_location(res.glass_prog, "u_rim") {
                            gl.uniform_3_f32(Some(&loc), rim_rgb[0], rim_rgb[1], rim_rgb[2]);
                        }
                        if let Some(loc) = gl.get_uniform_location(res.glass_prog, "u_mouse") {
                            if let Some(lm) = local_mouse {
                                gl.uniform_2_f32(Some(&loc), lm.x * ppp, lm.y * ppp);
                            } else {
                                gl.uniform_2_f32(Some(&loc), -9999.0, -9999.0);
                            }
                        }
                        if let Some(loc) = gl.get_uniform_location(res.glass_prog, "u_has_mouse") {
                            gl.uniform_1_f32(
                                Some(&loc),
                                if local_mouse.is_some() { 1.0 } else { 0.0 },
                            );
                        }
                        if let Some(loc) = gl.get_uniform_location(res.glass_prog, "u_is_light") {
                            gl.uniform_1_f32(Some(&loc), is_light_f);
                        }
                        if let Some(loc) = gl.get_uniform_location(res.glass_prog, "u_has_bg_tex") {
                            gl.uniform_1_f32(
                                Some(&loc),
                                if blurred_tex.is_some() { 1.0 } else { 0.0 },
                            );
                        }
                        if let Some(tex) = blurred_tex {
                            gl.active_texture(glow::TEXTURE0);
                            gl.bind_texture(glow::TEXTURE_2D, Some(tex));
                            if let Some(loc) = gl.get_uniform_location(res.glass_prog, "u_bg_tex") {
                                gl.uniform_1_i32(Some(&loc), 0);
                            }
                        }
                        gl.bind_vertex_array(Some(res.vao));
                        gl.draw_arrays(glow::TRIANGLES, 0, 6);
                    }
                },
            )),
        };
        shapes.push(Shape::Callback(cb));
        return shapes;
    }

    shapes.extend(build_cpu_liquid_glass_shapes(
        rect, rounding, tp, accent, mouse_pos,
    ));
    shapes
}

/// 将真·Liquid Glass 光学玻璃面板填入已预留的底层 `ShapeIdx` 插槽（供 `ui_kit::block_card` 全站贯通复用）。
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

/// 绘制真·Liquid Glass 光学玻璃面板：
/// - 含 SDF 双层物理阴影 + 1.5px 迎光面方向性 Specular Rim 高光描边 + 鼠标邻近微光扫掠 + 4% 微颗粒噪声
///   + 可选离屏 FBO Dual-Kawase 模糊折射；
/// - `KineticMonolith` 主题自动切 45° 斜切角八边形；
/// - 非 GL 环境自动无感回退到高精 CPU Mesh 渐变玻璃。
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

// ═════════════════════════════════════════════════════════════════════════════
// 高精 CPU Mesh 回退（保证无头测试 & 非 GL 驱动视觉依旧出众、0 崩 0 黑屏）
// ═════════════════════════════════════════════════════════════════════════════

fn build_cpu_sdf_shadow_shapes(
    rect: Rect,
    rounding: f32,
    contact_alpha: f32,
    ambient_alpha: f32,
    tint: Color32,
) -> Vec<Shape> {
    let mut out = Vec::with_capacity(3);
    let r = rounding.clamp(0.0, 44.0).round() as u8;
    // 远场环境漫反射轻影（2 层柔化外扩）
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
    // 近场接触影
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

/// 生成 45° 斜切角八边形顶点（用于 `KineticMonolith` 玄曜精密仪轨极客态）。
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

fn build_cpu_liquid_glass_shapes(
    rect: Rect,
    rounding: f32,
    tp: &ThemePalette,
    accent: Option<Color32>,
    mouse_pos: Option<Pos2>,
) -> Vec<Shape> {
    let mut out = Vec::with_capacity(6);
    let accent_col = accent.unwrap_or(tp.accent_primary);
    let base_fill = accent
        .map(|c| {
            palette::mix_color(
                tp.bg_glass_strong,
                c,
                if tp.is_light { 0.025 } else { 0.045 },
                tp.bg_glass_strong.a(),
            )
        })
        .unwrap_or(tp.bg_glass_strong);
    let [_, _, _, fa] = base_fill.to_srgba_unmultiplied();
    let top_col = if tp.is_light {
        palette::mix_color(
            palette::shift_rgb(base_fill, 4, 4, 3, fa),
            accent_col,
            0.025,
            fa,
        )
    } else {
        palette::mix_color(
            palette::shift_rgb(base_fill, 6, 7, 10, fa),
            accent_col,
            0.045,
            fa,
        )
    };
    let bot_col = palette::shift_rgb(base_fill, -3, -3, -2, fa);

    let outline: Vec<Pos2> = if tp.use_chamfer && tp.chamfer_px > 0.5 {
        chamfered_rect_points(rect, tp.chamfer_px)
    } else {
        let r = rounding
            .clamp(0.0, (rect.width() * 0.5).min(rect.height() * 0.5));
        let segs = if r > 1.5 { 6usize } else { 1usize };
        let mut pts = Vec::with_capacity(4 * (segs + 1));
        let corners = [
            (pos2(rect.right() - r, rect.top() + r), -FRAC_PI_2, 0.0_f32),
            (pos2(rect.right() - r, rect.bottom() - r), 0.0_f32, FRAC_PI_2),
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
    };

    let mut mesh = Mesh::default();
    let inv_h = 1.0 / rect.height().max(1.0);
    let mid_col = palette::mix_color(top_col, bot_col, 0.5, fa);
    mesh.vertices.push(Vertex {
        pos: rect.center(),
        uv: WHITE_UV,
        color: mid_col,
    });
    for &pt in &outline {
        let ty = ((pt.y - rect.top()) * inv_h).clamp(0.0, 1.0);
        mesh.vertices.push(Vertex {
            pos: pt,
            uv: WHITE_UV,
            color: palette::mix_color(top_col, bot_col, ty, fa),
        });
    }
    let n = outline.len() as u32;
    for i in 0..n {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    out.push(Shape::mesh(mesh));

    // 迎光面 1.5px Specular Rim 与外轮廓描边（鼠标邻近时微幅增强边线明度）
    let near_mouse = mouse_pos.is_some_and(|m| rect.expand(48.0).contains(m));
    let border_col = if accent.is_some() {
        palette::mix_color(
            tp.hairline,
            accent_col,
            if near_mouse { 0.42 } else { 0.24 },
            if tp.is_light { 190 } else { 175 },
        )
    } else if near_mouse {
        palette::mix_color(tp.hairline, accent_col, 0.30, 185)
    } else {
        tp.hairline
    };

    if tp.use_chamfer && tp.chamfer_px > 0.5 {
        out.push(Shape::closed_line(
            outline.clone(),
            Stroke::new(1.0_f32, border_col),
        ));
        if outline.len() >= 8 {
            out.push(Shape::line(
                vec![outline[7], outline[0], outline[1]],
                Stroke::new(
                    1.5_f32,
                    palette::with_alpha(tp.specular_rim, if tp.is_light { 185 } else { 112 }),
                ),
            ));
        }
    } else {
        let cr = CornerRadius::same(rounding.clamp(0.0, 44.0).round() as u8);
        out.push(Shape::rect_stroke(
            rect,
            cr,
            Stroke::new(1.0_f32, border_col),
            StrokeKind::Inside,
        ));
        if rect.width() > 24.0 {
            let inset = (rounding * 0.72).min(rect.width() * 0.25);
            out.push(crate::ui_kit::build_fading_hairline_shape(
                rect.left() + inset,
                rect.right() - inset,
                rect.top() + 1.0,
                1.5,
                palette::with_alpha(tp.specular_rim, if tp.is_light { 195 } else { 118 }),
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::ThemeId;
    use egui::RawInput;

    #[test]
    fn liquid_glass_headless_cpu_fallback_renders_all_four_themes_safely() {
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
                "CPU liquid glass fallback must emit shapes for {:?}",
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
}
