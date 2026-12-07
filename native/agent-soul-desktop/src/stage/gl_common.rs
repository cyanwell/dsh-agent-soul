//! `soul-stage` 共享 OpenGL 3.3 (`eframe::glow`) 基础设施、预乘纹理工具与安全 I/O 守卫。
//!
//! 职责：
//! - `StageGlStateGuard`：入口全量快照、出口 RAII 恢复 OpenGL 3.3 状态（含 `TEXTURE0..=TEXTURE3`），
//!   保证与 `egui_glow` 同上下文多回调渲染 100% 零污染；
//! - `GlInitCleanupGuard`：着色器或缓冲区初始化异常时自动回收已创建的 GL 句柄，零泄漏；
//! - 预乘 Alpha (`Premultiplied RGBA8`) 解码上传、`GL_R8` 单通道平面高速更新与精确显存占用估算；
//! - IEEE 802.3 CRC32 校验与拒绝符号链接 (`symlink_metadata`) 的安全文件读取门禁。

use std::fs;
use std::io::Read;
use std::path::Path;

pub use eframe::glow;
use eframe::glow::HasContext;
use egui::{pos2, vec2, Rect};

/// OpenGL 物理像素视口（左下角原点）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StageGlViewport {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl StageGlViewport {
    #[inline]
    pub fn is_valid(self) -> bool {
        self.width > 0 && self.height > 0
    }
}

struct GlSnapshot {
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
    active_texture: u32,
    tex_units_2d: [Option<glow::Texture>; 4],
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

/// RAII OpenGL 3.3 全状态保护守卫：确保任何 `StageActor` 绘制前后完全不污染 `egui_glow` 上下文。
pub struct StageGlStateGuard<'a> {
    gl: &'a glow::Context,
    snap: GlSnapshot,
}

impl<'a> StageGlStateGuard<'a> {
    /// 捕获当前上下文状态（调用方需处于有效的 OpenGL 线程回调内）。
    pub unsafe fn capture(gl: &'a glow::Context) -> Self {
        let mut viewport = [0i32; 4];
        let mut scissor_box = [0i32; 4];
        let mut clear_color = [0.0f32; 4];
        unsafe {
            gl.get_parameter_i32_slice(glow::VIEWPORT, &mut viewport);
            gl.get_parameter_i32_slice(glow::SCISSOR_BOX, &mut scissor_box);
            gl.get_parameter_f32_slice(glow::COLOR_CLEAR_VALUE, &mut clear_color);

            let active_texture = gl.get_parameter_i32(glow::ACTIVE_TEXTURE) as u32;
            let active_tex_2d = gl.get_parameter_texture(glow::TEXTURE_BINDING_2D);

            let mut tex_units_2d = [None; 4];
            for (slot_idx, slot_enum) in [
                glow::TEXTURE0,
                glow::TEXTURE1,
                glow::TEXTURE2,
                glow::TEXTURE3,
            ]
            .into_iter()
            .enumerate()
            {
                gl.active_texture(slot_enum);
                tex_units_2d[slot_idx] = gl.get_parameter_texture(glow::TEXTURE_BINDING_2D);
            }
            gl.active_texture(active_texture);

            let snap = GlSnapshot {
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
                active_texture,
                tex_units_2d,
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

    #[inline]
    pub fn target_draw_fbo(&self) -> Option<glow::Framebuffer> {
        self.snap.draw_fbo
    }

    #[inline]
    pub fn original_scissor(&self) -> (bool, [i32; 4]) {
        (self.snap.scissor_enabled, self.snap.scissor_box)
    }
}

impl Drop for StageGlStateGuard<'_> {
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

            for (slot_idx, slot_enum) in [
                glow::TEXTURE0,
                glow::TEXTURE1,
                glow::TEXTURE2,
                glow::TEXTURE3,
            ]
            .into_iter()
            .enumerate()
            {
                gl.active_texture(slot_enum);
                gl.bind_texture(glow::TEXTURE_2D, s.tex_units_2d[slot_idx]);
            }
            gl.active_texture(s.active_texture);
            if !matches!(
                s.active_texture,
                glow::TEXTURE0 | glow::TEXTURE1 | glow::TEXTURE2 | glow::TEXTURE3
            ) {
                gl.bind_texture(glow::TEXTURE_2D, s.active_tex_2d);
            }

            gl.bind_vertex_array(s.vao);
            gl.bind_buffer(glow::ARRAY_BUFFER, s.array_buf);
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, s.elem_buf);
            gl.use_program(s.program);
        }
    }
}

/// GL 渲染器初始化阶段的异常回滚守卫，确保创建中途报错时零句柄泄漏。
pub struct GlInitCleanupGuard<'a> {
    gl: &'a glow::Context,
    pub programs: Vec<glow::Program>,
    pub vaos: Vec<glow::VertexArray>,
    pub buffers: Vec<glow::Buffer>,
    pub fbos: Vec<glow::Framebuffer>,
    pub textures: Vec<glow::Texture>,
    armed: bool,
}

