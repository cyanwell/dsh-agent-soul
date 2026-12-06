use crate::liquid_glass::chamfered_rect_points;
use crate::theme::{
    active_palette, active_theme, bold_family_for, font_family_bold, font_family_serif, palette,
    serif_family_for, type_scale, ThemeId, ThemePalette,
};
use egui::epaint::{Mesh, Vertex, WHITE_UV};
use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Layout, Margin,
    Painter, Pos2, Rect, Response, RichText, Sense, Shape, Stroke, StrokeKind, Ui,
};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

// ═════════════════════════════════════════════════════════════════════════════
// 三阶排印原语（真 Bold / 展示 Serif / 等宽遥测 Mono · 严格对齐 6 档 Type Scale）
// ═════════════════════════════════════════════════════════════════════════════

/// 真 Bold 字重富文本（自动使用 `FontFamily::Name("Bold")`，下限锁定 `type_scale::MICRO`）。
#[allow(dead_code)]
#[inline]
pub fn bold_text(s: impl Into<String>, size: f32, color: Color32) -> RichText {
    RichText::new(s.into())
        .font(FontId::new(size.max(type_scale::MICRO), font_family_bold()))
        .color(color)
}

/// 展示衬线标题富文本（自动使用 `FontFamily::Name("Serif")`，适合天青宋韵编辑部大标题与引文）。
#[allow(dead_code)]
#[inline]
pub fn serif_heading(s: impl Into<String>, size: f32, color: Color32) -> RichText {
    RichText::new(s.into())
        .font(FontId::new(size.max(type_scale::SUBTITLE), font_family_serif()))
        .color(color)
}

/// 等宽代码 / 遥测指标富文本（下限锁定 `type_scale::MICRO`）。
#[allow(dead_code)]
#[inline]
pub fn mono_meta(s: impl Into<String>, size: f32, color: Color32) -> RichText {
    RichText::new(s.into())
        .font(FontId::monospace(size.max(type_scale::MICRO)))
        .color(color)
}

// ═════════════════════════════════════════════════════════════════════════════
// v2.2 统一规范组件（Raycast 键帽 / Warp 对象化卡片 / 唯一徽章 / 唯一芯片 / 唯一页头）
// ═════════════════════════════════════════════════════════════════════════════

/// Raycast 硬件键帽（微渐变顶面 + 1px 迎光顶高光 + 2px 底部沉影 + 等宽键帽字）。
pub fn kbd_chip(ui: &mut Ui, tp: &ThemePalette, keys: &str) {
    let font = FontId::monospace(type_scale::MICRO);
    let galley = ui
        .painter()
        .layout_no_wrap(keys.to_string(), font, tp.text_secondary);
    let w = (galley.size().x + 12.0).max(22.0).ceil();
    let h = 21.0_f32;
    let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let r = if tp.use_chamfer { 3.0 } else { 5.0 };
        let cr = CornerRadius::same(r as u8);

        // 底部 2px 物理沉影底座
        let base_shadow = rect.translate(vec2(0.0, 1.5));
        p.rect_filled(
            base_shadow,
            cr,
            if tp.is_light {
                palette::mix_color(tp.surface_3, tp.text_primary, 0.14, 210)
            } else {
                palette::with_alpha(tp.bg_deep, 235)
            },
        );

        // 键帽顶面竖向微渐变
        let top_c = if tp.is_light {
            tp.surface_4
        } else {
            tp.surface_3
        };
        let bot_c = if tp.is_light {
            tp.surface_2
        } else {
            tp.surface_1
        };
        p.add(build_rounded_vertical_gradient_shape(rect, r, top_c, bot_c));

        // 1px 外框与顶部 1px 迎光高光细丝
        p.rect_stroke(
            rect,
            cr,
            Stroke::new(1.0_f32, tp.hairline),
            StrokeKind::Inside,
        );
        if rect.width() > 10.0 {
            p.add(build_fading_hairline_shape(
                rect.left() + 3.0,
                rect.right() - 3.0,
                rect.top() + 1.0,
                1.0,
                palette::with_alpha(tp.specular_rim, if tp.is_light { 210 } else { 96 }),
            ));
        }

        let text_pos = pos2(
            rect.center().x - galley.size().x * 0.5,
            rect.center().y - galley.size().y * 0.5 - 0.5,
        );
        p.galley(text_pos, galley, tp.text_secondary);
    }
}

/// 在 `KineticMonolith` 主题四角绘制精密工业方括号 `[ ]` 装饰角标。
#[allow(dead_code)]
pub fn paint_chamfer_brackets(painter: &Painter, rect: Rect, color: Color32, arm: f32) {
    let a = arm.clamp(4.0, 14.0);
    let st = Stroke::new(1.25_f32, color);
    let inset = rect.shrink(1.5);
    // 左上
    painter.add(Shape::line(
        vec![
            pos2(inset.left(), inset.top() + a),
            inset.left_top(),
            pos2(inset.left() + a, inset.top()),
        ],
        st,
    ));
    // 右上
    painter.add(Shape::line(
        vec![
            pos2(inset.right() - a, inset.top()),
            inset.right_top(),
            pos2(inset.right(), inset.top() + a),
        ],
        st,
    ));
    // 右下
    painter.add(Shape::line(
        vec![
            pos2(inset.right(), inset.bottom() - a),
            inset.right_bottom(),
            pos2(inset.right() - a, inset.bottom()),
        ],
        st,
    ));
    // 左下
    painter.add(Shape::line(
        vec![
            pos2(inset.left() + a, inset.bottom()),
            inset.left_bottom(),
            pos2(inset.left(), inset.bottom() - a),
        ],
        st,
    ));
}

/// Warp 对象化内容卡片（全仓唯一规范卡片原语，底层统一贯通 OpenGL 3.3 Liquid Glass 与 SDF 双层阴影）：
/// - `KineticMonolith` 极客态下自动切换 45° 斜切角八边形 + 精密工业方括号 `[ ]`；
/// - 其余三界主题在 GL 可用时启用真实着色器光学折射高光边 + 双层柔影，无头/非 GL 优雅回退至高精 CPU 渐变 Mesh。
#[allow(dead_code)]
pub fn block_card(
    ui: &mut Ui,
    tp: &ThemePalette,
    accent: Option<Color32>,
    add_contents: impl FnOnce(&mut Ui),
) {
    let bg_slot = ui.painter().add(Shape::Noop);
    let inner = Frame::NONE
        .inner_margin(Margin::same(14))
        .show(ui, add_contents);
    let rect = inner.response.rect;
    let accent_col = accent.unwrap_or(tp.accent_primary);
    let radius = if tp.use_chamfer { 0.0 } else { 14.0 };
    let mouse_pos = ui.ctx().input(|i| i.pointer.hover_pos());
    crate::liquid_glass::paint_liquid_glass_panel_into_slot(
        ui.painter(),
        bg_slot,
        rect,
        radius,
        tp,
        accent,
        mouse_pos,
    );
    if tp.use_chamfer {
        paint_chamfer_brackets(
            ui.painter(),
            rect,
            palette::with_alpha(accent_col, 165),
            7.0,
        );
    }
}

/// 唯一规范语义徽章（全仓替代分散的多套 badge/pill 重复实现，深浅四界对比度自适应）。
#[allow(dead_code)]
pub fn semantic_badge(ui: &mut Ui, tp: &ThemePalette, label: &str, color: Color32) {
    let bg = palette::mix_color(
        tp.surface_1,
        color,
        if tp.is_light { 0.10 } else { 0.14 },
        if tp.is_light { 240 } else { 222 },
    );
    let border = palette::with_alpha(color, if tp.is_light { 136 } else { 122 });
    let cr = CornerRadius::same(if tp.use_chamfer { 3 } else { 10 });
    Frame::NONE
        .fill(bg)
        .stroke(Stroke::new(1.0_f32, border))
        .corner_radius(cr)
        .inner_margin(Margin::symmetric(8, 2))
        .show(ui, |ui| {
            let fam = bold_family_for(ui.ctx());
            ui.label(
                RichText::new(label)
                    .font(FontId::new(type_scale::MICRO, fam))
                    .color(color),
            );
        });
}

/// 唯一规范可交互筛选/切换芯片（统一悬停阻尼与四界高对比态）。
pub fn interactive_chip(
    ui: &mut Ui,
    tp: &ThemePalette,
    label: &str,
    active: bool,
    accent: Color32,
) -> Response {
    let font = if active {
        FontId::new(type_scale::MICRO, bold_family_for(ui.ctx()))
    } else {
        FontId::proportional(type_scale::MICRO)
    };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, tp.text_primary);
    let w = (galley.size().x + 18.0).ceil();
    let h = 24.0_f32;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let hov = ui
        .ctx()
        .animate_bool_with_time(resp.id.with("ichip_hov"), resp.hovered(), 0.14);
    let act = ui
        .ctx()
        .animate_bool_with_time(resp.id.with("ichip_act"), active, 0.16);

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let cr = CornerRadius::same(if tp.use_chamfer { 3 } else { 12 });
        let mix_t = (0.16 * act + 0.08 * hov).clamp(0.0, 0.28);
        let fill = palette::mix_color(
            tp.surface_2,
            accent,
            mix_t,
            if tp.is_light { 242 } else { 228 },
        );
        let stroke_col = palette::mix_color(
            tp.hairline,
            accent,
            (0.75 * act + 0.45 * hov).clamp(0.0, 1.0),
            if active { 210 } else { 150 },
        );
        p.rect_filled(rect, cr, fill);
        p.rect_stroke(rect, cr, Stroke::new(1.0_f32, stroke_col), StrokeKind::Inside);

        let text_col = if active {
            if tp.is_light {
                accent
            } else {
                tp.text_primary
            }
        } else {
            palette::mix_color(tp.text_secondary, tp.text_primary, hov * 0.7, 255)
        };
        p.galley(
            pos2(
                rect.center().x - galley.size().x * 0.5,
                rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            text_col,
        );
    }
    resp
}

