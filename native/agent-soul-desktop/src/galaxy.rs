use crate::models::{HarnessesResponse, HealthResponse, StatusResponse};
use crate::theme::palette;
use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, StrokeKind,
    TextureHandle, Ui,
};
use std::f32::consts::TAU;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
}

/// 渲染 60fps 硬件加速星系视图，若用户点击某颗卫星则返回目标维度
pub fn render_galaxy_stage(
    ui: &mut Ui,
    elapsed: f32,
    smooth_sessions: f32,
    telemetry: &GalaxyTelemetry<'_>,
) -> Option<GalaxyDimension> {
    let avail = ui.available_rect_before_wrap();
    let (rect, response) = ui.allocate_exact_size(avail.size(), Sense::click());
    let painter = ui.painter_at(rect);

    // 1. 深空底图 + 可选 AI 星云图 + 动态视差星空
    painter.rect_filled(rect, CornerRadius::ZERO, palette::BG_VOID);
    if let Some(bg) = telemetry.nebula_bg {
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        painter.image(
            bg.id(),
            rect,
            uv,
            Color32::from_rgba_unmultiplied(255, 255, 255, 90),
        );
        painter.rect_filled(
            rect,
            CornerRadius::ZERO,
            Color32::from_rgba_unmultiplied(8, 11, 18, 145),
        );
    }

    for i in 0..72 {
        let fi = i as f32;
        let depth = 0.35 + (i % 4) as f32 * 0.25;
        let x = rect.left() + ((fi * 0.754_877 + elapsed * 0.002 * depth).fract()) * rect.width();
        let y = rect.top() + ((fi * 0.569_840).fract()) * rect.height();
        let twinkle = 0.3 + 0.7 * (elapsed * (1.1 + depth * 1.4) + fi).sin().abs();
        let a = (twinkle * 165.0) as u8;
        let col = match i % 4 {
            0 => Color32::from_rgba_unmultiplied(238, 243, 255, a),
            1 => Color32::from_rgba_unmultiplied(118, 169, 250, a),
            2 => Color32::from_rgba_unmultiplied(61, 217, 179, a),
            _ => Color32::from_rgba_unmultiplied(167, 139, 250, a),
        };
        painter.circle_filled(pos2(x, y), if i % 9 == 0 { 2.1 } else { 1.15 }, col);
    }

    let center = pos2(rect.center().x, rect.center().y - 6.0);
    let min_side = rect.width().min(rect.height()).max(300.0);

    // 2. 引力涟漪波纹（3 道扩散光环）
    let core_color = if telemetry.online {
        palette::NEON_CYAN
    } else {
        palette::SOFT_RED
    };
    for k in 0..3 {
        let phase = ((elapsed * 0.28 + k as f32 / 3.0) % 1.0).clamp(0.0, 1.0);
        let r = min_side * (0.09 + phase * 0.38);
        let alpha = ((1.0 - phase) * 58.0) as u8;
        painter.circle_stroke(
            center,
            r,
            Stroke::new(
                1.2_f32,
                Color32::from_rgba_unmultiplied(core_color.r(), core_color.g(), core_color.b(), alpha),
            ),
        );
    }

    // 3. 6 维卫星椭圆轨道与卫星计算
    let ptr = ui.ctx().pointer_latest_pos();
    let mut hovered_dim: Option<(GalaxyDimension, Pos2, Color32)> = None;
    let mut clicked_dim: Option<GalaxyDimension> = None;

    for (idx, dim) in GalaxyDimension::ALL.iter().enumerate() {
        let fi = idx as f32;
        let rx = min_side * (0.21 + fi * 0.044);
        let ry = rx * 0.56;
        let tilt = (fi - 2.5) * 0.14;
        let orbit_angle = elapsed * (0.24 - fi * 0.022) + fi * (TAU / 6.0);

        // 根据真实 /api/status.layers.<key>.level 着色
        let layer_opt = telemetry.status.and_then(|s| s.layers.get(dim.key()));
        let sat_color = match layer_opt.and_then(|l| l.level.as_deref()) {
            Some("error") => palette::SOFT_RED,
            Some("warn") => palette::AMBER,
            Some("ok") => dim.base_color(),
            _ => dim.base_color(),
        };

        // 绘制椭圆轨道线
        let segs = 64;
        let mut pts = Vec::with_capacity(segs + 1);
        for s in 0..=segs {
            let th = (s as f32 / segs as f32) * TAU;
            pts.push(ellipse_point(center, rx, ry, tilt, th));
        }
        painter.add(egui::Shape::line(
            pts,
            Stroke::new(
                1.0_f32,
                Color32::from_rgba_unmultiplied(sat_color.r(), sat_color.g(), sat_color.b(), 52),
            ),
        ));

        // 卫星位置与尾迹
        let sat_pos = ellipse_point(center, rx, ry, tilt, orbit_angle);
        let mut tail = Vec::with_capacity(10);
        for t_i in 0..10 {
            let th = orbit_angle - t_i as f32 * 0.07;
            tail.push(ellipse_point(center, rx, ry, tilt, th));
        }
        painter.add(egui::Shape::line(
            tail,
            Stroke::new(
                2.4_f32,
                Color32::from_rgba_unmultiplied(sat_color.r(), sat_color.g(), sat_color.b(), 145),
            ),
        ));

        // 连向核心的微弱引力丝线
        painter.line_segment(
            [center, sat_pos],
            Stroke::new(
                0.8_f32,
                Color32::from_rgba_unmultiplied(sat_color.r(), sat_color.g(), sat_color.b(), 44),
            ),
        );

        let is_hover = ptr.map(|p| p.distance(sat_pos) <= 24.0).unwrap_or(false);
        if is_hover {
            hovered_dim = Some((*dim, sat_pos, sat_color));
            if response.clicked() {
                clicked_dim = Some(*dim);
            }
        }

        let sat_r = if is_hover { 13.5 } else { 10.0 };
        painter.circle_filled(
            sat_pos,
            sat_r * 2.1,
            Color32::from_rgba_unmultiplied(sat_color.r(), sat_color.g(), sat_color.b(), if is_hover { 70 } else { 36 }),
        );
        painter.circle_filled(sat_pos, sat_r, sat_color);
        painter.circle_filled(
            sat_pos + vec2(-2.5, -2.5),
            sat_r * 0.34,
            Color32::from_rgba_unmultiplied(238, 243, 255, 210),
        );

        // 卫星标签
        painter.text(
            sat_pos + vec2(0.0, sat_r + 13.0),
            Align2::CENTER_TOP,
            dim.label(),
            FontId::proportional(11.5),
            if is_hover {
                palette::TEXT_PRIMARY
            } else {
                palette::TEXT_SECONDARY
            },
        );
    }

    // 4. 墨曜核心脉冲球
    let pulse = 1.0 + (elapsed * 2.4).sin() * 0.06;
    let core_r = (min_side * 0.072).clamp(32.0, 54.0) * pulse;
    for k in (1..=4).rev() {
        let rr = core_r * (1.0 + k as f32 * 0.38);
        let a = (46 - k * 9).max(6) as u8;
        painter.circle_filled(
            center,
            rr,
            Color32::from_rgba_unmultiplied(core_color.r(), core_color.g(), core_color.b(), a),
        );
    }
    painter.circle_filled(center, core_r, Color32::from_rgb(0x10, 0x19, 0x2D));
    painter.circle_stroke(center, core_r, Stroke::new(2.2_f32, core_color));
    painter.circle_stroke(
        center,
        core_r * 0.72,
        Stroke::new(1.1_f32, Color32::from_rgba_unmultiplied(167, 139, 250, 140)),
    );
    painter.text(
        center + vec2(0.0, -7.0),
        Align2::CENTER_CENTER,
        "AgentSoul",
        FontId::proportional(13.0),
        palette::TEXT_PRIMARY,
    );
    painter.text(
        center + vec2(0.0, 10.0),
        Align2::CENTER_CENTER,
        if telemetry.online {
            format!("{} 会话", smooth_sessions.round() as u64)
        } else {
            "Core 离线".to_string()
        },
        FontId::proportional(11.0),
        core_color,
    );

    // 5. 四角真实数据 HUD 面板（实时会话数、Kernel 状态、LLM 模型、宿主管线）
    draw_corner_hud(&painter, rect, telemetry);

    // 6. 鼠标悬停详情浮卡
    let core_hovered = ptr.map(|p| p.distance(center) <= core_r + 8.0).unwrap_or(false);
    if let Some((dim, pos, col)) = hovered_dim {
        draw_satellite_tooltip(&painter, rect, pos, dim, col, telemetry);
    } else if core_hovered {
        draw_core_tooltip(&painter, rect, center, telemetry);
    }

    ui.ctx().request_repaint();
    clicked_dim
}

