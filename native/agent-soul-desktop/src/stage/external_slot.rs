//! `soul-stage` 路线 A/D：Clean-Room `soul_stage_plugin_v1` C-ABI 外置动态插件槽 (`ExternalSlotActor`)。
//!
//! 架构铁律：
//! - **100% Clean-Room 许可证物理隔离**：主程序仅定义中立公开的 `#[repr(C)]` `soul_stage_plugin_v1` C-ABI，
//!   不含任何第三方闭源 SDK 头文件或静态符号；用户本地可选放置 `.moc3` / `inox2d` 等独立 `.dll` 插件热插拔；
//! - **安全边界**：`LoadLibraryW` 前经 `verify_path_no_symlink` 逐级拒绝文件与祖先目录符号链接；
//!   所有从插件传回的裸指针切片先校验非空、内存对齐与容量上限，再拷贝清洗进安全缓冲；
//! - **主程序统一 `glow` 渲染**：插件仅产出几何 `PluginDrawListV1` 与 RGBA8 纹理，所有 OpenGL 3.3 状态保护、
//!   Premultiplied Alpha 4 混合模式、5-tap R8 Clipping Mask FBO、环境光色乘与底部羽化均由主程序统一执行。

use std::collections::HashMap;
use std::env;
use std::ffi::c_void;
use std::mem::{align_of, size_of};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use eframe::glow::HasContext;
use egui::{vec2, Painter};

use super::gl_common::{
    build_stage_ortho_mvp, compile_gl_program, estimate_r8_vram_bytes, estimate_rgba8_vram_bytes,
    f32_slice_as_bytes, glow, premultiply_rgba8_in_place, sanitize_triangle_indices,
    u32_slice_as_bytes, upload_premultiplied_rgba8_texture, verify_path_no_symlink,
    GlInitCleanupGuard, StageGlStateGuard, StageGlViewport,
};
use super::{
    ActorCapabilities, ActorKind, BottomFeather, StageActor, StageAffectiveInput, StageAmbientTint,
    StageHitOutcome, StageRenderViewport,
};
use crate::live2d::Live2DAction;

/// `soul_stage_plugin_v1` C-ABI 协议版本号 (`1.0`)。
pub const SOUL_STAGE_ABI_VERSION_V1: u32 = 0x0001_0000;
/// 动态库必须导出的 C 符号名（含结尾 NUL）。
pub const SOUL_STAGE_ENTRY_SYMBOL: &[u8] = b"soul_stage_plugin_v1_entry\0";

pub const PLUGIN_BLEND_NORMAL: u32 = 0;
pub const PLUGIN_BLEND_ADD: u32 = 1;
pub const PLUGIN_BLEND_MULTIPLY: u32 = 2;
pub const PLUGIN_BLEND_SCREEN: u32 = 3;

const MAX_PLUGIN_TEXTURES: usize = 128;
const MAX_PLUGIN_VERTICES: usize = 262_144;
const MAX_PLUGIN_INDICES: usize = 786_432;
const MAX_PLUGIN_DRAW_CMDS: usize = 4096;
const MAX_PLUGIN_TEX_DIM: u32 = 8192;

// ============================================================================
// Clean-Room `#[repr(C)]` C-ABI 协议定义 (`soul_stage_plugin_v1`)
// ============================================================================

/// 主程序每帧传递给外置插件的统一驱动输入。
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct PluginFrameInputV1 {
    pub abi_version: u32,
    pub dt_sec: f32,
    pub gaze_x: f32,
    pub gaze_y: f32,
    pub lip_energy: f32,
    pub blush: f32,
    pub smile: f32,
    pub nod: f32,
    pub zen_mode: u32,
    pub action_code: u32,
}

/// 插件纹理解析描述符（仅当 `revision` 变化时主程序才重新读取 `rgba_ptr` 上传 GPU）。
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct PluginTextureDescV1 {
    pub texture_id: u32,
    pub width: u32,
    pub height: u32,
    /// `0` = Straight RGBA8（主程序自动预乘），`1` = 已预乘 Premultiplied RGBA8
    pub premultiplied: u32,
    pub revision: u64,
    pub rgba_ptr: *const u8,
    pub rgba_len: usize,
}

/// 插件输出的 2D 网格顶点（画布像素坐标，左上原点，Y 向下）。
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PluginVertexV1 {
    pub pos: [f32; 2],
    pub uv: [f32; 2],
}

/// 单个网格绘制批次命令（支持可选遮罩批次引用 `mask_cmd_index`）。
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct PluginDrawCmdV1 {
    pub texture_id: u32,
    pub blend_mode: u32,
    pub opacity: f32,
    pub multiply_rgb: [f32; 3],
    pub screen_rgb: [f32; 3],
    pub vertex_offset: u32,
    pub vertex_count: u32,
    pub index_offset: u32,
    pub index_count: u32,
    /// `< 0` 表示无遮罩；`>= 0` 引用同一 `cmds` 数组中的指定遮罩批次索引
    pub mask_cmd_index: i32,
    pub invert_mask: u32,
}

/// 插件每帧填充的完整绘制列表（裸指针生命周期仅需在 `step_and_build_draw_list` 返回至下一次调用前有效，主程序当场深拷清洗）。
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct PluginDrawListV1 {
    pub canvas_width: u32,
    pub canvas_height: u32,
    pub textures_ptr: *const PluginTextureDescV1,
    pub textures_len: usize,
    pub vertices_ptr: *const PluginVertexV1,
    pub vertices_len: usize,
    pub indices_ptr: *const u32,
    pub indices_len: usize,
    pub cmds_ptr: *const PluginDrawCmdV1,
    pub cmds_len: usize,
}

impl Default for PluginDrawListV1 {
    fn default() -> Self {
        Self {
            canvas_width: 1024,
            canvas_height: 1280,
            textures_ptr: std::ptr::null(),
            textures_len: 0,
            vertices_ptr: std::ptr::null(),
            vertices_len: 0,
            indices_ptr: std::ptr::null(),
            indices_len: 0,
            cmds_ptr: std::ptr::null(),
            cmds_len: 0,
        }
    }
}

/// 插件虚函数表（由 `soul_stage_plugin_v1_entry()` 返回静态只读指针）。
#[repr(C)]
pub struct SoulStagePluginVTableV1 {
    pub abi_version: u32,
    pub plugin_name_utf8: *const u8,
    pub plugin_name_len: usize,
    pub create_instance:
        unsafe extern "C" fn(model_path_utf8: *const u8, model_path_len: usize) -> *mut c_void,
    pub destroy_instance: unsafe extern "C" fn(instance: *mut c_void),
    /// 返回 `0` 表示成功填充 `out_list`，非 `0` 表示失败错误码
    pub step_and_build_draw_list: unsafe extern "C" fn(
        instance: *mut c_void,
        input: *const PluginFrameInputV1,
        out_list: *mut PluginDrawListV1,
    ) -> i32,
    pub trigger_motion: Option<
        unsafe extern "C" fn(
            instance: *mut c_void,
            motion_utf8: *const u8,
            motion_len: usize,
        ) -> i32,
    >,
    /// 命中时向 `out_region_utf8` 写入命中区域 ID 字节并返回写入长度（`0` 表示未命中）
    pub hit_test: Option<
        unsafe extern "C" fn(
            instance: *mut c_void,
            nx: f32,
            ny: f32,
            out_region_utf8: *mut u8,
            out_cap: usize,
        ) -> usize,
    >,
}

