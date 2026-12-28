//! ION. Single-pass controls and the lunar welcome surface.
//! Painter coordinates are logical points. Input rectangles never move while pressed.
use crate::soul_gfx::{self, SdfSurfaceStyle};
use crate::theme::{
    self, active_motion_mode, active_palette, palette, MotionMode, ThemeId, ThemePalette,
};
use crate::ui_kit::{paint_icon, IconKind};
use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, FontId, Painter, Pos2, Rect, Sense, Shape, Stroke,
    StrokeKind, Ui,
};
use std::f32::consts::{PI, TAU};

/// ION 04 的三态工作窗。`Home` 是欢迎/入口表面，`Together` 是完整三栏协作，
/// `Focus` 收拢边栏并为评选、Diff 与审查保留最大内容宽度。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IonWindowMode {
    Home,
    Together,
    Focus,
}

impl Default for IonWindowMode {
    fn default() -> Self {
        Self::Together
    }
}

impl IonWindowMode {
    pub const ALL: [Self; 3] = [Self::Home, Self::Together, Self::Focus];

    pub fn label(self) -> &'static str {
        match self {
            Self::Home => "回家",
            Self::Together => "陪伴",
            Self::Focus => "专注",
        }
    }

    #[cfg(test)]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Home => "home",
            Self::Together => "together",
            Self::Focus => "focus",
        }
    }

    #[cfg(test)]
    pub fn from_str(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "home" | "回家" | "首页" => Some(Self::Home),
            "together" | "陪伴" | "协作" => Some(Self::Together),
            "focus" | "专注" => Some(Self::Focus),
            _ => None,
        }
    }

    pub fn cycle_next(self) -> Self {
        match self {
            Self::Home => Self::Together,
            Self::Together => Self::Focus,
            Self::Focus => Self::Home,
        }
    }

    pub fn toggle_together_focus(self) -> Self {
        match self {
            Self::Focus => Self::Together,
            Self::Together | Self::Home => Self::Focus,
        }
    }
}

/// ION 04 专注态是否启用 100% 纯色实底（隐藏壁纸、关闭环境动效与 0ms 过渡）。
#[inline]
pub fn is_focus_solid_canvas(mode: IonWindowMode) -> bool {
    matches!(mode, IonWindowMode::Focus)
}

/// ION 04 三态背景壁纸/空海景通透系数（回家 100% / 陪伴 72% / 专注 0%）。
/// 保留原签名供既有契约与单测向后兼容；运行时统一走 `backdrop_opacity_for_state`。
#[inline]
pub fn backdrop_opacity_for_mode(mode: IonWindowMode) -> f32 {
    match mode {
        IonWindowMode::Home => 1.0,
        IonWindowMode::Together => 0.72,
        IonWindowMode::Focus => 0.0,
    }
}

/// ION v2.0 三态单源背景壁纸通透度（严格单源、严禁与 `effective_backdrop_opacity(true)` 二次相乘）：
/// - `Home`: `0.95`（右 58% 伴侣/立绘完整透出，配合左 90° 渐隐暗幕/雾纱护字）
/// - `Together` + 阅读/密集页：暗色 `0.31`（对齐 Codex ION-04 `.reading #sky`）、浅色 `0.25`
/// - `Together` + 非阅读过渡态：暗色 `0.58`、浅色 `0.48`
/// - `Focus`: `0.0`（100% 纯色实底，0ms 瞬切）
#[inline]
pub fn backdrop_opacity_for_state(mode: IonWindowMode, is_reading: bool, is_light: bool) -> f32 {
    match mode {
        IonWindowMode::Home => 0.95,
        IonWindowMode::Together if is_reading => {
            if is_light {
                0.25
            } else {
                0.31
            }
        }
        IonWindowMode::Together => {
            if is_light {
                0.48
            } else {
                0.58
            }
        }
        IonWindowMode::Focus => 0.0,
    }
}

/// ION v2.0 90° 水平方向三态暗幕/雾纱（GPU 顶点渐变网格，零条带、零浅色黑块）：
/// - 暗色主题：深海墨蓝暗幕（Home 左浓右完全透出 58% 人物；Together 阅读态柔和平铺护字）
/// - 浅色主题：严格使用 `tp.bg_void` 暖宣纸/瓷白雾纱，绝不在 `tp.is_light` 上叠加任何深色黑块！
pub fn paint_three_state_vignette(
    painter: &Painter,
    rect: Rect,
    mode: IonWindowMode,
    is_reading: bool,
    tp: &ThemePalette,
) {
    if is_focus_solid_canvas(mode) || rect.width() <= 1.0 || rect.height() <= 1.0 {
        return;
    }
    let base = if tp.is_light {
        tp.bg_void
    } else if tp.id == ThemeId::IonTide {
        Color32::from_rgb(0x03, 0x0B, 0x1B)
    } else {
        tp.bg_void
    };

    let stops: [(f32, u8); 5] = if tp.is_light {
        if mode == IonWindowMode::Home || !is_reading {
            [(0.0, 218), (0.24, 118), (0.46, 36), (0.68, 0), (1.0, 0)]
        } else {
            [(0.0, 168), (0.28, 184), (0.58, 192), (0.82, 138), (1.0, 88)]
        }
    } else if mode == IonWindowMode::Home || !is_reading {
        [(0.0, 232), (0.24, 112), (0.44, 38), (0.68, 0), (1.0, 0)]
    } else {
        [(0.0, 174), (0.28, 188), (0.58, 198), (0.82, 132), (1.0, 72)]
    };

    let mut mesh = egui::epaint::Mesh::default();
    for (idx, &(t, alpha)) in stops.iter().enumerate() {
        let x = rect.left() + rect.width() * t;
        let col = palette::with_alpha(base, alpha);
        mesh.colored_vertex(pos2(x, rect.top()), col);
        mesh.colored_vertex(pos2(x, rect.bottom()), col);
        if idx > 0 {
            let base_v = ((idx - 1) * 2) as u32;
            mesh.add_triangle(base_v, base_v + 1, base_v + 2);
            mesh.add_triangle(base_v + 2, base_v + 1, base_v + 3);
        }
    }
    painter.add(Shape::mesh(mesh));
}