/// 唯一规范工作台页头（自动在 `NeoCeladonEditorial` 下启用展示衬线标题、`KineticMonolith` 下启用工业切角框）。
#[allow(dead_code)]
pub fn workspace_header(
    ui: &mut Ui,
    tp: &ThemePalette,
    icon: IconKind,
    title: &str,
    subtitle: &str,
    accent: Color32,
    elapsed: f32,
    actions: impl FnOnce(&mut Ui),
) {
    block_card(ui, tp, Some(accent), |ui| {
        ui.horizontal_wrapped(|ui| {
            let (ir, _) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::hover());
            let cr = CornerRadius::same(if tp.use_chamfer { 4 } else { 9 });
            ui.painter().rect_filled(
                ir,
                cr,
                palette::mix_color(tp.surface_2, accent, 0.14, 232),
            );
            ui.painter().rect_stroke(
                ir,
                cr,
                Stroke::new(1.0_f32, palette::with_alpha(accent, 130)),
                StrokeKind::Inside,
            );
            paint_icon(ui.painter(), ir.center(), 16.0, icon, accent, elapsed);

            ui.add_space(4.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                if tp.is_light {
                    let fam = serif_family_for(ui.ctx());
                    ui.label(
                        RichText::new(title)
                            .font(FontId::new(type_scale::TITLE, fam))
                            .color(tp.text_primary),
                    );
                } else {
                    let fam = bold_family_for(ui.ctx());
                    ui.label(
                        RichText::new(title)
                            .font(FontId::new(type_scale::TITLE, fam))
                            .color(tp.text_primary),
                    );
                }
                if !subtitle.is_empty() {
                    ui.label(
                        RichText::new(subtitle)
                            .size(type_scale::CAPTION)
                            .color(tp.text_secondary),
                    );
                }
            });

            ui.with_layout(Layout::right_to_left(Align::Center), actions);
        });
    });
}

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
    Whale,
    ArkShield,
    EyeDejaVu,
    CommitteeGroup,
    MoonGlass,
    CeladonLeaf,
    VoiceWave,
    FloatingPet,
}