/// 动态库入口函数签名。
pub type SoulStagePluginEntryFn = unsafe extern "C" fn() -> *const SoulStagePluginVTableV1;

// SoulStagePluginVTableV1 仅承载只读函数指针与静态插件名元数据，允许作为全局 static 导出
unsafe impl Sync for SoulStagePluginVTableV1 {}

const _: () = {
    assert!(size_of::<PluginVertexV1>() == 16);
    assert!(align_of::<PluginVertexV1>() == 4);
    assert!(size_of::<PluginFrameInputV1>() == 40);
};

// ============================================================================
// 动态库句柄与插件实例安全生命周期封装
// ============================================================================

struct LoadedDllHandle {
    #[cfg(windows)]
    hmodule: windows_sys::Win32::Foundation::HMODULE,
}

// HMODULE 为进程级模块基址，配合有序销毁可在跨线程移动 Actor 时安全持有
unsafe impl Send for LoadedDllHandle {}
unsafe impl Sync for LoadedDllHandle {}

impl Drop for LoadedDllHandle {
    fn drop(&mut self) {
        #[cfg(windows)]
        unsafe {
            if !self.hmodule.is_null() {
                let _ = windows_sys::Win32::Foundation::FreeLibrary(self.hmodule);
                self.hmodule = std::ptr::null_mut();
            }
        }
    }
}

struct PluginInstanceBox {
    /// 先销毁 `instance`，再由结构体字段声明顺序自动在之后释放 `_dll`！
    instance: *mut c_void,
    vtable: *const SoulStagePluginVTableV1,
    _dll: Option<LoadedDllHandle>,
}

unsafe impl Send for PluginInstanceBox {}

impl Drop for PluginInstanceBox {
    fn drop(&mut self) {
        unsafe {
            if !self.instance.is_null() && !self.vtable.is_null() {
                ((*self.vtable).destroy_instance)(self.instance);
                self.instance = std::ptr::null_mut();
            }
        }
    }
}

// ============================================================================
// 安全清洗后的主程序 DrawList 快照与 `glow` 渲染器
// ============================================================================

#[derive(Clone)]
struct CachedPluginTexture {
    texture_id: u32,
    width: u32,
    height: u32,
    revision: u64,
    premul_rgba: Arc<Vec<u8>>,
    estimated_vram: u64,
}

#[derive(Clone)]
struct SanitizedCmd {
    texture_id: u32,
    blend_mode: u32,
    opacity: f32,
    multiply_rgb: [f32; 3],
    screen_rgb: [f32; 3],
    vertices_xyuv: Vec<f32>,
    indices: Vec<u32>,
    mask_cmd_index: Option<usize>,
    invert_mask: bool,
}

#[derive(Clone)]
struct SanitizedDrawSnapshot {
    canvas_w: u32,
    canvas_h: u32,
    textures: Vec<CachedPluginTexture>,
    cmds: Vec<SanitizedCmd>,
    ambient: StageAmbientTint,
    bottom_feather: BottomFeather,
}

unsafe fn slice_from_plugin_ptr<'a, T>(
    ptr: *const T,
    len: usize,
    max_len: usize,
    label: &str,
) -> Result<&'a [T], String> {
    if len == 0 {
        return Ok(&[]);
    }
    if len > max_len {
        return Err(format!("插件 {label} 数量超限 ({len} > {max_len})"));
    }
    if ptr.is_null() {
        return Err(format!("插件 {label} 指针为空但声明长度 {len}"));
    }
    if (ptr as usize) % align_of::<T>() != 0 {
        return Err(format!("插件 {label} 指针未满足内存对齐要求"));
    }
    Ok(unsafe { std::slice::from_raw_parts(ptr, len) })
}

unsafe fn sanitize_plugin_draw_list(
    raw: &PluginDrawListV1,
    tex_cache: &mut HashMap<u32, CachedPluginTexture>,
    ambient: StageAmbientTint,
    bottom_feather: BottomFeather,
) -> Result<SanitizedDrawSnapshot, String> {
    let cw = raw.canvas_width.clamp(1, 16384);
    let ch = raw.canvas_height.clamp(1, 16384);

    let tex_descs = unsafe {
        slice_from_plugin_ptr(
            raw.textures_ptr,
            raw.textures_len,
            MAX_PLUGIN_TEXTURES,
            "textures",
        )?
    };
    let verts = unsafe {
        slice_from_plugin_ptr(
            raw.vertices_ptr,
            raw.vertices_len,
            MAX_PLUGIN_VERTICES,
            "vertices",
        )?
    };
    let indices = unsafe {
        slice_from_plugin_ptr(
            raw.indices_ptr,
            raw.indices_len,
            MAX_PLUGIN_INDICES,
            "indices",
        )?
    };
    let cmds =
        unsafe { slice_from_plugin_ptr(raw.cmds_ptr, raw.cmds_len, MAX_PLUGIN_DRAW_CMDS, "cmds")? };

    let mut active_tex_ids = Vec::with_capacity(tex_descs.len());
    for td in tex_descs {
        if td.width == 0
            || td.height == 0
            || td.width > MAX_PLUGIN_TEX_DIM
            || td.height > MAX_PLUGIN_TEX_DIM
        {
            return Err(format!(
                "插件纹理 #{} 尺寸非法: {}x{}",
                td.texture_id, td.width, td.height
            ));
        }
        active_tex_ids.push(td.texture_id);
        let up_to_date = tex_cache.get(&td.texture_id).is_some_and(|c| {
            c.revision == td.revision && c.width == td.width && c.height == td.height
        });
        if up_to_date {
            continue;
        }
        let expected_bytes = (td.width as usize)
            .checked_mul(td.height as usize)
            .and_then(|px| px.checked_mul(4))
            .ok_or_else(|| "插件纹理字节数溢出".to_string())?;
        if td.rgba_len != expected_bytes || td.rgba_ptr.is_null() {
            return Err(format!(
                "插件纹理 #{} RGBA 缓冲区长度或指针非法",
                td.texture_id
            ));
        }
        let src_bytes = unsafe { std::slice::from_raw_parts(td.rgba_ptr, expected_bytes) };
        let mut owned = src_bytes.to_vec();
        if td.premultiplied == 0 {
            premultiply_rgba8_in_place(&mut owned);
        }
        tex_cache.insert(
            td.texture_id,
            CachedPluginTexture {
                texture_id: td.texture_id,
                width: td.width,
                height: td.height,
                revision: td.revision,
                premul_rgba: Arc::new(owned),
                estimated_vram: estimate_rgba8_vram_bytes(td.width, td.height, true),
            },
        );
    }
    tex_cache.retain(|id, _| active_tex_ids.contains(id));

    let mut sanitized_cmds = Vec::with_capacity(cmds.len());
    for cmd in cmds {
        let v_off = cmd.vertex_offset as usize;
        let v_cnt = cmd.vertex_count as usize;
        let i_off = cmd.index_offset as usize;
        let i_cnt = cmd.index_count as usize;
        let Some(v_end) = v_off.checked_add(v_cnt) else {
            continue;
        };
        let Some(i_end) = i_off.checked_add(i_cnt) else {
            continue;
        };
        if v_end > verts.len() || i_end > indices.len() || v_cnt == 0 || i_cnt < 3 {
            continue;
        }

        let mut clean_idx = Vec::new();
        sanitize_triangle_indices(&indices[i_off..i_end], v_cnt, &mut clean_idx);
        if clean_idx.is_empty() {
            continue;
        }

        let mut flat_xyuv = Vec::with_capacity(v_cnt * 4);
        for v in &verts[v_off..v_end] {
            let px = if v.pos[0].is_finite() { v.pos[0] } else { 0.0 };
            let py = if v.pos[1].is_finite() { v.pos[1] } else { 0.0 };
            let uu = if v.uv[0].is_finite() { v.uv[0] } else { 0.0 };
            let uv = if v.uv[1].is_finite() { v.uv[1] } else { 0.0 };
            flat_xyuv.extend_from_slice(&[px, py, uu, uv]);
        }

        sanitized_cmds.push(SanitizedCmd {
            texture_id: cmd.texture_id,
            blend_mode: cmd.blend_mode,
            opacity: if cmd.opacity.is_finite() {
                cmd.opacity.clamp(0.0, 1.0)
            } else {
                1.0
            },
            multiply_rgb: cmd.multiply_rgb,
            screen_rgb: cmd.screen_rgb,
            vertices_xyuv: flat_xyuv,
            indices: clean_idx,
            mask_cmd_index: if cmd.mask_cmd_index >= 0 {
                Some(cmd.mask_cmd_index as usize)
            } else {
                None
            },
            invert_mask: cmd.invert_mask != 0,
        });
    }

    // 二次校验 mask_cmd_index 不会越界引用过滤后的命令表
    let total_cmds = sanitized_cmds.len();
    for c in &mut sanitized_cmds {
        if c.mask_cmd_index.is_some_and(|mi| mi >= total_cmds) {
            c.mask_cmd_index = None;
        }
    }

    Ok(SanitizedDrawSnapshot {
        canvas_w: cw,
        canvas_h: ch,
        textures: tex_cache.values().cloned().collect(),
        cmds: sanitized_cmds,
        ambient,
        bottom_feather,
    })
}