/// ION 04 三态外舱表面不透明度（回家通透 / 陪伴柔化高对比 / 专注 255 实底）。
#[inline]
pub fn panel_surface_alpha_for_mode(mode: IonWindowMode, is_dark: bool) -> u8 {
    match mode {
        IonWindowMode::Home => {
            if is_dark {
                198
            } else {
                224
            }
        }
        IonWindowMode::Together => {
            if is_dark {
                222
            } else {
                240
            }
        }
        IonWindowMode::Focus => 255,
    }
}

/// ION 04 专注态 100% 纯色实底画布色（深色 `#040D22` / 浅色 `#FAF6EE`）。
#[inline]
pub fn focus_solid_canvas_color(is_dark: bool) -> Color32 {
    if is_dark {
        Color32::from_rgb(0x04, 0x0D, 0x22)
    } else {
        Color32::from_rgb(0xFA, 0xF6, 0xEE)
    }
}

pub fn active(tp: &ThemePalette) -> bool {
    tp.id == ThemeId::IonTide
        && !tp.use_chamfer
        && !theme::is_low_power_lite_mode()
        && theme::active_surface_style_override().is_none()
}

#[cfg(test)]
mod ion_04_tests {
    use super::{
        backdrop_opacity_for_mode, focus_solid_canvas_color, is_focus_solid_canvas,
        panel_surface_alpha_for_mode, IonWindowMode,
    };
    use egui::Color32;

    #[test]
    fn ion_04_modes_roundtrip_and_focus_toggle() {
        assert_eq!(IonWindowMode::default(), IonWindowMode::Together);
        assert_eq!(IonWindowMode::Home.label(), "回家");
        assert_eq!(IonWindowMode::Together.label(), "陪伴");
        assert_eq!(IonWindowMode::Focus.label(), "专注");
        assert_eq!(IonWindowMode::Home.cycle_next(), IonWindowMode::Together);
        assert_eq!(IonWindowMode::Together.cycle_next(), IonWindowMode::Focus);
        assert_eq!(IonWindowMode::Focus.cycle_next(), IonWindowMode::Home);
        assert_eq!(IonWindowMode::from_str(IonWindowMode::Home.as_str()), Some(IonWindowMode::Home));
        assert_eq!(IonWindowMode::from_str(IonWindowMode::Together.as_str()), Some(IonWindowMode::Together));
        assert_eq!(IonWindowMode::from_str(IonWindowMode::Focus.as_str()), Some(IonWindowMode::Focus));
        assert_eq!(IonWindowMode::from_str("unknown"), None);
        assert_eq!(IonWindowMode::Together.toggle_together_focus(), IonWindowMode::Focus);
        assert_eq!(IonWindowMode::Focus.toggle_together_focus(), IonWindowMode::Together);
        let encoded = serde_json::to_string(&IonWindowMode::Focus).unwrap();
        assert_eq!(serde_json::from_str::<IonWindowMode>(&encoded).unwrap(), IonWindowMode::Focus);
    }

    #[test]
    fn ion_04_rendering_contract_helpers_match_spec() {
        assert!(!is_focus_solid_canvas(IonWindowMode::Home));
        assert!(!is_focus_solid_canvas(IonWindowMode::Together));
        assert!(is_focus_solid_canvas(IonWindowMode::Focus));

        assert!((backdrop_opacity_for_mode(IonWindowMode::Home) - 1.0).abs() < 1e-6);
        assert!((backdrop_opacity_for_mode(IonWindowMode::Together) - 0.72).abs() < 1e-6);
        assert!((backdrop_opacity_for_mode(IonWindowMode::Focus) - 0.0).abs() < 1e-6);

        assert!((super::backdrop_opacity_for_state(IonWindowMode::Home, false, false) - 0.95).abs() < 1e-6);
        assert!((super::backdrop_opacity_for_state(IonWindowMode::Together, true, false) - 0.31).abs() < 1e-6);
        assert!((super::backdrop_opacity_for_state(IonWindowMode::Together, true, true) - 0.25).abs() < 1e-6);
        assert!((super::backdrop_opacity_for_state(IonWindowMode::Together, false, false) - 0.58).abs() < 1e-6);
        assert!((super::backdrop_opacity_for_state(IonWindowMode::Focus, true, false) - 0.0).abs() < 1e-6);

        assert_eq!(panel_surface_alpha_for_mode(IonWindowMode::Home, true), 198);
        assert_eq!(panel_surface_alpha_for_mode(IonWindowMode::Home, false), 224);
        assert_eq!(panel_surface_alpha_for_mode(IonWindowMode::Together, true), 222);
        assert_eq!(panel_surface_alpha_for_mode(IonWindowMode::Together, false), 240);
        assert_eq!(panel_surface_alpha_for_mode(IonWindowMode::Focus, true), 255);
        assert_eq!(panel_surface_alpha_for_mode(IonWindowMode::Focus, false), 255);

        assert_eq!(focus_solid_canvas_color(true), Color32::from_rgb(0x04, 0x0D, 0x22));
        assert_eq!(focus_solid_canvas_color(false), Color32::from_rgb(0xFA, 0xF6, 0xEE));
    }
}