impl IconKind {
    pub const ALL: [Self; 27] = [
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
        Self::Whale,
        Self::ArkShield,
        Self::EyeDejaVu,
        Self::CommitteeGroup,
        Self::MoonGlass,
        Self::CeladonLeaf,
        Self::VoiceWave,
        Self::FloatingPet,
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
    let tp = active_palette();
    let glint = if tp.is_light {
        tp.text_primary
    } else {
        tp.specular_rim
    };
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
                glint,
            );
            // 倾斜椭圆星环
            let ring_pts = ellipse_points(center, r * 0.92, r * 0.38, -0.46, 28);
            painter.add(Shape::closed_line(
                ring_pts,
                Stroke::new((sw * 0.85).max(1.1), palette::with_alpha(tp.semantic_info, 210)),
            ));
            // 沿环微旋轨道粒子
            let theta = elapsed * 1.15;
            let orb = ellipse_point(center, r * 0.92, r * 0.38, -0.46, theta);
            painter.circle_filled(orb, (r * 0.24).max(2.0), palette::with_alpha(glint, 70));
            painter.circle_filled(orb, (r * 0.13).max(1.3), glint);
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
            painter.circle_filled(s1, (r * 0.14).max(1.4), glint);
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
                Stroke::new((sw * 1.05).max(1.4), glint),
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
            painter.circle_filled(tip, (r * 0.12).max(1.3), glint);
        }

        IconKind::SearchEcho => {
            // 放大镜圆环 + 内弧高光 + 45° 手柄
            let lens_c = center + vec2(-r * 0.18, -r * 0.18);
            let lens_r = r * 0.56;
            painter.circle_filled(lens_c, lens_r, palette::with_alpha(color, 26));
            painter.circle_stroke(lens_c, lens_r, stroke);
            // 内高光弧
            let arc = arc_points(lens_c, lens_r * 0.62, PI * 1.12, PI * 1.52, 8);
            painter.add(Shape::line(arc, Stroke::new(1.0_f32, palette::with_alpha(glint, 150))));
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
            let glint_arc = arc_points(center + vec2(0.0, r * 0.20), r * 0.34, 0.35, 1.35, 8);
            painter.add(Shape::line(glint_arc, Stroke::new(1.0_f32, palette::with_alpha(glint, 170))));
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
            painter.circle_filled(center, (r * 0.13).max(1.3), glint);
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
            painter.circle_filled(right_n, (r * 0.15).max(1.5), glint);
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
            let node_fill = tp.surface_1;
            for (idx, p) in [n0, n1, n2].into_iter().enumerate() {
                painter.circle_filled(p, r * 0.26, node_fill);
                painter.circle_stroke(p, r * 0.26, stroke);
                if idx == 0 {
                    painter.circle_filled(p, (r * 0.11).max(1.2), glint);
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
                palette::with_alpha(glint, 210),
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
            paint_chevron_rotated(painter, center, size, 0.0, color);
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

        IconKind::Whale => {
            // 流畅深海鲸尾与灵动小鲸剪影（双世界 Theme B 标志，零豆腐块）
            let wag = (elapsed * 2.6).sin() * r * 0.08;
            let body_c = center + vec2(r * 0.12, r * 0.08);
            let body_pts = ellipse_points(body_c, r * 0.68, r * 0.44, -0.10, 16);
            painter.add(Shape::convex_polygon(
                body_pts.clone(),
                palette::with_alpha(color, 58),
                Stroke::NONE,
            ));
            painter.add(Shape::closed_line(body_pts, stroke));

            // 优雅翘起的分叉鲸尾鳍
            let tail_root = center + vec2(-r * 0.50, r * 0.10);
            let tail_mid = center + vec2(-r * 0.82, -r * 0.14 + wag);
            let fluke_up = center + vec2(-r * 0.96, -r * 0.58 + wag);
            let fluke_dn = center + vec2(-r * 0.98, r * 0.18 + wag);
            painter.add(Shape::convex_polygon(
                vec![tail_root, tail_mid, fluke_up],
                palette::with_alpha(color, 86),
                Stroke::new((sw * 0.85).max(1.0), color),
            ));
            painter.add(Shape::convex_polygon(
                vec![tail_root, tail_mid, fluke_dn],
                palette::with_alpha(color, 64),
                Stroke::new((sw * 0.85).max(1.0), color),
            ));

            // 浅海沫腹弧与灵动小眼眸 + 头顶双水花
            let belly = arc_points(body_c + vec2(r * 0.08, r * 0.05), r * 0.36, 0.25, PI * 0.85, 8);
            painter.add(Shape::line(
                belly,
                Stroke::new(1.0_f32, palette::with_alpha(glint, 165)),
            ));
            painter.circle_filled(
                body_c + vec2(r * 0.32, -r * 0.06),
                (r * 0.13).max(1.3),
                glint,
            );
            let spout_base = body_c + vec2(r * 0.12, -r * 0.46);
            painter.line_segment(
                [spout_base, spout_base + vec2(-r * 0.16, -r * 0.34)],
                soft_stroke,
            );
            painter.line_segment(
                [spout_base, spout_base + vec2(r * 0.18, -r * 0.32)],
                soft_stroke,
            );
            painter.circle_filled(
                spout_base + vec2(r * 0.20, -r * 0.36),
                (r * 0.09).max(1.0),
                glint,
            );
        }

        IconKind::ArkShield => {
            // 灵魂方舟菱形护盾（外菱盾 + 内部方舟弧线 + 中心星核）
            let diamond = vec![
                center + vec2(0.0, -r * 0.90),
                center + vec2(r * 0.82, -r * 0.14),
                center + vec2(r * 0.56, r * 0.56),
                center + vec2(0.0, r * 0.92),
                center + vec2(-r * 0.56, r * 0.56),
                center + vec2(-r * 0.82, -r * 0.14),
            ];
            painter.add(Shape::convex_polygon(
                diamond.clone(),
                palette::with_alpha(color, 38),
                Stroke::NONE,
            ));
            painter.add(Shape::closed_line(diamond, stroke));

            // 内部灵魂方舟船弧 + 护佑星芒
            let ark_hull = arc_points(center + vec2(0.0, r * 0.02), r * 0.46, 0.22, PI - 0.22, 10);
            painter.add(Shape::line(ark_hull, Stroke::new((sw * 0.95).max(1.1), glint)));
            painter.line_segment(
                [center + vec2(-r * 0.40, r * 0.12), center + vec2(r * 0.40, r * 0.12)],
                soft_stroke,
            );
            paint_four_point_star(
                painter,
                center + vec2(0.0, -r * 0.24),
                r * 0.28,
                palette::with_alpha(glint, 230),
            );
        }

        IconKind::EyeDejaVu => {
            // 既视感纯矢量双弧慧眼 + 呼吸虹膜光环 + 高光瞳点
            let mut upper = Vec::with_capacity(13);
            let mut lower = Vec::with_capacity(13);
            for i in 0..=12 {
                let t = i as f32 / 12.0;
                let x = -r * 0.90 + t * r * 1.80;
                let arch = (t * PI).sin() * r * 0.58;
                upper.push(center + vec2(x, -arch));
                lower.push(center + vec2(x, arch));
            }
            let mut eye_poly = upper.clone();
            for p in lower.iter().rev().skip(1) {
                eye_poly.push(*p);
            }
            painter.add(Shape::convex_polygon(
                eye_poly,
                palette::with_alpha(color, 34),
                Stroke::NONE,
            ));
            painter.add(Shape::line(upper, stroke));
            painter.add(Shape::line(lower, stroke));
            let pulse = 1.0 + (elapsed * 2.0).sin() * 0.06;
            painter.circle_filled(center, r * 0.34 * pulse, palette::with_alpha(color, 95));
            painter.circle_stroke(center, r * 0.34 * pulse, stroke);
            painter.circle_filled(
                center + vec2(-r * 0.10, -r * 0.08),
                (r * 0.12).max(1.2),
                glint,
            );
        }

        IconKind::CommitteeGroup => {
            // 智能体委员会纯矢量三席圆桌议事徽章（主席中枢 + 左右委员 + 联动星弧）
            let head_c = center + vec2(0.0, -r * 0.34);
            let head_l = center + vec2(-r * 0.56, -r * 0.14);
            let head_r = center + vec2(r * 0.56, -r * 0.14);

            // 左右委员肩弧与头部
            painter.circle_filled(head_l, r * 0.21, palette::with_alpha(color, 46));
            painter.circle_stroke(head_l, r * 0.21, soft_stroke);
            let sh_l = arc_points(center + vec2(-r * 0.56, r * 0.56), r * 0.34, PI * 1.12, PI * 1.88, 8);
            painter.add(Shape::line(sh_l, soft_stroke));

            painter.circle_filled(head_r, r * 0.21, palette::with_alpha(color, 46));
            painter.circle_stroke(head_r, r * 0.21, soft_stroke);
            let sh_r = arc_points(center + vec2(r * 0.56, r * 0.56), r * 0.34, PI * 1.12, PI * 1.88, 8);
            painter.add(Shape::line(sh_r, soft_stroke));

            // 中心主席头部与肩弧（前景突出）
            painter.circle_filled(head_c, r * 0.28, palette::with_alpha(color, 72));
            painter.circle_stroke(head_c, r * 0.28, stroke);
            let sh_c = arc_points(center + vec2(0.0, r * 0.64), r * 0.44, PI * 1.14, PI * 1.86, 10);
            painter.add(Shape::line(sh_c, stroke));
            painter.circle_filled(head_c + vec2(0.0, -r * 0.03), (r * 0.09).max(1.1), glint);
        }

        IconKind::MoonGlass => {
            // 星穹月光弯月 + 晶莹星点（液态玻璃主题标志）
            let outer_arc = arc_points(center, r * 0.80, 0.45, TAU - 0.85, 16);
            let inner_arc = arc_points(
                center + vec2(r * 0.34, -r * 0.22),
                r * 0.64,
                0.78,
                TAU - 1.18,
                14,
            );
            painter.circle_filled(center, r * 0.90, palette::with_alpha(color, 26));
            painter.add(Shape::line(outer_arc, stroke));
            painter.add(Shape::line(inner_arc, soft_stroke));
            let star_c = center + vec2(r * 0.46, -r * 0.44);
            let tw = 0.86 + 0.14 * (elapsed * 2.8).sin();
            paint_four_point_star(painter, star_c, r * 0.34 * tw, color);
        }

        IconKind::CeladonLeaf => {
            // 宋青瓷玉叶双弧 + 脉络细丝（浅色月白青釉主题标志）
            let mut leaf = Vec::with_capacity(18);
            for i in 0..=8 {
                let t = i as f32 / 8.0;
                let a = -PI * 0.72 + t * PI * 0.94;
                leaf.push(center + vec2(a.cos() * r * 0.86 - r * 0.08, a.sin() * r * 0.78));
            }
            for i in (0..=8).rev() {
                let t = i as f32 / 8.0;
                let a = PI * 0.22 + (1.0 - t) * PI * 0.94;
                leaf.push(center + vec2(a.cos() * r * 0.56 + r * 0.08, a.sin() * r * 0.62));
            }
            painter.add(Shape::convex_polygon(
                vec![
                    center + vec2(r * 0.68, -r * 0.68),
                    center + vec2(r * 0.34, r * 0.42),
                    center + vec2(-r * 0.68, r * 0.68),
                    center + vec2(-r * 0.34, -r * 0.42),
                ],
                palette::with_alpha(color, 44),
                stroke,
            ));
            let _ = leaf;
            painter.line_segment(
                [center + vec2(-r * 0.62, r * 0.62), center + vec2(r * 0.54, -r * 0.54)],
                soft_stroke,
            );
            painter.circle_filled(center + vec2(r * 0.18, -r * 0.18), (r * 0.14).max(1.2), color);
        }

        IconKind::VoiceWave => {
            // 5 柱灵动声纹（伴随语音朗读与流式口型光环）
            let bars: [(f32, f32); 5] = [
                (-0.74, 0.34 + 0.14 * (elapsed * 4.5).sin().abs()),
                (-0.37, 0.62 + 0.20 * (elapsed * 5.2 + 0.8).sin().abs()),
                (0.0, 0.84 + 0.14 * (elapsed * 4.9 + 1.5).sin().abs()),
                (0.37, 0.58 + 0.22 * (elapsed * 5.6 + 2.3).sin().abs()),
                (0.74, 0.32 + 0.16 * (elapsed * 4.1 + 3.1).sin().abs()),
            ];
            for (xf, hf) in bars {
                let x = center.x + xf * r;
                let hh = r * hf;
                painter.line_segment(
                    [pos2(x, center.y - hh), pos2(x, center.y + hh)],
                    Stroke::new((sw * 1.15).max(1.4), color),
                );
            }
        }

        IconKind::FloatingPet => {
            // 独立悬浮灵窗 + 中心星芒（透明悬浮桌宠切换标志）
            let win = Rect::from_center_size(center, vec2(r * 1.56, r * 1.32));
            painter.rect_filled(win, CornerRadius::same(4), palette::with_alpha(color, 34));
            painter.rect_stroke(win, CornerRadius::same(4), stroke, StrokeKind::Inside);
            painter.circle_filled(
                pos2(win.right() - r * 0.24, win.top() + r * 0.24),
                (r * 0.14).max(1.2),
                color,
            );
            paint_four_point_star(painter, center + vec2(-r * 0.08, r * 0.08), r * 0.36, color);
        }
    }
}

/// 纯矢量可平滑旋转折叠箭头（`open_t`: `0.0` = 朝右，`1.0` = 顺时针旋转 90° 朝下；零豆腐块风险）。
pub fn paint_chevron_rotated(
    painter: &Painter,
    center: Pos2,
    size: f32,
    open_t: f32,
    color: Color32,
) {
    let r = (size * 0.5).max(3.0);
    let sw = (size * 0.12).clamp(1.25, 2.0);
    let angle = open_t.clamp(0.0, 1.0) * FRAC_PI_2;
    let ca = angle.cos();
    let sa = angle.sin();
    let rot = |dx: f32, dy: f32| -> Pos2 {
        pos2(center.x + dx * ca - dy * sa, center.y + dx * sa + dy * ca)
    };
    let pts = vec![
        rot(-r * 0.28, -r * 0.54),
        rot(r * 0.34, 0.0),
        rot(-r * 0.28, r * 0.54),
    ];
    painter.add(Shape::line(pts, Stroke::new(sw, color)));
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
    if crate::liquid_glass::is_gl_liquid_glass_available() {
        let tp = active_palette();
        let mouse_pos = painter.ctx().input(|i| i.pointer.hover_pos());
        let acc = if top_shimmer { Some(accent) } else { None };
        crate::liquid_glass::paint_liquid_glass_panel_into_slot(
            painter,
            slot,
            rect,
            if tp.use_chamfer { 0.0 } else { radius },
            &tp,
            acc,
            mouse_pos,
        );
        return;
    }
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

/// 四界主题智能底色映射：当外部面板仍传入经典 `palette::BG_*` 常量时，
/// 自动平滑折射为当前主题对应的底色（支持深海鲸歌、星穹月光与浅色月白青釉），确保全站浑然一体。
#[inline]
fn resolve_themed_fill(fill: Color32) -> Color32 {
    let theme = active_theme();
    if theme == ThemeId::AstralLiquidGlass {
        return fill;
    }
    let tp = active_palette();
    if fill == palette::BG_GLASS {
        tp.bg_glass
    } else if fill == palette::BG_GLASS_STRONG {
        tp.bg_glass_strong
    } else if fill == palette::BG_CARD {
        tp.bg_card
    } else if fill == palette::BG_ELEVATED {
        tp.bg_elevated
    } else if fill == palette::BG_INPUT {
        tp.bg_input
    } else if fill == palette::BG_CHROME {
        tp.bg_chrome
    } else if fill == palette::BG_TRAY {
        tp.bg_tray
    } else if fill == palette::BG_VOID {
        tp.bg_void
    } else if theme.is_light() {
        let [r, g, b, a] = fill.to_srgba_unmultiplied();
        let luma = 0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32;
        if luma < 110.0 {
            palette::mix_color(tp.bg_card, fill, 0.08, a.max(226))
        } else {
            fill
        }
    } else {
        let [_, _, _, a] = fill.to_srgba_unmultiplied();
        palette::mix_color(fill, tp.bg_card, 0.38, a)
    }
}

/// 全站统一氛围底光（实时响应一母多相四界主题）。
pub fn paint_ambient_panel_backdrop(
    painter: &Painter,
    rect: Rect,
    accent: Color32,
    elapsed: f32,
) {
    if rect.width() < 24.0 || rect.height() < 24.0 {
        return;
    }

    let theme = active_theme();
    let tp = active_palette();
    let is_light = theme.is_light();
    let min_dim = rect.width().min(rect.height());
    let max_dim = rect.width().max(rect.height());

    // 1. 四角极低透明缓慢呼吸径向极光/月晕/青釉水波辉光
    let breath_a = 0.5 + 0.5 * (elapsed * 0.46).sin();
    let breath_b = 0.5 + 0.5 * (elapsed * 0.38 + 2.1).sin();
    let breath_c = 0.5 + 0.5 * (elapsed * 0.34 + 4.3).sin();

    let primary_glow = match theme {
        ThemeId::AstralLiquidGlass => palette::mix_color(tp.accent_primary, accent, 0.45, 255),
        ThemeId::DeepSeekWhale => palette::mix_color(tp.accent_primary, accent, 0.35, 255),
        ThemeId::KineticMonolith => palette::mix_color(tp.accent_primary, tp.accent_secondary, 0.35, 255),
        ThemeId::NeoCeladonEditorial => palette::mix_color(tp.accent_primary, tp.accent_highlight, 0.40, 255),
    };
    let tl_alpha = if is_light {
        (14.0 + 6.0 * breath_a).round() as u8
    } else if tp.use_chamfer {
        (7.0 + 4.0 * breath_a).round() as u8
    } else {
        (10.0 + 6.0 * breath_a).round() as u8
    };
    paint_radial_glow(
        painter,
        pos2(rect.left() + rect.width() * 0.08, rect.top() + rect.height() * 0.06),
        (max_dim * 0.48).clamp(180.0, 520.0),
        primary_glow,
        tl_alpha,
    );

    let sec_col = match theme {
        ThemeId::AstralLiquidGlass => palette::mix_color(accent, tp.accent_secondary, 0.45, 255),
        ThemeId::DeepSeekWhale => palette::mix_color(tp.accent_highlight, tp.accent_secondary, 0.40, 255),
        ThemeId::KineticMonolith => palette::mix_color(tp.accent_secondary, tp.accent_primary, 0.42, 255),
        ThemeId::NeoCeladonEditorial => palette::mix_color(tp.accent_secondary, tp.accent_primary, 0.45, 255),
    };
    let br_alpha = if is_light {
        (12.0 + 5.0 * breath_b).round() as u8
    } else if tp.use_chamfer {
        (6.0 + 3.5 * breath_b).round() as u8
    } else {
        (8.0 + 5.0 * breath_b).round() as u8
    };
    paint_radial_glow(
        painter,
        pos2(rect.right() - rect.width() * 0.08, rect.bottom() - rect.height() * 0.06),
        (max_dim * 0.44).clamp(160.0, 480.0),
        sec_col,
        br_alpha,
    );

    let tr_col = match theme {
        ThemeId::AstralLiquidGlass => palette::mix_color(tp.accent_primary, accent, 0.35, 255),
        ThemeId::DeepSeekWhale => palette::mix_color(tp.accent_secondary, tp.accent_primary, 0.35, 255),
        ThemeId::KineticMonolith => palette::mix_color(tp.accent_secondary, tp.accent_warm, 0.25, 255),
        ThemeId::NeoCeladonEditorial => palette::mix_color(tp.accent_highlight, tp.accent_secondary, 0.35, 255),
    };
    let tr_alpha = if is_light {
        (9.0 + 4.0 * breath_c).round() as u8
    } else {
        (6.0 + 3.5 * breath_c).round() as u8
    };
    paint_radial_glow(
        painter,
        pos2(rect.right() - rect.width() * 0.14, rect.top() + rect.height() * 0.10),
        (min_dim * 0.42).clamp(120.0, 340.0),
        tr_col,
        tr_alpha,
    );

    let bl_col = match theme {
        ThemeId::AstralLiquidGlass => palette::mix_color(tp.semantic_info, accent, 0.30, 255),
        ThemeId::DeepSeekWhale => palette::mix_color(tp.accent_primary, tp.accent_highlight, 0.28, 255),
        ThemeId::KineticMonolith => palette::mix_color(tp.accent_primary, tp.accent_secondary, 0.35, 255),
        ThemeId::NeoCeladonEditorial => palette::mix_color(tp.accent_primary, tp.accent_warm, 0.18, 255),
    };
    let bl_alpha = if is_light {
        (9.0 + 4.0 * (1.0 - breath_a)).round() as u8
    } else {
        (6.0 + 3.0 * (1.0 - breath_a)).round() as u8
    };
    paint_radial_glow(
        painter,
        pos2(rect.left() + rect.width() * 0.14, rect.bottom() - rect.height() * 0.10),
        (min_dim * 0.38).clamp(110.0, 320.0),
        bl_col,
        bl_alpha,
    );

    // 2. 极细天球星盘 / 深海鎏金潮汐背景弧线
    let clipped = painter.with_clip_rect(rect);
    let arc_center_tr = pos2(rect.right() + min_dim * 0.16, rect.top() - min_dim * 0.12);
    let arc_r1 = (min_dim * 0.68).clamp(180.0, 620.0);
    let arc_r2 = arc_r1 * 0.74;
    let pts1 = arc_points(arc_center_tr, arc_r1, PI * 0.56, PI * 1.06, 44);
    let pts2 = arc_points(arc_center_tr, arc_r2, PI * 0.58, PI * 1.04, 36);
    clipped.add(Shape::line(
        pts1,
        Stroke::new(0.85_f32, palette::with_alpha(primary_glow, 18)),
    ));
    clipped.add(Shape::line(
        pts2,
        Stroke::new(0.75_f32, palette::with_alpha(tp.text_primary, 12)),
    ));

    let arc_center_bl = pos2(rect.left() - min_dim * 0.22, rect.bottom() + min_dim * 0.20);
    let arc_r3 = (min_dim * 0.62).clamp(160.0, 560.0);
    let pts3 = arc_points(arc_center_bl, arc_r3, -PI * 0.42, -PI * 0.04, 36);
    clipped.add(Shape::line(
        pts3,
        Stroke::new(0.8_f32, palette::with_alpha(sec_col, 16)),
    ));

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
    clipped.circle_filled(dot_a, 3.8, palette::with_alpha(primary_glow, p_a / 2));
    clipped.circle_filled(dot_a, 1.5, palette::with_alpha(tp.text_primary, p_a));
    clipped.circle_filled(dot_b, 3.4, palette::with_alpha(sec_col, p_b / 2));
    clipped.circle_filled(dot_b, 1.3, palette::with_alpha(tp.text_primary, p_b));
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

pub(crate) fn build_fading_hairline_shape(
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
    let tp = active_palette();
    let mut shapes = Vec::with_capacity(6);
    let r_u8 = radius.clamp(0.0, 40.0).round() as u8;
    let cr = CornerRadius::same(r_u8);

    // 1. 极微外部暗底托衬
    shapes.push(Shape::rect_filled(
        rect.expand(0.7),
        CornerRadius::same(r_u8.saturating_add(1)),
        palette::with_alpha(tp.bg_deep, 0x56),
    ));

    // 2. 内凹竖向微渐变（实时响应双世界托盘色板）
    let [_, _, _, alpha] = tp.bg_tray.to_srgba_unmultiplied();
    let top_col = palette::shift_rgb(tp.bg_tray, -3, -3, -2, alpha);
    let bot_col = palette::shift_rgb(tp.bg_tray, 3, 5, 8, alpha);
    shapes.push(build_rounded_vertical_gradient_shape(
        rect, radius, top_col, bot_col,
    ));

    // 3. 1px 凹槽玻璃边界
    let border = palette::mix_color(tp.border_glass, accent, 0.24, 152);
    shapes.push(Shape::rect_stroke(
        rect,
        cr,
        Stroke::new(1.0_f32, border),
        StrokeKind::Inside,
    ));

    // 4. 顶部内影 + 底部极细星辉/海沫受光丝
    if rect.width() > 28.0 && rect.height() > 10.0 {
        let inset = (radius * 0.72).min(rect.width() * 0.2);
        shapes.push(build_fading_hairline_shape(
            rect.left() + inset,
            rect.right() - inset,
            rect.top() + 1.2,
            1.0,
            palette::with_alpha(tp.bg_deep, 0x7E),
        ));
        shapes.push(build_fading_hairline_shape(
            rect.left() + inset,
            rect.right() - inset,
            rect.bottom() - 0.8,
            1.0,
            palette::mix_color(tp.text_primary, accent, 0.30, 56),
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
    let tp = active_palette();
    let eff_fill = resolve_themed_fill(fill);
    let mut shapes = Vec::with_capacity(9);
    let r_u8 = if tp.use_chamfer {
        0
    } else {
        radius.clamp(0.0, 48.0).round() as u8
    };
    let cr = CornerRadius::same(r_u8);

    let is_light = tp.is_light;
    let shadow_base = if is_light {
        Color32::from_rgb(0x18, 0x24, 0x22)
    } else {
        tp.bg_deep
    };

    // 1. 外围双层柔和阴影（浅色宣纸主题轻盈通透，深色主题深邃立体）
    let far_shadow = rect.expand2(vec2(3.8, 4.2)).translate(vec2(0.0, 5.2));
    shapes.push(Shape::rect_filled(
        far_shadow,
        CornerRadius::same(r_u8.saturating_add(4)),
        palette::with_alpha(shadow_base, if is_light { 0x10 } else { 0x38 }),
    ));
    let near_shadow = rect.expand2(vec2(1.4, 1.8)).translate(vec2(0.0, 2.4));
    shapes.push(Shape::rect_filled(
        near_shadow,
        CornerRadius::same(r_u8.saturating_add(2)),
        palette::with_alpha(shadow_base, if is_light { 0x18 } else { 0x5E }),
    ));

    // 2. 双色竖向微渐变玻璃体（KineticMonolith 自动采用 45° 斜切角八边形）
    let [_, _, _, fill_a] = eff_fill.to_srgba_unmultiplied();
    let top_base = if is_light {
        palette::shift_rgb(eff_fill, 3, 3, 2, fill_a)
    } else {
        palette::shift_rgb(eff_fill, 4, 5, 8, fill_a)
    };
    let top_col = palette::mix_color(top_base, accent, if is_light { 0.03 } else { 0.055 }, fill_a);
    let bot_col = if is_light {
        palette::shift_rgb(eff_fill, -4, -3, -3, fill_a)
    } else {
        palette::shift_rgb(eff_fill, -2, -2, -1, fill_a)
    };
    if tp.use_chamfer && tp.chamfer_px > 0.5 {
        let outline = chamfered_rect_points(rect, tp.chamfer_px);
        let inv_h = 1.0 / rect.height().max(1.0);
        let mut mesh = Mesh::default();
        mesh.vertices.push(Vertex {
            pos: rect.center(),
            uv: WHITE_UV,
            color: palette::mix_color(top_col, bot_col, 0.5, fill_a),
        });
        for &pt in &outline {
            let ty = ((pt.y - rect.top()) * inv_h).clamp(0.0, 1.0);
            mesh.vertices.push(Vertex {
                pos: pt,
                uv: WHITE_UV,
                color: palette::mix_color(top_col, bot_col, ty, fill_a),
            });
        }
        let n = outline.len() as u32;
        for i in 0..n {
            mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
        }
        shapes.push(Shape::mesh(mesh));
        let border_col = palette::mix_color(tp.hairline, accent, if top_shimmer { 0.34 } else { 0.22 }, 178);
        shapes.push(Shape::closed_line(outline.clone(), Stroke::new(1.0_f32, border_col)));
        if outline.len() >= 8 {
            shapes.push(Shape::line(
                vec![outline[7], outline[0], outline[1]],
                Stroke::new(1.25_f32, palette::with_alpha(tp.specular_rim, if top_shimmer { 108 } else { 52 })),
            ));
        }
        return shapes;
    }
    shapes.push(build_rounded_vertical_gradient_shape(
        rect, radius, top_col, bot_col,
    ));

    // 3. 顶部极光/月光/青瓷高光细丝 (Specular Rim)
    let spec_base = if is_light {
        Color32::from_rgb(0xFF, 0xFF, 0xFF)
    } else {
        tp.text_primary
    };
    if rect.width() > 24.0 && rect.height() > 14.0 {
        let inset = (radius * 0.65).min(rect.width() * 0.22);
        let x0 = rect.left() + inset;
        let xm = rect.center().x;
        let x1 = rect.right() - inset;
        let y_top = rect.top() + 1.1;

        if top_shimmer {
            let band_h = (rect.height() * 0.14).clamp(5.0, 14.0);
            let y_bot = (y_top + band_h).min(rect.bottom() - 2.0);

            let mut band = Mesh::default();
            let c_edge = Color32::TRANSPARENT;
            let c_mid = palette::with_alpha(accent, if is_light { 11 } else { 15 });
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

            let rim_col = palette::mix_color(spec_base, accent, if is_light { 0.18 } else { 0.26 }, if is_light { 136 } else { 88 });
            shapes.push(build_fading_hairline_shape(x0, x1, y_top, 1.0, rim_col));
        } else {
            let subtle_rim = palette::mix_color(spec_base, accent, 0.14, if is_light { 86 } else { 30 });
            shapes.push(build_fading_hairline_shape(x0, x1, y_top, 1.0, subtle_rim));
        }
    }

    // 4. 外层 1px 玻璃描边（自动对齐四界主题色板与 border_glow 极光辉光）
    let base_border = if top_shimmer {
        palette::mix_color(tp.border_glass, tp.border_glow, 0.35, if is_light { 195 } else { 165 })
    } else {
        tp.border_glass
    };
    let border_col = palette::mix_color(base_border, accent, if is_light { 0.22 } else { 0.32 }, if is_light { 188 } else { 152 });
    shapes.push(Shape::rect_stroke(
        rect,
        cr,
        Stroke::new(1.0_f32, border_col),
        StrokeKind::Inside,
    ));

    // 5. 极细内高光描边（0.75px 内折射环，通透立体）
    if rect.width() > 8.0 && rect.height() > 8.0 {
        shapes.push(Shape::rect_stroke(
            rect.shrink(1.0),
            CornerRadius::same(r_u8.saturating_sub(1)),
            Stroke::new(0.75_f32, palette::with_alpha(spec_base, if is_light { 0x48 } else { 0x18 })),
            StrokeKind::Inside,
        ));
    }

    shapes
}

/// 暗玻璃容器卡片（实时响应双世界色板，底层自动绘制双层阴影、双色微渐变玻璃与顶部极光溢光）
#[allow(dead_code)]
pub fn glass_card(ui: &mut Ui, accent: Option<Color32>, add_contents: impl FnOnce(&mut Ui)) {
    let tp = active_palette();
    let bg_slot = ui.painter().add(Shape::Noop);
    let inner = Frame::NONE
        .inner_margin(Margin::same(14))
        .show(ui, add_contents);
    let rect = inner.response.rect;
    let accent_col = accent.unwrap_or(tp.accent_secondary);
    let fill = accent
        .map(|c| palette::mix_color(tp.bg_card, c, 0.05, 226))
        .unwrap_or(tp.bg_glass);
    let shapes = build_glass_panel_shapes(rect, 14.0, fill, accent_col, false);
    ui.painter().set(bg_slot, Shape::Vec(shapes));
}

/// 旗舰级顶栏圆角胶囊导航按钮（实时响应双世界色板 + 140-180ms 丝滑阻尼动效 + 底部 2px 双层流光条）
pub fn nav_pill_button(
    ui: &mut Ui,
    icon: IconKind,
    label: &str,
    active: bool,
    accent: Color32,
    elapsed: f32,
) -> Response {
    let tp = active_palette();
    let font = FontId::proportional(12.5);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, tp.text_primary);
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

        if act > 0.03 {
            p.rect_filled(
                rect.expand(1.4),
                CornerRadius::same(11),
                palette::with_alpha(accent, (24.0 * act) as u8),
            );
        }

        let vis = act.max(hov);
        if vis > 0.01 {
            let mix_tint = 0.17 * act + 0.05 * hov * (1.0 - act);
            let alpha = ((165.0 * hov).max(226.0 * act)).min(238.0) as u8;
            let base = palette::mix_color(tp.bg_elevated, accent, mix_tint, alpha);
            let top_c = palette::shift_rgb(base, 5, 6, 9, alpha);
            let bot_c = palette::shift_rgb(base, -2, -2, -1, alpha);
            p.add(build_rounded_vertical_gradient_shape(rect, 10.0, top_c, bot_c));

            let stroke_col = if act > 0.04 {
                let hov_boost = 28.0 * hov;
                palette::with_alpha(accent, (68.0 + 104.0 * act + hov_boost).min(220.0) as u8)
            } else {
                palette::mix_color(tp.border_glass, tp.text_primary, 0.35 * hov, (112.0 * hov) as u8)
            };
            p.rect_stroke(rect, cr, Stroke::new(1.0_f32, stroke_col), StrokeKind::Inside);

            if rect.width() > 22.0 {
                let rim_a = ((34.0 * hov).max(76.0 * act)) as u8;
                let rim_c = palette::mix_color(tp.text_primary, accent, 0.42 * act, rim_a);
                p.add(build_fading_hairline_shape(
                    rect.left() + 8.0,
                    rect.right() - 8.0,
                    rect.top() + 1.0,
                    1.0,
                    rim_c,
                ));
            }
        }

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
                palette::with_alpha(tp.text_primary, (165.0 * act) as u8),
            );
        }

        let icon_mix = (act + 0.58 * hov * (1.0 - act)).clamp(0.0, 1.0);
        let icon_col = palette::mix_color(tp.text_secondary, accent, icon_mix, 255);
        let text_col = if act > 0.5 {
            tp.text_primary
        } else {
            palette::mix_color(tp.text_secondary, tp.text_primary, (hov * 0.85 + act).clamp(0.0, 1.0), 255)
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

/// 顶栏弹簧滑动胶囊专用导航按钮（激活底板由外层流体弹簧指示器统一绘制，支持紧凑模式避免 1024px 9 标签裁剪）。
pub fn nav_pill_button_in_tray(
    ui: &mut Ui,
    icon: IconKind,
    label: &str,
    active: bool,
    accent: Color32,
    compact: bool,
    elapsed: f32,
) -> Response {
    let tp = active_palette();
    let font_sz = if compact { 11.5 } else { 12.5 };
    let font = FontId::proportional(font_sz);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, tp.text_primary);
    let icon_sz = if compact { 13.0_f32 } else { 14.5_f32 };
    let pad_l = if compact { 7.5_f32 } else { 10.5_f32 };
    let gap = if compact { 4.5_f32 } else { 6.0_f32 };
    let pad_r = if compact { 8.0_f32 } else { 11.0_f32 };
    let w = (pad_l + icon_sz + gap + galley.size().x + pad_r).ceil();
    let h = 32.0_f32;

    let (rect, response) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let hov = ui
        .ctx()
        .animate_bool_with_time(response.id.with("tnav_hov"), response.hovered(), 0.14);
    let act = ui
        .ctx()
        .animate_bool_with_time(response.id.with("tnav_act"), active, 0.16);

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let cr = CornerRadius::same(10);

        // 非激活态悬停时绘制轻柔悬浮底膜，激活态由外层流体弹簧胶囊统一承托
        if hov > 0.02 && act < 0.85 {
            let h_vis = hov * (1.0 - act);
            let fill = palette::mix_color(tp.bg_elevated, accent, 0.07 * h_vis, (150.0 * h_vis) as u8);
            let stroke_col = palette::mix_color(
                tp.border_glass,
                accent,
                0.35 * h_vis,
                (110.0 * h_vis) as u8,
            );
            p.rect_filled(rect, cr, fill);
            p.rect_stroke(rect, cr, Stroke::new(1.0_f32, stroke_col), StrokeKind::Inside);
        }

        let icon_mix = (act + 0.58 * hov * (1.0 - act)).clamp(0.0, 1.0);
        let icon_col = palette::mix_color(tp.text_secondary, accent, icon_mix, 255);
        let text_col = if act > 0.5 {
            tp.text_primary
        } else {
            palette::mix_color(
                tp.text_secondary,
                tp.text_primary,
                (hov * 0.85 + act).clamp(0.0, 1.0),
                255,
            )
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

/// 将流体弹簧滑动激活胶囊写入预留槽位（含外晕、竖向微渐变玻璃体、1px 描边与底部发光流光条）。
pub fn paint_spring_nav_capsule_into_slot(
    painter: &Painter,
    slot: egui::layers::ShapeIdx,
    rect: Rect,
    accent: Color32,
) {
    if rect.width() < 8.0 || rect.height() < 8.0 {
        painter.set(slot, Shape::Noop);
        return;
    }
    let tp = active_palette();
    let is_light = active_theme().is_light();
    let cr = CornerRadius::same(10);
    let mut shapes = Vec::with_capacity(8);

    // 1. 柔和外晕
    shapes.push(Shape::rect_filled(
        rect.expand(1.8),
        CornerRadius::same(11),
        palette::with_alpha(accent, if is_light { 22 } else { 30 }),
    ));

    // 2. 水晶竖向微渐变体
    let base = if is_light {
        palette::mix_color(tp.bg_input, accent, 0.10, 244)
    } else {
        palette::mix_color(tp.bg_elevated, accent, 0.19, 234)
    };
    let [_, _, _, alpha] = base.to_srgba_unmultiplied();
    let top_c = palette::shift_rgb(base, 5, 6, 8, alpha);
    let bot_c = palette::shift_rgb(base, -2, -2, -1, alpha);
    shapes.push(build_rounded_vertical_gradient_shape(rect, 10.0, top_c, bot_c));

    // 3. 极光发光边框
    shapes.push(Shape::rect_stroke(
        rect,
        cr,
        Stroke::new(1.05_f32, palette::with_alpha(accent, if is_light { 165 } else { 190 })),
        StrokeKind::Inside,
    ));

    // 4. 顶部反光细丝
    if rect.width() > 22.0 {
        let rim_base = if is_light {
            Color32::from_rgb(0xFF, 0xFF, 0xFF)
        } else {
            tp.text_primary
        };
        shapes.push(build_fading_hairline_shape(
            rect.left() + 8.0,
            rect.right() - 8.0,
            rect.top() + 1.0,
            1.0,
            palette::mix_color(rim_base, accent, 0.36, if is_light { 140 } else { 88 }),
        ));
    }

    // 5. 底部双层流光条
    let bar_w = (rect.width() * 0.50).max(14.0);
    let bar_rect = Rect::from_center_size(pos2(rect.center().x, rect.bottom() - 2.0), vec2(bar_w, 2.2));
    shapes.push(Shape::rect_filled(
        bar_rect.expand2(vec2(4.5, 1.8)),
        CornerRadius::same(4),
        palette::with_alpha(accent, if is_light { 44 } else { 68 }),
    ));
    shapes.push(Shape::rect_filled(
        bar_rect,
        CornerRadius::same(2),
        palette::with_alpha(accent, 240),
    ));
    let core_rect = Rect::from_center_size(
        pos2(rect.center().x, rect.bottom() - 2.0),
        vec2((bar_w * 0.42).max(5.0), 1.1),
    );
    shapes.push(Shape::rect_filled(
        core_rect,
        CornerRadius::same(1),
        palette::with_alpha(
            if is_light {
                Color32::from_rgb(0xFF, 0xFF, 0xFF)
            } else {
                tp.text_primary
            },
            175,
        ),
    ));

    painter.set(slot, Shape::Vec(shapes));
}

/// 旗舰级暗玻璃操作胶囊按钮（实时响应双世界色板 + 140ms 丝滑阻尼悬停 + 双色渐变水晶底）
pub fn action_pill_button(
    ui: &mut Ui,
    icon: Option<IconKind>,
    label: &str,
    accent: Color32,
    primary: bool,
    elapsed: f32,
) -> Response {
    let tp = active_palette();
    let font = FontId::proportional(12.5);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, tp.text_primary);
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
            palette::mix_color(tp.bg_elevated, accent, tint, 238)
        } else {
            let tint = 0.04 + 0.10 * hov + 0.06 * prs;
            palette::mix_color(tp.bg_glass_strong, accent, tint, 228)
        };
        let border = if primary {
            palette::with_alpha(accent, (148.0 + 78.0 * hov + 20.0 * prs).min(248.0) as u8)
        } else {
            palette::mix_color(tp.border_glass, accent, 0.24 + 0.56 * hov, (150.0 + 60.0 * hov) as u8)
        };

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

        let [_, _, _, fa] = fill.to_srgba_unmultiplied();
        let top_shift = if prs > 0.5 { 1 } else { 5 };
        let top_c = palette::shift_rgb(fill, top_shift, top_shift + 1, top_shift + 3, fa);
        let bot_c = palette::shift_rgb(fill, -2, -2, -1, fa);
        p.add(build_rounded_vertical_gradient_shape(rect, 14.0, top_c, bot_c));
        p.rect_stroke(rect, cr, Stroke::new(1.0_f32, border), StrokeKind::Inside);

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
                palette::mix_color(tp.text_primary, accent, 0.25, rim_a),
            ));
        }

        let mut cursor_x = rect.left() + pad_x;
        if let Some(kind) = icon {
            let ic = pos2(cursor_x + icon_sz * 0.5, rect.center().y);
            let icon_col = if primary {
                palette::mix_color(accent, tp.text_primary, 0.18 * hov, 255)
            } else {
                palette::mix_color(tp.text_secondary, accent, 0.30 + 0.70 * hov, 255)
            };
            paint_icon(p, ic, icon_sz, kind, icon_col, elapsed);
            cursor_x += icon_sz + gap;
        }
        if !label.is_empty() {
            let text_col = if primary {
                tp.text_primary
            } else {
                palette::mix_color(tp.text_secondary, tp.text_primary, 0.55 + 0.45 * hov, 255)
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

/// 呼吸发光状态胶囊（左侧脉冲光点 + 半透明暗玻璃状态标签，双世界自适应）
pub fn status_beacon(ui: &mut Ui, label: &str, color: Color32, pulsing: bool, elapsed: f32) {
    let tp = active_palette();
    let font = FontId::proportional(11.0);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, tp.text_primary);
    let w = (10.0 + 10.0 + 6.0 + galley.size().x + 11.0).ceil();
    let h = 26.0_f32;
    let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let cr = CornerRadius::same(13);
        let fill = palette::mix_color(tp.bg_glass_strong, color, 0.11, 224);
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
        p.circle_filled(dot_c + vec2(-0.8, -0.8), 1.1, tp.text_primary);

        p.galley(
            pos2(rect.left() + 24.0, rect.center().y - galley.size().y * 0.5),
            galley,
            palette::mix_color(tp.text_primary, color, 0.35, 255),
        );
    }
}

/// 平滑抗锯齿发光环形仪表（支持任意 0.0..=1.0 比例、中心主值与标题，双世界自适应）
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
    let tp = active_palette();
    let clamped = ratio.clamp(0.0, 1.0);
    let r = radius.max(12.0);
    let th = thickness.clamp(2.0, r * 0.45);

    painter.circle_stroke(
        center,
        r,
        Stroke::new(th, palette::with_alpha(tp.border_glass, 145)),
    );

    if clamped > 0.005 {
        let start = -FRAC_PI_2;
        let end = start + clamped * TAU;
        let segs = ((clamped * 48.0).ceil() as usize).clamp(8, 56);
        let pts = arc_points(center, r, start, end, segs);

        painter.add(Shape::line(
            pts.clone(),
            Stroke::new(th + 4.2, palette::with_alpha(color, 36)),
        ));
        painter.add(Shape::line(pts.clone(), Stroke::new(th, color)));

        if let Some(&tip) = pts.last() {
            painter.circle_filled(tip, th * 0.95, palette::with_alpha(color, 80));
            painter.circle_filled(tip, th * 0.52, tp.text_primary);
        }
    }

    let val_sz = (r * 0.40).clamp(type_scale::MICRO, 18.0);
    let title_sz = (r * 0.25).clamp(type_scale::MICRO, type_scale::CAPTION);
    painter.text(
        center + vec2(0.0, -r * 0.14),
        Align2::CENTER_CENTER,
        value,
        FontId::new(val_sz, bold_family_for(painter.ctx())),
        tp.text_primary,
    );
    painter.text(
        center + vec2(0.0, r * 0.28),
        Align2::CENTER_CENTER,
        title,
        FontId::proportional(title_sz),
        tp.text_muted,
    );
}

/// 带柔和渐变面积填充与末端发光点的实时火花折线图
pub fn paint_sparkline(painter: &Painter, rect: Rect, values: &[f32], color: Color32) {
    if rect.width() < 8.0 || rect.height() < 6.0 {
        return;
    }
    let tp = active_palette();

    let mid_y = rect.center().y;
    painter.line_segment(
        [pos2(rect.left(), mid_y), pos2(rect.right(), mid_y)],
        Stroke::new(0.75_f32, palette::with_alpha(tp.border_glass, 88)),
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
    painter.add(Shape::line(pts.clone(), Stroke::new(1.6_f32, color)));

    if let Some(&last) = pts.last() {
        painter.circle_filled(last, 5.2, palette::with_alpha(color, 64));
        painter.circle_filled(last, 2.5, tp.text_primary);
    }
}

/// 底部 Soul 六层一镜到底快捷胶囊（实时响应双世界色板）
pub fn layer_dock_pill(
    ui: &mut Ui,
    label: &str,
    status_color: Color32,
    active: bool,
    accent: Color32,
    elapsed: f32,
) -> Response {
    let tp = active_palette();
    let font = FontId::proportional(12.5);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, tp.text_primary);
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
            let fill = palette::mix_color(tp.bg_elevated, accent, tint, alpha);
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
                palette::mix_color(tp.border_glass, tp.text_primary, 0.45 * hov, (118.0 * hov) as u8)
            };
            p.rect_stroke(rect, cr, Stroke::new(1.0_f32, stroke_col), StrokeKind::Inside);

            if rect.width() > 24.0 {
                let rim_a = ((34.0 * hov).max(74.0 * act)) as u8;
                p.add(build_fading_hairline_shape(
                    rect.left() + 9.0,
                    rect.right() - 9.0,
                    rect.top() + 1.0,
                    1.0,
                    palette::mix_color(tp.text_primary, accent, 0.35 * act, rim_a),
                ));
            }
        }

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

        let dot_c = pos2(rect.left() + 13.5, rect.center().y);
        if active {
            let pulse = 0.5 + 0.5 * (elapsed * 3.0).sin();
            p.circle_filled(dot_c, 6.2 + pulse * 2.4, palette::with_alpha(status_color, 36));
            p.circle_filled(dot_c, 4.4 + pulse * 1.6, palette::with_alpha(status_color, 76));
        } else {
            p.circle_filled(dot_c, 4.5 + hov * 1.2, palette::with_alpha(status_color, (34.0 + 28.0 * hov) as u8));
        }
        p.circle_filled(dot_c, 2.7, status_color);
        p.circle_filled(dot_c + vec2(-0.7, -0.7), 0.95, tp.text_primary);

        let text_col = palette::mix_color(
            tp.text_secondary,
            tp.text_primary,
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

/// 精致暗玻璃迷你滑动开关（实时响应双世界色板）
pub fn toggle_pill_switch(ui: &mut Ui, on: &mut bool, label: &str, accent: Color32) -> Response {
    let tp = active_palette();
    let font = FontId::proportional(11.0);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, tp.text_secondary);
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
        let bg = palette::mix_color(tp.bg_glass_strong, accent, 0.06 * anim + 0.04 * hov, 210);
        let bd = palette::mix_color(tp.border_glass, accent, 0.35 * anim + 0.25 * hov, 145);
        p.rect_filled(rect, cr, bg);
        p.rect_stroke(rect, cr, Stroke::new(1.0_f32, bd), StrokeKind::Inside);

        let track_rect = Rect::from_min_size(
            pos2(rect.left() + 7.0, rect.center().y - track_h * 0.5),
            vec2(track_w, track_h),
        );
        let track_fill = palette::mix_color(tp.bg_input, accent, 0.36 * anim, 240);
        let track_bd = palette::mix_color(tp.border_glass, accent, 0.72 * anim, 190);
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
            palette::mix_color(tp.text_secondary, tp.text_primary, anim, 255),
        );

        let txt_col = palette::mix_color(tp.text_secondary, tp.text_primary, anim * 0.7 + hov * 0.3, 255);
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
    let tp = active_palette();
    let core_col = if tp.is_light {
        tp.text_primary
    } else {
        tp.specular_rim
    };
    painter.add(Shape::convex_polygon(vert, color, Stroke::NONE));
    painter.add(Shape::convex_polygon(horiz, color, Stroke::NONE));
    painter.circle_filled(c, (w * 0.55).max(1.0), core_col);
}

