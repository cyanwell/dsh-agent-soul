use crate::theme::palette;
use egui::epaint::{Mesh, Vertex, WHITE_UV};
use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Margin, Painter, Pos2,
    Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui,
};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

/// 全量纯矢量图标枚举（零 Emoji / 零生僻 Unicode，永不出现 Windows 豆腐块 `□`）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IconKind {
    BrandOrb,
    Galaxy,
    Butterfly,
    VitalPulse,
    SearchEcho,
    InkLedger,
    PluginCube,
    DualCoreShield,
    FederationMesh,
    RefreshSync,
    Sparkles,
    Check,
    Warn,
    Error,
    Play,
    Close,
    ChevronRight,
    Lock,
    Layers,
}

impl IconKind {
    pub const ALL: [Self; 19] = [
        Self::BrandOrb,
        Self::Galaxy,
        Self::Butterfly,
        Self::VitalPulse,
        Self::SearchEcho,
        Self::InkLedger,
        Self::PluginCube,
        Self::DualCoreShield,
        Self::FederationMesh,
        Self::RefreshSync,
        Self::Sparkles,
        Self::Check,
        Self::Warn,
        Self::Error,
        Self::Play,
        Self::Close,
        Self::ChevronRight,
        Self::Lock,
        Self::Layers,
    ];
}

