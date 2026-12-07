//! SoulRig 基于 `glow` 的工业级 Alpha-Coverage OpenGL 渲染器 (`SoulRigGlRenderer`)。
//!
//! 设计面向 `dsh-creative-studio` (`egui_glow`) 与 `AgentSoulNative` 双端共享：
//! - 纹理上传自动生成 Mipmap (`GL_LINEAR_MIPMAP_LINEAR`)，杜绝小窗 2K 细线稿闪烁锯齿；
//! - 动态按视口伸缩的单通道 `R8` Alpha Coverage Mask FBO（`GL_LINEAR` + 5-tap 柔边采样与 `invert_mask` 支持）；
//! - 固定管线 `Normal / Add / Multiply(透明底修正) / Screen` 混合 + `AmbientLightConfig` 实时环境光/缘光/底部羽化；
//! - 可选调试叠加层（ArtMesh 线框、Warp Deformer 格网、物理摆锤点线）；
//! - RAII `GlStateGuard` 入口保存、出口 100% 恢复全套 GL 状态，零污染 `egui_glow` 上下文。

use std::collections::{HashMap, HashSet};

use crc32fast::Hasher as Crc32;
use glow::HasContext;

use crate::eval::{EvaluatedDeformer, EvaluatedFrame, EvaluatedMesh};
pub use crate::ir::AmbientLightConfig;
use crate::ir::{BlendMode, Point2, SoulRigDocument};
use crate::{Result, RigError};

#[derive(Debug, Clone, Copy)]
pub struct GlViewport {
    /// OpenGL 视口左下角 X（像素）
    pub x: i32,
    /// OpenGL 视口左下角 Y（像素）
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct DebugOverlayOptions {
    pub show_wireframe: bool,
    pub show_deformers: bool,
    pub show_physics: bool,
}

struct CachedGlTexture {
    handle: glow::Texture,
    byte_len: usize,
    crc32: u32,
    vram_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SyncedDocFastKey {
    doc_ptr: usize,
    doc_id: String,
    updated_at: String,
    textures_ptr: usize,
    texture_count: usize,
    non_empty_count: usize,
    total_png_bytes: usize,
    sample_sig: u64,
}

fn compute_doc_textures_fast_key(doc: &SoulRigDocument) -> SyncedDocFastKey {
    let mut sig = 0xcbf2_9ce4_8422_2325u64;
    let mix = |h: &mut u64, v: u64| {
        *h ^= v;
        *h = h.wrapping_mul(0x0000_0100_0000_01b3);
    };
    let mut non_empty_count = 0usize;
    let mut total_png_bytes = 0usize;
    for t in &doc.textures {
        let len = t.png_bytes.len();
        total_png_bytes = total_png_bytes.saturating_add(len);
        if len > 0 {
            non_empty_count += 1;
        }
        for b in t.id.as_bytes() {
            mix(&mut sig, *b as u64);
        }
        mix(&mut sig, t.png_bytes.as_ptr() as usize as u64);
        mix(&mut sig, len as u64);
        if len > 0 {
            let head = t.png_bytes[0] as u64;
            let mid = t.png_bytes[len / 2] as u64;
            let tail = t.png_bytes[len - 1] as u64;
            mix(&mut sig, (head << 16) | (mid << 8) | tail);
        }
    }
    SyncedDocFastKey {
        doc_ptr: doc as *const SoulRigDocument as usize,
        doc_id: doc.id.clone(),
        updated_at: doc.updated_at.clone(),
        textures_ptr: doc.textures.as_ptr() as usize,
        texture_count: doc.textures.len(),
        non_empty_count,
        total_png_bytes,
        sample_sig: sig,
    }
}

struct MainUniforms {
    mvp: Option<glow::UniformLocation>,
    tex: Option<glow::UniformLocation>,
    mask_tex: Option<glow::UniformLocation>,
    opacity: Option<glow::UniformLocation>,
    multiply_color: Option<glow::UniformLocation>,
    screen_color: Option<glow::UniformLocation>,
    use_mask: Option<glow::UniformLocation>,
    invert_mask: Option<glow::UniformLocation>,
    viewport_origin: Option<glow::UniformLocation>,
    ambient_multiply: Option<glow::UniformLocation>,
    ambient_screen: Option<glow::UniformLocation>,
    bottom_fade: Option<glow::UniformLocation>,
    rim_color: Option<glow::UniformLocation>,
    canvas_size: Option<glow::UniformLocation>,
}

struct MaskUniforms {
    mvp: Option<glow::UniformLocation>,
    tex: Option<glow::UniformLocation>,
    opacity: Option<glow::UniformLocation>,
}

struct DebugUniforms {
    mvp: Option<glow::UniformLocation>,
    color: Option<glow::UniformLocation>,
}

pub struct SoulRigGlRenderer {
    main_program: glow::Program,
    main_uniforms: MainUniforms,
    mask_program: glow::Program,
    mask_uniforms: MaskUniforms,
    debug_program: glow::Program,
    debug_uniforms: DebugUniforms,

    mesh_vao: glow::VertexArray,
    mesh_vbo: glow::Buffer,
    mesh_ebo: glow::Buffer,

    debug_vao: glow::VertexArray,
    debug_vbo: glow::Buffer,

    mask_fbo: glow::Framebuffer,
    mask_tex: glow::Texture,
    mask_size: (i32, i32),

