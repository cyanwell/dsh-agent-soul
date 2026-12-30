//! `soul_gfx::aesthetics` —— AgentSoul v2.6 GPU/CPU 双通路高审美动效原语库：
//! 1. `paint_mood_border_beam`：移植 HORIZON 绕边情绪流光边框（支持 `MoodBeamState` 与字符串直连，严守 `MotionMode`）；
//! 2. `paint_horizon_event_horizon_backdrop`：深空引力透镜黑洞光子环 + 6 层细微戴森轨道弧线（GLSL 330 Core + 高精矢量双通路）；
//! 3. `paint_p3r_diagonal_wipe`：P3R Reload 招牌 280ms 对角线电青+绯红战术斜切扫屏转场；
//! 4. `paint_rack_focus_scrim`：HORIZON 电影级 Rack-Focus 景深柔焦遮罩（GL 自动联动 L2 Dual-Kawase，CPU 多层径向景深降级）。

use crate::soul_gfx::blur_cache::paint_rack_focus_backdrop_alpha;
use crate::soul_gfx::gl_state::{is_gl_ready, FastCallbackGuard};
use crate::soul_gfx::{with_global_gl_engine, SoulGfxGlEngine};
use crate::theme::{palette, MotionMode, ThemeId, ThemePalette};
use crate::ui_motion::{SpringConfig, SpringState};
use eframe::glow::{self, HasContext};
use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, FontId, PaintCallbackInfo, Painter, Pos2, Rect,
    Shape, Stroke, StrokeKind,
};
use std::f32::consts::{FRAC_PI_2, PI, TAU};
use std::sync::Arc;

/// 绕边情绪流光边框实时情绪状态（直接对接 `always-on-intent v2.5.0` 情绪引擎输出）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum MoodBeamState {
    /// 专注 / 深度思考（冰川电青 × 皇家钴蓝）
    Focused,
    /// 好奇 / 探索 / 调用工具（星穹靛紫 × 冰电青）
    Curious,
    /// 愉悦 / 灵感达成（翡翠极光 × 暖星金）
    Delighted,
    /// 警觉 / 异常告警（绯红炽光 × 引力琥珀）
    Alert,
    /// 疲惫 / 轻度休眠（暮云淡紫 × 深海靛蓝）
    Fatigued,
    /// 静谧 / 常态待机（柔和浅海蓝微光）
    #[default]
    Calm,
}

impl MoodBeamState {
    /// 宽松解析来自后端或情绪引擎的字符串标签（中英文同义词全覆盖，未知态回退 `Calm`）。
    pub fn from_str_loose(raw: &str) -> Self {
        let s = raw.trim().to_ascii_lowercase();
        if s.is_empty() {
            return Self::Calm;
        }
        if s.contains("focus")
            || s.contains("think")
            || s.contains("work")
            || s.contains("deep")
            || s.contains("专注")
            || s.contains("思考")
            || s.contains("推进")
        {
            Self::Focused
        } else if s.contains("curious")
            || s.contains("explor")
            || s.contains("tool")
            || s.contains("search")
            || s.contains("好奇")
            || s.contains("探索")
            || s.contains("检索")
        {
            Self::Curious
        } else if s.contains("delight")
            || s.contains("happy")
            || s.contains("joy")
            || s.contains("excit")
            || s.contains("愉悦")
            || s.contains("开心")
            || s.contains("喜悦")
            || s.contains("灵感")
        {
            Self::Delighted
        } else if s.contains("alert")
            || s.contains("warn")
            || s.contains("err")
            || s.contains("urgent")
            || s.contains("stress")
            || s.contains("警觉")
            || s.contains("告警")
            || s.contains("异常")
        {
            Self::Alert
        } else if s.contains("fatigu")
            || s.contains("tired")
            || s.contains("sleep")
            || s.contains("drowsy")
            || s.contains("疲惫")
            || s.contains("困")
            || s.contains("休眠")
        {
            Self::Fatigued
        } else {
            Self::Calm
        }
    }

    /// 返回 `(主光头色, 拖尾副色, 旋转角速度 rad/s, 能量基准 0.0..=1.0)`。
    #[inline]
    pub fn visual_profile(self) -> (Color32, Color32, f32, f32) {
        match self {
            Self::Focused => (
                Color32::from_rgb(0x38, 0xBD, 0xF8),
                Color32::from_rgb(0x1D, 0x5B, 0xFF),
                1.85,
                0.92,
            ),
            Self::Curious => (
                Color32::from_rgb(0x81, 0x8C, 0xF8),
                Color32::from_rgb(0x38, 0xBD, 0xF8),
                2.10,
                0.94,
            ),
            Self::Delighted => (
                Color32::from_rgb(0x34, 0xD3, 0x99),
                Color32::from_rgb(0xFB, 0xBF, 0x24),
                1.65,
                0.90,
            ),
            Self::Alert => (
                Color32::from_rgb(0xFB, 0x71, 0x85),
                Color32::from_rgb(0xF5, 0x9E, 0x0B),
                2.75,
                0.98,
            ),
            Self::Fatigued => (
                Color32::from_rgb(0xA7, 0x8B, 0xFA),
                Color32::from_rgb(0x60, 0xA5, 0xFA),
                0.75,
                0.62,
            ),
            Self::Calm => (
                Color32::from_rgb(0x60, 0xA5, 0xFA),
                Color32::from_rgb(0x93, 0xC5, 0xFD),
                0.55,
                0.58,
            ),
        }
    }
}

impl From<&str> for MoodBeamState {
    #[inline]
    fn from(s: &str) -> Self {
        Self::from_str_loose(s)
    }
}

impl From<&String> for MoodBeamState {
    #[inline]
    fn from(s: &String) -> Self {
        Self::from_str_loose(s.as_str())
    }
}

impl From<Option<&str>> for MoodBeamState {
    #[inline]
    fn from(opt: Option<&str>) -> Self {
        opt.map(Self::from_str_loose).unwrap_or(Self::Calm)
    }
}

/// 1. 绕边情绪流光边框（Orbiting Mood Border Beam，移植自 HORIZON CSS `conic-gradient` 旋转流光）。
///
/// - 支持 `MoodBeamState` 或直接传入情绪引擎字符串（如 `"focused"` / `"curious"` / `"alert"`）；
/// - 严格尊重 `MotionMode::Off`（冻结在优雅静态迎光角，零空转重绘）与 `MotionMode::Reduced`（0.25x 柔缓降速）。
pub fn paint_mood_border_beam(
    painter: &Painter,
    rect: Rect,
    corner_radius: f32,
    emotion_state: impl Into<MoodBeamState>,
    elapsed: f32,
    motion_mode: MotionMode,
) {
    if rect.width() < 8.0 || rect.height() < 8.0 {
        return;
    }
    let state: MoodBeamState = emotion_state.into();
    let (head_col, tail_col, angular_speed, base_gain) = state.visual_profile();
    let safe_t = if elapsed.is_finite() {
        elapsed.rem_euclid(10_000.0)
    } else {
        0.0
    };

    // MotionMode::Off -> 静态克制迎光弧，不驱动动画空转
    if motion_mode == MotionMode::Off {
        let cr = CornerRadius::same(
            corner_radius
                .clamp(0.0, (rect.width().min(rect.height()) * 0.5).min(48.0))
                .round() as u8,
        );
        let static_col = palette::mix_color(
            head_col,
            tail_col,
            0.35,
            (92.0 * base_gain).clamp(32.0, 128.0) as u8,
        );
        painter.rect_stroke(
            rect,
            cr,
            Stroke::new(1.25_f32, static_col),
            StrokeKind::Inside,
        );
        return;
    }

    let speed_mul = match motion_mode {
        MotionMode::Full => 1.0_f32,
        MotionMode::Reduced => 0.25_f32,
        MotionMode::Off => 0.0_f32,
    };
    let gain_mul = match motion_mode {
        MotionMode::Full => base_gain,
        MotionMode::Reduced => base_gain * 0.72,
        MotionMode::Off => base_gain * 0.45,
    };
    let beam_angle = (safe_t * angular_speed * speed_mul).rem_euclid(TAU);

    let pts = sample_rounded_rect_perimeter(rect, corner_radius, 64);
    let n = pts.len();
    if n < 4 {
        return;
    }
    let center = rect.center();
    let specular_white = Color32::from_rgb(0xF5, 0xFB, 0xFF);

    for i in 0..n {
        let p0 = pts[i];
        let p1 = pts[(i + 1) % n];
        let mid = pos2((p0.x + p1.x) * 0.5, (p0.y + p1.y) * 0.5);
        let seg_ang = (mid.y - center.y).atan2(mid.x - center.x);
        // 计算顺时针落后于主光头的角距离 d in [0, TAU)
        let lag = (beam_angle - seg_ang).rem_euclid(TAU);

        // 主光弧（约 115° 拖尾，前端收尖，后端柔淡）+ 对向 180° 极克制副反射（约 55°）
        let primary_w = if lag < 2.05 {
            let u = lag / 2.05;
            let lead = (lag / 0.14).clamp(0.0, 1.0);
            let trail = (1.0 - u).powf(1.85);
            lead * trail
        } else {
            0.0
        };
        let opp_lag = (lag - PI).rem_euclid(TAU);
        let secondary_w = if opp_lag < 0.95 {
            let u = opp_lag / 0.95;
            let lead = (opp_lag / 0.16).clamp(0.0, 1.0);
            lead * (1.0 - u).powf(2.1) * 0.34
        } else {
            0.0
        };

        let intensity = (primary_w + secondary_w).clamp(0.0, 1.0) * gain_mul;
        if intensity <= 0.025 {
            continue;
        }

        let grad_t = (lag / 2.05).clamp(0.0, 1.0);
        let base_rgb = palette::mix_color(head_col, tail_col, grad_t, 255);
        let core_rgb = if primary_w > 0.72 {
            palette::mix_color(base_rgb, specular_white, (primary_w - 0.72) * 1.4, 255)
        } else {
            base_rgb
        };

        // 外柔光晕 + 内核心高能流光刃
        let halo_a = (intensity * 62.0).clamp(0.0, 96.0) as u8;
        if halo_a > 3 {
            painter.line_segment(
                [p0, p1],
                Stroke::new(3.8_f32, palette::with_alpha(base_rgb, halo_a)),
            );
        }
        let core_a = (intensity * 235.0).clamp(0.0, 245.0) as u8;
        painter.line_segment(
            [p0, p1],
            Stroke::new(1.55_f32, palette::with_alpha(core_rgb, core_a)),
        );
    }
}

/// HORIZON 深渊钴黑宇宙 / 博物馆级瓷白晴空径向渐变底色（精准对齐 `horizon.css` `circle at 50% 48%`）。
///
/// - `is_light == false` (`HorizonVoid`)：`#01030A`（外缘）-> `#030816`（中环）-> `#07122A`（中心深渊钴蓝）；
/// - `is_light == true` (`HorizonPorcelain`)：`#E6EFFA`（外缘）-> `#F3F7FD`（中环）-> `#FBFDFF`（中心瓷白晴空）。
pub fn paint_horizon_radial_backdrop_gradient(painter: &Painter, rect: Rect, is_light: bool) {
    if rect.width() < 4.0 || rect.height() < 4.0 {
        return;
    }
    let clipped = painter.with_clip_rect(rect);
    let (c_inner, c_mid, c_outer) = if is_light {
        (
            Color32::from_rgb(0xFB, 0xFD, 0xFF),
            Color32::from_rgb(0xF3, 0xF7, 0xFD),
            Color32::from_rgb(0xE6, 0xEF, 0xFA),
        )
    } else {
        (
            Color32::from_rgb(0x07, 0x12, 0x2A),
            Color32::from_rgb(0x03, 0x08, 0x16),
            Color32::from_rgb(0x01, 0x03, 0x0A),
        )
    };
    clipped.rect_filled(rect, CornerRadius::ZERO, c_outer);

    let center = pos2(
        rect.left() + rect.width() * 0.50,
        rect.top() + rect.height() * 0.48,
    );
    let max_r = (rect.width().hypot(rect.height()) * 0.62).max(32.0);
    let steps = 16usize;
    for i in (0..steps).rev() {
        let u = (i as f32 + 1.0) / steps as f32;
        let rad = max_r * u;
        let col = if u <= 0.54 {
            palette::mix_color(c_inner, c_mid, u / 0.54, 255)
        } else {
            palette::mix_color(c_mid, c_outer, (u - 0.54) / 0.46, 255)
        };
        clipped.circle_filled(center, rad, col);
    }
}

/// 2. HORIZON V8 深空引力透镜黑洞奇点 + 双层爱因斯坦光子环 + 3 道弯折星光弧 + 倾斜 3D 丝绸吸积盘 + 6 道超细微戴森轨道环。
///
/// - OpenGL 3.3 就绪时走 `FRAG_EVENT_HORIZON` 硬件着色器叠加 6 道 `0.7px` 矢量戴森轨道；
/// - 无头测试或 CPU 模式自动无缝回退至高定 4 层矢量真黑洞 + 6 道戴森轨道绘制；
/// - 在 `HorizonVoid`（深空暗色）与 `HorizonPorcelain`（瓷白浅色）双极性下均通透克制。
pub fn paint_horizon_event_horizon_backdrop(
    painter: &Painter,
    rect: Rect,
    tp: &ThemePalette,
    emotion_hue_shift: f32,
    elapsed: f32,
    motion_mode: MotionMode,
) {
    paint_horizon_event_horizon_backdrop_scaled(
        painter,
        rect,
        tp,
        emotion_hue_shift,
        elapsed,
        motion_mode,
        1.0,
    );
}

/// 可调粒子光晕强度版本的 HORIZON V8 黑洞视界绘制（供阅读密集页压柔光晕而不盖糊黑纱）。
pub fn paint_horizon_event_horizon_backdrop_scaled(
    painter: &Painter,
    rect: Rect,
    tp: &ThemePalette,
    emotion_hue_shift: f32,
    elapsed: f32,
    motion_mode: MotionMode,
    intensity: f32,
) {
    if rect.width() < 24.0 || rect.height() < 24.0 {
        return;
    }

    let safe_shift = if emotion_hue_shift.is_finite() {
        emotion_hue_shift.clamp(-1.0, 1.0)
    } else {
        0.0
    };
    let safe_intensity = if intensity.is_finite() {
        intensity.clamp(0.15, 1.2)
    } else {
        1.0
    };
    let eff_t = match motion_mode {
        MotionMode::Full => {
            if elapsed.is_finite() {
                elapsed.rem_euclid(6283.185)
            } else {
                0.0
            }
        }
        MotionMode::Reduced => {
            if elapsed.is_finite() {
                (elapsed * 0.25).rem_euclid(6283.185)
            } else {
                0.0
            }
        }
        MotionMode::Off => 0.0,
    };

    let clipped = painter.with_clip_rect(rect);

    // 1. 主引力透镜 4 层黑洞奇点与前后 3D 丝绸吸积盘（GL 硬件着色器优先，无头/CPU 自动回退高精矢量）
    if is_gl_ready() {
        let pal_copy = *tp;
        let target_rect = rect;
        let cb = egui::PaintCallback {
            rect: target_rect,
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
                            emit_gl_event_horizon_draw(
                                gl,
                                eng,
                                &info,
                                &pal_copy,
                                safe_shift,
                                eff_t,
                                safe_intensity,
                            );
                        });
                    }
                },
            )),
        };
        clipped.add(Shape::Callback(cb));
    } else {
        paint_event_horizon_cpu_core(&clipped, rect, tp, safe_shift, eff_t, safe_intensity);
    }

    // 2. 6 道超细微低透明度戴森轨道环（0.7px，双通路共享视网膜矢量绘制，绝不喧宾夺主）
    paint_dyson_six_orbital_arcs(&clipped, rect, tp, safe_shift, eff_t, safe_intensity);
}