/// 纯矢量绘制抗锯齿图标（全部使用 `egui::Painter` 几何原语，尺寸与基线精确对齐）
pub fn paint_icon(
    painter: &Painter,
    center: Pos2,
    size: f32,
    kind: IconKind,
    color: Color32,
    elapsed: f32,
) {
    let r = (size * 0.5).max(3.0);
    let sw = (size * 0.095).clamp(1.25, 2.2);
    let stroke = Stroke::new(sw, color);
    let soft_stroke = Stroke::new((sw * 0.8).max(1.0), palette::with_alpha(color, 130));

    match kind {
        IconKind::BrandOrb => {
            // 发光星核 + 倾斜星环 + 微旋轨道光粒
            let pulse = 1.0 + (elapsed * 2.2).sin() * 0.08;
            painter.circle_filled(center, r * 0.96, palette::with_alpha(color, 26));
            painter.circle_filled(center, r * 0.58 * pulse, palette::with_alpha(color, 72));
            painter.circle_filled(center, r * 0.34, color);
            painter.circle_filled(
                center + vec2(-r * 0.11, -r * 0.11),
                (r * 0.12).max(1.0),
                palette::STARLIGHT,
            );
            // 倾斜椭圆星环
            let ring_pts = ellipse_points(center, r * 0.92, r * 0.38, -0.46, 28);
            painter.add(Shape::closed_line(
                ring_pts,
                Stroke::new((sw * 0.85).max(1.1), palette::with_alpha(palette::ICE_BLUE, 210)),
            ));
            // 沿环微旋轨道粒子
            let theta = elapsed * 1.15;
            let orb = ellipse_point(center, r * 0.92, r * 0.38, -0.46, theta);
            painter.circle_filled(orb, (r * 0.24).max(2.0), palette::with_alpha(palette::STARLIGHT, 70));
            painter.circle_filled(orb, (r * 0.13).max(1.3), palette::STARLIGHT);
        }

        IconKind::Galaxy => {
            // 双交叉倾斜椭圆星轨 + 核球 + 两颗卫星
            let ring_a = ellipse_points(center, r * 0.92, r * 0.42, -0.52, 24);
            let ring_b = ellipse_points(center, r * 0.82, r * 0.36, 0.72, 24);
            painter.add(Shape::closed_line(ring_a, Stroke::new(sw * 0.85, palette::with_alpha(color, 200))));
            painter.add(Shape::closed_line(ring_b, soft_stroke));
            painter.circle_filled(center, r * 0.25, color);
            let s1 = ellipse_point(center, r * 0.92, r * 0.42, -0.52, elapsed * 0.8 + 0.5);
            let s2 = ellipse_point(center, r * 0.82, r * 0.36, 0.72, -elapsed * 0.65 + 2.4);
            painter.circle_filled(s1, (r * 0.14).max(1.4), palette::STARLIGHT);
            painter.circle_filled(s2, (r * 0.12).max(1.2), color);
        }

        IconKind::Butterfly => {
            // 对称优雅晶蝶双翼（上翼 + 下翼 + 蝶身 + 微幅呼吸振翅）
            let flap = 0.88 + 0.12 * (elapsed * 3.6).sin().abs();
            let wing_fill = palette::with_alpha(color, 74);
            let wing_stroke = Stroke::new((sw * 0.85).max(1.1), color);

            let lu = vec![
                center + vec2(-r * 0.08, 0.0),
                center + vec2(-r * 0.88 * flap, -r * 0.76),
                center + vec2(-r * 0.94 * flap, -r * 0.06),
                center + vec2(-r * 0.22 * flap, r * 0.12),
            ];
            let ru = vec![
                center + vec2(r * 0.08, 0.0),
                center + vec2(r * 0.88 * flap, -r * 0.76),
                center + vec2(r * 0.94 * flap, -r * 0.06),
                center + vec2(r * 0.22 * flap, r * 0.12),
            ];
            let ll = vec![
                center + vec2(-r * 0.10, r * 0.10),
                center + vec2(-r * 0.68 * flap, r * 0.24),
                center + vec2(-r * 0.46 * flap, r * 0.80),
                center + vec2(-r * 0.10, r * 0.42),
            ];
            let rl = vec![
                center + vec2(r * 0.10, r * 0.10),
                center + vec2(r * 0.68 * flap, r * 0.24),
                center + vec2(r * 0.46 * flap, r * 0.80),
                center + vec2(r * 0.10, r * 0.42),
            ];
            painter.add(Shape::convex_polygon(lu, wing_fill, wing_stroke));
            painter.add(Shape::convex_polygon(ru, wing_fill, wing_stroke));
            painter.add(Shape::convex_polygon(ll, palette::with_alpha(color, 46), soft_stroke));
            painter.add(Shape::convex_polygon(rl, palette::with_alpha(color, 46), soft_stroke));
            // 蝶身与微触角
            painter.line_segment(
                [center + vec2(0.0, -r * 0.42), center + vec2(0.0, r * 0.54)],
                Stroke::new((sw * 1.05).max(1.4), palette::STARLIGHT),
            );
            painter.line_segment(
                [center + vec2(0.0, -r * 0.42), center + vec2(-r * 0.26, -r * 0.78)],
                soft_stroke,
            );
            painter.line_segment(
                [center + vec2(0.0, -r * 0.42), center + vec2(r * 0.26, -r * 0.78)],
                soft_stroke,
            );
        }

        IconKind::VitalPulse => {
            // 锐利心电折线波形 + 末端脉冲点
            let pts = vec![
                center + vec2(-r * 0.92, r * 0.08),
                center + vec2(-r * 0.48, r * 0.08),
                center + vec2(-r * 0.28, -r * 0.24),
                center + vec2(-r * 0.08, r * 0.42),
                center + vec2(r * 0.18, -r * 0.72),
                center + vec2(r * 0.42, r * 0.28),
                center + vec2(r * 0.60, r * 0.08),
                center + vec2(r * 0.88, r * 0.08),
            ];
            painter.add(Shape::line(pts, stroke));
            let tip = center + vec2(r * 0.88, r * 0.08);
            painter.circle_filled(tip, (r * 0.22).max(2.0), palette::with_alpha(color, 72));
            painter.circle_filled(tip, (r * 0.12).max(1.3), palette::STARLIGHT);
        }

        IconKind::SearchEcho => {
            // 放大镜圆环 + 内弧高光 + 45° 手柄
            let lens_c = center + vec2(-r * 0.18, -r * 0.18);
            let lens_r = r * 0.56;
            painter.circle_filled(lens_c, lens_r, palette::with_alpha(color, 26));
            painter.circle_stroke(lens_c, lens_r, stroke);
            // 内高光弧
            let arc = arc_points(lens_c, lens_r * 0.62, PI * 1.12, PI * 1.52, 8);
            painter.add(Shape::line(arc, Stroke::new(1.0_f32, palette::with_alpha(palette::STARLIGHT, 150))));
            // 手柄
            let h0 = lens_c + vec2(lens_r * 0.72, lens_r * 0.72);
            let h1 = center + vec2(r * 0.84, r * 0.84);
            painter.line_segment([h0, h1], Stroke::new(sw * 1.25, color));
        }

        IconKind::InkLedger => {
            // 砚墨水滴轮廓 + 内部柔光书签折痕
            let mut drop_pts = Vec::with_capacity(20);
            drop_pts.push(center + vec2(0.0, -r * 0.88));
            for i in 0..=14 {
                let t = i as f32 / 14.0;
                let a = -0.18 + t * (PI + 0.36);
                let px = center.x + a.cos() * r * 0.64;
                let py = center.y + r * 0.20 + a.sin() * r * 0.66;
                drop_pts.push(pos2(px, py));
            }
            painter.add(Shape::convex_polygon(
                drop_pts.clone(),
                palette::with_alpha(color, 44),
                Stroke::NONE,
            ));
            painter.add(Shape::closed_line(drop_pts, stroke));
            // 内折微光弧
            let glint = arc_points(center + vec2(0.0, r * 0.20), r * 0.34, 0.35, 1.35, 8);
            painter.add(Shape::line(glint, Stroke::new(1.0_f32, palette::with_alpha(palette::STARLIGHT, 170))));
        }

        IconKind::PluginCube => {
            // 等距六边形晶块（外六边形 + Y 字三棱线 + 顶面浅光填充）
            let mut hex = Vec::with_capacity(6);
            for i in 0..6 {
                let a = -FRAC_PI_2 + i as f32 * (TAU / 6.0);
                hex.push(center + vec2(a.cos() * r * 0.88, a.sin() * r * 0.88));
            }
            let top_face = vec![hex[0], hex[1], center, hex[5]];
            painter.add(Shape::convex_polygon(
                top_face,
                palette::with_alpha(color, 52),
                Stroke::NONE,
            ));
            painter.add(Shape::closed_line(hex.clone(), stroke));
            painter.line_segment([center, hex[1]], soft_stroke);
            painter.line_segment([center, hex[5]], soft_stroke);
            painter.line_segment([center, hex[3]], stroke);
            painter.circle_filled(center, (r * 0.13).max(1.3), palette::STARLIGHT);
        }

        IconKind::DualCoreShield => {
            // 典雅盾牌外框 + 双核共振双节点
            let shield = vec![
                center + vec2(0.0, -r * 0.88),
                center + vec2(r * 0.78, -r * 0.56),
                center + vec2(r * 0.68, r * 0.22),
                center + vec2(0.0, r * 0.90),
                center + vec2(-r * 0.68, r * 0.22),
                center + vec2(-r * 0.78, -r * 0.56),
            ];
            painter.add(Shape::convex_polygon(
                shield.clone(),
                palette::with_alpha(color, 34),
                Stroke::NONE,
            ));
            painter.add(Shape::closed_line(shield, stroke));
            // 内部双核节点与桥接
            let left_n = center + vec2(-r * 0.26, -r * 0.02);
            let right_n = center + vec2(r * 0.26, -r * 0.02);
            painter.line_segment([left_n, right_n], soft_stroke);
            painter.circle_filled(left_n, (r * 0.15).max(1.5), color);
            painter.circle_filled(right_n, (r * 0.15).max(1.5), palette::STARLIGHT);
        }

        IconKind::FederationMesh => {
            // 三节点星网互联
            let n0 = center + vec2(0.0, -r * 0.74);
            let n1 = center + vec2(-r * 0.74, r * 0.56);
            let n2 = center + vec2(r * 0.74, r * 0.56);
            painter.line_segment([n0, n1], soft_stroke);
            painter.line_segment([n1, n2], soft_stroke);
            painter.line_segment([n2, n0], soft_stroke);
            // 中心汇聚虚影点
            painter.circle_filled(center + vec2(0.0, r * 0.12), (r * 0.10).max(1.1), palette::with_alpha(color, 130));
            for (idx, p) in [n0, n1, n2].into_iter().enumerate() {
                painter.circle_filled(p, r * 0.26, palette::BG_CARD);
                painter.circle_stroke(p, r * 0.26, stroke);
                if idx == 0 {
                    painter.circle_filled(p, (r * 0.11).max(1.2), palette::STARLIGHT);
                }
            }
        }

        IconKind::RefreshSync => {
            // 双 135° 圆弧 + 两端锐利矢量箭头
            let rr = r * 0.76;
            let arc1 = arc_points(center, rr, -PI * 0.82, -PI * 0.08, 12);
            let arc2 = arc_points(center, rr, PI * 0.18, PI * 0.92, 12);
            painter.add(Shape::line(arc1.clone(), stroke));
            painter.add(Shape::line(arc2.clone(), stroke));
            if let Some(&tip1) = arc1.last() {
                painter.add(Shape::line(
                    vec![
                        tip1 + vec2(-r * 0.28, -r * 0.04),
                        tip1,
                        tip1 + vec2(-r * 0.02, -r * 0.30),
                    ],
                    stroke,
                ));
            }
            if let Some(&tip2) = arc2.last() {
                painter.add(Shape::line(
                    vec![
                        tip2 + vec2(r * 0.28, r * 0.04),
                        tip2,
                        tip2 + vec2(r * 0.02, r * 0.30),
                    ],
                    stroke,
                ));
            }
        }

        IconKind::Sparkles => {
            // 四角星芒（纯多边形几何，取代容易变豆腐块的 `✦`）+ 右上小星
            paint_four_point_star(painter, center + vec2(-r * 0.12, r * 0.08), r * 0.78, color);
            paint_four_point_star(
                painter,
                center + vec2(r * 0.56, -r * 0.52),
                r * 0.34,
                palette::with_alpha(palette::STARLIGHT, 210),
            );
        }

        IconKind::Check => {
            let pts = vec![
                center + vec2(-r * 0.68, r * 0.04),
                center + vec2(-r * 0.18, r * 0.56),
                center + vec2(r * 0.74, -r * 0.52),
            ];
            painter.add(Shape::line(pts, Stroke::new(sw * 1.15, color)));
        }

        IconKind::Warn => {
            let tri = vec![
                center + vec2(0.0, -r * 0.84),
                center + vec2(r * 0.86, r * 0.70),
                center + vec2(-r * 0.86, r * 0.70),
            ];
            painter.add(Shape::convex_polygon(
                tri.clone(),
                palette::with_alpha(color, 36),
                Stroke::NONE,
            ));
            painter.add(Shape::closed_line(tri, stroke));
            painter.line_segment(
                [center + vec2(0.0, -r * 0.30), center + vec2(0.0, r * 0.20)],
                stroke,
            );
            painter.circle_filled(center + vec2(0.0, r * 0.44), (r * 0.11).max(1.2), color);
        }

        IconKind::Error => {
            painter.circle_filled(center, r * 0.84, palette::with_alpha(color, 32));
            painter.circle_stroke(center, r * 0.84, stroke);
            let d = r * 0.38;
            painter.line_segment([center + vec2(-d, -d), center + vec2(d, d)], stroke);
            painter.line_segment([center + vec2(d, -d), center + vec2(-d, d)], stroke);
        }

        IconKind::Play => {
            let tri = vec![
                center + vec2(-r * 0.42, -r * 0.68),
                center + vec2(r * 0.76, 0.0),
                center + vec2(-r * 0.42, r * 0.68),
            ];
            painter.add(Shape::convex_polygon(tri, color, Stroke::NONE));
        }

        IconKind::Close => {
            let d = r * 0.56;
            painter.line_segment([center + vec2(-d, -d), center + vec2(d, d)], stroke);
            painter.line_segment([center + vec2(d, -d), center + vec2(-d, d)], stroke);
        }

        IconKind::ChevronRight => {
            let pts = vec![
                center + vec2(-r * 0.28, -r * 0.58),
                center + vec2(r * 0.36, 0.0),
                center + vec2(-r * 0.28, r * 0.58),
            ];
            painter.add(Shape::line(pts, stroke));
        }

        IconKind::Lock => {
            let body = Rect::from_center_size(
                center + vec2(0.0, r * 0.26),
                vec2(r * 1.32, r * 1.02),
            );
            painter.rect_filled(body, CornerRadius::same(3), palette::with_alpha(color, 36));
            painter.rect_stroke(body, CornerRadius::same(3), stroke, StrokeKind::Inside);
            // U 形锁梁
            let arch = arc_points(center + vec2(0.0, -r * 0.24), r * 0.42, PI, TAU, 10);
            painter.add(Shape::line(arch, stroke));
            painter.circle_filled(body.center(), (r * 0.14).max(1.3), color);
        }

        IconKind::Layers => {
            // 三层等距叠层菱形（代表 Soul 层次架构）
            let top = vec![
                center + vec2(0.0, -r * 0.80),
                center + vec2(r * 0.84, -r * 0.34),
                center + vec2(0.0, r * 0.12),
                center + vec2(-r * 0.84, -r * 0.34),
            ];
            painter.add(Shape::convex_polygon(
                top.clone(),
                palette::with_alpha(color, 52),
                Stroke::NONE,
            ));
            painter.add(Shape::closed_line(top, stroke));
            let mid = vec![
                center + vec2(-r * 0.82, r * 0.08),
                center + vec2(0.0, r * 0.50),
                center + vec2(r * 0.82, r * 0.08),
            ];
            let bot = vec![
                center + vec2(-r * 0.78, r * 0.44),
                center + vec2(0.0, r * 0.86),
                center + vec2(r * 0.78, r * 0.44),
            ];
            painter.add(Shape::line(mid, stroke));
            painter.add(Shape::line(bot, soft_stroke));
        }
    }
}