    textures: HashMap<String, CachedGlTexture>,
    last_synced_doc: Option<SyncedDocFastKey>,
    ambient_light: AmbientLightConfig,
}

const MESH_VERT_SRC: &str = r#"#version 330 core
layout (location = 0) in vec2 a_pos;
layout (location = 1) in vec2 a_uv;
uniform mat4 u_mvp;
out vec2 v_uv;
out vec2 v_canvas_pos;
void main() {
    v_uv = a_uv;
    v_canvas_pos = a_pos;
    gl_Position = u_mvp * vec4(a_pos, 0.0, 1.0);
}
"#;

const MASK_FRAG_SRC: &str = r#"#version 330 core
in vec2 v_uv;
uniform sampler2D u_tex;
uniform float u_opacity;
out vec4 frag_color;
void main() {
    float a = texture(u_tex, v_uv).a * u_opacity;
    if (a <= 0.0001) discard;
    frag_color = vec4(a, 0.0, 0.0, a);
}
"#;

const MAIN_FRAG_SRC: &str = r#"#version 330 core
in vec2 v_uv;
in vec2 v_canvas_pos;
uniform sampler2D u_tex;
uniform sampler2D u_mask_tex;
uniform float u_opacity;
uniform vec4 u_multiply_color;
uniform vec4 u_screen_color;
uniform int u_use_mask;
uniform int u_invert_mask;
uniform ivec2 u_viewport_origin;
uniform vec3 u_ambient_multiply;
uniform vec3 u_ambient_screen;
uniform vec2 u_bottom_fade;
uniform vec4 u_rim_color;
uniform vec2 u_canvas_size;
out vec4 frag_color;
void main() {
    vec4 pm = texture(u_tex, v_uv);
    if (pm.a <= 0.0001) discard;

    // Unpremultiply -> mesh & ambient multiply/screen -> rim -> re-premultiply
    vec3 straight = pm.rgb / pm.a;
    straight *= u_multiply_color.rgb * u_ambient_multiply;
    straight = straight + u_screen_color.rgb - straight * u_screen_color.rgb;
    straight = straight + u_ambient_screen - straight * u_ambient_screen;

    float y_norm = clamp(v_canvas_pos.y / max(u_canvas_size.y, 1.0), 0.0, 1.0);
    if (u_rim_color.a > 0.0001) {
        float interior_mask = smoothstep(0.65, 0.98, pm.a);
        float sky_w = interior_mask * (1.0 - y_norm) * 0.12;
        float rw = clamp(u_rim_color.a, 0.0, 1.0) * sky_w;
        straight = clamp(straight + u_rim_color.rgb * rw * (vec3(1.0) - straight), 0.0, 1.0);
    }

    float alpha = pm.a * u_multiply_color.a * u_opacity;

    if (u_use_mask != 0) {
        vec2 mask_dim = vec2(max(textureSize(u_mask_tex, 0), ivec2(1)));
        vec2 uv = (gl_FragCoord.xy - vec2(u_viewport_origin)) / mask_dim;
        vec2 half_texel = vec2(0.5) / mask_dim;
        // 5-tap 线性柔和 Alpha Coverage 采样，彻底消除硬锯齿
        float c0 = texture(u_mask_tex, clamp(uv, half_texel, vec2(1.0) - half_texel)).r;
        float c1 = texture(u_mask_tex, clamp(uv + vec2(half_texel.x, 0.0), half_texel, vec2(1.0) - half_texel)).r;
        float c2 = texture(u_mask_tex, clamp(uv - vec2(half_texel.x, 0.0), half_texel, vec2(1.0) - half_texel)).r;
        float c3 = texture(u_mask_tex, clamp(uv + vec2(0.0, half_texel.y), half_texel, vec2(1.0) - half_texel)).r;
        float c4 = texture(u_mask_tex, clamp(uv - vec2(0.0, half_texel.y), half_texel, vec2(1.0) - half_texel)).r;
        float cov = c0 * 0.5 + (c1 + c2 + c3 + c4) * 0.125;
        if (u_invert_mask != 0) {
            cov = 1.0 - cov;
        }
        alpha *= cov;
    }

    if (u_bottom_fade.y > u_bottom_fade.x + 0.0001) {
        float fade = 1.0 - smoothstep(u_bottom_fade.x, u_bottom_fade.y, y_norm);
        alpha *= fade;
    }

    if (alpha <= 0.0001) discard;
    frag_color = vec4(straight * alpha, alpha);
}
"#;

const DEBUG_VERT_SRC: &str = r#"#version 330 core
layout (location = 0) in vec2 a_pos;
uniform mat4 u_mvp;
void main() {
    gl_Position = u_mvp * vec4(a_pos, 0.0, 1.0);
    gl_PointSize = 6.0;
}
"#;

const DEBUG_FRAG_SRC: &str = r#"#version 330 core
uniform vec4 u_color;
out vec4 frag_color;
void main() {
    frag_color = u_color;
}
"#;

// ============================================================================
// RAII GL 状态全量保存与恢复守卫（零污染 egui_glow 上下文）
// ============================================================================

struct GlStateSnapshot {
    draw_fbo: Option<glow::Framebuffer>,
    read_fbo: Option<glow::Framebuffer>,
    viewport: [i32; 4],
    scissor_enabled: bool,
    scissor_box: [i32; 4],
    blend_enabled: bool,
    blend_src_rgb: u32,
    blend_dst_rgb: u32,
    blend_src_alpha: u32,
    blend_dst_alpha: u32,
    blend_eq_rgb: u32,
    blend_eq_alpha: u32,
    cull_face_enabled: bool,
    depth_test_enabled: bool,
    program_point_size_enabled: bool,
    active_texture: u32,
    tex0_2d: Option<glow::Texture>,
    tex1_2d: Option<glow::Texture>,
    active_tex_2d: Option<glow::Texture>,
    vao: Option<glow::VertexArray>,
    array_buf: Option<glow::Buffer>,
    elem_buf: Option<glow::Buffer>,
    program: Option<glow::Program>,
    color_mask: [bool; 4],
    clear_color: [f32; 4],
    unpack_alignment: i32,
    unpack_row_length: i32,
}

struct GlStateGuard<'a> {
    gl: &'a glow::Context,
    snap: GlStateSnapshot,
}

impl<'a> GlStateGuard<'a> {
    unsafe fn capture(gl: &'a glow::Context) -> Self {
        let mut viewport = [0i32; 4];
        let mut scissor_box = [0i32; 4];
        let mut clear_color = [0.0f32; 4];
        unsafe {
            gl.get_parameter_i32_slice(glow::VIEWPORT, &mut viewport);
            gl.get_parameter_i32_slice(glow::SCISSOR_BOX, &mut scissor_box);
            gl.get_parameter_f32_slice(glow::COLOR_CLEAR_VALUE, &mut clear_color);

            let active_texture = gl.get_parameter_i32(glow::ACTIVE_TEXTURE) as u32;
            let active_tex_2d = gl.get_parameter_texture(glow::TEXTURE_BINDING_2D);

            gl.active_texture(glow::TEXTURE0);
            let tex0_2d = gl.get_parameter_texture(glow::TEXTURE_BINDING_2D);
            gl.active_texture(glow::TEXTURE1);
            let tex1_2d = gl.get_parameter_texture(glow::TEXTURE_BINDING_2D);
            gl.active_texture(active_texture);

            let snap = GlStateSnapshot {
                draw_fbo: gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING),
                read_fbo: gl.get_parameter_framebuffer(glow::READ_FRAMEBUFFER_BINDING),
                viewport,
                scissor_enabled: gl.is_enabled(glow::SCISSOR_TEST),
                scissor_box,
                blend_enabled: gl.is_enabled(glow::BLEND),
                blend_src_rgb: gl.get_parameter_i32(glow::BLEND_SRC_RGB) as u32,
                blend_dst_rgb: gl.get_parameter_i32(glow::BLEND_DST_RGB) as u32,
                blend_src_alpha: gl.get_parameter_i32(glow::BLEND_SRC_ALPHA) as u32,
                blend_dst_alpha: gl.get_parameter_i32(glow::BLEND_DST_ALPHA) as u32,
                blend_eq_rgb: gl.get_parameter_i32(glow::BLEND_EQUATION_RGB) as u32,
                blend_eq_alpha: gl.get_parameter_i32(glow::BLEND_EQUATION_ALPHA) as u32,
                cull_face_enabled: gl.is_enabled(glow::CULL_FACE),
                depth_test_enabled: gl.is_enabled(glow::DEPTH_TEST),
                program_point_size_enabled: gl.is_enabled(glow::PROGRAM_POINT_SIZE),
                active_texture,
                tex0_2d,
                tex1_2d,
                active_tex_2d,
                vao: gl.get_parameter_vertex_array(glow::VERTEX_ARRAY_BINDING),
                array_buf: gl.get_parameter_buffer(glow::ARRAY_BUFFER_BINDING),
                elem_buf: gl.get_parameter_buffer(glow::ELEMENT_ARRAY_BUFFER_BINDING),
                program: gl.get_parameter_program(glow::CURRENT_PROGRAM),
                color_mask: gl.get_parameter_bool_array::<4>(glow::COLOR_WRITEMASK),
                clear_color,
                unpack_alignment: gl.get_parameter_i32(glow::UNPACK_ALIGNMENT),
                unpack_row_length: gl.get_parameter_i32(glow::UNPACK_ROW_LENGTH),
            };
            Self { gl, snap }
        }
    }
}

