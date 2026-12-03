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

/// 绘制多层暗玻璃面板（柔和底阴影 + 半透明暗玻璃底 + 1px 极光内高光描边 + 可选顶部极光溢光带）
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

fn build_glass_panel_shapes(
    rect: Rect,
    radius: f32,
    fill: Color32,
    accent: Color32,
    top_shimmer: bool,
) -> Vec<Shape> {
    let mut shapes = Vec::with_capacity(7);
    let r_u8 = radius.clamp(0.0, 48.0).round() as u8;
    let cr = CornerRadius::same(r_u8);

    // 1. 底部柔和深空投影
    let shadow_rect = rect.expand2(vec2(1.5, 2.0)).translate(vec2(0.0, 3.0));
    shapes.push(Shape::rect_filled(
        shadow_rect,
        CornerRadius::same(r_u8.saturating_add(2)),
        Color32::from_rgba_unmultiplied(0x02, 0x04, 0x0A, 0x62),
    ));

    // 2. 主体半透明暗玻璃底
    shapes.push(Shape::rect_filled(rect, cr, fill));

    // 3. 顶部微弱极光折射带（左透明 -> 中极光淡晕 -> 右透明）
    if top_shimmer && rect.width() > 24.0 && rect.height() > 14.0 {
        let inset = (radius * 0.65).min(rect.width() * 0.22);
        let x0 = rect.left() + inset;
        let xm = rect.center().x;
        let x1 = rect.right() - inset;
        let y_top = rect.top() + 1.0;
        let band_h = (rect.height() * 0.22).clamp(6.0, 22.0);
        let y_bot = (y_top + band_h).min(rect.bottom() - 2.0);

        // 顶部柔和极光溢光渐变面
        let mut band = Mesh::default();
        let c_edge = Color32::TRANSPARENT;
        let c_mid = palette::with_alpha(accent, 22);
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

        // 顶部 1px 玻璃边缘高光线（双段微光）
        let line_c = palette::mix_color(palette::STARLIGHT, accent, 0.35, 92);
        shapes.push(Shape::line_segment(
            [pos2(x0 + (xm - x0) * 0.25, y_top), pos2(x1 - (x1 - xm) * 0.25, y_top)],
            Stroke::new(1.0_f32, line_c),
        ));
    }

    // 4. 外层 1px 玻璃描边（微混极光色，不刺眼）
    let border_col = palette::mix_color(palette::BORDER_GLASS, accent, 0.32, 138);
    shapes.push(Shape::rect_stroke(
        rect,
        cr,
        Stroke::new(1.0_f32, border_col),
        StrokeKind::Inside,
    ));

    // 5. 极细内高光描边（增加折射通透感）
    if rect.width() > 8.0 && rect.height() > 8.0 {
        shapes.push(Shape::rect_stroke(
            rect.shrink(1.0),
            CornerRadius::same(r_u8.saturating_sub(1)),
            Stroke::new(0.75_f32, Color32::from_rgba_unmultiplied(0xE2, 0xEC, 0xFF, 0x12)),
            StrokeKind::Inside,
        ));
    }

    shapes
}

/// 暗玻璃容器卡片（内容尺寸自适应，底层自动绘制多层阴影、半透明玻璃与顶部极光溢光）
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