fn ellipse_point(c: Pos2, rx: f32, ry: f32, tilt: f32, theta: f32) -> Pos2 {
    let lx = theta.cos() * rx;
    let ly = theta.sin() * ry;
    let ct = tilt.cos();
    let st = tilt.sin();
    pos2(c.x + lx * ct - ly * st, c.y + lx * st + ly * ct)
}

fn draw_corner_hud(painter: &egui::Painter, rect: Rect, t: &GalaxyTelemetry<'_>) {
    let h = t.health;
    let sessions = h.and_then(|x| x.sessions).map(|n| n.to_string()).unwrap_or_else(|| "—".into());
    let kernel_txt = match h.and_then(|x| x.kernel.as_ref()) {
        Some(k) if k.ready => format!(
            "Rust Kernel 就绪 · PID {} · {} 行",
            k.pid.map(|p| p.to_string()).unwrap_or_else(|| "—".into()),
            k.rows.map(|r| r.to_string()).unwrap_or_else(|| "—".into())
        ),
        Some(_) => "Rust Kernel 未就绪".into(),
        None => "Kernel 无读数".into(),
    };
    let model_txt = h
        .and_then(|x| x.model.as_deref())
        .filter(|s| !s.is_empty())
        .unwrap_or("未配置模型");
    let llm_ok = h.and_then(|x| x.llm_usable).unwrap_or(false);
    let (conn_n, inst_n) = match t.harnesses {
        Some(hr) => (hr.connected_count, hr.installed_count),
        None => (
            h.and_then(|x| x.control.as_ref()).map(|c| c.host_count).unwrap_or(0),
            0,
        ),
    };

    // 左上卡：Core & Kernel
    let tl = Rect::from_min_size(rect.left_top() + vec2(16.0, 14.0), vec2(290.0, 74.0));
    draw_hud_box(painter, tl, palette::ICE_BLUE);
    painter.text(
        tl.left_top() + vec2(12.0, 10.0),
        Align2::LEFT_TOP,
        format!(
            "墨曜核心 {} · 延迟 {}",
            h.and_then(|x| x.version.as_deref()).unwrap_or("v4"),
            t.latency_ms.map(|m| format!("{m}ms")).unwrap_or_else(|| "—".into())
        ),
        FontId::proportional(13.0),
        palette::TEXT_PRIMARY,
    );
    painter.text(
        tl.left_top() + vec2(12.0, 32.0),
        Align2::LEFT_TOP,
        format!("实时会话: {sessions} · {kernel_txt}"),
        FontId::proportional(11.0),
        palette::TEXT_SECONDARY,
    );
    painter.text(
        tl.left_top() + vec2(12.0, 50.0),
        Align2::LEFT_TOP,
        "悬停任意卫星查看实时层读数 · 点击卫星跳转",
        FontId::proportional(10.5),
        palette::TEXT_MUTED,
    );

    // 右上卡：LLM & 宿主管线
    let tr = Rect::from_min_size(
        pos2(rect.right() - 296.0, rect.top() + 14.0),
        vec2(280.0, 74.0),
    );
    draw_hud_box(
        painter,
        tr,
        if conn_n > 0 {
            palette::NEON_CYAN
        } else {
            palette::VIOLET
        },
    );
    painter.text(
        tr.left_top() + vec2(12.0, 10.0),
        Align2::LEFT_TOP,
        format!(
            "LLM: {model_txt} ({})",
            if llm_ok { "可用" } else { "待检查" }
        ),
        FontId::proportional(12.5),
        if llm_ok {
            palette::NEON_CYAN
        } else {
            palette::AMBER
        },
    );
    painter.text(
        tr.left_top() + vec2(12.0, 32.0),
        Align2::LEFT_TOP,
        format!("宿主管线: 已接入控制通道 {conn_n} · 本地已安装 {inst_n}"),
        FontId::proportional(11.0),
        palette::TEXT_PRIMARY,
    );
    let fed_txt = h
        .and_then(|x| x.federation.as_ref())
        .map(|f| format!("联邦星网: {} 在线 / {} 节点", f.online, f.peers))
        .unwrap_or_else(|| "联邦星网: 同步中…".into());
    painter.text(
        tr.left_top() + vec2(12.0, 50.0),
        Align2::LEFT_TOP,
        fed_txt,
        FontId::proportional(10.5),
        palette::TEXT_SECONDARY,
    );
}