fn paint_event_horizon_cpu_core(
    painter: &Painter,
    rect: Rect,
    tp: &ThemePalette,
    hue_shift: f32,
    eff_t: f32,
    intensity: f32,
) {
    let min_dim = rect.width().min(rect.height()).max(64.0);
    // 居中偏上 (0.50, 0.48)，严格对齐 HORIZON V8 构图
    let center = pos2(
        rect.left() + rect.width() * 0.50,
        rect.top() + rect.height() * 0.48,
    );
    let r_horizon = (min_dim * 0.148).clamp(24.0, 195.0);

    let c_electric = if hue_shift > 0.0 {
        palette::mix_color(
            Color32::from_rgb(0x1D, 0x8A, 0xFF),
            Color32::from_rgb(0xEA, 0x48, 0x28),
            hue_shift * 0.65,
            255,
        )
    } else {
        palette::mix_color(
            Color32::from_rgb(0x1D, 0x8A, 0xFF),
            tp.accent_secondary,
            (-hue_shift) * 0.35,
            255,
        )
    };
    let c_ice_cyan = if hue_shift > 0.0 {
        palette::mix_color(
            Color32::from_rgb(0x7A, 0xEB, 0xFF),
            Color32::from_rgb(0xFF, 0x9E, 0x4C),
            hue_shift * 0.60,
            255,
        )
    } else {
        Color32::from_rgb(0x7A, 0xEB, 0xFF)
    };
    let c_diamond = Color32::from_rgb(0xF4, 0xFC, 0xFF);
    let c_abyss = Color32::from_rgb(0x0D, 0x3A, 0x9E);

    // 1. 外层柔光蓝宝石星云日冕
    let corona_steps = 9usize;
    let max_corona_r = r_horizon * 2.75;
    for i in (0..corona_steps).rev() {
        let t = i as f32 / (corona_steps as f32);
        let rad = r_horizon + (max_corona_r - r_horizon) * t;
        let col = palette::mix_color(c_electric, c_abyss, t, 255);
        let base_a = if tp.is_light { 12.0 } else { 32.0 };
        let a = ((1.0 - t).powf(2.15) * base_a * intensity).clamp(0.0, 56.0) as u8;
        if a > 0 {
            painter.circle_filled(center, rad, palette::with_alpha(col, a));
        }
    }

    // 倾斜 3D 丝绸吸积盘公共参数（倾斜角 -0.24 rad；后半盘 PI..TAU 在球后，前半盘 0..PI 掠过球下沿前方）
    let tilt = -0.24_f32;
    let cos_t = tilt.cos();
    let sin_t = tilt.sin();
    let paint_accretion_half = |front_half: bool| {
        let a_start = if front_half { 0.0_f32 } else { PI };
        let a_end = if front_half { PI } else { TAU };
        let bands: [(f32, f32, Color32, f32, f32); 5] = [
            (2.85, 0.86, c_abyss, 4.4, 0.34),
            (2.42, 0.72, c_electric, 3.6, 0.56),
            (2.02, 0.59, c_electric, 2.8, 0.74),
            (1.64, 0.47, c_ice_cyan, 2.2, 0.86),
            (1.30, 0.37, c_diamond, 1.4, 0.88),
        ];
        let segs = 36usize;
        let phase = eff_t * 0.42;
        for (idx, &(sx, sy, col, sw, w_gain)) in bands.iter().enumerate() {
            let rx = r_horizon * sx;
            let ry = r_horizon * sy;
            let mut pts = Vec::with_capacity(segs + 1);
            for i in 0..=segs {
                let u = i as f32 / segs as f32;
                let a = a_start + (a_end - a_start) * u;
                let ripple = 1.0 + 0.025 * (a * 3.0 - phase + idx as f32 * 0.9).sin();
                let ex = a.cos() * rx * ripple;
                let ey = a.sin() * ry * ripple;
                let px = center.x + ex * cos_t - ey * sin_t;
                let py = center.y + ex * sin_t + ey * cos_t;
                pts.push(pos2(px, py));
            }
            let base_a = if tp.is_light {
                if front_half {
                    42.0
                } else {
                    30.0
                }
            } else if front_half {
                138.0
            } else {
                92.0
            };
            let alpha = (base_a * w_gain * intensity).clamp(0.0, 210.0) as u8;
            if alpha > 2 {
                painter.add(Shape::line(
                    pts,
                    Stroke::new(sw, palette::with_alpha(col, alpha)),
                ));
            }
        }
    };

    // 2. 后半 3D 倾斜电光蓝丝绸吸积盘（在黑洞球体后方）
    paint_accretion_half(false);

    // 3. 3 道锐利优雅的引力透镜弯折星光弧
    let lensing_specs: [(f32, f32, f32, f32, f32); 3] = [
        (1.44, -2.55, 1.85, 1.15, 0.78),
        (1.78, 0.55, 1.60, 0.95, 0.56),
        (2.14, -1.25, 1.35, 0.85, 0.40),
    ];
    for (idx, &(r_mul, a0, span, sw, weight)) in lensing_specs.iter().enumerate() {
        let rad = r_horizon * r_mul;
        let drift = eff_t * if idx % 2 == 0 { 0.16 } else { -0.12 };
        let start = a0 + drift;
        let segs = 28usize;
        let pts: Vec<Pos2> = (0..=segs)
            .map(|i| {
                let u = i as f32 / segs as f32;
                let a = start + span * u;
                pos2(center.x + a.cos() * rad, center.y + a.sin() * rad)
            })
            .collect();
        let col = if idx == 0 { c_ice_cyan } else { c_electric };
        let base_a = if tp.is_light { 58.0 } else { 142.0 };
        let alpha = (base_a * weight * intensity).clamp(0.0, 185.0) as u8;
        if alpha > 2 {
            painter.add(Shape::line(
                pts,
                Stroke::new(sw, palette::with_alpha(col, alpha)),
            ));
        }
    }

    // 4. 漆黑事件视界球 (#01030A) + 1.5px 锋利冰青 Fresnel 光边 (#7AEBFF)
    if tp.is_light {
        // 瓷白晴空模式：高对比深渊钴蓝水墨奇点核心 + 锐利皇家钴蓝 #1D5BFF 光子环
        let core_alpha = (138.0 * intensity).clamp(115.0, 165.0) as u8;
        painter.circle_filled(
            center,
            r_horizon,
            palette::with_alpha(Color32::from_rgb(0x09, 0x1D, 0x4A), core_alpha),
        );
        painter.circle_filled(
            center,
            r_horizon * 0.72,
            palette::with_alpha(
                Color32::from_rgb(0x05, 0x11, 0x2F),
                (core_alpha as f32 * 0.52) as u8,
            ),
        );
        painter.circle_stroke(
            center,
            r_horizon,
            Stroke::new(
                1.65_f32,
                palette::with_alpha(
                    Color32::from_rgb(0x1D, 0x5B, 0xFF),
                    (192.0 * intensity).clamp(128.0, 240.0) as u8,
                ),
            ),
        );
    } else {
        painter.circle_filled(
            center,
            r_horizon,
            Color32::from_rgba_unmultiplied(0x01, 0x03, 0x0A, (246.0 * intensity.min(1.0)) as u8),
        );
        painter.circle_stroke(
            center,
            r_horizon - 0.4,
            Stroke::new(
                1.5_f32,
                palette::with_alpha(c_ice_cyan, (224.0 * intensity).clamp(0.0, 240.0) as u8),
            ),
        );
    }

    // 5. 紧贴黑洞外沿的双层爱因斯坦光子环（电光蓝外辉 + 冰青过渡 + 炽白钻石锋线）
    let bloom_a = ((if tp.is_light { 36.0 } else { 96.0 }) * intensity).clamp(0.0, 130.0) as u8;
    let cyan_a = ((if tp.is_light { 62.0 } else { 172.0 }) * intensity).clamp(0.0, 210.0) as u8;
    let core_a = ((if tp.is_light { 74.0 } else { 228.0 }) * intensity).clamp(0.0, 245.0) as u8;
    painter.circle_stroke(
        center,
        r_horizon + 3.8,
        Stroke::new(5.2_f32, palette::with_alpha(c_electric, bloom_a)),
    );
    painter.circle_stroke(
        center,
        r_horizon + 1.8,
        Stroke::new(2.2_f32, palette::with_alpha(c_ice_cyan, cyan_a)),
    );
    painter.circle_stroke(
        center,
        r_horizon + 0.7,
        Stroke::new(1.1_f32, palette::with_alpha(c_diamond, core_a)),
    );

    // 6. 前半 3D 倾斜电光蓝丝绸吸积盘（掠过黑洞球下沿前方，形成震撼 3D 纵深）
    paint_accretion_half(true);
}

fn paint_dyson_six_orbital_arcs(
    painter: &Painter,
    rect: Rect,
    tp: &ThemePalette,
    hue_shift: f32,
    eff_t: f32,
    intensity: f32,
) {
    let min_dim = rect.width().min(rect.height()).max(64.0);
    let center = pos2(
        rect.left() + rect.width() * 0.50,
        rect.top() + rect.height() * 0.48,
    );
    let r_base = (min_dim * 0.148).clamp(24.0, 195.0);
    let c_prim = if hue_shift >= 0.0 {
        palette::mix_color(tp.accent_primary, tp.accent_warm, hue_shift * 0.42, 255)
    } else {
        palette::mix_color(
            tp.accent_primary,
            tp.accent_secondary,
            (-hue_shift) * 0.42,
            255,
        )
    };
    let c_sec = tp.accent_secondary;

    // 6 道超细微低透明度戴森轨道环（统一 0.7px 极克制细线，不喧宾夺主）
    const LAYERS: [(f32, f32, f32, f32, f32); 6] = [
        (1.36, 0.25, 1.95, 0.16, 0.85),
        (1.68, 2.15, 2.25, -0.13, 0.74),
        (2.04, 4.10, 1.75, 0.10, 0.64),
        (2.44, 0.85, 2.40, -0.08, 0.52),
        (2.88, 3.20, 1.95, 0.06, 0.42),
        (3.36, 5.05, 2.15, -0.05, 0.34),
    ];

    let max_alpha = (if tp.is_light { 38.0_f32 } else { 54.0_f32 }) * intensity;
    for (idx, &(r_mul, a0, span, speed, weight)) in LAYERS.iter().enumerate() {
        let rad = r_base * r_mul;
        let start = a0 + eff_t * speed;
        let end = start + span;
        let segs = 32usize;
        let pts: Vec<Pos2> = (0..=segs)
            .map(|i| {
                let a = start + (end - start) * (i as f32 / segs as f32);
                pos2(center.x + a.cos() * rad, center.y + a.sin() * rad)
            })
            .collect();
        let col = if idx % 2 == 0 { c_prim } else { c_sec };
        let alpha = (max_alpha * weight).clamp(4.0, 62.0) as u8;
        painter.add(Shape::line(
            pts,
            Stroke::new(0.7_f32, palette::with_alpha(col, alpha)),
        ));

        // 轨道首端极微光星点
        let node_pt = pos2(center.x + start.cos() * rad, center.y + start.sin() * rad);
        painter.circle_filled(
            node_pt,
            1.1,
            palette::with_alpha(col, (alpha as f32 * 1.45).clamp(6.0, 88.0) as u8),
        );
    }
}

unsafe fn emit_gl_event_horizon_draw(
    gl: &glow::Context,
    eng: &SoulGfxGlEngine,
    info: &PaintCallbackInfo,
    tp: &ThemePalette,
    hue_shift: f32,
    eff_t: f32,
    intensity: f32,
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
    gl.enable(glow::BLEND);
    gl.blend_equation_separate(glow::FUNC_ADD, glow::FUNC_ADD);
    gl.blend_func_separate(
        glow::ONE,
        glow::ONE_MINUS_SRC_ALPHA,
        glow::ONE_MINUS_DST_ALPHA,
        glow::ONE,
    );

    let u = &eng.programs.horizon_u;
    gl.use_program(Some(eng.programs.horizon_prog));

    if let Some(loc) = &u.size_px {
        gl.uniform_2_f32(Some(loc), vp.width_px as f32, vp.height_px as f32);
    }
    if let Some(loc) = &u.time {
        gl.uniform_1_f32(Some(loc), eff_t);
    }
    if let Some(loc) = &u.is_light {
        gl.uniform_1_f32(Some(loc), if tp.is_light { 1.0 } else { 0.0 });
    }
    if let Some(loc) = &u.hue_shift {
        gl.uniform_1_f32(Some(loc), hue_shift);
    }
    if let Some(loc) = &u.intensity {
        gl.uniform_1_f32(Some(loc), intensity);
    }
    let set_rgb = |loc: Option<&glow::UniformLocation>, c: Color32| {
        if let Some(l) = loc {
            let [r, g, b, _] = c.to_srgba_unmultiplied();
            unsafe {
                gl.uniform_3_f32(
                    Some(l),
                    r as f32 / 255.0,
                    g as f32 / 255.0,
                    b as f32 / 255.0,
                );
            }
        }
    };
    set_rgb(u.accent_primary.as_ref(), tp.accent_primary);
    set_rgb(u.accent_secondary.as_ref(), tp.accent_secondary);
    set_rgb(u.accent_warm.as_ref(), tp.accent_warm);
    set_rgb(u.bg_void.as_ref(), tp.bg_void);

    eng.quad.draw(gl);
}

/// ION 星潮 × 终末地物理光学全屏叠加层输入参数。
#[derive(Debug, Clone, Copy)]
pub struct IonStarTideInput {
    pub elapsed: f32,
    pub intensity: f32,
    /// `0.0` = 舞台全张力；`1.0` = 阅读/对话区柔和压暗护字
    pub reading_mask: f32,
    pub mouse_uv: Option<[f32; 2]>,
    pub mouse_vel: [f32; 2],
    pub click_uv: Option<[f32; 2]>,
    /// `< 0.0` 表示当前无活跃冲击波
    pub click_age: f32,
    pub motion_mode: MotionMode,
}

impl Default for IonStarTideInput {
    fn default() -> Self {
        Self {
            elapsed: 0.0,
            intensity: 1.0,
            reading_mask: 0.0,
            mouse_uv: None,
            mouse_vel: [0.0, 0.0],
            click_uv: None,
            click_age: -1.0,
            motion_mode: MotionMode::Full,
        }
    }
}