const PLUGIN_VERT_SRC: &str = r#"#version 330 core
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

const PLUGIN_MASK_FRAG_SRC: &str = r#"#version 330 core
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

const PLUGIN_MAIN_FRAG_SRC: &str = r#"#version 330 core
in vec2 v_uv;
in vec2 v_canvas_pos;
uniform sampler2D u_tex;
uniform sampler2D u_mask_tex;
uniform float u_opacity;
uniform vec3 u_mul_rgb;
uniform vec3 u_scr_rgb;
uniform int u_use_mask;
uniform int u_invert_mask;
uniform ivec2 u_viewport_origin;
uniform vec3 u_ambient_multiply;
uniform vec3 u_ambient_screen;
uniform vec2 u_bottom_fade;
uniform vec2 u_canvas_size;
out vec4 frag_color;
void main() {
    vec4 pm = texture(u_tex, v_uv);
    if (pm.a <= 0.0001) discard;

    vec3 straight = clamp(pm.rgb / pm.a, 0.0, 1.0);
    straight *= u_mul_rgb * u_ambient_multiply;
    straight = straight + u_scr_rgb - straight * u_scr_rgb;
    straight = straight + u_ambient_screen - straight * u_ambient_screen;

    float alpha = pm.a * u_opacity;
    if (u_use_mask != 0) {
        vec2 mask_dim = vec2(max(textureSize(u_mask_tex, 0), ivec2(1)));
        vec2 muv = (gl_FragCoord.xy - vec2(u_viewport_origin)) / mask_dim;
        vec2 ht = vec2(0.5) / mask_dim;
        float c0 = texture(u_mask_tex, clamp(muv, ht, vec2(1.0) - ht)).r;
        float c1 = texture(u_mask_tex, clamp(muv + vec2(ht.x, 0.0), ht, vec2(1.0) - ht)).r;
        float c2 = texture(u_mask_tex, clamp(muv - vec2(ht.x, 0.0), ht, vec2(1.0) - ht)).r;
        float c3 = texture(u_mask_tex, clamp(muv + vec2(0.0, ht.y), ht, vec2(1.0) - ht)).r;
        float c4 = texture(u_mask_tex, clamp(muv - vec2(0.0, ht.y), ht, vec2(1.0) - ht)).r;
        float cov = c0 * 0.5 + (c1 + c2 + c3 + c4) * 0.125;
        if (u_invert_mask != 0) {
            cov = 1.0 - cov;
        }
        alpha *= cov;
    }

    if (u_bottom_fade.y > u_bottom_fade.x + 0.0001) {
        float y_norm = clamp(v_canvas_pos.y / max(u_canvas_size.y, 1.0), 0.0, 1.0);
        alpha *= (1.0 - smoothstep(u_bottom_fade.x, u_bottom_fade.y, y_norm));
    }

    if (alpha <= 0.0001) discard;
    frag_color = vec4(straight * alpha, alpha);
}
"#;

struct GlPluginTex {
    handle: glow::Texture,
    revision: u64,
    width: u32,
    height: u32,
    vram_bytes: u64,
}

struct PluginGlowRenderer {
    main_prog: glow::Program,
    mask_prog: glow::Program,
    vao: glow::VertexArray,
    vbo: glow::Buffer,
    ebo: glow::Buffer,
    mask_fbo: glow::Framebuffer,
    mask_tex: glow::Texture,
    mask_size: (i32, i32),
    textures: HashMap<u32, GlPluginTex>,
}