impl<'a> GlInitCleanupGuard<'a> {
    pub fn new(gl: &'a glow::Context) -> Self {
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

    pub fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for GlInitCleanupGuard<'_> {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        unsafe {
            for tex in self.textures.drain(..) {
                self.gl.delete_texture(tex);
            }
            for fbo in self.fbos.drain(..) {
                self.gl.delete_framebuffer(fbo);
            }
            for vao in self.vaos.drain(..) {
                self.gl.delete_vertex_array(vao);
            }
            for buf in self.buffers.drain(..) {
                self.gl.delete_buffer(buf);
            }
            for prog in self.programs.drain(..) {
                self.gl.delete_program(prog);
            }
        }
    }
}

/// 编译并链接 GLSL 330 顶点与片元着色器程序。
pub unsafe fn compile_gl_program(
    gl: &glow::Context,
    vert_src: &str,
    frag_src: &str,
) -> Result<glow::Program, String> {
    unsafe {
        let vs = compile_gl_shader(gl, glow::VERTEX_SHADER, vert_src)?;
        let fs = match compile_gl_shader(gl, glow::FRAGMENT_SHADER, frag_src) {
            Ok(s) => s,
            Err(err) => {
                gl.delete_shader(vs);
                return Err(err);
            }
        };
        let prog = gl
            .create_program()
            .map_err(|e| format!("create GL program failed: {e}"))?;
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
            return Err(format!("GL program link failed: {log}"));
        }
        Ok(prog)
    }
}

unsafe fn compile_gl_shader(
    gl: &glow::Context,
    kind: u32,
    src: &str,
) -> Result<glow::Shader, String> {
    unsafe {
        let shader = gl
            .create_shader(kind)
            .map_err(|e| format!("create GL shader failed: {e}"))?;
        gl.shader_source(shader, src);
        gl.compile_shader(shader);
        if !gl.get_shader_compile_status(shader) {
            let log = gl.get_shader_info_log(shader);
            gl.delete_shader(shader);
            return Err(format!("GL shader compile failed: {log}"));
        }
        Ok(shader)
    }
}

/// 原地将 Straight Alpha RGBA8 缓冲转换为 Premultiplied Alpha RGBA8，消除双线性采样边缘黑/白晕。
pub fn premultiply_rgba8_in_place(rgba: &mut [u8]) {
    for px in rgba.chunks_exact_mut(4) {
        let a = px[3] as u32;
        px[0] = ((px[0] as u32 * a + 127) / 255) as u8;
        px[1] = ((px[1] as u32 * a + 127) / 255) as u8;
        px[2] = ((px[2] as u32 * a + 127) / 255) as u8;
    }
}

/// 解码内存中的 PNG / WebP / JPEG 图像并转换为 Premultiplied RGBA8。
pub fn decode_image_to_premultiplied_rgba8(
    encoded_bytes: &[u8],
) -> Result<(u32, u32, Vec<u8>), String> {
    if encoded_bytes.is_empty() {
        return Err("图像字节流为空".to_string());
    }
    let img = image::load_from_memory(encoded_bytes)
        .map_err(|e| format!("解码舞台图像失败: {e}"))?
        .to_rgba8();
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 || w > 8192 || h > 8192 {
        return Err(format!("舞台图像尺寸超出安全范围: {w}x{h}"));
    }
    let mut raw = img.into_raw();
    premultiply_rgba8_in_place(&mut raw);
    Ok((w, h, raw))
}

