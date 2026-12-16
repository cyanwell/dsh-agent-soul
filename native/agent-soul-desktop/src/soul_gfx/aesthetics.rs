//! `soul_gfx::aesthetics` —— AgentSoul v2.6 GPU/CPU 双通路高审美动效原语库：
//! 1. `paint_mood_border_beam`：移植 HORIZON 绕边情绪流光边框（支持 `MoodBeamState` 与字符串直连，严守 `MotionMode`）；
//! 2. `paint_horizon_event_horizon_backdrop`：深空引力透镜黑洞光子环 + 6 层细微戴森轨道弧线（GLSL 330 Core + 高精矢量双通路）；
//! 3. `paint_p3r_diagonal_wipe`：P3R Reload 招牌 280ms 对角线电青+绯红战术斜切扫屏转场；
//! 4. `paint_rack_focus_scrim`：HORIZON 电影级 Rack-Focus 景深柔焦遮罩（GL 自动联动 L2 Dual-Kawase，CPU 多层径向景深降级）。

use crate::soul_gfx::blur_cache::paint_rack_focus_backdrop_alpha;
use crate::soul_gfx::gl_state::{is_gl_ready, FastCallbackGuard};
use crate::soul_gfx::{with_global_gl_engine, SoulGfxGlEngine};
use crate::theme::{palette, MotionMode, ThemeId, ThemePalette};
use eframe::glow::{self, HasContext};
use egui::{
    pos2, vec2, Color32, CornerRadius, PaintCallbackInfo, Painter, Pos2, Rect, Shape, Stroke,
    StrokeKind,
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

/// 3f. 终末纪元 · Endfield 240ms 精密刻度栅格切页转场（仅在切页或切至 `EndfieldIndustrial` 弹簧活跃时触发）。
///
/// 严守静止 0Hz：`progress_0_to_1 <= 0.001` 或 `>= 0.999` 或低功耗极简模式立即返回零绘制。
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

    let p = progress_0_to_1.clamp(0.0, 1.0);
    let ease = 1.0 - (1.0 - p).powi(3);
    let env = (p * PI).sin().powf(0.68);
    let clipped = painter.with_clip_rect(rect);

    let w = rect.width();
    let h = rect.height();
    let scan_x = rect.left() + (w + 120.0) * ease - 60.0;
    let band_w = (w * 0.14).clamp(48.0, 140.0);

    // 1. 深钛扫描栅格尾迹幕
    let veil_rect = Rect::from_min_max(
        pos2((scan_x - band_w).max(rect.left()), rect.top()),
        pos2(scan_x.min(rect.right()), rect.bottom()),
    );
    if veil_rect.width() > 1.0 {
        clipped.rect_filled(
            veil_rect,
            CornerRadius::ZERO,
            palette::with_alpha(tp.surface_0, (112.0 * env) as u8),
        );
        // 尾迹内部精密横向刻度栅格线（每 24px）
        let grid_st = Stroke::new(
            0.75_f32,
            palette::with_alpha(tp.border_glass, (96.0 * env) as u8),
        );
        let rows = ((h / 24.0).floor() as usize).min(48);
        for r in 1..rows {
            let y = rect.top() + r as f32 * 24.0;
            clipped.line_segment([pos2(veil_rect.left(), y), pos2(veil_rect.right(), y)], grid_st);
        }
    }

    // 2. 工业安全明黄前导主扫描刃 + 战术青副校验线
    if scan_x >= rect.left() - 8.0 && scan_x <= rect.right() + 8.0 {
        clipped.line_segment(
            [pos2(scan_x, rect.top()), pos2(scan_x, rect.bottom())],
            Stroke::new(
                2.2_f32,
                palette::with_alpha(tp.accent_primary, (228.0 * env) as u8),
            ),
        );
        clipped.line_segment(
            [pos2(scan_x - 6.0, rect.top()), pos2(scan_x - 6.0, rect.bottom())],
            Stroke::new(
                1.0_f32,
                palette::with_alpha(tp.accent_secondary, (165.0 * env) as u8),
            ),
        );

        // 沿主扫描刃分布的精密标尺短齿（每 32px）
        let tick_st = Stroke::new(
            1.0_f32,
            palette::with_alpha(tp.accent_primary, (196.0 * env) as u8),
        );
        let ticks = ((h / 32.0).floor() as usize).min(40);
        for i in 1..ticks {
            let ty = rect.top() + i as f32 * 32.0;
            let len = if i % 4 == 0 { 10.0_f32 } else { 5.0_f32 };
            clipped.line_segment([pos2(scan_x, ty), pos2(scan_x - len, ty)], tick_st);
        }
    }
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
#[allow(dead_code)]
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

                // 6. Endfield Industrial procedural backdrop + 240ms tactical grid wipe
                let ef = ThemeId::EndfieldIndustrial.palette();
                paint_endfield_industrial_backdrop(p, screen, &ef, false, true);
                paint_endfield_industrial_backdrop(p, screen, &ef, true, true);
                paint_endfield_tactical_grid_wipe(p, screen, 0.0, &ef);
                paint_endfield_tactical_grid_wipe(p, screen, 0.45, &ef);
                paint_endfield_tactical_grid_wipe(p, screen, 1.0, &ef);
            });
        });
        assert!(!out.shapes.is_empty());
    }
}
