use crate::models::{HarnessesResponse, HealthResponse, StatusLayer, StatusResponse};
use crate::theme::palette;
use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, FontId, Painter, Pos2, Rect, Sense, Shape, Stroke,
    StrokeKind, TextureHandle, Ui, Vec2,
};
use std::f32::consts::{PI, TAU};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GalaxyDimension {
    Echo,
    Vital,
    Capability,
    Archive,
    Ops,
    Events,
}

impl GalaxyDimension {
    pub const ALL: [Self; 6] = [
        Self::Echo,
        Self::Vital,
        Self::Capability,
        Self::Archive,
        Self::Ops,
        Self::Events,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::Echo => "echo",
            Self::Vital => "vital",
            Self::Capability => "capability",
            Self::Archive => "archive",
            Self::Ops => "ops",
            Self::Events => "events",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Echo => "ECHO · 记忆",
            Self::Vital => "Vital · 体征",
            Self::Capability => "Capability · 能力",
            Self::Archive => "Archive · 档案",
            Self::Ops => "Ops · 运维",
            Self::Events => "Events · 事件",
        }
    }

    pub fn short_zh(self) -> &'static str {
        match self {
            Self::Echo => "Ⅰ ECHO",
            Self::Vital => "Ⅱ VITAL",
            Self::Capability => "Ⅲ 能力",
            Self::Archive => "Ⅳ 档案",
            Self::Ops => "Ⅴ 运维",
            Self::Events => "Ⅵ 事件",
        }
    }

    pub fn base_color(self) -> Color32 {
        match self {
            Self::Echo => palette::ICE_BLUE,
            Self::Vital => palette::NEON_CYAN,
            Self::Capability => palette::VIOLET,
            Self::Archive => Color32::from_rgb(0x93, 0xC5, 0xFD),
            Self::Ops => Color32::from_rgb(0x34, 0xD3, 0x99),
            Self::Events => Color32::from_rgb(0xC0, 0x84, 0xFC),
        }
    }
}

pub struct GalaxyTelemetry<'a> {
    pub online: bool,
    pub latency_ms: Option<u64>,
    pub health: Option<&'a HealthResponse>,
    pub status: Option<&'a StatusResponse>,
    pub harnesses: Option<&'a HarnessesResponse>,
    pub nebula_bg: Option<&'a TextureHandle>,
    pub focused_dim: Option<GalaxyDimension>,
    pub camera_zoom: f32,
    pub ledger_total: Option<u64>,
    pub hmm_top_title: Option<&'a str>,
}

#[derive(Debug, Clone, Copy)]
struct OrbitSpec {
    radius_factor: f32,
    pitch_ratio: f32,
    tilt_rad: f32,
    base_angle: f32,
    comet_speed: f32,
    ring_tilt: f32,
}

const ORBIT_SPECS: [OrbitSpec; 6] = [
    OrbitSpec {
        radius_factor: 0.215,
        pitch_ratio: 0.44,
        tilt_rad: -0.21,
        base_angle: 0.35,
        comet_speed: 0.42,
        ring_tilt: -0.36,
    },
    OrbitSpec {
        radius_factor: 0.262,
        pitch_ratio: 0.48,
        tilt_rad: -0.09,
        base_angle: 0.35 + TAU / 6.0,
        comet_speed: -0.36,
        ring_tilt: 0.28,
    },
    OrbitSpec {
        radius_factor: 0.308,
        pitch_ratio: 0.43,
        tilt_rad: 0.04,
        base_angle: 0.35 + 2.0 * TAU / 6.0,
        comet_speed: 0.31,
        ring_tilt: -0.24,
    },
    OrbitSpec {
        radius_factor: 0.352,
        pitch_ratio: 0.49,
        tilt_rad: 0.14,
        base_angle: 0.35 + 3.0 * TAU / 6.0,
        comet_speed: -0.28,
        ring_tilt: 0.32,
    },
    OrbitSpec {
        radius_factor: 0.396,
        pitch_ratio: 0.42,
        tilt_rad: 0.22,
        base_angle: 0.35 + 4.0 * TAU / 6.0,
        comet_speed: 0.25,
        ring_tilt: -0.30,
    },
    OrbitSpec {
        radius_factor: 0.440,
        pitch_ratio: 0.47,
        tilt_rad: -0.14,
        base_angle: 0.35 + 5.0 * TAU / 6.0,
        comet_speed: -0.22,
        ring_tilt: 0.25,
    },
];

#[derive(Debug, Clone, Copy)]
struct ProjectedPoint {
    pos: Pos2,
    z_depth: f32,
    persp: f32,
}

#[derive(Debug, Clone)]
struct SatelliteRenderItem {
    idx: usize,
    dim: GalaxyDimension,
    spec: OrbitSpec,
    rx: f32,
    angle: f32,
    proj: ProjectedPoint,
    color: Color32,
    health_ratio: f32,
    level_tag: &'static str,
    is_focused: bool,
    is_dimmed: bool,
    is_hovered: bool,
    sat_radius: f32,
}

#[derive(Debug, Clone)]
struct LabelLayout {
    idx: usize,
    rect: Rect,
}