impl PluginGlowRenderer {
    unsafe fn new(gl: &glow::Context) -> Result<Self, String> {
        unsafe {
            let _guard = StageGlStateGuard::capture(gl);
            let mut cleanup = GlInitCleanupGuard::new(gl);

            let main_prog = compile_gl_program(gl, PLUGIN_VERT_SRC, PLUGIN_MAIN_FRAG_SRC)?;
            cleanup.programs.push(main_prog);
            let mask_prog = compile_gl_program(gl, PLUGIN_VERT_SRC, PLUGIN_MASK_FRAG_SRC)?;
            cleanup.programs.push(mask_prog);

            let vao = gl
                .create_vertex_array()
                .map_err(|e| format!("create plugin VAO failed: {e}"))?;
            cleanup.vaos.push(vao);
            let vbo = gl
                .create_buffer()
                .map_err(|e| format!("create plugin VBO failed: {e}"))?;
            cleanup.buffers.push(vbo);
            let ebo = gl
                .create_buffer()
                .map_err(|e| format!("create plugin EBO failed: {e}"))?;
            cleanup.buffers.push(ebo);

            gl.bind_vertex_array(Some(vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(ebo));
            let stride = 4 * size_of::<f32>() as i32;
            gl.enable_vertex_attrib_array(0);
            gl.vertex_attrib_pointer_f32(0, 2, glow::FLOAT, false, stride, 0);
            gl.enable_vertex_attrib_array(1);
            gl.vertex_attrib_pointer_f32(
                1,
                2,
                glow::FLOAT,
                false,
                stride,
                2 * size_of::<f32>() as i32,
            );

            let mask_fbo = gl
                .create_framebuffer()
                .map_err(|e| format!("create plugin mask FBO failed: {e}"))?;
            cleanup.fbos.push(mask_fbo);
            let mask_tex = gl
                .create_texture()
                .map_err(|e| format!("create plugin mask tex failed: {e}"))?;
            cleanup.textures.push(mask_tex);

            cleanup.disarm();
            Ok(Self {
                main_prog,
                mask_prog,
                vao,
                vbo,
                ebo,
                mask_fbo,
                mask_tex,
                mask_size: (0, 0),
                textures: HashMap::new(),
            })
        }
    }

    unsafe fn ensure_mask_fbo(&mut self, gl: &glow::Context, w: i32, h: i32) -> Result<(), String> {
        let mw = w.max(1);
        let mh = h.max(1);
        if self.mask_size == (mw, mh) {
            return Ok(());
        }
        unsafe {
            gl.active_texture(glow::TEXTURE1);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.mask_tex));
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
                glow::R8 as i32,
                mw,
                mh,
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
                return Err(format!("plugin mask FBO incomplete: {status:#x}"));
            }
        }
        self.mask_size = (mw, mh);
        Ok(())
    }

    unsafe fn sync_textures(
        &mut self,
        gl: &glow::Context,
        list: &[CachedPluginTexture],
    ) -> Result<(), String> {
        let mut live_ids = Vec::with_capacity(list.len());
        for item in list {
            live_ids.push(item.texture_id);
            let up_to_date = self.textures.get(&item.texture_id).is_some_and(|g| {
                g.revision == item.revision && g.width == item.width && g.height == item.height
            });
            if up_to_date {
                continue;
            }
            unsafe {
                let handle = if let Some(existing) = self.textures.get(&item.texture_id) {
                    existing.handle
                } else {
                    gl.create_texture()
                        .map_err(|e| format!("create plugin GL texture failed: {e}"))?
                };
                gl.active_texture(glow::TEXTURE0);
                let vram = upload_premultiplied_rgba8_texture(
                    gl,
                    handle,
                    item.width,
                    item.height,
                    &item.premul_rgba,
                    true,
                )?;
                self.textures.insert(
                    item.texture_id,
                    GlPluginTex {
                        handle,
                        revision: item.revision,
                        width: item.width,
                        height: item.height,
                        vram_bytes: vram,
                    },
                );
            }
        }
        let stale: Vec<u32> = self
            .textures
            .keys()
            .copied()
            .filter(|id| !live_ids.contains(id))
            .collect();
        for id in stale {
            if let Some(removed) = self.textures.remove(&id) {
                unsafe {
                    gl.delete_texture(removed.handle);
                }
            }
        }
        Ok(())
    }

    unsafe fn render_snapshot(
        &mut self,
        gl: &glow::Context,
        snap: &SanitizedDrawSnapshot,
        vp: StageGlViewport,
        pan_px: [f32; 2],
        zoom: f32,
    ) -> Result<u64, String> {
        if !vp.is_valid() {
            return Ok(self.total_vram());
        }
        unsafe {
            let guard = StageGlStateGuard::capture(gl);
            let target_fbo = guard.target_draw_fbo();
            let (orig_scissor_en, orig_scissor_box) = guard.original_scissor();

            self.sync_textures(gl, &snap.textures)?;
            let any_mask = snap.cmds.iter().any(|c| c.mask_cmd_index.is_some());
            if any_mask {
                self.ensure_mask_fbo(gl, vp.width, vp.height)?;
            }

            let mvp = build_stage_ortho_mvp(
                snap.canvas_w as f32,
                snap.canvas_h as f32,
                vp.width as f32,
                vp.height as f32,
                pan_px,
                zoom,
            );

            gl.disable(glow::CULL_FACE);
            gl.disable(glow::DEPTH_TEST);
            gl.enable(glow::BLEND);
            gl.blend_equation_separate(glow::FUNC_ADD, glow::FUNC_ADD);
            gl.bind_vertex_array(Some(self.vao));

            let mut cached_mask_idx: Option<usize> = None;

            for cmd in &snap.cmds {
                if cmd.opacity <= 0.0005 || cmd.indices.is_empty() {
                    continue;
                }
                let Some(tex) = self.textures.get(&cmd.texture_id) else {
                    continue;
                };

                if let Some(mi) = cmd.mask_cmd_index {
                    if cached_mask_idx != Some(mi) {
                        if let Some(mcmd) = snap.cmds.get(mi) {
                            if let Some(mtex) = self.textures.get(&mcmd.texture_id) {
                                gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(self.mask_fbo));
                                gl.disable(glow::SCISSOR_TEST);
                                gl.viewport(0, 0, vp.width, vp.height);
                                gl.clear_color(0.0, 0.0, 0.0, 0.0);
                                gl.clear(glow::COLOR_BUFFER_BIT);
                                gl.blend_func_separate(
                                    glow::ONE,
                                    glow::ONE_MINUS_SRC_ALPHA,
                                    glow::ONE,
                                    glow::ONE_MINUS_SRC_ALPHA,
                                );
                                gl.use_program(Some(self.mask_prog));
                                let loc_mvp = gl.get_uniform_location(self.mask_prog, "u_mvp");
                                let loc_tex = gl.get_uniform_location(self.mask_prog, "u_tex");
                                let loc_op = gl.get_uniform_location(self.mask_prog, "u_opacity");
                                gl.uniform_matrix_4_f32_slice(loc_mvp.as_ref(), false, &mvp);
                                gl.uniform_1_i32(loc_tex.as_ref(), 0);
                                gl.uniform_1_f32(loc_op.as_ref(), mcmd.opacity);
                                gl.active_texture(glow::TEXTURE0);
                                gl.bind_texture(glow::TEXTURE_2D, Some(mtex.handle));
                                gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.vbo));
                                gl.buffer_data_u8_slice(
                                    glow::ARRAY_BUFFER,
                                    f32_slice_as_bytes(&mcmd.vertices_xyuv),
                                    glow::STREAM_DRAW,
                                );
                                gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(self.ebo));
                                gl.buffer_data_u8_slice(
                                    glow::ELEMENT_ARRAY_BUFFER,
                                    u32_slice_as_bytes(&mcmd.indices),
                                    glow::STREAM_DRAW,
                                );
                                gl.draw_elements(
                                    glow::TRIANGLES,
                                    mcmd.indices.len() as i32,
                                    glow::UNSIGNED_INT,
                                    0,
                                );

                                gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, target_fbo);
                                gl.viewport(vp.x, vp.y, vp.width, vp.height);
                                if orig_scissor_en {
                                    gl.enable(glow::SCISSOR_TEST);
                                    gl.scissor(
                                        orig_scissor_box[0],
                                        orig_scissor_box[1],
                                        orig_scissor_box[2],
                                        orig_scissor_box[3],
                                    );
                                }
                                cached_mask_idx = Some(mi);
                            }
                        }
                    }
                } else {
                    gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, target_fbo);
                    gl.viewport(vp.x, vp.y, vp.width, vp.height);
                }

                match cmd.blend_mode {
                    PLUGIN_BLEND_ADD => gl.blend_func_separate(
                        glow::ONE,
                        glow::ONE,
                        glow::ONE,
                        glow::ONE_MINUS_SRC_ALPHA,
                    ),
                    PLUGIN_BLEND_MULTIPLY => gl.blend_func_separate(
                        glow::DST_COLOR,
                        glow::ONE_MINUS_SRC_ALPHA,
                        glow::ZERO,
                        glow::ONE,
                    ),
                    PLUGIN_BLEND_SCREEN => gl.blend_func_separate(
                        glow::ONE,
                        glow::ONE_MINUS_SRC_COLOR,
                        glow::ONE,
                        glow::ONE_MINUS_SRC_ALPHA,
                    ),
                    _ => gl.blend_func_separate(
                        glow::ONE,
                        glow::ONE_MINUS_SRC_ALPHA,
                        glow::ONE,
                        glow::ONE_MINUS_SRC_ALPHA,
                    ),
                }

                gl.use_program(Some(self.main_prog));
                gl.uniform_matrix_4_f32_slice(
                    gl.get_uniform_location(self.main_prog, "u_mvp").as_ref(),
                    false,
                    &mvp,
                );
                gl.active_texture(glow::TEXTURE0);
                gl.bind_texture(glow::TEXTURE_2D, Some(tex.handle));
                gl.uniform_1_i32(gl.get_uniform_location(self.main_prog, "u_tex").as_ref(), 0);
                gl.active_texture(glow::TEXTURE1);
                gl.bind_texture(glow::TEXTURE_2D, Some(self.mask_tex));
                gl.uniform_1_i32(
                    gl.get_uniform_location(self.main_prog, "u_mask_tex")
                        .as_ref(),
                    1,
                );
                gl.uniform_1_f32(
                    gl.get_uniform_location(self.main_prog, "u_opacity")
                        .as_ref(),
                    (cmd.opacity * snap.ambient.opacity).clamp(0.0, 1.0),
                );
                gl.uniform_3_f32_slice(
                    gl.get_uniform_location(self.main_prog, "u_mul_rgb")
                        .as_ref(),
                    &cmd.multiply_rgb,
                );
                gl.uniform_3_f32_slice(
                    gl.get_uniform_location(self.main_prog, "u_scr_rgb")
                        .as_ref(),
                    &cmd.screen_rgb,
                );
                gl.uniform_1_i32(
                    gl.get_uniform_location(self.main_prog, "u_use_mask")
                        .as_ref(),
                    i32::from(cmd.mask_cmd_index.is_some()),
                );
                gl.uniform_1_i32(
                    gl.get_uniform_location(self.main_prog, "u_invert_mask")
                        .as_ref(),
                    i32::from(cmd.invert_mask),
                );
                gl.uniform_2_i32(
                    gl.get_uniform_location(self.main_prog, "u_viewport_origin")
                        .as_ref(),
                    vp.x,
                    vp.y,
                );
                gl.uniform_3_f32_slice(
                    gl.get_uniform_location(self.main_prog, "u_ambient_multiply")
                        .as_ref(),
                    &snap.ambient.multiply,
                );
                gl.uniform_3_f32_slice(
                    gl.get_uniform_location(self.main_prog, "u_ambient_screen")
                        .as_ref(),
                    &snap.ambient.screen,
                );
                if snap.bottom_feather.is_enabled() {
                    gl.uniform_2_f32(
                        gl.get_uniform_location(self.main_prog, "u_bottom_fade")
                            .as_ref(),
                        snap.bottom_feather.start_y,
                        snap.bottom_feather.end_y,
                    );
                } else {
                    gl.uniform_2_f32(
                        gl.get_uniform_location(self.main_prog, "u_bottom_fade")
                            .as_ref(),
                        1.0,
                        1.0,
                    );
                }
                gl.uniform_2_f32(
                    gl.get_uniform_location(self.main_prog, "u_canvas_size")
                        .as_ref(),
                    snap.canvas_w as f32,
                    snap.canvas_h as f32,
                );

                gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.vbo));
                gl.buffer_data_u8_slice(
                    glow::ARRAY_BUFFER,
                    f32_slice_as_bytes(&cmd.vertices_xyuv),
                    glow::STREAM_DRAW,
                );
                gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(self.ebo));
                gl.buffer_data_u8_slice(
                    glow::ELEMENT_ARRAY_BUFFER,
                    u32_slice_as_bytes(&cmd.indices),
                    glow::STREAM_DRAW,
                );
                gl.draw_elements(
                    glow::TRIANGLES,
                    cmd.indices.len() as i32,
                    glow::UNSIGNED_INT,
                    0,
                );
            }

            Ok(self.total_vram())
        }
    }

    fn total_vram(&self) -> u64 {
        let tex_sum: u64 = self.textures.values().map(|t| t.vram_bytes).sum();
        let mask_sum = if self.mask_size.0 > 0 && self.mask_size.1 > 0 {
            estimate_r8_vram_bytes(self.mask_size.0 as u32, self.mask_size.1 as u32)
        } else {
            0
        };
        tex_sum.saturating_add(mask_sum)
    }

    fn destroy(self, gl: &glow::Context) {
        unsafe {
            for (_, t) in self.textures {
                gl.delete_texture(t.handle);
            }
            gl.delete_framebuffer(self.mask_fbo);
            gl.delete_texture(self.mask_tex);
            gl.delete_vertex_array(self.vao);
            gl.delete_buffer(self.vbo);
            gl.delete_buffer(self.ebo);
            gl.delete_program(self.main_prog);
            gl.delete_program(self.mask_prog);
        }
    }
}