/// 绘制多层双色微渐变暗玻璃面板（双层柔和深空阴影 + 竖向冷星辉圆角渐变 Mesh + 顶部极光溢光与渐隐水晶高光细丝 + 1px 玻璃描边）
pub fn paint_glass_panel(
    painter: &Painter,
    rect: Rect,
    radius: f32,
    fill: Color32,
    accent: Color32,
    top_shimmer: bool,
) {
    for shape in build_glass_panel_shapes(rect, radius, fill, accent, top_shimmer) {
        painter.add(shape);
    }
}

/// 将多层双色微渐变暗玻璃面板写入预留占位槽（内容自动覆盖其上，尺寸严格自适应）。
pub fn paint_glass_panel_into_slot(
    painter: &Painter,
    slot: egui::layers::ShapeIdx,
    rect: Rect,
    radius: f32,
    fill: Color32,
    accent: Color32,
    top_shimmer: bool,
) {
    let shapes = build_glass_panel_shapes(rect, radius, fill, accent, top_shimmer);
    painter.set(slot, Shape::Vec(shapes));
}

/// 绘制深空内凹暗玻璃托盘底座（用于顶栏主导航胶囊与各工作台分段切换器，形成 Linear/Arc 级凹槽立体层次）。
pub fn paint_pill_tray(painter: &Painter, rect: Rect, radius: f32, accent: Color32) {
    for shape in build_pill_tray_shapes(rect, radius, accent) {
        painter.add(shape);
    }
}

/// 将深空内凹暗玻璃托盘写入预留占位槽。
pub fn paint_pill_tray_into_slot(
    painter: &Painter,
    slot: egui::layers::ShapeIdx,
    rect: Rect,
    radius: f32,
    accent: Color32,
) {
    painter.set(slot, Shape::Vec(build_pill_tray_shapes(rect, radius, accent)));
}

/// 全站统一深空氛围底光（四角极低透明缓慢呼吸的径向极光辉光 + 极细天球星盘背景弧线与微光刻度点）。
pub fn paint_ambient_panel_backdrop(
    painter: &Painter,
    rect: Rect,
    accent: Color32,
    elapsed: f32,
) {
    if rect.width() < 24.0 || rect.height() < 24.0 {
        return;
    }

    let min_dim = rect.width().min(rect.height());
    let max_dim = rect.width().max(rect.height());

    // 1. 四角极低透明（alpha 6..=18）缓慢呼吸径向极光辉光（GPU 硬件三角扇平滑衰减，零台阶）
    let breath_a = 0.5 + 0.5 * (elapsed * 0.46).sin();
    let breath_b = 0.5 + 0.5 * (elapsed * 0.38 + 2.1).sin();
    let breath_c = 0.5 + 0.5 * (elapsed * 0.34 + 4.3).sin();

    // 左上主极光辉光
    let tl_alpha = (11.0 + 7.0 * breath_a).round() as u8;
    paint_radial_glow(
        painter,
        pos2(rect.left() + rect.width() * 0.08, rect.top() + rect.height() * 0.06),
        (max_dim * 0.48).clamp(180.0, 520.0),
        accent,
        tl_alpha,
    );

    // 右下谐和辅极光（主题色微融紫靛）
    let sec_col = palette::mix_color(accent, palette::VIOLET, 0.45, 255);
    let br_alpha = (9.0 + 5.5 * breath_b).round() as u8;
    paint_radial_glow(
        painter,
        pos2(rect.right() - rect.width() * 0.08, rect.bottom() - rect.height() * 0.06),
        (max_dim * 0.44).clamp(160.0, 480.0),
        sec_col,
        br_alpha,
    );

    // 右上极微冷星辉溢光
    let tr_col = palette::mix_color(palette::ICE_BLUE, accent, 0.35, 255);
    let tr_alpha = (6.0 + 3.5 * breath_c).round() as u8;
    paint_radial_glow(
        painter,
        pos2(rect.right() - rect.width() * 0.14, rect.top() + rect.height() * 0.10),
        (min_dim * 0.42).clamp(120.0, 340.0),
        tr_col,
        tr_alpha,
    );

    // 左下深海余晕
    let bl_col = palette::mix_color(palette::DEEP_OCEAN, accent, 0.30, 255);
    let bl_alpha = (6.0 + 3.0 * (1.0 - breath_a)).round() as u8;
    paint_radial_glow(
        painter,
        pos2(rect.left() + rect.width() * 0.14, rect.bottom() - rect.height() * 0.10),
        (min_dim * 0.38).clamp(110.0, 320.0),
        bl_col,
        bl_alpha,
    );

    // 2. 极细天球星盘背景弧线（克制低透明，强化宇宙深空观测站统一视觉语言）
    let clipped = painter.with_clip_rect(rect);
    let arc_center_tr = pos2(rect.right() + min_dim * 0.16, rect.top() - min_dim * 0.12);
    let arc_r1 = (min_dim * 0.68).clamp(180.0, 620.0);
    let arc_r2 = arc_r1 * 0.74;
    let pts1 = arc_points(arc_center_tr, arc_r1, PI * 0.56, PI * 1.06, 44);
    let pts2 = arc_points(arc_center_tr, arc_r2, PI * 0.58, PI * 1.04, 36);
    clipped.add(Shape::line(
        pts1,
        Stroke::new(0.85_f32, palette::with_alpha(accent, 16)),
    ));
    clipped.add(Shape::line(
        pts2,
        Stroke::new(0.75_f32, palette::with_alpha(palette::STARLIGHT, 11)),
    ));

    // 左下对称遥远星轨弧线
    let arc_center_bl = pos2(rect.left() - min_dim * 0.22, rect.bottom() + min_dim * 0.20);
    let arc_r3 = (min_dim * 0.62).clamp(160.0, 560.0);
    let pts3 = arc_points(arc_center_bl, arc_r3, -PI * 0.42, -PI * 0.04, 36);
    clipped.add(Shape::line(
        pts3,
        Stroke::new(0.8_f32, palette::with_alpha(sec_col, 14)),
    ));

    // 极微小缓慢巡航的星盘刻度微点
    let dot_a_ang = PI * 0.78 + (elapsed * 0.08).sin() * 0.08;
    let dot_a = pos2(
        arc_center_tr.x + dot_a_ang.cos() * arc_r1,
        arc_center_tr.y + dot_a_ang.sin() * arc_r1,
    );
    let dot_b_ang = -PI * 0.24 + (elapsed * 0.07 + 1.2).cos() * 0.07;
    let dot_b = pos2(
        arc_center_bl.x + dot_b_ang.cos() * arc_r3,
        arc_center_bl.y + dot_b_ang.sin() * arc_r3,
    );
    let p_a = (20.0 + 16.0 * breath_a) as u8;
    let p_b = (18.0 + 14.0 * breath_b) as u8;
    clipped.circle_filled(dot_a, 3.8, palette::with_alpha(accent, p_a / 2));
    clipped.circle_filled(dot_a, 1.5, palette::with_alpha(palette::STARLIGHT, p_a));
    clipped.circle_filled(dot_b, 3.4, palette::with_alpha(sec_col, p_b / 2));
    clipped.circle_filled(dot_b, 1.3, palette::with_alpha(palette::STARLIGHT, p_b));
}