/// 渲染 60fps 旗舰级 3D 墨曜极光深空星系舞台；点击星球或标签返回目标维度。
pub fn render_galaxy_stage(
    ui: &mut Ui,
    elapsed: f32,
    smooth_sessions: f32,
    telemetry: &GalaxyTelemetry<'_>,
) -> Option<GalaxyDimension> {
    let avail = ui.available_rect_before_wrap();
    let (rect, response) = ui.allocate_exact_size(avail.size(), Sense::click());
    let painter = ui.painter_at(rect);

    let zoom = telemetry.camera_zoom.clamp(0.0, 1.0);
    let has_focus = telemetry.focused_dim.is_some();
    let focus_shift_x = if has_focus {
        -rect.width() * 0.145 * zoom
    } else {
        0.0
    };
    let cam_scale = 1.0 + if has_focus { 0.11 * zoom } else { 0.0 };

    let center = pos2(
        rect.center().x + focus_shift_x,
        rect.center().y - 4.0,
    );
    let min_side = rect.width().min(rect.height()).max(300.0) * cam_scale;

    // 1. 深空三层视差宇宙背景 + 旋转极光薄雾丝带 + 边缘暗角
    draw_deep_space_backdrop(&painter, rect, center, elapsed, telemetry);

    // 2. 计算 6 颗星球 3D 透视坐标与真实遥测健康度
    let ptr = ui.ctx().pointer_latest_pos();
    let mut items: Vec<SatelliteRenderItem> = Vec::with_capacity(6);

    for (idx, dim) in GalaxyDimension::ALL.iter().enumerate() {
        let spec = ORBIT_SPECS[idx];
        let rx = min_side * spec.radius_factor;
        let angle = golden_orbit_angle(idx, elapsed);
        let proj = project_orbit_3d(center, rx, spec.pitch_ratio, spec.tilt_rad, angle, min_side);

        let layer_opt = telemetry.status.and_then(|s| s.layers.get(dim.key()));
        let (sat_color, health_ratio, level_tag) = resolve_layer_telemetry(*dim, layer_opt);

        let is_focused = telemetry.focused_dim == Some(*dim);
        let is_dimmed = has_focus && !is_focused;
        let base_r = (11.5 * proj.persp).clamp(8.5, 14.5);
        let is_hovered = ptr
            .map(|p| p.distance(proj.pos) <= (base_r + 14.0))
            .unwrap_or(false);
        let sat_radius = base_r
            * if is_focused {
                1.24
            } else if is_hovered {
                1.18
            } else {
                1.0
            };

        items.push(SatelliteRenderItem {
            idx,
            dim: *dim,
            spec,
            rx,
            angle,
            proj,
            color: sat_color,
            health_ratio,
            level_tag,
            is_focused,
            is_dimmed,
            is_hovered,
            sat_radius,
        });
    }

    // 3. 计算防重叠毛玻璃标签布局（同时也参与点击与悬停命中）
    let label_layouts = solve_label_layouts(&items, center, rect, zoom);
    let mut clicked_dim: Option<GalaxyDimension> = None;
    let mut hovered_idx: Option<usize> = None;

    for layout in &label_layouts {
        let lbl_hover = ptr.map(|p| layout.rect.contains(p)).unwrap_or(false);
        if lbl_hover {
            items[layout.idx].is_hovered = true;
        }
    }
    for (i, it) in items.iter().enumerate() {
        if it.is_hovered {
            hovered_idx = Some(i);
            if response.clicked() {
                clicked_dim = Some(it.dim);
            }
        }
    }

    // 4. Pass A：背半轨（位于星核之后） + 背半轨彗点 + 背面星球（Z-Depth 从远到近）
    for it in &items {
        draw_orbit_half(&painter, center, it, min_side, false);
        draw_orbit_comets(&painter, center, it, min_side, elapsed, false);
    }

    let mut back_indices: Vec<usize> = (0..items.len())
        .filter(|&i| items[i].proj.z_depth < 0.0)
        .collect();
    back_indices.sort_by(|&a, &b| {
        items[a]
            .proj
            .z_depth
            .partial_cmp(&items[b].proj.z_depth)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    for &i in &back_indices {
        draw_gravity_filament(&painter, center, &items[i], elapsed);
        draw_planet_body(&painter, &items[i], elapsed);
    }

    // 5. Pass B：真·体积辉光星核（26 层平滑指数衰减 + 反向双层星盘刻线环 + 心跳光波）
    let core_r = (min_side * 0.072).clamp(34.0, 56.0);
    draw_volumetric_core(
        &painter,
        center,
        core_r,
        min_side,
        elapsed,
        smooth_sessions,
        telemetry,
    );

    // 6. Pass C：前半轨（位于星核之前） + 前半轨彗点 + 前景星球（Z-Depth 从远到近）
    for it in &items {
        draw_orbit_half(&painter, center, it, min_side, true);
        draw_orbit_comets(&painter, center, it, min_side, elapsed, true);
    }

    let mut front_indices: Vec<usize> = (0..items.len())
        .filter(|&i| items[i].proj.z_depth >= 0.0)
        .collect();
    front_indices.sort_by(|&a, &b| {
        items[a]
            .proj
            .z_depth
            .partial_cmp(&items[b].proj.z_depth)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    for &i in &front_indices {
        draw_gravity_filament(&painter, center, &items[i], elapsed);
        draw_planet_body(&painter, &items[i], elapsed);
    }

    // 7. Pass D：防重叠毛玻璃胶囊标签
    for layout in &label_layouts {
        draw_planet_capsule_label(&painter, &items[layout.idx], layout.rect, elapsed);
    }

    // 8. 四角高定暗玻璃 HUD + HMM Top-1 主动记忆微光浮窗胶囊
    draw_corner_hud(&painter, rect, elapsed, telemetry, zoom);
    if let Some(title) = telemetry
        .hmm_top_title
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        draw_hmm_pulse_capsule(&painter, rect, center.x, elapsed, title);
    }

    // 9. 悬停/聚焦实时遥测浮卡
    let core_hovered = hovered_idx.is_none()
        && ptr
            .map(|p| p.distance(center) <= core_r + 12.0)
            .unwrap_or(false);
    if let Some(hi) = hovered_idx {
        let it = &items[hi];
        draw_satellite_tooltip(&painter, rect, it.proj.pos, it.dim, it.color, it.level_tag, telemetry);
    } else if core_hovered {
        draw_core_tooltip(&painter, rect, center, core_r, telemetry);
    }

    // 鼠标悬停在星球或标签上时切换手型指针
    if hovered_idx.is_some() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    ui.ctx().request_repaint();
    clicked_dim
}

/// 黄金相位锁定计算：保证 6 颗星球恒久保持约 60° 均衡分布，杜绝聚团重叠。
fn golden_orbit_angle(idx: usize, elapsed: f32) -> f32 {
    let spec = ORBIT_SPECS[idx];
    let fi = idx as f32;
    let base_omega = 0.088;
    let breathe_wobble = (elapsed * 0.27 + fi * 1.618).sin() * 0.055;
    spec.base_angle + elapsed * base_omega + breathe_wobble
}

/// 3D 倾斜椭圆透视投影：`z_depth < 0` 位于星核之后，`z_depth >= 0` 位于星核之前。
fn project_orbit_3d(
    center: Pos2,
    rx: f32,
    pitch_ratio: f32,
    tilt_rad: f32,
    theta: f32,
    min_side: f32,
) -> ProjectedPoint {
    let lx = theta.cos() * rx;
    let lz = theta.sin() * rx;
    let persp = (1.0 / (1.0 - lz / (min_side * 2.35))).clamp(0.82, 1.22);
    let px = lx * persp;
    let py = lz * pitch_ratio * persp;
    let ct = tilt_rad.cos();
    let st = tilt_rad.sin();
    ProjectedPoint {
        pos: pos2(center.x + px * ct - py * st, center.y + px * st + py * ct),
        z_depth: lz,
        persp,
    }
}

fn resolve_layer_telemetry(
    dim: GalaxyDimension,
    layer: Option<&StatusLayer>,
) -> (Color32, f32, &'static str) {
    let Some(l) = layer else {
        return (dim.base_color(), 0.72, "同步中");
    };
    let (color, base_ratio, tag) = match l.level.as_deref() {
        Some("error") => (palette::SOFT_RED, 0.28_f32, "异常"),
        Some("warn") => (palette::AMBER, 0.62_f32, "预警"),
        Some("ok") => (dim.base_color(), 0.96_f32, "健康"),
        _ => (dim.base_color(), 0.78_f32, "运行"),
    };
    let ratio = if l.items.is_empty() {
        base_ratio
    } else {
        let valid = l
            .items
            .iter()
            .filter(|it| !it.na && !it.value.is_null())
            .count() as f32;
        let data_coverage = (valid / l.items.len() as f32).clamp(0.25, 1.0);
        (base_ratio * 0.72 + data_coverage * 0.28).clamp(0.18, 1.0)
    };
    (color, ratio, tag)
}

fn draw_deep_space_backdrop(
    painter: &Painter,
    rect: Rect,
    center: Pos2,
    elapsed: f32,
    telemetry: &GalaxyTelemetry<'_>,
) {
    // 底层深空曜石底色
    painter.rect_filled(rect, CornerRadius::ZERO, palette::BG_VOID);

    // 可选 AI 星云背景图（按 cover 居中裁切，零拉伸变形）
    if let Some(bg) = telemetry.nebula_bg {
        let uv = cover_uv(rect, bg.size_vec2());
        painter.image(
            bg.id(),
            rect,
            uv,
            Color32::from_rgba_unmultiplied(255, 255, 255, 86),
        );
        painter.rect_filled(
            rect,
            CornerRadius::ZERO,
            Color32::from_rgba_unmultiplied(7, 10, 18, 150),
        );
    }

    // 宇宙深处暗靛紫大气散射（8 层极柔和径向柔云）
    let max_r = rect.width().max(rect.height()) * 0.62;
    let tint = telemetry
        .focused_dim
        .map(|d| d.base_color())
        .unwrap_or(palette::ICE_BLUE);
    for i in (0..8).rev() {
        let t = i as f32 / 7.0;
        let r = max_r * (0.28 + t * 0.72);
        let falloff = (1.0 - t).powf(2.0);
        let col = lerp_color(tint, Color32::from_rgb(0x1E, 0x1B, 0x4B), t);
        let a = (falloff * 14.0).round() as u8;
        if a > 0 {
            painter.circle_filled(center, r, with_alpha(col, a));
        }
    }

    // 2 条柔和旋转极光薄雾丝带（多层极低透明柔光带）
    draw_aurora_ribbon(
        painter,
        rect,
        center,
        elapsed * 0.14,
        palette::NEON_CYAN,
        palette::ICE_BLUE,
        0.0,
    );
    draw_aurora_ribbon(
        painter,
        rect,
        center,
        -elapsed * 0.11 + 1.4,
        palette::VIOLET,
        palette::ICE_BLUE,
        1.0,
    );

    // 140 颗三层视差星尘（远/中/近）
    let parallax_offset = (center.x - rect.center().x) * 0.18;
    for i in 0..140 {
        let fi = i as f32;
        let layer = if i < 72 {
            0 // 远层
        } else if i < 118 {
            1 // 中层
        } else {
            2 // 近层
        };
        let speed = match layer {
            0 => 0.0012,
            1 => 0.0026,
            _ => 0.0044,
        };
        let para = match layer {
            0 => 0.15,
            1 => 0.42,
            _ => 0.85,
        };

        let u = (fi * 0.754_877_6 + 0.137 + elapsed * speed).fract();
        let v = (fi * 0.569_840_3 + 0.291 + (elapsed * 0.0005 * para)).fract();
        let sx = rect.left() + (u * rect.width() + parallax_offset * para).rem_euclid(rect.width());
        let sy = rect.top() + v * rect.height();

        let twinkle_freq = 0.8 + (i % 7) as f32 * 0.32;
        let twinkle = 0.28 + 0.72 * ((elapsed * twinkle_freq + fi * 2.13).sin() * 0.5 + 0.5);
        let base_a = match layer {
            0 => 95.0,
            1 => 145.0,
            _ => 210.0,
        };
        let alpha = (twinkle * base_a) as u8;
        let col = match i % 5 {
            0 | 3 => Color32::from_rgba_unmultiplied(238, 244, 255, alpha),
            1 => with_alpha(palette::ICE_BLUE, alpha),
            2 => with_alpha(palette::NEON_CYAN, (alpha as f32 * 0.88) as u8),
            _ => with_alpha(palette::VIOLET, (alpha as f32 * 0.86) as u8),
        };
        let r = match layer {
            0 => 0.85,
            1 => 1.25,
            _ => 1.75,
        };
        let p = pos2(sx, sy);
        painter.circle_filled(p, r, col);
        if layer == 2 && i % 3 == 0 {
            // 近层亮星叠微柔晕与精致十字星芒
            painter.circle_filled(p, r * 2.8, with_alpha(col, alpha / 5));
            let arm = r * 2.9 * twinkle;
            let s = mk_stroke(0.75, with_alpha(col, alpha / 2));
            painter.line_segment([pos2(p.x - arm, p.y), pos2(p.x + arm, p.y)], s);
            painter.line_segment([pos2(p.x, p.y - arm), pos2(p.x, p.y + arm)], s);
        }
    }

    // 边缘径向暗角（四边柔和渐隐阴影框，聚焦中央星系）
    draw_edge_vignette(painter, rect);
}

fn draw_aurora_ribbon(
    painter: &Painter,
    rect: Rect,
    center: Pos2,
    phase: f32,
    col_a: Color32,
    col_b: Color32,
    seed: f32,
) {
    let span_x = rect.width() * 0.58;
    let span_y = rect.height() * 0.24;
    let steps = 28;

    for pass in 0..3 {
        let width_scale = 1.0 + pass as f32 * 0.65;
        let alpha = match pass {
            0 => 13_u8,
            1 => 8_u8,
            _ => 4_u8,
        };
        let stroke_w = (26.0 * width_scale).clamp(16.0, 68.0);
        let mut pts = Vec::with_capacity(steps + 1);
        for s in 0..=steps {
            let t = s as f32 / steps as f32;
            let u = t * 2.0 - 1.0;
            let wave_y = (u * 2.6 + phase + seed * 1.9).sin() * span_y * 0.52
                + (u * 4.4 - phase * 0.7).cos() * span_y * 0.18;
            let tilt = if seed > 0.5 { -0.22 } else { 0.19 };
            let x = center.x + u * span_x;
            let y = center.y + wave_y + u * span_x * tilt;
            pts.push(pos2(x, y));
        }
        let c = lerp_color(col_a, col_b, 0.35 + 0.35 * (phase + seed).sin());
        painter.add(Shape::line(pts, mk_stroke(stroke_w, with_alpha(c, alpha))));
    }
}

fn draw_edge_vignette(painter: &Painter, rect: Rect) {
    let layers = 7;
    let max_depth = rect.width().min(rect.height()) * 0.16;
    for i in 0..layers {
        let t = i as f32 / (layers - 1) as f32;
        let band = max_depth * (1.0 - t * 0.84) / layers as f32 * 1.7;
        let offset = max_depth * t * 0.72;
        let alpha = ((1.0 - t).powf(1.85) * 44.0) as u8;
        if alpha == 0 {
            continue;
        }
        let col = Color32::from_rgba_unmultiplied(4, 6, 12, alpha);
        // 上下暗角带
        painter.rect_filled(
            Rect::from_min_max(
                pos2(rect.left(), rect.top() + offset),
                pos2(rect.right(), (rect.top() + offset + band).min(rect.bottom())),
            ),
            CornerRadius::ZERO,
            col,
        );
        painter.rect_filled(
            Rect::from_min_max(
                pos2(rect.left(), (rect.bottom() - offset - band).max(rect.top())),
                pos2(rect.right(), rect.bottom() - offset),
            ),
            CornerRadius::ZERO,
            col,
        );
        // 左右暗角带
        painter.rect_filled(
            Rect::from_min_max(
                pos2(rect.left() + offset, rect.top()),
                pos2((rect.left() + offset + band).min(rect.right()), rect.bottom()),
            ),
            CornerRadius::ZERO,
            col,
        );
        painter.rect_filled(
            Rect::from_min_max(
                pos2((rect.right() - offset - band).max(rect.left()), rect.top()),
                pos2(rect.right() - offset, rect.bottom()),
            ),
            CornerRadius::ZERO,
            col,
        );
    }
}

/// 真·体积辉光星核：26 层平滑指数衰减径向光晕 + 双层反向星盘刻线环 + 心跳呼吸脉冲。
fn draw_volumetric_core(
    painter: &Painter,
    center: Pos2,
    base_core_r: f32,
    min_side: f32,
    elapsed: f32,
    smooth_sessions: f32,
    telemetry: &GalaxyTelemetry<'_>,
) {
    let heartbeat = 1.0 + (elapsed * 2.1).sin() * 0.032 + (elapsed * 4.2).sin() * 0.012;
    let core_r = base_core_r * heartbeat;

    let primary_glow = if !telemetry.online {
        palette::SOFT_RED
    } else if let Some(fdim) = telemetry.focused_dim {
        lerp_color(palette::NEON_CYAN, fdim.base_color(), 0.45)
    } else {
        palette::NEON_CYAN
    };
    let mid_glow = if telemetry.online {
        palette::ICE_BLUE
    } else {
        Color32::from_rgb(0xFB, 0x92, 0x3C)
    };
    let outer_glow = if telemetry.online {
        Color32::from_rgb(0x7C, 0x5C, 0xFA)
    } else {
        Color32::from_rgb(0x99, 0x1B, 0x1B)
    };
    let moon_white = Color32::from_rgb(0xF2, 0xF8, 0xFF);

    // 1. 26 层平滑指数衰减体积辉光（月白 -> 冰青 -> 冰蓝 -> 深靛紫，彻底消除硬边阶梯）
    let layers = 26;
    for i in (0..layers).rev() {
        let t = i as f32 / (layers - 1) as f32;
        let r = core_r * (0.36 + t * 2.85);
        let falloff = (1.0 - t).powf(2.6);
        let col = if t < 0.24 {
            lerp_color(moon_white, primary_glow, t / 0.24)
        } else if t < 0.58 {
            lerp_color(primary_glow, mid_glow, (t - 0.24) / 0.34)
        } else {
            lerp_color(mid_glow, outer_glow, (t - 0.58) / 0.42)
        };
        let a = (falloff * 24.0).clamp(1.0, 26.0) as u8;
        painter.circle_filled(center, r, with_alpha(col, a));
    }

    // 2. 柔和心跳呼吸光波脉冲圈（2 道平滑扩散与平方衰减）
    for k in 0..2 {
        let phase = (elapsed * 0.24 + k as f32 * 0.5).fract();
        let pulse_r = core_r * 1.15 + phase * min_side * 0.28;
        let a = ((1.0 - phase).powf(2.2) * 46.0) as u8;
        if a > 1 {
            painter.circle_stroke(
                center,
                pulse_r,
                mk_stroke(1.15, with_alpha(primary_glow, a)),
            );
        }
    }

    // 3. 精细双层反向慢旋星盘刻线环（Astrolabe dashed ticks + 4 方向星芒点）
    let outer_ring_r = core_r * 1.54;
    let inner_ring_r = core_r * 1.24;

    // 外圈柔线 + 36 道顺时针旋转短刻度
    painter.circle_stroke(
        center,
        outer_ring_r,
        mk_stroke(0.85, with_alpha(mid_glow, 48)),
    );
    let rot_cw = elapsed * 0.14;
    for i in 0..36 {
        let th = rot_cw + (i as f32 / 36.0) * TAU;
        let major = i % 9 == 0;
        let r0 = outer_ring_r - if major { 4.5 } else { 2.2 };
        let r1 = outer_ring_r + if major { 5.0 } else { 2.4 };
        let p0 = pos2(center.x + th.cos() * r0, center.y + th.sin() * r0);
        let p1 = pos2(center.x + th.cos() * r1, center.y + th.sin() * r1);
        painter.line_segment(
            [p0, p1],
            mk_stroke(
                if major { 1.35 } else { 0.8 },
                with_alpha(if major { moon_white } else { primary_glow }, if major { 155 } else { 72 }),
            ),
        );
        if major {
            let star_pos = pos2(
                center.x + th.cos() * (outer_ring_r + 8.5),
                center.y + th.sin() * (outer_ring_r + 8.5),
            );
            draw_vector_four_star(painter, star_pos, 4.2, with_alpha(primary_glow, 190));
        }
    }

    // 内圈逆时针慢旋虚线弧段（18 段精致弧）
    let rot_ccw = -elapsed * 0.21;
    for i in 0..18 {
        let a0 = rot_ccw + (i as f32 / 18.0) * TAU;
        let a1 = a0 + (TAU / 18.0) * 0.56;
        let col = if i % 3 == 0 {
            with_alpha(palette::VIOLET, 128)
        } else {
            with_alpha(primary_glow, 78)
        };
        draw_arc_polyline(painter, center, inner_ring_r, a0, a1, 6, mk_stroke(1.15, col));
    }

    // 4. 墨曜玻璃晶芯（微暗通透球体 + 顶部月白微高光 + 细腻极光描边，保证中央字阶清晰高级）
    painter.circle_filled(
        center,
        core_r * 0.96,
        Color32::from_rgba_unmultiplied(10, 16, 30, 218),
    );
    painter.circle_filled(
        center + vec2(-core_r * 0.16, -core_r * 0.22),
        core_r * 0.62,
        with_alpha(primary_glow, 22),
    );
    painter.circle_stroke(
        center,
        core_r * 0.96,
        mk_stroke(1.5, with_alpha(primary_glow, 175)),
    );
    painter.circle_stroke(
        center,
        core_r * 0.88,
        mk_stroke(0.8, with_alpha(moon_white, 56)),
    );

    // 5. 中心纯净极简排版
    painter.text(
        center + vec2(0.0, -core_r * 0.42),
        Align2::CENTER_CENTER,
        "AgentSoul",
        FontId::proportional(11.5),
        with_alpha(palette::TEXT_PRIMARY, 232),
    );
    let session_str = if telemetry.online {
        format!("{}", smooth_sessions.round() as u64)
    } else {
        "--".to_string()
    };
    painter.text(
        center + vec2(0.0, 1.0),
        Align2::CENTER_CENTER,
        session_str,
        FontId::proportional(20.0),
        if telemetry.online {
            moon_white
        } else {
            palette::SOFT_RED
        },
    );

    // 底部矢量微点 + 简短状态词
    let sub_y = center.y + core_r * 0.48;
    let pulse_dot = 0.55 + 0.45 * (elapsed * 3.0).sin().abs();
    let dot_col = if telemetry.online {
        primary_glow
    } else {
        palette::SOFT_RED
    };
    painter.circle_filled(
        pos2(center.x - 24.0, sub_y),
        2.6,
        with_alpha(dot_col, (pulse_dot * 235.0) as u8),
    );
    painter.circle_filled(
        pos2(center.x - 24.0, sub_y),
        5.0,
        with_alpha(dot_col, (pulse_dot * 60.0) as u8),
    );
    painter.text(
        pos2(center.x + 4.0, sub_y),
        Align2::CENTER_CENTER,
        if telemetry.online { "活跃会话" } else { "Core 离线" },
        FontId::proportional(10.0),
        with_alpha(palette::TEXT_SECONDARY, 220),
    );
}

/// 绘制半条 3D 椭圆轨道（front=false 为背半轨，front=true 为前半轨）。
fn draw_orbit_half(
    painter: &Painter,
    center: Pos2,
    item: &SatelliteRenderItem,
    min_side: f32,
    front: bool,
) {
    let segs = 48;
    let (start_th, end_th) = if front { (0.0, PI) } else { (PI, TAU) };
    let mut pts = Vec::with_capacity(segs + 1);
    for s in 0..=segs {
        let th = start_th + (end_th - start_th) * (s as f32 / segs as f32);
        pts.push(
            project_orbit_3d(
                center,
                item.rx,
                item.spec.pitch_ratio,
                item.spec.tilt_rad,
                th,
                min_side,
            )
            .pos,
        );
    }

    let base_alpha = if item.is_focused {
        if front { 145.0 } else { 78.0 }
    } else if item.is_hovered {
        if front { 120.0 } else { 62.0 }
    } else if item.is_dimmed {
        if front { 26.0 } else { 14.0 }
    } else if front {
        66.0
    } else {
        32.0
    };
    let width = if item.is_focused {
        if front { 1.85 } else { 1.15 }
    } else if front {
        1.25
    } else {
        0.9
    };

    // 聚焦或前景轨道额外加一层微弱柔光晕线
    if item.is_focused || (front && item.is_hovered) {
        painter.add(Shape::line(
            pts.clone(),
            mk_stroke(width + 3.2, with_alpha(item.color, (base_alpha * 0.22) as u8)),
        ));
    }
    painter.add(Shape::line(
        pts,
        mk_stroke(width, with_alpha(item.color, base_alpha as u8)),
    ));
}

/// 在每条轨道上绘制 2 颗带 10 节渐隐尾迹的流光彗点。
fn draw_orbit_comets(
    painter: &Painter,
    center: Pos2,
    item: &SatelliteRenderItem,
    min_side: f32,
    elapsed: f32,
    front: bool,
) {
    let dim_factor = if item.is_dimmed { 0.32 } else { 1.0 };
    let tail_steps = 10;
    let step_angle = if item.spec.comet_speed >= 0.0 {
        -0.036
    } else {
        0.036
    };

    for c_i in 0..2 {
        let head_th = item.angle
            + elapsed * item.spec.comet_speed
            + c_i as f32 * PI
            + 1.25;
        let head_proj = project_orbit_3d(
            center,
            item.rx,
            item.spec.pitch_ratio,
            item.spec.tilt_rad,
            head_th,
            min_side,
        );
        let is_front = head_proj.z_depth >= 0.0;
        if is_front != front {
            continue;
        }

        let mut prev_pos = head_proj.pos;
        for s in 1..=tail_steps {
            let frac = 1.0 - (s as f32 / (tail_steps + 1) as f32);
            let th = head_th + step_angle * s as f32;
            let p = project_orbit_3d(
                center,
                item.rx,
                item.spec.pitch_ratio,
                item.spec.tilt_rad,
                th,
                min_side,
            )
            .pos;
            let a = (frac.powf(1.6) * if front { 150.0 } else { 85.0 } * dim_factor) as u8;
            let w = (0.6 + frac * 2.1) * head_proj.persp;
            painter.line_segment([prev_pos, p], mk_stroke(w, with_alpha(item.color, a)));
            prev_pos = p;
        }

        let head_a = (if front { 225.0 } else { 130.0 } * dim_factor) as u8;
        painter.circle_filled(
            head_proj.pos,
            3.8 * head_proj.persp,
            with_alpha(item.color, head_a / 4),
        );
        painter.circle_filled(
            head_proj.pos,
            1.7 * head_proj.persp,
            Color32::from_rgba_unmultiplied(242, 248, 255, head_a),
        );
    }
}

/// 星球连向星核的纤细能量引力丝（分段渐隐 + 微光传输脉冲点）。
fn draw_gravity_filament(
    painter: &Painter,
    center: Pos2,
    item: &SatelliteRenderItem,
    elapsed: f32,
) {
    let dir = item.proj.pos - center;
    let len = dir.length();
    if len < 40.0 {
        return;
    }
    let u = dir / len;
    let p_start = center + u * 36.0;
    let p_end = item.proj.pos - u * (item.sat_radius + 4.0);

    let dim_factor = if item.is_dimmed { 0.25 } else { 1.0 };
    let boost = if item.is_focused || item.is_hovered {
        1.85
    } else {
        1.0
    };
    let segs = 10;
    for s in 0..segs {
        let t0 = s as f32 / segs as f32;
        let t1 = (s + 1) as f32 / segs as f32;
        let tm = (t0 + t1) * 0.5;
        let bell = (tm * PI).sin();
        let a = (bell * 42.0 * boost * dim_factor).clamp(2.0, 125.0) as u8;
        let q0 = p_start.lerp(p_end, t0);
        let q1 = p_start.lerp(p_end, t1);
        painter.line_segment(
            [q0, q1],
            mk_stroke(if item.is_focused { 1.1 } else { 0.75 }, with_alpha(item.color, a)),
        );
    }

    // 沿引力丝流动的微弱能量光子
    let travel = (elapsed * 0.38 + item.idx as f32 * 0.17).fract();
    let spark_pos = p_start.lerp(p_end, travel);
    let spark_a = ((travel * PI).sin() * 170.0 * dim_factor) as u8;
    painter.circle_filled(spark_pos, 2.0, with_alpha(item.color, spark_a));
}

/// 绘制高精度星球：10 层体积外辉光 + 倾斜行星后环 + 立体高光球体 + 行星前环 + 健康度弧 + 双层聚焦星环。
fn draw_planet_body(painter: &Painter, item: &SatelliteRenderItem, elapsed: f32) {
    let pos = item.proj.pos;
    let r = item.sat_radius;
    let col = item.color;
    let dim_factor = if item.is_dimmed { 0.36 } else { 1.0 };

    // 1. 10 层连续体积外辉光
    for i in (0..10).rev() {
        let t = i as f32 / 9.0;
        let glow_r = r * (1.15 + t * if item.is_focused { 2.8 } else { 2.15 });
        let falloff = (1.0 - t).powf(2.4);
        let max_a = if item.is_focused {
            34.0
        } else if item.is_hovered {
            28.0
        } else {
            20.0
        };
        let a = (falloff * max_a * dim_factor).clamp(1.0, 40.0) as u8;
        painter.circle_filled(pos, glow_r, with_alpha(col, a));
    }

    // 2. 倾斜行星光环（后半段）
    draw_planet_ring_half(
        painter,
        pos,
        r * 1.88,
        r * 0.56,
        item.spec.ring_tilt,
        false,
        with_alpha(col, (105.0 * dim_factor) as u8),
        1.1,
    );

    // 3. 立体球体本体（深暗背光面 + 维度主体色 + 偏心高光 + 极光锐反射点）
    let body_a = (242.0 * dim_factor) as u8;
    let dark_shade = lerp_color(Color32::from_rgb(0x0B, 0x11, 0x20), col, 0.42);
    painter.circle_filled(pos, r, with_alpha(dark_shade, body_a));
    painter.circle_filled(
        pos + vec2(-r * 0.14, -r * 0.14),
        r * 0.86,
        with_alpha(col, (220.0 * dim_factor) as u8),
    );
    painter.circle_filled(
        pos + vec2(-r * 0.28, -r * 0.28),
        r * 0.48,
        with_alpha(lerp_color(col, Color32::WHITE, 0.58), (215.0 * dim_factor) as u8),
    );
    painter.circle_filled(
        pos + vec2(-r * 0.34, -r * 0.34),
        (r * 0.20).max(1.4),
        Color32::from_rgba_unmultiplied(248, 252, 255, (235.0 * dim_factor) as u8),
    );
    painter.circle_stroke(
        pos,
        r,
        mk_stroke(0.95, with_alpha(Color32::from_rgb(0xE8, 0xF4, 0xFF), (110.0 * dim_factor) as u8)),
    );

    // 4. 倾斜行星光环（前半段，横跨星球前方）
    draw_planet_ring_half(
        painter,
        pos,
        r * 1.88,
        r * 0.56,
        item.spec.ring_tilt,
        true,
        with_alpha(lerp_color(col, Color32::WHITE, 0.35), (165.0 * dim_factor) as u8),
        1.25,
    );

    // 5. 外部真实健康度环形进度弧
    let arc_r = r + 5.6;
    painter.circle_stroke(
        pos,
        arc_r,
        mk_stroke(1.2, with_alpha(col, (36.0 * dim_factor) as u8)),
    );
    let start_a = -PI * 0.5;
    let sweep = TAU * item.health_ratio.clamp(0.08, 1.0);
    draw_arc_polyline(
        painter,
        pos,
        arc_r,
        start_a,
        start_a + sweep,
        24,
        mk_stroke(2.0, with_alpha(col, (220.0 * dim_factor) as u8)),
    );
    let tip_a = start_a + sweep;
    let tip_p = pos2(pos.x + tip_a.cos() * arc_r, pos.y + tip_a.sin() * arc_r);
    painter.circle_filled(
        tip_p,
        2.0,
        Color32::from_rgba_unmultiplied(245, 250, 255, (230.0 * dim_factor) as u8),
    );

    // 6. 聚焦或悬停时展开双层反向旋转聚焦星环
    if item.is_focused || item.is_hovered {
        let r1 = r + 11.5;
        let r2 = r + 17.0;
        let rot1 = elapsed * 0.9;
        let rot2 = -elapsed * 0.65;
        for seg in 0..4 {
            let a0 = rot1 + seg as f32 * (TAU / 4.0);
            draw_arc_polyline(
                painter,
                pos,
                r1,
                a0,
                a0 + 0.95,
                10,
                mk_stroke(1.35, with_alpha(col, if item.is_focused { 225 } else { 170 })),
            );
        }
        if item.is_focused {
            for seg in 0..6 {
                let a0 = rot2 + seg as f32 * (TAU / 6.0);
                draw_arc_polyline(
                    painter,
                    pos,
                    r2,
                    a0,
                    a0 + 0.55,
                    8,
                    mk_stroke(1.0, with_alpha(Color32::from_rgb(0xEE, 0xF4, 0xFF), 150)),
                );
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_planet_ring_half(
    painter: &Painter,
    center: Pos2,
    rx: f32,
    ry: f32,
    tilt: f32,
    front: bool,
    color: Color32,
    width: f32,
) {
    let segs = 20;
    let (a0, a1) = if front { (0.0, PI) } else { (PI, TAU) };
    let ct = tilt.cos();
    let st = tilt.sin();
    let mut pts = Vec::with_capacity(segs + 1);
    for s in 0..=segs {
        let th = a0 + (a1 - a0) * (s as f32 / segs as f32);
        let lx = th.cos() * rx;
        let ly = th.sin() * ry;
        pts.push(pos2(center.x + lx * ct - ly * st, center.y + lx * st + ly * ct));
    }
    painter.add(Shape::line(pts, mk_stroke(width, color)));
}

/// 智能防重叠毛玻璃胶囊标签排斥解算器：先沿径向外偏，再做 4 轮碰撞排斥，确保 6 个标签绝不糊在一起。
fn solve_label_layouts(
    items: &[SatelliteRenderItem],
    center: Pos2,
    bounds: Rect,
    zoom: f32,
) -> Vec<LabelLayout> {
    let mut layouts = Vec::with_capacity(items.len());
    let top_safe = bounds.top() + 98.0;
    let bottom_safe = bounds.bottom() - 62.0;
    let left_safe = bounds.left() + 14.0;
    let right_safe = bounds.right() - 14.0 - if zoom > 0.25 { 18.0 } else { 0.0 };

    for (idx, it) in items.iter().enumerate() {
        let text = if it.is_focused || it.is_hovered {
            it.dim.label()
        } else {
            it.dim.short_zh()
        };
        let pill_w = (text.chars().count() as f32 * 8.6 + 28.0).clamp(76.0, 146.0);
        let pill_h = 24.0;

        // 沿星核 -> 星球径向方向向外偏移放置，天然远离星核与内层轨道
        let mut radial = it.proj.pos - center;
        let len = radial.length();
        if len > 1.0 {
            radial /= len;
        } else {
            radial = vec2(0.0, 1.0);
        }
        let offset_x = radial.x * (it.sat_radius + pill_w * 0.34 + 10.0);
        let offset_y = if radial.y >= -0.15 {
            it.sat_radius + 20.0
        } else {
            -(it.sat_radius + 20.0)
        };
        let mut c = pos2(it.proj.pos.x + offset_x, it.proj.pos.y + offset_y);
        c.x = c.x.clamp(left_safe + pill_w * 0.5, (right_safe - pill_w * 0.5).max(left_safe + pill_w * 0.5));
        c.y = c.y.clamp(top_safe + pill_h * 0.5, (bottom_safe - pill_h * 0.5).max(top_safe + pill_h * 0.5));

        layouts.push(LabelLayout {
            idx,
            rect: Rect::from_center_size(c, vec2(pill_w, pill_h)),
        });
    }

    // 4 轮两两 AABB 碰撞排斥求解
    let pad = 8.0;
    for _ in 0..4 {
        for i in 0..layouts.len() {
            for j in (i + 1)..layouts.len() {
                let ra = layouts[i].rect.expand(pad * 0.5);
                let rb = layouts[j].rect.expand(pad * 0.5);
                if ra.intersects(rb) {
                    let overlap_y = ra.bottom().min(rb.bottom()) - ra.top().max(rb.top());
                    let dy = (overlap_y * 0.55 + 2.0).min(18.0);
                    if layouts[i].rect.center().y <= layouts[j].rect.center().y {
                        layouts[i].rect = layouts[i].rect.translate(vec2(0.0, -dy));
                        layouts[j].rect = layouts[j].rect.translate(vec2(0.0, dy));
                    } else {
                        layouts[i].rect = layouts[i].rect.translate(vec2(0.0, dy));
                        layouts[j].rect = layouts[j].rect.translate(vec2(0.0, -dy));
                    }
                    for k in [i, j] {
                        let w = layouts[k].rect.width();
                        let h = layouts[k].rect.height();
                        let mut c = layouts[k].rect.center();
                        c.x = c.x.clamp(left_safe + w * 0.5, (right_safe - w * 0.5).max(left_safe + w * 0.5));
                        c.y = c.y.clamp(top_safe + h * 0.5, (bottom_safe - h * 0.5).max(top_safe + h * 0.5));
                        layouts[k].rect = Rect::from_center_size(c, vec2(w, h));
                    }
                }
            }
        }
    }

    layouts
}

fn draw_planet_capsule_label(
    painter: &Painter,
    item: &SatelliteRenderItem,
    label_rect: Rect,
    elapsed: f32,
) {
    let dim_factor = if item.is_dimmed { 0.42 } else { 1.0 };
    let active = item.is_focused || item.is_hovered;

    // 纤细导引丝（若标签中心偏离星球边缘）
    let dist = label_rect.center().distance(item.proj.pos);
    if dist > item.sat_radius + 16.0 {
        let dir = (label_rect.center() - item.proj.pos) / dist.max(1.0);
        let p0 = item.proj.pos + dir * (item.sat_radius + 7.0);
        let p1 = pos2(
            label_rect.center().x.clamp(label_rect.left() + 8.0, label_rect.right() - 8.0),
            if label_rect.center().y >= item.proj.pos.y {
                label_rect.top()
            } else {
                label_rect.bottom()
            },
        );
        painter.line_segment(
            [p0, p1],
            mk_stroke(0.85, with_alpha(item.color, (72.0 * dim_factor) as u8)),
        );
    }

    let bg_a = if active {
        232_u8
    } else {
        (196.0 * dim_factor) as u8
    };
    let border_a = if active {
        210_u8
    } else {
        (95.0 * dim_factor) as u8
    };
    painter.rect_filled(
        label_rect,
        CornerRadius::same(12),
        Color32::from_rgba_unmultiplied(11, 16, 28, bg_a),
    );
    // 顶部极细玻璃高光边
    painter.line_segment(
        [
            pos2(label_rect.left() + 10.0, label_rect.top() + 1.0),
            pos2(label_rect.right() - 10.0, label_rect.top() + 1.0),
        ],
        mk_stroke(1.0, with_alpha(item.color, (border_a as f32 * 0.72) as u8)),
    );
    painter.rect_stroke(
        label_rect,
        CornerRadius::same(12),
        mk_stroke(if active { 1.2 } else { 0.85 }, with_alpha(item.color, border_a)),
        StrokeKind::Inside,
    );

    // 左侧矢量呼吸光点
    let dot_pos = pos2(label_rect.left() + 10.5, label_rect.center().y);
    let breathe = if active {
        0.75 + 0.25 * (elapsed * 4.5).sin().abs()
    } else {
        0.85
    };
    painter.circle_filled(
        dot_pos,
        4.6,
        with_alpha(item.color, (56.0 * breathe * dim_factor) as u8),
    );
    painter.circle_filled(
        dot_pos,
        2.5,
        with_alpha(item.color, (235.0 * dim_factor) as u8),
    );

    let text = if active {
        item.dim.label()
    } else {
        item.dim.short_zh()
    };
    painter.text(
        pos2(label_rect.left() + 19.0, label_rect.center().y),
        Align2::LEFT_CENTER,
        text,
        FontId::proportional(if active { 11.5 } else { 11.0 }),
        if active {
            palette::TEXT_PRIMARY
        } else {
            with_alpha(palette::TEXT_SECONDARY, (235.0 * dim_factor) as u8)
        },
    );
}

fn draw_corner_hud(
    painter: &Painter,
    rect: Rect,
    elapsed: f32,
    t: &GalaxyTelemetry<'_>,
    zoom: f32,
) {
    let h = t.health;
    let sessions = h
        .and_then(|x| x.sessions)
        .map(|n| n.to_string())
        .unwrap_or_else(|| "--".into());
    let kernel_txt = match h.and_then(|x| x.kernel.as_ref()) {
        Some(k) if k.ready => format!(
            "Rust 内核就绪 · {} 行",
            k.rows.map(|r| r.to_string()).unwrap_or_else(|| "--".into())
        ),
        Some(_) => "Rust 内核启动中".into(),
        None => "内核待同步".into(),
    };
    let ledger_suffix = t
        .ledger_total
        .map(|n| format!(" · 墨录 {n} 条"))
        .unwrap_or_default();

    // 左上角高定暗玻璃 HUD：Core & Kernel & 墨录统计
    let tl_w = 328.0_f32.min(rect.width() * 0.45);
    let tl = Rect::from_min_size(rect.left_top() + vec2(16.0, 14.0), vec2(tl_w, 78.0));
    let core_accent = if t.online {
        palette::NEON_CYAN
    } else {
        palette::SOFT_RED
    };
    draw_aurora_glass_card(painter, tl, core_accent, 218);

    // 矢量呼吸灯（绝不使用易乱码圆点字符）
    let pulse = 0.55 + 0.45 * (elapsed * 3.0).sin().abs();
    let dot_c = pos2(tl.left() + 17.0, tl.top() + 20.0);
    painter.circle_filled(dot_c, 6.2, with_alpha(core_accent, (pulse * 54.0) as u8));
    painter.circle_filled(dot_c, 3.2, core_accent);

    painter.text(
        tl.left_top() + vec2(27.0, 12.0),
        Align2::LEFT_TOP,
        format!(
            "墨曜核心 {}",
            h.and_then(|x| x.version.as_deref()).unwrap_or("v4")
        ),
        FontId::proportional(13.0),
        palette::TEXT_PRIMARY,
    );

    // 右侧微延迟徽章
    let lat_txt = t
        .latency_ms
        .map(|m| format!("{m} ms"))
        .unwrap_or_else(|| if t.online { "在线".into() } else { "离线".into() });
    let badge_r = Rect::from_min_size(pos2(tl.right() - 72.0, tl.top() + 10.0), vec2(60.0, 20.0));
    painter.rect_filled(badge_r, CornerRadius::same(10), with_alpha(core_accent, 28));
    painter.rect_stroke(
        badge_r,
        CornerRadius::same(10),
        mk_stroke(0.85, with_alpha(core_accent, 115)),
        StrokeKind::Inside,
    );
    painter.text(
        badge_r.center(),
        Align2::CENTER_CENTER,
        lat_txt,
        FontId::proportional(10.5),
        core_accent,
    );

    painter.text(
        tl.left_top() + vec2(14.0, 36.0),
        Align2::LEFT_TOP,
        format!("实时会话 {sessions} · {kernel_txt}{ledger_suffix}"),
        FontId::proportional(11.0),
        palette::TEXT_SECONDARY,
    );
    painter.text(
        tl.left_top() + vec2(14.0, 56.0),
        Align2::LEFT_TOP,
        "悬停任意星球查看实时层指标 · 点击星球聚焦抽屉",
        FontId::proportional(10.5),
        palette::TEXT_MUTED,
    );

    // 右上角高定暗玻璃 HUD：LLM & 宿主连接/安装严格分离统计 & 联邦星网
    // 当右侧聚焦抽屉展开（camera_zoom 较大）时自动平滑淡隐，避免与抽屉重叠
    let tr_vis = if t.focused_dim.is_some() {
        (1.0 - zoom * 1.35).clamp(0.0, 1.0)
    } else {
        1.0
    };
    if tr_vis > 0.05 {
        let model_txt = h
            .and_then(|x| x.model.as_deref())
            .filter(|s| !s.is_empty())
            .unwrap_or("未配置模型");
        let llm_ok = h.and_then(|x| x.llm_usable).unwrap_or(false);
        let (conn_n, inst_n) = match t.harnesses {
            Some(hr) => (hr.connected_count, hr.installed_count),
            None => (
                h.and_then(|x| x.control.as_ref())
                    .map(|c| c.host_count)
                    .unwrap_or(0),
                0,
            ),
        };
        let tr_w = 296.0_f32.min(rect.width() * 0.42);
        let tr = Rect::from_min_size(
            pos2(rect.right() - tr_w - 16.0, rect.top() + 14.0),
            vec2(tr_w, 78.0),
        );
        let accent = if conn_n > 0 {
            palette::ICE_BLUE
        } else {
            palette::VIOLET
        };
        draw_aurora_glass_card(painter, tr, accent, (218.0 * tr_vis) as u8);

        let llm_col = if llm_ok {
            palette::NEON_CYAN
        } else {
            palette::AMBER
        };
        let ldot = pos2(tr.left() + 17.0, tr.top() + 20.0);
        painter.circle_filled(ldot, 3.2, with_alpha(llm_col, (235.0 * tr_vis) as u8));
        painter.text(
            tr.left_top() + vec2(27.0, 12.0),
            Align2::LEFT_TOP,
            format!(
                "LLM: {} ({})",
                truncate_chars(model_txt, 20),
                if llm_ok { "可用" } else { "待检查" }
            ),
            FontId::proportional(12.2),
            with_alpha(llm_col, (245.0 * tr_vis) as u8),
        );
        painter.text(
            tr.left_top() + vec2(14.0, 36.0),
            Align2::LEFT_TOP,
            format!("宿主管线: 控制接入 {conn_n} · 本地安装 {inst_n}"),
            FontId::proportional(11.0),
            with_alpha(palette::TEXT_PRIMARY, (235.0 * tr_vis) as u8),
        );
        let fed_txt = h
            .and_then(|x| x.federation.as_ref())
            .map(|f| format!("联邦星网: {} 在线 / {} 节点", f.online, f.peers))
            .unwrap_or_else(|| "联邦星网: 状态同步中".into());
        painter.text(
            tr.left_top() + vec2(14.0, 56.0),
            Align2::LEFT_TOP,
            fed_txt,
            FontId::proportional(10.5),
            with_alpha(palette::TEXT_SECONDARY, (220.0 * tr_vis) as u8),
        );
    }
}

/// 底部上方「HMM 图脉冲 · Top-1 主动联想」微光浮窗胶囊。
fn draw_hmm_pulse_capsule(
    painter: &Painter,
    bounds: Rect,
    anchor_x: f32,
    elapsed: f32,
    title: &str,
) {
    let trimmed = truncate_chars(title, 42);
    let content_w = (trimmed.chars().count() as f32 * 11.2 + 172.0).clamp(260.0, (bounds.width() - 48.0).max(260.0));
    let cx = anchor_x.clamp(
        bounds.left() + content_w * 0.5 + 16.0,
        (bounds.right() - content_w * 0.5 - 16.0).max(bounds.left() + content_w * 0.5 + 16.0),
    );
    let capsule = Rect::from_center_size(pos2(cx, bounds.bottom() - 28.0), vec2(content_w, 34.0));

    draw_aurora_glass_card(painter, capsule, palette::VIOLET, 224);

    // 动态微扫光细线
    let scan_t = (elapsed * 0.32).fract();
    let sx0 = capsule.left() + 18.0 + (capsule.width() - 76.0) * scan_t;
    painter.line_segment(
        [pos2(sx0, capsule.top() + 1.0), pos2(sx0 + 40.0, capsule.top() + 1.0)],
        mk_stroke(1.5, with_alpha(palette::NEON_CYAN, 175)),
    );

    // 左侧矢量脉冲星芒图标
    let icon_c = pos2(capsule.left() + 19.0, capsule.center().y);
    let pulse = 0.65 + 0.35 * (elapsed * 3.6).sin().abs();
    painter.circle_filled(icon_c, 7.5, with_alpha(palette::VIOLET, (pulse * 52.0) as u8));
    draw_vector_four_star(painter, icon_c, 5.4, palette::NEON_CYAN);

    // 标签胶囊
    let tag_r = Rect::from_min_size(
        pos2(capsule.left() + 31.0, capsule.center().y - 9.5),
        vec2(96.0, 19.0),
    );
    painter.rect_filled(tag_r, CornerRadius::same(9), with_alpha(palette::VIOLET, 44));
    painter.rect_stroke(
        tag_r,
        CornerRadius::same(9),
        mk_stroke(0.8, with_alpha(palette::VIOLET, 130)),
        StrokeKind::Inside,
    );
    painter.text(
        tag_r.center(),
        Align2::CENTER_CENTER,
        "HMM 主动联想",
        FontId::proportional(10.5),
        palette::TEXT_PRIMARY,
    );

    painter.text(
        pos2(tag_r.right() + 10.0, capsule.center().y),
        Align2::LEFT_CENTER,
        trimmed,
        FontId::proportional(11.5),
        palette::TEXT_SECONDARY,
    );
}

fn draw_aurora_glass_card(painter: &Painter, rect: Rect, accent: Color32, bg_alpha: u8) {
    // 外圈微弱阴影光晕
    painter.rect_filled(
        rect.expand(2.5),
        CornerRadius::same(15),
        Color32::from_rgba_unmultiplied(4, 7, 14, (bg_alpha as f32 * 0.42) as u8),
    );
    // 多层暗玻璃底
    painter.rect_filled(
        rect,
        CornerRadius::same(13),
        Color32::from_rgba_unmultiplied(11, 16, 28, bg_alpha),
    );
    // 顶部极光微光溢光细带
    let glow_y = rect.top() + 1.0;
    let margin = (rect.width() * 0.14).min(36.0);
    painter.line_segment(
        [pos2(rect.left() + margin, glow_y), pos2(rect.right() - margin, glow_y)],
        mk_stroke(1.5, with_alpha(accent, (bg_alpha as f32 * 0.72) as u8)),
    );
    // 1px 玻璃内高光描边
    painter.rect_stroke(
        rect,
        CornerRadius::same(13),
        mk_stroke(1.0, with_alpha(accent, (bg_alpha as f32 * 0.45) as u8)),
        StrokeKind::Inside,
    );
}

fn draw_satellite_tooltip(
    painter: &Painter,
    bounds: Rect,
    anchor: Pos2,
    dim: GalaxyDimension,
    accent: Color32,
    level_tag: &str,
    t: &GalaxyTelemetry<'_>,
) {
    let layer = t.status.and_then(|s| s.layers.get(dim.key()));
    let mut lines = Vec::new();
    if let Some(l) = layer {
        for item in l.items.iter().take(4) {
            lines.push((item.label.clone(), item.display_value()));
        }
    }
    if lines.is_empty() {
        lines.push(("实时遥测".to_string(), "等待 /api/status 同步".to_string()));
    }

    let box_w = 278.0;
    let box_h = 48.0 + lines.len() as f32 * 20.0;
    let mut x = anchor.x + 24.0;
    let mut y = anchor.y - box_h * 0.5;
    if x + box_w > bounds.right() - 14.0 {
        x = anchor.x - box_w - 24.0;
    }
    x = x.max(bounds.left() + 14.0);
    y = y.clamp(bounds.top() + 98.0, (bounds.bottom() - box_h - 48.0).max(bounds.top() + 98.0));
    let r = Rect::from_min_size(pos2(x, y), vec2(box_w, box_h));

    draw_aurora_glass_card(painter, r, accent, 236);
    painter.text(
        r.left_top() + vec2(14.0, 12.0),
        Align2::LEFT_TOP,
        dim.label(),
        FontId::proportional(13.0),
        accent,
    );

    let badge = Rect::from_min_size(pos2(r.right() - 62.0, r.top() + 10.0), vec2(48.0, 19.0));
    painter.rect_filled(badge, CornerRadius::same(9), with_alpha(accent, 34));
    painter.text(
        badge.center(),
        Align2::CENTER_CENTER,
        level_tag,
        FontId::proportional(10.0),
        accent,
    );

    for (i, (k, v)) in lines.iter().enumerate() {
        let row_y = r.top() + 38.0 + i as f32 * 20.0;
        painter.circle_filled(pos2(r.left() + 16.0, row_y + 5.5), 2.0, with_alpha(accent, 190));
        painter.text(
            pos2(r.left() + 24.0, row_y),
            Align2::LEFT_TOP,
            truncate_chars(k, 14),
            FontId::proportional(11.0),
            palette::TEXT_SECONDARY,
        );
        painter.text(
            pos2(r.right() - 14.0, row_y),
            Align2::RIGHT_TOP,
            truncate_chars(v, 18),
            FontId::proportional(11.0),
            palette::TEXT_PRIMARY,
        );
    }
}

fn draw_core_tooltip(
    painter: &Painter,
    bounds: Rect,
    center: Pos2,
    core_r: f32,
    t: &GalaxyTelemetry<'_>,
) {
    let h = t.health;
    let box_w = 286.0;
    let box_h = 104.0;
    let r = Rect::from_min_size(
        pos2(
            (center.x + core_r + 28.0).min(bounds.right() - box_w - 14.0),
            (center.y - box_h * 0.5).clamp(bounds.top() + 98.0, bounds.bottom() - box_h - 48.0),
        ),
        vec2(box_w, box_h),
    );
    draw_aurora_glass_card(painter, r, palette::NEON_CYAN, 236);
    painter.text(
        r.left_top() + vec2(14.0, 12.0),
        Align2::LEFT_TOP,
        "AgentSoul Core 实时遥测",
        FontId::proportional(13.0),
        palette::NEON_CYAN,
    );
    let pid = h
        .and_then(|x| x.pid)
        .map(|p| p.to_string())
        .unwrap_or_else(|| "--".into());
    let port = h
        .and_then(|x| x.port)
        .map(|p| p.to_string())
        .unwrap_or_else(|| "--".into());
    let k_rss = h
        .and_then(|x| x.kernel.as_ref())
        .and_then(|k| k.rss_mb)
        .map(|m| format!("{m:.1} MB"))
        .unwrap_or_else(|| "--".into());
    painter.text(
        r.left_top() + vec2(14.0, 36.0),
        Align2::LEFT_TOP,
        format!("Core PID: {pid} · 端口: {port}"),
        FontId::proportional(11.5),
        palette::TEXT_PRIMARY,
    );
    painter.text(
        r.left_top() + vec2(14.0, 56.0),
        Align2::LEFT_TOP,
        format!("Rust Kernel 内存占用: {k_rss}"),
        FontId::proportional(11.5),
        palette::TEXT_SECONDARY,
    );
    painter.text(
        r.left_top() + vec2(14.0, 76.0),
        Align2::LEFT_TOP,
        format!(
            "数据目录尾段: {}",
            h.and_then(|x| x.data_dir_tail.as_deref()).unwrap_or("--")
        ),
        FontId::proportional(11.0),
        palette::TEXT_MUTED,
    );
}

fn draw_vector_four_star(painter: &Painter, c: Pos2, size: f32, color: Color32) {
    let inner = size * 0.28;
    let pts = vec![
        pos2(c.x, c.y - size),
        pos2(c.x + inner, c.y - inner),
        pos2(c.x + size, c.y),
        pos2(c.x + inner, c.y + inner),
        pos2(c.x, c.y + size),
        pos2(c.x - inner, c.y + inner),
        pos2(c.x - size, c.y),
        pos2(c.x - inner, c.y - inner),
    ];
    // 分两个凸菱形叠加避免凹多边形三角化失真
    painter.add(Shape::convex_polygon(
        vec![pts[0], pts[1], pts[4], pts[7]],
        color,
        Stroke::NONE,
    ));
    painter.add(Shape::convex_polygon(
        vec![pts[2], pts[3], pts[6], pts[5]],
        color,
        Stroke::NONE,
    ));
}

fn draw_arc_polyline(
    painter: &Painter,
    center: Pos2,
    radius: f32,
    start_a: f32,
    end_a: f32,
    segs: usize,
    stroke: Stroke,
) {
    let n = segs.max(2);
    let mut pts = Vec::with_capacity(n + 1);
    for i in 0..=n {
        let a = start_a + (end_a - start_a) * (i as f32 / n as f32);
        pts.push(pos2(center.x + a.cos() * radius, center.y + a.sin() * radius));
    }
    painter.add(Shape::line(pts, stroke));
}

fn cover_uv(rect: Rect, tex_size: Vec2) -> Rect {
    let rw = rect.width().max(1.0);
    let rh = rect.height().max(1.0);
    let tw = tex_size.x.max(1.0);
    let th = tex_size.y.max(1.0);
    let r_aspect = rw / rh;
    let t_aspect = tw / th;
    if t_aspect > r_aspect {
        let keep = (r_aspect / t_aspect).clamp(0.1, 1.0);
        let pad = (1.0 - keep) * 0.5;
        Rect::from_min_max(pos2(pad, 0.0), pos2(1.0 - pad, 1.0))
    } else {
        let keep = (t_aspect / r_aspect).clamp(0.1, 1.0);
        let pad = (1.0 - keep) * 0.5;
        Rect::from_min_max(pos2(0.0, pad), pos2(1.0, 1.0 - pad))
    }
}

fn mk_stroke(width: f32, color: Color32) -> Stroke {
    Stroke::new(width, color)
}

fn with_alpha(c: Color32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let k = t.clamp(0.0, 1.0);
    let r = (a.r() as f32 + (b.r() as f32 - a.r() as f32) * k).round() as u8;
    let g = (a.g() as f32 + (b.g() as f32 - a.g() as f32) * k).round() as u8;
    let bl = (a.b() as f32 + (b.b() as f32 - a.b() as f32) * k).round() as u8;
    Color32::from_rgb(r, g, bl)
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for (idx, ch) in s.chars().enumerate() {
        if idx >= max_chars {
            out.push_str("...");
            break;
        }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_dimension_short_zh_contract() {
        assert_eq!(GalaxyDimension::Echo.short_zh(), "Ⅰ ECHO");
        assert_eq!(GalaxyDimension::Vital.short_zh(), "Ⅱ VITAL");
        assert_eq!(GalaxyDimension::Capability.short_zh(), "Ⅲ 能力");
        assert_eq!(GalaxyDimension::Archive.short_zh(), "Ⅳ 档案");
        assert_eq!(GalaxyDimension::Ops.short_zh(), "Ⅴ 运维");
        assert_eq!(GalaxyDimension::Events.short_zh(), "Ⅵ 事件");
    }

    #[test]
    fn test_golden_orbit_never_clusters() {
        for step in 0..40 {
            let t = step as f32 * 7.3;
            let angles: Vec<f32> = (0..6)
                .map(|i| golden_orbit_angle(i, t).rem_euclid(TAU))
                .collect();
            for i in 0..6 {
                for j in (i + 1)..6 {
                    let diff = (angles[i] - angles[j]).abs();
                    let min_arc = diff.min(TAU - diff);
                    assert!(
                        min_arc > 0.72,
                        "星球 {i} 与 {j} 在 t={t} 时角距过近: {min_arc:.3} rad"
                    );
                }
            }
        }
    }

    #[test]
    fn test_3d_projection_depth_sign_and_perspective() {
        let c = pos2(500.0, 400.0);
        let front = project_orbit_3d(c, 200.0, 0.45, 0.0, PI * 0.5, 600.0);
        let back = project_orbit_3d(c, 200.0, 0.45, 0.0, PI * 1.5, 600.0);
        assert!(front.z_depth > 0.0);
        assert!(back.z_depth < 0.0);
        assert!(front.persp > back.persp);
    }
}