// ============================================================================
// 外置插件舞台演员 `ExternalSlotActor`
// ============================================================================

pub struct ExternalSlotActor {
    actor_id: String,
    plugin_name: String,
    plugin_box: PluginInstanceBox,
    tex_cache: HashMap<u32, CachedPluginTexture>,
    latest_snapshot: Option<Arc<SanitizedDrawSnapshot>>,
    canvas_dims: [u32; 2],
    last_step_err: Option<String>,
    gl_renderer: Arc<Mutex<Option<PluginGlowRenderer>>>,
    gl_error: Arc<Mutex<Option<String>>>,
    vram_bytes: Arc<AtomicU64>,
}

impl ExternalSlotActor {
    /// 从外置 `.dll` 与关联模型路径（如 `.moc3` / `.model3.json` / `.inx`）加载插件演员（严格拒绝符号链接）。
    pub fn from_dll_and_model(dll_path: &Path, model_path: &Path) -> Result<Self, String> {
        let dll_meta = verify_path_no_symlink(dll_path)?;
        if !dll_meta.is_file() {
            return Err(format!("插件动态库不是普通文件: {}", dll_path.display()));
        }
        let _ = verify_path_no_symlink(model_path)?;

        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStrExt;
            use windows_sys::Win32::Foundation::GetLastError;
            use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

            let mut wide_dll: Vec<u16> = dll_path.as_os_str().encode_wide().collect();
            if wide_dll.contains(&0) {
                return Err("插件路径包含非法内部空字符".to_string());
            }
            wide_dll.push(0);

            let hmodule = unsafe { LoadLibraryW(wide_dll.as_ptr()) };
            if hmodule.is_null() {
                let code = unsafe { GetLastError() };
                return Err(format!(
                    "LoadLibraryW 加载外置舞台插件失败 ({}, win32_err={code})",
                    dll_path.display()
                ));
            }
            let dll_guard = LoadedDllHandle { hmodule };

            let proc_opt = unsafe { GetProcAddress(hmodule, SOUL_STAGE_ENTRY_SYMBOL.as_ptr()) };
            let Some(raw_proc) = proc_opt else {
                return Err(format!(
                    "动态库缺少导出入口符号 soul_stage_plugin_v1_entry: {}",
                    dll_path.display()
                ));
            };
            let entry_fn: SoulStagePluginEntryFn = unsafe { std::mem::transmute(raw_proc) };
            let vtable_ptr = unsafe { entry_fn() };
            Self::instantiate_from_vtable(vtable_ptr, Some(dll_guard), model_path)
        }

