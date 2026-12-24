#[allow(unused_imports)]
use crate::*;
/// LG-002：无框轻底雾 + 底部 2px 细光刃子页签条（彻底替代“外轨套描边胶囊”框中框）。
pub(crate) fn render_frameless_subtab_bar<T: Copy + Eq>(
    ui: &mut Ui,
    items: &[T],
    current: T,
    icon_of: impl Fn(T) -> IconKind,
    label_of: impl Fn(T) -> &'static str,
    accent_of: impl Fn(T) -> Color32,
    elapsed: f32,
) -> Option<T> {
    let tp = active_palette();
    let active_accent = accent_of(current);
    let bg_slot = ui.painter().add(Shape::Noop);
    let mut clicked: Option<T> = None;
    let inner = Frame::NONE
        .inner_margin(Margin::symmetric(6, 4))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                let fsize = theme::scaled_px(12.0);
                for &item in items {
                    let active = item == current;
                    let accent = accent_of(item);
                    let font = if active {
                        FontId::new(fsize, theme::font_family_bold())
                    } else {
                        FontId::proportional(fsize)
                    };
                    let galley = ui.painter().layout_no_wrap(
                        label_of(item).to_string(),
                        font,
                        tp.text_primary,
                    );
                    let bw = (galley.size().x + 34.0).max(76.0).ceil();
                    let bh = (galley.size().y + 12.0).max(28.0).ceil();
                    let (rect, resp) = ui.allocate_exact_size(vec2(bw, bh), Sense::click());
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                    }
                    if ui.is_rect_visible(rect) {
                        let cr = CornerRadius::same(if tp.use_chamfer { 4 } else { 8 });
                        if active {
                            ui.painter().rect_filled(
                                rect,
                                cr,
                                palette::with_alpha(accent, if tp.is_light { 24 } else { 30 }),
                            );
                            let blade_w = (rect.width() * 0.68).clamp(22.0, rect.width() - 12.0);
                            let blade_rect = Rect::from_min_size(
                                pos2(rect.center().x - blade_w * 0.5, rect.bottom() - 2.0),
                                vec2(blade_w, 2.0),
                            );
                            ui.painter()
                                .rect_filled(blade_rect, CornerRadius::same(1), accent);
                        } else if resp.hovered() {
                            ui.painter().rect_filled(
                                rect,
                                cr,
                                palette::with_alpha(
                                    tp.text_primary,
                                    if tp.is_light { 14 } else { 18 },
                                ),
                            );
                        }
                        let icon_col = if active || resp.hovered() {
                            accent
                        } else {
                            tp.text_muted
                        };
                        paint_icon(
                            ui.painter(),
                            pos2(rect.left() + 14.0, rect.center().y),
                            13.0,
                            icon_of(item),
                            icon_col,
                            elapsed,
                        );
                        let text_col = if active {
                            if tp.is_light {
                                accent
                            } else {
                                tp.text_primary
                            }
                        } else if resp.hovered() {
                            tp.text_primary
                        } else {
                            tp.text_secondary
                        };
                        ui.painter().galley(
                            pos2(rect.left() + 26.0, rect.center().y - galley.size().y * 0.5),
                            galley,
                            text_col,
                        );
                    }
                    if resp.clicked() && !active {
                        clicked = Some(item);
                    }
                }
            });
        });

    let bar_rect = inner.response.rect;
    spotlight_tour::record_module_subtab_rect(ui.ctx(), bar_rect);
    let bar_cr = CornerRadius::same(if tp.use_chamfer { 4 } else { 10 });
    ui.painter().set(
        bg_slot,
        Shape::rect_filled(
            bar_rect,
            bar_cr,
            palette::with_alpha(
                if tp.is_light {
                    tp.surface_1
                } else {
                    tp.bg_glass_strong
                },
                if tp.is_light { 216 } else { 148 },
            ),
        ),
    );
    paint_fading_hairline(
        ui.painter(),
        bar_rect.left() + 8.0,
        bar_rect.right() - 8.0,
        bar_rect.bottom() - 0.5,
        1.2,
        palette::with_alpha(active_accent, if tp.is_light { 120 } else { 100 }),
    );
    clicked
}