/// Place a foreground line on a high-contrast rounded key. Reflect the accent
/// at the top edge without revealing the background through the text.
pub fn key(p: &Painter, rect: Rect, color: Color32, hover: f32, pressed: bool) -> Color32 {
    let tp = active_palette();
    let fill = palette::mix_color(color, tp.text_primary, 0.09 + 0.13 * hover, 255);
    let inset = if pressed && active_motion_mode() == MotionMode::Full {
        1.0
    } else {
        0.0
    };
    let r = rect.shrink(inset);
    let radius = (r.height() * 0.46).min(16.);
    let cr = CornerRadius::same(radius.round() as u8);
    p.rect_filled(
        r.translate(vec2(0., 1.4)).expand(1.0 + 0.6 * hover),
        cr,
        palette::with_alpha(color, (22. + hover * 22.) as u8),
    );
    p.rect_filled(r, cr, fill);
    p.rect_stroke(
        r,
        cr,
        Stroke::new(0.85_f32, palette::with_alpha(tp.text_primary, 105)),
        StrokeKind::Inside,
    );
    theme::contrast_on(fill)
}

fn ray(p: &Painter, q: Pos2, size: f32, ink: Color32) {
    for s in [1., -1.] {
        p.add(Shape::convex_polygon(
            vec![
                q + vec2(0., size * s),
                q + vec2(size * 0.15, 0.),
                q + vec2(-size * 0.15, 0.),
            ],
            ink,
            Stroke::NONE,
        ));
        p.add(Shape::convex_polygon(
            vec![
                q + vec2(size * 0.7 * s, 0.),
                q + vec2(0., size * 0.18),
                q + vec2(0., -size * 0.18),
            ],
            ink,
            Stroke::NONE,
        ));
    }
}

/// Elliptical radial wash. A single triangle fan keeps the falloff smooth
/// even over HDR desktops and avoids stacking translucent disks.
fn soft_spot(p: &Painter, center: Pos2, radii: egui::Vec2, tint: Color32) {
    let mut fan = egui::epaint::Mesh::default();
    fan.colored_vertex(center, tint);
    for j in 0..=56u32 {
        let a = TAU * (j as f32 / 56.);
        fan.colored_vertex(
            center + radii * vec2(a.cos(), a.sin()),
            Color32::TRANSPARENT,
        );
        if j > 0 {
            fan.add_triangle(0, j, j + 1);
        }
    }
    p.add(Shape::mesh(fan));
}

/// Keep the stage artwork local to its own viewport, and let the light
/// from that stage fade out across the conversation instead.
pub fn tide_light(p: &Painter, rect: Rect, tp: &ThemePalette, opacity: f32) {
    let p = p.with_clip_rect(rect);
    let size = rect.size();
    for (x, y, w, h, c, k) in [
        (0.67, 0.20, 0.55, 0.67, tp.accent_secondary, 0.46),
        (0.42, 0.97, 0.41, 0.35, tp.accent_primary, 0.22),
        (0.09, -0.05, 0.34, 0.52, tp.accent_secondary, 0.24),
    ] {
        soft_spot(
            &p,
            rect.min + vec2(x, y) * size,
            vec2(w, h) * size,
            palette::mix_color(tp.bg_void, c, k * opacity.clamp(0., 1.), 245),
        );
    }
}