        #[cfg(not(windows))]
        {
            let _ = model_path;
            Err("当前平台暂未启用 Win32 DLL 插件加载器".to_string())
        }
    }

    /// 自动解析路径（支持直接传入 `.dll`，或传入 `.moc3` / `.model3.json` / `.inx` 自动匹配宿主插件 `.dll`）。
    pub fn from_path(path: &Path) -> Result<Self, String> {
        let meta = verify_path_no_symlink(path)?;
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if meta.is_file() && ext == "dll" {
            let parent = path.parent().unwrap_or_else(|| Path::new("."));
            return Self::from_dll_and_model(path, parent);
        }

        let dll_cand = discover_companion_plugin_dll(path).ok_or_else(|| {
            format!(
                "未找到处理模型 {} 的外置 soul_stage_plugin_v1 .dll 插件",
                path.display()
            )
        })?;
        Self::from_dll_and_model(&dll_cand, path)
    }

    /// 从静态内存 `SoulStagePluginVTableV1` 实例化（供内置静态适配或纯离线单元测试完整验证 C-ABI 管线）。
    pub fn from_static_vtable(
        vtable: &'static SoulStagePluginVTableV1,
        model_path: &Path,
    ) -> Result<Self, String> {
        Self::instantiate_from_vtable(vtable as *const SoulStagePluginVTableV1, None, model_path)
    }

    fn instantiate_from_vtable(
        vtable_ptr: *const SoulStagePluginVTableV1,
        dll_guard: Option<LoadedDllHandle>,
        model_path: &Path,
    ) -> Result<Self, String> {
        if vtable_ptr.is_null() {
            return Err("插件入口返回了空的 VTable 指针".to_string());
        }
        let abi = unsafe { (*vtable_ptr).abi_version };
        if abi != SOUL_STAGE_ABI_VERSION_V1 {
            return Err(format!(
                "外置舞台插件 ABI 版本不兼容: 期望 {SOUL_STAGE_ABI_VERSION_V1:#010x}，实际 {abi:#010x}"
            ));
        }

        let plugin_name = unsafe {
            let nptr = (*vtable_ptr).plugin_name_utf8;
            let nlen = (*vtable_ptr).plugin_name_len.min(256);
            if !nptr.is_null() && nlen > 0 {
                String::from_utf8_lossy(std::slice::from_raw_parts(nptr, nlen)).to_string()
            } else {
                "soul_stage_plugin_v1".to_string()
            }
        };

        let model_utf8 = model_path.to_string_lossy();
        let model_bytes = model_utf8.as_bytes();
        let instance =
            unsafe { ((*vtable_ptr).create_instance)(model_bytes.as_ptr(), model_bytes.len()) };
        if instance.is_null() {
            return Err(format!(
                "插件 '{}' 创建模型实例失败 ({})",
                plugin_name,
                model_path.display()
            ));
        }

        let actor_id = model_path
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("external-actor")
            .to_string();

        let mut actor = Self {
            actor_id,
            plugin_name,
            plugin_box: PluginInstanceBox {
                instance,
                vtable: vtable_ptr,
                _dll: dll_guard,
            },
            tex_cache: HashMap::new(),
            latest_snapshot: None,
            canvas_dims: [1024, 1280],
            last_step_err: None,
            gl_renderer: Arc::new(Mutex::new(None)),
            gl_error: Arc::new(Mutex::new(None)),
            vram_bytes: Arc::new(AtomicU64::new(0)),
        };
        actor.step(&StageAffectiveInput::default());
        Ok(actor)
    }

    pub fn last_step_error(&self) -> Option<&str> {
        self.last_step_err.as_deref()
    }

    pub fn sanitized_cmd_count(&self) -> usize {
        self.latest_snapshot
            .as_ref()
            .map(|s| s.cmds.len())
            .unwrap_or(0)
    }
}

impl StageActor for ExternalSlotActor {
    fn actor_id(&self) -> &str {
        &self.actor_id
    }

    fn display_name(&self) -> &str {
        &self.plugin_name
    }

    fn kind(&self) -> ActorKind {
        ActorKind::ExternalPlugin
    }

    fn capabilities(&self) -> ActorCapabilities {
        let has_motion = unsafe { (*self.plugin_box.vtable).trigger_motion.is_some() };
        let has_hit = unsafe { (*self.plugin_box.vtable).hit_test.is_some() };
        ActorCapabilities {
            kind: Some(ActorKind::ExternalPlugin),
            supports_gaze_follow: true,
            supports_lip_sync: true,
            supports_blink: true,
            supports_motions: has_motion,
            supports_hit_regions: has_hit,
            supports_transparent_companion: true,
            prefers_60fps_when_idle: true,
        }
    }

    fn canvas_size(&self) -> [u32; 2] {
        self.canvas_dims
    }

    fn estimated_vram_bytes(&self) -> u64 {
        self.vram_bytes.load(Ordering::Acquire)
    }

    fn needs_continuous_60fps(&self) -> bool {
        true
    }

    fn step(&mut self, input: &StageAffectiveInput) {
        let action_code = match input.action {
            Live2DAction::Idle => 0,
            Live2DAction::Happy => 1,
            Live2DAction::Think => 2,
            Live2DAction::Focus => 3,
            Live2DAction::Butterfly => 4,
            Live2DAction::Alert => 5,
            Live2DAction::Sleepy => 6,
        };
        let ffi_in = PluginFrameInputV1 {
            abi_version: SOUL_STAGE_ABI_VERSION_V1,
            dt_sec: if input.dt.is_finite() && input.dt > 0.0 {
                input.dt.clamp(0.001, 0.05)
            } else {
                1.0 / 60.0
            },
            gaze_x: (input.gaze_xy[0] + input.modulation.gaze_bias[0]).clamp(-1.0, 1.0),
            gaze_y: (input.gaze_xy[1] + input.modulation.gaze_bias[1]).clamp(-1.0, 1.0),
            lip_energy: if input.speaking || input.lip_energy > 0.01 {
                input.lip_energy.clamp(0.0, 1.0)
            } else {
                0.0
            },
            blush: input.modulation.blush_boost.clamp(0.0, 1.0),
            smile: input.modulation.smile_boost.clamp(0.0, 1.0),
            nod: input.modulation.nod_intensity.clamp(0.0, 1.0),
            zen_mode: u32::from(input.zen_mode),
            action_code,
        };

        let mut raw_list = PluginDrawListV1::default();
        let rc = unsafe {
            ((*self.plugin_box.vtable).step_and_build_draw_list)(
                self.plugin_box.instance,
                &ffi_in,
                &mut raw_list,
            )
        };
        if rc != 0 {
            self.last_step_err = Some(format!("插件 step_and_build_draw_list 返回错误码 {rc}"));
            return;
        }

        match unsafe {
            sanitize_plugin_draw_list(
                &raw_list,
                &mut self.tex_cache,
                input.ambient,
                input.bottom_feather,
            )
        } {
            Ok(snap) => {
                self.canvas_dims = [snap.canvas_w, snap.canvas_h];
                let cpu_est: u64 = snap.textures.iter().map(|t| t.estimated_vram).sum();
                if self.gl_renderer.lock().ok().is_some_and(|g| g.is_none()) {
                    self.vram_bytes.store(cpu_est, Ordering::Release);
                }
                self.latest_snapshot = Some(Arc::new(snap));
                self.last_step_err = None;
            }
            Err(err) => {
                self.last_step_err = Some(err);
            }
        }
    }