/// 独立无边框透明悬浮桌宠的自动淡隐玻璃小胶囊按钮。
pub(crate) fn floating_hud_chip(
    ui: &mut Ui,
    label: &str,
    active: bool,
    accent: Color32,
    alpha: f32,
) -> egui::Response {
    let tp = active_palette();
    let a = alpha.clamp(0.0, 1.0);
    let galley = ui.painter().layout_no_wrap(
        label.to_string(),
        FontId::proportional(11.0),
        palette::with_alpha(
            if active { accent } else { tp.text_primary },
            (255.0 * a) as u8,
        ),
    );
    let (rect, resp) = ui.allocate_exact_size(galley.size() + vec2(10.0, 5.0), Sense::click());
    if resp.hovered() && a > 0.2 {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let cr = CornerRadius::same(8);
        let fill = if active {
            palette::mix_color(tp.bg_elevated, accent, 0.26, (224.0 * a) as u8)
        } else if resp.hovered() {
            palette::mix_color(tp.bg_card, accent, 0.16, (206.0 * a) as u8)
        } else {
            palette::with_alpha(tp.bg_input, (150.0 * a) as u8)
        };
        let bd = if active {
            palette::with_alpha(accent, (195.0 * a) as u8)
        } else {
            palette::with_alpha(tp.border_glass, (112.0 * a) as u8)
        };
        p.rect_filled(rect, cr, fill);
        p.rect_stroke(rect, cr, Stroke::new(1.0_f32, bd), StrokeKind::Inside);
        p.galley(
            pos2(
                rect.center().x - galley.size().x * 0.5,
                rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            palette::with_alpha(tp.text_primary, (255.0 * a) as u8),
        );
    }
    resp
}

// ── Chrome 与抽屉精致视觉小件 ──────────────────────────────────────────────

#[allow(dead_code)]
pub(crate) fn render_version_chip(ui: &mut Ui, version: &str) {
    let tp = active_palette();
    let txt = format!("v{version}");
    let galley = ui.painter().layout_no_wrap(
        txt,
        FontId::proportional(theme::scaled_px(11.0)),
        tp.accent_secondary,
    );
    let (rect, _) = ui.allocate_exact_size(galley.size() + vec2(12.0, 5.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let cr = CornerRadius::same(tp.badge_radius());
        p.rect_filled(
            rect,
            cr,
            palette::mix_color(tp.bg_card, tp.accent_secondary, 0.14, 210),
        );
        p.rect_stroke(
            rect,
            cr,
            Stroke::new(1.0_f32, palette::with_alpha(tp.accent_secondary, 90)),
            StrokeKind::Inside,
        );
        p.galley(
            pos2(
                rect.center().x - galley.size().x * 0.5,
                rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            tp.accent_secondary,
        );
    }
}

pub(crate) fn render_kbd_chip(ui: &mut Ui, key_label: &str) {
    let tp = active_palette();
    ui_kit::kbd_chip(ui, &tp, key_label);
}

pub(crate) fn render_micro_badge(
    ui: &mut Ui,
    icon: Option<IconKind>,
    text: &str,
    color: Color32,
    elapsed: f32,
) {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), FontId::proportional(11.0), color);
    let ic_w = if icon.is_some() { 13.0 } else { 0.0 };
    let gap = if icon.is_some() { 5.0 } else { 0.0 };
    let (rect, _) = ui.allocate_exact_size(
        vec2((ic_w + gap + galley.size().x).ceil(), 18.0),
        Sense::hover(),
    );
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let mut x = rect.left();
        if let Some(kind) = icon {
            paint_icon(
                p,
                pos2(x + 6.0, rect.center().y),
                11.5,
                kind,
                color,
                elapsed,
            );
            x += ic_w + gap;
        }
        p.galley(
            pos2(x, rect.center().y - galley.size().y * 0.5),
            galley,
            color,
        );
    }
}

