//! `soul_gfx` —— AgentSoulNative 纯 Rust 原生 OpenGL 3.3 (`glow`) UI 图形引擎。
//!
//! 核心能力矩阵：
//! 1. **Single-Pass 万能 SDF 着色器 (`shaders.rs`)**：单通完成圆角矩形 / 非对称四角 45° 斜切 / 六边形棱镜 +
//!    外扩物理柔和阴影 + 垂直渐变 + L1/L2 模糊液态折射采样 + 左侧 `3px` 抗锯齿色柱（内部 SDF 裁切零穿帮）+
//!    外 `1px / 0.5px` 描边 + 内缩双细线（`AstrolabeLattice` 香槟金双框）+ 迎光高光扫光 + 3% 微噪点；
//! 2. **8-bit 硬件 GL Stencil 栈式异形裁切 (`stencil.rs`)**：启动单次探测 `STENCIL_BITS >= 8` 缓存（日常每帧
//!    **0 次 `glGetIntegerv`**），令任意 `egui` 文本/图片/图表自动享受像素级 45°/六边形裁切；
//! 3. **双层脏区缓存 Dual-Kawase 真毛玻璃 (`blur_cache.rs`)**：L1 静态舞台模糊日常 60fps 零 FBO 切换，
//!    L2 Cinema Rack Focus 模态首帧 `blit_framebuffer` 景深快照；
//! 4. **无头测试 / 非 GL 高精多边形无感回退 (`fallback_cpu.rs`)** 与 **八曜纯矢量仪轨库 (`stage_widgets.rs`)**。

pub mod aesthetics;
pub mod batch;
pub mod blur_cache;
pub mod fallback_cpu;
pub mod gl_state;
pub mod shaders;
pub mod stage_widgets;
pub mod stencil;

#[allow(unused_imports)]
pub use aesthetics::{
    paint_horizon_event_horizon_backdrop, paint_mood_border_beam, paint_p3r_diagonal_wipe,
    paint_rack_focus_scrim, MoodBeamState,
};
#[allow(unused_imports)]
pub use blur_cache::{
    bump_modal_rack_focus_epoch, ensure_l1_stage_backdrop_blur, paint_rack_focus_backdrop,
    paint_rack_focus_backdrop_alpha, purge_gl_blur_caches_on_next_frame, L1BlurKey,
};
pub use stencil::with_sdf_clipped_surface;

use crate::theme::{palette, ThemePalette};
use batch::SharedQuadGeometry;
use blur_cache::{reset_l1_submitted_hash, BlurPyramid};
use eframe::glow::{self, HasContext};
use egui::layers::ShapeIdx;
use egui::{vec2, Color32, PaintCallbackInfo, Painter, Pos2, Rect, Shape, Vec2};
use gl_state::{
    cached_has_8bit_stencil, is_gl_ready, mark_gl_pipeline_failed, set_gl_backend_present,
    FastCallbackGuard,
};
use shaders::SoulGfxPrograms;
use std::sync::{Arc, Mutex};

/// 万能 SDF 表面几何轮廓枚举。
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ClipShape {
    /// 圆角矩形（如 02 液璃 20px / 04 鲸歌 16px / 03 宣纸 6px / 08 手账 12px）
    RoundedRect { radius: f32 },
    /// 四角独立 45° 斜切八边形 `[top_left, top_right, bottom_right, bottom_left]`（01 棱镜 / 09 星象）
    Chamfer45 { corners: [f32; 4] },
    /// 对称六边形棱镜（`pointy_top = true` 尖顶 / `false` 平顶）
    Hexagon { pointy_top: bool },
}

impl ClipShape {
    /// 根据当前皮肤 `ThemePalette` 自动推导对应的标准表面几何形态。
    #[inline]
    pub fn from_palette(tp: &ThemePalette, radius_override: Option<f32>) -> Self {
        if tp.use_chamfer {
            let c = tp.chamfer_corners;
            if c.iter().any(|&v| v > 0.25) {
                Self::Chamfer45 { corners: c }
            } else {
                let d = tp.chamfer_px.max(4.0);
                Self::Chamfer45 {
                    corners: [d, d, d, d],
                }
            }
        } else {
            let r = radius_override.unwrap_or(tp.card_radius).max(0.0);
            Self::RoundedRect { radius: r }
        }
    }
}