    fn paint_gl(
        &mut self,
        painter: &Painter,
        viewport: StageRenderViewport,
        _input: &StageAffectiveInput,
    ) -> bool {
        if self.gl_error.lock().ok().is_some_and(|e| e.is_some()) {
            return false;
        }
        let Some(snap_arc) = self.latest_snapshot.as_ref().map(Arc::clone) else {
            return false;
        };
        let pad_x = (viewport.draw_rect.width() * 0.18).clamp(8.0, 110.0);
        let pad_y = (viewport.draw_rect.height() * 0.06).clamp(6.0, 42.0);
        let callback_rect = viewport
            .draw_rect
            .expand2(vec2(pad_x, pad_y))
            .intersect(viewport.clip_rect);
        if callback_rect.width() < 4.0 || callback_rect.height() < 4.0 {
            return false;
        }

        let cw = snap_arc.canvas_w as f32;
        let ch = snap_arc.canvas_h as f32;
        let fit_scale = (callback_rect.width() / cw).min(callback_rect.height() / ch);
        let target_scale = (viewport.draw_rect.width() / cw).min(viewport.draw_rect.height() / ch);
        let pip_boost = if viewport.is_pip { 1.18 } else { 1.0 };
        let zoom = if fit_scale > 1e-5 {
            ((target_scale / fit_scale) * pip_boost).clamp(0.05, 16.0)
        } else {
            pip_boost
        };
        let offset = viewport.draw_rect.center() - callback_rect.center();
        let pip_shift_y = if viewport.is_pip {
            viewport.draw_rect.height() * 0.10
        } else {
            0.0
        };
        let pan_logical = [offset.x, offset.y + pip_shift_y];

        let renderer_arc = Arc::clone(&self.gl_renderer);
        let err_arc = Arc::clone(&self.gl_error);
        let vram_arc = Arc::clone(&self.vram_bytes);

        let callback = egui::PaintCallback {
            rect: callback_rect,
            callback: Arc::new(eframe::egui_glow::CallbackFn::new(
                move |info, gl_painter| {
                    let gl = gl_painter.gl();
                    let vp = info.viewport_in_pixels();
                    let gl_vp = StageGlViewport {
                        x: vp.left_px,
                        y: vp.from_bottom_px,
                        width: vp.width_px,
                        height: vp.height_px,
                    };
                    if !gl_vp.is_valid() {
                        return;
                    }
                    let Ok(mut guard) = renderer_arc.lock() else {
                        return;
                    };
                    if guard.is_none() {
                        match unsafe { PluginGlowRenderer::new(gl) } {
                            Ok(r) => *guard = Some(r),
                            Err(err) => {
                                if let Ok(mut slot) = err_arc.lock() {
                                    *slot = Some(err);
                                }
                                return;
                            }
                        }
                    }
                    if let Some(renderer) = guard.as_mut() {
                        let pan_px = [
                            pan_logical[0] * info.pixels_per_point,
                            pan_logical[1] * info.pixels_per_point,
                        ];
                        match unsafe {
                            renderer.render_snapshot(gl, &snap_arc, gl_vp, pan_px, zoom)
                        } {
                            Ok(vram) => vram_arc.store(vram, Ordering::Release),
                            Err(err) => {
                                if let Ok(mut slot) = err_arc.lock() {
                                    *slot = Some(err);
                                }
                            }
                        }
                    }
                },
            )),
        };

        painter.add(callback);
        true
    }

    fn trigger_motion(&mut self, motion_id: &str) -> bool {
        let trimmed = motion_id.trim();
        if trimmed.is_empty() {
            return false;
        }
        unsafe {
            let Some(func) = (*self.plugin_box.vtable).trigger_motion else {
                return false;
            };
            func(
                self.plugin_box.instance,
                trimmed.as_bytes().as_ptr(),
                trimmed.len(),
            ) == 0
        }
    }

    fn hit_test_and_interact(&mut self, nx: f32, ny: f32) -> Option<StageHitOutcome> {
        if !nx.is_finite() || !ny.is_finite() {
            return None;
        }
        unsafe {
            let func = (*self.plugin_box.vtable).hit_test?;
            let mut buf = [0u8; 128];
            let written = func(
                self.plugin_box.instance,
                nx,
                ny,
                buf.as_mut_ptr(),
                buf.len(),
            );
            if written == 0 || written > buf.len() {
                return None;
            }
            let id = String::from_utf8_lossy(&buf[..written]).trim().to_string();
            if id.is_empty() {
                return None;
            }
            Some(StageHitOutcome {
                label: id.clone(),
                region_id: id,
                motion_id: None,
                whisper: None,
            })
        }
    }

    fn take_gl_cleanup(&mut self) -> Option<Box<dyn FnOnce(&glow::Context) + Send + 'static>> {
        let renderer = self.gl_renderer.lock().ok()?.take()?;
        Some(Box::new(move |gl: &glow::Context| {
            renderer.destroy(gl);
        }))
    }

    fn destroy_gl(&mut self, gl: &glow::Context) {
        if let Ok(mut guard) = self.gl_renderer.lock() {
            if let Some(r) = guard.take() {
                r.destroy(gl);
            }
        }
    }
}