/// One moon, a fine inclined orbit and the six intervals of the opening theme.
/// The lit limb is a single non-overlapping strip with a one-pixel feather.
#[allow(dead_code)]
pub fn moon(p: &Painter, center: Pos2, r: f32, progress: f32, tp: &ThemePalette) {
    if !r.is_finite() || r < 6.0 {
        return;
    }
    let xy = |x: f32, y: f32| center + vec2(0.91 * x + 0.4146 * y, -0.4146 * x + 0.91 * y) * r;
    let orbit = |t: f32| xy(2.45 * t.cos(), 0.50 * t.sin());
    let arc = |from: f32, to: f32, ink: Color32| {
        let path = (0..=56)
            .map(|i| orbit(from + (to - from) * i as f32 / 56.))
            .collect();
        p.add(Shape::line(path, Stroke::new(0.85_f32, ink)));
    };
    soft_spot(
        p,
        center,
        vec2(2.25, 1.85) * r,
        palette::mix_color(tp.bg_void, tp.accent_secondary, 0.47, 245),
    );
    arc(
        PI,
        TAU,
        palette::mix_color(tp.surface_2, tp.accent_secondary, 0.68, 154),
    );
    p.circle_filled(
        center,
        r,
        palette::mix_color(tp.surface_0, tp.accent_secondary, 0.09, 255),
    );
    soft_spot(
        p,
        xy(-0.45, 0.30),
        vec2(1.12, 1.04) * r,
        palette::mix_color(tp.surface_1, tp.accent_secondary, 0.39, 220),
    );
    let mut mesh = egui::epaint::Mesh::default();
    let feather = 0.97 / (r * p.pixels_per_point()).max(1.);
    for j in 0..=56u32 {
        let t = j as f32 / 56.;
        let x = -(t * PI).sin();
        let y = (t * PI).cos();
        let terminator = x * (0.66 - 0.12 * (t * PI).sin());
        let silver = palette::mix_color(
            tp.accent_secondary,
            tp.text_primary,
            0.37 + 0.62 * (t * PI).sin(),
            255,
        );
        mesh.colored_vertex(xy(x - feather, y), Color32::TRANSPARENT);
        mesh.colored_vertex(xy(x, y), silver);
        mesh.colored_vertex(
            xy(terminator, y),
            palette::mix_color(tp.accent_secondary, tp.accent_highlight, 1. - t, 250),
        );
        mesh.colored_vertex(xy(terminator + feather, y), Color32::TRANSPARENT);
        if j > 0 {
            for k in 0..3 {
                let n = (j - 1) * 4 + k;
                mesh.add_triangle(n, n + 1, n + 4);
                mesh.add_triangle(n + 4, n + 1, n + 5);
            }
        }
    }
    p.add(Shape::mesh(mesh));
    arc(
        0.,
        PI,
        palette::mix_color(tp.surface_2, tp.accent_highlight, 0.71, 174),
    );
    let moving = orbit(2.72 - progress * 2.37);
    soft_spot(
        p,
        moving,
        vec2(11., 11.),
        palette::mix_color(tp.accent_primary, tp.surface_3, 0.34, 167),
    );
    ray(p, moving, 6., tp.text_primary);
    ray(p, xy(0.19, -0.22), 6.6, tp.accent_highlight);
    ray(p, xy(0.47, -0.47), 2.6, tp.accent_warm);
    ray(p, xy(-1.61, -0.72), 3.1, tp.accent_highlight);
    for j in 0..19 {
        let theta = j as f32 * 2.4;
        let q = xy(
            (1.43 + (j % 5) as f32 * 0.21) * theta.cos(),
            1.28 * theta.sin(),
        );
        p.circle_filled(
            q,
            if j % 5 == 0 { 0.99 } else { 0.55 },
            palette::mix_color(tp.bg_deep, tp.accent_secondary, 0.77, 210),
        );
    }
}

/// Four faceted wings, drawn in the local ink of the active surface.
/// Only a reveal or a focus change folds the wings. There is no idle loop.
fn butterfly(p: &Painter, at: Pos2, span: f32, open: f32, tp: &ThemePalette) {
    let mut mesh = egui::epaint::Mesh::default();
    for sign in [-1., 1.] {
        let wing = |x: f32, y: f32| {
            let dx = (0.68 + open * 0.32) * x * sign;
            at + vec2(dx * 0.951 + y * 0.309, y * 0.951 - dx * 0.309) * span
        };
        for points in [
            [
                (0.01, 0.06),
                (0.24, -0.52),
                (0.96, -0.92),
                (0.87, -0.26),
                (0.52, 0.045),
            ],
            [
                (0.01, 0.06),
                (0.49, 0.08),
                (0.7, 0.34),
                (0.32, 0.73),
                (0.16, 0.39),
            ],
        ] {
            let n = mesh.vertices.len() as u32;
            let inks = [
                tp.text_primary,
                tp.accent_secondary,
                tp.accent_highlight,
                palette::mix_color(tp.surface_1, tp.accent_secondary, 0.53, 220),
                tp.accent_secondary,
            ];
            for ((x, y), ink) in points.into_iter().zip(inks) {
                mesh.colored_vertex(wing(x, y), ink);
            }
            for i in 1..4 {
                mesh.add_triangle(n, n + i, n + i + 1);
            }
        }
        let vein = palette::with_alpha(tp.text_primary, 152);
        p.line_segment(
            [wing(0., 0.), wing(0.24, -0.49)],
            Stroke::new(0.88_f32, vein),
        );
        p.line_segment(
            [wing(0., 0.), wing(0.21, -0.65)],
            Stroke::new(0.74_f32, vein),
        );
    }
    p.add(Shape::mesh(mesh));
    p.circle_filled(at, span * 0.07, tp.text_primary);
}

fn focus(ui: &mut Ui, r: Rect, id: &'static str, title: &str) -> (egui::Response, f32) {
    let response = ui
        .interact(r, ui.id().with(id), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, title));
    let hovered = response.hovered() || response.has_focus();
    let t = crate::ui_motion::animate_bool(ui.ctx(), response.id.with("rim"), hovered, 0.145);
    (response, t)
}