/// GPU 硬件平滑径向辉光（24 段三角扇，中心 `center_alpha` 平滑衰减至外缘 0）。
pub fn paint_radial_glow(
    painter: &Painter,
    center: Pos2,
    radius: f32,
    color: Color32,
    center_alpha: u8,
) {
    if radius <= 1.0 || center_alpha == 0 {
        return;
    }
    let segs = 28usize;
    let mut mesh = Mesh::default();
    mesh.vertices.push(Vertex {
        pos: center,
        uv: WHITE_UV,
        color: palette::with_alpha(color, center_alpha),
    });
    for i in 0..segs {
        let th = (i as f32 / segs as f32) * TAU;
        mesh.vertices.push(Vertex {
            pos: pos2(center.x + th.cos() * radius, center.y + th.sin() * radius),
            uv: WHITE_UV,
            color: Color32::TRANSPARENT,
        });
    }
    for i in 0..segs {
        let cur = 1 + i as u32;
        let next = 1 + ((i + 1) % segs) as u32;
        mesh.add_triangle(0, cur, next);
    }
    painter.add(Shape::mesh(mesh));
}

/// 绘制两端渐隐至透明的 1px 极光流光细线（横向）。
pub fn paint_fading_hairline(
    painter: &Painter,
    x0: f32,
    x1: f32,
    y: f32,
    thickness: f32,
    center_color: Color32,
) {
    if x1 - x0 < 4.0 || thickness <= 0.1 {
        return;
    }
    painter.add(build_fading_hairline_shape(x0, x1, y, thickness, center_color));
}

/// 绘制上下两端渐隐至透明的竖向极光能量细丝（用于助手气泡与抽屉左沿高光）。
pub fn paint_vertical_fading_hairline(
    painter: &Painter,
    x: f32,
    y0: f32,
    y1: f32,
    thickness: f32,
    center_color: Color32,
) {
    if y1 - y0 < 6.0 || thickness <= 0.1 {
        return;
    }
    let half = thickness * 0.5;
    let ym = (y0 + y1) * 0.5;
    let edge = Color32::TRANSPARENT;
    let mut mesh = Mesh::default();
    mesh.vertices.push(Vertex { pos: pos2(x - half, y0), uv: WHITE_UV, color: edge });
    mesh.vertices.push(Vertex { pos: pos2(x + half, y0), uv: WHITE_UV, color: edge });
    mesh.vertices.push(Vertex { pos: pos2(x - half, ym), uv: WHITE_UV, color: center_color });
    mesh.vertices.push(Vertex { pos: pos2(x + half, ym), uv: WHITE_UV, color: center_color });
    mesh.vertices.push(Vertex { pos: pos2(x - half, y1), uv: WHITE_UV, color: edge });
    mesh.vertices.push(Vertex { pos: pos2(x + half, y1), uv: WHITE_UV, color: edge });
    mesh.add_triangle(0, 1, 3);
    mesh.add_triangle(0, 3, 2);
    mesh.add_triangle(2, 3, 5);
    mesh.add_triangle(2, 5, 4);
    painter.add(Shape::mesh(mesh));
}

fn build_fading_hairline_shape(
    x0: f32,
    x1: f32,
    y: f32,
    thickness: f32,
    center_color: Color32,
) -> Shape {
    let half = thickness * 0.5;
    let xm = (x0 + x1) * 0.5;
    let edge = Color32::TRANSPARENT;
    let mut mesh = Mesh::default();
    mesh.vertices.push(Vertex { pos: pos2(x0, y - half), uv: WHITE_UV, color: edge });
    mesh.vertices.push(Vertex { pos: pos2(xm, y - half), uv: WHITE_UV, color: center_color });
    mesh.vertices.push(Vertex { pos: pos2(x1, y - half), uv: WHITE_UV, color: edge });
    mesh.vertices.push(Vertex { pos: pos2(x0, y + half), uv: WHITE_UV, color: edge });
    mesh.vertices.push(Vertex { pos: pos2(xm, y + half), uv: WHITE_UV, color: center_color });
    mesh.vertices.push(Vertex { pos: pos2(x1, y + half), uv: WHITE_UV, color: edge });
    mesh.add_triangle(0, 1, 4);
    mesh.add_triangle(0, 4, 3);
    mesh.add_triangle(1, 2, 5);
    mesh.add_triangle(1, 5, 4);
    Shape::mesh(mesh)
}

/// 构建严格圆角矩形轮廓的竖向双色微渐变 GPU Mesh（凸多边形三角扇，圆角平滑零尖角溢出）。
fn build_rounded_vertical_gradient_shape(
    rect: Rect,
    radius: f32,
    top_color: Color32,
    bot_color: Color32,
) -> Shape {
    let w = rect.width();
    let h = rect.height();
    let r = radius.clamp(0.0, (w * 0.5).min(h * 0.5));
    if w < 4.0 || h < 4.0 {
        return Shape::rect_filled(rect, CornerRadius::same(r.round() as u8), top_color);
    }

    let segs_per_corner = if r > 1.5 { 5usize } else { 1usize };
    let mut perimeter = Vec::with_capacity(segs_per_corner * 4 + 4);

    let corners = [
        (pos2(rect.right() - r, rect.top() + r), -FRAC_PI_2, 0.0_f32),
        (pos2(rect.right() - r, rect.bottom() - r), 0.0_f32, FRAC_PI_2),
        (pos2(rect.left() + r, rect.bottom() - r), FRAC_PI_2, PI),
        (pos2(rect.left() + r, rect.top() + r), PI, PI + FRAC_PI_2),
    ];

    for (cc, a0, a1) in corners {
        for i in 0..=segs_per_corner {
            let t = i as f32 / segs_per_corner as f32;
            let a = a0 + (a1 - a0) * t;
            perimeter.push(pos2(cc.x + a.cos() * r, cc.y + a.sin() * r));
        }
    }

    let [tr, tg, tb, ta] = top_color.to_srgba_unmultiplied();
    let [br, bg, bb, ba] = bot_color.to_srgba_unmultiplied();
    let lerp_col = |t: f32| -> Color32 {
        let k = t.clamp(0.0, 1.0);
        let inv = 1.0 - k;
        Color32::from_rgba_unmultiplied(
            (tr as f32 * inv + br as f32 * k).round() as u8,
            (tg as f32 * inv + bg as f32 * k).round() as u8,
            (tb as f32 * inv + bb as f32 * k).round() as u8,
            (ta as f32 * inv + ba as f32 * k).round() as u8,
        )
    };

    let mut mesh = Mesh::default();
    let center = rect.center();
    mesh.vertices.push(Vertex {
        pos: center,
        uv: WHITE_UV,
        color: lerp_col(0.5),
    });

    let inv_h = 1.0 / h.max(1.0);
    for &pt in &perimeter {
        let ty = (pt.y - rect.top()) * inv_h;
        mesh.vertices.push(Vertex {
            pos: pt,
            uv: WHITE_UV,
            color: lerp_col(ty),
        });
    }

    let n = perimeter.len();
    for i in 0..n {
        let cur = 1 + i as u32;
        let next = 1 + ((i + 1) % n) as u32;
        mesh.add_triangle(0, cur, next);
    }

    Shape::mesh(mesh)
}

fn build_pill_tray_shapes(rect: Rect, radius: f32, accent: Color32) -> Vec<Shape> {
    if rect.width() <= 1.0 || rect.height() <= 1.0 {
        return Vec::new();
    }
    let mut shapes = Vec::with_capacity(6);
    let r_u8 = radius.clamp(0.0, 40.0).round() as u8;
    let cr = CornerRadius::same(r_u8);

    // 1. 极微外部暗底托衬
    shapes.push(Shape::rect_filled(
        rect.expand(0.7),
        CornerRadius::same(r_u8.saturating_add(1)),
        Color32::from_rgba_unmultiplied(0x02, 0x04, 0x0A, 0x52),
    ));

    // 2. 内凹竖向微渐变（顶部暗 3 模拟凹槽上沿投影，底部亮 4 模拟凹槽底缘冷反光）
    let [_, _, _, alpha] = palette::BG_TRAY.to_srgba_unmultiplied();
    let top_col = palette::shift_rgb(palette::BG_TRAY, -3, -3, -2, alpha);
    let bot_col = palette::shift_rgb(palette::BG_TRAY, 3, 5, 8, alpha);
    shapes.push(build_rounded_vertical_gradient_shape(
        rect, radius, top_col, bot_col,
    ));

    // 3. 1px 凹槽玻璃边界
    let border = palette::mix_color(palette::BORDER_TRAY, accent, 0.22, 145);
    shapes.push(Shape::rect_stroke(
        rect,
        cr,
        Stroke::new(1.0_f32, border),
        StrokeKind::Inside,
    ));

    // 4. 顶部内影 + 底部极细星辉受光丝（强化真实内凹工艺感）
    if rect.width() > 28.0 && rect.height() > 10.0 {
        let inset = (radius * 0.72).min(rect.width() * 0.2);
        shapes.push(build_fading_hairline_shape(
            rect.left() + inset,
            rect.right() - inset,
            rect.top() + 1.2,
            1.0,
            Color32::from_rgba_unmultiplied(0x01, 0x03, 0x08, 0x7A),
        ));
        shapes.push(build_fading_hairline_shape(
            rect.left() + inset,
            rect.right() - inset,
            rect.bottom() - 0.8,
            1.0,
            palette::mix_color(palette::STARLIGHT, accent, 0.30, 56),
        ));
    }

    shapes
}