pub(crate) fn render_micro_dot(ui: &mut Ui) {
    let tp = active_palette();
    let (rect, _) = ui.allocate_exact_size(vec2(6.0, 18.0), Sense::hover());
    ui.painter()
        .circle_filled(rect.center(), 1.3, palette::with_alpha(tp.text_muted, 110));
}

pub(crate) fn render_bottom_link_pill(
    ui: &mut Ui,
    icon: IconKind,
    label: &str,
    accent: Color32,
    elapsed: f32,
) -> egui::Response {
    let tp = active_palette();
    let is_paper = matches!(
        tp.id,
        ThemeId::NeoCeladonEditorial
            | ThemeId::SunlitConservatory
            | ThemeId::WeaveLinenDay
            | ThemeId::WeaveIndigoNight
    );
    let galley = ui.painter().layout_no_wrap(
        label.to_string(),
        FontId::proportional(11.0),
        tp.text_secondary,
    );
    let pad_l = if is_paper { 4.0 } else { 8.0 };
    let pad_r = if is_paper { 5.0 } else { 9.0 };
    let w = (pad_l + 11.5 + 4.5 + galley.size().x + pad_r).ceil();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 20.0), Sense::click());
    let hovered = resp.hovered();
    if hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        if is_paper {
            // 03 天青 / 08 温室：去厚重圆角边框，纯宣纸文字+图标轻触热区
            if hovered {
                p.rect_filled(rect, CornerRadius::same(3), palette::with_alpha(accent, 22));
                p.line_segment(
                    [
                        pos2(rect.left() + 3.0, rect.bottom() - 1.0),
                        pos2(rect.right() - 3.0, rect.bottom() - 1.0),
                    ],
                    Stroke::new(1.0_f32, accent),
                );
            }
        } else {
            paint_themed_control_surface(
                p,
                rect,
                &tp,
                ControlRole::Standard,
                accent,
                false,
                hovered,
                if tp.use_chamfer { None } else { Some(7.0) },
            );
        }
        let txt_col = if hovered {
            if is_paper {
                accent
            } else {
                tp.text_primary
            }
        } else {
            tp.text_secondary
        };
        paint_icon(
            p,
            pos2(rect.left() + pad_l + 5.5, rect.center().y),
            11.0,
            icon,
            if hovered {
                accent
            } else {
                palette::with_alpha(accent, 195)
            },
            elapsed,
        );
        let draw_galley =
            ui.painter()
                .layout_no_wrap(label.to_string(), FontId::proportional(11.0), txt_col);
        p.galley(
            pos2(
                rect.left() + pad_l + 15.5,
                rect.center().y - draw_galley.size().y * 0.5,
            ),
            draw_galley,
            txt_col,
        );
    }
    resp
}

/// 01 玄曜棱镜品牌标志：手绘尖顶六边形翡翠棱镜标（纯矢量，零豆腐块风险）。
pub(crate) fn paint_emerald_prism_logo(painter: &egui::Painter, center: egui::Pos2, r: f32, color: Color32) {
    let mut hex = Vec::with_capacity(6);
    for i in 0..6 {
        let a = -std::f32::consts::FRAC_PI_2 + i as f32 * (std::f32::consts::TAU / 6.0);
        hex.push(pos2(center.x + a.cos() * r, center.y + a.sin() * r));
    }
    painter.add(Shape::convex_polygon(
        hex,
        palette::with_alpha(color, 34),
        Stroke::new(1.25_f32, color),
    ));
    let diamond = vec![
        pos2(center.x, center.y - r * 0.62),
        pos2(center.x + r * 0.44, center.y),
        pos2(center.x, center.y + r * 0.62),
        pos2(center.x - r * 0.44, center.y),
    ];
    painter.add(Shape::convex_polygon(
        diamond,
        palette::with_alpha(color, 195),
        Stroke::NONE,
    ));
}

