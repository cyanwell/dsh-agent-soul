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
//! 4. **无头测试 / 非 GL 高精多边形无感回退 (`fallback_cpu.rs`)** 与 **旗舰主题纯矢量仪轨库 (`stage_widgets.rs`)**。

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
    paint_endfield_industrial_backdrop, paint_endfield_tactical_curtain_transition,
    paint_endfield_tactical_grid_wipe, paint_endfield_wallpaper_tactical_frame,
    paint_horizon_event_horizon_backdrop, paint_ion_star_tide_backdrop, paint_mood_border_beam,
    paint_p3r_diagonal_wipe, paint_rack_focus_scrim, EndfieldTransitionState, IonStarTideInput,
    MoodBeamState,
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

/// Liquid Glass v2.0 光学层级角色（严格落实 LG-002 单层模糊边界，供 A2/B1/B2 统一调用）。
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SurfaceRole {
    /// 最外层主舱、侧栏与独立导航轨：允许 L1 奶油散景 + 135° 镜面光泽 + 顶边受光
    OuterShell,
    /// 顶栏灵动岛、底坞、头像浮窗、Toast：允许 L1 模糊 + 4px 紧贴接触影零裁切
    FloatingChrome,
    /// 嵌套业务卡片（`block_card`/`glass_card`/气泡/代码块）：禁二次模糊，走高对比磨砂浮雕面 + 接触影
    #[default]
    EmbeddedRelief,
    /// L2 模态弹窗主窗：使用 L2 Cinema Rack Focus 景深模糊 + 柔和扩散影
    ModalOverlay,
    /// Focus 实底 / 低功耗纯白 / 纸墨绝对实面：0 模糊、0 折射、0 阴影
    Solid,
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
    pub ion_frost: f32,
    /// ION 星潮动态焦散/色散时间秒数（默认 `0.0`）
    pub anim_time: f32,
    /// ION 星潮焦散棱镜缘光强度（`0.0..=1.0`，仅 `IonTide` 非实底态开启）
    pub caustic_gain: f32,
    /// ION × 终末地四角精密光学微角标强度（`0.0..=1.0`，仅 `IonTide` 外舱/主卡开启）
    pub ion_tactical_ticks: f32,
    pub mouse_pos: Option<Pos2>,
    /// 外缘几何透镜折射强度（严格锁死 `<= 0.06` ST-LG-1，绝不畸变正文或人脸）
    pub refraction_strength: f32,
    /// Liquid Glass v2.0 奶油散景混合度（`0.0` = 零模糊，`0.34..=0.52` = 通透外舱/浮层）
    pub blur_mix: f32,
    /// `135°` 对角轻镜面光泽强度（外舱 `0.85`，内卡 `0.35`，纸墨 `0.0`）
    pub glass_gloss: f32,
    /// 顶边差色受光与 `inset 1px` 玻璃厚度高光强度（`0.0..=1.0`）
    pub top_border_boost: f32,
    /// 当前表面所处光学层级（`LG-002`）
    #[allow(dead_code)]
    pub surface_role: SurfaceRole,
    pub blur_layer: BlurSourceLayer,
    pub noise_amount: f32,
    /// `TacticalHud` 纯算术 24px 微点阵透明度（默认 `0.0`，仅 `TacticalHud` 为 `0.06`）
    pub hud_grid_alpha: f32,
    /// 单次 45° 精密扫光带进度（默认 `-1.0` 关闭，`0.0..=1.0` 仅在交互/入场弹簧活跃期间显示）
    pub sweep_progress: f32,
    pub is_light: bool,
}

impl SdfSurfaceStyle {
    /// 从当前 `ThemePalette` 与全局 `active_theme_overrides()` 一键派生与旗舰主题皮肤、
    /// 七大表面材质工艺 100% 同步的 SDF 光学卡片样式。
    pub fn from_theme(
        tp: &ThemePalette,
        radius_override: Option<f32>,
        base_fill: Option<Color32>,
        accent: Option<Color32>,
        left_bar: Option<Color32>,
        top_shimmer: bool,
        mouse_pos: Option<Pos2>,
    ) -> Self {
        crate::theme::with_active_theme_overrides(|ov| {
            Self::from_theme_with_overrides(
                tp,
                ov,
                radius_override,
                base_fill,
                accent,
                left_bar,
                top_shimmer,
                mouse_pos,
            )
        })
    }