impl Drop for GlStateGuard<'_> {
    fn drop(&mut self) {
        let gl = self.gl;
        let s = &self.snap;
        unsafe {
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, s.draw_fbo);
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, s.read_fbo);
            gl.viewport(s.viewport[0], s.viewport[1], s.viewport[2], s.viewport[3]);
            if s.scissor_enabled {
                gl.enable(glow::SCISSOR_TEST);
            } else {
                gl.disable(glow::SCISSOR_TEST);
            }
            gl.scissor(
                s.scissor_box[0],
                s.scissor_box[1],
                s.scissor_box[2],
                s.scissor_box[3],
            );
            if s.blend_enabled {
                gl.enable(glow::BLEND);
            } else {
                gl.disable(glow::BLEND);
            }
            gl.blend_func_separate(
                s.blend_src_rgb,
                s.blend_dst_rgb,
                s.blend_src_alpha,
                s.blend_dst_alpha,
            );
            gl.blend_equation_separate(s.blend_eq_rgb, s.blend_eq_alpha);
            if s.cull_face_enabled {
                gl.enable(glow::CULL_FACE);
            } else {
                gl.disable(glow::CULL_FACE);
            }
            if s.depth_test_enabled {
                gl.enable(glow::DEPTH_TEST);
            } else {
                gl.disable(glow::DEPTH_TEST);
            }
            if s.program_point_size_enabled {
                gl.enable(glow::PROGRAM_POINT_SIZE);
            } else {
                gl.disable(glow::PROGRAM_POINT_SIZE);
            }
            gl.color_mask(
                s.color_mask[0],
                s.color_mask[1],
                s.color_mask[2],
                s.color_mask[3],
            );
            gl.clear_color(
                s.clear_color[0],
                s.clear_color[1],
                s.clear_color[2],
                s.clear_color[3],
            );
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, s.unpack_alignment);
            gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, s.unpack_row_length);

            // 分别恢复 TEXTURE0、TEXTURE1 以及原 active_texture 槽位的绑定
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, s.tex0_2d);
            gl.active_texture(glow::TEXTURE1);
            gl.bind_texture(glow::TEXTURE_2D, s.tex1_2d);
            gl.active_texture(s.active_texture);
            if s.active_texture != glow::TEXTURE0 && s.active_texture != glow::TEXTURE1 {
                gl.bind_texture(glow::TEXTURE_2D, s.active_tex_2d);
            }

            gl.bind_vertex_array(s.vao);
            gl.bind_buffer(glow::ARRAY_BUFFER, s.array_buf);
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, s.elem_buf);
            gl.use_program(s.program);
        }
    }
}

/// 初始化阶段失败时的 GL 资源回收守卫，确保零句柄泄漏。
struct InitCleanupGuard<'a> {
    gl: &'a glow::Context,
    programs: Vec<glow::Program>,
    vaos: Vec<glow::VertexArray>,
    buffers: Vec<glow::Buffer>,
    fbos: Vec<glow::Framebuffer>,
    textures: Vec<glow::Texture>,
    armed: bool,
}

impl<'a> InitCleanupGuard<'a> {
    fn new(gl: &'a glow::Context) -> Self {
        Self {
            gl,
            programs: Vec::new(),
            vaos: Vec::new(),
            buffers: Vec::new(),
            fbos: Vec::new(),
            textures: Vec::new(),
            armed: true,
        }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for InitCleanupGuard<'_> {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        unsafe {
            for t in self.textures.drain(..) {
                self.gl.delete_texture(t);
            }
            for f in self.fbos.drain(..) {
                self.gl.delete_framebuffer(f);
            }
            for v in self.vaos.drain(..) {
                self.gl.delete_vertex_array(v);
            }
            for b in self.buffers.drain(..) {
                self.gl.delete_buffer(b);
            }
            for p in self.programs.drain(..) {
                self.gl.delete_program(p);
            }
        }
    }
}

// ============================================================================
// SoulRigGlRenderer 实现
// ============================================================================