/// 离屏模糊纹理折射采样源选择。
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlurSourceLayer {
    None,
    /// L1 静态舞台背景 Dual-Kawase 模糊纹理
    L1StageBackdrop,
    /// L2 模态 Cinema Rack Focus 景深快照模糊纹理
    L2ModalRackFocus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SdfSurfacePassMode {
    AllInOne,
    ShadowAndFillOnly,
    BorderAndRimOnly,
}

/// `soul_gfx` Single-Pass 万能 SDF 表面完整光学描述体。
#[derive(Debug, Clone, Copy)]
pub struct SdfSurfaceStyle {
    pub shape: ClipShape,
    pub fill_top: Color32,
    pub fill_bottom: Color32,
    pub border_color: Color32,
    pub border_color_alt: Color32,
    pub border_width: f32,
    pub dual_rail_glow: f32,
    pub double_border_inset: f32,
    pub double_border_color: Color32,
    pub left_bar_color: Color32,
    pub left_bar_width: f32,
    pub shadow_color: Color32,
    pub shadow_blur: f32,
    pub shadow_offset: Vec2,
    pub specular_rim: Color32,
    pub accent_color: Color32,
    pub shimmer_strength: f32,
    pub mouse_pos: Option<Pos2>,
    pub refraction_strength: f32,
    pub blur_layer: BlurSourceLayer,
    pub noise_amount: f32,
    pub is_light: bool,
}

impl SdfSurfaceStyle {
    /// 从当前 `ThemePalette` 一键派生与八曜皮肤 100% 同步的 SDF 光学卡片样式。
    pub fn from_theme(
        tp: &ThemePalette,
        radius_override: Option<f32>,
        base_fill: Option<Color32>,
        accent: Option<Color32>,
        left_bar: Option<Color32>,
        top_shimmer: bool,
        mouse_pos: Option<Pos2>,
    ) -> Self {
        let shape = ClipShape::from_palette(tp, radius_override);
        let accent_col = accent.unwrap_or(tp.accent_primary);
        let raw_fill = base_fill.unwrap_or_else(|| {
            if let Some(acc) = accent {
                palette::mix_color(
                    tp.bg_glass_strong,
                    acc,
                    if tp.is_light { 0.022 } else { 0.042 },
                    tp.bg_glass_strong.a(),
                )
            } else {
                tp.bg_glass_strong
            }
        });
        let [_, _, _, raw_a] = raw_fill.to_srgba_unmultiplied();
        let min_frosted_a = if tp.is_light { 228_u8 } else { 196_u8 };
        let fa = raw_a.max(min_frosted_a);
        let fill_top = if tp.is_light {
            palette::mix_color(
                palette::shift_rgb(raw_fill, 4, 4, 3, fa),
                accent_col,
                0.020,
                fa,
            )
        } else {
            palette::mix_color(
                palette::shift_rgb(raw_fill, 6, 7, 10, fa),
                accent_col,
                0.042,
                fa,
            )
        };
        let fill_bottom = palette::shift_rgb(raw_fill, -3, -3, -2, fa);

        let near_mouse = mouse_pos.is_some();
        let border_base = if top_shimmer {
            palette::mix_color(
                tp.border_glass,
                tp.border_glow,
                0.32,
                if tp.is_light { 198 } else { 172 },
            )
        } else {
            tp.border_glass
        };
        let border_color = if accent.is_some() {
            palette::mix_color(
                border_base,
                accent_col,
                if near_mouse { 0.36 } else { 0.24 },
                if tp.is_light { 196 } else { 172 },
            )
        } else {
            border_base
        };

        let shadow_color = if tp.is_light {
            palette::mix_color(tp.text_primary, tp.bg_deep, 0.35, 34)
        } else {
            palette::with_alpha(tp.bg_deep, 128)
        };
        let (border_color_alt, dual_rail_glow) = match tp.id {
            crate::theme::ThemeId::GeminiStarcat if top_shimmer || accent.is_some() => {
                (palette::with_alpha(tp.accent_secondary, 168), 0.18)
            }
            crate::theme::ThemeId::P3rReload if top_shimmer || accent.is_some() => {
                (palette::with_alpha(tp.accent_primary, 184), 0.22)
            }
            crate::theme::ThemeId::HorizonVoid if top_shimmer => {
                (palette::with_alpha(tp.specular_rim, 148), 0.16)
            }
            crate::theme::ThemeId::HorizonPorcelain if top_shimmer => {
                (palette::with_alpha(tp.specular_rim, 232), 0.08)
            }
            _ => (Color32::TRANSPARENT, 0.0),
        };

        Self {
            shape,
            fill_top,
            fill_bottom,
            border_color,
            border_color_alt,
            border_width: tp.border_width,
            dual_rail_glow,
            double_border_inset: tp.double_border_inset,
            double_border_color: tp.decor_double_rim,
            left_bar_color: left_bar.unwrap_or(Color32::TRANSPARENT),
            left_bar_width: if left_bar.is_some() { 3.0 } else { 0.0 },
            shadow_color,
            shadow_blur: if tp.is_light { 10.0 } else { 14.0 },
            shadow_offset: vec2(0.0, if tp.is_light { 3.0 } else { 4.5 }),
            specular_rim: tp.specular_rim,
            accent_color: accent_col,
            shimmer_strength: if top_shimmer { 0.85 } else { 0.40 },
            mouse_pos,
            // LG-002 / ST-LG-5: 内层卡片默认关闭二次 L1 模糊与折射，改用高可读磨砂浮雕面
            // （暗色 alpha >= 196、亮色 >= 228 + 1px 发丝边 + 微妙顶棱高光）；
            // 仅最外层主舱 / 灵动岛显式调用 `with_outer_l1_glass` 开启单层 L1 模糊与 <= 0.06 轻折射。
            refraction_strength: 0.0,
            blur_layer: BlurSourceLayer::None,
            noise_amount: tp.noise_amount,
            is_light: tp.is_light,
        }
    }

    /// 仅供最外层主舱 / 悬浮灵动岛显式启用单层 L1 舞台背景模糊与 `<= 0.06` 轻折射（ST-LG-1 / LG-002）。
    #[allow(dead_code)]
    #[inline]
    pub fn with_outer_l1_glass(mut self, tp: &ThemePalette) -> Self {
        let clamped = tp.glass_refraction.clamp(0.0, 0.06);
        self.refraction_strength = clamped;
        self.blur_layer = if clamped > 0.02 {
            BlurSourceLayer::L1StageBackdrop
        } else {
            BlurSourceLayer::None
        };
        self
    }

    /// 链式启用双色对角光轨渐变描边与霓虹外辉光（左上 `alt` -> 右下 `border_color`）。
    #[inline]
    pub fn with_dual_rail(mut self, alt: Color32, glow: f32) -> Self {
        self.border_color_alt = alt;
        self.dual_rail_glow = glow.clamp(0.0, 2.0);
        self
    }
}

pub(crate) struct SoulGfxGlEngine {
    pub programs: SoulGfxPrograms,
    pub quad: SharedQuadGeometry,
    pub l1_pyramid: BlurPyramid,
    pub l1_cached_key: Option<L1BlurKey>,
    pub l2_pyramid: BlurPyramid,
    pub l2_cached_epoch: u64,
    pub l2_cached_size: [u32; 2],
}

impl SoulGfxGlEngine {
    unsafe fn new(gl: &glow::Context) -> Result<Self, String> {
        let programs = SoulGfxPrograms::compile_all(gl)?;
        let quad = match SharedQuadGeometry::create(gl) {
            Ok(q) => q,
            Err(e) => {
                programs.destroy(gl);
                return Err(e);
            }
        };
        Ok(Self {
            programs,
            quad,
            l1_pyramid: BlurPyramid::default(),
            l1_cached_key: None,
            l2_pyramid: BlurPyramid::default(),
            l2_cached_epoch: 0,
            l2_cached_size: [0, 0],
        })
    }

    unsafe fn destroy(mut self, gl: &glow::Context) {
        self.l1_pyramid.destroy(gl);
        self.l2_pyramid.destroy(gl);
        self.quad.destroy(gl);
        self.programs.destroy(gl);
    }
}

static GLOBAL_SOUL_GFX: Mutex<Option<SoulGfxGlEngine>> = Mutex::new(None);

/// 在 `AgentSoulApp::new(cc)` 中启用 `soul_gfx` OpenGL 3.3 硬件管线（首帧惰性编译着色器）。
pub fn enable_gl_if_present(cc: &eframe::CreationContext<'_>) -> bool {
    let ok = cc.gl.is_some();
    reset_l1_submitted_hash();
    set_gl_backend_present(ok);
    ok
}

/// 在 `eframe::App::on_exit(Some(gl))` 中安全销毁全部 `soul_gfx` Program、VAO、VBO 与离屏模糊金字塔 FBO。
pub fn destroy_gl_resources(gl: &glow::Context) {
    set_gl_backend_present(false);
    reset_l1_submitted_hash();
    if let Ok(mut guard) = GLOBAL_SOUL_GFX.lock() {
        if let Some(eng) = guard.take() {
            unsafe {
                eng.destroy(gl);
            }
        }
    }
}

#[allow(dead_code)]
#[inline]
pub fn is_gl_available() -> bool {
    is_gl_ready()
}

#[allow(dead_code)]
#[inline]
pub fn has_hardware_stencil() -> bool {
    cached_has_8bit_stencil().unwrap_or(false)
}

pub(crate) unsafe fn with_global_gl_engine<F>(gl: &glow::Context, f: F)
where
    F: FnOnce(&mut SoulGfxGlEngine),
{
    let Ok(mut guard) = GLOBAL_SOUL_GFX.lock() else {
        return;
    };
    if guard.is_none() {
        match SoulGfxGlEngine::new(gl) {
            Ok(eng) => *guard = Some(eng),
            Err(err) => {
                eprintln!("[soul-gfx] GL pipeline init fallback to CPU: {err}");
                mark_gl_pipeline_failed();
                return;
            }
        }
    }
    if let Some(eng) = guard.as_mut() {
        f(eng);
    }
}

#[inline]
pub(crate) fn shadow_pad_points(style: &SdfSurfaceStyle) -> f32 {
    let mut pad = if style.shadow_color.a() > 2 && style.shadow_blur > 0.5 {
        (style.shadow_blur * 1.15 + style.shadow_offset.x.abs().max(style.shadow_offset.y.abs()))
            .clamp(2.0, 28.0)
    } else {
        2.0
    };
    if style.dual_rail_glow > 0.01 {
        pad = pad.max(16.0);
    }
    pad
}

/// 构造 SDF 表面图元列表：
/// - GL 就绪时提交 Single-Pass 硬件着色器回调（当需要毛玻璃折射、45° 切角、六边形、双细线、色柱或鼠标悬停扫光时）；
/// - 无头测试或非 GL 环境自动回退至 `fallback_cpu` 高精多边形 Mesh。
pub fn build_sdf_surface_shapes(rect: Rect, style: &SdfSurfaceStyle) -> Vec<Shape> {
    if rect.width() < 2.0 || rect.height() < 2.0 {
        return Vec::new();
    }

    // 纯白极简低功耗模式：物理跳过 GLSL 着色器与重影阴影，采用最轻 2 图元原生填充 + 细描边
    if crate::theme::is_low_power_lite_mode() {
        let radius = match style.shape {
            ClipShape::RoundedRect { radius } => radius.clamp(0.0, 14.0).round() as u8,
            ClipShape::Chamfer45 { .. } => 4,
            ClipShape::Hexagon { .. } => 6,
        };
        let cr = egui::CornerRadius::same(radius);
        let fill = Color32::from_rgb(style.fill_top.r(), style.fill_top.g(), style.fill_top.b());
        let mut shapes = Vec::with_capacity(2);
        shapes.push(Shape::rect_filled(rect, cr, fill));
        if style.border_width > 0.05 && style.border_color.a() > 2 {
            shapes.push(Shape::rect_stroke(
                rect,
                cr,
                egui::Stroke::new(style.border_width.min(1.5), style.border_color),
                egui::StrokeKind::Inside,
            ));
        }
        return shapes;
    }

    if !is_gl_ready() {
        return fallback_cpu::build_sdf_surface_cpu_shapes(
            rect,
            style,
            SdfSurfacePassMode::AllInOne,
        );
    }

    let pad_pt = shadow_pad_points(style);
    let outer_rect = rect.expand(pad_pt);
    let style_copy = *style;
    let inner_rect = rect;

    let cb = egui::PaintCallback {
        rect: outer_rect,
        callback: Arc::new(eframe::egui_glow::CallbackFn::new(
            move |info, gl_painter| {
                let gl = gl_painter.gl();
                let restore_fbo = gl_painter.intermediate_fbo();
                unsafe {
                    let _guard = FastCallbackGuard::new(gl, restore_fbo);
                    with_global_gl_engine(gl, |eng| {
                        emit_gl_sdf_draw(
                            gl,
                            eng,
                            &info,
                            inner_rect,
                            pad_pt,
                            &style_copy,
                            SdfSurfacePassMode::AllInOne,
                            false,
                        );
                    });
                }
            },
        )),
    };
    vec![Shape::Callback(cb)]
}

/// 直接在 `Painter` 上绘制 Single-Pass 万能 SDF 表面。
pub fn paint_sdf_surface(painter: &Painter, rect: Rect, style: &SdfSurfaceStyle) {
    for sh in build_sdf_surface_shapes(rect, style) {
        painter.add(sh);
    }
}

/// 将 Single-Pass 万能 SDF 表面填入预留的 `ShapeIdx` 背景插槽（子控件自动浮于其上）。
pub fn paint_sdf_surface_into_slot(
    painter: &Painter,
    slot: ShapeIdx,
    rect: Rect,
    style: &SdfSurfaceStyle,
) {
    let shapes = build_sdf_surface_shapes(rect, style);
    painter.set(slot, Shape::Vec(shapes));
}

#[allow(clippy::too_many_arguments)]
pub(crate) unsafe fn emit_gl_sdf_draw(
    gl: &glow::Context,
    eng: &SoulGfxGlEngine,
    info: &PaintCallbackInfo,
    inner_rect: Rect,
    pad_pt: f32,
    style: &SdfSurfaceStyle,
    pass_mode: SdfSurfacePassMode,
    stencil_discard: bool,
) {
    let vp = info.viewport_in_pixels();
    if vp.width_px <= 0 || vp.height_px <= 0 {
        return;
    }
    let clip = info.clip_rect_in_pixels();
    if clip.width_px <= 0 || clip.height_px <= 0 {
        return;
    }

    gl.enable(glow::SCISSOR_TEST);
    gl.scissor(
        clip.left_px,
        clip.from_bottom_px,
        clip.width_px,
        clip.height_px,
    );
    gl.viewport(vp.left_px, vp.from_bottom_px, vp.width_px, vp.height_px);
    gl.disable(glow::DEPTH_TEST);
    gl.disable(glow::CULL_FACE);

    if !stencil_discard {
        gl.enable(glow::BLEND);
        gl.blend_equation_separate(glow::FUNC_ADD, glow::FUNC_ADD);
        gl.blend_func_separate(
            glow::ONE,
            glow::ONE_MINUS_SRC_ALPHA,
            glow::ONE_MINUS_DST_ALPHA,
            glow::ONE,
        );
    }

    let ppp = info.pixels_per_point.max(0.5);
    let outer_w_px = (inner_rect.width() + pad_pt * 2.0) * ppp;
    let outer_h_px = (inner_rect.height() + pad_pt * 2.0) * ppp;
    let inner_w_px = inner_rect.width() * ppp;
    let inner_h_px = inner_rect.height() * ppp;

    let (shape_kind, radius_px, chamfer_px, hex_pointy) = match style.shape {
        ClipShape::RoundedRect { radius } => (0i32, radius * ppp, [0.0_f32; 4], 0.0_f32),
        ClipShape::Chamfer45 { corners } => (
            1i32,
            0.0_f32,
            [
                corners[0] * ppp,
                corners[1] * ppp,
                corners[2] * ppp,
                corners[3] * ppp,
            ],
            0.0_f32,
        ),
        ClipShape::Hexagon { pointy_top } => (
            2i32,
            0.0_f32,
            [0.0_f32; 4],
            if pointy_top { 1.0 } else { 0.0 },
        ),
    };

    let mode_int = match pass_mode {
        SdfSurfacePassMode::AllInOne => 0i32,
        SdfSurfacePassMode::ShadowAndFillOnly => 1i32,
        SdfSurfacePassMode::BorderAndRimOnly => 2i32,
    };

    let blur_tex_opt = match style.blur_layer {
        BlurSourceLayer::None => None,
        BlurSourceLayer::L1StageBackdrop => eng.l1_pyramid.output_texture(),
        BlurSourceLayer::L2ModalRackFocus => eng.l2_pyramid.output_texture(),
    };

    let u = &eng.programs.sdf_u;
    gl.use_program(Some(eng.programs.sdf_prog));

    if let Some(loc) = &u.outer_size {
        gl.uniform_2_f32(Some(loc), outer_w_px, outer_h_px);
    }
    if let Some(loc) = &u.inner_size {
        gl.uniform_2_f32(Some(loc), inner_w_px, inner_h_px);
    }
    if let Some(loc) = &u.screen_px {
        gl.uniform_2_f32(
            Some(loc),
            info.screen_size_px[0].max(1) as f32,
            info.screen_size_px[1].max(1) as f32,
        );
    }
    if let Some(loc) = &u.shape_kind {
        gl.uniform_1_i32(Some(loc), shape_kind);
    }
    if let Some(loc) = &u.radius {
        gl.uniform_1_f32(Some(loc), radius_px);
    }
    if let Some(loc) = &u.chamfer {
        gl.uniform_4_f32(
            Some(loc),
            chamfer_px[0],
            chamfer_px[1],
            chamfer_px[2],
            chamfer_px[3],
        );
    }
    if let Some(loc) = &u.hex_pointy {
        gl.uniform_1_f32(Some(loc), hex_pointy);
    }
    if let Some(loc) = &u.pass_mode {
        gl.uniform_1_i32(Some(loc), mode_int);
    }
    if let Some(loc) = &u.stencil_discard {
        gl.uniform_1_i32(Some(loc), i32::from(stencil_discard));
    }

    set_u4_color(gl, u.fill_top.as_ref(), style.fill_top);
    set_u4_color(gl, u.fill_bot.as_ref(), style.fill_bottom);
    set_u4_color(gl, u.border_col.as_ref(), style.border_color);
    set_u4_color(gl, u.border_col_alt.as_ref(), style.border_color_alt);
    if let Some(loc) = &u.border_w {
        gl.uniform_1_f32(Some(loc), style.border_width * ppp);
    }
    if let Some(loc) = &u.dual_rail_glow {
        gl.uniform_1_f32(Some(loc), style.dual_rail_glow.max(0.0));
    }
    if let Some(loc) = &u.double_inset {
        gl.uniform_1_f32(
            Some(loc),
            if style.double_border_inset > 0.1 {
                style.double_border_inset * ppp
            } else {
                0.0
            },
        );
    }
    set_u4_color(gl, u.double_col.as_ref(), style.double_border_color);
    set_u4_color(gl, u.left_bar_col.as_ref(), style.left_bar_color);
    if let Some(loc) = &u.left_bar_w {
        gl.uniform_1_f32(Some(loc), style.left_bar_width * ppp);
    }

    set_u4_color(gl, u.shadow_col.as_ref(), style.shadow_color);
    if let Some(loc) = &u.shadow_blur {
        gl.uniform_1_f32(Some(loc), style.shadow_blur * ppp);
    }
    if let Some(loc) = &u.shadow_offset {
        gl.uniform_2_f32(
            Some(loc),
            style.shadow_offset.x * ppp,
            style.shadow_offset.y * ppp,
        );
    }

    set_u3_color(gl, u.rim_col.as_ref(), style.specular_rim);
    set_u3_color(gl, u.accent_col.as_ref(), style.accent_color);
    if let Some(loc) = &u.shimmer_gain {
        gl.uniform_1_f32(Some(loc), style.shimmer_strength);
    }

    let local_mouse = style
        .mouse_pos
        .filter(|m| inner_rect.expand(56.0).contains(*m))
        .map(|m| {
            vec2(
                (m.x - inner_rect.left()) * ppp,
                (m.y - inner_rect.top()) * ppp,
            )
        });
    if let Some(loc) = &u.mouse_px {
        if let Some(lm) = local_mouse {
            gl.uniform_2_f32(Some(loc), lm.x, lm.y);
        } else {
            gl.uniform_2_f32(Some(loc), -9999.0, -9999.0);
        }
    }
    if let Some(loc) = &u.has_mouse {
        gl.uniform_1_f32(Some(loc), if local_mouse.is_some() { 1.0 } else { 0.0 });
    }
    if let Some(loc) = &u.is_light {
        gl.uniform_1_f32(Some(loc), if style.is_light { 1.0 } else { 0.0 });
    }
    if let Some(loc) = &u.noise_amt {
        gl.uniform_1_f32(Some(loc), style.noise_amount);
    }
    if let Some(loc) = &u.refract_gain {
        gl.uniform_1_f32(Some(loc), style.refraction_strength);
    }

    if let Some(tex) = blur_tex_opt {
        gl.active_texture(glow::TEXTURE1);
        gl.bind_texture(glow::TEXTURE_2D, Some(tex));
        if let Some(loc) = &u.blur_tex {
            gl.uniform_1_i32(Some(loc), 1);
        }
        if let Some(loc) = &u.has_blur_tex {
            gl.uniform_1_f32(Some(loc), 1.0);
        }
    } else if let Some(loc) = &u.has_blur_tex {
        gl.uniform_1_f32(Some(loc), 0.0);
    }

    eng.quad.draw(gl);
}

#[inline]
unsafe fn set_u3_color(gl: &glow::Context, loc: Option<&glow::UniformLocation>, c: Color32) {
    if let Some(l) = loc {
        let [r, g, b, _] = c.to_srgba_unmultiplied();
        gl.uniform_3_f32(
            Some(l),
            r as f32 / 255.0,
            g as f32 / 255.0,
            b as f32 / 255.0,
        );
    }
}

#[inline]
unsafe fn set_u4_color(gl: &glow::Context, loc: Option<&glow::UniformLocation>, c: Color32) {
    if let Some(l) = loc {
        let [r, g, b, a] = c.to_srgba_unmultiplied();
        gl.uniform_4_f32(
            Some(l),
            r as f32 / 255.0,
            g as f32 / 255.0,
            b as f32 / 255.0,
            a as f32 / 255.0,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::ThemeId;
    use egui::{pos2, Margin};

    #[test]
    fn sdf_surface_and_stencil_clipping_fallback_across_all_7_themes_and_3_shapes() {
        let rect = Rect::from_min_size(pos2(24.0, 24.0), vec2(240.0, 120.0));
        for theme in ThemeId::ALL {
            let tp = theme.palette();
            let style = SdfSurfaceStyle::from_theme(
                &tp,
                None,
                None,
                Some(tp.accent_primary),
                Some(tp.semantic_ok),
                true,
                Some(pos2(100.0, 60.0)),
            );
            assert_eq!(
                style.blur_layer,
                BlurSourceLayer::None,
                "inner card surface must default to no secondary L1 blur for {:?}",
                theme
            );
            assert_eq!(
                style.refraction_strength, 0.0,
                "inner card surface must default to 0.0 refraction for {:?}",
                theme
            );
            let min_a = if tp.is_light { 228 } else { 196 };
            assert!(
                style.fill_top.a() >= min_a,
                "frosted card alpha must be >= {min_a} for {:?}, got {}",
                theme,
                style.fill_top.a()
            );
            let shapes = build_sdf_surface_shapes(rect, &style);
            assert!(
                !shapes.is_empty(),
                "CPU fallback must emit valid shapes for {:?}",
                theme
            );
        }

        // 验证 Hexagon 尖顶/平顶与非对称 Chamfer45 多边形顶点数正确
        let asym = fallback_cpu::build_shape_perimeter_points(
            rect,
            ClipShape::Chamfer45 {
                corners: [0.0, 12.0, 0.0, 12.0],
            },
        );
        assert_eq!(asym.len(), 6, "2 chamfered + 2 sharp corners => 6 vertices");

        let full_chamfer = fallback_cpu::build_shape_perimeter_points(
            rect,
            ClipShape::Chamfer45 {
                corners: [8.0, 8.0, 8.0, 8.0],
            },
        );
        assert_eq!(full_chamfer.len(), 8);

        let hex_pts = fallback_cpu::build_shape_perimeter_points(
            rect,
            ClipShape::Hexagon { pointy_top: true },
        );
        assert_eq!(hex_pts.len(), 6);

        // 无头测试 with_sdf_clipped_surface 嵌套调用
        let ctx = egui::Context::default();
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(640.0, 480.0))),
            ..Default::default()
        };
        let mut inner_ran = false;
        let out = ctx.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let tp = ThemeId::ObsidianPrism.palette();
                let mut st = SdfSurfaceStyle::from_theme(
                    &tp,
                    None,
                    None,
                    Some(tp.accent_primary),
                    Some(tp.accent_primary),
                    true,
                    None,
                );
                st.shape = ClipShape::Hexagon { pointy_top: false };
                with_sdf_clipped_surface(ui, rect, &st, Margin::same(12), |ui| {
                    ui.label("Inside hexagon clipped surface");
                    inner_ran = true;
                });
            });
        });
        assert!(inner_ran);
        assert!(!out.shapes.is_empty());
    }

    #[test]
    fn sdf_surface_dual_rail_builder_defaults_padding_and_cpu_fallback() {
        let tp = ThemeId::ObsidianPrism.palette();
        let rect = Rect::from_min_size(pos2(32.0, 32.0), vec2(320.0, 180.0));
        let base =
            SdfSurfaceStyle::from_theme(&tp, None, None, Some(tp.accent_primary), None, true, None);
        assert_eq!(base.border_color_alt, Color32::TRANSPARENT);
        assert_eq!(base.dual_rail_glow, 0.0);

        let mut no_shadow = base;
        no_shadow.shadow_blur = 0.0;
        no_shadow.shadow_color = Color32::TRANSPARENT;
        assert_eq!(shadow_pad_points(&no_shadow), 2.0);

        let dual = no_shadow.with_dual_rail(tp.seal_red, 0.75);
        assert_eq!(dual.border_color_alt, tp.seal_red);
        assert!((dual.dual_rail_glow - 0.75).abs() < 1e-5);
        assert!(
            shadow_pad_points(&dual) >= 16.0,
            "dual rail glow must reserve >= 16pt outer quad padding"
        );

        let base_shapes = build_sdf_surface_shapes(rect, &base);
        let dual_shapes = build_sdf_surface_shapes(rect, &dual);
        assert!(
            dual_shapes.len() > base_shapes.len(),
            "dual rail CPU fallback should emit gradient rail segments and glow"
        );
    }
}