    /// 显式按给定 `ThemeOverrides` 派生七大表面材质工艺 (`SurfaceStyleOverride`) 完整几何与光学参数。
    #[allow(clippy::too_many_arguments)]
    pub fn from_theme_with_overrides(
        tp: &ThemePalette,
        ov: &crate::theme::ThemeOverrides,
        radius_override: Option<f32>,
        base_fill: Option<Color32>,
        accent: Option<Color32>,
        left_bar: Option<Color32>,
        top_shimmer: bool,
        mouse_pos: Option<Pos2>,
    ) -> Self {
        use crate::theme::SurfaceStyleOverride;

        let eff_surface = crate::theme::effective_surface_style(tp, ov);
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

        let blur_ratio = if matches!(
            eff_surface,
            SurfaceStyleOverride::Solid | SurfaceStyleOverride::TacticalHud
        ) || crate::theme::is_low_power_lite_mode()
        {
            0.0_f32
        } else if let Some(px) = ov.glass_blur_px {
            (px.min(48) as f32 / 48.0).clamp(0.0, 1.0)
        } else {
            (tp.glass_refraction / 0.06).clamp(0.0, 1.0)
        };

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
        let mut border_color = if accent.is_some() {
            palette::mix_color(
                border_base,
                accent_col,
                if near_mouse { 0.36 } else { 0.24 },
                if tp.is_light { 196 } else { 172 },
            )
        } else {
            border_base
        };

        let mut shadow_color = if tp.is_light {
            palette::mix_color(tp.text_primary, tp.bg_deep, 0.35, 34)
        } else {
            palette::with_alpha(tp.bg_deep, 128)
        };
        let (mut border_color_alt, mut dual_rail_glow): (Color32, f32) = match tp.id {
            crate::theme::ThemeId::GeminiStarcat if top_shimmer || accent.is_some() => {
                (palette::with_alpha(tp.accent_secondary, 168), 0.18)
            }
            crate::theme::ThemeId::P3rReload
                if (top_shimmer || accent.is_some())
                    && eff_surface != SurfaceStyleOverride::Chamfer =>
            {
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

        let shape: ClipShape;
        let fa: u8;
        let fill_top: Color32;
        let fill_bottom: Color32;
        let border_width: f32;
        let double_border_inset: f32;
        let double_border_color: Color32;
        let shadow_blur: f32;
        let shadow_offset: Vec2;
        let shimmer_strength: f32;
        let refraction_strength: f32;
        let blur_layer: BlurSourceLayer;
        let noise_amount: f32;
        let mut hud_grid_alpha: f32 = 0.0;

        let explicit_surface = ov.surface_style;
        match eff_surface {
            SurfaceStyleOverride::Glass => {
                shape = ClipShape::RoundedRect {
                    radius: radius_override.unwrap_or(16.0).max(0.0),
                };
                fa = if tp.is_light {
                    raw_a.max(228)
                } else {
                    raw_a.max(196)
                };
                fill_top = if tp.is_light {
                    palette::mix_color(
                        palette::shift_rgb(raw_fill, 5, 5, 4, fa),
                        accent_col,
                        0.024,
                        fa,
                    )
                } else {
                    palette::mix_color(
                        palette::shift_rgb(raw_fill, 8, 9, 12, fa),
                        accent_col,
                        0.045,
                        fa,
                    )
                };
                fill_bottom = palette::shift_rgb(raw_fill, -3, -3, -2, fa);
                border_width = 1.0;
                double_border_inset = 0.0;
                double_border_color = Color32::TRANSPARENT;
                shadow_blur = if tp.is_light { 11.0 } else { 15.0 };
                shadow_offset = vec2(0.0, if tp.is_light { 3.0 } else { 4.5 });
                shimmer_strength = if top_shimmer { 0.82 } else { 0.45 };
                if explicit_surface == Some(SurfaceStyleOverride::Glass) && blur_ratio > 0.02 {
                    blur_layer = BlurSourceLayer::L1StageBackdrop;
                    refraction_strength = (0.015 + blur_ratio * 0.025).clamp(0.01, 0.04);
                } else {
                    blur_layer = BlurSourceLayer::None;
                    refraction_strength = 0.0;
                }
                noise_amount = tp.noise_amount.clamp(0.0, 0.0078);
            }
            SurfaceStyleOverride::LiquidGlass
                if tp.id == crate::theme::ThemeId::IonTide && explicit_surface.is_none() =>
            {
                // Translucent shell, inked reading surface, narrow highlights.
                // Extra blur is sampled from the existing cached backdrop only
                // for large panes. Nested controls never allocate a blur pass.
                let r = radius_override.unwrap_or(tp.card_radius).max(0.0);
                shape = ClipShape::RoundedRect { radius: r };
                fa = if tp.is_light {
                    raw_a.max(235)
                } else {
                    raw_a.max(196)
                };
                let tint = if tp.is_light {
                    tp.specular_rim
                } else {
                    tp.accent_secondary
                };
                fill_top =
                    palette::mix_color(raw_fill, tint, if top_shimmer { 0.07 } else { 0.038 }, fa);
                fill_bottom = palette::mix_color(raw_fill, tp.bg_void, 0.16, fa.saturating_add(10));
                border_width = if near_mouse { 1.05 } else { 0.88 };
                border_color =
                    palette::with_alpha(tp.accent_secondary, if near_mouse { 132 } else { 62 });
                border_color_alt =
                    palette::with_alpha(tp.accent_primary, if near_mouse { 176 } else { 98 });
                dual_rail_glow = if near_mouse { 0.18 } else { 0.04 };
                double_border_inset = 0.0;
                double_border_color = Color32::TRANSPARENT;
                shadow_color = palette::with_alpha(tp.bg_void, if tp.is_light { 22 } else { 112 });
                shadow_blur = if r >= 12.0 { 22.0 } else { 5.0 };
                shadow_offset = vec2(0., if r >= 12.0 { 6. } else { 2. });
                shimmer_strength = if top_shimmer { 0.64 } else { 0.28 };
                blur_layer = BlurSourceLayer::None;
                refraction_strength = 0.0;
                noise_amount = tp.noise_amount.clamp(0.0, 0.0078);
            }
            SurfaceStyleOverride::LiquidGlass => {
                shape = ClipShape::RoundedRect {
                    radius: radius_override.unwrap_or(20.0).max(0.0),
                };
                fa = if tp.is_light {
                    raw_a.max(228)
                } else {
                    raw_a.max(196)
                };
                fill_top = if tp.is_light {
                    palette::mix_color(
                        palette::shift_rgb(raw_fill, 9, 10, 12, fa),
                        tp.specular_rim,
                        0.08,
                        fa,
                    )
                } else {
                    palette::mix_color(
                        palette::shift_rgb(raw_fill, 12, 14, 18, fa),
                        accent_col,
                        0.06,
                        fa,
                    )
                };
                fill_bottom = palette::shift_rgb(raw_fill, -4, -4, -2, fa);
                border_width = 1.15;
                border_color = palette::mix_color(
                    border_color,
                    tp.specular_rim,
                    if tp.is_light { 0.36 } else { 0.28 },
                    if tp.is_light { 222 } else { 196 },
                );
                border_color_alt = palette::mix_color(
                    tp.specular_rim,
                    tp.accent_secondary,
                    0.38,
                    if tp.is_light { 226 } else { 196 },
                );
                dual_rail_glow = dual_rail_glow.max(0.24);
                double_border_inset = 0.0;
                double_border_color = Color32::TRANSPARENT;
                shadow_color = if tp.is_light {
                    palette::mix_color(tp.text_primary, tp.bg_deep, 0.38, 44)
                } else {
                    palette::with_alpha(tp.bg_deep, 168)
                };
                shadow_blur = if tp.is_light { 16.0 } else { 22.0 };
                shadow_offset = vec2(0.0, if tp.is_light { 5.0 } else { 7.0 });
                shimmer_strength = if top_shimmer { 1.0 } else { 0.76 };
                if explicit_surface == Some(SurfaceStyleOverride::LiquidGlass) && blur_ratio > 0.02
                {
                    blur_layer = BlurSourceLayer::L1StageBackdrop;
                    refraction_strength = (0.025 + blur_ratio * 0.035).clamp(0.02, 0.06);
                } else {
                    blur_layer = BlurSourceLayer::None;
                    refraction_strength = 0.0;
                }
                noise_amount = 0.0078;
            }
            SurfaceStyleOverride::Paper => {
                shape = ClipShape::RoundedRect {
                    radius: radius_override.unwrap_or(4.0).clamp(0.0, 6.0),
                };
                fa = if tp.is_light {
                    raw_a.max(246)
                } else {
                    raw_a.max(238)
                };
                fill_top = palette::shift_rgb(raw_fill, 3, 2, 0, fa);
                fill_bottom = palette::shift_rgb(raw_fill, -2, -2, -3, fa);
                border_width = 0.75;
                border_color =
                    palette::with_alpha(tp.hairline, if tp.is_light { 218 } else { 176 });
                border_color_alt = Color32::TRANSPARENT;
                dual_rail_glow = 0.0;
                double_border_inset = 0.0;
                double_border_color = if tp.decor_double_rim.a() > 24 {
                    tp.decor_double_rim
                } else {
                    palette::with_alpha(tp.hairline, if tp.is_light { 150 } else { 118 })
                };
                shadow_color = if tp.is_light {
                    palette::mix_color(tp.text_primary, tp.bg_deep, 0.30, 18)
                } else {
                    palette::with_alpha(tp.bg_deep, 64)
                };
                shadow_blur = 0.0;
                shadow_offset = egui::Vec2::ZERO;
                shimmer_strength = 0.08;
                blur_layer = BlurSourceLayer::None;
                refraction_strength = 0.0;
                noise_amount = 0.0078;
            }
            SurfaceStyleOverride::Chamfer => {
                let corners = if ov.surface_style == Some(SurfaceStyleOverride::Chamfer) {
                    [5.0, 14.0, 5.0, 14.0]
                } else if tp.use_chamfer && tp.chamfer_corners.iter().any(|&v| v > 0.25) {
                    tp.chamfer_corners
                } else {
                    [5.0, 14.0, 5.0, 14.0]
                };
                shape = ClipShape::Chamfer45 { corners };
                fa = if tp.is_light {
                    raw_a.max(232)
                } else {
                    raw_a.max(218)
                };
                fill_top = palette::mix_color(
                    palette::shift_rgb(raw_fill, 6, 7, 9, fa),
                    accent_col,
                    0.048,
                    fa,
                );
                fill_bottom = palette::shift_rgb(raw_fill, -4, -4, -3, fa);
                border_width = 1.35;
                border_color = palette::mix_color(
                    border_color,
                    accent_col,
                    if near_mouse { 0.56 } else { 0.42 },
                    if tp.is_light { 226 } else { 210 },
                );
                border_color_alt = Color32::TRANSPARENT;
                dual_rail_glow = 0.0;
                double_border_inset = 0.0;
                double_border_color = Color32::TRANSPARENT;
                shadow_blur = if tp.is_light { 8.0 } else { 12.0 };
                shadow_offset = vec2(0.0, 3.0);
                shimmer_strength = if top_shimmer { 0.94 } else { 0.58 };
                blur_layer = BlurSourceLayer::None;
                refraction_strength = 0.0;
                noise_amount = tp.noise_amount.clamp(0.0, 0.0078);
            }
            SurfaceStyleOverride::Bookmark => {
                shape = ClipShape::RoundedRect {
                    radius: radius_override.unwrap_or(12.0).max(0.0),
                };
                fa = if tp.is_light {
                    raw_a.max(242)
                } else {
                    raw_a.max(232)
                };
                fill_top = palette::mix_color(
                    palette::shift_rgb(raw_fill, 4, 3, 1, fa),
                    tp.accent_warm,
                    0.025,
                    fa,
                );
                fill_bottom = palette::shift_rgb(raw_fill, -2, -2, -3, fa);
                border_width = 1.0;
                border_color = palette::mix_color(
                    tp.hairline,
                    tp.accent_warm,
                    0.30,
                    if tp.is_light { 205 } else { 174 },
                );
                border_color_alt = Color32::TRANSPARENT;
                dual_rail_glow = 0.0;
                double_border_inset = 0.0;
                double_border_color = Color32::TRANSPARENT;
                shadow_blur = if tp.is_light { 8.0 } else { 11.0 };
                shadow_offset = vec2(0.0, 2.5);
                shimmer_strength = 0.22;
                blur_layer = BlurSourceLayer::None;
                refraction_strength = 0.0;
                noise_amount = tp.noise_amount.clamp(0.0, 0.0078);
            }
            SurfaceStyleOverride::DoubleRim => {
                shape = if ov.surface_style == Some(SurfaceStyleOverride::DoubleRim) {
                    ClipShape::RoundedRect {
                        radius: radius_override.unwrap_or(16.0).max(0.0),
                    }
                } else {
                    ClipShape::from_palette(tp, radius_override)
                };
                fa = if tp.is_light {
                    raw_a.max(228)
                } else {
                    raw_a.max(196)
                };
                fill_top = palette::mix_color(
                    palette::shift_rgb(raw_fill, 6, 7, 10, fa),
                    accent_col,
                    0.045,
                    fa,
                );
                fill_bottom = palette::shift_rgb(raw_fill, -3, -3, -2, fa);
                border_width = 1.25;
                border_color = palette::mix_color(
                    border_color,
                    tp.accent_primary,
                    0.48,
                    if tp.is_light { 226 } else { 216 },
                );
                border_color_alt =
                    palette::with_alpha(tp.accent_secondary, if tp.is_light { 224 } else { 210 });
                dual_rail_glow = 0.28;
                double_border_inset = 0.0;
                double_border_color = if tp.decor_double_rim.a() > 40 {
                    tp.decor_double_rim
                } else {
                    palette::mix_color(
                        tp.accent_primary,
                        tp.accent_secondary,
                        0.35,
                        if tp.is_light { 196 } else { 188 },
                    )
                };
                shadow_blur = if tp.is_light { 11.0 } else { 15.0 };
                shadow_offset = vec2(0.0, if tp.is_light { 3.5 } else { 5.0 });
                shimmer_strength = if top_shimmer { 0.90 } else { 0.56 };
                blur_layer = BlurSourceLayer::None;
                refraction_strength = 0.0;
                noise_amount = tp.noise_amount.clamp(0.0, 0.0078);
            }
            SurfaceStyleOverride::Solid => {
                shape = ClipShape::RoundedRect {
                    radius: radius_override.unwrap_or(10.0).max(0.0),
                };
                fa = 255;
                let flat = Color32::from_rgb(raw_fill.r(), raw_fill.g(), raw_fill.b());
                fill_top = flat;
                fill_bottom = flat;
                border_width = 1.0;
                border_color =
                    palette::with_alpha(tp.hairline, if tp.is_light { 215 } else { 195 });
                border_color_alt = Color32::TRANSPARENT;
                dual_rail_glow = 0.0;
                double_border_inset = 0.0;
                double_border_color = Color32::TRANSPARENT;
                shadow_color = Color32::TRANSPARENT;
                shadow_blur = 0.0;
                shadow_offset = Vec2::ZERO;
                shimmer_strength = 0.0;
                blur_layer = BlurSourceLayer::None;
                refraction_strength = 0.0;
                noise_amount = 0.0;
            }
            SurfaceStyleOverride::TacticalHud => {
                let corners = if ov.surface_style == Some(SurfaceStyleOverride::TacticalHud) {
                    [2.0, 14.0, 2.0, 14.0]
                } else if tp.use_chamfer && tp.chamfer_corners.iter().any(|&v| v > 0.25) {
                    tp.chamfer_corners
                } else {
                    [2.0, 14.0, 2.0, 14.0]
                };
                shape = ClipShape::Chamfer45 { corners };
                // 保持人物周围通透克制且严守暗底高可读性
                fa = if tp.is_light {
                    raw_a.max(240)
                } else {
                    raw_a.max(216)
                };
                fill_top = palette::shift_rgb(raw_fill, 5, 6, 8, fa);
                fill_bottom = palette::shift_rgb(raw_fill, -3, -3, -2, fa);
                border_width = 1.15;
                let endfield_amber = Color32::from_rgb(0xF5, 0xD8, 0x00);
                let endfield_ice = Color32::from_rgb(0x38, 0xE8, 0xFF);
                let amber_anchor = if tp.id == crate::theme::ThemeId::EndfieldIndustrial {
                    endfield_amber
                } else {
                    accent_col
                };
                let ice_anchor = if tp.id == crate::theme::ThemeId::EndfieldIndustrial {
                    endfield_ice
                } else {
                    tp.accent_secondary
                };
                border_color = palette::mix_color(
                    tp.border_glass,
                    amber_anchor,
                    if near_mouse { 0.56 } else { 0.34 },
                    if tp.is_light { 228 } else { 222 },
                );
                // 工业琥珀黄 × 冰青克制双轨边线渐变（dual_rail_glow = 0.0 保持硬朗精密边缘、零廉价霓虹）
                border_color_alt = if top_shimmer || near_mouse || accent.is_some() {
                    palette::mix_color(
                        tp.border_glass,
                        ice_anchor,
                        if near_mouse { 0.52 } else { 0.32 },
                        if tp.is_light { 216 } else { 214 },
                    )
                } else {
                    Color32::TRANSPARENT
                };
                dual_rail_glow = 0.0;
                double_border_inset = 0.0;
                double_border_color = Color32::TRANSPARENT;
                shadow_color = if tp.is_light {
                    palette::mix_color(tp.text_primary, tp.bg_deep, 0.30, 24)
                } else {
                    palette::with_alpha(tp.bg_deep, 126)
                };
                shadow_blur = if tp.is_light { 5.0 } else { 7.0 };
                shadow_offset = vec2(0.0, 2.0);
                shimmer_strength = if top_shimmer { 0.54 } else { 0.26 };
                blur_layer = BlurSourceLayer::None;
                refraction_strength = 0.0;
                noise_amount = tp.noise_amount.clamp(0.0, 0.0078);
                hud_grid_alpha = if crate::theme::is_low_power_lite_mode() {
                    0.0
                } else {
                    0.06
                };
            }
        }
        let _ = fa;

        let is_glassy_surface = matches!(
            eff_surface,
            SurfaceStyleOverride::Glass
                | SurfaceStyleOverride::LiquidGlass
                | SurfaceStyleOverride::DoubleRim
                | SurfaceStyleOverride::Chamfer
        ) && !crate::theme::is_low_power_lite_mode();
        let default_blur_mix = if blur_layer != BlurSourceLayer::None {
            (0.26 + blur_ratio * 0.18).clamp(0.24, 0.46)
        } else {
            0.0
        };
        let default_gloss = if is_glassy_surface { 0.35 } else { 0.0 };
        let default_top_boost = if is_glassy_surface { 0.65 } else { 0.0 };

        Self {
            shape,
            fill_top,
            fill_bottom,
            border_color,
            border_color_alt,
            border_width,
            dual_rail_glow,
            double_border_inset,
            double_border_color,
            left_bar_color: left_bar.unwrap_or(Color32::TRANSPARENT),
            left_bar_width: if left_bar.is_some() { 3.0 } else { 0.0 },
            shadow_color,
            shadow_blur,
            shadow_offset,
            specular_rim: tp.specular_rim,
            accent_color: accent_col,
            shimmer_strength,
            ion_frost: 0.0,
            anim_time: 0.0,
            caustic_gain: if tp.id == crate::theme::ThemeId::IonTide
                && crate::ion::is_ion_preset_active()
                && !crate::theme::is_low_power_lite_mode()
                && !crate::ion::is_focus_solid_canvas(crate::theme::active_ion_window_mode())
                && crate::theme::active_motion_mode() != crate::theme::MotionMode::Off
                && explicit_surface.is_none()
            {
                0.28
            } else {
                0.0
            },
            ion_tactical_ticks: 0.0,
            mouse_pos,
            refraction_strength,
            blur_mix: default_blur_mix,
            glass_gloss: default_gloss,
            top_border_boost: default_top_boost,
            surface_role: SurfaceRole::EmbeddedRelief,
            blur_layer,
            noise_amount,
            hud_grid_alpha,
            sweep_progress: -1.0,
            is_light: tp.is_light,
        }
    }

    /// Liquid Glass v2.0 语义化构造入口（按 `SurfaceRole` 严格执行 LG-002 光学分层与 ST-LG-1 `<= 0.06` 护栏）。
    #[allow(dead_code)]
    pub fn for_surface(
        tp: &ThemePalette,
        role: SurfaceRole,
        radius_override: Option<f32>,
        base_fill: Option<Color32>,
        accent: Option<Color32>,
        mouse_pos: Option<Pos2>,
    ) -> Self {
        let mut st = Self::from_theme(
            tp,
            radius_override,
            base_fill,
            accent,
            None,
            matches!(
                role,
                SurfaceRole::OuterShell | SurfaceRole::FloatingChrome | SurfaceRole::ModalOverlay
            ),
            mouse_pos,
        );
        st.surface_role = role;
        let ion_focus = crate::ion::is_focus_solid_canvas(crate::theme::active_ion_window_mode());
        if role == SurfaceRole::Solid || ion_focus || crate::theme::is_low_power_lite_mode() {
            st.blur_layer = BlurSourceLayer::None;
            st.blur_mix = 0.0;
            st.refraction_strength = 0.0;
            st.ion_frost = 0.0;
            st.caustic_gain = 0.0;
            st.ion_tactical_ticks = 0.0;
            st.glass_gloss = 0.0;
            st.top_border_boost = 0.0;
            st.shadow_blur = 0.0;
            st.shadow_color = Color32::TRANSPARENT;
            for c in [&mut st.fill_top, &mut st.fill_bottom] {
                if c.a() > 0 {
                    *c = Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), 255);
                }
            }
            return st;
        }
        match role {
            SurfaceRole::OuterShell => {
                st = st.with_outer_l1_glass(tp);
                st.glass_gloss = if tp.glass_refraction > 0.005 { 0.85 } else { 0.0 };
                st.top_border_boost = if tp.glass_refraction > 0.005 { 0.85 } else { 0.0 };
                st.shadow_blur = st.shadow_blur.min(10.0);
                st.shadow_offset = vec2(0.0, 2.0);
            }
            SurfaceRole::FloatingChrome => {
                st = st.with_outer_l1_glass(tp);
                if st.blur_layer != BlurSourceLayer::None {
                    st.blur_mix = st.blur_mix.max(0.42);
                }
                st.glass_gloss = if tp.glass_refraction > 0.005 { 0.90 } else { 0.0 };
                st.top_border_boost = if tp.glass_refraction > 0.005 { 1.0 } else { 0.0 };
                st.shadow_blur = 4.0;
                st.shadow_offset = vec2(0.0, 1.5);
                st.shadow_color = palette::with_alpha(tp.bg_deep, if tp.is_light { 24 } else { 46 });
            }
            SurfaceRole::EmbeddedRelief => {
                st.blur_layer = BlurSourceLayer::None;
                st.blur_mix = 0.0;
                st.refraction_strength = 0.0;
                st.ion_frost = 0.0;
                st.glass_gloss = if tp.glass_refraction > 0.005 { 0.35 } else { 0.0 };
                st.top_border_boost = if tp.glass_refraction > 0.005 { 0.65 } else { 0.0 };
                st.shadow_blur = st.shadow_blur.min(3.5);
                st.shadow_offset = vec2(0.0, 1.0);
            }
            SurfaceRole::ModalOverlay => {
                if tp.glass_refraction > 0.005 {
                    st.blur_layer = BlurSourceLayer::L2ModalRackFocus;
                    st.blur_mix = 0.44;
                    st.refraction_strength = tp.glass_refraction.clamp(0.0, 0.06);
                    st.glass_gloss = 0.90;
                    st.top_border_boost = 1.0;
                }
                st.shadow_blur = 18.0;
                st.shadow_offset = vec2(0.0, 6.0);
            }
            SurfaceRole::Solid => {}
        }
        st
    }