impl SoulRigGlRenderer {
    pub fn new(gl: &glow::Context) -> Result<Self> {
        unsafe {
            let _guard = GlStateGuard::capture(gl);
            let mut cleanup = InitCleanupGuard::new(gl);

            let main_program = compile_program(gl, MESH_VERT_SRC, MAIN_FRAG_SRC)?;
            cleanup.programs.push(main_program);
            let mask_program = compile_program(gl, MESH_VERT_SRC, MASK_FRAG_SRC)?;
            cleanup.programs.push(mask_program);
            let debug_program = compile_program(gl, DEBUG_VERT_SRC, DEBUG_FRAG_SRC)?;
            cleanup.programs.push(debug_program);

            let main_uniforms = MainUniforms {
                mvp: gl.get_uniform_location(main_program, "u_mvp"),
                tex: gl.get_uniform_location(main_program, "u_tex"),
                mask_tex: gl.get_uniform_location(main_program, "u_mask_tex"),
                opacity: gl.get_uniform_location(main_program, "u_opacity"),
                multiply_color: gl.get_uniform_location(main_program, "u_multiply_color"),
                screen_color: gl.get_uniform_location(main_program, "u_screen_color"),
                use_mask: gl.get_uniform_location(main_program, "u_use_mask"),
                invert_mask: gl.get_uniform_location(main_program, "u_invert_mask"),
                viewport_origin: gl.get_uniform_location(main_program, "u_viewport_origin"),
                ambient_multiply: gl.get_uniform_location(main_program, "u_ambient_multiply"),
                ambient_screen: gl.get_uniform_location(main_program, "u_ambient_screen"),
                bottom_fade: gl.get_uniform_location(main_program, "u_bottom_fade"),
                rim_color: gl.get_uniform_location(main_program, "u_rim_color"),
                canvas_size: gl.get_uniform_location(main_program, "u_canvas_size"),
            };
            let mask_uniforms = MaskUniforms {
                mvp: gl.get_uniform_location(mask_program, "u_mvp"),
                tex: gl.get_uniform_location(mask_program, "u_tex"),
                opacity: gl.get_uniform_location(mask_program, "u_opacity"),
            };
            let debug_uniforms = DebugUniforms {
                mvp: gl.get_uniform_location(debug_program, "u_mvp"),
                color: gl.get_uniform_location(debug_program, "u_color"),
            };

            let mesh_vao = gl
                .create_vertex_array()
                .map_err(|e| RigError::Render(format!("create mesh VAO failed: {e}")))?;
            cleanup.vaos.push(mesh_vao);
            let mesh_vbo = gl
                .create_buffer()
                .map_err(|e| RigError::Render(format!("create mesh VBO failed: {e}")))?;
            cleanup.buffers.push(mesh_vbo);
            let mesh_ebo = gl
                .create_buffer()
                .map_err(|e| RigError::Render(format!("create mesh EBO failed: {e}")))?;
            cleanup.buffers.push(mesh_ebo);

            gl.bind_vertex_array(Some(mesh_vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(mesh_vbo));
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(mesh_ebo));
            let stride = 4 * std::mem::size_of::<f32>() as i32;
            gl.enable_vertex_attrib_array(0);
            gl.vertex_attrib_pointer_f32(0, 2, glow::FLOAT, false, stride, 0);
            gl.enable_vertex_attrib_array(1);
            gl.vertex_attrib_pointer_f32(
                1,
                2,
                glow::FLOAT,
                false,
                stride,
                2 * std::mem::size_of::<f32>() as i32,
            );

            let debug_vao = gl
                .create_vertex_array()
                .map_err(|e| RigError::Render(format!("create debug VAO failed: {e}")))?;
            cleanup.vaos.push(debug_vao);
            let debug_vbo = gl
                .create_buffer()
                .map_err(|e| RigError::Render(format!("create debug VBO failed: {e}")))?;
            cleanup.buffers.push(debug_vbo);
            gl.bind_vertex_array(Some(debug_vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(debug_vbo));
            gl.enable_vertex_attrib_array(0);
            gl.vertex_attrib_pointer_f32(
                0,
                2,
                glow::FLOAT,
                false,
                2 * std::mem::size_of::<f32>() as i32,
                0,
            );

            let mask_fbo = gl
                .create_framebuffer()
                .map_err(|e| RigError::Render(format!("create mask FBO failed: {e}")))?;
            cleanup.fbos.push(mask_fbo);
            let mask_tex = gl
                .create_texture()
                .map_err(|e| RigError::Render(format!("create mask texture failed: {e}")))?;
            cleanup.textures.push(mask_tex);

            cleanup.disarm();
            Ok(Self {
                main_program,
                main_uniforms,
                mask_program,
                mask_uniforms,
                debug_program,
                debug_uniforms,
                mesh_vao,
                mesh_vbo,
                mesh_ebo,
                debug_vao,
                debug_vbo,
                mask_fbo,
                mask_tex,
                mask_size: (0, 0),
                textures: HashMap::new(),
                last_synced_doc: None,
                ambient_light: AmbientLightConfig::default(),
            })
        }
    }

    /// 设置实时环境光融合与底部羽化配置。
    pub fn set_ambient_light(&mut self, config: AmbientLightConfig) {
        self.ambient_light = config;
    }

    /// 读取当前实时环境光配置。
    pub fn ambient_light(&self) -> AmbientLightConfig {
        self.ambient_light
    }

    /// 汇总当前已上传 OpenGL 纹理（含全链 Mipmap）与单通道遮罩 FBO 的估算显存占用（字节）。
    pub fn estimated_vram_bytes(&self) -> u64 {
        let tex_bytes: u64 = self.textures.values().map(|t| t.vram_bytes).sum();
        let mask_bytes = if self.mask_size.0 > 0 && self.mask_size.1 > 0 {
            (self.mask_size.0 as u64).saturating_mul(self.mask_size.1 as u64)
        } else {
            0
        };
        tex_bytes.saturating_add(mask_bytes)
    }

    /// `estimated_vram_bytes` 的简写别名。
    #[inline]
    pub fn vram_bytes(&self) -> u64 {
        self.estimated_vram_bytes()
    }

    /// 同步文档中的纹理至 GPU Premultiplied RGBA8 纹理缓存，自动清理已移除或置空纹理。
    pub fn sync_textures(&mut self, gl: &glow::Context, doc: &SoulRigDocument) -> Result<()> {
        let fast_key = compute_doc_textures_fast_key(doc);
        if self.last_synced_doc.as_ref() == Some(&fast_key)
            && self.textures.len() == fast_key.non_empty_count
        {
            return Ok(());
        }
        unsafe {
            let _guard = GlStateGuard::capture(gl);
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, 0);
            self.sync_textures_inner(gl, doc)
        }
    }

    fn sync_textures_inner(&mut self, gl: &glow::Context, doc: &SoulRigDocument) -> Result<()> {
        let fast_key = compute_doc_textures_fast_key(doc);
        if self.last_synced_doc.as_ref() == Some(&fast_key)
            && self.textures.len() == fast_key.non_empty_count
        {
            return Ok(());
        }

        let mut active_ids: HashSet<&str> = HashSet::with_capacity(doc.textures.len());
        for t in &doc.textures {
            if t.png_bytes.is_empty() {
                if let Some(removed) = self.textures.remove(&t.id) {
                    unsafe {
                        gl.delete_texture(removed.handle);
                    }
                }
                continue;
            }
            active_ids.insert(t.id.as_str());
            let mut hasher = Crc32::new();
            hasher.update(&t.png_bytes);
            let crc = hasher.finalize();
            let byte_len = t.png_bytes.len();

            let up_to_date = self
                .textures
                .get(&t.id)
                .is_some_and(|c| c.byte_len == byte_len && c.crc32 == crc);
            if up_to_date {
                continue;
            }

            let img = image::load_from_memory(&t.png_bytes)
                .map_err(|e| RigError::Image(format!("GL decode texture '{}' failed: {e}", t.id)))?
                .to_rgba8();
            let w = img.width() as i32;
            let h = img.height() as i32;
            let mut pm = img.into_raw();
            // 转换为 Premultiplied Alpha RGBA8
            for chunk in pm.chunks_exact_mut(4) {
                let a = chunk[3] as u32;
                chunk[0] = ((chunk[0] as u32 * a + 127) / 255) as u8;
                chunk[1] = ((chunk[1] as u32 * a + 127) / 255) as u8;
                chunk[2] = ((chunk[2] as u32 * a + 127) / 255) as u8;
            }

            unsafe {
                let handle = if let Some(existing) = self.textures.get(&t.id) {
                    existing.handle
                } else {
                    gl.create_texture()
                        .map_err(|e| RigError::Render(format!("create texture failed: {e}")))?
                };
                gl.active_texture(glow::TEXTURE0);
                gl.bind_texture(glow::TEXTURE_2D, Some(handle));
                gl.tex_parameter_i32(
                    glow::TEXTURE_2D,
                    glow::TEXTURE_MIN_FILTER,
                    glow::LINEAR_MIPMAP_LINEAR as i32,
                );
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
                    glow::PixelUnpackData::Slice(Some(&pm)),
                );
                gl.generate_mipmap(glow::TEXTURE_2D);
                let vram_bytes =
                    estimate_rgba8_mipmapped_vram_bytes(w.max(0) as u32, h.max(0) as u32);
                self.textures.insert(
                    t.id.clone(),
                    CachedGlTexture {
                        handle,
                        byte_len,
                        crc32: crc,
                        vram_bytes,
                    },
                );
            }
        }