// ═════════════════════════════════════════════════════════════════════════════
// v2.2 统一规范交互控件（替代全部原生 egui Slider / DragValue / ComboBox / small_button）
// ═════════════════════════════════════════════════════════════════════════════

/// 精致微胶囊按钮（全仓替代裸 `ui.small_button`，深浅四界 WCAG 高对比度）。
pub fn micro_pill_button(ui: &mut Ui, label: &str, accent: Color32, primary: bool) -> Response {
    let tp = active_palette();
    let fam = if primary {
        bold_family_for(ui.ctx())
    } else {
        egui::FontFamily::Proportional
    };
    let font = FontId::new(type_scale::MICRO, fam);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, tp.text_primary);
    let w = (galley.size().x + 16.0).ceil();
    let h = 22.0_f32;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let hov = ui
        .ctx()
        .animate_bool_with_time(resp.id.with("mpill_hov"), resp.hovered(), 0.12);
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let cr = CornerRadius::same(if tp.use_chamfer { 3 } else { 7 });
        let fill = if primary {
            palette::mix_color(
                tp.surface_2,
                accent,
                (0.18 + 0.10 * hov).clamp(0.0, 0.34),
                if tp.is_light { 246 } else { 236 },
            )
        } else {
            palette::mix_color(
                tp.surface_2,
                accent,
                0.08 * hov,
                if tp.is_light { 238 } else { 216 },
            )
        };
        let border = if primary {
            palette::with_alpha(accent, (150.0 + 70.0 * hov) as u8)
        } else {
            palette::mix_color(tp.hairline, accent, hov * 0.6, 175)
        };
        p.rect_filled(rect, cr, fill);
        p.rect_stroke(rect, cr, Stroke::new(1.0_f32, border), StrokeKind::Inside);
        let text_col = if primary {
            if tp.is_light {
                accent
            } else {
                tp.text_primary
            }
        } else {
            palette::mix_color(tp.text_secondary, tp.text_primary, hov * 0.8, 255)
        };
        p.galley(
            pos2(
                rect.center().x - galley.size().x * 0.5,
                rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            text_col,
        );
    }
    resp
}

