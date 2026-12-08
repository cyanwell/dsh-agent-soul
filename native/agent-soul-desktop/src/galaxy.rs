use crate::models::{HarnessesResponse, HealthResponse, StatusLayer, StatusResponse};
use crate::theme::{
    active_palette, active_theme, active_theme_overrides, BackdropMode, MotionMode, ThemeId,
    ThemePalette,
};
use egui::epaint::{Mesh, Vertex, WHITE_UV};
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
            Self::Echo => crate::theme::active_palette().semantic_info,
            Self::Vital => crate::theme::active_palette().semantic_ok,
            Self::Capability => crate::theme::active_palette().accent_secondary,
            Self::Archive => Color32::from_rgb(0x93, 0xC5, 0xFD),
            Self::Ops => Color32::from_rgb(0x34, 0xD3, 0x99),
            Self::Events => Color32::from_rgb(0xC0, 0x84, 0xFC),
        }
    }

    pub fn themed_color(self, theme: ThemeId) -> Color32 {
        match theme {
            ThemeId::SpatialAstralStudy => self.base_color(),
            ThemeId::AbyssalBiolume => match self {
                Self::Echo => Color32::from_rgb(0x4A, 0xD2, 0xF8),       // 海沫青
                Self::Vital => Color32::from_rgb(0x5A, 0xA8, 0xFF),      // 清爽鲸歌蓝
                Self::Capability => Color32::from_rgb(0xF0, 0xC0, 0x6D), // 鎏金贝壳
                Self::Archive => Color32::from_rgb(0x93, 0xC5, 0xFD),    // 珍珠冰蓝
                Self::Ops => Color32::from_rgb(0x4C, 0xE0, 0xC6),        // 深海磷光青
                Self::Events => Color32::from_rgb(0x60, 0xA5, 0xFA),     // 蔚蓝星潮
            },
            ThemeId::ObsidianPrism => match self {
                Self::Echo => Color32::from_rgb(0x69, 0xA9, 0xFF),       // 冷电蓝
                Self::Vital => Color32::from_rgb(0x2E, 0xD4, 0xB5),      // 翡翠玉青
                Self::Capability => Color32::from_rgb(0xF2, 0xB6, 0x49), // 精密琥珀
                Self::Archive => Color32::from_rgb(0xA7, 0xB0, 0xBC),    // 钛银灰
                Self::Ops => Color32::from_rgb(0x2E, 0xD4, 0xB5),        // 仪轨玉青
                Self::Events => Color32::from_rgb(0xE5, 0x53, 0x3D),     // 朱砂告警
            },
            ThemeId::NeoCeladonEditorial => match self {
                Self::Echo => Color32::from_rgb(0x3D, 0x5C, 0x7A),       // 远山靛
                Self::Vital => Color32::from_rgb(0x2D, 0x6E, 0x68),      // 汝窑深青瓷
                Self::Capability => Color32::from_rgb(0x5B, 0x4E, 0x9B), // 宣纸紫黛
                Self::Archive => Color32::from_rgb(0x1F, 0x66, 0x61),    // 深影青
                Self::Ops => Color32::from_rgb(0x1B, 0x6B, 0x4F),        // 松石青绿
                Self::Events => Color32::from_rgb(0xB8, 0x43, 0x35),     // 朱砂篆印红
            },
            ThemeId::SunlitConservatory => match self {
                Self::Echo => Color32::from_rgb(0x2E, 0x6A, 0x52),       // 鼠尾草绿
                Self::Vital => Color32::from_rgb(0x23, 0x6D, 0x48),      // 温室叶绿
                Self::Capability => Color32::from_rgb(0x8C, 0x52, 0x32), // 陶土暖棕
                Self::Archive => Color32::from_rgb(0x2B, 0x5E, 0x7A),    // 晴空靛青
                Self::Ops => Color32::from_rgb(0x3A, 0x6B, 0x4C),        // 苔藓青
                Self::Events => Color32::from_rgb(0xB5, 0x44, 0x34),     // 浆果红
            },
            ThemeId::AstrolabeLattice => match self {
                Self::Echo => Color32::from_rgb(0x7B, 0xB6, 0xFF),       // 天球星蓝
                Self::Vital => Color32::from_rgb(0xE5, 0xBD, 0x68),      // 香槟星盘金
                Self::Capability => Color32::from_rgb(0xF0, 0xCB, 0x7E), // 黄铜指针金
                Self::Archive => Color32::from_rgb(0x9D, 0xB4, 0xE8),    // 银盘蓝灰
                Self::Ops => Color32::from_rgb(0x47, 0xD6, 0xAD),        // 翠玉刻度
                Self::Events => Color32::from_rgb(0xE8, 0x8A, 0x5A),     // 赤纬暖金
            },
            ThemeId::GoldenDuskStudy => match self {
                Self::Echo => Color32::from_rgb(0xF5, 0xAD, 0x56),       // 落日橘金
                Self::Vital => Color32::from_rgb(0xFB, 0xBF, 0x68),      // 暖灯琥珀
                Self::Capability => Color32::from_rgb(0xD8, 0x96, 0xFF), // 暮云薰衣草
                Self::Archive => Color32::from_rgb(0xF4, 0x97, 0x8E),    // 晚霞珊瑚
                Self::Ops => Color32::from_rgb(0x5E, 0xDB, 0xA8),        // 暮林薄荷
                Self::Events => Color32::from_rgb(0xFF, 0x8C, 0x69),     // 余晖暖橙
            },
            ThemeId::GeminiStarcat => match self {
                Self::Echo => Color32::from_rgb(0x9B, 0xB6, 0xFF),       // 星穹冰蓝
                Self::Vital => Color32::from_rgb(0x5C, 0xE6, 0xC8),      // 星辉翡翠
                Self::Capability => Color32::from_rgb(0xF6, 0xC8, 0x6E), // 异色瞳星辉金
                Self::Archive => Color32::from_rgb(0xC7, 0xA6, 0xFF),    // 极光丁香紫
                Self::Ops => Color32::from_rgb(0xF5, 0x9A, 0xC2),        // 异色瞳蔷薇粉
                Self::Events => Color32::from_rgb(0xFF, 0x8A, 0xA8),     // 星尘绯红
            },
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

/// 渲染 60fps 旗舰级双世界 3D 宇宙天文台 / 深海星潮观测殿；点击星球或标签返回目标维度。
pub fn render_galaxy_stage(
    ui: &mut Ui,
    elapsed: f32,
    smooth_sessions: f32,
    telemetry: &GalaxyTelemetry<'_>,
) -> Option<GalaxyDimension> {
    let cur_theme = active_theme();
    let tp = active_palette();
    let overrides = active_theme_overrides();
    let elapsed = match overrides.motion_mode {
        MotionMode::Full => elapsed,
        MotionMode::Reduced => elapsed * 0.25,
        MotionMode::Off => 0.0,
    };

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
        rect.center().y - 6.0,
    );
    let min_side = rect.width().min(rect.height()).max(300.0) * cam_scale;
    let core_r = (min_side * 0.072).clamp(34.0, 56.0);
    let has_hmm = telemetry
        .hmm_top_title
        .map(str::trim)
        .is_some_and(|s| !s.is_empty());

    // 1. 双世界深空/深海三层视差背景 + 星座连线 / 晶蝶星尘 / 气泡水波纹 + 外圈天文仪/鎏金罗盘刻度环
    draw_deep_space_backdrop(&painter, rect, center, min_side, elapsed, telemetry, cur_theme, tp);
    draw_astrolabe_equatorial_ring(&painter, rect, center, min_side, elapsed, telemetry, cur_theme);

    // 2. 计算 6 颗星球 3D 透视坐标与真实遥测健康度
    let ptr = ui.ctx().pointer_latest_pos();
    let mut items: Vec<SatelliteRenderItem> = Vec::with_capacity(6);

    for (idx, dim) in GalaxyDimension::ALL.iter().enumerate() {
        let spec = ORBIT_SPECS[idx];
        let rx = min_side * spec.radius_factor;
        let angle = golden_orbit_angle(idx, elapsed);
        let proj = project_orbit_3d(center, rx, spec.pitch_ratio, spec.tilt_rad, angle, min_side);

        let layer_opt = telemetry.status.and_then(|s| s.layers.get(dim.key()));
        let (sat_color, health_ratio, level_tag) = resolve_layer_telemetry(*dim, layer_opt, cur_theme);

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

    // 3. 计算防重叠毛玻璃标签布局（避让星核、六层 Dock、HMM 胶囊与右侧聚焦抽屉）
    let label_layouts = solve_label_layouts(&items, center, core_r, rect, zoom, has_hmm);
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

    // 5. Pass B：双世界真·体积辉光星核（Theme A 墨曜极光核 / Theme B 深海星潮鎏金核）
    draw_volumetric_core(
        &painter,
        center,
        core_r,
        min_side,
        elapsed,
        smooth_sessions,
        telemetry,
        cur_theme,
        tp,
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

    // 7. Pass D：防重叠双世界暗玻璃胶囊标签
    for layout in &label_layouts {
        draw_planet_capsule_label(&painter, &items[layout.idx], layout.rect, elapsed, tp);
    }

    // 8. 四角高定暗玻璃 HUD + HMM Top-1 主动记忆微光浮窗胶囊（全量跟随双世界色板）
    draw_corner_hud(&painter, rect, elapsed, telemetry, zoom, cur_theme, tp);
    if let Some(title) = telemetry
        .hmm_top_title
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        draw_hmm_pulse_capsule(&painter, rect, center.x, elapsed, title, cur_theme, tp);
    }

    // 9. 悬停/聚焦实时遥测浮卡
    let core_hovered = hovered_idx.is_none()
        && ptr
            .map(|p| p.distance(center) <= core_r + 12.0)
            .unwrap_or(false);
    if let Some(hi) = hovered_idx {
        let it = &items[hi];
        draw_satellite_tooltip(&painter, rect, it.proj.pos, it.dim, it.color, it.level_tag, telemetry, tp);
    } else if core_hovered {
        draw_core_tooltip(&painter, rect, center, core_r, telemetry, cur_theme, tp);
    }

    // 鼠标悬停在星球或标签上时切换手型指针
    if hovered_idx.is_some() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    let focused = ui.ctx().input(|i| i.focused);
    let active_60fps = response.dragged()
        || hovered_idx.is_some()
        || core_hovered
        || (zoom > 0.01 && zoom < 0.99);
    let delay = if !focused || (overrides.motion_mode == MotionMode::Off && !active_60fps) {
        std::time::Duration::from_millis(500)
    } else if active_60fps {
        std::time::Duration::from_millis(16)
    } else if overrides.motion_mode == MotionMode::Reduced {
        std::time::Duration::from_millis(66)
    } else {
        std::time::Duration::from_millis(33)
    };
    ui.ctx().request_repaint_after(delay);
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
    theme: ThemeId,
) -> (Color32, f32, &'static str) {
    let themed_col = dim.themed_color(theme);
    let Some(l) = layer else {
        return (themed_col, 0.72, "同步中");
    };
    let (color, base_ratio, tag) = match l.level.as_deref() {
        Some("error") => (crate::theme::active_palette().semantic_err, 0.28_f32, "异常"),
        Some("warn") => (crate::theme::active_palette().semantic_warn, 0.62_f32, "预警"),
        Some("ok") => (themed_col, 0.96_f32, "健康"),
        _ => (themed_col, 0.78_f32, "运行"),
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

#[allow(clippy::too_many_arguments)]
fn draw_deep_space_backdrop(
    painter: &Painter,
    rect: Rect,
    center: Pos2,
    min_side: f32,
    elapsed: f32,
    telemetry: &GalaxyTelemetry<'_>,
    theme: ThemeId,
    tp: ThemePalette,
) {
    let is_whale = theme == ThemeId::DeepSeekWhale;
    let is_light = theme.is_light();
    let overrides = active_theme_overrides();
    let bg_opacity = overrides.backdrop_opacity.clamp(0.0, 1.0);
    // 底层曜石 / 深海 / 星穹月光 / 月白宣纸底色
    painter.rect_filled(rect, CornerRadius::ZERO, tp.bg_void);

    if overrides.backdrop_mode == BackdropMode::None {
        draw_edge_vignette(painter, rect, tp);
        return;
    }

    // 八曜专属 2048×1152 高定舞台背景（按 cover 居中裁切，零拉伸变形；尊重 backdrop_mode 与 backdrop_opacity）
    if overrides.backdrop_mode == BackdropMode::Image && bg_opacity > 0.01 {
        if let Some(bg) = telemetry.nebula_bg {
            let uv = cover_uv(rect, bg.size_vec2());
            let base_alpha = if is_light {
                165.0
            } else if is_whale {
                156.0
            } else if theme == ThemeId::KineticMonolith {
                150.0
            } else {
                172.0
            };
            let bg_alpha = (base_alpha * bg_opacity).round().clamp(0.0, 255.0) as u8;
            painter.image(
                bg.id(),
                rect,
                uv,
                Color32::from_rgba_unmultiplied(255, 255, 255, bg_alpha),
            );
            let veil = match theme {
                ThemeId::AbyssalBiolume => Color32::from_rgba_unmultiplied(5, 12, 24, 108),
                ThemeId::ObsidianPrism => Color32::from_rgba_unmultiplied(6, 7, 8, 122),
                ThemeId::NeoCeladonEditorial => Color32::from_rgba_unmultiplied(245, 243, 238, 96),
                ThemeId::SunlitConservatory => Color32::from_rgba_unmultiplied(251, 248, 241, 96),
                ThemeId::SpatialAstralStudy => Color32::from_rgba_unmultiplied(7, 9, 15, 104),
                ThemeId::AstrolabeLattice => Color32::from_rgba_unmultiplied(8, 13, 26, 110),
                ThemeId::GoldenDuskStudy => Color32::from_rgba_unmultiplied(22, 13, 20, 108),
                ThemeId::GeminiStarcat => Color32::from_rgba_unmultiplied(6, 9, 24, 102),
            };
            painter.rect_filled(rect, CornerRadius::ZERO, veil);
        }
    }

    // 大气散射柔云（八曜自适应）
    let max_r = rect.width().max(rect.height()) * 0.62;
    let tp_stage = theme.palette();
    let tint = telemetry
        .focused_dim
        .map(|d| d.themed_color(theme))
        .unwrap_or(tp_stage.accent_primary);
    let deep_scatter = match theme {
        ThemeId::AbyssalBiolume => Color32::from_rgb(0x0A, 0x24, 0x52),
        ThemeId::ObsidianPrism => Color32::from_rgb(0x14, 0x17, 0x1C),
        ThemeId::NeoCeladonEditorial => Color32::from_rgb(0xE2, 0xE1, 0xD8),
        ThemeId::SunlitConservatory => Color32::from_rgb(0xEB, 0xE5, 0xD6),
        ThemeId::SpatialAstralStudy => Color32::from_rgb(0x18, 0x20, 0x32),
        ThemeId::AstrolabeLattice => Color32::from_rgb(0x14, 0x22, 0x42),
        ThemeId::GoldenDuskStudy => Color32::from_rgb(0x2E, 0x1B, 0x28),
        ThemeId::GeminiStarcat => Color32::from_rgb(0x16, 0x1D, 0x42),
    };
    let scatter_scale = if overrides.backdrop_mode == BackdropMode::Minimal {
        0.45
    } else {
        1.0
    };
    for i in (0..8).rev() {
        let t = i as f32 / 7.0;
        let r = max_r * (0.28 + t * 0.72);
        let falloff = (1.0 - t).powf(2.0);
        let col = lerp_color(tint, deep_scatter, t);
        let a = (falloff * if is_whale { 18.0 } else { 14.0 } * scatter_scale).round() as u8;
        if a > 0 {
            painter.circle_filled(center, r, with_alpha(col, a));
        }
    }

    if overrides.backdrop_mode == BackdropMode::Minimal {
        draw_edge_vignette(painter, rect, tp);
        return;
    }

    // Theme B 专属：深海斜向钴蓝/海沫丁达尔水光束 + 远景柔和水波纹扩散晕
    if is_whale {
        draw_galaxy_abyss_beams(painter, rect, elapsed);
        draw_abyss_water_ripples(painter, center, min_side, elapsed);
    }

    // 2 条柔和旋转极光/海潮薄雾丝带
    let (rib_a1, rib_a2, rib_b1, rib_b2) = if is_whale {
        (
            Color32::from_rgb(0x38, 0xBD, 0xF8),
            Color32::from_rgb(0x3B, 0x82, 0xF6),
            Color32::from_rgb(0xEA, 0xB3, 0x64),
            Color32::from_rgb(0x38, 0xBD, 0xF8),
        )
    } else {
        (
            crate::theme::active_palette().semantic_ok,
            crate::theme::active_palette().semantic_info,
            crate::theme::active_palette().accent_secondary,
            crate::theme::active_palette().semantic_info,
        )
    };
    draw_aurora_ribbon(painter, rect, center, elapsed * 0.14, rib_a1, rib_a2, 0.0);
    draw_aurora_ribbon(painter, rect, center, -elapsed * 0.11 + 1.4, rib_b1, rib_b2, 1.0);

    // 140 颗三层视差星尘（Theme A 深空星尘 / Theme B 缓慢上浮的深海微光星潮与气泡）
    let parallax_offset = (center.x - rect.center().x) * 0.18;
    let mut mid_bright_stars: Vec<(Pos2, f32, Color32)> = Vec::with_capacity(48);

    for i in 0..140 {
        let fi = i as f32;
        let layer = if i < 72 {
            0
        } else if i < 118 {
            1
        } else {
            2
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

        let (u, v) = if is_whale {
            let drift_u = (fi * 0.754_877_6 + 0.137 + (elapsed * 0.18 + fi).sin() * 0.004 * para).rem_euclid(1.0);
            let rise_v = (fi * 0.569_840_3 + 0.291 - elapsed * speed * 1.45).rem_euclid(1.0);
            (drift_u, rise_v)
        } else {
            let drift_u = (fi * 0.754_877_6 + 0.137 + elapsed * speed).fract();
            let drift_v = (fi * 0.569_840_3 + 0.291 + (elapsed * 0.0005 * para)).fract();
            (drift_u, drift_v)
        };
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
        let col = if is_whale {
            match i % 5 {
                0 | 3 => Color32::from_rgba_unmultiplied(240, 246, 255, alpha),
                1 => with_alpha(Color32::from_rgb(0x38, 0xBD, 0xF8), alpha),
                2 => with_alpha(Color32::from_rgb(0x3B, 0x82, 0xF6), (alpha as f32 * 0.92) as u8),
                _ => with_alpha(Color32::from_rgb(0xEA, 0xB3, 0x64), (alpha as f32 * 0.85) as u8),
            }
        } else {
            match i % 5 {
                0 | 3 => Color32::from_rgba_unmultiplied(238, 244, 255, alpha),
                1 => with_alpha(crate::theme::active_palette().semantic_info, alpha),
                2 => with_alpha(crate::theme::active_palette().semantic_ok, (alpha as f32 * 0.88) as u8),
                _ => with_alpha(crate::theme::active_palette().accent_secondary, (alpha as f32 * 0.86) as u8),
            }
        };
        let r = match layer {
            0 => 0.85,
            1 => 1.25,
            _ => 1.75,
        };
        let p = pos2(sx, sy);
        if layer == 1 {
            mid_bright_stars.push((p, twinkle, col));
        }

        if is_whale && layer == 2 && i % 2 == 0 {
            // Theme B 近层化为晶莹上浮深海微光气泡（左上月白高光泡壁）
            draw_galaxy_bubble(painter, p, r * 2.15 + (i % 3) as f32 * 0.85, col, alpha);
        } else {
            painter.circle_filled(p, r, col);
            if layer == 2 && i % 3 == 0 {
                painter.circle_filled(p, r * 2.8, with_alpha(col, alpha / 5));
                let arm = r * 2.9 * twinkle;
                let s = mk_stroke(0.75, with_alpha(col, alpha / 2));
                painter.line_segment([pos2(p.x - arm, p.y), pos2(p.x + arm, p.y)], s);
                painter.line_segment([pos2(p.x, p.y - arm), pos2(p.x, p.y + arm)], s);
            }
        }
    }

    // Theme A 远景飘浮晶蝶星尘（6 只低透明微光晶蝶在深空外缘慢舞）
    if !is_whale {
        draw_drifting_galaxy_butterflies(painter, rect, center, min_side, elapsed);
    }

    // 中层星尘自动挑选 7 对邻近亮星绘制极细 (0.6px, alpha 18..=30) 星座/星潮连线
    draw_constellation_links(painter, &mid_bright_stars, rect, min_side, theme);

    // 边缘径向暗角（四边柔和渐隐阴影框，聚焦中央星系）
    draw_edge_vignette(painter, rect, tp);
}

/// Theme A 专属：远景外围慢舞漂浮的 6 只微光矢量晶蝶星尘（低透明克制，呼应墨曜蝶影）。
fn draw_drifting_galaxy_butterflies(
    painter: &Painter,
    rect: Rect,
    center: Pos2,
    min_side: f32,
    elapsed: f32,
) {
    let orbit_r = min_side * 0.44;
    for i in 0..6 {
        let fi = i as f32;
        let ang = fi * (TAU / 6.0) + elapsed * (0.045 + (i % 3) as f32 * 0.012);
        let rad = orbit_r * (0.94 + 0.16 * (elapsed * 0.35 + fi * 1.3).sin());
        let px = (center.x + ang.cos() * rad * 1.18).clamp(rect.left() + 26.0, rect.right() - 26.0);
        let py = (center.y + ang.sin() * rad * 0.72).clamp(rect.top() + 36.0, rect.bottom() - 36.0);
        let p = pos2(px, py);
        let flap = (elapsed * (5.6 + (i % 3) as f32 * 0.9) + fi * 1.8).cos().abs().max(0.28);
        let sz = 4.6 + (i % 3) as f32 * 1.2;
        let col = if i % 2 == 0 {
            crate::theme::active_palette().semantic_info
        } else {
            crate::theme::active_palette().accent_secondary
        };
        let a = (74.0 + 36.0 * ((elapsed * 1.4 + fi).sin() * 0.5 + 0.5)) as u8;
        painter.circle_filled(p, sz * 1.8, with_alpha(col, a / 5));
        let fill = with_alpha(col, a);
        let lw = vec![
            p,
            p + vec2(-sz * 1.2 * flap, -sz * 0.85),
            p + vec2(-sz * 1.3 * flap, sz * 0.15),
            p + vec2(-sz * 0.2 * flap, sz * 0.25),
        ];
        let rw = vec![
            p,
            p + vec2(sz * 1.2 * flap, -sz * 0.85),
            p + vec2(sz * 1.3 * flap, sz * 0.15),
            p + vec2(sz * 0.2 * flap, sz * 0.25),
        ];
        painter.add(Shape::convex_polygon(lw, fill, Stroke::NONE));
        painter.add(Shape::convex_polygon(rw, fill, Stroke::NONE));
    }
}

/// Theme B 专属：深海星潮斜向丁达尔柔光柱。
fn draw_galaxy_abyss_beams(painter: &Painter, rect: Rect, elapsed: f32) {
    let beams: [(f32, f32, f32, Color32); 3] = [
        (0.26, -0.32, 14.0, Color32::from_rgb(0x3B, 0x82, 0xF6)),
        (0.54, -0.28, 16.0, Color32::from_rgb(0x38, 0xBD, 0xF8)),
        (0.78, -0.25, 12.0, Color32::from_rgb(0xEA, 0xB3, 0x64)),
    ];
    let w = rect.width().max(300.0);
    let h = rect.height().max(240.0);
    for (idx, (x_frac, slant, peak_a, col)) in beams.into_iter().enumerate() {
        let fi = idx as f32;
        let sway = (elapsed * (0.22 + fi * 0.06) + fi * 1.5).sin() * w * 0.02;
        let top_x = rect.left() + w * x_frac + sway;
        let hw = (w * 0.085).clamp(44.0, 140.0);
        let mut mesh = Mesh::default();
        let rows = 4usize;
        for r in 0..=rows {
            let v = r as f32 / rows as f32;
            let py = rect.top() + v * h;
            let cx = top_x + v * h * slant;
            let cur_hw = hw * (0.6 + v * 0.7);
            let env = (1.0 - v).powf(1.25) * (0.78 + 0.22 * (elapsed * 0.6 + fi).sin());
            let mid_a = (peak_a * env).round().clamp(0.0, 20.0) as u8;
            mesh.vertices.push(Vertex { pos: pos2(cx - cur_hw, py), uv: WHITE_UV, color: Color32::TRANSPARENT });
            mesh.vertices.push(Vertex { pos: pos2(cx, py), uv: WHITE_UV, color: with_alpha(col, mid_a) });
            mesh.vertices.push(Vertex { pos: pos2(cx + cur_hw, py), uv: WHITE_UV, color: Color32::TRANSPARENT });
        }
        for r in 0..rows {
            let r0 = (r * 3) as u32;
            let r1 = ((r + 1) * 3) as u32;
            mesh.add_triangle(r0, r0 + 1, r1 + 1);
            mesh.add_triangle(r0, r1 + 1, r1);
            mesh.add_triangle(r0 + 1, r0 + 2, r1 + 2);
            mesh.add_triangle(r0 + 1, r1 + 2, r1 + 1);
        }
        painter.add(Shape::mesh(mesh));
    }
}

/// Theme B 专属：柔和水波纹扩散晕。
fn draw_abyss_water_ripples(painter: &Painter, center: Pos2, min_side: f32, elapsed: f32) {
    let seafoam = Color32::from_rgb(0x38, 0xBD, 0xF8);
    let gold = Color32::from_rgb(0xEA, 0xB3, 0x64);
    for k in 0..3 {
        let phase = (elapsed * 0.14 + k as f32 / 3.0).fract();
        let rr = min_side * (0.14 + phase * 0.44);
        let alpha = ((1.0 - phase).powf(2.1) * 28.0).round() as u8;
        if alpha > 1 {
            let col = if k == 2 { gold } else { seafoam };
            painter.circle_stroke(center, rr, mk_stroke(1.1, with_alpha(col, alpha)));
        }
    }
}

/// Theme B 专属：晶莹深海微光气泡星尘（带左上月白高光泡壁）。
fn draw_galaxy_bubble(painter: &Painter, p: Pos2, r: f32, tint: Color32, alpha: u8) {
    let af = alpha as f32 / 255.0;
    painter.circle_filled(p, r, with_alpha(tint, (30.0 * af) as u8));
    painter.circle_stroke(
        p,
        r,
        mk_stroke(0.85, with_alpha(lerp_color(tint, Color32::from_rgb(0xE0, 0xF2, 0xFE), 0.5), (165.0 * af) as u8)),
    );
    painter.circle_filled(
        p + vec2(-r * 0.34, -r * 0.34),
        (r * 0.24).clamp(0.8, 2.0),
        Color32::from_rgba_unmultiplied(245, 251, 255, (230.0 * af) as u8),
    );
}

/// 在背景中层亮星中自动挑选 6–8 对邻近星体绘制 0.6px 极细星座/星潮连线（alpha 18..=30）。
fn draw_constellation_links(
    painter: &Painter,
    stars: &[(Pos2, f32, Color32)],
    rect: Rect,
    min_side: f32,
    theme: ThemeId,
) {
    if stars.len() < 4 {
        return;
    }
    let min_dist = (min_side * 0.065).max(32.0);
    let max_dist = (min_side * 0.215).clamp(85.0, 210.0);
    let safe_margin = 18.0;

    let mut candidates: Vec<(usize, usize, f32)> = Vec::new();
    for i in 0..stars.len() {
        let pi = stars[i].0;
        if pi.x < rect.left() + safe_margin
            || pi.x > rect.right() - safe_margin
            || pi.y < rect.top() + safe_margin
            || pi.y > rect.bottom() - safe_margin
        {
            continue;
        }
        for j in (i + 1)..stars.len() {
            let pj = stars[j].0;
            if pj.x < rect.left() + safe_margin
                || pj.x > rect.right() - safe_margin
                || pj.y < rect.top() + safe_margin
                || pj.y > rect.bottom() - safe_margin
            {
                continue;
            }
            let d = pi.distance(pj);
            if d >= min_dist && d <= max_dist {
                candidates.push((i, j, d));
            }
        }
    }
    candidates.sort_by(|a, b| a.2.partial_cmp(&b.2).unwrap_or(std::cmp::Ordering::Equal));

    let mut degree = vec![0u8; stars.len()];
    let mut drawn = 0usize;
    let target_pairs = 7usize;
    let base_tint = if theme == ThemeId::DeepSeekWhale {
        Color32::from_rgb(0x38, 0xBD, 0xF8)
    } else {
        crate::theme::active_palette().semantic_info
    };

    for (i, j, dist) in candidates {
        if drawn >= target_pairs {
            break;
        }
        if degree[i] >= 2 || degree[j] >= 2 {
            continue;
        }
        degree[i] += 1;
        degree[j] += 1;
        drawn += 1;

        let (pa, ta, ca) = stars[i];
        let (pb, tb, cb) = stars[j];
        let dist_fade = 1.0 - ((dist - min_dist) / (max_dist - min_dist).max(1.0)).clamp(0.0, 1.0);
        let avg_tw = (ta + tb) * 0.5;
        let alpha = (18.0 + (avg_tw * 0.65 + dist_fade * 0.35) * 12.0).clamp(18.0, 30.0) as u8;
        let link_col = lerp_color(lerp_color(ca, cb, 0.5), base_tint, 0.45);

        painter.line_segment([pa, pb], mk_stroke(0.6, with_alpha(link_col, alpha)));
        // 星座端点极淡微光锚晕
        let node_a = (alpha as f32 * 0.85) as u8;
        painter.circle_filled(pa, 2.3, with_alpha(link_col, node_a));
        painter.circle_filled(pb, 2.3, with_alpha(link_col, node_a));
    }
}

/// 双世界外圈仪轨：
/// - Theme A：缓慢旋转银色赤道天文刻度环（72 短刻度 + 12 方位长刻度 + 4 方位银白星芒）
/// - Theme B：双层海潮鎏金罗盘刻度环（海沫青主环 + 鎏金贝壳外环 + 12 方位鎏金珍珠点 + 4 方位鎏金罗盘星芒）
fn draw_astrolabe_equatorial_ring(
    painter: &Painter,
    rect: Rect,
    center: Pos2,
    min_side: f32,
    elapsed: f32,
    telemetry: &GalaxyTelemetry<'_>,
    theme: ThemeId,
) {
    let is_whale = theme == ThemeId::DeepSeekWhale;
    let base_r = (rect.width().min(rect.height()) * 0.478).max(min_side * 0.465);
    let breathe = 1.0 + (elapsed * 0.45).sin() * 0.004;
    let ring_r = base_r * breathe;
    let outer_r = ring_r * 1.036;

    let (default_accent, highlight_ring) = if is_whale {
        (Color32::from_rgb(0x38, 0xBD, 0xF8), Color32::from_rgb(0xEA, 0xB3, 0x64))
    } else {
        (crate::theme::active_palette().semantic_info, crate::theme::active_palette().specular_rim)
    };
    let accent = telemetry
        .focused_dim
        .map(|d| lerp_color(default_accent, d.themed_color(theme), 0.35))
        .unwrap_or(default_accent);

    // 双层主外圈
    painter.circle_stroke(center, ring_r, mk_stroke(0.85, with_alpha(accent, if is_whale { 26 } else { 18 })));
    painter.circle_stroke(
        center,
        outer_r,
        mk_stroke(if is_whale { 0.85 } else { 0.6 }, with_alpha(highlight_ring, if is_whale { 32 } else { 14 })),
    );

    // 缓慢旋转刻度（72 短刻度 + 12 方位长刻度 + 4 方位微星芒）
    let rot = elapsed * if is_whale { -0.022 } else { 0.026 };
    for i in 0..72 {
        let th = rot + (i as f32 / 72.0) * TAU;
        let is_cardinal = i % 18 == 0;
        let is_major = i % 6 == 0;

        let (in_len, out_len, width, alpha, col) = if is_cardinal {
            (
                7.8,
                9.5,
                1.1,
                if is_whale { 40_u8 } else { 26_u8 },
                if is_whale { highlight_ring } else { lerp_color(highlight_ring, accent, 0.35) },
            )
        } else if is_major {
            (
                5.5,
                6.4,
                0.95,
                if is_whale { 32_u8 } else { 23_u8 },
                if is_whale { highlight_ring } else { accent },
            )
        } else {
            (2.4, 2.8, 0.68, if is_whale { 20_u8 } else { 16_u8 }, accent)
        };

        let cos_t = th.cos();
        let sin_t = th.sin();
        let p0 = pos2(center.x + cos_t * (ring_r - in_len), center.y + sin_t * (ring_r - in_len));
        let p1 = pos2(center.x + cos_t * (ring_r + out_len), center.y + sin_t * (ring_r + out_len));
        painter.line_segment([p0, p1], mk_stroke(width, with_alpha(col, alpha)));

        if is_major && !is_cardinal {
            let dot_p = pos2(center.x + cos_t * (outer_r + 3.5), center.y + sin_t * (outer_r + 3.5));
            painter.circle_filled(dot_p, if is_whale { 1.75 } else { 1.35 }, with_alpha(highlight_ring, if is_whale { 36 } else { 22 }));
        }

        if is_cardinal {
            let star_p = pos2(
                center.x + cos_t * (outer_r + 8.5),
                center.y + sin_t * (outer_r + 8.5),
            );
            painter.circle_filled(star_p, 6.8, with_alpha(accent, if is_whale { 22 } else { 14 }));
            draw_vector_four_star(painter, star_p, 4.6, with_alpha(highlight_ring, if is_whale { 44 } else { 26 }));

            let arc_span = 0.15;
            draw_arc_polyline(
                painter,
                center,
                outer_r + 2.5,
                th - arc_span,
                th + arc_span,
                10,
                mk_stroke(1.0, with_alpha(if is_whale { highlight_ring } else { accent }, if is_whale { 34 } else { 20 })),
            );
        }
    }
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

fn draw_edge_vignette(painter: &Painter, rect: Rect, tp: ThemePalette) {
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
        let col = with_alpha(tp.bg_deep, alpha);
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

/// 真·双世界体积辉光星核：
/// - Theme A（墨曜蝶影）：月白 -> 极光青 -> 冰蓝 -> 薰衣草紫 26 层体积辉光 + 银色星盘刻线环
/// - Theme B（深海鲸歌）：月白 -> 海沫青 -> 钴蓝 -> 鎏金贝壳色 26 层体积辉光 + 双层鎏金海潮罗盘刻线环 + 柔和水波扩散晕
#[allow(clippy::too_many_arguments)]
fn draw_volumetric_core(
    painter: &Painter,
    center: Pos2,
    base_core_r: f32,
    min_side: f32,
    elapsed: f32,
    smooth_sessions: f32,
    telemetry: &GalaxyTelemetry<'_>,
    theme: ThemeId,
    tp: ThemePalette,
) {
    let is_whale = theme == ThemeId::DeepSeekWhale;
    let heartbeat = 1.0 + (elapsed * 2.1).sin() * 0.032 + (elapsed * 4.2).sin() * 0.012;
    let core_r = base_core_r * heartbeat;

    let (base_pri, base_mid, base_out, ring_accent) = if is_whale {
        (
            Color32::from_rgb(0x38, 0xBD, 0xF8), // 海沫青
            Color32::from_rgb(0x3B, 0x82, 0xF6), // 钴蓝
            Color32::from_rgb(0xEA, 0xB3, 0x64), // 鎏金贝壳色
            Color32::from_rgb(0xEA, 0xB3, 0x64),
        )
    } else {
        (
            crate::theme::active_palette().semantic_ok,
            crate::theme::active_palette().semantic_info,
            Color32::from_rgb(0x7C, 0x5C, 0xFA),
            crate::theme::active_palette().accent_secondary,
        )
    };

    let primary_glow = if !telemetry.online {
        crate::theme::active_palette().semantic_err
    } else if let Some(fdim) = telemetry.focused_dim {
        lerp_color(base_pri, fdim.themed_color(theme), 0.45)
    } else {
        base_pri
    };
    let mid_glow = if telemetry.online {
        base_mid
    } else {
        Color32::from_rgb(0xFB, 0x92, 0x3C)
    };
    let outer_glow = if telemetry.online {
        base_out
    } else {
        Color32::from_rgb(0x99, 0x1B, 0x1B)
    };
    let moon_white = Color32::from_rgb(0xF2, 0xF8, 0xFF);

    // 1. 26 层平滑指数衰减体积辉光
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

    // 1b. 3 条极柔和慢旋日冕 / 海潮流光弧丝
    for c in 0..3 {
        let fc = c as f32;
        let breath = (elapsed * 1.35 + fc * 2.094).sin();
        let speed = match c {
            0 => 0.22,
            1 => -0.17,
            _ => 0.13,
        };
        let start_a = elapsed * speed + fc * (TAU / 3.0) + 0.35;
        let sweep = 1.45 + 0.22 * fc;
        let base_corona_r = core_r * (1.16 + 0.17 * fc + 0.065 * breath);
        let filament_col = match c {
            0 => lerp_color(moon_white, primary_glow, 0.55),
            1 => lerp_color(primary_glow, mid_glow, 0.55),
            _ => lerp_color(mid_glow, outer_glow, 0.55),
        };
        let segs = 22;
        let mut prev_p: Option<Pos2> = None;
        for s in 0..=segs {
            let u = s as f32 / segs as f32;
            let a = start_a + sweep * u;
            let ripple = (u * PI).sin() * (core_r * 0.11 * (1.0 + 0.35 * breath))
                + (u * TAU * 1.5 + elapsed * 0.9 + fc).sin() * (core_r * 0.028);
            let rr = base_corona_r + ripple;
            let pt = pos2(center.x + a.cos() * rr, center.y + a.sin() * rr);
            if let Some(pp) = prev_p {
                let fade = (u * PI).sin().powf(1.35);
                let halo_a = (fade * (16.0 + 5.0 * (breath * 0.5 + 0.5))) as u8;
                let core_a = (fade * (42.0 + 12.0 * (breath * 0.5 + 0.5))) as u8;
                if halo_a > 0 {
                    painter.line_segment([pp, pt], mk_stroke(4.6, with_alpha(filament_col, halo_a)));
                }
                if core_a > 0 {
                    painter.line_segment([pp, pt], mk_stroke(1.25, with_alpha(filament_col, core_a)));
                }
            }
            prev_p = Some(pt);
        }
    }

    // 2. 柔和心跳呼吸光波 / 深海水波扩散涟漪
    let pulse_count = if is_whale { 3 } else { 2 };
    for k in 0..pulse_count {
        let phase = (elapsed * 0.24 + k as f32 / pulse_count as f32).fract();
        let pulse_r = core_r * 1.15 + phase * min_side * 0.28;
        let a = ((1.0 - phase).powf(2.2) * 48.0) as u8;
        if a > 1 {
            let pcol = if is_whale && k == 2 {
                ring_accent
            } else {
                primary_glow
            };
            painter.circle_stroke(
                center,
                pulse_r,
                mk_stroke(1.15, with_alpha(pcol, a)),
            );
        }
    }

    // 3. 精细双层反向慢旋星盘 / 鎏金海潮罗盘刻线环
    let outer_ring_r = core_r * 1.54;
    let inner_ring_r = core_r * 1.24;

    painter.circle_stroke(
        center,
        outer_ring_r,
        mk_stroke(0.9, with_alpha(if is_whale { ring_accent } else { mid_glow }, if is_whale { 74 } else { 48 })),
    );
    let rot_cw = elapsed * 0.14;
    for i in 0..36 {
        let th = rot_cw + (i as f32 / 36.0) * TAU;
        let major = i % 9 == 0;
        let r0 = outer_ring_r - if major { 4.5 } else { 2.2 };
        let r1 = outer_ring_r + if major { 5.0 } else { 2.4 };
        let p0 = pos2(center.x + th.cos() * r0, center.y + th.sin() * r0);
        let p1 = pos2(center.x + th.cos() * r1, center.y + th.sin() * r1);
        let major_col = if is_whale { ring_accent } else { moon_white };
        painter.line_segment(
            [p0, p1],
            mk_stroke(
                if major { 1.35 } else { 0.8 },
                with_alpha(if major { major_col } else { primary_glow }, if major { 172 } else { 76 }),
            ),
        );
        if major {
            let star_pos = pos2(
                center.x + th.cos() * (outer_ring_r + 8.5),
                center.y + th.sin() * (outer_ring_r + 8.5),
            );
            draw_vector_four_star(
                painter,
                star_pos,
                4.2,
                with_alpha(if is_whale { ring_accent } else { primary_glow }, 200),
            );
        }
    }

    // 内圈逆时针慢旋虚线弧段（18 段精致弧）
    let rot_ccw = -elapsed * 0.21;
    for i in 0..18 {
        let a0 = rot_ccw + (i as f32 / 18.0) * TAU;
        let a1 = a0 + (TAU / 18.0) * 0.56;
        let col = if i % 3 == 0 {
            with_alpha(ring_accent, 146)
        } else {
            with_alpha(primary_glow, 84)
        };
        draw_arc_polyline(painter, center, inner_ring_r, a0, a1, 6, mk_stroke(1.15, col));
    }

    // 4. 双世界暗玻璃晶芯（Theme A 墨曜蓝黑 / Theme B 深海蓝宝）
    painter.circle_filled(
        center,
        core_r * 0.96,
        with_alpha(tp.bg_card, 224),
    );
    painter.circle_filled(
        center + vec2(-core_r * 0.16, -core_r * 0.22),
        core_r * 0.62,
        with_alpha(primary_glow, 24),
    );
    painter.circle_stroke(
        center,
        core_r * 0.96,
        mk_stroke(1.5, with_alpha(if is_whale { ring_accent } else { primary_glow }, 185)),
    );
    painter.circle_stroke(
        center,
        core_r * 0.88,
        mk_stroke(0.8, with_alpha(moon_white, 64)),
    );

    // 5. 中心纯净极简排版
    painter.text(
        center + vec2(0.0, -core_r * 0.42),
        Align2::CENTER_CENTER,
        "AgentSoul",
        FontId::proportional(11.0),
        with_alpha(tp.text_primary, 236),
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
            crate::theme::active_palette().semantic_err
        },
    );

    // 底部矢量微点 + 简短状态词
    let sub_y = center.y + core_r * 0.48;
    let pulse_dot = 0.55 + 0.45 * (elapsed * 3.0).sin().abs();
    let dot_col = if telemetry.online {
        primary_glow
    } else {
        crate::theme::active_palette().semantic_err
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
        FontId::proportional(11.0),
        with_alpha(tp.text_secondary, 224),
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

    // 3. 立体球面光照天体本体（深空背光底 + 多层偏心漫反射 + 右下暗部弧影 + 边缘大气反光 + 左上月白球面高光）
    let body_a = (246.0 * dim_factor) as u8;
    let void_shade = lerp_color(Color32::from_rgb(0x06, 0x0A, 0x15), col, 0.24);
    let mid_shade = lerp_color(Color32::from_rgb(0x0D, 0x16, 0x2A), col, 0.62);
    painter.circle_filled(pos, r, with_alpha(void_shade, body_a));
    // 主漫反射亮面（向左上方光轴偏移）
    painter.circle_filled(
        pos + vec2(-r * 0.11, -r * 0.11),
        r * 0.89,
        with_alpha(mid_shade, (226.0 * dim_factor) as u8),
    );
    painter.circle_filled(
        pos + vec2(-r * 0.18, -r * 0.19),
        r * 0.76,
        with_alpha(col, (224.0 * dim_factor) as u8),
    );
    // 右下侧暗部弧影（模拟真实球体背光面 terminator 弧影）
    for layer in 0..3 {
        let lf = layer as f32 / 2.0;
        let sh_r = r * (0.94 - lf * 0.08);
        let sh_w = r * (0.28 - lf * 0.06);
        let sh_a = ((66.0 - lf * 16.0) * dim_factor) as u8;
        draw_arc_polyline(
            painter,
            pos + vec2(r * 0.04, r * 0.04),
            sh_r - sh_w * 0.42,
            -0.08 + lf * 0.12,
            1.66 - lf * 0.12,
            14,
            mk_stroke(sh_w.max(1.2), Color32::from_rgba_unmultiplied(4, 7, 15, sh_a)),
        );
    }
    // 右下侧极淡大气反射缘光（rim bounce light，托出球体轮廓）
    draw_arc_polyline(
        painter,
        pos,
        r * 0.94,
        0.22,
        1.32,
        12,
        mk_stroke(1.15, with_alpha(lerp_color(col, crate::theme::active_palette().specular_rim, 0.35), (56.0 * dim_factor) as u8)),
    );
    // 左上方偏移柔和球面高光（双层月白 specular highlight）
    let spec_soft_c = pos + vec2(-r * 0.30, -r * 0.30);
    painter.circle_filled(
        spec_soft_c,
        r * 0.46,
        with_alpha(lerp_color(col, crate::theme::active_palette().specular_rim, 0.62), (165.0 * dim_factor) as u8),
    );
    painter.circle_filled(
        pos + vec2(-r * 0.35, -r * 0.35),
        (r * 0.25).max(1.8),
        Color32::from_rgba_unmultiplied(245, 250, 255, (218.0 * dim_factor) as u8),
    );
    painter.circle_filled(
        pos + vec2(-r * 0.39, -r * 0.39),
        (r * 0.11).max(1.1),
        Color32::from_rgba_unmultiplied(255, 255, 255, (245.0 * dim_factor) as u8),
    );
    // 左上球缘月白大气高光弧
    draw_arc_polyline(
        painter,
        pos,
        r * 0.92,
        PI * 1.04,
        PI * 1.46,
        12,
        mk_stroke(1.15, Color32::from_rgba_unmultiplied(244, 250, 255, (148.0 * dim_factor) as u8)),
    );
    // 外缘柔光玻璃廓线
    painter.circle_stroke(
        pos,
        r,
        mk_stroke(0.95, with_alpha(Color32::from_rgb(0xE8, 0xF4, 0xFF), (92.0 * dim_factor) as u8)),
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

/// 估算中英文混排文本视觉宽度，避免胶囊标签过宽或文字裁切。
fn estimate_text_visual_width(text: &str, font_scale: f32) -> f32 {
    let mut units = 0.0_f32;
    for ch in text.chars() {
        if ch.is_ascii() {
            units += 6.6;
        } else {
            units += 11.4;
        }
    }
    units * font_scale
}

/// 智能防重叠毛玻璃胶囊标签排斥解算器：沿径向外偏 + 避让星核 + 6 轮两两排斥，在 1280x760 与 1920x1080 均零重叠零裁切。
fn solve_label_layouts(
    items: &[SatelliteRenderItem],
    center: Pos2,
    core_r: f32,
    bounds: Rect,
    zoom: f32,
    has_hmm: bool,
) -> Vec<LabelLayout> {
    let mut layouts = Vec::with_capacity(items.len());
    let top_safe = bounds.top() + 106.0;
    let bottom_safe = bounds.bottom() - if has_hmm { 104.0 } else { 64.0 };
    let left_safe = bounds.left() + 18.0;
    let drawer_reserve = if zoom > 0.04 { 344.0 * zoom } else { 0.0 };
    let right_safe = (bounds.right() - 18.0 - drawer_reserve).max(left_safe + 180.0);

    for (idx, it) in items.iter().enumerate() {
        let active = it.is_focused || it.is_hovered;
        let text = if active {
            it.dim.label()
        } else {
            it.dim.short_zh()
        };
        let font_scale = if active { 1.03 } else { 0.96 };
        let pill_w = (estimate_text_visual_width(text, font_scale) + 32.0).clamp(78.0, 162.0);
        let pill_h = 25.0;

        // 沿星核 -> 星球径向方向向外偏移放置，天然远离星核与内层轨道
        let mut radial = it.proj.pos - center;
        let len = radial.length();
        if len > 1.0 {
            radial /= len;
        } else {
            radial = vec2(0.0, 1.0);
        }
        let offset_x = radial.x * (it.sat_radius + pill_w * 0.36 + 11.0);
        let offset_y = if radial.y >= -0.14 {
            it.sat_radius + 21.0
        } else {
            -(it.sat_radius + 21.0)
        };
        let mut c = pos2(it.proj.pos.x + offset_x, it.proj.pos.y + offset_y);
        c.x = c.x.clamp(
            left_safe + pill_w * 0.5,
            (right_safe - pill_w * 0.5).max(left_safe + pill_w * 0.5),
        );
        c.y = c.y.clamp(
            top_safe + pill_h * 0.5,
            (bottom_safe - pill_h * 0.5).max(top_safe + pill_h * 0.5),
        );

        layouts.push(LabelLayout {
            idx,
            rect: Rect::from_center_size(c, vec2(pill_w, pill_h)),
        });
    }

    // 6 轮两两 AABB 碰撞排斥 + 星核避让求解
    let pad_x = 10.0;
    let pad_y = 9.0;
    let core_guard_r = core_r * 1.56;
    for _ in 0..6 {
        // 排斥侵入中心星核区域的标签
        for lay in &mut layouts {
            let delta = lay.rect.center() - center;
            let d = delta.length();
            if d < core_guard_r {
                let push_dir = if d > 1.0 {
                    delta / d
                } else {
                    vec2(0.0, 1.0)
                };
                let push = (core_guard_r - d).min(24.0);
                lay.rect = lay.rect.translate(push_dir * push);
            }
        }
        for i in 0..layouts.len() {
            for j in (i + 1)..layouts.len() {
                let ra = layouts[i].rect.expand2(vec2(pad_x * 0.5, pad_y * 0.5));
                let rb = layouts[j].rect.expand2(vec2(pad_x * 0.5, pad_y * 0.5));
                if ra.intersects(rb) {
                    let overlap_x = ra.right().min(rb.right()) - ra.left().max(rb.left());
                    let overlap_y = ra.bottom().min(rb.bottom()) - ra.top().max(rb.top());
                    let dy = (overlap_y * 0.56 + 2.5).min(20.0);
                    let dx = (overlap_x * 0.14).min(8.0);
                    if layouts[i].rect.center().y <= layouts[j].rect.center().y {
                        layouts[i].rect = layouts[i].rect.translate(vec2(0.0, -dy));
                        layouts[j].rect = layouts[j].rect.translate(vec2(0.0, dy));
                    } else {
                        layouts[i].rect = layouts[i].rect.translate(vec2(0.0, dy));
                        layouts[j].rect = layouts[j].rect.translate(vec2(0.0, -dy));
                    }
                    if layouts[i].rect.center().x <= layouts[j].rect.center().x {
                        layouts[i].rect = layouts[i].rect.translate(vec2(-dx, 0.0));
                        layouts[j].rect = layouts[j].rect.translate(vec2(dx, 0.0));
                    } else {
                        layouts[i].rect = layouts[i].rect.translate(vec2(dx, 0.0));
                        layouts[j].rect = layouts[j].rect.translate(vec2(-dx, 0.0));
                    }
                    for k in [i, j] {
                        let w = layouts[k].rect.width();
                        let h = layouts[k].rect.height();
                        let mut c = layouts[k].rect.center();
                        c.x = c.x.clamp(
                            left_safe + w * 0.5,
                            (right_safe - w * 0.5).max(left_safe + w * 0.5),
                        );
                        c.y = c.y.clamp(
                            top_safe + h * 0.5,
                            (bottom_safe - h * 0.5).max(top_safe + h * 0.5),
                        );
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
    tp: ThemePalette,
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
        (198.0 * dim_factor) as u8
    };
    let border_a = if active {
        214_u8
    } else {
        (102.0 * dim_factor) as u8
    };
    painter.rect_filled(
        label_rect,
        CornerRadius::same(12),
        with_alpha(tp.bg_card, bg_a),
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
            tp.text_primary
        } else {
            with_alpha(tp.text_secondary, (235.0 * dim_factor) as u8)
        },
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_corner_hud(
    painter: &Painter,
    rect: Rect,
    elapsed: f32,
    t: &GalaxyTelemetry<'_>,
    zoom: f32,
    theme: ThemeId,
    tp: ThemePalette,
) {
    let is_whale = theme == ThemeId::DeepSeekWhale;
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

    // 左上角高定暗玻璃 HUD：Core & Kernel & 墨录统计（1280x760 与 1920x1080 响应式留白与比例）
    let side_pad = if rect.width() >= 1600.0 { 22.0 } else { 16.0 };
    let top_pad = if rect.height() >= 900.0 { 18.0 } else { 14.0 };
    let tl_w = (rect.width() * 0.255).clamp(296.0, 356.0).min((rect.width() * 0.34).max(240.0));
    let tl = Rect::from_min_size(rect.left_top() + vec2(side_pad, top_pad), vec2(tl_w, 82.0));
    let core_accent = if t.online {
        if is_whale {
            Color32::from_rgb(0x38, 0xBD, 0xF8)
        } else {
            crate::theme::active_palette().semantic_ok
        }
    } else {
        crate::theme::active_palette().semantic_err
    };
    draw_aurora_glass_card(painter, tl, core_accent, 224, tp);

    // 矢量呼吸灯（绝不使用易乱码圆点字符）
    let pulse = 0.55 + 0.45 * (elapsed * 3.0).sin().abs();
    let dot_c = pos2(tl.left() + 18.0, tl.top() + 21.0);
    painter.circle_filled(dot_c, 6.8, with_alpha(core_accent, (pulse * 58.0) as u8));
    painter.circle_filled(dot_c, 3.3, core_accent);
    painter.circle_filled(dot_c + vec2(-0.9, -0.9), 1.1, tp.text_primary);

    let core_title = if is_whale { "深海星潮核心" } else { "墨曜核心" };
    painter.text(
        tl.left_top() + vec2(29.0, 13.0),
        Align2::LEFT_TOP,
        format!(
            "{core_title} {}",
            h.and_then(|x| x.version.as_deref()).unwrap_or("v4")
        ),
        FontId::proportional(12.5),
        tp.text_primary,
    );

    // 右侧微延迟徽章
    let lat_txt = t
        .latency_ms
        .map(|m| format!("{m} ms"))
        .unwrap_or_else(|| if t.online { "在线".into() } else { "离线".into() });
    let badge_r = Rect::from_min_size(pos2(tl.right() - 76.0, tl.top() + 11.0), vec2(62.0, 20.0));
    painter.rect_filled(badge_r, CornerRadius::same(10), with_alpha(core_accent, 28));
    painter.rect_stroke(
        badge_r,
        CornerRadius::same(10),
        mk_stroke(0.9, with_alpha(core_accent, 128)),
        StrokeKind::Inside,
    );
    painter.text(
        badge_r.center(),
        Align2::CENTER_CENTER,
        lat_txt,
        FontId::proportional(11.0),
        core_accent,
    );

    let line2_budget = ((tl.width() - 28.0) / 8.8).floor().max(22.0) as usize;
    let line2_raw = format!("实时会话 {sessions} · {kernel_txt}{ledger_suffix}");
    painter.text(
        tl.left_top() + vec2(14.0, 38.0),
        Align2::LEFT_TOP,
        truncate_chars(&line2_raw, line2_budget),
        FontId::proportional(11.0),
        tp.text_secondary,
    );
    painter.text(
        tl.left_top() + vec2(14.0, 59.0),
        Align2::LEFT_TOP,
        "悬停星球查实时指标 · 点击聚焦六层抽屉",
        FontId::proportional(11.0),
        tp.text_muted,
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
        let tr_w = (rect.width() * 0.235).clamp(278.0, 336.0).min((rect.width() * 0.34).max(230.0));
        let tr = Rect::from_min_size(
            pos2(rect.right() - tr_w - side_pad, rect.top() + top_pad),
            vec2(tr_w, 82.0),
        );
        let accent = if is_whale {
            if conn_n > 0 {
                Color32::from_rgb(0x3B, 0x82, 0xF6)
            } else {
                Color32::from_rgb(0xEA, 0xB3, 0x64)
            }
        } else if conn_n > 0 {
            crate::theme::active_palette().semantic_info
        } else {
            crate::theme::active_palette().accent_secondary
        };
        draw_aurora_glass_card(painter, tr, accent, (224.0 * tr_vis) as u8, tp);

        let llm_col = if llm_ok {
            if is_whale {
                Color32::from_rgb(0x38, 0xBD, 0xF8)
            } else {
                crate::theme::active_palette().semantic_ok
            }
        } else {
            crate::theme::active_palette().semantic_warn
        };
        let ldot = pos2(tr.left() + 18.0, tr.top() + 21.0);
        painter.circle_filled(ldot, 6.0, with_alpha(llm_col, (pulse * 48.0 * tr_vis) as u8));
        painter.circle_filled(ldot, 3.2, with_alpha(llm_col, (238.0 * tr_vis) as u8));
        let model_max = ((tr.width() - 110.0) / 7.2).floor().max(12.0) as usize;
        painter.text(
            tr.left_top() + vec2(29.0, 13.0),
            Align2::LEFT_TOP,
            format!(
                "LLM: {} ({})",
                truncate_chars(model_txt, model_max),
                if llm_ok { "可用" } else { "待检查" }
            ),
            FontId::proportional(12.5),
            with_alpha(llm_col, (245.0 * tr_vis) as u8),
        );
        painter.text(
            tr.left_top() + vec2(14.0, 38.0),
            Align2::LEFT_TOP,
            format!("宿主管线: 控制接入 {conn_n} · 本地安装 {inst_n}"),
            FontId::proportional(11.0),
            with_alpha(tp.text_primary, (236.0 * tr_vis) as u8),
        );
        let fed_txt = h
            .and_then(|x| x.federation.as_ref())
            .map(|f| format!("联邦星网: {} 在线 / {} 节点", f.online, f.peers))
            .unwrap_or_else(|| "联邦星网: 状态同步中".into());
        painter.text(
            tr.left_top() + vec2(14.0, 59.0),
            Align2::LEFT_TOP,
            fed_txt,
            FontId::proportional(11.0),
            with_alpha(tp.text_secondary, (220.0 * tr_vis) as u8),
        );
    }
}

/// 底部上方「HMM 图脉冲 · Top-1 主动联想」微光浮窗胶囊（双世界色板无缝自适应）。
#[allow(clippy::too_many_arguments)]
fn draw_hmm_pulse_capsule(
    painter: &Painter,
    bounds: Rect,
    anchor_x: f32,
    elapsed: f32,
    title: &str,
    theme: ThemeId,
    tp: ThemePalette,
) {
    let is_whale = theme == ThemeId::DeepSeekWhale;
    let max_cap_w = if bounds.width() >= 1600.0 {
        640.0_f32
    } else {
        560.0_f32
    }
    .min((bounds.width() - 48.0).max(260.0));
    let max_title_chars = ((max_cap_w - 166.0) / 11.4).floor().clamp(16.0, 46.0) as usize;
    let trimmed = truncate_chars(title, max_title_chars);
    let text_w = estimate_text_visual_width(&trimmed, 1.0);
    let content_w = (text_w + 158.0).clamp(268.0, max_cap_w);
    let cx = anchor_x.clamp(
        bounds.left() + content_w * 0.5 + 18.0,
        (bounds.right() - content_w * 0.5 - 18.0).max(bounds.left() + content_w * 0.5 + 18.0),
    );
    let capsule = Rect::from_center_size(pos2(cx, bounds.bottom() - 28.0), vec2(content_w, 34.0));

    let (cap_accent, scan_col) = if is_whale {
        (Color32::from_rgb(0x3B, 0x82, 0xF6), Color32::from_rgb(0xEA, 0xB3, 0x64))
    } else {
        (crate::theme::active_palette().accent_secondary, crate::theme::active_palette().semantic_ok)
    };
    draw_aurora_glass_card(painter, capsule, cap_accent, 230, tp);

    // 顶部柔和流光扫过细丝（双层辉光 + 芯线，自然穿行）
    let scan_t = (elapsed * 0.30).fract();
    let track_l = capsule.left() + 18.0;
    let track_r = capsule.right() - 18.0;
    let span = (track_r - track_l - 48.0).max(12.0);
    let sx0 = track_l + span * scan_t;
    let sx1 = sx0 + 48.0;
    let sm = (sx0 + sx1) * 0.5;
    let top_y = capsule.top() + 1.0;
    painter.line_segment(
        [pos2(sx0, top_y), pos2(sx1, top_y)],
        mk_stroke(3.2, with_alpha(scan_col, 40)),
    );
    painter.line_segment(
        [pos2(sx0 + 6.0, top_y), pos2(sx1 - 6.0, top_y)],
        mk_stroke(1.25, with_alpha(scan_col, 182)),
    );
    painter.circle_filled(pos2(sm, top_y), 2.0, with_alpha(tp.text_primary, 175));

    // 左侧矢量脉冲星芒图标
    let icon_c = pos2(capsule.left() + 19.0, capsule.center().y);
    let pulse = 0.65 + 0.35 * (elapsed * 3.6).sin().abs();
    painter.circle_filled(icon_c, 8.2, with_alpha(cap_accent, (pulse * 58.0) as u8));
    draw_vector_four_star(painter, icon_c, 5.4, scan_col);

    // 标签胶囊
    let tag_r = Rect::from_min_size(
        pos2(capsule.left() + 31.0, capsule.center().y - 9.5),
        vec2(96.0, 19.0),
    );
    painter.rect_filled(tag_r, CornerRadius::same(9), with_alpha(cap_accent, 46));
    painter.rect_stroke(
        tag_r,
        CornerRadius::same(9),
        mk_stroke(0.85, with_alpha(cap_accent, 145)),
        StrokeKind::Inside,
    );
    painter.text(
        tag_r.center(),
        Align2::CENTER_CENTER,
        "HMM 主动联想",
        FontId::proportional(11.0),
        tp.text_primary,
    );

    painter.text(
        pos2(tag_r.right() + 10.0, capsule.center().y),
        Align2::LEFT_CENTER,
        trimmed,
        FontId::proportional(11.0),
        tp.text_primary,
    );
}

fn draw_aurora_glass_card(
    painter: &Painter,
    rect: Rect,
    accent: Color32,
    bg_alpha: u8,
    tp: ThemePalette,
) {
    let alpha_scale = bg_alpha as f32 / 255.0;
    // 1. 双层深空/深海投影（外软投影 + 内紧贴投影）
    painter.rect_filled(
        rect.expand2(vec2(3.5, 4.0)).translate(vec2(0.0, 3.5)),
        CornerRadius::same(16),
        with_alpha(tp.bg_deep, (78.0 * alpha_scale) as u8),
    );
    painter.rect_filled(
        rect.expand(1.5).translate(vec2(0.0, 1.5)),
        CornerRadius::same(14),
        with_alpha(tp.bg_deep, (114.0 * alpha_scale) as u8),
    );

    // 2. 基础暗玻璃圆角底 + 双层微渐变面（自动切换墨曜蓝黑 / 深海午夜蓝宝）
    painter.rect_filled(rect, CornerRadius::same(13), with_alpha(tp.bg_card, bg_alpha));

    if rect.width() > 20.0 && rect.height() > 16.0 {
        let inner = rect.shrink(2.0);
        let top_tint = lerp_color(tp.bg_elevated, accent, 0.14);
        let mid_tint = tp.bg_card;
        let bot_tint = tp.bg_input;
        let top_c = with_alpha(top_tint, (94.0 * alpha_scale) as u8);
        let mid_c = with_alpha(mid_tint, (34.0 * alpha_scale) as u8);
        let bot_c = with_alpha(bot_tint, (70.0 * alpha_scale) as u8);
        let ym = inner.top() + inner.height() * 0.44;

        let mut grad = Mesh::default();
        grad.vertices.push(Vertex { pos: inner.left_top(), uv: WHITE_UV, color: top_c });
        grad.vertices.push(Vertex { pos: inner.right_top(), uv: WHITE_UV, color: top_c });
        grad.vertices.push(Vertex { pos: pos2(inner.left(), ym), uv: WHITE_UV, color: mid_c });
        grad.vertices.push(Vertex { pos: pos2(inner.right(), ym), uv: WHITE_UV, color: mid_c });
        grad.vertices.push(Vertex { pos: inner.left_bottom(), uv: WHITE_UV, color: bot_c });
        grad.vertices.push(Vertex { pos: inner.right_bottom(), uv: WHITE_UV, color: bot_c });
        grad.add_triangle(0, 1, 3);
        grad.add_triangle(0, 3, 2);
        grad.add_triangle(2, 3, 5);
        grad.add_triangle(2, 5, 4);
        painter.add(Shape::mesh(grad));

        // 顶部柔和极光/海潮溢光渐变带（中心淡晕向两端消散）
        let inset = (rect.width() * 0.10).clamp(12.0, 34.0);
        let x0 = rect.left() + inset;
        let xm = rect.center().x;
        let x1 = rect.right() - inset;
        let y_top = rect.top() + 1.0;
        let y_bot = (y_top + (rect.height() * 0.24).clamp(6.0, 18.0)).min(rect.bottom() - 2.0);
        let c_edge = Color32::TRANSPARENT;
        let c_mid = with_alpha(accent, (32.0 * alpha_scale) as u8);
        let mut shimmer = Mesh::default();
        shimmer.vertices.push(Vertex { pos: pos2(x0, y_top), uv: WHITE_UV, color: c_edge });
        shimmer.vertices.push(Vertex { pos: pos2(xm, y_top), uv: WHITE_UV, color: c_mid });
        shimmer.vertices.push(Vertex { pos: pos2(x1, y_top), uv: WHITE_UV, color: c_edge });
        shimmer.vertices.push(Vertex { pos: pos2(x0, y_bot), uv: WHITE_UV, color: c_edge });
        shimmer.vertices.push(Vertex { pos: pos2(xm, y_bot), uv: WHITE_UV, color: c_edge });
        shimmer.vertices.push(Vertex { pos: pos2(x1, y_bot), uv: WHITE_UV, color: c_edge });
        shimmer.add_triangle(0, 1, 4);
        shimmer.add_triangle(0, 4, 3);
        shimmer.add_triangle(1, 2, 5);
        shimmer.add_triangle(1, 5, 4);
        painter.add(Shape::mesh(shimmer));

        // 顶部细腻流光细丝
        let silk_l = x0 + (xm - x0) * 0.14;
        let silk_r = x1 - (x1 - xm) * 0.14;
        painter.line_segment(
            [pos2(silk_l, y_top), pos2(silk_r, y_top)],
            mk_stroke(2.4, with_alpha(accent, (48.0 * alpha_scale) as u8)),
        );
        let silk_core = lerp_color(tp.text_primary, accent, 0.42);
        painter.line_segment(
            [pos2(silk_l + 8.0, y_top), pos2(silk_r - 8.0, y_top)],
            mk_stroke(1.0, with_alpha(silk_core, (165.0 * alpha_scale) as u8)),
        );
    }

    // 3. 1px 外玻璃描边 + 0.75px 极细内高光描边
    painter.rect_stroke(
        rect,
        CornerRadius::same(13),
        mk_stroke(1.0, with_alpha(accent, (124.0 * alpha_scale) as u8)),
        StrokeKind::Inside,
    );
    if rect.width() > 8.0 && rect.height() > 8.0 {
        painter.rect_stroke(
            rect.shrink(1.0),
            CornerRadius::same(12),
            mk_stroke(0.75, with_alpha(tp.text_primary, (20.0 * alpha_scale) as u8)),
            StrokeKind::Inside,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_satellite_tooltip(
    painter: &Painter,
    bounds: Rect,
    anchor: Pos2,
    dim: GalaxyDimension,
    accent: Color32,
    level_tag: &str,
    t: &GalaxyTelemetry<'_>,
    tp: ThemePalette,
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

    draw_aurora_glass_card(painter, r, accent, 236, tp);
    painter.text(
        r.left_top() + vec2(14.0, 12.0),
        Align2::LEFT_TOP,
        dim.label(),
        FontId::proportional(12.5),
        accent,
    );

    let badge = Rect::from_min_size(pos2(r.right() - 62.0, r.top() + 10.0), vec2(48.0, 19.0));
    painter.rect_filled(badge, CornerRadius::same(9), with_alpha(accent, 34));
    painter.text(
        badge.center(),
        Align2::CENTER_CENTER,
        level_tag,
        FontId::proportional(11.0),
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
            tp.text_secondary,
        );
        painter.text(
            pos2(r.right() - 14.0, row_y),
            Align2::RIGHT_TOP,
            truncate_chars(v, 18),
            FontId::proportional(11.0),
            tp.text_primary,
        );
    }
}

fn draw_core_tooltip(
    painter: &Painter,
    bounds: Rect,
    center: Pos2,
    core_r: f32,
    t: &GalaxyTelemetry<'_>,
    theme: ThemeId,
    tp: ThemePalette,
) {
    let accent = if theme == ThemeId::DeepSeekWhale {
        Color32::from_rgb(0x38, 0xBD, 0xF8)
    } else {
        crate::theme::active_palette().semantic_ok
    };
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
    draw_aurora_glass_card(painter, r, accent, 236, tp);
    painter.text(
        r.left_top() + vec2(14.0, 12.0),
        Align2::LEFT_TOP,
        "AgentSoul Core 实时遥测",
        FontId::proportional(12.5),
        accent,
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
        FontId::proportional(11.0),
        tp.text_primary,
    );
    painter.text(
        r.left_top() + vec2(14.0, 56.0),
        Align2::LEFT_TOP,
        format!("Rust Kernel 内存占用: {k_rss}"),
        FontId::proportional(11.0),
        tp.text_secondary,
    );
    painter.text(
        r.left_top() + vec2(14.0, 76.0),
        Align2::LEFT_TOP,
        format!(
            "数据目录尾段: {}",
            h.and_then(|x| x.data_dir_tail.as_deref()).unwrap_or("--")
        ),
        FontId::proportional(11.0),
        tp.text_muted,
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

    #[test]
    fn test_galaxy_stage_headless_1280x760_and_1920x1080() {
        let ctx = egui::Context::default();
        for (w, h) in [(1280.0_f32, 760.0_f32), (1920.0_f32, 1080.0_f32)] {
            let mut raw = egui::RawInput::default();
            raw.screen_rect = Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(w, h)));
            let tel = GalaxyTelemetry {
                online: true,
                latency_ms: Some(14),
                health: None,
                status: None,
                harnesses: None,
                nebula_bg: None,
                focused_dim: Some(GalaxyDimension::Echo),
                camera_zoom: 0.85,
                ledger_total: Some(823),
                hmm_top_title: Some("星系与主动记忆联调阶段进展"),
            };
            let out = ctx.run(raw, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = render_galaxy_stage(ui, 3.25, 42.0, &tel);
                });
            });
            assert!(
                !out.shapes.is_empty(),
                "分辨率 {w}x{h} 无头渲染星系舞台应产出有效图元"
            );
        }
    }

    #[test]
    fn test_dual_theme_galaxy_headless_zero_overlap_and_no_tofu() {
        use crate::theme::set_active_theme;
        use crate::ui_kit::check_text_no_tofu_symbols;

        // 1. 双主题维度色板区分与文案零豆腐块校验
        for dim in GalaxyDimension::ALL {
            assert!(check_text_no_tofu_symbols(dim.label()));
            assert!(check_text_no_tofu_symbols(dim.short_zh()));
        }
        for label in [
            "墨曜核心 v4",
            "深海星潮核心 v4",
            "HMM 主动联想",
            "活跃会话",
            "Core 离线",
            "悬停星球查实时指标 · 点击聚焦六层抽屉",
        ] {
            assert!(check_text_no_tofu_symbols(label));
        }
        assert_ne!(
            GalaxyDimension::Capability.themed_color(ThemeId::AstralLiquidGlass),
            GalaxyDimension::Capability.themed_color(ThemeId::DeepSeekWhale),
            "双主题应具备鲜明独立色阶"
        );

        // 2. 双主题 × (1280x760 & 1920x1080) 无头渲染 + 6 颗维度标签严格零重叠校验
        let ctx = egui::Context::default();
        for theme in ThemeId::ALL {
            set_active_theme(theme);
            for (w, h) in [(1280.0_f32, 760.0_f32), (1920.0_f32, 1080.0_f32)] {
                let bounds = Rect::from_min_size(pos2(0.0, 0.0), vec2(w, h));
                let center = pos2(bounds.center().x, bounds.center().y - 6.0);
                let min_side = w.min(h);
                let core_r = (min_side * 0.072).clamp(34.0, 56.0);

                // 验证 6 颗标签在两个分辨率下经防重叠排斥解算后严格零重叠且无越界
                let mut items = Vec::with_capacity(6);
                for (idx, dim) in GalaxyDimension::ALL.iter().enumerate() {
                    let spec = ORBIT_SPECS[idx];
                    let rx = min_side * spec.radius_factor;
                    let angle = golden_orbit_angle(idx, 4.2);
                    let proj = project_orbit_3d(center, rx, spec.pitch_ratio, spec.tilt_rad, angle, min_side);
                    items.push(SatelliteRenderItem {
                        idx,
                        dim: *dim,
                        spec,
                        rx,
                        angle,
                        proj,
                        color: dim.themed_color(theme),
                        health_ratio: 0.96,
                        level_tag: "健康",
                        is_focused: idx == 0,
                        is_dimmed: idx != 0,
                        is_hovered: false,
                        sat_radius: 12.0,
                    });
                }
                let layouts = solve_label_layouts(&items, center, core_r, bounds, 0.0, true);
                assert_eq!(layouts.len(), 6);
                for i in 0..layouts.len() {
                    let r = layouts[i].rect;
                    assert!(
                        r.left() >= bounds.left() && r.right() <= bounds.right()
                            && r.top() >= bounds.top() && r.bottom() <= bounds.bottom(),
                        "标签越界: {r:?} in {bounds:?}"
                    );
                    for j in (i + 1)..layouts.len() {
                        assert!(
                            !r.intersects(layouts[j].rect),
                            "主题 {:?} 分辨率 {w}x{h} 下标签 {i} 与 {j} 不应重叠: {:?} vs {:?}",
                            theme,
                            r,
                            layouts[j].rect
                        );
                    }
                }

                // 无头实渲染验证
                let mut raw = egui::RawInput::default();
                raw.screen_rect = Some(bounds);
                let tel = GalaxyTelemetry {
                    online: true,
                    latency_ms: Some(9),
                    health: None,
                    status: None,
                    harnesses: None,
                    nebula_bg: None,
                    focused_dim: Some(GalaxyDimension::Capability),
                    camera_zoom: 0.85,
                    ledger_total: Some(823),
                    hmm_top_title: Some("深海星潮观测殿与墨曜蝶影双主题联动"),
                };
                let out = ctx.run(raw, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let _ = render_galaxy_stage(ui, 4.2, 42.0, &tel);
                    });
                });
                assert!(
                    !out.shapes.is_empty(),
                    "主题 {:?} 在 {w}x{h} 无头渲染星系舞台应产出图元",
                    theme
                );
            }
        }
        set_active_theme(ThemeId::AstralLiquidGlass);
    }
}