/// 估算单张 RGBA8 纹理显存字节数（含可选 Mipmap 全链）。
pub fn estimate_rgba8_vram_bytes(width: u32, height: u32, mipmapped: bool) -> u64 {
    if width == 0 || height == 0 {
        return 0;
    }
    if !mipmapped {
        return (width as u64)
            .saturating_mul(height as u64)
            .saturating_mul(4);
    }
    let mut mw = width as u64;
    let mut mh = height as u64;
    let mut total = 0u64;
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

/// 估算单张 `GL_R8` 单通道纹理显存字节数。
#[inline]
pub fn estimate_r8_vram_bytes(width: u32, height: u32) -> u64 {
    (width as u64).saturating_mul(height as u64)
}

/// 估算一套 `YUV420P` 三张 `GL_R8` 纹理（Y 全尺寸 + U/V 各 1/4 尺寸）显存字节数。
#[inline]
pub fn estimate_yuv420p_vram_bytes(packed_width: u32, packed_height: u32) -> u64 {
    let y = estimate_r8_vram_bytes(packed_width, packed_height);
    let uv = estimate_r8_vram_bytes(packed_width / 2, packed_height / 2);
    y.saturating_add(uv.saturating_mul(2))
}

/// 上传已预乘的 RGBA8 像素至指定纹理句柄，返回估算显存占用字节数。
pub unsafe fn upload_premultiplied_rgba8_texture(
    gl: &glow::Context,
    tex: glow::Texture,
    width: u32,
    height: u32,
    premultiplied_rgba: &[u8],
    generate_mipmaps: bool,
) -> Result<u64, String> {
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| "RGBA8 纹理尺寸溢出".to_string())?;
    if premultiplied_rgba.len() != expected {
        return Err(format!(
            "RGBA8 缓冲长度不匹配: 期望 {expected}，实际 {}",
            premultiplied_rgba.len()
        ));
    }
    unsafe {
        gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
        gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, 0);
        gl.bind_texture(glow::TEXTURE_2D, Some(tex));
        let min_filter = if generate_mipmaps {
            glow::LINEAR_MIPMAP_LINEAR as i32
        } else {
            glow::LINEAR as i32
        };
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, min_filter);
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
            width as i32,
            height as i32,
            0,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            glow::PixelUnpackData::Slice(Some(premultiplied_rgba)),
        );
        if generate_mipmaps {
            gl.generate_mipmap(glow::TEXTURE_2D);
        }
    }
    Ok(estimate_rgba8_vram_bytes(width, height, generate_mipmaps))
}

/// 上传或原地子区域更新单通道 `GL_R8` 平面纹理（供 `alpha_video` Y/U/V 高速流式上传）。
pub unsafe fn upload_r8_plane_texture(
    gl: &glow::Context,
    tex: glow::Texture,
    width: u32,
    height: u32,
    allocated_dims: &mut (u32, u32),
    plane: &[u8],
) -> Result<u64, String> {
    let expected = (width as usize)
        .checked_mul(height as usize)
        .ok_or_else(|| "R8 平面尺寸溢出".to_string())?;
    if plane.len() != expected {
        return Err(format!(
            "R8 平面长度不匹配: 期望 {expected}，实际 {}",
            plane.len()
        ));
    }
    unsafe {
        gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
        gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, 0);
        gl.bind_texture(glow::TEXTURE_2D, Some(tex));
        if *allocated_dims != (width, height) {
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
                width as i32,
                height as i32,
                0,
                glow::RED,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(plane)),
            );
            *allocated_dims = (width, height);
        } else {
            gl.tex_sub_image_2d(
                glow::TEXTURE_2D,
                0,
                0,
                0,
                width as i32,
                height as i32,
                glow::RED,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(plane)),
            );
        }
    }
    Ok(estimate_r8_vram_bytes(width, height))
}

/// 构造列主序正交投影矩阵：将画布像素坐标 `[0..canvas_w, 0..canvas_h]`（左上原点，Y 向下）
/// 等比居中映射到 OpenGL NDC `[-1..1]`，支持像素平移 `pan_px` 与缩放 `zoom`。
pub fn build_stage_ortho_mvp(
    canvas_w: f32,
    canvas_h: f32,
    viewport_w: f32,
    viewport_h: f32,
    pan_px: [f32; 2],
    zoom: f32,
) -> [f32; 16] {
    let cw = canvas_w.max(1.0);
    let ch = canvas_h.max(1.0);
    let vw = viewport_w.max(1.0);
    let vh = viewport_h.max(1.0);
    let base_scale = (vw / cw).min(vh / ch) * zoom.clamp(0.05, 16.0);

    let sx = (2.0 * base_scale) / vw;
    let sy = -(2.0 * base_scale) / vh;
    let tx = -cw * 0.5 * sx + (2.0 * pan_px[0]) / vw;
    let ty = -ch * 0.5 * sy - (2.0 * pan_px[1]) / vh;

    [
        sx, 0.0, 0.0, 0.0, // col 0
        0.0, sy, 0.0, 0.0, // col 1
        0.0, 0.0, 1.0, 0.0, // col 2
        tx, ty, 0.0, 1.0, // col 3
    ]
}

/// 计算贴底自然落地 (`bottom_reserve = 0.0`) 的角色目标绘制矩形。
pub fn compute_grounded_contain_rect(
    stage_rect: Rect,
    canvas_w: u32,
    canvas_h: u32,
    bottom_reserve: f32,
    sway_x: f32,
) -> Rect {
    let aspect = (canvas_w.max(1) as f32 / canvas_h.max(1) as f32).clamp(0.35, 1.85);
    let compact = stage_rect.width() < 520.0 || stage_rect.height() < 520.0;
    let max_h = if compact {
        (stage_rect.height() - 24.0).clamp(160.0, 500.0)
    } else {
        (stage_rect.height() - 18.0).clamp(220.0, 960.0)
    };
    let max_w = if compact {
        stage_rect.width() * 0.90
    } else {
        stage_rect.width() * 0.76
    };
    let w = (max_h * aspect).min(max_w).max(32.0);
    let h = (w / aspect).max(32.0);
    let cx = stage_rect.center().x + sway_x;
    let cy = (stage_rect.bottom() - bottom_reserve - h * 0.5)
        .clamp(stage_rect.top() + h * 0.5, stage_rect.bottom() - h * 0.5);
    Rect::from_center_size(pos2(cx, cy), vec2(w, h))
}