/// 精致定制滑块（全仓替代原生 `egui::Slider`）：4px 光学细轨道 + 主题填充条 + 悬停微放大旋钮。
pub fn styled_slider<Num: egui::emath::Numeric>(
    ui: &mut Ui,
    value: &mut Num,
    range: std::ops::RangeInclusive<Num>,
    width: f32,
    accent: Color32,
) -> Response {
    let tp = active_palette();
    let min_v = range.start().to_f64();
    let max_v = range.end().to_f64();
    let span = (max_v - min_v).max(1e-9);
    let mut cur = value.to_f64().clamp(min_v, max_v);

    let w = width.max(96.0);
    let h = 24.0_f32;
    let (rect, mut resp) = ui.allocate_exact_size(vec2(w, h), Sense::click_and_drag());
    if resp.hovered() || resp.dragged() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let pad_x = 8.0_f32;
    let track_x0 = rect.left() + pad_x;
    let track_x1 = (rect.right() - pad_x).max(track_x0 + 4.0);
    let track_w = (track_x1 - track_x0).max(1.0);

    if resp.clicked() || resp.dragged() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let t = ((pos.x - track_x0) / track_w).clamp(0.0, 1.0) as f64;
            let raw = min_v + t * span;
            let next = if Num::INTEGRAL { raw.round() } else { raw };
            let next_num = Num::from_f64(next.clamp(min_v, max_v));
            if (next_num.to_f64() - cur).abs() > 1e-9 {
                *value = next_num;
                cur = value.to_f64();
                resp.mark_changed();
            }
        }
    }

    let hov = ui.ctx().animate_bool_with_time(
        resp.id.with("sslider_hov"),
        resp.hovered() || resp.dragged(),
        0.12,
    );
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let cy = rect.center().y;
        let track_r = Rect::from_min_max(pos2(track_x0, cy - 2.5), pos2(track_x1, cy + 2.5));
        p.rect_filled(
            track_r,
            CornerRadius::same(3),
            palette::mix_color(tp.surface_3, tp.hairline, 0.35, 220),
        );

        let frac = ((cur - min_v) / span).clamp(0.0, 1.0) as f32;
        let knob_x = track_x0 + track_w * frac;
        if knob_x > track_x0 + 1.0 {
            let fill_r = Rect::from_min_max(pos2(track_x0, cy - 2.5), pos2(knob_x, cy + 2.5));
            p.rect_filled(fill_r, CornerRadius::same(3), accent);
        }

        let knob_c = pos2(knob_x, cy);
        let knob_rad = 6.2 + hov * 1.4;
        if hov > 0.05 {
            p.circle_filled(
                knob_c,
                knob_rad + 4.0,
                palette::with_alpha(accent, (38.0 * hov) as u8),
            );
        }
        let knob_fill = if tp.is_light {
            tp.surface_4
        } else {
            tp.text_primary
        };
        p.circle_filled(knob_c, knob_rad, knob_fill);
        p.circle_stroke(knob_c, knob_rad, Stroke::new(1.8_f32, accent));
    }
    resp
}