        // 清理文档中已不存在的旧纹理
        let stale: Vec<String> = self
            .textures
            .keys()
            .filter(|k| !active_ids.contains(k.as_str()))
            .cloned()
            .collect();
        for key in stale {
            if let Some(removed) = self.textures.remove(&key) {
                unsafe {
                    gl.delete_texture(removed.handle);
                }
            }
        }

        self.last_synced_doc = Some(fast_key);
        Ok(())
    }

    fn ensure_mask_fbo(&mut self, gl: &glow::Context, width: i32, height: i32) -> Result<()> {
        let w = width.max(1);
        let h = height.max(1);
        if self.mask_size == (w, h) {
            return Ok(());
        }
        unsafe {
            gl.active_texture(glow::TEXTURE1);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.mask_tex));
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
                glow::R8 as i32,
                w,
                h,
                0,
                glow::RED,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(None),
            );

            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(self.mask_fbo));
            gl.framebuffer_texture_2d(
                glow::DRAW_FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(self.mask_tex),
                0,
            );
            let status = gl.check_framebuffer_status(glow::DRAW_FRAMEBUFFER);
            if status != glow::FRAMEBUFFER_COMPLETE {
                return Err(RigError::Render(format!(
                    "Alpha Coverage Mask FBO incomplete: status {status:#x}"
                )));
            }
        }
        self.mask_size = (w, h);
        Ok(())
    }

    /// 渲染当前已求值帧到当前绑定的 OpenGL Framebuffer 指定视口，严格保护并恢复 GL 状态。
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        gl: &glow::Context,
        doc: &SoulRigDocument,
        evaluated: &EvaluatedFrame,
        viewport: GlViewport,
        pan_px: Point2,
        zoom: f32,
        debug: DebugOverlayOptions,
    ) -> Result<()> {
        let ambient = self.ambient_light;
        self.render_with_ambient(gl, doc, evaluated, viewport, pan_px, zoom, debug, ambient)
    }

    /// 渲染当前已求值帧并显式指定 `AmbientLightConfig`。
    #[allow(clippy::too_many_arguments)]
    pub fn render_with_ambient(
        &mut self,
        gl: &glow::Context,
        doc: &SoulRigDocument,
        evaluated: &EvaluatedFrame,
        viewport: GlViewport,
        pan_px: Point2,
        zoom: f32,
        debug: DebugOverlayOptions,
        ambient: AmbientLightConfig,
    ) -> Result<()> {
        if viewport.width <= 0 || viewport.height <= 0 {
            return Ok(());
        }

        unsafe {
            let guard = GlStateGuard::capture(gl);
            let target_fbo = guard.snap.draw_fbo;
            let orig_scissor = guard.snap.scissor_enabled;
            let orig_scissor_box = guard.snap.scissor_box;

            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, 0);
            self.sync_textures_inner(gl, doc)?;
            self.ensure_mask_fbo(gl, viewport.width, viewport.height)?;

            let mvp = build_canvas_mvp(
                doc.canvas.width as f32,
                doc.canvas.height as f32,
                viewport.width as f32,
                viewport.height as f32,
                pan_px,
                zoom,
            );

            gl.disable(glow::CULL_FACE);
            gl.disable(glow::DEPTH_TEST);
            gl.enable(glow::BLEND);
            gl.color_mask(true, true, true, true);
            gl.blend_equation_separate(glow::FUNC_ADD, glow::FUNC_ADD);

            let mut cached_mask_key: Option<Vec<String>> = None;
            let mut vertex_scratch: Vec<f32> = Vec::new();
            let mut index_scratch: Vec<u32> = Vec::new();

            for mesh in &evaluated.meshes {
                if !mesh.visible || mesh.opacity <= 1e-4 || mesh.indices.len() < 3 {
                    continue;
                }
                let Some(tex) = self.textures.get(&mesh.texture_id) else {
                    continue;
                };

                let use_mask = !mesh.mask_meshes.is_empty();
                if use_mask {
                    let mut key = mesh.mask_meshes.clone();
                    key.sort();
                    if cached_mask_key.as_ref() != Some(&key) {
                        // 渲染遮罩组到独立 R8 Mask FBO（零偏移 0..vp.width, 0..vp.height）
                        gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(self.mask_fbo));
                        gl.disable(glow::SCISSOR_TEST);
                        gl.viewport(0, 0, viewport.width, viewport.height);
                        gl.clear_color(0.0, 0.0, 0.0, 0.0);
                        gl.clear(glow::COLOR_BUFFER_BIT);
                        gl.blend_func_separate(
                            glow::ONE,
                            glow::ONE_MINUS_SRC_ALPHA,
                            glow::ONE,
                            glow::ONE_MINUS_SRC_ALPHA,
                        );
                        gl.use_program(Some(self.mask_program));
                        gl.uniform_matrix_4_f32_slice(self.mask_uniforms.mvp.as_ref(), false, &mvp);
                        gl.uniform_1_i32(self.mask_uniforms.tex.as_ref(), 0);
                        gl.bind_vertex_array(Some(self.mesh_vao));

                        for mask_id in &mesh.mask_meshes {
                            if let Some(&mi) = evaluated.mesh_index_by_id.get(mask_id) {
                                let mm = &evaluated.meshes[mi];
                                if !mm.visible || mm.opacity <= 1e-4 || mm.indices.len() < 3 {
                                    continue;
                                }
                                if let Some(mtex) = self.textures.get(&mm.texture_id) {
                                    gl.active_texture(glow::TEXTURE0);
                                    gl.bind_texture(glow::TEXTURE_2D, Some(mtex.handle));
                                    gl.uniform_1_f32(
                                        self.mask_uniforms.opacity.as_ref(),
                                        mm.opacity,
                                    );
                                    upload_and_draw_mesh(
                                        gl,
                                        self.mesh_vbo,
                                        self.mesh_ebo,
                                        mm,
                                        &mut vertex_scratch,
                                        &mut index_scratch,
                                    );
                                }
                            }
                        }

                        // 切回主目标 Framebuffer 与视口/裁剪框
                        gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, target_fbo);
                        gl.viewport(viewport.x, viewport.y, viewport.width, viewport.height);
                        if orig_scissor {
                            gl.enable(glow::SCISSOR_TEST);
                            gl.scissor(
                                orig_scissor_box[0],
                                orig_scissor_box[1],
                                orig_scissor_box[2],
                                orig_scissor_box[3],
                            );
                        }
                        cached_mask_key = Some(key);
                    }
                } else {
                    gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, target_fbo);
                    gl.viewport(viewport.x, viewport.y, viewport.width, viewport.height);
                }

                // 固定管线混合模式（Premultiplied Alpha）
                match mesh.blend_mode {
                    BlendMode::Normal => {
                        gl.blend_func_separate(
                            glow::ONE,
                            glow::ONE_MINUS_SRC_ALPHA,
                            glow::ONE,
                            glow::ONE_MINUS_SRC_ALPHA,
                        );
                    }
                    BlendMode::Add => {
                        gl.blend_func_separate(
                            glow::ONE,
                            glow::ONE,
                            glow::ONE,
                            glow::ONE_MINUS_SRC_ALPHA,
                        );
                    }
                    BlendMode::Multiply => {
                        // 透明底修正版 Premultiplied Multiply：
                        // RGB = src_pm * dst_pm + dst_pm * (1 - src_a)，Alpha 保持目标 Alpha，杜绝透明底黑斑
                        gl.blend_func_separate(
                            glow::DST_COLOR,
                            glow::ONE_MINUS_SRC_ALPHA,
                            glow::ZERO,
                            glow::ONE,
                        );
                    }
                    BlendMode::Screen => {
                        // 精确 Premultiplied Screen：RGB = src_pm + dst_pm * (1 - src_pm) = src + dst - src*dst
                        gl.blend_func_separate(
                            glow::ONE,
                            glow::ONE_MINUS_SRC_COLOR,
                            glow::ONE,
                            glow::ONE_MINUS_SRC_ALPHA,
                        );
                    }
                }

                gl.use_program(Some(self.main_program));
                gl.uniform_matrix_4_f32_slice(self.main_uniforms.mvp.as_ref(), false, &mvp);
                gl.active_texture(glow::TEXTURE0);
                gl.bind_texture(glow::TEXTURE_2D, Some(tex.handle));
                gl.uniform_1_i32(self.main_uniforms.tex.as_ref(), 0);

                gl.active_texture(glow::TEXTURE1);
                gl.bind_texture(glow::TEXTURE_2D, Some(self.mask_tex));
                gl.uniform_1_i32(self.main_uniforms.mask_tex.as_ref(), 1);

                gl.uniform_1_f32(self.main_uniforms.opacity.as_ref(), mesh.opacity);
                gl.uniform_4_f32_slice(
                    self.main_uniforms.multiply_color.as_ref(),
                    &mesh.multiply_color,
                );
                gl.uniform_4_f32_slice(
                    self.main_uniforms.screen_color.as_ref(),
                    &mesh.screen_color,
                );
                gl.uniform_1_i32(self.main_uniforms.use_mask.as_ref(), i32::from(use_mask));
                gl.uniform_1_i32(
                    self.main_uniforms.invert_mask.as_ref(),
                    i32::from(mesh.invert_mask),
                );
                gl.uniform_2_i32(
                    self.main_uniforms.viewport_origin.as_ref(),
                    viewport.x,
                    viewport.y,
                );
                gl.uniform_3_f32_slice(
                    self.main_uniforms.ambient_multiply.as_ref(),
                    &ambient.multiply,
                );
                gl.uniform_3_f32_slice(
                    self.main_uniforms.ambient_screen.as_ref(),
                    &ambient.screen,
                );
                gl.uniform_2_f32(
                    self.main_uniforms.bottom_fade.as_ref(),
                    ambient.bottom_fade_start,
                    ambient.bottom_fade_end,
                );
                gl.uniform_4_f32_slice(
                    self.main_uniforms.rim_color.as_ref(),
                    &ambient.rim_color,
                );
                gl.uniform_2_f32(
                    self.main_uniforms.canvas_size.as_ref(),
                    doc.canvas.width.max(1) as f32,
                    doc.canvas.height.max(1) as f32,
                );

                gl.bind_vertex_array(Some(self.mesh_vao));
                upload_and_draw_mesh(
                    gl,
                    self.mesh_vbo,
                    self.mesh_ebo,
                    mesh,
                    &mut vertex_scratch,
                    &mut index_scratch,
                );
            }

            // 调试叠加层（线框 / Deformer 格网 / 物理摆锤）
            if debug.show_wireframe || debug.show_deformers || debug.show_physics {
                gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, target_fbo);
                gl.viewport(viewport.x, viewport.y, viewport.width, viewport.height);
                gl.blend_func_separate(
                    glow::SRC_ALPHA,
                    glow::ONE_MINUS_SRC_ALPHA,
                    glow::ONE,
                    glow::ONE_MINUS_SRC_ALPHA,
                );
                gl.use_program(Some(self.debug_program));
                gl.uniform_matrix_4_f32_slice(self.debug_uniforms.mvp.as_ref(), false, &mvp);
                gl.bind_vertex_array(Some(self.debug_vao));

                let mut line_pts: Vec<f32> = Vec::new();
                if debug.show_wireframe {
                    line_pts.clear();
                    for mesh in &evaluated.meshes {
                        if !mesh.visible {
                            continue;
                        }
                        let vlen = mesh.positions.len();
                        for tri in mesh.indices.chunks_exact(3) {
                            let i0 = tri[0] as usize;
                            let i1 = tri[1] as usize;
                            let i2 = tri[2] as usize;
                            if i0 >= vlen || i1 >= vlen || i2 >= vlen {
                                continue;
                            }
                            let p0 = mesh.positions[i0];
                            let p1 = mesh.positions[i1];
                            let p2 = mesh.positions[i2];
                            line_pts.extend_from_slice(&[
                                p0[0], p0[1], p1[0], p1[1], p1[0], p1[1], p2[0], p2[1], p2[0],
                                p2[1], p0[0], p0[1],
                            ]);
                        }
                    }
                    draw_debug_primitives(
                        gl,
                        self.debug_vbo,
                        &self.debug_uniforms,
                        &line_pts,
                        glow::LINES,
                        [0.25, 0.88, 0.95, 0.52],
                    );
                }

                if debug.show_deformers {
                    line_pts.clear();
                    for def in evaluated.deformers.values() {
                        if let EvaluatedDeformer::Warp { cols, rows, points } = def {
                            if *cols < 2
                                || *rows < 2
                                || cols
                                    .checked_mul(*rows)
                                    .is_none_or(|needed| points.len() < needed)
                            {
                                continue;
                            }
                            for r in 0..*rows {
                                for c in 0..*cols {
                                    let p = points[r * *cols + c];
                                    if c + 1 < *cols {
                                        let pr = points[r * *cols + c + 1];
                                        line_pts.extend_from_slice(&[p[0], p[1], pr[0], pr[1]]);
                                    }
                                    if r + 1 < *rows {
                                        let pd = points[(r + 1) * *cols + c];
                                        line_pts.extend_from_slice(&[p[0], p[1], pd[0], pd[1]]);
                                    }
                                }
                            }
                        }
                    }
                    draw_debug_primitives(
                        gl,
                        self.debug_vbo,
                        &self.debug_uniforms,
                        &line_pts,
                        glow::LINES,
                        [0.98, 0.78, 0.25, 0.70],
                    );
                }

                if debug.show_physics {
                    line_pts.clear();
                    let mut joint_pts: Vec<f32> = Vec::new();
                    for chain in &evaluated.physics_chains {
                        for seg in chain.points.windows(2) {
                            line_pts.extend_from_slice(&[
                                seg[0][0], seg[0][1], seg[1][0], seg[1][1],
                            ]);
                        }
                        for p in &chain.points {
                            joint_pts.extend_from_slice(&[p[0], p[1]]);
                        }
                    }
                    draw_debug_primitives(
                        gl,
                        self.debug_vbo,
                        &self.debug_uniforms,
                        &line_pts,
                        glow::LINES,
                        [0.96, 0.35, 0.78, 0.90],
                    );
                    gl.enable(glow::PROGRAM_POINT_SIZE);
                    draw_debug_primitives(
                        gl,
                        self.debug_vbo,
                        &self.debug_uniforms,
                        &joint_pts,
                        glow::POINTS,
                        [1.0, 0.95, 0.40, 1.0],
                    );
                }
            }
        }

        Ok(())
    }

    pub fn destroy(self, gl: &glow::Context) {
        unsafe {
            for (_, tex) in self.textures {
                gl.delete_texture(tex.handle);
            }
            gl.delete_framebuffer(self.mask_fbo);
            gl.delete_texture(self.mask_tex);
            gl.delete_vertex_array(self.mesh_vao);
            gl.delete_buffer(self.mesh_vbo);
            gl.delete_buffer(self.mesh_ebo);
            gl.delete_vertex_array(self.debug_vao);
            gl.delete_buffer(self.debug_vbo);
            gl.delete_program(self.main_program);
            gl.delete_program(self.mask_program);
            gl.delete_program(self.debug_program);
        }
    }
}