/// 旗舰级顶栏圆角胶囊导航按钮（激活态为低饱和暗极光玻璃 + 发光边 + 底部 2px 流光条，绝无刺眼纯色死底）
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
        let cr = CornerRadius::same(11);

        // 背景层次：静息全透明 -> 悬停微亮暗玻璃 -> 激活低饱和暗极光玻璃
        if act > 0.01 || hov > 0.01 {
            let base = if act >= hov {
                palette::mix_color(palette::BG_GLASS_ACTIVE, accent, 0.15 * act, (215.0 * act) as u8)
            } else {
                palette::with_alpha(palette::BG_GLASS_HOVER, (185.0 * hov) as u8)
            };
            p.rect_filled(rect, cr, base);

            let stroke_col = if act > 0.05 {
                palette::with_alpha(accent, (65.0 + 100.0 * act) as u8)
            } else {
                palette::with_alpha(palette::STARLIGHT, (45.0 * hov) as u8)
            };
            p.rect_stroke(rect, cr, Stroke::new(1.0_f32, stroke_col), StrokeKind::Inside);
        }

        // 激活态顶部微光反光线 + 底部 2px 流光指示条
        if act > 0.02 {
            let shimmer_inset = 10.0_f32;
            if rect.width() > shimmer_inset * 2.0 {
                p.line_segment(
                    [
                        pos2(rect.left() + shimmer_inset, rect.top() + 1.0),
                        pos2(rect.right() - shimmer_inset, rect.top() + 1.0),
                    ],
                    Stroke::new(1.0_f32, palette::with_alpha(palette::STARLIGHT, (52.0 * act) as u8)),
                );
            }
            let bar_w = (rect.width() * 0.44 * act).max(12.0 * act);
            let bar_rect = Rect::from_center_size(
                pos2(rect.center().x, rect.bottom() - 2.0),
                vec2(bar_w, 2.2),
            );
            p.rect_filled(
                bar_rect.expand2(vec2(3.0, 1.5)),
                CornerRadius::same(4),
                palette::with_alpha(accent, (55.0 * act) as u8),
            );
            p.rect_filled(
                bar_rect,
                CornerRadius::same(2),
                palette::with_alpha(accent, (235.0 * act) as u8),
            );
        }

        let icon_col = if active {
            accent
        } else {
            palette::mix_color(palette::TEXT_SECONDARY, accent, 0.55 * hov, 255)
        };
        let text_col = if active {
            palette::STARLIGHT
        } else {
            palette::mix_color(palette::TEXT_SECONDARY, palette::TEXT_PRIMARY, hov, 255)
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

/// 旗舰级暗玻璃操作胶囊按钮（用于「同步实时遥测」「进入工作台」等，彻底告别白底黑字默认按钮）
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
    let pad_x = if label.is_empty() { 8.0_f32 } else { 11.0_f32 };
    let w = (pad_x * 2.0 + icon_sz + gap + galley.size().x).ceil();
    let h = 28.0_f32;

    let (rect, response) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let hov = ui
        .ctx()
        .animate_bool_with_time(response.id.with("act_hov"), response.hovered(), 0.12);
    let pressed = response.is_pointer_button_down_on();

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let cr = CornerRadius::same(14);

        let fill = if primary {
            let tint = if pressed { 0.28 } else { 0.18 + 0.10 * hov };
            palette::mix_color(palette::BG_ELEVATED, accent, tint, 238)
        } else {
            let tint = if pressed { 0.16 } else { 0.04 + 0.09 * hov };
            palette::mix_color(palette::BG_GLASS_STRONG, accent, tint, 224)
        };
        let border = if primary {
            palette::with_alpha(accent, (150.0 + 75.0 * hov) as u8)
        } else {
            palette::mix_color(palette::BORDER_GLASS, accent, 0.25 + 0.55 * hov, 165)
        };

        // 悬停外微光
        if hov > 0.05 || primary {
            let glow_a = if primary {
                (22.0 + 26.0 * hov) as u8
            } else {
                (26.0 * hov) as u8
            };
            p.rect_filled(rect.expand(1.5), CornerRadius::same(15), palette::with_alpha(accent, glow_a));
        }

        p.rect_filled(rect, cr, fill);
        p.rect_stroke(rect, cr, Stroke::new(1.0_f32, border), StrokeKind::Inside);

        // 顶部细微高光折射
        if rect.width() > 24.0 {
            p.line_segment(
                [
                    pos2(rect.left() + 10.0, rect.top() + 1.0),
                    pos2(rect.right() - 10.0, rect.top() + 1.0),
                ],
                Stroke::new(
                    1.0_f32,
                    palette::with_alpha(palette::STARLIGHT, if primary { 64 } else { 32 }),
                ),
            );
        }

        let mut cursor_x = rect.left() + pad_x;
        if let Some(kind) = icon {
            let ic = pos2(cursor_x + icon_sz * 0.5, rect.center().y);
            let icon_col = if primary || hov > 0.2 {
                accent
            } else {
                palette::TEXT_SECONDARY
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
        .animate_bool_with_time(response.id.with("dock_hov"), response.hovered(), 0.12);
    let act = ui
        .ctx()
        .animate_bool_with_time(response.id.with("dock_act"), active, 0.18);

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let cr = CornerRadius::same(14);

        if act > 0.01 || hov > 0.01 {
            let fill = if act >= hov {
                palette::mix_color(palette::BG_GLASS_ACTIVE, accent, 0.22 * act, (230.0 * act) as u8)
            } else {
                palette::with_alpha(palette::BG_GLASS_HOVER, (175.0 * hov) as u8)
            };
            let stroke_col = if act > 0.05 {
                palette::with_alpha(accent, (105.0 + 115.0 * act) as u8)
            } else {
                palette::with_alpha(palette::STARLIGHT, (52.0 * hov) as u8)
            };
            p.rect_filled(rect, cr, fill);
            p.rect_stroke(rect, cr, Stroke::new(1.0_f32, stroke_col), StrokeKind::Inside);
        }

        // 激活态底部极细流光指示
        if act > 0.04 {
            let bar_w = (rect.width() * 0.42 * act).max(10.0 * act);
            let bar = Rect::from_center_size(
                pos2(rect.center().x, rect.bottom() - 1.8),
                vec2(bar_w, 2.0),
            );
            p.rect_filled(bar, CornerRadius::same(2), palette::with_alpha(accent, (220.0 * act) as u8));
        }

        // 真实状态色点（激活态呼吸光晕）
        let dot_c = pos2(rect.left() + 13.5, rect.center().y);
        if active {
            let pulse = 0.5 + 0.5 * (elapsed * 3.0).sin();
            p.circle_filled(dot_c, 4.6 + pulse * 2.2, palette::with_alpha(status_color, 72));
        } else {
            p.circle_filled(dot_c, 4.4, palette::with_alpha(status_color, 34));
        }
        p.circle_filled(dot_c, 2.7, status_color);

        let text_col = if active {
            palette::STARLIGHT
        } else {
            palette::mix_color(palette::TEXT_SECONDARY, palette::TEXT_PRIMARY, hov, 255)
        };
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