/// 绘制 ION 星潮 × 终末地物理光学叠加层（Snell 折射 / 3 通道 Cauchy RGB 色散 / Smooth-Min 活体水珠 /
/// 焦散 / 星河点点 / 极细工业标尺）。
/// - OpenGL 3.3 就绪时走 `FRAG_ION_STAR_TIDE` 硬件着色器；
/// - 无头测试 / 非 GL 环境自动无缝回退到 `paint_ion_star_tide_cpu_core`。
pub fn paint_ion_star_tide_backdrop(
    painter: &Painter,
    rect: Rect,
    tp: &ThemePalette,
    input: IonStarTideInput,
) {
    if rect.width() < 24.0
        || rect.height() < 24.0
        || input.intensity <= 0.01
        || input.motion_mode == MotionMode::Off
        || crate::theme::is_low_power_lite_mode()
        || crate::ion::is_focus_solid_canvas(crate::theme::active_ion_window_mode())
    {
        return;
    }
    let eff_t = match input.motion_mode {
        MotionMode::Full => {
            if input.elapsed.is_finite() {
                input.elapsed.rem_euclid(6283.185)
            } else {
                0.0
            }
        }
        MotionMode::Reduced => {
            if input.elapsed.is_finite() {
                (input.elapsed * 0.22).rem_euclid(6283.185)
            } else {
                0.0
            }
        }
        MotionMode::Off => 0.0,
    };
    let safe_intensity = if input.intensity.is_finite() {
        input.intensity.clamp(0.0, 1.25)
    } else {
        1.0
    };
    let safe_reading = if input.reading_mask.is_finite() {
        input.reading_mask.clamp(0.0, 1.0)
    } else {
        0.0
    };

    let clipped = painter.with_clip_rect(rect);
    if is_gl_ready() {
        let pal_copy = *tp;
        let in_copy = IonStarTideInput {
            elapsed: eff_t,
            intensity: safe_intensity,
            reading_mask: safe_reading,
            ..input
        };
        let cb = egui::PaintCallback {
            rect,
            callback: Arc::new(eframe::egui_glow::CallbackFn::new(
                move |info, gl_painter| {
                    let gl = gl_painter.gl();
                    let restore_fbo = gl_painter.intermediate_fbo();
                    let vp = info.viewport_in_pixels();
                    let clip = info.clip_rect_in_pixels();
                    if vp.width_px <= 0
                        || vp.height_px <= 0
                        || clip.width_px <= 0
                        || clip.height_px <= 0
                    {
                        return;
                    }
                    unsafe {
                        let _guard = FastCallbackGuard::new(gl, restore_fbo);
                        with_global_gl_engine(gl, |eng| {
                            emit_gl_ion_star_tide_draw(gl, eng, gl_painter, &info, &pal_copy, &in_copy);
                        });
                    }
                },
            )),
        };
        clipped.add(Shape::Callback(cb));
    } else {
        paint_ion_star_tide_cpu_core(&clipped, rect, tp, eff_t, safe_intensity, safe_reading);
    }
}

fn paint_ion_star_tide_cpu_core(
    painter: &Painter,
    rect: Rect,
    tp: &ThemePalette,
    eff_t: f32,
    intensity: f32,
    reading_mask: f32,
) {
    let calm = (1.0 - reading_mask * 0.55).clamp(0.32, 1.0) * intensity;
    let tactical = Color32::from_rgb(0xFF, 0xE1, 0x00);
    // 6 颗环绕外围与空海区域的实时物理仿真晶莹露珠晕环（与 GLSL 着色器严格同步）
    let fluid = crate::soul_gfx::current_ion_fluid_frame();
    let min_dim = rect.width().min(rect.height()).max(64.0);
    for d in &fluid.droplets {
        let ph = eff_t * 0.32 + d[3];
        let cx = rect.left() + rect.width() * d[0] + ph.sin() * 4.0;
        let cy = rect.top() + rect.height() * d[1] + ph.cos() * 3.0;
        let r = min_dim * d[2];
        let c_fill = palette::with_alpha(tp.accent_secondary, (26.0 * calm).clamp(0.0, 48.0) as u8);
        let c_rim = palette::with_alpha(tp.accent_primary, (76.0 * calm).clamp(0.0, 128.0) as u8);
        let c_spec = palette::with_alpha(Color32::WHITE, (92.0 * calm).clamp(0.0, 160.0) as u8);
        painter.circle_filled(pos2(cx, cy), r, c_fill);
        painter.circle_stroke(pos2(cx, cy), r, Stroke::new(1.1_f32, c_rim));
        painter.circle_filled(pos2(cx - r * 0.34, cy - r * 0.34), (r * 0.16).max(1.5), c_spec);
    }
    // 终末地极细光学参考十字标尺
    let tick_col = palette::with_alpha(tactical, (46.0 * calm).clamp(0.0, 72.0) as u8);
    let inset = 22.0;
    for (px, py) in [
        (rect.left() + inset, rect.top() + inset),
        (rect.right() - inset, rect.top() + inset),
        (rect.left() + inset, rect.bottom() - inset),
        (rect.right() - inset, rect.bottom() - inset),
    ] {
        painter.line_segment([pos2(px - 5.0, py), pos2(px + 5.0, py)], Stroke::new(0.8_f32, tick_col));
        painter.line_segment([pos2(px, py - 5.0), pos2(px, py + 5.0)], Stroke::new(0.8_f32, tick_col));
    }
}

unsafe fn emit_gl_ion_star_tide_draw(
    gl: &glow::Context,
    eng: &SoulGfxGlEngine,
    gl_painter: &eframe::egui_glow::Painter,
    info: &PaintCallbackInfo,
    tp: &ThemePalette,
    input: &IonStarTideInput,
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
    gl.enable(glow::BLEND);
    gl.blend_equation_separate(glow::FUNC_ADD, glow::FUNC_ADD);
    gl.blend_func_separate(
        glow::ONE,
        glow::ONE_MINUS_SRC_ALPHA,
        glow::ONE_MINUS_DST_ALPHA,
        glow::ONE,
    );

    let u = &eng.programs.ion_tide_u;
    gl.use_program(Some(eng.programs.ion_tide_prog));

    if let Some(loc) = &u.size_px {
        gl.uniform_2_f32(Some(loc), vp.width_px as f32, vp.height_px as f32);
    }
    if let Some(loc) = &u.time {
        gl.uniform_1_f32(Some(loc), input.elapsed);
    }
    if let Some(loc) = &u.is_light {
        gl.uniform_1_f32(Some(loc), if tp.is_light { 1.0 } else { 0.0 });
    }
    if let Some(loc) = &u.intensity {
        gl.uniform_1_f32(Some(loc), input.intensity);
    }
    if let Some(loc) = &u.reading_mask {
        gl.uniform_1_f32(Some(loc), input.reading_mask);
    }
    if let Some(m) = input.mouse_uv {
        if let Some(loc) = &u.mouse_uv {
            gl.uniform_2_f32(Some(loc), m[0].clamp(0.0, 1.0), 1.0 - m[1].clamp(0.0, 1.0));
        }
        if let Some(loc) = &u.has_mouse {
            gl.uniform_1_f32(Some(loc), 1.0);
        }
    } else if let Some(loc) = &u.has_mouse {
        gl.uniform_1_f32(Some(loc), 0.0);
    }
    if let Some(loc) = &u.mouse_vel {
        gl.uniform_2_f32(
            Some(loc),
            input.mouse_vel[0].clamp(-1.0, 1.0),
            -input.mouse_vel[1].clamp(-1.0, 1.0),
        );
    }
    if let Some(c) = input.click_uv {
        if let Some(loc) = &u.click_uv {
            gl.uniform_2_f32(Some(loc), c[0].clamp(0.0, 1.0), 1.0 - c[1].clamp(0.0, 1.0));
        }
    }
    if let Some(loc) = &u.click_age {
        gl.uniform_1_f32(
            Some(loc),
            if input.click_uv.is_some() && input.click_age >= 0.0 {
                input.click_age
            } else {
                -1.0
            },
        );
    }

    let set_rgb = |loc: Option<&glow::UniformLocation>, c: Color32| {
        if let Some(l) = loc {
            let [r, g, b, _] = c.to_srgba_unmultiplied();
            unsafe {
                gl.uniform_3_f32(
                    Some(l),
                    r as f32 / 255.0,
                    g as f32 / 255.0,
                    b as f32 / 255.0,
                );
            }
        }
    };
    set_rgb(u.accent_primary.as_ref(), tp.accent_primary);
    set_rgb(u.accent_secondary.as_ref(), tp.accent_secondary);
    set_rgb(u.accent_tactical.as_ref(), Color32::from_rgb(0xFF, 0xE1, 0x00));
    set_rgb(u.bg_void.as_ref(), tp.bg_void);

    // 上传 17 颗实时 Smooth-Min 物理融珠、8 组涟漪与全部光学协议参数
    let fluid = crate::soul_gfx::current_ion_fluid_frame();
    if let Some(loc) = &u.orbs {
        let mut flat = [0.0_f32; 68];
        for (i, o) in fluid.orbs.iter().enumerate() {
            flat[i * 4] = o[0];
            flat[i * 4 + 1] = o[1];
            flat[i * 4 + 2] = o[2].clamp(0.0, 0.24);
            flat[i * 4 + 3] = o[3].clamp(0.0, 1.0);
        }
        gl.uniform_4_f32_slice(Some(loc), &flat);
    }
    if let Some(loc) = &u.ripples {
        let mut flat = [0.0_f32; 32];
        for (i, r) in fluid.ripples.iter().enumerate() {
            flat[i * 4] = r[0];
            flat[i * 4 + 1] = r[1];
            flat[i * 4 + 2] = r[2].clamp(0.0, 100.0);
            flat[i * 4 + 3] = r[3].clamp(0.0, 2.5);
        }
        gl.uniform_4_f32_slice(Some(loc), &flat);
    }
    if let Some(loc) = &u.ior {
        gl.uniform_1_f32(Some(loc), fluid.optics.ior);
    }
    if let Some(loc) = &u.disp {
        gl.uniform_1_f32(Some(loc), fluid.optics.dispersion);
    }
    if let Some(loc) = &u.caustic {
        gl.uniform_1_f32(Some(loc), fluid.optics.caustic);
    }
    if let Some(loc) = &u.visc {
        gl.uniform_1_f32(Some(loc), fluid.optics.viscosity);
    }
    if let Some(loc) = &u.star_gain {
        gl.uniform_1_f32(Some(loc), fluid.optics.star_flow_gain);
    }
    if let Some(loc) = &u.warp_gain {
        gl.uniform_1_f32(Some(loc), (fluid.optics.panel_warp_px / 34.0).clamp(0.0, 2.0));
    }
    if let Some(loc) = &u.surge {
        gl.uniform_1_f32(Some(loc), fluid.surge.clamp(0.0, 2.2));
    }
    if let Some(loc) = &u.oneshot_active {
        gl.uniform_1_f32(Some(loc), if fluid.oneshot_active { 1.0 } else { 0.0 });
    }
    if let Some(loc) = &u.depth_z {
        gl.uniform_1_f32(Some(loc), fluid.depth_z.clamp(0.0, 3.0));
    }
    if let Some(loc) = &u.dim_bg {
        gl.uniform_1_f32(Some(loc), fluid.dim_bg.clamp(0.0, 1.0));
    }
    if let Some(loc) = &u.drop_gain {
        gl.uniform_1_f32(Some(loc), fluid.drop_gain.clamp(0.0, 1.0));
    }
    if let Some(loc) = &u.morph_alpha {
        gl.uniform_1_f32(Some(loc), fluid.morph_alpha.clamp(0.0, 1.0));
    }
    if let Some(loc) = &u.wp_cover_uv {
        let c = fluid.cur_wp_cover_uv;
        gl.uniform_4_f32(Some(loc), c[0], c[1], c[2], c[3]);
    }
    if let Some(loc) = &u.prev_wp_cover_uv {
        let c = fluid.prev_wp_cover_uv;
        gl.uniform_4_f32(Some(loc), c[0], c[1], c[2], c[3]);
    }
    if let Some(loc) = &u.wp_wave {
        let w = fluid.wp_wave;
        gl.uniform_4_f32(Some(loc), w[0], w[1], w[2], w[3]);
    }
    if let Some(loc) = &u.dive_rings {
        let mut flat = [0.0_f32; 12];
        for (i, r) in fluid.dive_rings.iter().enumerate() {
            flat[i * 4] = r[0];
            flat[i * 4 + 1] = r[1];
            flat[i * 4 + 2] = r[2];
            flat[i * 4 + 3] = r[3];
        }
        gl.uniform_4_f32_slice(Some(loc), &flat);
    }
    if let Some(loc) = &u.morph_orbs {
        let mut flat = [0.0_f32; 48];
        for (i, m) in fluid.morph_orbs.iter().enumerate() {
            flat[i * 4] = m[0];
            flat[i * 4 + 1] = m[1];
            flat[i * 4 + 2] = m[2];
            flat[i * 4 + 3] = m[3];
        }
        gl.uniform_4_f32_slice(Some(loc), &flat);
    }
    if let Some(loc) = &u.bridge_seg {
        let b = fluid.bridge_seg;
        gl.uniform_4_f32(Some(loc), b[0], b[1], b[2], b[3]);
    }
    if let Some(loc) = &u.bridge_meta {
        let m = fluid.bridge_meta;
        gl.uniform_2_f32(Some(loc), m[0], m[1]);
    }
    if let Some(loc) = &u.flight_orb {
        let f = fluid.flight_orb;
        gl.uniform_4_f32(Some(loc), f[0], f[1], f[2], f[3]);
    }

    // 绑定当前壁纸纹理（One-Shot 模式直绑全清壁纸 TextureId；无纹理时不混用 raw cover UV，置 has_backdrop=0 走干净渐变兜底）
    let cur_native = if fluid.oneshot_active {
        fluid.cur_wp_tex.and_then(|id| gl_painter.texture(id))
    } else {
        eng.l1_pyramid.output_texture()
    };
    if let Some(tex) = cur_native {
        gl.active_texture(glow::TEXTURE2);
        gl.bind_texture(glow::TEXTURE_2D, Some(tex));
        if let Some(loc) = &u.backdrop_tex {
            gl.uniform_1_i32(Some(loc), 2);
        }
        if let Some(loc) = &u.has_backdrop {
            gl.uniform_1_f32(Some(loc), 1.0);
        }
    } else if let Some(loc) = &u.has_backdrop {
        gl.uniform_1_f32(Some(loc), 0.0);
    }

    // 绑定上一张壁纸纹理供双纹理球面棱镜水波切图
    let prev_native = if fluid.oneshot_active {
        fluid.prev_wp_tex.and_then(|id| gl_painter.texture(id))
    } else {
        None
    };
    if let Some(ptex) = prev_native {
        gl.active_texture(glow::TEXTURE3);
        gl.bind_texture(glow::TEXTURE_2D, Some(ptex));
        if let Some(loc) = &u.prev_backdrop_tex {
            gl.uniform_1_i32(Some(loc), 3);
        }
        if let Some(loc) = &u.has_prev_backdrop {
            gl.uniform_1_f32(Some(loc), 1.0);
        }
    } else if let Some(loc) = &u.has_prev_backdrop {
        gl.uniform_1_f32(Some(loc), 0.0);
    }

    eng.quad.draw(gl);
    gl.active_texture(glow::TEXTURE3);
    gl.bind_texture(glow::TEXTURE_2D, None);
    gl.active_texture(glow::TEXTURE2);
    gl.bind_texture(glow::TEXTURE_2D, None);
    gl.active_texture(glow::TEXTURE0);
}