/// 02 星穹灵动岛品牌四角星标（纯矢量交叉窄菱形）。
pub(crate) fn paint_four_star_vec(painter: &egui::Painter, center: egui::Pos2, r: f32, color: Color32) {
    let w = r * 0.28;
    let v_pts = vec![
        pos2(center.x, center.y - r),
        pos2(center.x + w, center.y),
        pos2(center.x, center.y + r),
        pos2(center.x - w, center.y),
    ];
    let h_pts = vec![
        pos2(center.x - r, center.y),
        pos2(center.x, center.y - w),
        pos2(center.x + r, center.y),
        pos2(center.x, center.y + w),
    ];
    painter.add(Shape::convex_polygon(v_pts, color, Stroke::NONE));
    painter.add(Shape::convex_polygon(h_pts, color, Stroke::NONE));
}

/// 09 星象仪轨 3px/6px 纯矢量空心香槟金菱形（替代任何高风险 Unicode 符号，100% 零豆腐块）。
pub(crate) fn paint_diamond_outline_vec(
    painter: &egui::Painter,
    center: egui::Pos2,
    r: f32,
    color: Color32,
    stroke_w: f32,
) {
    let pts = vec![
        pos2(center.x, center.y - r),
        pos2(center.x + r, center.y),
        pos2(center.x, center.y + r),
        pos2(center.x - r, center.y),
        pos2(center.x, center.y - r),
    ];
    painter.add(Shape::line(pts, Stroke::new(stroke_w, color)));
}
pub(crate) fn render_frameless_resize_handles(ctx: &egui::Context) {
    if ctx.input(|i| i.viewport().maximized.unwrap_or(false)) || ctx.is_using_pointer() {
        return;
    }
    let screen = ctx.screen_rect();
    if screen.width() < 200.0 || screen.height() < 200.0 {
        return;
    }
    let (hover_pos, primary_pressed) =
        ctx.input(|i| (i.pointer.hover_pos(), i.pointer.primary_pressed()));
    let Some(p) = hover_pos else {
        return;
    };
    const EDGE: f32 = 6.0;
    let left = p.x <= screen.left() + EDGE;
    let right = p.x >= screen.right() - EDGE;
    let top = p.y <= screen.top() + EDGE;
    let bottom = p.y >= screen.bottom() - EDGE;
    let hit = match (left, right, top, bottom) {
        (true, false, true, false) => Some((egui::ResizeDirection::NorthWest, CursorIcon::ResizeNwSe)),
        (false, true, true, false) => Some((egui::ResizeDirection::NorthEast, CursorIcon::ResizeNeSw)),
        (true, false, false, true) => Some((egui::ResizeDirection::SouthWest, CursorIcon::ResizeNeSw)),
        (false, true, false, true) => Some((egui::ResizeDirection::SouthEast, CursorIcon::ResizeNwSe)),
        (true, false, false, false) => Some((egui::ResizeDirection::West, CursorIcon::ResizeHorizontal)),
        (false, true, false, false) => Some((egui::ResizeDirection::East, CursorIcon::ResizeHorizontal)),
        (false, false, true, false) => Some((egui::ResizeDirection::North, CursorIcon::ResizeVertical)),
        (false, false, false, true) => Some((egui::ResizeDirection::South, CursorIcon::ResizeVertical)),
        _ => None,
    };
    if let Some((dir, cursor)) = hit {
        ctx.set_cursor_icon(cursor);
        if primary_pressed {
            ctx.send_viewport_cmd(ViewportCommand::BeginResize(dir));
        }
    }
}