fn build_glass_panel_shapes(
    rect: Rect,
    radius: f32,
    fill: Color32,
    accent: Color32,
    top_shimmer: bool,
) -> Vec<Shape> {
    if rect.width() <= 1.0 || rect.height() <= 1.0 {
        return Vec::new();
    }
    let mut shapes = Vec::with_capacity(9);
    let r_u8 = radius.clamp(0.0, 48.0).round() as u8;
    let cr = CornerRadius::same(r_u8);

    // 1. 外围双层柔和深空阴影（远景扩散光影 + 近景紧贴落影，消除扁平贴纸感）
    let far_shadow = rect.expand2(vec2(3.8, 4.2)).translate(vec2(0.0, 5.2));
    shapes.push(Shape::rect_filled(
        far_shadow,
        CornerRadius::same(r_u8.saturating_add(4)),
        Color32::from_rgba_unmultiplied(0x02, 0x04, 0x0A, 0x34),
    ));
    let near_shadow = rect.expand2(vec2(1.4, 1.8)).translate(vec2(0.0, 2.4));
    shapes.push(Shape::rect_filled(
        near_shadow,
        CornerRadius::same(r_u8.saturating_add(2)),
        Color32::from_rgba_unmultiplied(0x02, 0x04, 0x0A, 0x5A),
    ));

    // 2. 双色竖向冷星辉微渐变暗玻璃体（顶部略透冷星辉 +5~8 RGB，底部深邃收敛 -2）
    let [_, _, _, fill_a] = fill.to_srgba_unmultiplied();
    let top_base = palette::shift_rgb(fill, 4, 5, 8, fill_a);
    let top_col = palette::mix_color(top_base, accent, 0.055, fill_a);
    let bot_col = palette::shift_rgb(fill, -2, -2, -1, fill_a);
    shapes.push(build_rounded_vertical_gradient_shape(
        rect, radius, top_col, bot_col,
    ));

    // 3. 顶部极光折射溢光带与渐隐水晶高光细丝 (Specular Rim)
    if rect.width() > 24.0 && rect.height() > 14.0 {
        let inset = (radius * 0.65).min(rect.width() * 0.22);
        let x0 = rect.left() + inset;
        let xm = rect.center().x;
        let x1 = rect.right() - inset;
        let y_top = rect.top() + 1.1;

        if top_shimmer {
            let band_h = (rect.height() * 0.24).clamp(7.0, 26.0);
            let y_bot = (y_top + band_h).min(rect.bottom() - 2.0);

            // 顶部柔和极光溢光渐变面（左透明 -> 中极光淡晕 -> 右透明 -> 下渐隐）
            let mut band = Mesh::default();
            let c_edge = Color32::TRANSPARENT;
            let c_mid = palette::with_alpha(accent, 26);
            band.vertices.push(Vertex { pos: pos2(x0, y_top), uv: WHITE_UV, color: c_edge });
            band.vertices.push(Vertex { pos: pos2(xm, y_top), uv: WHITE_UV, color: c_mid });
            band.vertices.push(Vertex { pos: pos2(x1, y_top), uv: WHITE_UV, color: c_edge });
            band.vertices.push(Vertex { pos: pos2(x0, y_bot), uv: WHITE_UV, color: c_edge });
            band.vertices.push(Vertex { pos: pos2(xm, y_bot), uv: WHITE_UV, color: c_edge });
            band.vertices.push(Vertex { pos: pos2(x1, y_bot), uv: WHITE_UV, color: c_edge });
            band.add_triangle(0, 1, 4);
            band.add_triangle(0, 4, 3);
            band.add_triangle(1, 2, 5);
            band.add_triangle(1, 5, 4);
            shapes.push(Shape::mesh(band));

            // 顶部 1px 渐隐水晶高光细丝
            let rim_col = palette::mix_color(palette::STARLIGHT, accent, 0.34, 118);
            shapes.push(build_fading_hairline_shape(x0, x1, y_top, 1.15, rim_col));
        } else {
            // 非强调玻璃也铺设极微冷星辉高光丝，保证全站统一黑曜石水晶质感
            let subtle_rim = palette::mix_color(palette::STARLIGHT, accent, 0.20, 44);
            shapes.push(build_fading_hairline_shape(x0, x1, y_top, 1.0, subtle_rim));
        }
    }

    // 4. 外层 1px 玻璃描边（微混极光色，锐利不刺眼）
    let border_col = palette::mix_color(palette::BORDER_GLASS, accent, 0.34, 146);
    shapes.push(Shape::rect_stroke(
        rect,
        cr,
        Stroke::new(1.0_f32, border_col),
        StrokeKind::Inside,
    ));

    // 5. 极细内高光描边（0.75px 冷星辉内折射环，通透立体）
    if rect.width() > 8.0 && rect.height() > 8.0 {
        shapes.push(Shape::rect_stroke(
            rect.shrink(1.0),
            CornerRadius::same(r_u8.saturating_sub(1)),
            Stroke::new(0.75_f32, Color32::from_rgba_unmultiplied(0xE2, 0xEC, 0xFF, 0x16)),
            StrokeKind::Inside,
        ));
    }

    shapes
}

/// 暗玻璃容器卡片（内容尺寸自适应，底层自动绘制双层阴影、双色微渐变玻璃与顶部极光溢光）
#[allow(dead_code)]
pub fn glass_card(ui: &mut Ui, accent: Option<Color32>, add_contents: impl FnOnce(&mut Ui)) {
    let bg_slot = ui.painter().add(Shape::Noop);
    let inner = Frame::NONE
        .inner_margin(Margin::same(14))
        .show(ui, add_contents);
    let rect = inner.response.rect;
    let accent_col = accent.unwrap_or(palette::ICE_BLUE);
    let fill = accent
        .map(|c| palette::mix_color(palette::BG_CARD, c, 0.05, 226))
        .unwrap_or(palette::BG_GLASS);
    let shapes = build_glass_panel_shapes(rect, 14.0, fill, accent_col, accent.is_some());
    ui.painter().set(bg_slot, Shape::Vec(shapes));
}