/// ION v3.0 界面切换「水珠融合聚核 → 裂变飞溅」实时转场覆盖层。
/// - `progress` in `0.0..0.40`：双侧液态棱镜向 `origin_uv` 拉丝聚核形成折射主珠；
/// - `progress` in `0.40..1.00`：奇点爆裂，8 颗色散微珠与 `#FFE100`/冰青冲击波环高速飞溅消散；
/// - `progress >= 1.0` 或降级态立即零绘制返回。
pub fn paint_ion_droplet_transition_overlay(
    painter: &Painter,
    rect: Rect,
    tp: &ThemePalette,
    progress: f32,
    origin_uv: [f32; 2],
) {
    if progress <= 0.001 || progress >= 0.999 || rect.width() < 24.0 || rect.height() < 24.0 {
        return;
    }
    let ylw = crate::ion::ION_TACTICAL_YELLOW;
    let cx = rect.left() + rect.width() * origin_uv[0].clamp(0.08, 0.92);
    let cy = rect.top() + rect.height() * origin_uv[1].clamp(0.08, 0.92);
    let center = pos2(cx, cy);
    let diag = rect.width().hypot(rect.height());

    if progress < 0.40 {
        // 聚核融合段：3 颗液滴从边缘沿 Smooth-Min 粘连桥汇向切页锚点
        let u = (progress / 0.40).clamp(0.0, 1.0);
        let ease = u * u * (3.0 - 2.0 * u);
        let alpha_k = (ease * 0.95).clamp(0.0, 1.0);
        let pull = 1.0 - ease;
        let offsets = [vec2(-180.0, -70.0), vec2(190.0, 55.0), vec2(20.0, -140.0)];
        for (i, off) in offsets.iter().enumerate() {
            let p_orb = center + *off * pull;
            let r = 14.0 + ease * 20.0 - i as f32 * 2.5;
            // 粘连拉丝颈桥
            let neck_w = (4.0 + ease * 14.0) * (1.0 - pull * 0.4);
            painter.line_segment(
                [p_orb, center],
                Stroke::new(neck_w, palette::with_alpha(tp.accent_primary, (74.0 * alpha_k) as u8)),
            );
            painter.circle_filled(p_orb, r, palette::with_alpha(tp.accent_primary, (52.0 * alpha_k) as u8));
            painter.circle_stroke(
                p_orb,
                r,
                Stroke::new(1.4_f32, palette::with_alpha(if i == 0 { ylw } else { Color32::WHITE }, (165.0 * alpha_k) as u8)),
            );
        }
        // 中央汇聚主珠
        let core_r = 12.0 + ease * 32.0;
        painter.circle_filled(center, core_r, palette::with_alpha(tp.accent_secondary, (46.0 * alpha_k) as u8));
        painter.circle_stroke(center, core_r, Stroke::new(1.6_f32, palette::with_alpha(tp.accent_primary, (195.0 * alpha_k) as u8)));
    } else {
        // 裂变飞溅段：冲击波扩散 + 8 颗色散水滴沿 360° 弹射消融
        let u = ((progress - 0.40) / 0.60).clamp(0.0, 1.0);
        let ease = 1.0 - (1.0 - u) * (1.0 - u);
        let fade = (1.0 - u).clamp(0.0, 1.0);
        let ring_r = 26.0 + ease * diag * 0.46;
        painter.circle_stroke(
            center,
            ring_r,
            Stroke::new(2.2 * fade + 0.6, palette::with_alpha(tp.accent_primary, (150.0 * fade) as u8)),
        );
        painter.circle_stroke(
            center,
            ring_r * 0.94,
            Stroke::new(1.1_f32, palette::with_alpha(ylw, (118.0 * fade) as u8)),
        );
        for i in 0..8 {
            let ang = (i as f32 / 8.0) * TAU + 0.32;
            let dist = 28.0 + ease * (185.0 + (i % 3) as f32 * 52.0);
            let pos = pos2(cx + ang.cos() * dist, cy + ang.sin() * dist * 0.72);
            let r = (18.0 - (i % 3) as f32 * 3.5) * (0.35 + 0.65 * fade);
            let rim = if i % 3 == 0 { ylw } else if i % 2 == 0 { tp.accent_primary } else { tp.accent_secondary };
            painter.circle_filled(pos, r, palette::with_alpha(rim, (42.0 * fade) as u8));
            painter.circle_stroke(pos, r, Stroke::new(1.25_f32, palette::with_alpha(Color32::WHITE, (150.0 * fade) as u8)));
            painter.circle_filled(pos2(pos.x - r * 0.32, pos.y - r * 0.32), (r * 0.22).max(1.2), palette::with_alpha(Color32::WHITE, (190.0 * fade) as u8));
        }
    }
}

/// 3. P3R Reload 招牌「对角线锐利斜切扫屏转场」（280ms 弹簧驱动电青+绯红战术光刃）。
///
/// 当 `progress_0_to_1 <= 0.001` 或 `>= 0.999` 时立即返回、零绘制休眠。
pub fn paint_p3r_diagonal_wipe(
    painter: &Painter,
    rect: Rect,
    progress_0_to_1: f32,
    accent_primary: Color32,
    accent_crimson: Color32,
) {
    if !progress_0_to_1.is_finite()
        || progress_0_to_1 <= 0.001
        || progress_0_to_1 >= 0.999
        || rect.width() < 8.0
        || rect.height() < 8.0
    {
        return;
    }

    let p = progress_0_to_1.clamp(0.0, 1.0);
    // 弹簧急停曲线：快速入屏 + 锐利收尾
    let ease = 1.0 - (1.0 - p).powi(3);
    let envelope = (p * PI).sin().powf(0.65);

    let clipped = painter.with_clip_rect(rect);
    let w = rect.width();
    let h = rect.height();
    let slant = h * 0.34;
    let sweep_span = w + slant * 2.2;
    let lead_x = rect.left() - slant * 1.1 + sweep_span * ease;

    let push_band = |x_center: f32, band_w: f32, col: Color32| {
        let half = band_w * 0.5;
        let pts = vec![
            pos2(x_center - half + slant * 0.5, rect.top() - 4.0),
            pos2(x_center + half + slant * 0.5, rect.top() - 4.0),
            pos2(x_center + half - slant * 0.5, rect.bottom() + 4.0),
            pos2(x_center - half - slant * 0.5, rect.bottom() + 4.0),
        ];
        clipped.add(Shape::convex_polygon(pts, col, Stroke::NONE));
    };

    // 1. 深钴战术残影扫掠翼
    let cobalt_wing = Color32::from_rgb(0x08, 0x1B, 0x4B);
    push_band(
        lead_x - 68.0,
        (w * 0.24).clamp(64.0, 220.0),
        palette::with_alpha(cobalt_wing, (148.0 * envelope) as u8),
    );

    // 2. 绯红战术副斜切光带
    push_band(
        lead_x - 34.0,
        (w * 0.045).clamp(16.0, 44.0),
        palette::with_alpha(accent_crimson, (215.0 * envelope) as u8),
    );

    // 3. 冰电青高能主斜切光刃
    let primary_w = (w * 0.065).clamp(22.0, 64.0);
    push_band(
        lead_x,
        primary_w,
        palette::with_alpha(accent_primary, (232.0 * envelope) as u8),
    );

    // 4. 锋线钻石白极锐中心高光
    push_band(
        lead_x + primary_w * 0.26,
        (primary_w * 0.20).clamp(3.0, 9.0),
        Color32::from_rgba_unmultiplied(245, 252, 255, (235.0 * envelope) as u8),
    );

    // 5. 前导 2 道高速斜切速度细线
    for (offset_x, alpha_mul) in [(26.0_f32, 0.72_f32), (46.0_f32, 0.42_f32)] {
        let sx = lead_x + offset_x;
        clipped.line_segment(
            [
                pos2(sx + slant * 0.5, rect.top()),
                pos2(sx - slant * 0.5, rect.bottom()),
            ],
            Stroke::new(
                1.2_f32,
                palette::with_alpha(accent_primary, (190.0 * envelope * alpha_mul) as u8),
            ),
        );
    }
}

/// 3b. JOUSKA v3.2 棱镜虹光斜扫换魂转场（320ms 源角色色 -> 目标角色色融合多光谱折射光刃）。
///
/// 纯 GPU 轻量凸多边形绘制、零阻塞 UI；`progress_0_to_1 <= 0.001` 或 `>= 0.999` 时零绘制返回。
pub fn paint_p3r_prism_wipe(
    painter: &Painter,
    rect: Rect,
    progress_0_to_1: f32,
    from_accent: Color32,
    to_accent: Color32,
    crimson_accent: Color32,
) {
    if !progress_0_to_1.is_finite()
        || progress_0_to_1 <= 0.001
        || progress_0_to_1 >= 0.999
        || rect.width() < 8.0
        || rect.height() < 8.0
    {
        return;
    }

    let p = progress_0_to_1.clamp(0.0, 1.0);
    // 弹簧急停缓出曲线：瞬间切入 + 丝滑棱镜消散
    let ease = 1.0 - (1.0 - p).powi(3);
    let envelope = (p * PI).sin().powf(0.62);

    let clipped = painter.with_clip_rect(rect);
    let w = rect.width();
    let h = rect.height();
    let slant = h * 0.36;
    let sweep_span = w + slant * 2.3;
    let lead_x = rect.left() - slant * 1.15 + sweep_span * ease;

    let push_band = |x_center: f32, band_w: f32, col: Color32| {
        let half = band_w * 0.5;
        let pts = vec![
            pos2(x_center - half + slant * 0.5, rect.top() - 4.0),
            pos2(x_center + half + slant * 0.5, rect.top() - 4.0),
            pos2(x_center + half - slant * 0.5, rect.bottom() + 4.0),
            pos2(x_center - half - slant * 0.5, rect.bottom() + 4.0),
        ];
        clipped.add(Shape::convex_polygon(pts, col, Stroke::NONE));
    };

    // 1. 深空残影拖尾翼（融合源角色色暗调）
    let deep_tail = palette::mix_color(Color32::from_rgb(0x06, 0x13, 0x36), from_accent, 0.24, 255);
    push_band(
        lead_x - 84.0,
        (w * 0.22).clamp(64.0, 210.0),
        palette::with_alpha(deep_tail, (124.0 * envelope) as u8),
    );

    // 2. 棱镜光谱色散三层：源角色余韵 -> 虹光过渡带 -> 目标角色能量带
    let prism_mid = palette::mix_color(from_accent, to_accent, 0.5, 255);
    let prism_violet =
        palette::mix_color(prism_mid, Color32::from_rgb(0xA8, 0x55, 0xF7), 0.38, 255);
    push_band(
        lead_x - 52.0,
        (w * 0.055).clamp(20.0, 56.0),
        palette::with_alpha(from_accent, (175.0 * envelope) as u8),
    );
    push_band(
        lead_x - 32.0,
        (w * 0.034).clamp(12.0, 34.0),
        palette::with_alpha(prism_violet, (182.0 * envelope) as u8),
    );
    push_band(
        lead_x - 18.0,
        (w * 0.022).clamp(8.0, 22.0),
        palette::with_alpha(crimson_accent, (165.0 * envelope) as u8),
    );

    // 3. 目标角色高能主斜切光刃
    let primary_w = (w * 0.062).clamp(22.0, 62.0);
    push_band(
        lead_x,
        primary_w,
        palette::with_alpha(to_accent, (226.0 * envelope) as u8),
    );

    // 4. 锋线钻石白极锐高光棱
    push_band(
        lead_x + primary_w * 0.28,
        (primary_w * 0.19).clamp(3.0, 9.0),
        Color32::from_rgba_unmultiplied(248, 253, 255, (238.0 * envelope) as u8),
    );

    // 5. 前导棱镜折射速度细线（冰电青 + 目标色双线）
    for (offset_x, col, alpha_mul) in [
        (24.0_f32, to_accent, 0.78_f32),
        (42.0_f32, prism_mid, 0.48_f32),
        (58.0_f32, from_accent, 0.26_f32),
    ] {
        let sx = lead_x + offset_x;
        clipped.line_segment(
            [
                pos2(sx + slant * 0.5, rect.top()),
                pos2(sx - slant * 0.5, rect.bottom()),
            ],
            Stroke::new(
                1.25_f32,
                palette::with_alpha(col, (195.0 * envelope * alpha_mul) as u8),
            ),
        );
    }
}

/// 3e. 终末纪元 · Endfield 程序化高精工业坐标网 + 斜切光影底板（100% 静态零 `elapsed`，无外置壁纸图时默认激活）。
pub fn paint_endfield_industrial_backdrop(
    painter: &Painter,
    rect: Rect,
    tp: &ThemePalette,
    is_reading_surface: bool,
    reading_dim_backdrop: bool,
) {
    if rect.width() < 16.0 || rect.height() < 16.0 {
        return;
    }
    let clipped = painter.with_clip_rect(rect);
    clipped.rect_filled(rect, CornerRadius::ZERO, tp.surface_0);

    if crate::theme::is_low_power_lite_mode() {
        return;
    }

    let dim_mul = if is_reading_surface && reading_dim_backdrop {
        0.52_f32
    } else {
        1.0_f32
    };

    // 1. 45° 大尺度工业斜切光影底板（右上与左下低对比度钛灰几何斜切块）
    let w = rect.width();
    let h = rect.height();
    let tr_cut = (w.min(h) * 0.34).clamp(120.0, 420.0);
    let tr_poly = vec![
        pos2(rect.right() - tr_cut, rect.top()),
        rect.right_top(),
        pos2(rect.right(), rect.top() + tr_cut),
    ];
    clipped.add(Shape::convex_polygon(
        tr_poly,
        palette::with_alpha(tp.surface_2, (118.0 * dim_mul) as u8),
        Stroke::NONE,
    ));

    let bl_cut = (w.min(h) * 0.26).clamp(96.0, 320.0);
    let bl_poly = vec![
        pos2(rect.left(), rect.bottom() - bl_cut),
        pos2(rect.left() + bl_cut, rect.bottom()),
        rect.left_bottom(),
    ];
    clipped.add(Shape::convex_polygon(
        bl_poly,
        palette::with_alpha(tp.surface_1, (148.0 * dim_mul) as u8),
        Stroke::NONE,
    ));

    // 斜切锋线：右上安全明黄微光细线 + 左下战术青微光细线
    clipped.line_segment(
        [
            pos2(rect.right() - tr_cut, rect.top()),
            pos2(rect.right(), rect.top() + tr_cut),
        ],
        Stroke::new(
            1.1_f32,
            palette::with_alpha(tp.accent_primary, (42.0 * dim_mul) as u8),
        ),
    );
    clipped.line_segment(
        [
            pos2(rect.left(), rect.bottom() - bl_cut),
            pos2(rect.left() + bl_cut, rect.bottom()),
        ],
        Stroke::new(
            1.0_f32,
            palette::with_alpha(tp.accent_secondary, (34.0 * dim_mul) as u8),
        ),
    );

    // 2. 48px 次坐标网 + 192px 主工业标尺网格与十字准星（纯静态算术，严控图元量）
    let minor_step = 48.0_f32;
    let minor_col = palette::with_alpha(tp.hairline, (26.0 * dim_mul) as u8);
    let major_col = palette::with_alpha(tp.border_glass, (54.0 * dim_mul) as u8);
    let cross_col = palette::with_alpha(tp.accent_primary, (74.0 * dim_mul) as u8);

    let max_cols = ((w / minor_step).ceil() as usize).min(64);
    let max_rows = ((h / minor_step).ceil() as usize).min(40);
    for c in 1..max_cols {
        let x = rect.left() + c as f32 * minor_step;
        let is_major = c % 4 == 0;
        clipped.line_segment(
            [pos2(x, rect.top()), pos2(x, rect.bottom())],
            Stroke::new(if is_major { 0.85_f32 } else { 0.5_f32 }, if is_major { major_col } else { minor_col }),
        );
    }
    for r in 1..max_rows {
        let y = rect.top() + r as f32 * minor_step;
        let is_major = r % 4 == 0;
        clipped.line_segment(
            [pos2(rect.left(), y), pos2(rect.right(), y)],
            Stroke::new(if is_major { 0.85_f32 } else { 0.5_f32 }, if is_major { major_col } else { minor_col }),
        );
    }
    // 主网格交点 5px 准星 `+`
    let cross_st = Stroke::new(0.95_f32, cross_col);
    for c in (4..max_cols).step_by(4) {
        let x = rect.left() + c as f32 * minor_step;
        for r in (4..max_rows).step_by(4) {
            let y = rect.top() + r as f32 * minor_step;
            clipped.line_segment([pos2(x - 3.5, y), pos2(x + 3.5, y)], cross_st);
            clipped.line_segment([pos2(x, y - 3.5), pos2(x, y + 3.5)], cross_st);
        }
    }

    // 3. 底缘工业工程标尺细刻度（纯装饰，不占布局）
    let tick_y = rect.bottom() - 2.0;
    let tick_col = palette::with_alpha(tp.border_glass, (68.0 * dim_mul) as u8);
    let tick_count = ((w / 24.0).floor() as usize).min(96);
    for i in 1..tick_count {
        let x = rect.left() + i as f32 * 24.0;
        let th = if i % 4 == 0 { 6.0_f32 } else { 3.0_f32 };
        clipped.line_segment(
            [pos2(x, tick_y), pos2(x, tick_y - th)],
            Stroke::new(0.8_f32, tick_col),
        );
    }
}