fn discover_companion_plugin_dll(model_path: &Path) -> Option<PathBuf> {
    if let Ok(env_dll) = env::var("AGENT_SOUL_STAGE_PLUGIN_DLL") {
        let p = PathBuf::from(env_dll.trim());
        if verify_path_no_symlink(&p).is_ok_and(|m| m.is_file()) {
            return Some(p);
        }
    }
    let parent = model_path.parent().unwrap_or_else(|| Path::new("."));
    for cand in [
        parent.join("soul_stage_plugin_v1.dll"),
        parent.join("soul_stage_moc3.dll"),
        parent.join("soul_stage_inox2d.dll"),
        parent.join("plugins").join("soul_stage_plugin_v1.dll"),
    ] {
        if verify_path_no_symlink(&cand).is_ok_and(|m| m.is_file()) {
            return Some(cand);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    static MOCK_DESTROY_COUNT: AtomicUsize = AtomicUsize::new(0);

    struct MockPluginInstance {
        tex_rgba: [u8; 16], // 2x2 RGBA8
        verts: [PluginVertexV1; 4],
        indices: [u32; 9], // 含 1 个故意越界的三角形索引用于测试安全过滤
        cmds: [PluginDrawCmdV1; 1],
        tex_desc: [PluginTextureDescV1; 1],
        last_motion: String,
    }

    unsafe extern "C" fn mock_create(_path_ptr: *const u8, _path_len: usize) -> *mut c_void {
        let mut boxed = Box::new(MockPluginInstance {
            tex_rgba: [
                200, 120, 80, 128, 255, 255, 255, 255, 0, 0, 0, 0, 50, 150, 220, 255,
            ],
            verts: [
                PluginVertexV1 {
                    pos: [0.0, 0.0],
                    uv: [0.0, 0.0],
                },
                PluginVertexV1 {
                    pos: [0.0, 100.0],
                    uv: [0.0, 1.0],
                },
                PluginVertexV1 {
                    pos: [100.0, 0.0],
                    uv: [1.0, 0.0],
                },
                PluginVertexV1 {
                    pos: [100.0, 100.0],
                    uv: [1.0, 1.0],
                },
            ],
            indices: [0, 1, 2, 2, 1, 3, 0, 99, 1],
            cmds: [PluginDrawCmdV1 {
                texture_id: 1,
                blend_mode: PLUGIN_BLEND_NORMAL,
                opacity: 1.0,
                multiply_rgb: [1.0, 1.0, 1.0],
                screen_rgb: [0.0, 0.0, 0.0],
                vertex_offset: 0,
                vertex_count: 4,
                index_offset: 0,
                index_count: 9,
                mask_cmd_index: -1,
                invert_mask: 0,
            }],
            tex_desc: [PluginTextureDescV1 {
                texture_id: 1,
                width: 2,
                height: 2,
                premultiplied: 0,
                revision: 1,
                rgba_ptr: std::ptr::null(),
                rgba_len: 16,
            }],
            last_motion: String::new(),
        });
        boxed.tex_desc[0].rgba_ptr = boxed.tex_rgba.as_ptr();
        Box::into_raw(boxed) as *mut c_void
    }

    unsafe extern "C" fn mock_destroy(ptr: *mut c_void) {
        if !ptr.is_null() {
            MOCK_DESTROY_COUNT.fetch_add(1, Ordering::SeqCst);
            unsafe {
                drop(Box::from_raw(ptr as *mut MockPluginInstance));
            }
        }
    }

    unsafe extern "C" fn mock_step(
        ptr: *mut c_void,
        input: *const PluginFrameInputV1,
        out: *mut PluginDrawListV1,
    ) -> i32 {
        let inst = unsafe { &mut *(ptr as *mut MockPluginInstance) };
        let inp = unsafe { &*input };
        inst.verts[0].pos[0] = inp.gaze_x * 10.0;
        inst.tex_desc[0].rgba_ptr = inst.tex_rgba.as_ptr();
        unsafe {
            *out = PluginDrawListV1 {
                canvas_width: 512,
                canvas_height: 768,
                textures_ptr: inst.tex_desc.as_ptr(),
                textures_len: 1,
                vertices_ptr: inst.verts.as_ptr(),
                vertices_len: 4,
                indices_ptr: inst.indices.as_ptr(),
                indices_len: 9,
                cmds_ptr: inst.cmds.as_ptr(),
                cmds_len: 1,
            };
        }
        0
    }

    unsafe extern "C" fn mock_motion(ptr: *mut c_void, m_ptr: *const u8, m_len: usize) -> i32 {
        let inst = unsafe { &mut *(ptr as *mut MockPluginInstance) };
        let s = unsafe { std::slice::from_raw_parts(m_ptr, m_len) };
        inst.last_motion = String::from_utf8_lossy(s).to_string();
        0
    }

    unsafe extern "C" fn mock_hit(
        _ptr: *mut c_void,
        nx: f32,
        ny: f32,
        out_buf: *mut u8,
        out_cap: usize,
    ) -> usize {
        if nx > 0.3 && nx < 0.7 && ny < 0.3 {
            let tag = b"head_crown";
            let n = tag.len().min(out_cap);
            unsafe {
                std::ptr::copy_nonoverlapping(tag.as_ptr(), out_buf, n);
            }
            n
        } else {
            0
        }
    }

    static MOCK_PLUGIN_NAME: &[u8] = b"mock-cleanroom-plugin-v1";
    static MOCK_VTABLE: SoulStagePluginVTableV1 = SoulStagePluginVTableV1 {
        abi_version: SOUL_STAGE_ABI_VERSION_V1,
        plugin_name_utf8: MOCK_PLUGIN_NAME.as_ptr(),
        plugin_name_len: MOCK_PLUGIN_NAME.len(),
        create_instance: mock_create,
        destroy_instance: mock_destroy,
        step_and_build_draw_list: mock_step,
        trigger_motion: Some(mock_motion),
        hit_test: Some(mock_hit),
    };

    #[test]
    fn test_clean_room_c_abi_vtable_drawlist_sanitization_and_raii_drop() {
        let before = MOCK_DESTROY_COUNT.load(Ordering::SeqCst);
        {
            let mut actor = ExternalSlotActor::from_static_vtable(
                &MOCK_VTABLE,
                Path::new("abyssal_mascot.moc3"),
            )
            .expect("instantiate mock C-ABI plugin");

            assert_eq!(actor.kind(), ActorKind::ExternalPlugin);
            assert_eq!(actor.display_name(), "mock-cleanroom-plugin-v1");
            assert_eq!(actor.canvas_size(), [512, 768]);
            assert_eq!(actor.sanitized_cmd_count(), 1);
            assert!(actor.last_step_error().is_none());

            // 验证越界三角形索引 (0, 99, 1) 已被安全剔除，合法 2 个三角形 (6 个索引) 被保留
            let snap = actor.latest_snapshot.as_ref().unwrap();
            assert_eq!(snap.cmds[0].indices, vec![0, 1, 2, 2, 1, 3]);
            // 验证 Straight RGBA8 第 0 像素 [200, 120, 80, 128] 已被主程序自动预乘为 [100, 60, 40, 128]
            assert_eq!(&snap.textures[0].premul_rgba[0..4], &[100, 60, 40, 128]);

            let input = StageAffectiveInput {
                frame_id: 3,
                dt: 1.0 / 60.0,
                gaze_xy: [0.5, -0.2],
                ..Default::default()
            };
            actor.step(&input);
            let snap2 = actor.latest_snapshot.as_ref().unwrap();
            assert!((snap2.cmds[0].vertices_xyuv[0] - 5.0).abs() < 1e-4);

            assert!(actor.trigger_motion("wave_hello"));
            let hit = actor
                .hit_test_and_interact(0.5, 0.15)
                .expect("hit head_crown");
            assert_eq!(hit.region_id, "head_crown");
        }
        let after = MOCK_DESTROY_COUNT.load(Ordering::SeqCst);
        assert_eq!(
            after,
            before + 1,
            "Drop must invoke destroy_instance exactly once"
        );
    }
}