/// Only measured values are rendered. The progress line saturates at the
/// edge, while the text can still show pressure above 100 percent.
fn measured_pct(value: Option<f32>) -> Option<f32> {
    value.filter(|v| v.is_finite() && *v >= 0.)
}

fn draw_reading(p: &Painter, origin: Pos2, width: f32, tp: &ThemePalette,
                label: &str, reading: Option<f32>, tint: Color32) {
    if width < 80. { return; }
    let value = measured_pct(reading);
    let text = value.map(|v| format!("{v:.0}%")).unwrap_or_else(|| "—".into());
    p.text(origin, Align2::LEFT_CENTER, label, FontId::proportional(11.8), tp.text_secondary);
    p.text(origin + vec2(width, 0.), Align2::RIGHT_CENTER, text, FontId::monospace(12.), tp.text_primary);
    let start = origin + vec2(0., 12.);
    p.line_segment([start, start + vec2(width, 0.)], Stroke::new(2.0_f32, palette::with_alpha(tp.hairline, 160)));
    if let Some(v) = value {
        let end = start + vec2(width * (v * 0.01).clamp(0., 1.), 0.);
        if v > 0. { p.line_segment([start, end], Stroke::new(2.0_f32, tint)); }
        p.circle_filled(end, 2.4, tint);
    }
}

#[cfg(test)]
#[test]
fn ion_percentages_keep_unknown_zero_and_overflow_distinct() {
    assert_eq!(measured_pct(None), None);
    assert_eq!(measured_pct(Some(f32::NAN)), None);
    assert_eq!(measured_pct(Some(-1.)), None);
    assert_eq!(measured_pct(Some(0.)), Some(0.));
    assert_eq!(measured_pct(Some(118.)), Some(118.));
}