/// 精致数值步进器（全仓替代原生 `egui::DragValue`）：玻璃槽 + 纯矢量 `-` / `+` + 支持拖拽微调。
pub fn styled_stepper<Num: egui::emath::Numeric>(
    ui: &mut Ui,
    value: &mut Num,
    range: std::ops::RangeInclusive<Num>,
    step: f64,
    suffix: &str,
    accent: Color32,
) -> Response {
    let tp = active_palette();
    let min_v = range.start().to_f64();
    let max_v = range.end().to_f64();
    let cur_v = value.to_f64().clamp(min_v, max_v);
    let step_v = step.max(if Num::INTEGRAL { 1.0 } else { 0.1 });

    let label_txt = if Num::INTEGRAL {
        format!("{}{}", cur_v.round() as i64, suffix)
    } else {
        format!("{:.1}{}", cur_v, suffix)
    };
    let font = FontId::monospace(type_scale::MICRO);
    let galley = ui
        .painter()
        .layout_no_wrap(label_txt, font, tp.text_primary);
    let val_w = (galley.size().x + 16.0).max(56.0);
    let btn_w = 22.0_f32;
    let total_w = (btn_w * 2.0 + val_w).ceil();
    let h = 24.0_f32;

    let (rect, mut resp) = ui.allocate_exact_size(vec2(total_w, h), Sense::click_and_drag());
    let minus_rect = Rect::from_min_size(rect.min, vec2(btn_w, h));
    let plus_rect = Rect::from_min_size(pos2(rect.right() - btn_w, rect.top()), vec2(btn_w, h));
    let mid_rect = Rect::from_min_max(
        pos2(minus_rect.right(), rect.top()),
        pos2(plus_rect.left(), rect.bottom()),
    );

    if resp.hovered() {
        if let Some(pos) = ui.ctx().input(|i| i.pointer.hover_pos()) {
            if minus_rect.contains(pos) || plus_rect.contains(pos) {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            } else {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
            }
        }
    }

    let mut next_v = cur_v;
    if resp.clicked() {
        if let Some(pos) = resp.interact_pointer_pos() {
            if minus_rect.contains(pos) {
                next_v = (cur_v - step_v).clamp(min_v, max_v);
            } else if plus_rect.contains(pos) {
                next_v = (cur_v + step_v).clamp(min_v, max_v);
            }
        }
    } else if resp.dragged() {
        let dx = resp.drag_delta().x as f64;
        if dx.abs() > 0.25 {
            let delta = (dx * 0.25) * step_v;
            next_v = (cur_v + delta).clamp(min_v, max_v);
        }
    }

    let clamped_num = Num::from_f64(if Num::INTEGRAL { next_v.round() } else { next_v });
    if (clamped_num.to_f64() - cur_v).abs() > 1e-9 {
        *value = clamped_num;
        resp.mark_changed();
    }

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let cr = CornerRadius::same(if tp.use_chamfer { 3 } else { 7 });
        p.rect_filled(rect, cr, tp.bg_input);
        let bd = if resp.hovered() || resp.dragged() {
            palette::with_alpha(accent, 185)
        } else {
            tp.hairline
        };
        p.rect_stroke(rect, cr, Stroke::new(1.0_f32, bd), StrokeKind::Inside);

        // 分割细线
        let div_st = Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 150));
        p.line_segment(
            [
                pos2(minus_rect.right(), rect.top() + 4.0),
                pos2(minus_rect.right(), rect.bottom() - 4.0),
            ],
            div_st,
        );
        p.line_segment(
            [
                pos2(plus_rect.left(), rect.top() + 4.0),
                pos2(plus_rect.left(), rect.bottom() - 4.0),
            ],
            div_st,
        );

        // 纯矢量 `-` 与 `+` 符号（零字符偏差）
        let hover_pos = ui.ctx().input(|i| i.pointer.hover_pos());
        let minus_col = if cur_v <= min_v + 1e-9 {
            tp.text_muted
        } else if hover_pos.is_some_and(|hp| minus_rect.contains(hp)) {
            accent
        } else {
            tp.text_secondary
        };
        let plus_col = if cur_v >= max_v - 1e-9 {
            tp.text_muted
        } else if hover_pos.is_some_and(|hp| plus_rect.contains(hp)) {
            accent
        } else {
            tp.text_secondary
        };
        let mc = minus_rect.center();
        p.line_segment(
            [pos2(mc.x - 4.0, mc.y), pos2(mc.x + 4.0, mc.y)],
            Stroke::new(1.4_f32, minus_col),
        );
        let pc = plus_rect.center();
        p.line_segment(
            [pos2(pc.x - 4.0, pc.y), pos2(pc.x + 4.0, pc.y)],
            Stroke::new(1.4_f32, plus_col),
        );
        p.line_segment(
            [pos2(pc.x, pc.y - 4.0), pos2(pc.x, pc.y + 4.0)],
            Stroke::new(1.4_f32, plus_col),
        );

        // 中央数值文本
        p.galley(
            pos2(
                mid_rect.center().x - galley.size().x * 0.5,
                mid_rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            tp.text_primary,
        );
    }

    resp
}