/// 构造列主序正交投影矩阵：画布像素坐标（左上原点、Y 向下）→ OpenGL NDC（`[-1..1]`）。
pub fn build_canvas_mvp(
    canvas_w: f32,
    canvas_h: f32,
    viewport_w: f32,
    viewport_h: f32,
    pan_px: Point2,
    zoom: f32,
) -> [f32; 16] {
    let cw = canvas_w.max(1.0);
    let ch = canvas_h.max(1.0);
    let vw = viewport_w.max(1.0);
    let vh = viewport_h.max(1.0);
    let base_scale = (vw / cw).min(vh / ch) * zoom.clamp(0.1, 16.0);

    // 映射画布中心 `(cw/2, ch/2)` 到视口中心 `(0, 0)` + pan 偏移
    let sx = (2.0 * base_scale) / vw;
    let sy = -(2.0 * base_scale) / vh; // Y 向下翻转为 OpenGL 向上
    let tx = -cw * 0.5 * sx + (2.0 * pan_px[0]) / vw;
    let ty = -ch * 0.5 * sy - (2.0 * pan_px[1]) / vh;

    // Column-major 4x4 matrix
    [
        sx, 0.0, 0.0, 0.0,
        0.0, sy, 0.0, 0.0,
        0.0, 0.0, 1.0, 0.0,
        tx, ty, 0.0, 1.0,
    ]
}