/// The orbit is the music signature. Diagnostics are a separate, labelled target.
/// Keep artist, horizon and primary text on independent layers.
pub fn stage_deck(
    ui: &mut Ui,
    p: &Painter,
    bounds: Rect,
    tp: &ThemePalette,
    ctx: &crate::live2d::StageTelemetryContext<'_>,
) -> (Option<crate::live2d::StageDeckAction>, bool) {
    use crate::live2d::{StageDeckAction as Action, StageDeckTabTarget as Tab};
    let w = bounds.width().min(428.);
    let left = bounds.left() + 5.;
    let h = bounds.height();
    let small = h < 405.;
    let unit = if small { 0.84 } else { 1. };
    let y = bounds.top() + ((h - 369.) * 0.25).clamp(1., 77.);
    let at = |x: f32, dy: f32| pos2(left + x, y + dy * unit);
    let enter = rise(ui);
    let bold = theme::bold_family_for(ui.ctx());
    let signature = Rect::from_min_size(at(0., -2.), vec2(111., 26.));
    crate::ui_kit::paint_ion_signature(ui, signature, "ion_stage_deck");
    p.text(
        at(128., 12.),
        Align2::LEFT_CENTER,
        "A G E N T S O U L   /   I O N",
        FontId::monospace(11.6),
        tp.accent_highlight,
    );
    let title_size = (w * 0.14).min(54.) * unit;
    let title_at = at(0., 66. + 5. * (1. - enter));
    let title = p.text(
        title_at,
        Align2::LEFT_CENTER,
        "月蝶星潮",
        FontId::new(title_size, bold.clone()),
        tp.text_primary,
    );
    let subtitle = if ctx.active_session_title.is_some() {
        "接着上一次对话，往前走。"
    } else {
        "让 AI 记得下一步。"
    };
    p.text(
        at(3., 113.),
        Align2::LEFT_CENTER,
        subtitle,
        FontId::proportional(15.),
        tp.text_secondary,
    );

    let action_rect = Rect::from_min_size(at(0., 147.), vec2(146., 43. * unit));
    let label = if ctx.active_session_title.is_some() {
        "继续对话"
    } else {
        "开始对话"
    };
    let (talk, t) = focus(ui, action_rect, "ion_stage_chat", label);
    let ink = key(
        p,
        action_rect,
        tp.accent_primary,
        t,
        talk.is_pointer_button_down_on(),
    );
    p.text(
        action_rect.left_center() + vec2(19., 0.),
        Align2::LEFT_CENTER,
        label,
        FontId::new(15., bold.clone()),
        ink,
    );
    paint_icon(
        p,
        action_rect.right_center() - vec2(23., 0.),
        16.,
        IconKind::ChevronRight,
        ink,
        0.,
    );
    if talk.has_focus() {
        p.rect_stroke(
            action_rect.expand(3.),
            CornerRadius::same(18),
            Stroke::new(1.5_f32, tp.text_primary),
            StrokeKind::Outside,
        );
    }
    let travel = if active_motion_mode() == MotionMode::Full {
        enter + t * 0.08
    } else {
        1.
    };
    let mark = pos2(title.right() + 35., title.center().y - 16.) + vec2(-9., 12.) * (1. - travel);
    soft_spot(
        p,
        mark,
        vec2(39., 35.),
        palette::mix_color(tp.surface_1, tp.accent_secondary, 0.41, 181),
    );
    butterfly(p, mark, 21. * unit, travel, tp);
    ray(p, mark + vec2(22., -19.), 4., tp.accent_highlight);
    ray(p, mark + vec2(25., 4.), 2.5, tp.accent_warm);
    let core = Rect::from_min_size(at(160., 147.), vec2((w - 160.).clamp(1., 165.), 43. * unit));
    let (diag, d) = focus(ui, core, "ion_stage_core", "查看内核诊断");
    let col = if ctx.core_online {
        tp.semantic_ok
    } else {
        tp.semantic_warn
    };
    let status = match (ctx.core_online, ctx.latency_ms) {
        (true, Some(ms)) => format!("在线  ·  {ms} ms"),
        (true, None) => "本机在线".into(),
        _ => "本机离线".into(),
    };
    p.rect_filled(
        core,
        CornerRadius::same(16),
        palette::mix_color(tp.bg_void, col, 0.045 + 0.08 * d, 193),
    );
    p.rect_stroke(
        core,
        CornerRadius::same(16),
        Stroke::new(0.9_f32, palette::with_alpha(col, (69. + 142. * d) as u8)),
        StrokeKind::Inside,
    );
    p.circle_filled(core.left_center() + vec2(16., 0.), 3.3, col);
    p.text(
        core.left_center() + vec2(27., 0.),
        Align2::LEFT_CENTER,
        status,
        FontId::proportional(12.),
        tp.text_primary,
    );
    let recall = Rect::from_min_size(at(0., 216.), vec2(w, if small { 94. } else { 108. }));
    let (echo, e) = focus(ui, recall, "ion_stage_echo", "打开 ECHO 记忆中枢");
    let mut style = SdfSurfaceStyle::from_theme(
        tp,
        Some(20.),
        Some(tp.bg_glass_strong),
        Some(tp.accent_secondary),
        None,
        true,
        None,
    );
    style.border_color = palette::with_alpha(tp.accent_primary, (76. + 126. * e) as u8);
    style.border_color_alt = palette::with_alpha(tp.accent_secondary, 110);
    style.shadow_blur = 10.;
    if active(tp) {
        style = style.with_outer_l1_glass(tp);
    }
    soul_gfx::paint_sdf_surface(p, recall, &style);
    let anchor = recall.left_top() + vec2(20., 21.);
    paint_icon(
        p,
        anchor + vec2(5., 1.),
        15.,
        IconKind::SearchEcho,
        tp.accent_primary,
        0.,
    );
    p.text(
        anchor + vec2(23., 0.),
        Align2::LEFT_CENTER,
        "ECHO  ·  记忆中枢",
        FontId::new(13., bold),
        tp.accent_highlight,
    );
    paint_icon(
        p,
        recall.right_top() + vec2(-22., 22.),
        14.,
        IconKind::ChevronRight,
        tp.accent_secondary,
        0.,
    );
    let caption = ctx
        .latest_note_preview
        .or(ctx.hmm_top_title)
        .filter(|q| !q.trim().is_empty())
        .map(|q| {
            q.lines()
                .next()
                .unwrap_or_default()
                .chars()
                .take(60)
                .collect::<String>()
        })
        .unwrap_or_else(|| "输入一句话，找回当时的原文。".into());
    let max = ((w - 44.) / 13.5) as usize;
    let snippet = if caption.chars().count() > max {
        format!(
            "{}…",
            caption
                .chars()
                .take(max.saturating_sub(1))
                .collect::<String>()
        )
    } else {
        caption
    };
    let cp = p.with_clip_rect(recall.shrink(3.));
    cp.text(
        anchor + vec2(0., if small { 25. } else { 30. }),
        Align2::LEFT_CENTER,
        snippet,
        FontId::proportional(13.5),
        tp.text_primary,
    );
    let details = if ctx.memory_entries > 0 {
        format!(
            "{} 段会话   ·   {} 条墨录",
            ctx.session_count, ctx.memory_entries
        )
    } else if ctx.session_count > 0 {
        format!("{} 段会话   ·   检索原文", ctx.session_count)
    } else {
        "搜索记忆   /   核对出处".into()
    };
    cp.text(
        recall.left_bottom() + vec2(20., -20.),
        Align2::LEFT_CENTER,
        details,
        FontId::proportional(11.7),
        tp.text_secondary,
    );
    // The two readings sit outside the memory card, never over the portrait.
    // No animation loop or extra network polling on the welcome surface.
    let data_y = recall.bottom() + 25.;
    if data_y + 16. < bounds.bottom() && w >= 250. {
        let slot = (w - 36.) * 0.5;
        let level = match measured_pct(ctx.watermark_pct) {
            Some(v) if v >= 100. => tp.semantic_err,
            Some(v) if v >= 85. => tp.semantic_warn,
            _ => tp.accent_primary,
        };
        draw_reading(p, pos2(left + 5., data_y), slot, tp, "上下文", ctx.watermark_pct, level);
        draw_reading(p, pos2(left + w - 5. - slot, data_y), slot, tp, "缓存命中", ctx.cache_hit_pct, tp.accent_secondary);
    }
    if echo.has_focus() || diag.has_focus() {
        let selected = if echo.has_focus() { recall } else { core };
        p.rect_stroke(selected.expand(2.), CornerRadius::same(18),
            Stroke::new(1.5_f32, tp.text_primary), StrokeKind::Outside);
    }
    let action = if talk.clicked() {
        Some(Action::GoTab(Tab::Chat))
    } else if diag.on_hover_text("查看本机状态与内核诊断").clicked() {
        Some(Action::OpenKernelDiag)
    } else if echo.clicked() {
        Some(Action::GoTab(Tab::Echo))
    } else {
        None
    };
    (action, action.is_some())
}