/// 精致液态玻璃下拉选择器（全仓替代原生 `egui::ComboBox`）：
/// 胶囊触发器 + 旋转矢量箭头 + `liquid_glass` 弹出菜单，点击选项或外部即收起。
pub fn styled_dropdown(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash,
    selected_label: &str,
    width: f32,
    accent: Color32,
    add_options: impl FnOnce(&mut Ui, &mut bool),
) -> Response {
    let tp = active_palette();
    let popup_id = ui.make_persistent_id(id_salt);
    let mut is_open = ui
        .ctx()
        .data(|d| d.get_temp::<bool>(popup_id).unwrap_or(false));

    let w = width.max(120.0);
    let h = 28.0_f32;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if resp.clicked() {
        is_open = !is_open;
    }

    let open_t = ui
        .ctx()
        .animate_bool_with_time(popup_id.with("rot"), is_open, 0.14);
    let hov = ui
        .ctx()
        .animate_bool_with_time(popup_id.with("hov"), resp.hovered(), 0.12);

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let cr = CornerRadius::same(if tp.use_chamfer { 3 } else { 8 });
        let fill = palette::mix_color(
            tp.bg_input,
            accent,
            (0.06 * hov + 0.08 * open_t).clamp(0.0, 0.18),
            if tp.is_light { 244 } else { 232 },
        );
        let bd = if is_open || resp.hovered() {
            palette::with_alpha(accent, 195)
        } else {
            tp.hairline
        };
        p.rect_filled(rect, cr, fill);
        p.rect_stroke(rect, cr, Stroke::new(1.0_f32, bd), StrokeKind::Inside);

        let text_clip = Rect::from_min_max(
            pos2(rect.left() + 10.0, rect.top() + 2.0),
            pos2((rect.right() - 24.0).max(rect.left() + 16.0), rect.bottom() - 2.0),
        );
        let galley = p.layout_no_wrap(
            selected_label.to_string(),
            FontId::proportional(type_scale::CAPTION),
            tp.text_primary,
        );
        p.with_clip_rect(text_clip).galley(
            pos2(
                text_clip.left(),
                rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            tp.text_primary,
        );

        paint_chevron_rotated(
            p,
            pos2(rect.right() - 13.0, rect.center().y),
            4.2,
            open_t,
            if is_open { accent } else { tp.text_secondary },
        );
    }

    if is_open {
        let mut close_now = false;
        if ui.ctx().input(|i| i.key_pressed(egui::Key::Escape)) {
            close_now = true;
        }
        let screen = ui.ctx().screen_rect();
        let pop_w = w.min((screen.width() - 24.0).max(140.0));
        let pop_x = rect.left().clamp(screen.left() + 8.0, (screen.right() - pop_w - 8.0).max(screen.left() + 8.0));
        let pop_y = (rect.bottom() + 4.0).min((screen.bottom() - 160.0).max(screen.top() + 8.0));
        let mouse_pos = ui.ctx().input(|i| i.pointer.hover_pos());

        let area_resp = egui::Area::new(popup_id.with("menu"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos2(pop_x, pop_y))
            .show(ui.ctx(), |ui| {
                ui.set_min_width(pop_w);
                ui.set_max_width(pop_w);
                let slot = ui.painter().add(Shape::Noop);
                let inner = Frame::NONE
                    .inner_margin(Margin::same(6))
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt(popup_id.with("scroll"))
                            .max_height(260.0)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                add_options(ui, &mut close_now);
                            });
                    });
                crate::liquid_glass::paint_liquid_glass_panel_into_slot(
                    ui.painter(),
                    slot,
                    inner.response.rect,
                    if tp.use_chamfer { 0.0 } else { 10.0 },
                    &tp,
                    Some(accent),
                    mouse_pos,
                );
            });

        if ui.ctx().input(|i| i.pointer.any_click()) {
            if let Some(pos) = ui.ctx().input(|i| i.pointer.interact_pos()) {
                if !area_resp.response.rect.contains(pos) && !rect.contains(pos) {
                    close_now = true;
                }
            }
        }
        if close_now {
            is_open = false;
        }
    }

    ui.ctx().data_mut(|d| d.insert_temp(popup_id, is_open));
    resp
}