/// 经典顶栏右上角无框窗口控制按钮（`- □ ×`）。
/// 严格遵循 JOUSKA `G-056`：纯指针点击响应，绝不获取键盘焦点，防止方向键+回车误触关闭。
pub(crate) fn render_classic_window_controls(ui: &mut Ui, ctx: &egui::Context, tp: &theme::ThemePalette) {
    ui.spacing_mut().item_spacing.x = 2.0;
    let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
    let btn_size = vec2(28.0, 24.0);
    let cr = CornerRadius::same(if tp.use_chamfer { 3 } else { 6 });

    // 从右到左布局：× -> □ -> -
    // 1. 关闭 ×
    let (close_r, close_resp) = ui.allocate_exact_size(btn_size, Sense::click());
    if close_resp.hovered() {
        ctx.set_cursor_icon(CursorIcon::PointingHand);
        ui.painter()
            .rect_filled(close_r, cr, palette::with_alpha(tp.semantic_err, 215));
    }
    let close_col = if close_resp.hovered() {
        Color32::WHITE
    } else {
        tp.text_secondary
    };
    let cc = close_r.center();
    let d = 4.2_f32;
    ui.painter().line_segment(
        [pos2(cc.x - d, cc.y - d), pos2(cc.x + d, cc.y + d)],
        Stroke::new(1.3_f32, close_col),
    );
    ui.painter().line_segment(
        [pos2(cc.x + d, cc.y - d), pos2(cc.x - d, cc.y + d)],
        Stroke::new(1.3_f32, close_col),
    );
    if close_resp
        .on_hover_text("关闭窗口")
        .clicked_by(egui::PointerButton::Primary)
    {
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }

    // 2. 最大化 / 还原 □
    let (max_r, max_resp) = ui.allocate_exact_size(btn_size, Sense::click());
    if max_resp.hovered() {
        ctx.set_cursor_icon(CursorIcon::PointingHand);
        ui.painter()
            .rect_filled(max_r, cr, palette::with_alpha(tp.text_primary, 24));
    }
    let max_col = if max_resp.hovered() {
        tp.text_primary
    } else {
        tp.text_secondary
    };
    let mc = max_r.center();
    if is_max {
        let front = Rect::from_center_size(pos2(mc.x - 1.2, mc.y + 1.2), vec2(7.5, 7.5));
        ui.painter().rect_stroke(
            front,
            CornerRadius::same(1),
            Stroke::new(1.2_f32, max_col),
            StrokeKind::Inside,
        );
        ui.painter().line_segment(
            [
                pos2(front.left() + 2.0, front.top() - 2.2),
                pos2(front.right() + 2.2, front.top() - 2.2),
            ],
            Stroke::new(1.1_f32, max_col),
        );
        ui.painter().line_segment(
            [
                pos2(front.right() + 2.2, front.top() - 2.2),
                pos2(front.right() + 2.2, front.bottom() - 2.0),
            ],
            Stroke::new(1.1_f32, max_col),
        );
    } else {
        let box_r = Rect::from_center_size(mc, vec2(8.6, 8.6));
        ui.painter().rect_stroke(
            box_r,
            CornerRadius::same(1),
            Stroke::new(1.2_f32, max_col),
            StrokeKind::Inside,
        );
    }
    if max_resp
        .on_hover_text(if is_max { "还原窗口" } else { "最大化窗口" })
        .clicked_by(egui::PointerButton::Primary)
    {
        ctx.send_viewport_cmd(ViewportCommand::Maximized(!is_max));
    }

    // 3. 最小化 -
    let (min_r, min_resp) = ui.allocate_exact_size(btn_size, Sense::click());
    if min_resp.hovered() {
        ctx.set_cursor_icon(CursorIcon::PointingHand);
        ui.painter()
            .rect_filled(min_r, cr, palette::with_alpha(tp.text_primary, 24));
    }
    let min_col = if min_resp.hovered() {
        tp.text_primary
    } else {
        tp.text_secondary
    };
    let nc = min_r.center();
    ui.painter().line_segment(
        [pos2(nc.x - 4.8, nc.y + 0.5), pos2(nc.x + 4.8, nc.y + 0.5)],
        Stroke::new(1.3_f32, min_col),
    );
    if min_resp
        .on_hover_text("最小化窗口")
        .clicked_by(egui::PointerButton::Primary)
    {
        ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
    }
}