fn rise(ui: &Ui) -> f32 {
    let mode = active_motion_mode();
    if mode == MotionMode::Off {
        return 1.0;
    }
    let dur = if mode == MotionMode::Reduced {
        crate::ui_motion::REDUCED_FADE_SEC
    } else {
        crate::ui_motion::ION_CONCURRENT_CAP_SEC
    };
    let now_wall = std::time::Instant::now();
    let now_input = ui.input(|i| i.time);
    let id = ui.make_persistent_id("ion_first_arrival");
    let (start_wall, start_input) = ui.data_mut(|d| {
        *d.get_temp_mut_or_insert_with::<(std::time::Instant, f64)>(id, || (now_wall, now_input))
    });
    let wall_elapsed = now_wall.saturating_duration_since(start_wall).as_secs_f32();
    let input_elapsed = if now_input.is_finite() && start_input.is_finite() {
        (now_input - start_input).max(0.0) as f32
    } else {
        0.0
    };
    let elapsed = wall_elapsed.max(input_elapsed);
    if elapsed >= dur {
        return 1.0;
    }
    crate::frame_scheduler::request_repaint_after_if_visible(
        ui.ctx(),
        crate::frame_scheduler::TARGET_FRAME_PERIOD,
    );
    let linear = (elapsed / dur).clamp(0.0, 1.0);
    if mode == MotionMode::Reduced {
        linear
    } else {
        crate::ui_motion::cubic_ion_ease(linear)
    }
}

/// 4.5.1 ION v2.0 首页轻圆角建议胶囊（高 36px，r=20，无重阴影、无投影裁切，彻底取代 118px 重卡片）。
fn suggestion_pill(
    ui: &mut Ui,
    entry: (IconKind, &str, &str, &str, Color32),
    n: usize,
) -> bool {
    let (kind, title, detail, prompt, ink) = entry;
    let tp = active_palette();
    let scale = theme::font_scale();
    let label_font = FontId::proportional(theme::scaled_px(13.0));
    let galley = ui
        .painter()
        .layout_no_wrap(title.to_owned(), label_font, tp.text_primary);
    let pill_h = (36.0 * scale.clamp(0.95, 1.18)).round();
    let pill_w = (galley.size().x + 44.0).clamp(112.0, 240.0).ceil();
    let (hit, resp) = ui.allocate_exact_size(vec2(pill_w, pill_h), Sense::click());
    let focused = resp.hovered() || resp.has_focus();
    let pressed = resp.is_pointer_button_down_on();
    let hover =
        crate::ui_motion::animate_bool(ui.ctx(), resp.id.with("ion_pill_focus"), focused, 0.12);
    let rect = if pressed && active_motion_mode() == MotionMode::Full {
        hit.shrink2(vec2(hit.width() * 0.009, hit.height() * 0.009))
    } else {
        hit
    };
    let p = ui.painter();
    let base_fill = if tp.is_light {
        palette::mix_color(tp.surface_1, ink, 0.04 + 0.08 * hover, 228)
    } else {
        palette::mix_color(
            Color32::from_rgba_unmultiplied(10, 24, 45, 168),
            ink,
            0.05 + 0.12 * hover,
            (168.0 + 48.0 * hover) as u8,
        )
    };
    let border_col = if tp.is_light {
        palette::mix_color(tp.hairline, ink, 0.25 + 0.45 * hover, (115.0 + 95.0 * hover) as u8)
    } else {
        palette::mix_color(
            Color32::from_rgba_unmultiplied(159, 189, 236, 56),
            ink,
            0.22 + 0.52 * hover,
            (60.0 + 118.0 * hover) as u8,
        )
    };
    let radius = CornerRadius::same((pill_h * 0.5).round().min(20.0) as u8);
    p.rect_filled(rect, radius, base_fill);
    p.rect_stroke(rect, radius, Stroke::new(1.0_f32, border_col), StrokeKind::Inside);
    paint_icon(
        p,
        pos2(rect.left() + 18.0, rect.center().y),
        14.0,
        kind,
        palette::mix_color(ink, tp.text_primary, 0.20 * hover, 255),
        0.0,
    );
    p.galley(
        pos2(
            rect.left() + 31.0,
            rect.center().y - galley.size().y * 0.5 - 0.5,
        ),
        galley,
        tp.text_primary,
    );
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            true,
            format!("{} {}", n + 1, title),
        )
    });
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(format!("{detail} · {prompt}"))
        .clicked()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WelcomeAction {
    Recall,
    Diagnostics,
    Plan,
}
const WELCOME_ACTIONS: [WelcomeAction; 3] = [
    WelcomeAction::Recall,
    WelcomeAction::Diagnostics,
    WelcomeAction::Plan,
];