/// 精致下拉菜单选项行（配套 `styled_dropdown` 使用）。
pub fn styled_dropdown_option(
    ui: &mut Ui,
    label: &str,
    selected: bool,
    accent: Color32,
) -> Response {
    let tp = active_palette();
    let w = ui.available_width().max(100.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 26.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let cr = CornerRadius::same(if tp.use_chamfer { 2 } else { 6 });
        if selected {
            p.rect_filled(
                rect,
                cr,
                palette::mix_color(tp.surface_2, accent, 0.16, 236),
            );
        } else if resp.hovered() {
            p.rect_filled(rect, cr, palette::with_alpha(tp.surface_3, 210));
        }
        let fam = if selected {
            bold_family_for(ui.ctx())
        } else {
            egui::FontFamily::Proportional
        };
        let col = if selected {
            if tp.is_light {
                accent
            } else {
                tp.text_primary
            }
        } else {
            tp.text_secondary
        };
        let galley = p.layout_no_wrap(label.to_string(), FontId::new(type_scale::MICRO + 0.5, fam), col);
        p.with_clip_rect(rect.shrink2(vec2(8.0, 2.0))).galley(
            pos2(rect.left() + 8.0, rect.center().y - galley.size().y * 0.5),
            galley,
            col,
        );
    }
    resp
}