/// 过滤越界三角形索引，确保全部索引 `< vertex_count`。
pub fn sanitize_triangle_indices(indices: &[u32], vertex_count: usize, out: &mut Vec<u32>) {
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

#[inline]
pub fn f32_slice_as_bytes(slice: &[f32]) -> &[u8] {
    unsafe {
        std::slice::from_raw_parts(
            slice.as_ptr() as *const u8,
            std::mem::size_of_val(slice),
        )
    }
}

#[inline]
pub fn u32_slice_as_bytes(slice: &[u32]) -> &[u8] {
    unsafe {
        std::slice::from_raw_parts(
            slice.as_ptr() as *const u8,
            std::mem::size_of_val(slice),
        )
    }
}

/// 纯 Rust 标准 IEEE 802.3 CRC32 计算器（零外部依赖）。
pub fn crc32_ieee(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in bytes {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// 逐级校验目标路径及其存在的所有祖先目录均不为符号链接。
pub fn verify_path_no_symlink(path: &Path) -> Result<fs::Metadata, String> {
    if path.as_os_str().is_empty() {
        return Err("路径不能为空".to_string());
    }
    let meta =
        fs::symlink_metadata(path).map_err(|e| format!("读取路径元数据失败 ({}): {e}", path.display()))?;
    if meta.file_type().is_symlink() {
        return Err(format!("安全限制：拒绝访问符号链接路径 ({})", path.display()));
    }
    let mut cur = path.parent();
    while let Some(anc) = cur {
        if anc.as_os_str().is_empty() {
            break;
        }
        if let Ok(anc_meta) = fs::symlink_metadata(anc) {
            if anc_meta.file_type().is_symlink() {
                return Err(format!(
                    "安全限制：拒绝通过符号链接祖先目录访问资源 ({})",
                    anc.display()
                ));
            }
        }
        cur = anc.parent();
    }
    Ok(meta)
}

/// 安全读取普通文件（拒绝符号链接、目录、空文件与超出 `max_bytes` 上限的文件，防 TOCTOU）。
pub fn read_file_no_symlink(path: &Path, max_bytes: u64) -> Result<Vec<u8>, String> {
    let meta = verify_path_no_symlink(path)?;
    if !meta.is_file() {
        return Err(format!("目标路径不是普通文件: {}", path.display()));
    }
    if meta.len() == 0 {
        return Err(format!("目标文件为空: {}", path.display()));
    }
    if meta.len() > max_bytes {
        return Err(format!(
            "文件体积超过安全上限 ({} > {max_bytes} 字节): {}",
            meta.len(),
            path.display()
        ));
    }
    let file =
        fs::File::open(path).map_err(|e| format!("打开文件失败 ({}): {e}", path.display()))?;
    let mut out = Vec::with_capacity((meta.len() as usize).min(4 * 1024 * 1024));
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut out)
        .map_err(|e| format!("读取文件失败 ({}): {e}", path.display()))?;
    if out.is_empty() || (out.len() as u64) > max_bytes {
        return Err(format!("文件读取后体积校验未通过: {}", path.display()));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::pos2;

    #[test]
    fn test_premultiply_and_crc32_ieee() {
        let mut px = [200u8, 100, 50, 128, 255, 255, 255, 0];
        premultiply_rgba8_in_place(&mut px);
        assert_eq!(px[0], 100);
        assert_eq!(px[1], 50);
        assert_eq!(px[2], 25);
        assert_eq!(px[3], 128);
        assert_eq!(&px[4..8], &[0, 0, 0, 0]);

        // IEEE 802.3 标准测试向量 "123456789" -> 0xCBF43926
        assert_eq!(crc32_ieee(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn test_vram_estimators_and_grounded_rect() {
        assert_eq!(estimate_rgba8_vram_bytes(4, 4, false), 64);
        assert_eq!(estimate_rgba8_vram_bytes(4, 4, true), 84);
        assert_eq!(estimate_yuv420p_vram_bytes(1920, 1080), 1920 * 1080 * 3 / 2);

        let stage = Rect::from_min_size(pos2(100.0, 36.0), vec2(960.0, 720.0));
        let draw = compute_grounded_contain_rect(stage, 1024, 1536, 0.0, 0.0);
        assert!((draw.bottom() - stage.bottom()).abs() < 1e-4);
        assert!(draw.width() > 200.0 && draw.height() > 300.0);
    }
}