fn draw_hud_box(painter: &egui::Painter, rect: Rect, accent: Color32) {
    painter.rect_filled(
        rect,
        CornerRadius::same(12),
        Color32::from_rgba_unmultiplied(15, 20, 32, 214),
    );
    painter.rect_stroke(
        rect,
        CornerRadius::same(12),
        Stroke::new(
            1.0_f32,
            Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 105),
        ),
        StrokeKind::Inside,
    );
}

fn draw_satellite_tooltip(
    painter: &egui::Painter,
    bounds: Rect,
    anchor: Pos2,
    dim: GalaxyDimension,
    accent: Color32,
    t: &GalaxyTelemetry<'_>,
) {
    let layer = t.status.and_then(|s| s.layers.get(dim.key()));
    let mut lines = Vec::new();
    if let Some(l) = layer {
        for item in l.items.iter().take(4) {
            lines.push(format!("· {}: {}", item.label, item.display_value()));
        }
    }
    if lines.is_empty() {
        lines.push("· 等待 /api/status 实时数据同步…".to_string());
    }

    let box_w = 270.0;
    let box_h = 46.0 + lines.len() as f32 * 18.0;
    let mut x = anchor.x + 18.0;
    let mut y = anchor.y - box_h * 0.5;
    if x + box_w > bounds.right() - 12.0 {
        x = anchor.x - box_w - 18.0;
    }
    y = y.clamp(bounds.top() + 12.0, bounds.bottom() - box_h - 12.0);
    let r = Rect::from_min_size(pos2(x, y), vec2(box_w, box_h));

    draw_hud_box(painter, r, accent);
    let level_tag = layer
        .and_then(|l| l.level.as_deref())
        .unwrap_or("pending");
    painter.text(
        r.left_top() + vec2(12.0, 10.0),
        Align2::LEFT_TOP,
        format!("{}  [{}]", dim.label(), level_tag),
        FontId::proportional(13.0),
        accent,
    );
    for (i, line) in lines.iter().enumerate() {
        painter.text(
            r.left_top() + vec2(12.0, 32.0 + i as f32 * 18.0),
            Align2::LEFT_TOP,
            line,
            FontId::proportional(11.0),
            palette::TEXT_PRIMARY,
        );
    }
}