/// 3e-2. 终末纪元 · Endfield 壁纸前景高可读性战术暗角与人物面部黄金避让框架（纯静态 0Hz）：
/// - 四周克制电影战术暗角（左阅读侧与底边柔暗护栏），**严格保留中偏上人物脸部区域通透明亮、不糊脸**；
/// - 叠加极细 45° 琥珀黄×冰青工业斜切锋线与底缘工程标尺，令终末纪元 P3R 海报与工业战术 UI 浑然一体。
pub fn paint_endfield_wallpaper_tactical_frame(
    painter: &Painter,
    rect: Rect,
    tp: &ThemePalette,
    is_reading_surface: bool,
    reading_dim_backdrop: bool,
) {
    if rect.width() < 24.0 || rect.height() < 24.0 || crate::theme::is_low_power_lite_mode() {
        return;
    }
    let clipped = painter.with_clip_rect(rect);
    let w = rect.width();
    let h = rect.height();
    let amber = Color32::from_rgb(0xF5, 0xD8, 0x00);
    let ice = Color32::from_rgb(0x38, 0xE8, 0xFF);

    let read_gain = if is_reading_surface && reading_dim_backdrop {
        1.18_f32
    } else if is_reading_surface {
        0.92_f32
    } else {
        0.58_f32
    };

    // 1. 左侧阶梯暗角（护航导航栏与对话阅读流，绝不压黑右侧/中上人物面部）
    let left_bands = 5usize;
    let left_span = (w * 0.36).clamp(160.0, 520.0);
    for b in 0..left_bands {
        let u = (b + 1) as f32 / left_bands as f32;
        let bw = left_span * u;
        let a = ((1.0 - u * 0.72) * 34.0 * read_gain).clamp(2.0, 62.0) as u8;
        clipped.rect_filled(
            Rect::from_min_size(rect.left_top(), vec2(bw, h)),
            CornerRadius::ZERO,
            palette::with_alpha(tp.bg_void, a),
        );
    }

    // 2. 底缘阶梯暗角（护航输入框与底栏可读性）
    let bot_bands = 4usize;
    let bot_span = (h * 0.28).clamp(96.0, 280.0);
    for b in 0..bot_bands {
        let u = (b + 1) as f32 / bot_bands as f32;
        let bh = bot_span * u;
        let a = ((1.0 - u * 0.68) * 38.0 * read_gain).clamp(2.0, 68.0) as u8;
        clipped.rect_filled(
            Rect::from_min_size(pos2(rect.left(), rect.bottom() - bh), vec2(w, bh)),
            CornerRadius::ZERO,
            palette::with_alpha(tp.bg_void, a),
        );
    }

    // 3. 顶缘与右缘极轻收边暗角（增强海报纵深感，不遮挡头冠与脸部）
    let top_h = (h * 0.09).clamp(32.0, 88.0);
    clipped.rect_filled(
        Rect::from_min_size(rect.left_top(), vec2(w, top_h)),
        CornerRadius::ZERO,
        palette::with_alpha(tp.bg_void, (42.0 * read_gain).clamp(8.0, 74.0) as u8),
    );
    let right_w = (w * 0.08).clamp(36.0, 110.0);
    clipped.rect_filled(
        Rect::from_min_size(pos2(rect.right() - right_w, rect.top()), vec2(right_w, h)),
        CornerRadius::ZERO,
        palette::with_alpha(tp.bg_void, (28.0 * read_gain).clamp(4.0, 52.0) as u8),
    );

    // 4. 极克制的 45° 工业斜切锋线与底缘精密工程标尺
    let tr_cut = (w.min(h) * 0.26).clamp(96.0, 320.0);
    clipped.line_segment(
        [
            pos2(rect.right() - tr_cut, rect.top()),
            pos2(rect.right(), rect.top() + tr_cut),
        ],
        Stroke::new(1.0_f32, palette::with_alpha(amber, 48)),
    );
    let bl_cut = (w.min(h) * 0.20).clamp(72.0, 240.0);
    clipped.line_segment(
        [
            pos2(rect.left(), rect.bottom() - bl_cut),
            pos2(rect.left() + bl_cut, rect.bottom()),
        ],
        Stroke::new(0.95_f32, palette::with_alpha(ice, 42)),
    );
    let tick_y = rect.bottom() - 2.0;
    let tick_col = palette::with_alpha(tp.border_glass, 74);
    let tick_count = ((w / 24.0).floor() as usize).min(96);
    for i in 1..tick_count {
        let x = rect.left() + i as f32 * 24.0;
        let th = if i % 4 == 0 { 6.0_f32 } else { 2.8_f32 };
        clipped.line_segment(
            [pos2(x, tick_y), pos2(x, tick_y - th)],
            Stroke::new(0.8_f32, if i % 16 == 0 { palette::with_alpha(amber, 118) } else { tick_col }),
        );
    }
}

/// 第 13 主题电影级战术光幕切屏总时长（Full 模式：420ms）。
pub const ENDFIELD_TRANSITION_FULL_DURATION_SEC: f32 = 0.42;
/// 第 13 主题轻量淡入扫线切屏时长（Reduced 模式：180ms）。
pub const ENDFIELD_TRANSITION_REDUCED_DURATION_SEC: f32 = 0.18;
/// Phase 1 斜切裂隙展开主窗结束时间（140ms）。
#[allow(dead_code)]
pub const ENDFIELD_PHASE1_END_SEC: f32 = 0.14;
/// Phase 2 战术栅格重构与光学折射残影时间窗（100ms..320ms）。
pub const ENDFIELD_PHASE2_START_SEC: f32 = 0.10;
pub const ENDFIELD_PHASE2_END_SEC: f32 = 0.32;
/// Phase 3 精密收敛锁定起始时间（280ms..420ms，由 `INSTRUMENT_SNAP` 闭式阻尼弹簧收尾）。
pub const ENDFIELD_PHASE3_START_SEC: f32 = 0.28;

/// 终末纪元 × P3R 多阶段电影级战术光幕切屏状态机（144Hz 丝滑 + 严格收敛 0Hz 静止守恒）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EndfieldTransitionState {
    active: bool,
    elapsed_sec: f32,
    duration_sec: f32,
    motion_mode: MotionMode,
    sector_code: &'static str,
    direction: f32,
    settle_spring: SpringState,
}

impl Default for EndfieldTransitionState {
    fn default() -> Self {
        Self {
            active: false,
            elapsed_sec: 0.0,
            duration_sec: ENDFIELD_TRANSITION_FULL_DURATION_SEC,
            motion_mode: MotionMode::Full,
            sector_code: "SEC-13 // ENDFIELD",
            direction: 1.0,
            settle_spring: SpringState::new(1.0, 1.0, SpringConfig::INSTRUMENT_SNAP),
        }
    }
}

impl EndfieldTransitionState {
    /// 触发一次多阶段终末纪元 × P3R 战术光幕切屏：
    /// - `Full`：420ms 全华丽三阶段转场；
    /// - `Reduced`：180ms 轻量淡入扫线（零晕动症大位移）；
    /// - `Off` 或低功耗极简模式：0ms 瞬切，立即清零零唤醒。
    pub fn trigger(
        &mut self,
        sector_code: &'static str,
        direction: f32,
        motion_mode: MotionMode,
        low_power: bool,
    ) {
        if low_power || motion_mode == MotionMode::Off {
            self.reset();
            return;
        }
        self.active = true;
        self.elapsed_sec = 0.0;
        self.motion_mode = motion_mode;
        self.duration_sec = match motion_mode {
            MotionMode::Full => ENDFIELD_TRANSITION_FULL_DURATION_SEC,
            MotionMode::Reduced => ENDFIELD_TRANSITION_REDUCED_DURATION_SEC,
            MotionMode::Off => 0.0,
        };
        self.sector_code = if sector_code.trim().is_empty() {
            "SEC-13 // ENDFIELD"
        } else {
            sector_code
        };
        self.direction = if direction.is_finite() && direction < 0.0 {
            -1.0
        } else {
            1.0
        };
        self.settle_spring = SpringState::new(0.0, 1.0, SpringConfig::INSTRUMENT_SNAP);
    }

    /// 瞬时干净归零（切出第 13 主题 / 开启低功耗 / 切 `MotionMode::Off` 时调用，确保零残留与 0Hz 静止）。
    pub fn reset(&mut self) {
        self.active = false;
        self.elapsed_sec = 0.0;
        self.settle_spring.snap(1.0);
    }

    /// 推进一帧转场时钟与 Phase 3 闭式阻尼弹簧：
    /// 返回 `true` 仅当转场尚未结束、需要请求下一帧；`t >= duration` 时自动 `reset()` 并返回 `false`（100% 释放重绘回归 0Hz）。
    pub fn advance(&mut self, raw_dt: f32, motion_mode: MotionMode, low_power: bool) -> bool {
        if !self.active {
            return false;
        }
        if low_power || motion_mode == MotionMode::Off || self.duration_sec <= 0.001 {
            self.reset();
            return false;
        }
        // Closed-form settle spring + elapsed timer accept unclamped real dt so frame stalls never slow-motion.
        let dt = if raw_dt.is_finite() {
            raw_dt.max(0.0)
        } else {
            0.0
        };
        self.elapsed_sec += dt;
        if self.motion_mode == MotionMode::Full && self.elapsed_sec >= ENDFIELD_PHASE3_START_SEC {
            let _ = self.settle_spring.step(dt);
        }
        if self.elapsed_sec >= self.duration_sec {
            self.reset();
            return false;
        }
        true
    }

    #[inline]
    pub fn is_active(&self) -> bool {
        self.active
    }

    #[inline]
    pub fn elapsed_sec(&self) -> f32 {
        self.elapsed_sec
    }

    #[inline]
    pub fn duration_sec(&self) -> f32 {
        self.duration_sec
    }

    #[inline]
    pub fn motion_mode(&self) -> MotionMode {
        self.motion_mode
    }

    #[inline]
    pub fn sector_code(&self) -> &'static str {
        self.sector_code
    }

    #[inline]
    pub fn normalized_progress(&self) -> f32 {
        if !self.active || self.duration_sec <= 0.001 {
            1.0
        } else {
            (self.elapsed_sec / self.duration_sec).clamp(0.0, 1.0)
        }
    }

    /// Phase 3 闭式阻尼弹簧收敛进度（`0.0..=1.0`，仅在 280–420ms 活跃）。
    #[inline]
    pub fn phase3_lock_progress(&self) -> f32 {
        if !self.active {
            return 1.0;
        }
        if self.elapsed_sec < ENDFIELD_PHASE3_START_SEC {
            return 0.0;
        }
        let linear = ((self.elapsed_sec - ENDFIELD_PHASE3_START_SEC)
            / (self.duration_sec - ENDFIELD_PHASE3_START_SEC).max(0.01))
        .clamp(0.0, 1.0);
        self.settle_spring.value.clamp(linear * 0.85, 1.0)
    }
}