/// 旗舰级顶栏圆角胶囊导航按钮（140-180ms 丝滑阻尼动效 + 渐变暗极光玻璃 + 底部 2px 双层流光条）
pub fn nav_pill_button(
    ui: &mut Ui,
    icon: IconKind,
    label: &str,
    active: bool,
    accent: Color32,
    elapsed: f32,
) -> Response {
    let font = FontId::proportional(12.5);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, palette::TEXT_PRIMARY);
    let icon_sz = 14.5_f32;
    let pad_l = 11.0_f32;
    let gap = 6.5_f32;
    let pad_r = 12.0_f32;
    let w = (pad_l + icon_sz + gap + galley.size().x + pad_r).ceil();
    let h = 32.0_f32;

    let (rect, response) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let hov = ui
        .ctx()
        .animate_bool_with_time(response.id.with("nav_hov"), response.hovered(), 0.14);
    let act = ui
        .ctx()
        .animate_bool_with_time(response.id.with("nav_act"), active, 0.18);

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let cr = CornerRadius::same(10);

        // 激活态极淡外部极光辉晕
        if act > 0.03 {
            p.rect_filled(
                rect.expand(1.4),
                CornerRadius::same(11),
                palette::with_alpha(accent, (24.0 * act) as u8),
            );
        }

        // 背景层次：静息全透明 -> 悬停平滑暗玻璃微渐变 -> 激活低饱和暗极光水晶渐变
        let vis = act.max(hov);
        if vis > 0.01 {
            let mix_tint = 0.17 * act + 0.05 * hov * (1.0 - act);
            let alpha = ((165.0 * hov).max(226.0 * act)).min(238.0) as u8;
            let base = palette::mix_color(palette::BG_GLASS_ACTIVE, accent, mix_tint, alpha);
            let top_c = palette::shift_rgb(base, 5, 6, 9, alpha);
            let bot_c = palette::shift_rgb(base, -2, -2, -1, alpha);
            p.add(build_rounded_vertical_gradient_shape(rect, 10.0, top_c, bot_c));

            let stroke_col = if act > 0.04 {
                let hov_boost = 28.0 * hov;
                palette::with_alpha(accent, (68.0 + 104.0 * act + hov_boost).min(220.0) as u8)
            } else {
                palette::mix_color(palette::BORDER_GLASS, palette::STARLIGHT, 0.35 * hov, (110.0 * hov) as u8)
            };
            p.rect_stroke(rect, cr, Stroke::new(1.0_f32, stroke_col), StrokeKind::Inside);

            // 顶部渐隐高光细丝（悬停时轻显，激活时晶亮）
            if rect.width() > 22.0 {
                let rim_a = ((34.0 * hov).max(76.0 * act)) as u8;
                let rim_c = palette::mix_color(palette::STARLIGHT, accent, 0.42 * act, rim_a);
                p.add(build_fading_hairline_shape(
                    rect.left() + 8.0,
                    rect.right() - 8.0,
                    rect.top() + 1.0,
                    1.0,
                    rim_c,
                ));
            }
        }

        // 激活态底部 2px 双层极光流光指示条（丝滑居中展开）
        if act > 0.02 {
            let bar_w = (rect.width() * 0.46 * act).max(12.0 * act);
            let bar_rect = Rect::from_center_size(
                pos2(rect.center().x, rect.bottom() - 2.0),
                vec2(bar_w, 2.2),
            );
            p.rect_filled(
                bar_rect.expand2(vec2(4.0, 1.8)),
                CornerRadius::same(4),
                palette::with_alpha(accent, (62.0 * act) as u8),
            );
            p.rect_filled(
                bar_rect,
                CornerRadius::same(2),
                palette::with_alpha(accent, (240.0 * act) as u8),
            );
            let core_rect = Rect::from_center_size(
                pos2(rect.center().x, rect.bottom() - 2.0),
                vec2((bar_w * 0.42).max(4.0 * act), 1.1),
            );
            p.rect_filled(
                core_rect,
                CornerRadius::same(1),
                palette::with_alpha(palette::STARLIGHT, (165.0 * act) as u8),
            );
        }

        let icon_mix = (act + 0.58 * hov * (1.0 - act)).clamp(0.0, 1.0);
        let icon_col = palette::mix_color(palette::TEXT_SECONDARY, accent, icon_mix, 255);
        let text_col = if act > 0.5 {
            palette::mix_color(palette::TEXT_PRIMARY, palette::STARLIGHT, act, 255)
        } else {
            palette::mix_color(palette::TEXT_SECONDARY, palette::STARLIGHT, (hov * 0.85 + act).clamp(0.0, 1.0), 255)
        };

        let icon_center = pos2(rect.left() + pad_l + icon_sz * 0.5, rect.center().y);
        paint_icon(p, icon_center, icon_sz, icon, icon_col, elapsed);

        let text_pos = pos2(
            rect.left() + pad_l + icon_sz + gap,
            rect.center().y - galley.size().y * 0.5,
        );
        p.galley(text_pos, galley, text_col);
    }

    response
}

/// 旗舰级暗玻璃操作胶囊按钮（140ms 丝滑阻尼悬停 + 双色渐变水晶底 + 渐隐高光细丝，绝无刺眼纯色死底）
pub fn action_pill_button(
    ui: &mut Ui,
    icon: Option<IconKind>,
    label: &str,
    accent: Color32,
    primary: bool,
    elapsed: f32,
) -> Response {
    let font = FontId::proportional(12.0);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, palette::TEXT_PRIMARY);
    let icon_sz = if icon.is_some() { 13.5_f32 } else { 0.0 };
    let gap = if icon.is_some() && !label.is_empty() { 6.0_f32 } else { 0.0 };
    let pad_x = if label.is_empty() { 8.0_f32 } else { 11.5_f32 };
    let w = (pad_x * 2.0 + icon_sz + gap + galley.size().x).ceil();
    let h = 28.0_f32;

    let (rect, response) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let hov = ui
        .ctx()
        .animate_bool_with_time(response.id.with("act_hov"), response.hovered(), 0.14);
    let prs = ui.ctx().animate_bool_with_time(
        response.id.with("act_prs"),
        response.is_pointer_button_down_on(),
        0.08,
    );

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let cr = CornerRadius::same(14);

        let fill = if primary {
            let tint = 0.17 + 0.10 * hov + 0.07 * prs;
            palette::mix_color(palette::BG_ELEVATED, accent, tint, 238)
        } else {
            let tint = 0.04 + 0.10 * hov + 0.06 * prs;
            palette::mix_color(palette::BG_GLASS_STRONG, accent, tint, 228)
        };
        let border = if primary {
            palette::with_alpha(accent, (148.0 + 78.0 * hov + 20.0 * prs).min(248.0) as u8)
        } else {
            palette::mix_color(palette::BORDER_GLASS, accent, 0.24 + 0.56 * hov, (150.0 + 60.0 * hov) as u8)
        };

        // 双层柔和悬停极光外晕
        if hov > 0.02 || primary {
            let outer_a = if primary {
                (16.0 + 22.0 * hov) as u8
            } else {
                (18.0 * hov) as u8
            };
            let inner_a = if primary {
                (26.0 + 28.0 * hov) as u8
            } else {
                (26.0 * hov) as u8
            };
            p.rect_filled(rect.expand(2.6), CornerRadius::same(16), palette::with_alpha(accent, outer_a));
            p.rect_filled(rect.expand(1.2), CornerRadius::same(15), palette::with_alpha(accent, inner_a));
        }

        // 双色竖向微渐变胶囊面
        let [_, _, _, fa] = fill.to_srgba_unmultiplied();
        let top_shift = if prs > 0.5 { 1 } else { 5 };
        let top_c = palette::shift_rgb(fill, top_shift, top_shift + 1, top_shift + 3, fa);
        let bot_c = palette::shift_rgb(fill, -2, -2, -1, fa);
        p.add(build_rounded_vertical_gradient_shape(rect, 14.0, top_c, bot_c));
        p.rect_stroke(rect, cr, Stroke::new(1.0_f32, border), StrokeKind::Inside);

        // 顶部渐隐高光折射细丝
        if rect.width() > 22.0 {
            let rim_a = if primary {
                (62.0 + 36.0 * hov) as u8
            } else {
                (30.0 + 36.0 * hov) as u8
            };
            p.add(build_fading_hairline_shape(
                rect.left() + 9.0,
                rect.right() - 9.0,
                rect.top() + 1.0,
                1.0,
                palette::mix_color(palette::STARLIGHT, accent, 0.25, rim_a),
            ));
        }

        let mut cursor_x = rect.left() + pad_x;
        if let Some(kind) = icon {
            let ic = pos2(cursor_x + icon_sz * 0.5, rect.center().y);
            let icon_col = if primary {
                palette::mix_color(accent, palette::STARLIGHT, 0.18 * hov, 255)
            } else {
                palette::mix_color(palette::TEXT_SECONDARY, accent, 0.30 + 0.70 * hov, 255)
            };
            paint_icon(p, ic, icon_sz, kind, icon_col, elapsed);
            cursor_x += icon_sz + gap;
        }
        if !label.is_empty() {
            let text_col = if primary {
                palette::STARLIGHT
            } else {
                palette::mix_color(palette::TEXT_PRIMARY, palette::STARLIGHT, hov, 255)
            };
            p.galley(
                pos2(cursor_x, rect.center().y - galley.size().y * 0.5),
                galley,
                text_col,
            );
        }
    }

    response
}