fn draw_core_tooltip(
    painter: &egui::Painter,
    bounds: Rect,
    center: Pos2,
    t: &GalaxyTelemetry<'_>,
) {
    let h = t.health;
    let box_w = 280.0;
    let box_h = 98.0;
    let r = Rect::from_min_size(
        pos2(
            (center.x + 64.0).min(bounds.right() - box_w - 12.0),
            (center.y - 49.0).max(bounds.top() + 12.0),
        ),
        vec2(box_w, box_h),
    );
    draw_hud_box(painter, r, palette::NEON_CYAN);
    painter.text(
        r.left_top() + vec2(12.0, 10.0),
        Align2::LEFT_TOP,
        "AgentSoul Core 实时遥测",
        FontId::proportional(13.0),
        palette::NEON_CYAN,
    );
    let pid = h.and_then(|x| x.pid).map(|p| p.to_string()).unwrap_or_else(|| "—".into());
    let port = h.and_then(|x| x.port).map(|p| p.to_string()).unwrap_or_else(|| "—".into());
    let k_rss = h
        .and_then(|x| x.kernel.as_ref())
        .and_then(|k| k.rss_mb)
        .map(|m| format!("{m:.1} MB"))
        .unwrap_or_else(|| "—".into());
    painter.text(
        r.left_top() + vec2(12.0, 32.0),
        Align2::LEFT_TOP,
        format!("Core PID: {pid} · 端口: {port}"),
        FontId::proportional(11.5),
        palette::TEXT_PRIMARY,
    );
    painter.text(
        r.left_top() + vec2(12.0, 52.0),
        Align2::LEFT_TOP,
        format!("Rust Kernel RSS: {k_rss}"),
        FontId::proportional(11.5),
        palette::TEXT_SECONDARY,
    );
    painter.text(
        r.left_top() + vec2(12.0, 72.0),
        Align2::LEFT_TOP,
        format!(
            "数据目录: {}",
            h.and_then(|x| x.data_dir_tail.as_deref()).unwrap_or("—")
        ),
        FontId::proportional(11.0),
        palette::TEXT_MUTED,
    );
}