/// 3f. 终末纪元 × P3R 电影级多阶段「战术光幕切屏」转场（~420ms Full / 180ms Reduced / 0ms Off）：
/// - **Phase 1（0–140ms）斜切裂隙展开**：45° 双层反相位战术快门光刃（主刃工业高亮黄 `#F5D800` + 副刃电光青 `#22D3EE`）自左下向右上高速劈开视口，伴随细密斜纹警戒带（Hazard Chevron）脉冲闪过；
/// - **Phase 2（100–320ms）战术栅格重构与光学折射残影**：纯算术 24pt 精密点阵波纹 + 中心十字准星 + 水平扫描线簇 + 切屏目标页极简工业角标（如 `SEC-01 // CHAT`）；
/// - **Phase 3（280–420ms）精密收敛锁定**：闭式阻尼弹簧 `INSTRUMENT_SNAP` 四角瞄准锁定收尾，透明度与位移严格归零；
/// - 结束后 100% 停止绘制与重绘请求，严守 **0Hz 静止守恒**。
pub fn paint_endfield_tactical_curtain_transition(
    painter: &Painter,
    rect: Rect,
    state: &EndfieldTransitionState,
    tp: &ThemePalette,
) {
    if !state.is_active()
        || rect.width() < 16.0
        || rect.height() < 16.0
        || crate::theme::is_low_power_lite_mode()
    {
        return;
    }

    let p = state.normalized_progress();
    if !p.is_finite() || p <= 0.0005 || p >= 0.9995 {
        return;
    }

    let clipped = painter.with_clip_rect(rect);
    let w = rect.width();
    let h = rect.height();
    let amber = Color32::from_rgb(0xF5, 0xD8, 0x00);
    let amber_hi = Color32::from_rgb(0xFF, 0xF3, 0x80);
    let cyan = Color32::from_rgb(0x22, 0xD3, 0xEE);
    let cyan_hi = Color32::from_rgb(0x7A, 0xF4, 0xFF);
    let diamond = Color32::from_rgb(0xF8, 0xFC, 0xFF);
    let obsidian = Color32::from_rgb(0x08, 0x0A, 0x0F);
    let alert_orange = Color32::from_rgb(0xFF, 0x4D, 0x2D);

    // ── MotionMode::Reduced：180ms 轻量淡入扫线（防晕动症大位移） ───────────
    if state.motion_mode() == MotionMode::Reduced {
        let env = (p * PI).sin().powf(0.75);
        clipped.rect_filled(
            rect,
            CornerRadius::ZERO,
            palette::with_alpha(obsidian, (52.0 * env).clamp(0.0, 64.0) as u8),
        );
        let line_y = rect.top() + h * (0.12 + 0.76 * (1.0 - (1.0 - p).powi(2)));
        clipped.line_segment(
            [pos2(rect.left(), line_y), pos2(rect.right(), line_y)],
            Stroke::new(2.0_f32, palette::with_alpha(amber, (190.0 * env) as u8)),
        );
        clipped.line_segment(
            [pos2(rect.left(), line_y + 3.0), pos2(rect.right(), line_y + 3.0)],
            Stroke::new(1.0_f32, palette::with_alpha(cyan, (145.0 * env) as u8)),
        );
        paint_endfield_sector_badge(
            &clipped,
            rect,
            state.sector_code(),
            env,
            0.0,
            amber,
            cyan,
            obsidian,
            tp.text_primary,
        );
        return;
    }

    // ── MotionMode::Full：420ms 三阶段电影级战术光幕 ─────────────────────────
    let t = state.elapsed_sec().clamp(0.0, state.duration_sec());
    let p3_lock = state.phase3_lock_progress();
    // Phase 3 全局淡出收敛系数（280ms 后随阻尼弹簧精密归零）
    let master_fade = if t >= ENDFIELD_PHASE3_START_SEC {
        (1.0 - p3_lock).max(0.0).powf(1.35)
    } else {
        1.0
    };
    if master_fade <= 0.002 {
        return;
    }

    // 0. 底层战术景深柔暗光幕（快速建立高对比舞台，Phase 2 后半平滑消退）
    let veil_in = (t / 0.055).clamp(0.0, 1.0);
    let veil_out = (1.0 - ((t - 0.16) / 0.24).clamp(0.0, 1.0)).powf(1.4);
    let veil_a = (84.0 * veil_in * veil_out * master_fade).clamp(0.0, 96.0) as u8;
    if veil_a > 1 {
        clipped.rect_filled(rect, CornerRadius::ZERO, palette::with_alpha(obsidian, veil_a));
    }

    // ── Phase 1（0–140ms，余韵拖尾至 230ms）：斜切裂隙展开 ────────────────────
    // 45° 双层反相位战术快门光刃（主刃工业高亮黄自左下->右上高速劈开，副刃电光青反相位交锋）
    if t <= 0.25 {
        let p1_raw = (t / 0.165).clamp(0.0, 1.0);
        let p1_ease = 1.0 - (1.0 - p1_raw).powi(3);
        let p1_in = (t / 0.025).clamp(0.0, 1.0);
        let p1_tail = (1.0 - ((t - 0.115) / 0.135).clamp(0.0, 1.0)).powf(1.35);
        let p1_env = (p1_in * p1_tail * master_fade).clamp(0.0, 1.0);

        if p1_env > 0.005 {
            // 45° 斜切：左下向右上劈开（top 处向右偏移 +slant，bottom 处向左偏移 -slant，使光刃呈 / 45° 角）
            let slant = h * 0.72;
            let travel = w + slant * 1.45;
            let primary_x = if state.direction >= 0.0 {
                rect.left() - slant * 0.65 + travel * p1_ease
            } else {
                rect.right() + slant * 0.65 - travel * p1_ease
            };
            // 反相位电光青副刃（自对向高速掠回交汇）
            let counter_raw = ((t - 0.015) / 0.175).clamp(0.0, 1.0);
            let counter_ease = 1.0 - (1.0 - counter_raw).powi(3);
            let counter_x = if state.direction >= 0.0 {
                rect.right() + slant * 0.45 - travel * 0.88 * counter_ease
            } else {
                rect.left() - slant * 0.45 + travel * 0.88 * counter_ease
            };

            let push_slash_band = |cx: f32, band_w: f32, col: Color32, slope_sign: f32| {
                let half = band_w * 0.5;
                let dx = slant * 0.5 * slope_sign;
                let pts = vec![
                    pos2(cx - half + dx, rect.top() - 6.0),
                    pos2(cx + half + dx, rect.top() - 6.0),
                    pos2(cx + half - dx, rect.bottom() + 6.0),
                    pos2(cx - half - dx, rect.bottom() + 6.0),
                ];
                clipped.add(Shape::convex_polygon(pts, col, Stroke::NONE));
            };

            // 1a. 深钛快门后翼暗带
            let wing_w = (w * 0.22).clamp(84.0, 260.0);
            let trail_sign = if state.direction >= 0.0 { -1.0 } else { 1.0 };
            push_slash_band(
                primary_x + trail_sign * wing_w * 0.48,
                wing_w,
                palette::with_alpha(obsidian, (164.0 * p1_env) as u8),
                1.0,
            );

            // 1b. 细密斜纹警戒带（Hazard Chevron，沿主刃后缘 45° 斜切带脉冲闪过）
            let chevron_strip_x = primary_x + trail_sign * (wing_w * 0.20 + 26.0);
            let chevron_count = ((h / 52.0).ceil() as usize).clamp(5, 14);
            let chevron_h = h / chevron_count as f32;
            let chev_w = (w * 0.042).clamp(18.0, 44.0);
            let chev_col = palette::with_alpha(amber, (158.0 * p1_env) as u8);
            for i in 0..chevron_count {
                if i % 2 != 0 {
                    continue;
                }
                let y0 = rect.top() + i as f32 * chevron_h;
                let y1 = (y0 + chevron_h * 0.62).min(rect.bottom());
                let frac0 = ((y0 - rect.top()) / h.max(1.0)).clamp(0.0, 1.0);
                let frac1 = ((y1 - rect.top()) / h.max(1.0)).clamp(0.0, 1.0);
                let x0 = chevron_strip_x + slant * (0.5 - frac0);
                let x1 = chevron_strip_x + slant * (0.5 - frac1);
                let poly = vec![
                    pos2(x0 - chev_w * 0.5, y0),
                    pos2(x0 + chev_w * 0.5, y0),
                    pos2(x1 + chev_w * 0.5, y1),
                    pos2(x1 - chev_w * 0.5, y1),
                ];
                clipped.add(Shape::convex_polygon(poly, chev_col, Stroke::NONE));
            }

            // 1c. 反相位电光青副刃（#22D3EE + 冰青高光芯 + 双高速折射细线）
            let cyan_w = (w * 0.044).clamp(16.0, 46.0);
            push_slash_band(
                counter_x,
                cyan_w,
                palette::with_alpha(cyan, (198.0 * p1_env) as u8),
                1.0,
            );
            push_slash_band(
                counter_x - trail_sign * cyan_w * 0.22,
                (cyan_w * 0.22).clamp(2.5, 7.0),
                palette::with_alpha(cyan_hi, (226.0 * p1_env) as u8),
                1.0,
            );

            // 1d. 主刃：工业高亮琥珀黄 (#F5D800) + 极细橙红校验丝 + 钻石白核心锋线
            let primary_w = (w * 0.072).clamp(26.0, 74.0);
            push_slash_band(
                primary_x + trail_sign * (primary_w * 0.54),
                (primary_w * 0.14).clamp(3.0, 8.0),
                palette::with_alpha(alert_orange, (148.0 * p1_env) as u8),
                1.0,
            );
            push_slash_band(
                primary_x,
                primary_w,
                palette::with_alpha(amber, (234.0 * p1_env) as u8),
                1.0,
            );
            push_slash_band(
                primary_x - trail_sign * (primary_w * 0.18),
                (primary_w * 0.34).clamp(6.0, 18.0),
                palette::with_alpha(amber_hi, (224.0 * p1_env) as u8),
                1.0,
            );
            push_slash_band(
                primary_x - trail_sign * (primary_w * 0.36),
                (primary_w * 0.14).clamp(2.8, 7.5),
                palette::with_alpha(diamond, (242.0 * p1_env) as u8),
                1.0,
            );

            // 1e. 前导 3 道高速斜切折射速度线
            for (offset, col, mul) in [
                (28.0_f32, amber, 0.85_f32),
                (52.0_f32, cyan, 0.72_f32),
                (78.0_f32, diamond, 0.45_f32),
            ] {
                let sx = primary_x - trail_sign * offset;
                clipped.line_segment(
                    [
                        pos2(sx + slant * 0.5, rect.top()),
                        pos2(sx - slant * 0.5, rect.bottom()),
                    ],
                    Stroke::new(
                        1.25_f32,
                        palette::with_alpha(col, (205.0 * p1_env * mul) as u8),
                    ),
                );
            }
        }
    }

    // ── Phase 2（100–320ms，柔和收尾至 380ms）：战术栅格重构与光学折射残影 ──
    if t >= ENDFIELD_PHASE2_START_SEC && t <= 0.39 {
        let p2 = ((t - ENDFIELD_PHASE2_START_SEC)
            / (ENDFIELD_PHASE2_END_SEC - ENDFIELD_PHASE2_START_SEC))
            .clamp(0.0, 1.0);
        let p2_in = ((t - ENDFIELD_PHASE2_START_SEC) / 0.045).clamp(0.0, 1.0);
        let p2_out = (1.0 - ((t - 0.255) / 0.135).clamp(0.0, 1.0)).powf(1.25);
        let p2_env = (p2_in * p2_out * master_fade).clamp(0.0, 1.0);

        if p2_env > 0.005 {
            let center = rect.center();
            let max_r = (w * 0.5).hypot(h * 0.5).max(80.0);
            let wave_r = max_r * (0.12 + 0.96 * (1.0 - (1.0 - p2).powi(2)));
            let band_half = (max_r * 0.16).clamp(56.0, 148.0);

            // 2a. 24pt 精密点阵径向波纹（自适应网格上限保证 144Hz 零负担）
            let dot_step = if w * h > 1_800_000.0 {
                48.0_f32
            } else {
                24.0_f32
            };
            let cols = ((w / dot_step).floor() as usize).clamp(4, 56);
            let rows = ((h / dot_step).floor() as usize).clamp(4, 34);
            let start_x = center.x - (cols as f32 * 0.5) * dot_step;
            let start_y = center.y - (rows as f32 * 0.5) * dot_step;
            let mut drawn_dots = 0usize;
            for r_idx in 0..=rows {
                let y = start_y + r_idx as f32 * dot_step;
                if y < rect.top() + 8.0 || y > rect.bottom() - 8.0 {
                    continue;
                }
                for c_idx in 0..=cols {
                    if drawn_dots >= 180 {
                        break;
                    }
                    let x = start_x + c_idx as f32 * dot_step;
                    if x < rect.left() + 8.0 || x > rect.right() - 8.0 {
                        continue;
                    }
                    let dist = (x - center.x).hypot(y - center.y);
                    let delta = (dist - wave_r).abs();
                    if delta < band_half {
                        let ring_k = (1.0 - delta / band_half).powf(1.6);
                        let is_major = (r_idx + c_idx) % 2 == 0;
                        let col = if is_major { amber } else { cyan };
                        let a = ((if is_major { 172.0 } else { 142.0 }) * ring_k * p2_env)
                            .clamp(0.0, 210.0) as u8;
                        if a > 6 {
                            let rad = if is_major { 1.45 } else { 1.15 };
                            clipped.circle_filled(pos2(x, y), rad, palette::with_alpha(col, a));
                            drawn_dots += 1;
                        }
                    }
                }
            }

            // 2b. 中心精密战术十字准星 + 四象限收缩对焦框
            let focus_r = (w.min(h) * (0.20 - 0.065 * p2)).clamp(48.0, 170.0);
            let bracket_len = (focus_r * 0.28).clamp(14.0, 34.0);
            let ret_st = Stroke::new(1.15_f32, palette::with_alpha(cyan, (148.0 * p2_env) as u8));
            let amb_st = Stroke::new(1.25_f32, palette::with_alpha(amber, (176.0 * p2_env) as u8));
            // 中心准星十字（中间留 10px 透空呼吸眼）
            let gap = 10.0_f32;
            let cross_ext = (focus_r * 0.42).clamp(22.0, 56.0);
            clipped.line_segment(
                [pos2(center.x - cross_ext, center.y), pos2(center.x - gap, center.y)],
                amb_st,
            );
            clipped.line_segment(
                [pos2(center.x + gap, center.y), pos2(center.x + cross_ext, center.y)],
                amb_st,
            );
            clipped.line_segment(
                [pos2(center.x, center.y - cross_ext), pos2(center.x, center.y - gap)],
                ret_st,
            );
            clipped.line_segment(
                [pos2(center.x, center.y + gap), pos2(center.x, center.y + cross_ext)],
                ret_st,
            );
            // 四象限 L 校准角
            for (sx, sy) in [(-1.0_f32, -1.0_f32), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                let corner = pos2(center.x + sx * focus_r, center.y + sy * focus_r);
                let st = if sx * sy > 0.0 { amb_st } else { ret_st };
                clipped.add(Shape::line(
                    vec![
                        pos2(corner.x - sx * bracket_len, corner.y),
                        corner,
                        pos2(corner.x, corner.y - sy * bracket_len),
                    ],
                    st,
                ));
            }

            // 2c. 水平光学折射扫描线簇（8 条高速错落电光青×琥珀黄残影线）
            const SCAN_ROWS: [(f32, f32, f32, bool); 8] = [
                (0.14, 0.36, 0.00, true),
                (0.24, 0.52, 0.18, false),
                (0.37, 0.44, -0.10, true),
                (0.49, 0.62, 0.08, false),
                (0.61, 0.38, -0.16, true),
                (0.73, 0.56, 0.12, false),
                (0.82, 0.42, -0.06, true),
                (0.90, 0.30, 0.22, false),
            ];
            for &(y_frac, len_frac, phase_off, is_amber) in &SCAN_ROWS {
                let sy = rect.top() + h * y_frac;
                let scan_u = (p2 * 1.35 + phase_off).clamp(0.0, 1.0);
                let seg_w = w * len_frac;
                let sx0 = if state.direction >= 0.0 {
                    rect.left() - seg_w * 0.4 + (w + seg_w * 0.8) * scan_u
                } else {
                    rect.right() + seg_w * 0.4 - (w + seg_w * 0.8) * scan_u - seg_w
                };
                let sx1 = sx0 + seg_w;
                let main_c = if is_amber { amber } else { cyan };
                let echo_c = if is_amber { cyan } else { amber };
                let line_a = (152.0 * p2_env) as u8;
                clipped.line_segment(
                    [pos2(sx0, sy), pos2(sx1, sy)],
                    Stroke::new(1.35_f32, palette::with_alpha(main_c, line_a)),
                );
                // 光学色散微错位残影线（+2px 垂直偏移）
                clipped.line_segment(
                    [pos2(sx0 + 18.0, sy + 2.0), pos2(sx1 - 12.0, sy + 2.0)],
                    Stroke::new(0.8_f32, palette::with_alpha(echo_c, (line_a as f32 * 0.55) as u8)),
                );
            }

            // 2d. 目标页极简工业代号角标（如 SEC-01 // CHAT、SEC-03 // MEMORY）
            let slide_px = (1.0 - (1.0 - p2).powi(3)) * 18.0 - 18.0;
            paint_endfield_sector_badge(
                &clipped,
                rect,
                state.sector_code(),
                p2_env,
                slide_px * state.direction,
                amber,
                cyan,
                obsidian,
                tp.text_primary,
            );
        }
    }

    // ── Phase 3（280–420ms）：闭式阻尼弹簧 INSTRUMENT_SNAP 四角精密锁定收敛 ──
    if t >= ENDFIELD_PHASE3_START_SEC {
        let lock_env = ((1.0 - p3_lock).max(0.0).powf(1.25)).clamp(0.0, 1.0);
        if lock_env > 0.005 {
            // 四角大瞄准括弧从 30px 快速向视口边缘 10px 锁止收敛并淡出
            let margin = 30.0 - 20.0 * p3_lock;
            let arm = (34.0 - 8.0 * p3_lock).clamp(18.0, 38.0);
            let outer_st = Stroke::new(
                1.8_f32,
                palette::with_alpha(amber, (224.0 * lock_env) as u8),
            );
            let inner_st = Stroke::new(
                1.0_f32,
                palette::with_alpha(cyan, (186.0 * lock_env) as u8),
            );
            let r_out = rect.shrink(margin.min(w * 0.2).min(h * 0.2));
            let r_in = r_out.shrink(4.0);
            if r_in.width() > 24.0 && r_in.height() > 24.0 {
                // 左上
                clipped.add(Shape::line(
                    vec![
                        pos2(r_out.left(), r_out.top() + arm),
                        r_out.left_top(),
                        pos2(r_out.left() + arm, r_out.top()),
                    ],
                    outer_st,
                ));
                clipped.add(Shape::line(
                    vec![
                        pos2(r_in.left(), r_in.top() + arm * 0.62),
                        r_in.left_top(),
                        pos2(r_in.left() + arm * 0.62, r_in.top()),
                    ],
                    inner_st,
                ));
                // 右上
                clipped.add(Shape::line(
                    vec![
                        pos2(r_out.right() - arm, r_out.top()),
                        r_out.right_top(),
                        pos2(r_out.right(), r_out.top() + arm),
                    ],
                    outer_st,
                ));
                clipped.add(Shape::line(
                    vec![
                        pos2(r_in.right() - arm * 0.62, r_in.top()),
                        r_in.right_top(),
                        pos2(r_in.right(), r_in.top() + arm * 0.62),
                    ],
                    inner_st,
                ));
                // 右下
                clipped.add(Shape::line(
                    vec![
                        pos2(r_out.right() - arm, r_out.bottom()),
                        r_out.right_bottom(),
                        pos2(r_out.right(), r_out.bottom() - arm),
                    ],
                    outer_st,
                ));
                clipped.add(Shape::line(
                    vec![
                        pos2(r_in.right() - arm * 0.62, r_in.bottom()),
                        r_in.right_bottom(),
                        pos2(r_in.right(), r_in.bottom() - arm * 0.62),
                    ],
                    inner_st,
                ));
                // 左下
                clipped.add(Shape::line(
                    vec![
                        pos2(r_out.left(), r_out.bottom() - arm),
                        r_out.left_bottom(),
                        pos2(r_out.left() + arm, r_out.bottom()),
                    ],
                    outer_st,
                ));
                clipped.add(Shape::line(
                    vec![
                        pos2(r_in.left(), r_in.bottom() - arm * 0.62),
                        r_in.left_bottom(),
                        pos2(r_in.left() + arm * 0.62, r_in.bottom()),
                    ],
                    inner_st,
                ));
            }

            // 顶/底 1px 冰青收尾锁止脉冲细线
            let bar_half = (w * 0.42 * (1.0 - 0.35 * p3_lock)).max(24.0);
            let cx = rect.center().x;
            clipped.line_segment(
                [
                    pos2(cx - bar_half, rect.top() + 3.0),
                    pos2(cx + bar_half, rect.top() + 3.0),
                ],
                Stroke::new(1.2_f32, palette::with_alpha(cyan, (168.0 * lock_env) as u8)),
            );
            clipped.line_segment(
                [
                    pos2(cx - bar_half * 0.72, rect.bottom() - 3.0),
                    pos2(cx + bar_half * 0.72, rect.bottom() - 3.0),
                ],
                Stroke::new(1.2_f32, palette::with_alpha(amber, (168.0 * lock_env) as u8)),
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_endfield_sector_badge(
    clipped: &Painter,
    rect: Rect,
    sector_code: &str,
    env: f32,
    dx: f32,
    amber: Color32,
    cyan: Color32,
    obsidian: Color32,
    text_primary: Color32,
) {
    if env <= 0.02 || rect.width() < 260.0 || rect.height() < 120.0 {
        return;
    }
    let badge_w = 218.0_f32.min(rect.width() * 0.48);
    let badge_h = 34.0_f32;
    let right = rect.right() - 28.0 + dx;
    let bottom = rect.bottom() - 36.0;
    let r = Rect::from_min_max(pos2(right - badge_w, bottom - badge_h), pos2(right, bottom));
    let cut = 10.0_f32;
    let poly = vec![
        r.left_top(),
        pos2(r.right() - cut, r.top()),
        pos2(r.right(), r.top() + cut),
        r.right_bottom(),
        pos2(r.left() + cut, r.bottom()),
        pos2(r.left(), r.bottom() - cut),
    ];
    clipped.add(Shape::convex_polygon(
        poly.clone(),
        palette::with_alpha(obsidian, (218.0 * env) as u8),
        Stroke::new(1.15_f32, palette::with_alpha(amber, (215.0 * env) as u8)),
    ));
    // 左侧 3px 工业琥珀黄竖标 + 顶部冰青微线
    clipped.rect_filled(
        Rect::from_min_size(pos2(r.left() + 2.0, r.top() + 3.0), vec2(3.0, r.height() - 13.0)),
        CornerRadius::ZERO,
        palette::with_alpha(amber, (238.0 * env) as u8),
    );
    clipped.line_segment(
        [pos2(r.left() + 8.0, r.top() + 1.5), pos2(r.right() - cut - 4.0, r.top() + 1.5)],
        Stroke::new(1.0_f32, palette::with_alpha(cyan, (195.0 * env) as u8)),
    );
    clipped.text(
        pos2(r.left() + 14.0, r.center().y),
        Align2::LEFT_CENTER,
        sector_code,
        FontId::monospace(12.5),
        palette::with_alpha(text_primary, (240.0 * env) as u8),
    );
    // 右侧微校验方块
    clipped.rect_filled(
        Rect::from_min_size(pos2(r.right() - 14.0, r.bottom() - 10.0), vec2(6.0, 4.0)),
        CornerRadius::ZERO,
        palette::with_alpha(cyan, (210.0 * env) as u8),
    );
}

/// 3f-compat. 终末纪元 · Endfield 兼容切页转场入口（按归一化进度 `progress_0_to_1` 代理至新版三阶段战术光幕引擎）。
///
/// 严守静止 0Hz：`progress_0_to_1 <= 0.001` 或 `>= 0.999` 或低功耗极简模式立即返回零绘制。
#[allow(dead_code)]
pub fn paint_endfield_tactical_grid_wipe(
    painter: &Painter,
    rect: Rect,
    progress_0_to_1: f32,
    tp: &ThemePalette,
) {
    if !progress_0_to_1.is_finite()
        || progress_0_to_1 <= 0.001
        || progress_0_to_1 >= 0.999
        || rect.width() < 16.0
        || rect.height() < 16.0
        || crate::theme::is_low_power_lite_mode()
    {
        return;
    }
    let mut temp_state = EndfieldTransitionState::default();
    temp_state.active = true;
    temp_state.motion_mode = MotionMode::Full;
    temp_state.duration_sec = ENDFIELD_TRANSITION_FULL_DURATION_SEC;
    temp_state.elapsed_sec =
        progress_0_to_1.clamp(0.0, 1.0) * ENDFIELD_TRANSITION_FULL_DURATION_SEC;
    if temp_state.elapsed_sec >= ENDFIELD_PHASE3_START_SEC {
        let p3 = ((temp_state.elapsed_sec - ENDFIELD_PHASE3_START_SEC)
            / (ENDFIELD_TRANSITION_FULL_DURATION_SEC - ENDFIELD_PHASE3_START_SEC))
            .clamp(0.0, 1.0);
        temp_state.settle_spring.snap(p3);
    }
    paint_endfield_tactical_curtain_transition(painter, rect, &temp_state, tp);
}

/// 3c. JOUSKA v3.2 输入框角色同步边缘流光束（柔和呼吸、不刺眼、不挡文字）。
///
/// - `focus_strength` in `0.0..=1.0`：聚焦/流式生成/拖拽活跃态渐强；
/// - `MotionMode::Off` 时仅绘制极克制静态微边，零动画重绘。
pub fn paint_composer_role_beam(
    painter: &Painter,
    rect: Rect,
    corner_radius: f32,
    accent_primary: Color32,
    accent_secondary: Color32,
    focus_strength: f32,
    elapsed: f32,
    motion_mode: MotionMode,
) {
    if rect.width() < 24.0 || rect.height() < 16.0 {
        return;
    }
    let focus = focus_strength.clamp(0.0, 1.0);
    if focus <= 0.02 {
        return;
    }
    let safe_t = if elapsed.is_finite() {
        elapsed.rem_euclid(10_000.0)
    } else {
        0.0
    };

    if motion_mode == MotionMode::Off {
        let cr = CornerRadius::same(
            corner_radius
                .clamp(0.0, (rect.width().min(rect.height()) * 0.5).min(24.0))
                .round() as u8,
        );
        let col = palette::mix_color(
            accent_primary,
            accent_secondary,
            0.3,
            (95.0 * focus).clamp(24.0, 118.0) as u8,
        );
        painter.rect_stroke(rect, cr, Stroke::new(1.2_f32, col), StrokeKind::Inside);
        return;
    }

    let speed = match motion_mode {
        MotionMode::Full => 1.25_f32,
        MotionMode::Reduced => 0.35_f32,
        MotionMode::Off => 0.0_f32,
    };
    let breath = 0.78 + 0.22 * (safe_t * 2.1).sin();
    let beam_angle = (safe_t * speed).rem_euclid(TAU);

    let pts = sample_rounded_rect_perimeter(rect, corner_radius, 56);
    let n = pts.len();
    if n < 4 {
        return;
    }
    let center = rect.center();
    let specular = Color32::from_rgb(0xF5, 0xFB, 0xFF);

    for i in 0..n {
        let p0 = pts[i];
        let p1 = pts[(i + 1) % n];
        let mid = pos2((p0.x + p1.x) * 0.5, (p0.y + p1.y) * 0.5);
        let seg_ang = (mid.y - center.y).atan2(mid.x - center.x);
        let lag = (beam_angle - seg_ang).rem_euclid(TAU);

        let primary_w = if lag < 1.85 {
            let u = lag / 1.85;
            let lead = (lag / 0.16).clamp(0.0, 1.0);
            lead * (1.0 - u).powf(1.9)
        } else {
            0.0
        };
        let opp_lag = (lag - PI).rem_euclid(TAU);
        let secondary_w = if opp_lag < 1.1 {
            let u = opp_lag / 1.1;
            let lead = (opp_lag / 0.18).clamp(0.0, 1.0);
            lead * (1.0 - u).powf(2.0) * 0.42
        } else {
            0.0
        };

        let intensity = (primary_w + secondary_w).clamp(0.0, 1.0) * focus * breath;
        if intensity <= 0.025 {
            continue;
        }

        let grad_t = (lag / 1.85).clamp(0.0, 1.0);
        let base_rgb = palette::mix_color(accent_primary, accent_secondary, grad_t, 255);
        let core_rgb = if primary_w > 0.74 {
            palette::mix_color(base_rgb, specular, (primary_w - 0.74) * 1.25, 255)
        } else {
            base_rgb
        };

        // 柔和低眩光外晕 + 1.35px 细腻流光刃，绝不刺眼不挡字
        let halo_a = (intensity * 44.0).clamp(0.0, 68.0) as u8;
        if halo_a > 3 {
            painter.line_segment(
                [p0, p1],
                Stroke::new(3.2_f32, palette::with_alpha(base_rgb, halo_a)),
            );
        }
        let core_a = (intensity * 192.0).clamp(0.0, 210.0) as u8;
        painter.line_segment(
            [p0, p1],
            Stroke::new(1.35_f32, palette::with_alpha(core_rgb, core_a)),
        );
    }
}

/// 3d. HORIZON 无框光刃灵动岛底部微光刃高光线（冰电青 / 当前角色主色渐隐光刃）。
pub fn paint_horizon_island_lightblade(
    painter: &Painter,
    island_rect: Rect,
    primary_accent: Color32,
    secondary_accent: Color32,
    crimson_spark: Option<Color32>,
    elapsed: f32,
    motion_mode: crate::theme::MotionMode,
) {
    if island_rect.width() < 48.0 || island_rect.height() < 12.0 {
        return;
    }
    let y = island_rect.bottom() - 0.6;
    let margin_x = (island_rect.height() * 0.42).clamp(12.0, 22.0);
    let x0 = island_rect.left() + margin_x;
    let x1 = island_rect.right() - margin_x;
    if x1 <= x0 + 8.0 {
        return;
    }

    let segs = 28usize;
    let specular = Color32::from_rgb(0xF2, 0xFC, 0xFF);
    let shimmer_center = if motion_mode == crate::theme::MotionMode::Full && elapsed.is_finite() {
        (elapsed * 0.22).rem_euclid(1.0)
    } else {
        0.5
    };
    for i in 0..segs {
        let t0 = i as f32 / segs as f32;
        let t1 = (i + 1) as f32 / segs as f32;
        let tm = (t0 + t1) * 0.5;
        // 中央饱满、两端平滑渐隐
        let env = (tm * PI).sin().powf(0.85);
        if env <= 0.03 {
            continue;
        }
        let xa = x0 + (x1 - x0) * t0;
        let xb = x0 + (x1 - x0) * t1;
        let base = if let Some(cr) = crimson_spark {
            if tm < 0.18 {
                palette::mix_color(cr, primary_accent, tm / 0.18, 255)
            } else {
                palette::mix_color(primary_accent, secondary_accent, (tm - 0.18) / 0.82, 255)
            }
        } else {
            palette::mix_color(primary_accent, secondary_accent, tm, 255)
        };
        let core_col = palette::mix_color(base, specular, (env - 0.65).max(0.0) * 0.9, 255);

        painter.line_segment(
            [pos2(xa, y), pos2(xb, y)],
            Stroke::new(3.6_f32, palette::with_alpha(base, (58.0 * env) as u8)),
        );
        painter.line_segment(
            [pos2(xa, y), pos2(xb, y)],
            Stroke::new(1.45_f32, palette::with_alpha(core_col, (215.0 * env) as u8)),
        );
        if motion_mode == crate::theme::MotionMode::Full {
            let shimmer = (-((tm - shimmer_center) / 0.075).powi(2) * 0.5).exp() * env;
            if shimmer > 0.02 {
                let shimmer_col = palette::mix_color(core_col, specular, 0.78, 255);
                painter.line_segment(
                    [pos2(xa, y - 0.15), pos2(xb, y - 0.15)],
                    Stroke::new(2.0_f32, palette::with_alpha(shimmer_col, (220.0 * shimmer) as u8)),
                );
            }
        }
    }
}

/// 4. HORIZON 电影级 Rack-Focus 景深柔焦遮罩（供 `Ctrl+K` 指令板、设置弹窗、反馈弹窗复用）。
///
/// - GL 就绪时自动联动 `soul_gfx::blur_cache` L2 Dual-Kawase 真景深模糊快照；
/// - 无头/CPU 模式降级为多层径向暗角 + 柔霜景深遮罩，绝不 panic。
pub fn paint_rack_focus_scrim(
    painter: &Painter,
    screen_rect: Rect,
    focus_progress: f32,
    is_light: bool,
) {
    if !focus_progress.is_finite()
        || focus_progress <= 0.002
        || screen_rect.width() < 8.0
        || screen_rect.height() < 8.0
    {
        return;
    }

    let p = focus_progress.clamp(0.0, 1.0);
    // 平滑缓出，让景深聚焦如电影镜头移焦般自然
    let ease = 1.0 - (1.0 - p).powi(3);

    if is_gl_ready() {
        let tp = if is_light {
            ThemeId::HorizonPorcelain.palette()
        } else {
            ThemeId::HorizonVoid.palette()
        };
        paint_rack_focus_backdrop_alpha(painter, screen_rect, &tp, ease);
        return;
    }

    // CPU / 无头降级：电影级景深柔焦遮罩 + 四边光学暗角
    let clipped = painter.with_clip_rect(screen_rect);
    let (base_col, base_alpha, edge_col, edge_alpha) = if is_light {
        (
            Color32::from_rgb(0xE6, 0xEF, 0xFA),
            (168.0 * ease) as u8,
            Color32::from_rgb(0x13, 0x3E, 0xB0),
            (36.0 * ease) as u8,
        )
    } else {
        (
            Color32::from_rgb(0x02, 0x06, 0x12),
            (176.0 * ease) as u8,
            Color32::from_rgb(0x00, 0x02, 0x08),
            (88.0 * ease) as u8,
        )
    };

    clipped.rect_filled(
        screen_rect,
        CornerRadius::ZERO,
        palette::with_alpha(base_col, base_alpha),
    );

    // 四周多层阶梯暗角带（模拟镜头边缘景深失焦）
    let bands = 4usize;
    let w = screen_rect.width();
    let h = screen_rect.height();
    for b in 0..bands {
        let frac = (b + 1) as f32 / bands as f32;
        let strip_h = h * 0.075 * frac;
        let strip_w = w * 0.055 * frac;
        let a = ((edge_alpha as f32) * (1.0 - frac * 0.65) * 0.45).clamp(1.0, 96.0) as u8;
        let vc = palette::with_alpha(edge_col, a);
        clipped.rect_filled(
            Rect::from_min_size(screen_rect.left_top(), vec2(w, strip_h)),
            CornerRadius::ZERO,
            vc,
        );
        clipped.rect_filled(
            Rect::from_min_size(
                pos2(screen_rect.left(), screen_rect.bottom() - strip_h),
                vec2(w, strip_h),
            ),
            CornerRadius::ZERO,
            vc,
        );
        clipped.rect_filled(
            Rect::from_min_size(screen_rect.left_top(), vec2(strip_w, h)),
            CornerRadius::ZERO,
            vc,
        );
        clipped.rect_filled(
            Rect::from_min_size(
                pos2(screen_rect.right() - strip_w, screen_rect.top()),
                vec2(strip_w, h),
            ),
            CornerRadius::ZERO,
            vc,
        );
    }

    // 中心柔光光学对焦微环（极低透明度，强化弹窗空间浮雕感）
    let focus_r = w.min(h) * 0.42;
    let ring_col = if is_light {
        Color32::from_rgba_unmultiplied(255, 255, 255, (52.0 * ease) as u8)
    } else {
        Color32::from_rgba_unmultiplied(56, 189, 248, (22.0 * ease) as u8)
    };
    clipped.circle_stroke(
        screen_rect.center(),
        focus_r,
        Stroke::new(1.0_f32, ring_col),
    );
}

/// 沿圆角矩形顺时针采样近似均匀的周界顶点序列（供绕边情绪流光边框使用）。
fn sample_rounded_rect_perimeter(rect: Rect, radius: f32, target_pts: usize) -> Vec<Pos2> {
    let w = rect.width().max(1.0);
    let h = rect.height().max(1.0);
    let r = radius.clamp(0.0, (w * 0.5).min(h * 0.5));
    let straight_x = (w - 2.0 * r).max(0.0);
    let straight_y = (h - 2.0 * r).max(0.0);
    let corner_arc = FRAC_PI_2 * r;
    let perim = 2.0 * (straight_x + straight_y) + 4.0 * corner_arc;
    if perim <= 1.0 {
        return Vec::new();
    }
    let count = target_pts.clamp(16, 128);
    let mut pts = Vec::with_capacity(count);

    for i in 0..count {
        let mut d = (i as f32 / count as f32) * perim;
        // 1. 顶边 (left+r .. right-r)
        if d <= straight_x {
            pts.push(pos2(rect.left() + r + d, rect.top()));
            continue;
        }
        d -= straight_x;
        // 2. 右上角圆弧 (-PI/2 .. 0)
        if d <= corner_arc && r > 0.1 {
            let a = -FRAC_PI_2 + (d / corner_arc) * FRAC_PI_2;
            pts.push(pos2(
                rect.right() - r + a.cos() * r,
                rect.top() + r + a.sin() * r,
            ));
            continue;
        }
        d -= corner_arc;
        // 3. 右边 (top+r .. bottom-r)
        if d <= straight_y {
            pts.push(pos2(rect.right(), rect.top() + r + d));
            continue;
        }
        d -= straight_y;
        // 4. 右下角圆弧 (0 .. PI/2)
        if d <= corner_arc && r > 0.1 {
            let a = (d / corner_arc) * FRAC_PI_2;
            pts.push(pos2(
                rect.right() - r + a.cos() * r,
                rect.bottom() - r + a.sin() * r,
            ));
            continue;
        }
        d -= corner_arc;
        // 5. 底边 (right-r .. left+r)
        if d <= straight_x {
            pts.push(pos2(rect.right() - r - d, rect.bottom()));
            continue;
        }
        d -= straight_x;
        // 6. 左下角圆弧 (PI/2 .. PI)
        if d <= corner_arc && r > 0.1 {
            let a = FRAC_PI_2 + (d / corner_arc) * FRAC_PI_2;
            pts.push(pos2(
                rect.left() + r + a.cos() * r,
                rect.bottom() - r + a.sin() * r,
            ));
            continue;
        }
        d -= corner_arc;
        // 7. 左边 (bottom-r .. top+r)
        if d <= straight_y {
            pts.push(pos2(rect.left(), rect.bottom() - r - d));
            continue;
        }
        d -= straight_y;
        // 8. 左上角圆弧 (PI .. 3*PI/2)
        let frac = if corner_arc > 0.01 {
            (d / corner_arc).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let a = PI + frac * FRAC_PI_2;
        pts.push(pos2(
            rect.left() + r + a.cos() * r,
            rect.top() + r + a.sin() * r,
        ));
    }
    pts
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::RawInput;

    #[test]
    fn mood_beam_state_parses_english_and_chinese_emotion_strings() {
        assert_eq!(MoodBeamState::from("focused"), MoodBeamState::Focused);
        assert_eq!(MoodBeamState::from("深度思考中"), MoodBeamState::Focused);
        assert_eq!(MoodBeamState::from("curious"), MoodBeamState::Curious);
        assert_eq!(MoodBeamState::from("delighted"), MoodBeamState::Delighted);
        assert_eq!(MoodBeamState::from("alert"), MoodBeamState::Alert);
        assert_eq!(MoodBeamState::from("fatigued"), MoodBeamState::Fatigued);
        assert_eq!(MoodBeamState::from("calm"), MoodBeamState::Calm);
        assert_eq!(MoodBeamState::from("unknown"), MoodBeamState::Calm);
    }

    #[test]
    fn four_v26_aesthetics_apis_render_headless_safely_across_motion_modes() {
        let ctx = egui::Context::default();
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(960.0, 600.0))),
            ..Default::default()
        };
        let out = ctx.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let p = ui.painter();
                let card = Rect::from_min_size(pos2(40.0, 40.0), vec2(280.0, 160.0));
                let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(960.0, 600.0));

                // 1. Mood Border Beam across all motion modes & states
                for mode in [MotionMode::Full, MotionMode::Reduced, MotionMode::Off] {
                    paint_mood_border_beam(p, card, 16.0, MoodBeamState::Focused, 1.35, mode);
                    paint_mood_border_beam(p, card, 0.0, "alert", 2.1, mode);
                }

                // 2. Horizon Event Horizon backdrop (both void & porcelain)
                let void_tp = ThemeId::HorizonVoid.palette();
                let porcelain_tp = ThemeId::HorizonPorcelain.palette();
                paint_horizon_event_horizon_backdrop(
                    p,
                    screen,
                    &void_tp,
                    0.35,
                    3.2,
                    MotionMode::Full,
                );
                paint_horizon_event_horizon_backdrop(
                    p,
                    screen,
                    &porcelain_tp,
                    -0.25,
                    3.2,
                    MotionMode::Off,
                );

                // 3. P3R Diagonal Wipe (idle boundaries + active midpoint)
                let p3r = ThemeId::P3rReload.palette();
                paint_p3r_diagonal_wipe(p, screen, 0.0, p3r.accent_primary, p3r.decor_seal);
                paint_p3r_diagonal_wipe(p, screen, 0.48, p3r.accent_primary, p3r.decor_seal);
                paint_p3r_diagonal_wipe(p, screen, 1.0, p3r.accent_primary, p3r.decor_seal);

                // 4. Rack-Focus Scrim (both dark & light)
                paint_rack_focus_scrim(p, screen, 0.0, false);
                paint_rack_focus_scrim(p, screen, 0.85, false);
                paint_rack_focus_scrim(p, screen, 0.85, true);

                // 5. JOUSKA v3.2 Prism Wipe + Composer Role Beam + Island Lightblade
                paint_p3r_prism_wipe(
                    p,
                    screen,
                    0.42,
                    Color32::from_rgb(0x49, 0xE6, 0xFF),
                    Color32::from_rgb(0xF5, 0x9E, 0x0B),
                    p3r.decor_seal,
                );
                for mode in [MotionMode::Full, MotionMode::Reduced, MotionMode::Off] {
                    paint_composer_role_beam(
                        p,
                        card,
                        15.0,
                        p3r.accent_primary,
                        p3r.accent_secondary,
                        1.0,
                        1.6,
                        mode,
                    );
                }
                paint_horizon_island_lightblade(
                    p,
                    Rect::from_min_size(pos2(120.0, 8.0), vec2(520.0, 34.0)),
                    p3r.accent_primary,
                    p3r.accent_secondary,
                    Some(p3r.decor_seal),
                    1.6,
                    MotionMode::Full,
                );

                // 6. Endfield Industrial procedural backdrop + tactical frame + 420ms tactical curtain wipe
                let ef = ThemeId::EndfieldIndustrial.palette();
                paint_endfield_industrial_backdrop(p, screen, &ef, false, true);
                paint_endfield_industrial_backdrop(p, screen, &ef, true, true);
                paint_endfield_wallpaper_tactical_frame(p, screen, &ef, false, false);
                paint_endfield_wallpaper_tactical_frame(p, screen, &ef, true, true);
                paint_endfield_tactical_grid_wipe(p, screen, 0.0, &ef);
                paint_endfield_tactical_grid_wipe(p, screen, 0.45, &ef);
                paint_endfield_tactical_grid_wipe(p, screen, 1.0, &ef);
            });
        });
        assert!(!out.shapes.is_empty());
    }

    #[test]
    fn v431_endfield_tactical_curtain_transition_phases_0hz_convergence_and_motion_tiers() {
        let ef = ThemeId::EndfieldIndustrial.palette();
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0));
        let raw = RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        };

        // 1. Full 模式：420ms 三阶段推进（144Hz 步进），Phase 1/2/3 全部产出图元，t >= 420ms 严格停止归零
        let mut st = EndfieldTransitionState::default();
        st.trigger("SEC-01 // CHAT", 1.0, MotionMode::Full, false);
        assert!(st.is_active());
        assert!((st.duration_sec() - ENDFIELD_TRANSITION_FULL_DURATION_SEC).abs() < 1e-5);
        assert_eq!(st.sector_code(), "SEC-01 // CHAT");

        let mut saw_phase1 = false;
        let mut saw_phase2 = false;
        let mut saw_phase3 = false;
        let mut settled_step = None;
        let ctx = egui::Context::default();
        for step in 0..120 {
            let active = st.advance(1.0 / 144.0, MotionMode::Full, false);
            if !active {
                settled_step = Some(step);
                break;
            }
            let t = st.elapsed_sec();
            let out = ctx.run(raw.clone(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    paint_endfield_tactical_curtain_transition(ui.painter(), screen, &st, &ef);
                });
            });
            assert!(!out.shapes.is_empty());
            if t < ENDFIELD_PHASE1_END_SEC {
                saw_phase1 = true;
            } else if t < ENDFIELD_PHASE3_START_SEC {
                saw_phase2 = true;
            } else {
                saw_phase3 = true;
                assert!(st.phase3_lock_progress() >= 0.0 && st.phase3_lock_progress() <= 1.0);
            }
        }
        assert!(saw_phase1 && saw_phase2 && saw_phase3, "must traverse all 3 phases");
        assert!(
            settled_step.is_some(),
            "Full 420ms transition must settle cleanly within 120 frames at 144Hz"
        );
        assert!(!st.is_active(), "settled transition must be inactive");
        assert!(!st.advance(1.0 / 144.0, MotionMode::Full, false));

        // 模拟单帧卡顿 250ms：不得因 50ms 钳制进入慢动作，2 帧内必须完成 420ms 转场
        let mut stalled = EndfieldTransitionState::default();
        stalled.trigger("SEC-02 // STALL", 1.0, MotionMode::Full, false);
        assert!(stalled.advance(0.25, MotionMode::Full, false));
        assert!((stalled.elapsed_sec() - 0.25).abs() < 1e-5);
        assert!(!stalled.advance(0.20, MotionMode::Full, false));
        assert!(!stalled.is_active());

        // 验证收敛后绘制不再请求任何重绘（100% 回归 0Hz 静止守恒；egui 新建 Context 首帧自动布局预热，校验第 2 帧）
        let idle_ctx = egui::Context::default();
        let _warmup = idle_ctx.run(raw.clone(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                paint_endfield_tactical_curtain_transition(ui.painter(), screen, &st, &ef);
            });
        });
        let idle_out = idle_ctx.run(raw.clone(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                paint_endfield_tactical_curtain_transition(ui.painter(), screen, &st, &ef);
            });
        });
        let delay = idle_out
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map(|v| v.repaint_delay)
            .unwrap_or(std::time::Duration::MAX);
        assert_eq!(
            delay,
            std::time::Duration::MAX,
            "completed Endfield transition must never request continuous repaints (0Hz idle)"
        );

        // 2. 切出第 13 主题瞬时清零零残留
        st.trigger("SEC-03 // MEMORY", -1.0, MotionMode::Full, false);
        assert!(st.advance(0.08, MotionMode::Full, false));
        assert!(st.is_active());
        st.reset();
        assert!(!st.is_active());
        assert_eq!(st.elapsed_sec(), 0.0);
        assert!(!st.advance(0.016, MotionMode::Full, false));

        // 3. MotionMode::Reduced：180ms 轻量淡入扫线且按时归零
        st.trigger("SEC-02 // STAGE", 1.0, MotionMode::Reduced, false);
        assert!(st.is_active());
        assert!((st.duration_sec() - ENDFIELD_TRANSITION_REDUCED_DURATION_SEC).abs() < 1e-5);
        assert!(st.advance(0.05, MotionMode::Reduced, false));
        let red_out = ctx.run(raw.clone(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                paint_endfield_tactical_curtain_transition(ui.painter(), screen, &st, &ef);
            });
        });
        assert!(!red_out.shapes.is_empty());
        for _ in 0..8 {
            st.advance(0.03, MotionMode::Reduced, false);
        }
        assert!(!st.is_active(), "Reduced 180ms transition must settle cleanly");

        // 4. MotionMode::Off 与低功耗模式：0ms 瞬切、零唤醒
        st.trigger("SEC-07 // SYSTEM", 1.0, MotionMode::Off, false);
        assert!(!st.is_active());
        st.trigger("SEC-07 // SYSTEM", 1.0, MotionMode::Full, true);
        assert!(!st.is_active());
        // 运行中切至 Off 或低功耗立即归零
        st.trigger("SEC-13 // ENDFIELD", 1.0, MotionMode::Full, false);
        assert!(st.is_active());
        assert!(!st.advance(0.016, MotionMode::Off, false));
        assert!(!st.is_active());
    }

    #[test]
    fn ion_star_tide_cpu_fallback_emits_shapes_and_preserves_0hz_idle() {
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(960.0, 600.0));
        let raw = RawInput {
            screen_rect: Some(screen),
            time: Some(0.42),
            ..Default::default()
        };
        let tp = ThemeId::IonTide.palette();
        let ctx = egui::Context::default();
        let _ = ctx.run(raw.clone(), |_| {});
        let _ = ctx.run(raw.clone(), |_| {});
        let out = ctx.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                paint_ion_star_tide_backdrop(
                    ui.painter(),
                    screen,
                    &tp,
                    IonStarTideInput {
                        elapsed: 1.25,
                        intensity: 0.9,
                        reading_mask: 0.35,
                        mouse_uv: Some([0.6, 0.4]),
                        mouse_vel: [0.02, -0.01],
                        click_uv: Some([0.5, 0.5]),
                        click_age: 0.25,
                        motion_mode: MotionMode::Full,
                    },
                );
            });
        });
        assert!(!out.shapes.is_empty(), "CPU fallback must emit star-tide shapes");
        let delay = out
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map(|v| v.repaint_delay)
            .unwrap_or(std::time::Duration::MAX);
        assert_eq!(delay, std::time::Duration::MAX, "backdrop painter itself must stay 0Hz");
    }
}