/// 呼吸发光状态胶囊（左侧脉冲光点 + 半透明暗玻璃状态标签）
pub fn status_beacon(ui: &mut Ui, label: &str, color: Color32, pulsing: bool, elapsed: f32) {
    let font = FontId::proportional(11.5);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, palette::STARLIGHT);
    let w = (10.0 + 10.0 + 6.0 + galley.size().x + 11.0).ceil();
    let h = 26.0_f32;
    let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let cr = CornerRadius::same(13);
        let fill = palette::mix_color(palette::BG_GLASS_STRONG, color, 0.11, 224);
        let border = palette::with_alpha(color, 115);

        p.rect_filled(rect, cr, fill);
        p.rect_stroke(rect, cr, Stroke::new(1.0_f32, border), StrokeKind::Inside);

        let dot_c = pos2(rect.left() + 14.0, rect.center().y);
        if pulsing {
            let phase = (elapsed * 2.6).sin() * 0.5 + 0.5;
            let halo_r = 5.2 + phase * 3.4;
            let halo_a = (86.0 * (1.0 - phase * 0.65)) as u8;
            p.circle_filled(dot_c, halo_r, palette::with_alpha(color, halo_a));
        } else {
            p.circle_filled(dot_c, 5.2, palette::with_alpha(color, 44));
        }
        p.circle_filled(dot_c, 3.2, color);
        p.circle_filled(dot_c + vec2(-0.8, -0.8), 1.1, palette::STARLIGHT);

        p.galley(
            pos2(rect.left() + 24.0, rect.center().y - galley.size().y * 0.5),
            galley,
            palette::mix_color(palette::STARLIGHT, color, 0.35, 255),
        );
    }
}

/// 平滑抗锯齿发光环形仪表（支持任意 0.0..=1.0 比例、中心主值与标题）
pub fn paint_metric_ring(
    painter: &Painter,
    center: Pos2,
    radius: f32,
    ratio: f32,
    color: Color32,
    thickness: f32,
    title: &str,
    value: &str,
) {
    let clamped = ratio.clamp(0.0, 1.0);
    let r = radius.max(12.0);
    let th = thickness.clamp(2.0, r * 0.45);

    // 底层完整暗轨
    painter.circle_stroke(
        center,
        r,
        Stroke::new(th, palette::with_alpha(palette::BORDER_GLASS, 145)),
    );

    // 发光进度弧（12 点钟起顺时针）
    if clamped > 0.005 {
        let start = -FRAC_PI_2;
        let end = start + clamped * TAU;
        let segs = ((clamped * 48.0).ceil() as usize).clamp(8, 56);
        let pts = arc_points(center, r, start, end, segs);

        // 外柔光晕弧
        painter.add(Shape::line(
            pts.clone(),
            Stroke::new(th + 4.2, palette::with_alpha(color, 36)),
        ));
        // 主抗锯齿弧
        painter.add(Shape::line(pts.clone(), Stroke::new(th, color)));

        // 末端发光亮点
        if let Some(&tip) = pts.last() {
            painter.circle_filled(tip, th * 0.95, palette::with_alpha(color, 80));
            painter.circle_filled(tip, th * 0.52, palette::STARLIGHT);
        }
    }

    // 环心排版
    let val_sz = (r * 0.40).clamp(11.0, 18.0);
    let title_sz = (r * 0.25).clamp(9.0, 11.5);
    painter.text(
        center + vec2(0.0, -r * 0.14),
        Align2::CENTER_CENTER,
        value,
        FontId::proportional(val_sz),
        palette::STARLIGHT,
    );
    painter.text(
        center + vec2(0.0, r * 0.28),
        Align2::CENTER_CENTER,
        title,
        FontId::proportional(title_sz),
        palette::TEXT_MUTED,
    );
}

/// 带柔和渐变面积填充与末端发光点的实时火花折线图
pub fn paint_sparkline(painter: &Painter, rect: Rect, values: &[f32], color: Color32) {
    if rect.width() < 8.0 || rect.height() < 6.0 {
        return;
    }

    // 极简暗底网格基线
    let mid_y = rect.center().y;
    painter.line_segment(
        [pos2(rect.left(), mid_y), pos2(rect.right(), mid_y)],
        Stroke::new(0.75_f32, palette::with_alpha(palette::BORDER_GLASS, 88)),
    );

    if values.len() < 2 {
        painter.line_segment(
            [pos2(rect.left() + 2.0, rect.bottom() - 4.0), pos2(rect.right() - 2.0, rect.bottom() - 4.0)],
            Stroke::new(1.1_f32, palette::with_alpha(color, 72)),
        );
        return;
    }

    let mut min_v = f32::INFINITY;
    let mut max_v = f32::NEG_INFINITY;
    for &v in values {
        if v.is_finite() {
            min_v = min_v.min(v);
            max_v = max_v.max(v);
        }
    }
    if !min_v.is_finite() || !max_v.is_finite() {
        return;
    }
    let span = (max_v - min_v).max(1.0);
    let pad_y = 3.0_f32;
    let usable_h = (rect.height() - pad_y * 2.0).max(2.0);
    let n = values.len();

    let mut pts = Vec::with_capacity(n);
    for (i, &v) in values.iter().enumerate() {
        let tx = i as f32 / (n - 1) as f32;
        let ty = ((v - min_v) / span).clamp(0.0, 1.0);
        let x = rect.left() + tx * rect.width();
        let y = rect.bottom() - pad_y - ty * usable_h;
        pts.push(pos2(x, y));
    }

    // 渐变面积填充 Mesh（顶部微光 -> 底部透明）
    let mut mesh = Mesh::default();
    let top_col = palette::with_alpha(color, 64);
    let bot_col = palette::with_alpha(color, 4);
    for (i, &pt) in pts.iter().enumerate() {
        let idx = (i * 2) as u32;
        mesh.vertices.push(Vertex { pos: pt, uv: WHITE_UV, color: top_col });
        mesh.vertices.push(Vertex { pos: pos2(pt.x, rect.bottom()), uv: WHITE_UV, color: bot_col });
        if i + 1 < pts.len() {
            mesh.add_triangle(idx, idx + 1, idx + 2);
            mesh.add_triangle(idx + 2, idx + 1, idx + 3);
        }
    }
    painter.add(Shape::mesh(mesh));

    // 主抗锯齿折线
    painter.add(Shape::line(pts.clone(), Stroke::new(1.6_f32, color)));

    // 末端发光节点
    if let Some(&last) = pts.last() {
        painter.circle_filled(last, 5.2, palette::with_alpha(color, 64));
        painter.circle_filled(last, 2.5, palette::STARLIGHT);
    }
}

/// 底部 Soul 六层一镜到底快捷胶囊（带真实状态色点、柔和发光边与激活微流光）
pub fn layer_dock_pill(
    ui: &mut Ui,
    label: &str,
    status_color: Color32,
    active: bool,
    accent: Color32,
    elapsed: f32,
) -> Response {
    let font = FontId::proportional(12.0);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, palette::TEXT_PRIMARY);
    let w = (10.0 + 7.0 + 6.0 + galley.size().x + 11.0).ceil();
    let h = 28.0_f32;

    let (rect, response) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let hov = ui
        .ctx()
        .animate_bool_with_time(response.id.with("dock_hov"), response.hovered(), 0.14);
    let act = ui
        .ctx()
        .animate_bool_with_time(response.id.with("dock_act"), active, 0.18);

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let cr = CornerRadius::same(14);

        let vis = act.max(hov);
        if vis > 0.01 {
            let tint = 0.22 * act + 0.06 * hov * (1.0 - act);
            let alpha = ((175.0 * hov).max(232.0 * act)).min(242.0) as u8;
            let fill = palette::mix_color(palette::BG_GLASS_ACTIVE, accent, tint, alpha);
            let top_c = palette::shift_rgb(fill, 5, 6, 9, alpha);
            let bot_c = palette::shift_rgb(fill, -2, -2, -1, alpha);

            if act > 0.04 {
                p.rect_filled(
                    rect.expand(1.5),
                    CornerRadius::same(15),
                    palette::with_alpha(accent, (26.0 * act) as u8),
                );
            }
            p.add(build_rounded_vertical_gradient_shape(rect, 14.0, top_c, bot_c));

            let stroke_col = if act > 0.04 {
                palette::with_alpha(accent, (105.0 + 115.0 * act + 20.0 * hov).min(240.0) as u8)
            } else {
                palette::mix_color(palette::BORDER_GLASS, palette::STARLIGHT, 0.45 * hov, (118.0 * hov) as u8)
            };
            p.rect_stroke(rect, cr, Stroke::new(1.0_f32, stroke_col), StrokeKind::Inside);

            if rect.width() > 24.0 {
                let rim_a = ((34.0 * hov).max(74.0 * act)) as u8;
                p.add(build_fading_hairline_shape(
                    rect.left() + 9.0,
                    rect.right() - 9.0,
                    rect.top() + 1.0,
                    1.0,
                    palette::mix_color(palette::STARLIGHT, accent, 0.35 * act, rim_a),
                ));
            }
        }

        // 激活态底部极细双层流光指示
        if act > 0.04 {
            let bar_w = (rect.width() * 0.44 * act).max(10.0 * act);
            let bar = Rect::from_center_size(
                pos2(rect.center().x, rect.bottom() - 1.8),
                vec2(bar_w, 2.0),
            );
            p.rect_filled(
                bar.expand2(vec2(3.5, 1.4)),
                CornerRadius::same(4),
                palette::with_alpha(accent, (56.0 * act) as u8),
            );
            p.rect_filled(bar, CornerRadius::same(2), palette::with_alpha(accent, (230.0 * act) as u8));
        }

        // 真实状态色点（激活态双层呼吸光晕）
        let dot_c = pos2(rect.left() + 13.5, rect.center().y);
        if active {
            let pulse = 0.5 + 0.5 * (elapsed * 3.0).sin();
            p.circle_filled(dot_c, 6.2 + pulse * 2.4, palette::with_alpha(status_color, 36));
            p.circle_filled(dot_c, 4.4 + pulse * 1.6, palette::with_alpha(status_color, 76));
        } else {
            p.circle_filled(dot_c, 4.5 + hov * 1.2, palette::with_alpha(status_color, (34.0 + 28.0 * hov) as u8));
        }
        p.circle_filled(dot_c, 2.7, status_color);
        p.circle_filled(dot_c + vec2(-0.7, -0.7), 0.95, palette::STARLIGHT);

        let text_col = palette::mix_color(
            palette::TEXT_SECONDARY,
            palette::STARLIGHT,
            (hov * 0.85 + act).clamp(0.0, 1.0),
            255,
        );
        p.galley(
            pos2(rect.left() + 22.0, rect.center().y - galley.size().y * 0.5),
            galley,
            text_col,
        );
    }

    response
}