unsafe fn compile_program(
    gl: &glow::Context,
    vert_src: &str,
    frag_src: &str,
) -> Result<glow::Program> {
    unsafe {
        let vs = compile_shader(gl, glow::VERTEX_SHADER, vert_src)?;
        let fs = match compile_shader(gl, glow::FRAGMENT_SHADER, frag_src) {
            Ok(s) => s,
            Err(e) => {
                gl.delete_shader(vs);
                return Err(e);
            }
        };
        let prog = gl
            .create_program()
            .map_err(|e| RigError::Render(format!("create GL program failed: {e}")))?;
        gl.attach_shader(prog, vs);
        gl.attach_shader(prog, fs);
        gl.link_program(prog);
        let ok = gl.get_program_link_status(prog);
        let log = gl.get_program_info_log(prog);
        gl.detach_shader(prog, vs);
        gl.detach_shader(prog, fs);
        gl.delete_shader(vs);
        gl.delete_shader(fs);
        if !ok {
            gl.delete_program(prog);
            return Err(RigError::Render(format!("GL program link failed: {log}")));
        }
        Ok(prog)
    }
}

unsafe fn compile_shader(gl: &glow::Context, kind: u32, src: &str) -> Result<glow::Shader> {
    unsafe {
        let shader = gl
            .create_shader(kind)
            .map_err(|e| RigError::Render(format!("create GL shader failed: {e}")))?;
        gl.shader_source(shader, src);
        gl.compile_shader(shader);
        if !gl.get_shader_compile_status(shader) {
            let log = gl.get_shader_info_log(shader);
            gl.delete_shader(shader);
            return Err(RigError::Render(format!("GL shader compile failed: {log}")));
        }
        Ok(shader)
    }
}

/// 过滤非法/越界三角形索引，确保传入 `gl.draw_elements` 的全部顶点下标均严格 `< vertex_count`。
pub fn sanitize_mesh_triangle_indices(indices: &[u32], vertex_count: usize, out: &mut Vec<u32>) {
    out.clear();
    out.reserve(indices.len());
    for tri in indices.chunks_exact(3) {
        if (tri[0] as usize) < vertex_count
            && (tri[1] as usize) < vertex_count
            && (tri[2] as usize) < vertex_count
        {
            out.extend_from_slice(tri);
        }
    }
}