    /// 仅供最外层主舱 / 悬浮灵动岛显式启用单层 L1 舞台背景模糊与 Liquid Glass v2.0 光学参数（ST-LG-1 / LG-002）。
    /// - `refraction_strength` 严格锁死 `<= 0.06`（仅控外缘透镜畸变，绝不扭曲正文/人脸）；
    /// - `blur_mix` 独立承载奶油散景混合度（`0.34..=0.50`），Focus 纯实底 / 低功耗 / 纸墨严格归零。
    #[allow(dead_code)]
    #[inline]
    pub fn with_outer_l1_glass(mut self, tp: &ThemePalette) -> Self {
        let ion_mode = crate::theme::active_ion_window_mode();
        if crate::ion::is_focus_solid_canvas(ion_mode) {
            self.ion_frost = 0.0;
            self.caustic_gain = 0.0;
            self.ion_tactical_ticks = 0.0;
            self.refraction_strength = 0.0;
            self.blur_mix = 0.0;
            self.glass_gloss = 0.0;
            self.top_border_boost = 0.0;
            self.blur_layer = BlurSourceLayer::None;
            for c in [&mut self.fill_top, &mut self.fill_bottom] {
                if c.a() > 0 {
                    *c = Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), 255);
                }
            }
            return self;
        }
        let (glass_blur_px, non_ion_surface_override) =
            crate::theme::with_active_theme_overrides(|ov| {
                let non_ion = ov.surface_style.is_some()
                    && ov.surface_style != Some(crate::theme::SurfaceStyleOverride::LiquidGlass);
                (ov.glass_blur_px, non_ion)
            });
        if crate::theme::is_low_power_lite_mode()
            || crate::theme::active_motion_mode() == crate::theme::MotionMode::Off
            || glass_blur_px == Some(0)
            || tp.glass_refraction <= 0.005
        {
            self.ion_frost = 0.0;
            self.caustic_gain = 0.0;
            self.ion_tactical_ticks = 0.0;
            self.refraction_strength = 0.0;
            self.blur_mix = 0.0;
            self.blur_layer = BlurSourceLayer::None;
            return self;
        }

        let norm_glass = (tp.glass_refraction / 0.06).clamp(0.0, 1.0);
        let blur_scale = glass_blur_px
            .map(|px| (px.min(48) as f32 / 24.0).clamp(0.35, 1.25))
            .unwrap_or(1.0);

        let mix_val = if crate::ion::is_ion_preset_active() && tp.id == crate::theme::ThemeId::IonTide {
            let amount = glass_blur_px
                .map(|px| px.min(48) as f32 / 48.0)
                .unwrap_or((tp.glass_refraction / 0.06).clamp(0.45, 1.0));
            if !non_ion_surface_override {
                self.ion_frost = amount.clamp(0.35, 0.62);
                self.caustic_gain = 0.78;
                self.ion_tactical_ticks = 0.72;
            }
            (0.36 + 0.12 * amount).clamp(0.34, 0.50)
        } else {
            ((0.34 + 0.14 * norm_glass) * blur_scale).clamp(0.32, 0.50)
        };

        self.refraction_strength = tp.glass_refraction.clamp(0.0, 0.06);
        self.blur_mix = mix_val;
        self.glass_gloss = self.glass_gloss.max(0.82);
        self.top_border_boost = self.top_border_boost.max(0.85);
        self.blur_layer = BlurSourceLayer::L1StageBackdrop;

        // 适度通透外舱底色以透出 Dual-Kawase 奶油散景，同时以高下限守住 16 主题正文可读性
        let target_alpha = crate::ion::panel_surface_alpha_for_mode(ion_mode, !tp.is_light);
        let glass_floor = if tp.is_light {
            target_alpha.saturating_sub(14).max(212)
        } else {
            target_alpha.saturating_sub(24).max(178)
        };
        let glass_ceil = if tp.is_light { 232 } else { 208 };
        for c in [&mut self.fill_top, &mut self.fill_bottom] {
            if c.a() > 0 && c.a() < 255 {
                let a = c.a().clamp(glass_floor, glass_ceil);
                *c = Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a);
            }
        }
        self
    }

    /// 供输入舱、焦点胶囊、右翼停靠坞等工作台内层玻璃组件启用受控 L1 柔化模糊。
    /// Focus 纯实底态 / 低功耗模式 / 纸墨零折射主题严格返回 0 模糊，绝不误开。
    #[inline]
    pub fn with_inner_l1_glass(mut self, tp: &ThemePalette, strength_scale: f32) -> Self {
        let ion_mode = crate::theme::active_ion_window_mode();
        let (glass_blur_px, non_ion_surface_override) =
            crate::theme::with_active_theme_overrides(|ov| {
                let non_ion = ov.surface_style.is_some()
                    && ov.surface_style != Some(crate::theme::SurfaceStyleOverride::LiquidGlass);
                (ov.glass_blur_px, non_ion)
            });
        if crate::ion::is_focus_solid_canvas(ion_mode)
            || crate::theme::is_low_power_lite_mode()
            || crate::theme::active_motion_mode() == crate::theme::MotionMode::Off
            || glass_blur_px == Some(0)
            || tp.glass_refraction <= 0.005
        {
            self.ion_frost = 0.0;
            self.refraction_strength = 0.0;
            self.blur_mix = 0.0;
            self.blur_layer = BlurSourceLayer::None;
            return self;
        }
        let scale = strength_scale.clamp(0.35, 1.25);
        let norm_glass = (tp.glass_refraction / 0.06).clamp(0.0, 1.0);
        let blur_scale = glass_blur_px
            .map(|px| (px.min(48) as f32 / 24.0).clamp(0.35, 1.25))
            .unwrap_or(1.0);
        self.blur_layer = BlurSourceLayer::L1StageBackdrop;
        self.refraction_strength = (tp.glass_refraction * 0.75).clamp(0.0, 0.05);
        self.blur_mix = ((0.22 + 0.14 * norm_glass) * scale * blur_scale).clamp(0.18, 0.38);
        self.glass_gloss = self.glass_gloss.max(0.45);
        self.top_border_boost = self.top_border_boost.max(0.70);
        if crate::ion::is_ion_preset_active() && tp.id == crate::theme::ThemeId::IonTide && !non_ion_surface_override {
            self.ion_frost = (0.42 * scale).clamp(0.20, 0.62);
        }
        self
    }

    /// 链式启用双色对角光轨渐变描边与霓虹外辉光（左上 `alt` -> 右下 `border_color`）。
    #[inline]
    pub fn with_dual_rail(mut self, alt: Color32, glow: f32) -> Self {
        self.border_color_alt = alt;
        self.dual_rail_glow = glow.clamp(0.0, 2.0);
        self
    }

    /// 链式写入单次 45° 精密扫光进度（仅 `0.001..0.999` 有效，其余自动置 `-1.0` 休眠关闭）。
    #[inline]
    pub fn with_sweep_progress(mut self, progress: f32) -> Self {
        self.sweep_progress = if progress.is_finite() && progress > 0.001 && progress < 0.999 {
            progress.clamp(0.0, 1.0)
        } else {
            -1.0
        };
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

pub const ION_MAX_ORBS: usize = 17;
pub const ION_MAX_RIPPLES: usize = 8;
pub const ION_MAX_DIVE_RINGS: usize = 3;
pub const ION_MAX_MORPH_ORBS: usize = 12;

/// 全站共享的 ION 星潮 v6.2 物理流体帧状态（每帧由主循环写入一次，供所有 SDF 组件与全屏 OpenGL 3.3 着色器共享）。
#[derive(Debug, Clone, Copy)]
pub struct IonFluidFrameState {
    pub elapsed: f32,
    pub mouse_uv: [f32; 2],
    #[allow(dead_code)]
    pub mouse_vel: [f32; 2],
    pub has_mouse: bool,
    pub click_uv: [f32; 2],
    pub click_age: f32,
    /// 6 颗兼容快照 `[x_uv, y_uv, radius, phase]`（取自前 6 颗主力水珠）
    pub droplets: [[f32; 4]; 6],
    /// 17 颗实时 Smooth-Min 物理融珠 `[x_aspect, y_aspect, radius, tint(0=cyan,1=gold)]`（GLSL 中心宽高比坐标系）
    pub orbs: [[f32; 4]; ION_MAX_ORBS],
    /// 8 组实时扩散波纹 `[x_aspect, y_aspect, age, strength]`
    pub ripples: [[f32; 4]; ION_MAX_RIPPLES],
    /// 当前奇点潮涌/点击爆发强度（衰减回 0）
    pub surge: f32,
    /// 页面切换融核→裂变进度（`0.0..=1.0`，`1.0` 休眠）
    #[allow(dead_code)]
    pub transition_t: f32,
    #[allow(dead_code)]
    pub transition_origin: [f32; 2],
    /// v6.2 一镜到底深潜光学状态
    pub oneshot_active: bool,
    pub depth_z: f32,
    pub dim_bg: f32,
    pub drop_gain: f32,
    /// 3 槽位并发水压透镜环 `[cx_aspect, cy_aspect, radius, signed_strength]`
    pub dive_rings: [[f32; 4]; ION_MAX_DIVE_RINGS],
    /// 12 颗 Smooth-Min 可打断重组融珠 `[x_aspect, y_aspect, radius, tint]`
    pub morph_orbs: [[f32; 4]; ION_MAX_MORPH_ORBS],
    pub morph_alpha: f32,
    /// 解析悬链线水晶弯液面桥 `[ax, ay, bx, by]` & `[active_strength, waist_r]`
    pub bridge_seg: [f32; 4],
    pub bridge_meta: [f32; 2],
    /// 抛物线飞入对话舱的彩虹水珠 `[x_aspect, y_aspect, radius, glow]`
    pub flight_orb: [f32; 4],
    /// 双纹理球面棱镜水波切壁纸 `[ox_aspect, oy_aspect, radius, active_strength]`
    pub wp_wave: [f32; 4],
    /// 当前 & 上一张壁纸纹理及 Cover UV `[u0, v0, u1, v1]`
    pub cur_wp_tex: Option<egui::TextureId>,
    pub cur_wp_cover_uv: [f32; 4],
    pub prev_wp_tex: Option<egui::TextureId>,
    pub prev_wp_cover_uv: [f32; 4],
    /// 实时光学协议参数快照
    pub optics: crate::ion::IonOpticsConfig,
}

impl Default for IonFluidFrameState {
    fn default() -> Self {
        let mut orbs = [[0.0_f32; 4]; ION_MAX_ORBS];
        for i in 0..ION_MAX_ORBS {
            let a = (i as f32 / (ION_MAX_ORBS - 1) as f32) * std::f32::consts::TAU;
            let is_hero = i < 3;
            let rad = if is_hero {
                0.072 + (i % 2) as f32 * 0.020
            } else if i == ION_MAX_ORBS - 1 {
                0.068
            } else {
                0.028 + (i % 4) as f32 * 0.011
            };
            let orbit = if is_hero {
                0.13 + i as f32 * 0.075
            } else {
                0.25 + (i % 4) as f32 * 0.095
            };
            orbs[i] = [
                a.cos() * orbit - 0.08,
                a.sin() * orbit * 0.78 + 0.04,
                rad,
                if i % 3 == 0 { 1.0 } else { 0.0 },
            ];
        }
        Self {
            elapsed: 0.0,
            mouse_uv: [0.5, 0.5],
            mouse_vel: [0.0, 0.0],
            has_mouse: false,
            click_uv: [0.5, 0.5],
            click_age: -1.0,
            droplets: [
                [0.92, 0.16, 0.056, 0.0],
                [0.90, 0.50, 0.042, 1.1],
                [0.93, 0.84, 0.050, 2.4],
                [0.48, 0.22, 0.044, 0.7],
                [0.08, 0.84, 0.043, 3.2],
                [0.55, 0.88, 0.036, 4.0],
            ],
            orbs,
            ripples: [[0.0, 0.0, 99.0, 0.0]; ION_MAX_RIPPLES],
            surge: 0.0,
            transition_t: 1.0,
            transition_origin: [0.5, 0.5],
            oneshot_active: false,
            depth_z: 0.0,
            dim_bg: 0.14,
            drop_gain: 1.0,
            dive_rings: [[0.0; 4]; ION_MAX_DIVE_RINGS],
            morph_orbs: [[0.0; 4]; ION_MAX_MORPH_ORBS],
            morph_alpha: 0.0,
            bridge_seg: [0.0; 4],
            bridge_meta: [0.0, 0.016],
            flight_orb: [0.0; 4],
            wp_wave: [0.0; 4],
            cur_wp_tex: None,
            cur_wp_cover_uv: [0.0, 0.0, 1.0, 1.0],
            prev_wp_tex: None,
            prev_wp_cover_uv: [0.0, 0.0, 1.0, 1.0],
            optics: crate::ion::IonOpticsConfig::default(),
        }
    }
}

static GLOBAL_ION_FLUID: Mutex<Option<IonFluidFrameState>> = Mutex::new(None);

pub fn update_ion_fluid_frame(state: IonFluidFrameState) {
    if let Ok(mut g) = GLOBAL_ION_FLUID.lock() {
        *g = Some(state);
    }
}

pub fn current_ion_fluid_frame() -> IonFluidFrameState {
    GLOBAL_ION_FLUID
        .lock()
        .ok()
        .and_then(|g| *g)
        .unwrap_or_default()
}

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
        (style.shadow_blur * 2.2 + style.shadow_offset.x.abs().max(style.shadow_offset.y.abs()))
            .clamp(2.0, 44.0)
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

/// 解析送入 `FRAG_SDF_SURFACE` 的实际奶油散景混合度 (`u_blur_mix`)：
/// 1. Focus 纯实底 / 低功耗 / 无模糊层或无模糊纹理时严格返回 `0.0`；
/// 2. 优先使用 `style.blur_mix`；若旧调用方仅设置了 `blur_layer` 或 `refraction_strength`，平滑兜底到 `0.28..=0.46`。
#[inline]
pub fn effective_gl_blur_mix(style: &SdfSurfaceStyle, has_blur_tex: bool) -> f32 {
    if !has_blur_tex
        || style.blur_layer == BlurSourceLayer::None
        || crate::theme::is_low_power_lite_mode()
        || crate::ion::is_focus_solid_canvas(crate::theme::active_ion_window_mode())
        || crate::theme::active_motion_mode() == crate::theme::MotionMode::Off
    {
        return 0.0;
    }
    if style.blur_mix > 0.002 {
        return style.blur_mix.clamp(0.0, 0.62);
    }
    let r = style.refraction_strength;
    if r <= 0.002 {
        match style.blur_layer {
            BlurSourceLayer::L2ModalRackFocus => 0.42,
            BlurSourceLayer::L1StageBackdrop => 0.34,
            BlurSourceLayer::None => 0.0,
        }
    } else if r <= 0.08 {
        let t = (r / 0.06).clamp(0.0, 1.0);
        0.28 + t * 0.16
    } else {
        r.clamp(0.0, 0.62)
    }
}

/// 解析送入 `FRAG_SDF_SURFACE` 的几何透镜折射增益 (`u_refract_gain`)，严格锁死 `<= 0.06`（ST-LG-1）。
#[inline]
pub fn effective_gl_refraction_gain(style: &SdfSurfaceStyle, has_blur_tex: bool) -> f32 {
    if effective_gl_blur_mix(style, has_blur_tex) <= 0.002 {
        return 0.0;
    }
    if style.refraction_strength <= 0.002 {
        0.04
    } else {
        style.refraction_strength.clamp(0.0, 0.06)
    }
}

/// 解析送入 `FRAG_SDF_SURFACE` 的暗底自适应边缘散射霜化系数 (`u_ion_frost`)，严格锁死 `[0.0, 0.62]`（JOUSKA 4.6.1）。
#[inline]
pub fn effective_gl_ion_frost(style: &SdfSurfaceStyle, has_blur_tex: bool) -> f32 {
    if effective_gl_blur_mix(style, has_blur_tex) <= 0.002 {
        return 0.0;
    }
    style.ion_frost.clamp(0.0, 0.62)
}

#[allow(clippy::too_many_arguments)]
pub(crate) unsafe fn emit_gl_sdf_draw(
    gl: &glow::Context,
    eng: &SoulGfxGlEngine,
    info: &PaintCallbackInfo,
    inner_rect: Rect,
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

    if let Some(loc) = &u.surface_center {
        // Keep egui's untranslated extent for the SDF. viewport_in_pixels()
        // is clipped to the framebuffer and is only valid for rasterization.
        let center = info.viewport.center();
        gl.uniform_2_f32(Some(loc), center.x * ppp, center.y * ppp);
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
    if let Some(loc) = &u.ppp {
        gl.uniform_1_f32(Some(loc), ppp);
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
    let ion_optics_allowed = !crate::theme::is_low_power_lite_mode()
        && !crate::ion::is_focus_solid_canvas(crate::theme::active_ion_window_mode())
        && crate::theme::active_motion_mode() != crate::theme::MotionMode::Off;
    if let Some(loc) = &u.dual_rail_glow {
        let dg = if ion_optics_allowed {
            style.dual_rail_glow.max(0.0)
        } else {
            0.0
        };
        gl.uniform_1_f32(Some(loc), dg);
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
    if let Some(loc) = &u.shadow_pad {
        gl.uniform_1_f32(Some(loc), shadow_pad_points(style) * ppp);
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
    if let Some(loc) = &u.hud_grid_alpha {
        gl.uniform_1_f32(Some(loc), style.hud_grid_alpha.clamp(0.0, 0.35));
    }
    if let Some(loc) = &u.sweep_progress {
        let p = if style.sweep_progress.is_finite() {
            style.sweep_progress
        } else {
            -1.0
        };
        gl.uniform_1_f32(Some(loc), p);
    }
    let eff_blur_mix = effective_gl_blur_mix(style, blur_tex_opt.is_some());
    let eff_refract = effective_gl_refraction_gain(style, blur_tex_opt.is_some());
    let eff_ion_frost = effective_gl_ion_frost(style, blur_tex_opt.is_some());
    if let Some(loc) = &u.ion_frost {
        gl.uniform_1_f32(Some(loc), eff_ion_frost);
    }
    let fluid_snap = current_ion_fluid_frame();
    if let Some(loc) = &u.time {
        let raw_t = if style.anim_time > 0.0001 {
            style.anim_time
        } else {
            fluid_snap.elapsed
        };
        let t = if ion_optics_allowed && raw_t.is_finite() {
            match crate::theme::active_motion_mode() {
                crate::theme::MotionMode::Full => raw_t.rem_euclid(6283.185),
                crate::theme::MotionMode::Reduced => (raw_t * 0.22).rem_euclid(6283.185),
                crate::theme::MotionMode::Off => 0.0,
            }
        } else {
            0.0
        };
        gl.uniform_1_f32(Some(loc), t);
    }
    if let Some(loc) = &u.caustic_gain {
        let cg = if ion_optics_allowed && style.caustic_gain.is_finite() {
            style.caustic_gain.clamp(0.0, 1.0)
        } else {
            0.0
        };
        gl.uniform_1_f32(Some(loc), cg);
    }
    if let Some(loc) = &u.ion_tactical_ticks {
        let tt = if ion_optics_allowed && style.ion_tactical_ticks.is_finite() {
            style.ion_tactical_ticks.clamp(0.0, 1.0)
        } else {
            0.0
        };
        gl.uniform_1_f32(Some(loc), tt);
    }
    if let Some(loc) = &u.click_uv {
        gl.uniform_2_f32(Some(loc), fluid_snap.click_uv[0], fluid_snap.click_uv[1]);
    }
    if let Some(loc) = &u.click_age {
        let age = if ion_optics_allowed && fluid_snap.click_age >= 0.0 {
            fluid_snap.click_age
        } else {
            -1.0
        };
        gl.uniform_1_f32(Some(loc), age);
    }
    if let Some(loc) = &u.global_mouse_uv {
        gl.uniform_2_f32(Some(loc), fluid_snap.mouse_uv[0], fluid_snap.mouse_uv[1]);
    }
    if let Some(loc) = &u.has_global_mouse {
        gl.uniform_1_f32(
            Some(loc),
            if ion_optics_allowed && fluid_snap.has_mouse { 1.0 } else { 0.0 },
        );
    }
    if let Some(loc) = &u.panel_warp {
        let warp = if ion_optics_allowed && style.caustic_gain > 0.01 {
            (fluid_snap.optics.panel_warp_px / 34.0).clamp(0.0, 1.8)
        } else {
            0.0
        };
        gl.uniform_1_f32(Some(loc), warp);
    }
    if let Some(loc) = &u.surge {
        let sg = if ion_optics_allowed {
            fluid_snap.surge.clamp(0.0, 2.2)
        } else {
            0.0
        };
        gl.uniform_1_f32(Some(loc), sg);
    }
    if let Some(loc) = &u.refract_gain {
        gl.uniform_1_f32(Some(loc), eff_refract);
    }
    if let Some(loc) = &u.blur_mix {
        gl.uniform_1_f32(Some(loc), eff_blur_mix);
    }
    if let Some(loc) = &u.glass_gloss {
        let gg = if ion_optics_allowed {
            style.glass_gloss.clamp(0.0, 1.2)
        } else {
            0.0
        };
        gl.uniform_1_f32(Some(loc), gg);
    }
    if let Some(loc) = &u.top_border_boost {
        let tb = if ion_optics_allowed {
            style.top_border_boost.clamp(0.0, 1.2)
        } else {
            0.0
        };
        gl.uniform_1_f32(Some(loc), tb);
    }

    if let Some(tex) = blur_tex_opt.filter(|_| eff_blur_mix > 0.002) {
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
    gl.active_texture(glow::TEXTURE1);
    gl.bind_texture(glow::TEXTURE_2D, None);
    gl.active_texture(glow::TEXTURE0);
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
        let _guard=crate::theme::TEST_GLOBAL_THEME_LOCK.lock().unwrap_or_else(|e|e.into_inner());
        let before=crate::theme::active_ui_preset();
        use crate::ui_preset::UiPreset;
        crate::theme::set_active_ui_preset(UiPreset::IonStarTide);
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
            if theme == ThemeId::IonTide {
                assert_eq!(style.ion_frost, 0.0);
                let shell = style.with_outer_l1_glass(&tp);
                assert_eq!(shell.blur_layer, BlurSourceLayer::L1StageBackdrop);
                assert!(
                    (0.0..=0.06).contains(&shell.refraction_strength),
                    "IonTide ST-LG-1 UV refraction must stay <= 0.06, got {}",
                    shell.refraction_strength
                );
                assert!(
                    (0.32..=0.50).contains(&shell.blur_mix),
                    "IonTide outer L1 glass blur_mix must sit in visible frosted range 0.32..=0.50, got {}",
                    shell.blur_mix
                );
                assert!(shell.ion_frost > 0.);
                for other in [UiPreset::Classic,UiPreset::TideArc] {
                    crate::theme::set_active_ui_preset(other);
                    let normal=SdfSurfaceStyle::from_theme(&tp,None,None,None,None,true,None);
                    let surface=normal.with_outer_l1_glass(&tp);
                    assert_eq!(surface.ion_frost,0.0);
                    assert_eq!(surface.caustic_gain,0.0);
                }
                crate::theme::set_active_ui_preset(UiPreset::IonStarTide);
            }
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

        crate::theme::set_active_ui_preset(before);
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

    #[test]
    fn all_seven_surface_styles_produce_distinct_sdf_geometry_and_optics() {
        use crate::theme::{effective_palette_for, SurfaceStyleOverride, ThemeOverrides};

        let build_for = |style: SurfaceStyleOverride| {
            let ov = ThemeOverrides {
                surface_style: Some(style),
                glass_blur_px: Some(36),
                ..ThemeOverrides::default()
            };
            let tp = effective_palette_for(ThemeId::AbyssalBiolume, &ov);
            SdfSurfaceStyle::from_theme_with_overrides(
                &tp,
                &ov,
                None,
                None,
                Some(tp.accent_primary),
                None,
                true,
                None,
            )
        };

        let glass = build_for(SurfaceStyleOverride::Glass);
        let liquid = build_for(SurfaceStyleOverride::LiquidGlass);
        let paper = build_for(SurfaceStyleOverride::Paper);
        let chamfer = build_for(SurfaceStyleOverride::Chamfer);
        let bookmark = build_for(SurfaceStyleOverride::Bookmark);
        let double_rim = build_for(SurfaceStyleOverride::DoubleRim);
        let solid = build_for(SurfaceStyleOverride::Solid);

        // 1. Glass: 显式覆盖启用受控 L1 模糊（严格 <= 0.06 ST-LG-1 护栏）+ 16px 圆角
        assert_eq!(glass.shape, ClipShape::RoundedRect { radius: 16.0 });
        assert_eq!(glass.blur_layer, BlurSourceLayer::L1StageBackdrop);
        assert!(glass.refraction_strength > 0.01 && glass.refraction_strength <= 0.06);

        // 2. LiquidGlass: 20px 圆角 + 受控更强 L1 液态折射（<= 0.06）+ 双轨镜面流光 + 悬浮深投影
        assert_eq!(liquid.shape, ClipShape::RoundedRect { radius: 20.0 });
        assert_eq!(liquid.blur_layer, BlurSourceLayer::L1StageBackdrop);
        assert!(liquid.refraction_strength > glass.refraction_strength && liquid.refraction_strength <= 0.06);
        assert!(liquid.dual_rail_glow >= 0.22);
        assert!(liquid.shadow_blur > glass.shadow_blur);

        // 3. Paper: 4px 微角 + 0.75px 乌丝外框 + 3.5px 内缩双框 + 高纤维噪点 + 零模糊
        assert_eq!(paper.shape, ClipShape::RoundedRect { radius: 4.0 });
        assert!((paper.border_width - 0.75).abs() < 1e-4);
        assert!((paper.double_border_inset - 0.0).abs() < 1e-4);
        assert!(paper.noise_amount <= 0.0078);
        assert_eq!(paper.blur_layer, BlurSourceLayer::None);

        // 4. Chamfer: 非对称 45° 斜切八边形 + 1.35px 战术边线
        assert_eq!(
            chamfer.shape,
            ClipShape::Chamfer45 {
                corners: [5.0, 14.0, 5.0, 14.0]
            }
        );
        assert!((chamfer.border_width - 1.35).abs() < 1e-4);

        // 5. Bookmark: 12px 纸感圆角 + 零折射
        assert_eq!(bookmark.shape, ClipShape::RoundedRect { radius: 12.0 });
        assert_eq!(bookmark.blur_layer, BlurSourceLayer::None);
        assert!(bookmark.noise_amount <= 0.0078);

        // 6. DoubleRim: 16px 圆角 + 双轨极光描边（v4.6.1 去除多余内缩双细线，保持通透）
        assert_eq!(double_rim.shape, ClipShape::RoundedRect { radius: 16.0 });
        assert!((double_rim.double_border_inset - 0.0).abs() < 1e-4);
        assert!(double_rim.dual_rail_glow > 0.20);
        assert_ne!(double_rim.border_color_alt, Color32::TRANSPARENT);

        // 7. Solid: 零模糊 + 零折射 + 零噪点 + 零阴影 + 零高光扫光 + 纯色实底
        assert_eq!(solid.blur_layer, BlurSourceLayer::None);
        assert_eq!(solid.refraction_strength, 0.0);
        assert_eq!(solid.noise_amount, 0.0);
        assert_eq!(solid.shadow_blur, 0.0);
        assert_eq!(solid.shimmer_strength, 0.0);
        assert_eq!(solid.fill_top, solid.fill_bottom);
        assert_eq!(solid.fill_top.a(), 255);

        // 8. TacticalHud: 非对称微切角 [2,14,2,14] + 1.15px 锐利边线 + 0 Kawase 模糊 + 0.06 微点阵 + 单次扫光可控
        let tactical = build_for(SurfaceStyleOverride::TacticalHud);
        assert_eq!(
            tactical.shape,
            ClipShape::Chamfer45 {
                corners: [2.0, 14.0, 2.0, 14.0]
            }
        );
        assert!((tactical.border_width - 1.15).abs() < 1e-4);
        assert_eq!(tactical.blur_layer, BlurSourceLayer::None);
        assert_eq!(tactical.refraction_strength, 0.0);
        assert!((tactical.hud_grid_alpha - 0.06).abs() < 1e-5);
        assert!(tactical.sweep_progress < 0.0);

        let swept = tactical.with_sweep_progress(0.42);
        assert!((swept.sweep_progress - 0.42).abs() < 1e-5);
        assert!(tactical.with_sweep_progress(1.0).sweep_progress < 0.0);
        assert!(tactical.with_sweep_progress(0.0).sweep_progress < 0.0);

        let rect = Rect::from_min_size(pos2(16.0, 16.0), vec2(240.0, 120.0));
        let tactical_shapes = build_sdf_surface_shapes(rect, &swept);
        assert!(!tactical_shapes.is_empty());
    }

    #[test]
    fn v45_liquid_glass_refraction_lift_no_zero_short_circuit_and_focus_solid_guard() {
        use crate::ion::IonWindowMode;
        use crate::theme::{set_active_ion_window_mode, ThemeId};

        set_active_ion_window_mode(IonWindowMode::Together);
        let tp = ThemeId::P3rReload.palette();
        let base = SdfSurfaceStyle::from_theme(&tp, None, None, None, None, true, None);

        // 1. 仅设置 blur_layer 但 blur_mix/refraction == 0.0 时，不再短路归零，且 UV 折射严守 <= 0.06
        let mut bare_l1 = base;
        bare_l1.blur_layer = BlurSourceLayer::L1StageBackdrop;
        bare_l1.refraction_strength = 0.0;
        bare_l1.blur_mix = 0.0;
        assert!(effective_gl_blur_mix(&bare_l1, true) >= 0.32);
        assert!(effective_gl_refraction_gain(&bare_l1, true) <= 0.06);

        let mut bare_l2 = base;
        bare_l2.blur_layer = BlurSourceLayer::L2ModalRackFocus;
        bare_l2.refraction_strength = 0.0;
        bare_l2.blur_mix = 0.0;
        assert!(effective_gl_blur_mix(&bare_l2, true) >= 0.40);
        assert!(effective_gl_refraction_gain(&bare_l2, true) <= 0.06);

        // 2. 旧调用方 0.05 值自动映射至肉眼可见磨砂区间，无纹理时严格 0.0
        let mut legacy = base;
        legacy.blur_layer = BlurSourceLayer::L1StageBackdrop;
        legacy.refraction_strength = 0.05;
        legacy.blur_mix = 0.0;
        let remapped = effective_gl_blur_mix(&legacy, true);
        assert!((0.36..=0.46).contains(&remapped), "got {remapped}");
        assert_eq!(effective_gl_blur_mix(&legacy, false), 0.0);
        assert_eq!(effective_gl_refraction_gain(&legacy, false), 0.0);

        // 3. for_surface & with_outer_l1_glass / with_inner_l1_glass 输出真实液态玻璃增益并严守 LG-002
        let outer = SdfSurfaceStyle::for_surface(&tp, SurfaceRole::OuterShell, None, None, None, None);
        assert_eq!(outer.blur_layer, BlurSourceLayer::L1StageBackdrop);
        assert!((0.32..=0.50).contains(&outer.blur_mix));
        assert!(outer.refraction_strength <= 0.06);

        let chrome = SdfSurfaceStyle::for_surface(&tp, SurfaceRole::FloatingChrome, None, None, None, None);
        assert_eq!(chrome.blur_layer, BlurSourceLayer::L1StageBackdrop);
        assert!(chrome.blur_mix >= 0.42);
        assert!(chrome.shadow_blur <= 4.0);

        let relief = SdfSurfaceStyle::for_surface(&tp, SurfaceRole::EmbeddedRelief, None, None, None, None);
        assert_eq!(relief.blur_layer, BlurSourceLayer::None);
        assert_eq!(relief.blur_mix, 0.0);
        assert!(relief.shadow_blur <= 3.5);

        let inner = base.with_inner_l1_glass(&tp, 0.85);
        assert_eq!(inner.blur_layer, BlurSourceLayer::L1StageBackdrop);
        assert!((0.18..=0.38).contains(&inner.blur_mix));
        assert!(inner.refraction_strength <= 0.06);

        // 4. Focus 纯实底模式严格 0 模糊 + alpha 255
        set_active_ion_window_mode(IonWindowMode::Focus);
        let focus_outer = base.with_outer_l1_glass(&tp);
        assert_eq!(focus_outer.blur_layer, BlurSourceLayer::None);
        assert_eq!(focus_outer.blur_mix, 0.0);
        assert_eq!(focus_outer.refraction_strength, 0.0);
        assert_eq!(focus_outer.fill_top.a(), 255);
        assert_eq!(effective_gl_blur_mix(&outer, true), 0.0);
        assert_eq!(effective_gl_refraction_gain(&outer, true), 0.0);

        // 恢复 Together 避免污染并行单测
        set_active_ion_window_mode(IonWindowMode::Together);
    }

    #[test]
    fn v462_optical_bounds_zero_clip_shadow_ion_frost_and_vibrancy() {
        use crate::ion::IonWindowMode;
        use crate::theme::{set_active_ion_window_mode, ThemeId};

        set_active_ion_window_mode(IonWindowMode::Together);
        let tp = ThemeId::IonTide.palette();
        let outer = SdfSurfaceStyle::for_surface(&tp, SurfaceRole::OuterShell, None, None, None, None);

        // 1. u_ion_frost clamped strictly to [0.0, 0.62]
        let mut high_frost = outer;
        high_frost.ion_frost = 1.5;
        assert!((effective_gl_ion_frost(&high_frost, true) - 0.62).abs() < 1e-6);
        assert_eq!(effective_gl_ion_frost(&high_frost, false), 0.0);
        let mut neg_frost = outer;
        neg_frost.ion_frost = -0.3;
        assert_eq!(effective_gl_ion_frost(&neg_frost, true), 0.0);

        // 2. Zero-clip shadow pad covers full blur + offset
        let mut shadowed = outer;
        shadowed.shadow_blur = 16.0;
        shadowed.shadow_offset = vec2(2.0, 6.0);
        shadowed.shadow_color = Color32::from_rgba_unmultiplied(0, 0, 0, 128);
        let pad = shadow_pad_points(&shadowed);
        assert!(
            pad >= shadowed.shadow_blur * 2.0 + shadowed.shadow_offset.y.abs() - 0.01
                && pad <= 44.0,
            "shadow_pad_points={pad} must cover shadow reach within [2, 44]"
        );

        // 3. Noise and refraction caps + shader contains JOUSKA 4.6.1 optical contracts
        assert!(outer.noise_amount <= 0.0078);
        assert!(outer.refraction_strength <= 0.06);
        assert!(shaders::FRAG_SDF_SURFACE.contains("clamp(frost, 0.0, 0.62)"));
        assert!(shaders::FRAG_SDF_SURFACE.contains("vec3(0.2126, 0.7152, 0.0722)"));
        assert!(shaders::FRAG_SDF_SURFACE.contains("(u_is_light > 0.5) ? 1.16 : 1.42"));
        assert!(shaders::FRAG_SDF_SURFACE.contains("pad_window = 1.0 - smoothstep"));
        assert!(shaders::FRAG_SDF_SURFACE.contains("u_glass_gloss"));
        assert!(shaders::FRAG_SDF_SURFACE.contains("diag135"));
    }
}