/// ION v2.0 首页左安全区诗意问候 + 3 枚轻圆角建议丸（右侧完整让出 58% 主角/海景画布）。
pub fn welcome(
    ui: &mut Ui,
    max_w: f32,
    max_h: f32,
    sessions: Option<u64>,
) -> Option<WelcomeAction> {
    let tp = active_palette();
    let w = ui.available_width().min(max_w).min(640.0).max(1.0);
    let scale = theme::font_scale();
    let shallow = max_h < 340.0 * scale.max(1.0);
    let intro = rise(ui);
    let top_gap = if shallow {
        16.0
    } else {
        (max_h * 0.14).clamp(28.0, 96.0)
    };
    ui.add_space(top_gap);

    let header_h = if shallow { 92.0 } else if w < 322.0 { 136.0 } else { 118.0 };
    let (hero, _) = ui.allocate_exact_size(vec2(w, header_h), Sense::hover());
    let p = ui.painter().with_clip_rect(hero.expand(4.0));
    let x = hero.left() + 4.0;
    let y = hero.top() + (1.0 - intro) * 6.0;

    p.text(
        pos2(x, y + 6.0),
        Align2::LEFT_CENTER,
        "I O N   /   A G E N T S O U L",
        FontId::monospace(theme::scaled_px(12.0)),
        palette::with_alpha(tp.accent_primary, 210),
    );
    let greet_px = ((w * 0.068).clamp(28.0, 40.0) * scale.min(1.12)).min(((w - 8.) / 8.2).max(1.));
    if w > 292.0 {
        let start = pos2(x + 222., y + 6.);
        let end = pos2(hero.right() - 9., y + 6.);
        let arrived = if active_motion_mode() == MotionMode::Full { intro } else { 1. };
        let head = start + (end - start) * arrived;
        p.line_segment([start, head], Stroke::new(0.9_f32, palette::with_alpha(tp.accent_secondary, 128)));
        ray(&p, head, 3.2, tp.accent_primary);
    }
    p.text(
        pos2(x, y + if shallow { 42.0 } else { 54.0 }),
        Align2::LEFT_CENTER,
        "想从哪里接着聊？",
        FontId::new(greet_px, theme::serif_family_for(ui.ctx())),
        tp.text_primary,
    );
    let note = match sessions {
        Some(0) => "开启一段新对话，或从一条记忆出发。".to_owned(),
        Some(n) => format!("{n} 段会话  ·  沿着原话，接回上一次的思路。"),
        None => "正在连接本机服务…".to_owned(),
    };
    let galley = p.layout(
        note,
        FontId::proportional(theme::scaled_px(13.0)),
        tp.text_secondary,
        (w - 8.0).max(1.0),
    );
    p.galley(
        pos2(x, y + if shallow { 68.0 } else { 88.0 }),
        galley,
        tp.text_secondary,
    );

    ui.add_space(if shallow { 10.0 } else { 16.0 });

    let entries = [
        (
            IconKind::SearchEcho,
            "找回记忆",
            "核对原话和来源",
            "打开 ECHO 记忆观测台",
            tp.accent_primary,
        ),
        (
            IconKind::VitalPulse,
            "检查状态",
            "查看连接与记忆",
            "查看本机连接、宿主和内核状态",
            tp.accent_secondary,
        ),
        (
            IconKind::InkLedger,
            "今日待办",
            "起草今日计划",
            "填入问题，可以修改后再发送",
            tp.accent_warm,
        ),
    ];
    let mut chosen = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(10.0, 8.0);
        for (i, item) in entries.into_iter().enumerate() {
            if suggestion_pill(ui, item, i) {
                chosen = Some(WELCOME_ACTIONS[i]);
            }
        }
    });
    ui.add_space(if shallow { 8.0 } else { 14.0 });
    chosen
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn narrow_and_wide_stage_scenery_are_separate_from_the_actor() {
        let wide = include_bytes!("../assets/v22/themes/agentsoul-ion/stage-sea-wide.webp");
        let tall = include_bytes!("../assets/v22/themes/agentsoul-ion/stage-sea-portrait.webp");
        let avatar = include_bytes!("../assets/v22/themes/agentsoul-ion/stage-mascot.webp");
        for (raw, landscape) in [(wide.as_slice(), true), (tall.as_slice(), false)] {
            let pic = image::load_from_memory(raw).expect("embedded stage image");
            assert_eq!(pic.width() > pic.height(), landscape);
            assert!(pic.width().min(pic.height()) >= 680);
            assert_ne!(raw, avatar.as_slice());
        }
        let cutout = image::load_from_memory(avatar).expect("stage actor");
        assert!(cutout.color().has_alpha());
    }

    #[test]
    fn stage_controls_and_welcome_hit_areas_stay_on_their_surface() {
        let ctx = egui::Context::default();
        let tp = ThemeId::IonTide.palette();
        let telem = crate::live2d::StageTelemetryContext::default();
        for (w, h) in [(310., 312.), (381., 404.), (510., 532.)] {
            let screen = Rect::from_min_size(pos2(0., 0.), vec2(w + 40., h + 60.));
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let p = ui.painter().clone();
                        let bounds = Rect::from_min_size(pos2(12., 20.), vec2(w, h));
                        let (action, consumed) = stage_deck(ui, &p, bounds, &tp, &telem);
                        assert!(!consumed && action.is_none());
                    });
                },
            );
        }
    }
}