unsafe fn upload_and_draw_mesh(
    gl: &glow::Context,
    vbo: glow::Buffer,
    ebo: glow::Buffer,
    mesh: &EvaluatedMesh,
    scratch: &mut Vec<f32>,
    index_scratch: &mut Vec<u32>,
) {
    let vlen = mesh.positions.len().min(mesh.uvs.len());
    if vlen == 0 {
        return;
    }
    sanitize_mesh_triangle_indices(&mesh.indices, vlen, index_scratch);
    if index_scratch.is_empty() {
        return;
    }
    scratch.clear();
    scratch.reserve(vlen * 4);
    for i in 0..vlen {
        let p = mesh.positions[i];
        let uv = mesh.uvs[i];
        scratch.push(p[0]);
        scratch.push(p[1]);
        scratch.push(uv[0]);
        scratch.push(uv[1]);
    }
    let v_bytes = f32_slice_as_bytes(scratch);
    let i_bytes = u32_slice_as_bytes(index_scratch);
    unsafe {
        gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
        gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, v_bytes, glow::STREAM_DRAW);
        gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(ebo));
        gl.buffer_data_u8_slice(glow::ELEMENT_ARRAY_BUFFER, i_bytes, glow::STREAM_DRAW);
        gl.draw_elements(
            glow::TRIANGLES,
            index_scratch.len() as i32,
            glow::UNSIGNED_INT,
            0,
        );
    }
}

unsafe fn draw_debug_primitives(
    gl: &glow::Context,
    vbo: glow::Buffer,
    uniforms: &DebugUniforms,
    coords: &[f32],
    mode: u32,
    color: [f32; 4],
) {
    if coords.is_empty() {
        return;
    }
    unsafe {
        gl.uniform_4_f32_slice(uniforms.color.as_ref(), &color);
        gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
        gl.buffer_data_u8_slice(
            glow::ARRAY_BUFFER,
            f32_slice_as_bytes(coords),
            glow::STREAM_DRAW,
        );
        gl.draw_arrays(mode, 0, (coords.len() / 2) as i32);
    }
}

#[inline]
fn f32_slice_as_bytes(slice: &[f32]) -> &[u8] {
    unsafe {
        std::slice::from_raw_parts(
            slice.as_ptr() as *const u8,
            std::mem::size_of_val(slice),
        )
    }
}

#[inline]
fn u32_slice_as_bytes(slice: &[u32]) -> &[u8] {
    unsafe {
        std::slice::from_raw_parts(
            slice.as_ptr() as *const u8,
            std::mem::size_of_val(slice),
        )
    }
}

/// 精确计算单张 RGBA8 纹理及其完整 Mipmap 金字塔占用的显存字节数。
pub fn estimate_rgba8_mipmapped_vram_bytes(width: u32, height: u32) -> u64 {
    if width == 0 || height == 0 {
        return 0;
    }
    let mut mw = width as u64;
    let mut mh = height as u64;
    let mut total: u64 = 0;
    loop {
        total = total.saturating_add(mw.saturating_mul(mh).saturating_mul(4));
        if mw == 1 && mh == 1 {
            break;
        }
        mw = (mw / 2).max(1);
        mh = (mh / 2).max(1);
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;

    fn glsl_smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
        let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }

    fn eval_top_sky_light_rgb(
        straight_rgb: [f32; 3],
        pm_alpha: f32,
        y_norm: f32,
        rim_color: [f32; 4],
    ) -> [f32; 3] {
        let mut out = straight_rgb;
        if rim_color[3] > 0.0001 {
            let interior_mask = glsl_smoothstep(0.65, 0.98, pm_alpha);
            let sky_w = interior_mask * (1.0 - y_norm.clamp(0.0, 1.0)) * 0.12;
            let rw = rim_color[3].clamp(0.0, 1.0) * sky_w;
            for c in 0..3 {
                out[c] = (out[c] + rim_color[c] * rw * (1.0 - out[c])).clamp(0.0, 1.0);
            }
        }
        out
    }

    #[test]
    fn test_main_frag_eliminates_fringe_rim_and_keeps_interior_sky_light() {
        assert!(
            !MAIN_FRAG_SRC.contains("1.0 - pm.a"),
            "MAIN_FRAG_SRC must not boost semi-transparent fringe alpha (1.0 - pm.a)"
        );
        assert!(
            MAIN_FRAG_SRC.contains("smoothstep(0.65, 0.98, pm.a)"),
            "MAIN_FRAG_SRC must gate sky light strictly inside opaque interior"
        );
        assert!(
            MAIN_FRAG_SRC.contains("(1.0 - y_norm) * 0.12"),
            "MAIN_FRAG_SRC must apply gentle top sky light factor 0.12"
        );

        let base = [0.20, 0.30, 0.45];
        let rim = [0.75, 0.88, 1.0, 1.0];

        // 半透明抗锯齿发丝边缘（alpha <= 0.65）即使开启满额 rim_color 也绝对零白边提亮
        for fringe_alpha in [0.02, 0.15, 0.35, 0.50, 0.65] {
            let res = eval_top_sky_light_rgb(base, fringe_alpha, 0.0, rim);
            assert_eq!(
                res, base,
                "semi-transparent fringe alpha={fringe_alpha} must receive zero rim boost"
            );
        }

        // 实心内部顶部（alpha = 1.0, y_norm = 0.0）保留柔和天光，底部（y_norm = 1.0）归零
        let top_solid = eval_top_sky_light_rgb(base, 1.0, 0.0, rim);
        assert!(top_solid[2] > base[2] + 0.04 && top_solid[2] < base[2] + 0.08);
        let bottom_solid = eval_top_sky_light_rgb(base, 1.0, 1.0, rim);
        assert_eq!(bottom_solid, base);
    }

    #[test]
    fn test_estimate_rgba8_mipmapped_vram_bytes() {
        assert_eq!(estimate_rgba8_mipmapped_vram_bytes(0, 512), 0);
        assert_eq!(estimate_rgba8_mipmapped_vram_bytes(512, 0), 0);
        assert_eq!(estimate_rgba8_mipmapped_vram_bytes(1, 1), 4);
        // 4x4 (64) + 2x2 (16) + 1x1 (4) = 84 bytes
        assert_eq!(estimate_rgba8_mipmapped_vram_bytes(4, 4), 84);

        let full_hd = estimate_rgba8_mipmapped_vram_bytes(1024, 2048);
        let base_only = 1024u64 * 2048 * 4;
        assert!(full_hd > base_only && full_hd < base_only * 2);
    }

    #[test]
    fn test_sanitize_indices_and_canvas_mvp() {
        let mut out = Vec::new();
        sanitize_mesh_triangle_indices(&[0, 1, 2, 1, 5, 2, 0, 2, 3], 4, &mut out);
        assert_eq!(out, vec![0, 1, 2, 0, 2, 3]);

        let mvp = build_canvas_mvp(1000.0, 2000.0, 500.0, 1000.0, [0.0, 0.0], 1.0);
        assert!(mvp[0] > 0.0 && mvp[5] < 0.0);
        assert!((mvp[12] - (-1.0)).abs() < 1e-5);
        assert!((mvp[13] - 1.0).abs() < 1e-5);
    }
}