/// 精致暗玻璃迷你滑动开关（替代默认方框 checkbox，用于顶栏「关窗停 Core」等开关）
pub fn toggle_pill_switch(ui: &mut Ui, on: &mut bool, label: &str, accent: Color32) -> Response {
    let font = FontId::proportional(11.5);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, palette::TEXT_SECONDARY);
    let track_w = 28.0_f32;
    let track_h = 16.0_f32;
    let w = (8.0 + track_w + 7.0 + galley.size().x + 9.0).ceil();
    let h = 26.0_f32;

    let (rect, mut response) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }

    let anim = ui
        .ctx()
        .animate_bool_with_time(response.id.with("sw_on"), *on, 0.14);
    let hov = ui
        .ctx()
        .animate_bool_with_time(response.id.with("sw_hov"), response.hovered(), 0.12);

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let cr = CornerRadius::same(13);
        let bg = palette::mix_color(palette::BG_GLASS_STRONG, accent, 0.06 * anim + 0.04 * hov, 210);
        let bd = palette::mix_color(palette::BORDER_GLASS, accent, 0.35 * anim + 0.25 * hov, 145);
        p.rect_filled(rect, cr, bg);
        p.rect_stroke(rect, cr, Stroke::new(1.0_f32, bd), StrokeKind::Inside);

        let track_rect = Rect::from_min_size(
            pos2(rect.left() + 7.0, rect.center().y - track_h * 0.5),
            vec2(track_w, track_h),
        );
        let track_fill = palette::mix_color(palette::BG_INPUT, accent, 0.36 * anim, 240);
        let track_bd = palette::mix_color(palette::BORDER_GLASS, accent, 0.72 * anim, 190);
        p.rect_filled(track_rect, CornerRadius::same(8), track_fill);
        p.rect_stroke(track_rect, CornerRadius::same(8), Stroke::new(1.0_f32, track_bd), StrokeKind::Inside);

        let knob_x = track_rect.left() + 8.0 + anim * (track_w - 16.0);
        let knob_c = pos2(knob_x, track_rect.center().y);
        if anim > 0.1 {
            p.circle_filled(knob_c, 6.4, palette::with_alpha(accent, (64.0 * anim) as u8));
        }
        p.circle_filled(
            knob_c,
            4.8,
            palette::mix_color(palette::TEXT_SECONDARY, palette::STARLIGHT, anim, 255),
        );

        let txt_col = palette::mix_color(palette::TEXT_SECONDARY, palette::TEXT_PRIMARY, anim * 0.7 + hov * 0.3, 255);
        p.galley(
            pos2(track_rect.right() + 7.0, rect.center().y - galley.size().y * 0.5),
            galley,
            txt_col,
        );
    }

    response
}

/// 审计文本是否不含 Windows `msyh.ttc` 易乱码（豆腐块 `□`）的 Unicode Emoji / 装饰符号。
///
/// 返回 `true` 表示安全洁净（0 豆腐块风险）；返回 `false` 表示检出易乱码符号。
/// 注：允许中文汉字、ASCII、全角中文标点与系统字体原生支持的罗马数字 `Ⅰ–Ⅵ` (`U+2160..=U+216B`)。
pub fn check_text_no_tofu_symbols(text: &str) -> bool {
    const FORBIDDEN_CHARS: &[char] = &[
        '✦', '✧', '⌕', '🛡', '🦋', '🌌', '↻', '⇄', '↔', '♥', '♡', '⚡', '🔍', '📸', '⚠', '●', '○',
        '★', '☆', '✨', '🔥', '💡', '🎯', '🚀', '⚙', '❖', '◆', '◇', '■', '□',
    ];

    for ch in text.chars() {
        if FORBIDDEN_CHARS.contains(&ch) {
            return false;
        }
        let cp = ch as u32;
        // 拦截高风险 Emoji、Misc Technical、Dingbats、Arrows(除常见外)、Misc Symbols 与 Variation Selector
        let is_high_risk_block = matches!(
            cp,
            0x2190..=0x21FF   // Arrows (↻ ⇄ ↔ 等)
            | 0x2300..=0x23FF // Misc Technical (⌕ ⚙ 等)
            | 0x25A0..=0x25FF // Geometric Shapes (● ○ ◆ □ 等)
            | 0x2600..=0x27BF // Misc Symbols & Dingbats (✦ ✧ ♥ ⚡ ⚠ ✨ 等)
            | 0x2B00..=0x2BFF // Misc Symbols and Arrows
            | 0xFE00..=0xFE0F // Variation Selectors (Emoji 变体选择符)
            | 0x1F000..=0x1FAFF // Supplemental Emoji & Pictographs (🦋 🌌 🛡 🔍 📸 等)
        );
        if is_high_risk_block {
            return false;
        }
    }
    true
}

// ── 内部矢量几何辅助 ────────────────────────────────────────────────────────

fn ellipse_point(c: Pos2, rx: f32, ry: f32, tilt: f32, theta: f32) -> Pos2 {
    let lx = theta.cos() * rx;
    let ly = theta.sin() * ry;
    let ct = tilt.cos();
    let st = tilt.sin();
    pos2(c.x + lx * ct - ly * st, c.y + lx * st + ly * ct)
}

fn ellipse_points(c: Pos2, rx: f32, ry: f32, tilt: f32, segs: usize) -> Vec<Pos2> {
    let mut pts = Vec::with_capacity(segs);
    for i in 0..segs {
        let th = (i as f32 / segs as f32) * TAU;
        pts.push(ellipse_point(c, rx, ry, tilt, th));
    }
    pts
}

fn arc_points(c: Pos2, r: f32, start: f32, end: f32, segs: usize) -> Vec<Pos2> {
    let n = segs.max(2);
    let mut pts = Vec::with_capacity(n + 1);
    for i in 0..=n {
        let th = start + (end - start) * (i as f32 / n as f32);
        pts.push(pos2(c.x + th.cos() * r, c.y + th.sin() * r));
    }
    pts
}

fn paint_four_point_star(painter: &Painter, c: Pos2, r: f32, color: Color32) {
    // 凹四角星用两个交叉窄菱形绘制，避免 convex_polygon 凹多边形问题
    let w = r * 0.28;
    let vert = vec![
        c + vec2(0.0, -r),
        c + vec2(w, 0.0),
        c + vec2(0.0, r),
        c + vec2(-w, 0.0),
    ];
    let horiz = vec![
        c + vec2(-r, 0.0),
        c + vec2(0.0, -w),
        c + vec2(r, 0.0),
        c + vec2(0.0, w),
    ];
    painter.add(Shape::convex_polygon(vert, color, Stroke::NONE));
    painter.add(Shape::convex_polygon(horiz, color, Stroke::NONE));
    painter.circle_filled(c, (w * 0.55).max(1.0), palette::STARLIGHT);
}
