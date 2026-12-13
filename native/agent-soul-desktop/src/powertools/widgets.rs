//! 概览侧栏与仪表盘共用的 Onyx 小控件（全部用 Painter 手绘，取色只走 `onyx.rs`）。

use crate::onyx::{
    alpha, apply_onyx_style, mix, mono, opacity, paint_onyx_icon, sans, OnyxIcon, OnyxTokens,
};
use crate::soul_gfx::{self, BlurSourceLayer, SdfSurfaceStyle};
use crate::theme::{active_palette, contrast_on, palette};
use crate::ui_kit::{paint_themed_control_surface, ControlRole};
use egui::text::{LayoutJob, TextWrapping};
use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Galley, Id, Key, Margin,
    Order, Painter, Pos2, Rect, Response, ScrollArea, Sense, Shadow, Shape, Stroke, StrokeKind, Ui,
};
use std::hash::Hash;
use std::sync::Arc;

/// 单行文字，超宽时末尾省略。
pub fn trunc_galley(
    painter: &Painter,
    text: &str,
    font: FontId,
    color: Color32,
    max_w: f32,
) -> Arc<Galley> {
    let mut job = LayoutJob::simple_singleline(text.replace(['\n', '\r'], " "), font, color);
    job.wrap = TextWrapping::truncate_at_width(max_w.max(4.0));
    painter.layout_job(job)
}

/// 至多 `rows` 行，超出末尾省略（等价于 `-webkit-line-clamp`）。
pub fn clamp_galley(
    painter: &Painter,
    text: &str,
    font: FontId,
    color: Color32,
    max_w: f32,
    rows: usize,
) -> Arc<Galley> {
    let mut job = LayoutJob::simple(text.replace('\r', ""), font, color, max_w.max(4.0));
    job.wrap = TextWrapping {
        max_width: max_w.max(4.0),
        max_rows: rows.max(1),
        break_anywhere: true,
        overflow_character: Some('\u{2026}'),
    };
    painter.layout_job(job)
}

/// 在 `rect` 内按对齐方式绘制一行省略文字，返回实际绘制区域。
pub fn text_in(
    painter: &Painter,
    rect: Rect,
    align: Align2,
    text: &str,
    font: FontId,
    color: Color32,
) -> Rect {
    let g = trunc_galley(painter, text, font, color, rect.width());
    let size = g.size();
    let x = match align.x() {
        egui::Align::Min => rect.left(),
        egui::Align::Center => rect.center().x - size.x * 0.5,
        egui::Align::Max => rect.right() - size.x,
    };
    let y = match align.y() {
        egui::Align::Min => rect.top(),
        egui::Align::Center => rect.center().y - size.y * 0.5,
        egui::Align::Max => rect.bottom() - size.y,
    };
    let r = Rect::from_min_size(pos2(x, y), size);
    painter.galley(r.min, g, color);
    r
}

pub fn text_width(painter: &Painter, text: &str, font: FontId) -> f32 {
    painter
        .layout_no_wrap(text.to_string(), font, Color32::WHITE)
        .size()
        .x
}

/// 6px 语义圆点。
pub fn status_dot(painter: &Painter, center: Pos2, color: Color32) {
    painter.circle_filled(center, 3.0, color);
}

/// 卡片容器（`.pt-card`）：直接同步当前七曜 `ThemePalette` 纸面/深空底色、描边与圆角。
pub fn card_frame(_t: &OnyxTokens) -> Frame {
    let tp = active_palette();
    let r = if tp.use_chamfer {
        3u8
    } else if tp.is_light {
        6u8
    } else {
        (tp.card_radius.clamp(6.0, 14.0)).round() as u8
    };
    Frame::NONE
        .fill(palette::with_alpha(
            tp.surface_1,
            if tp.is_light { 244 } else { 222 },
        ))
        .stroke(Stroke::new(tp.border_width.max(0.75), tp.hairline))
        .corner_radius(CornerRadius::same(r))
}

/// 七曜 `soul_gfx` SDF 卡片容器（自动服从 45° 斜切 / 6px 菱形双框 / 0.65px 宣纸乌丝栏 / 液态折射）。
pub fn pt_sdf_card(ui: &mut Ui, accent: Option<Color32>, add_contents: impl FnOnce(&mut Ui)) {
    let tp = active_palette();
    let slot = ui.painter().add(Shape::Noop);
    let inner = Frame::NONE.inner_margin(Margin::ZERO).show(ui, |ui| {
        add_contents(ui);
    });
    let fill = palette::with_alpha(tp.surface_1, if tp.is_light { 246 } else { 216 });
    let mut st = SdfSurfaceStyle::from_theme(&tp, None, Some(fill), accent, None, false, None);
    st.shadow_blur = if tp.is_light { 5.0 } else { 9.0 };
    st.blur_layer = BlurSourceLayer::None;
    soul_gfx::paint_sdf_surface_into_slot(ui.painter(), slot, inner.response.rect, &st);
}

/// 浮层阴影（全主题自适应，浅色纸面暖调柔和阴影，深色深邃不发脏）。
pub fn popup_shadow() -> Shadow {
    let tp = active_palette();
    Shadow {
        offset: [0, 8],
        blur: if tp.is_light { 18 } else { 24 },
        spread: 0,
        color: if tp.is_light {
            palette::mix_color(tp.text_primary, tp.bg_deep, 0.35, 38)
        } else {
            palette::with_alpha(tp.bg_deep, 128)
        },
    }
}

/// 数字等宽排版：文本里含数字的连续 ASCII 片段（`96.6%`、`$0.08`、`35.13M`、`5:15`）走等宽字体，
/// 其余（中文、单位词）走正文字体。等价于 CSS `font-variant-numeric: tabular-nums`，同列数字逐位对齐。
pub fn tabular_job(text: &str, size: f32, color: Color32) -> LayoutJob {
    use egui::text::TextFormat;
    let mut job = LayoutJob::default();
    for (piece, numeric) in tabular_runs(text) {
        let font = if numeric { mono(size) } else { sans(size) };
        job.append(piece, 0.0, TextFormat::simple(font, color));
    }
    job
}

/// 把文本切成「等宽数字段 / 正文段」交替的片段（相邻同类合并）。
pub fn tabular_runs(text: &str) -> Vec<(&str, bool)> {
    // 1) 先按「ASCII 非空白」与「其它（空白、中文等）」切成词
    let mut words: Vec<(usize, usize, bool)> = Vec::new();
    for (i, ch) in text.char_indices() {
        let ascii_word = ch.is_ascii() && !ch.is_ascii_whitespace();
        match words.last_mut() {
            Some((_, end, kind)) if *kind == ascii_word => *end = i + ch.len_utf8(),
            _ => words.push((i, i + ch.len_utf8(), ascii_word)),
        }
    }
    // 2) 含数字的 ASCII 词记为数字段，再合并相邻同类
    let mut runs: Vec<(usize, usize, bool)> = Vec::new();
    for (s, e, ascii_word) in words {
        let numeric = ascii_word && text[s..e].chars().any(|c| c.is_ascii_digit());
        match runs.last_mut() {
            Some((_, end, kind)) if *kind == numeric => *end = e,
            _ => runs.push((s, e, numeric)),
        }
    }
    runs.into_iter().map(|(s, e, n)| (&text[s..e], n)).collect()
}

/// 按锚点对齐绘制等宽数字文本，返回占用矩形。
pub fn paint_tabular(
    painter: &Painter,
    anchor: Pos2,
    align: Align2,
    text: &str,
    size: f32,
    color: Color32,
) -> Rect {
    let galley = painter.layout_job(tabular_job(text, size, color));
    let rect = align.anchor_size(anchor, galley.size());
    painter.galley(rect.min, galley, color);
    rect
}

/// 在指定矩形上做透明底图标按钮：悬停浮现浅底，`active` 时保持前景色（例如已固定的 Pin）。
#[allow(clippy::too_many_arguments)]
pub fn icon_button_at(
    ui: &Ui,
    rect: Rect,
    id: Id,
    t: &OnyxTokens,
    icon: OnyxIcon,
    icon_size: f32,
    active: bool,
    rotation_deg: f32,
    tooltip: &str,
) -> Response {
    let resp = ui.interact(rect, id, Sense::click());
    let hov =
        crate::ui_motion::animate_bool(ui.ctx(), resp.id.with("pt_icon_hov"), resp.hovered(), 0.14);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let p = ui.painter();
    if hov > 0.01 {
        p.rect_filled(
            rect,
            CornerRadius::same(6),
            opacity(alpha(t.foreground, 0.08), hov),
        );
    }
    let base = if active {
        t.foreground
    } else {
        t.muted_foreground
    };
    let col = mix(t.foreground, base, hov);
    let op = if active {
        0.85 + 0.15 * hov
    } else {
        0.55 + 0.45 * hov
    };
    paint_onyx_icon(
        p,
        rect.center(),
        icon_size,
        icon,
        opacity(col, op),
        1.6,
        rotation_deg,
        icon == OnyxIcon::Pin && active,
    );
    if tooltip.is_empty() {
        resp
    } else {
        resp.on_hover_text(tooltip)
    }
}

/// 设计稿 `.pt-icon-btn`：28×28 圆角 7 的工具按钮（刷新时图标自转）。
pub fn tool_button(
    ui: &mut Ui,
    t: &OnyxTokens,
    icon: OnyxIcon,
    icon_size: f32,
    spin_deg: f32,
    tooltip: &str,
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
    let hov =
        crate::ui_motion::animate_bool(ui.ctx(), resp.id.with("pt_tool_hov"), resp.hovered(), 0.12);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let p = ui.painter();
    if hov > 0.01 {
        p.rect_filled(
            rect,
            CornerRadius::same(7),
            opacity(alpha(t.secondary, 0.75), hov),
        );
    }
    paint_onyx_icon(
        p,
        rect.center(),
        icon_size,
        icon,
        mix(t.foreground, t.muted_foreground, hov),
        1.9,
        spin_deg,
        false,
    );
    resp.on_hover_text(tooltip)
}

/// 设计稿 `.pt-btn-sec`：30px 高的主题变形次级按钮。
pub fn secondary_button(ui: &mut Ui, _t: &OnyxTokens, label: &str, enabled: bool) -> Response {
    let tp = active_palette();
    let font = sans(12.0);
    let w = text_width(ui.painter(), label, font.clone()) + 22.0;
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(vec2(w.ceil(), 30.0), sense);
    if enabled && resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let op = if enabled { 1.0 } else { 0.55 };
    let p = ui.painter();
    paint_themed_control_surface(
        p,
        rect,
        &tp,
        ControlRole::Standard,
        tp.accent_secondary,
        false,
        enabled && resp.hovered(),
        None,
    );
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        font,
        opacity(tp.text_primary, op),
    );
    resp
}

/// 主色按钮（保存，自动依据当前七曜主题变形并保证前景 WCAG >= 4.5:1 对比度）。
pub fn primary_button(ui: &mut Ui, _t: &OnyxTokens, label: &str, enabled: bool) -> Response {
    let tp = active_palette();
    let font = sans(12.0);
    let w = text_width(ui.painter(), label, font.clone()) + 24.0;
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(vec2(w.ceil(), 30.0), sense);
    if enabled && resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let op = if enabled { 1.0 } else { 0.5 };
    let p = ui.painter();
    let fill = if enabled && resp.hovered() {
        palette::shift_rgb(tp.accent_primary, 10, 10, 10, 255)
    } else {
        tp.accent_primary
    };
    let mut st = SdfSurfaceStyle::from_theme(
        &tp,
        Some(if tp.use_chamfer {
            0.0
        } else if tp.is_light {
            5.0
        } else {
            8.0
        }),
        Some(opacity(fill, op)),
        Some(tp.accent_primary),
        None,
        enabled && resp.hovered(),
        None,
    );
    st.border_width = 0.0;
    st.shadow_blur = 0.0;
    st.shadow_color = Color32::TRANSPARENT;
    st.blur_layer = BlurSourceLayer::None;
    soul_gfx::paint_sdf_surface(p, rect, &st);

    let fg = contrast_on(fill);
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        font,
        opacity(fg, op),
    );
    resp
}

/// 微标签（思考深度 `Low/High`、`压缩`、`骤降`、`API 优惠`）。
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TagStyle {
    /// `.pt-effort`：描边 + 弱化文字
    Outline,
    /// 主色淡底
    Primary,
    /// 琥珀色优惠标签
    Promo,
    /// 红底骤降标签
    Danger,
}

/// 绘制微标签并返回占用矩形（左上角对齐 `at`；严格遵守 >= 11.0px 字号门禁）。
pub fn paint_tag(
    painter: &Painter,
    t: &OnyxTokens,
    at: Pos2,
    text: &str,
    style: TagStyle,
    height: f32,
) -> Rect {
    let tp = active_palette();
    let font = sans(11.0);
    let tw = text_width(painter, text, font.clone());
    let pad = if style == TagStyle::Promo { 6.0 } else { 5.0 };
    let rect = Rect::from_min_size(at, vec2((tw + pad * 2.0).ceil(), height));
    let cr = CornerRadius::same(if tp.use_chamfer { 2 } else { 4 });
    let (fill, stroke, fg) = match style {
        TagStyle::Outline => (Color32::TRANSPARENT, Some(tp.hairline), tp.text_muted),
        TagStyle::Primary => (
            alpha(tp.accent_primary, if tp.is_light { 0.12 } else { 0.16 }),
            None,
            if tp.is_light {
                tp.accent_primary
            } else {
                mix(tp.accent_primary, tp.text_primary, 0.78)
            },
        ),
        TagStyle::Promo => (
            alpha(tp.semantic_warn, if tp.is_light { 0.12 } else { 0.16 }),
            Some(alpha(tp.semantic_warn, 0.38)),
            tp.semantic_warn,
        ),
        TagStyle::Danger => (
            alpha(tp.semantic_err, if tp.is_light { 0.12 } else { 0.16 }),
            None,
            if tp.is_light {
                tp.semantic_err
            } else {
                t.error_text()
            },
        ),
    };
    painter.rect_filled(rect, cr, fill);
    if let Some(s) = stroke {
        painter.rect_stroke(rect, cr, Stroke::new(1.0_f32, s), StrokeKind::Inside);
    }
    painter.text(rect.center(), Align2::CENTER_CENTER, text, font, fg);
    rect
}

/// 胶囊小切换组（热力图右上角 `Token | 请求 | 费用`，自适应七曜轮廓与浅色对比度）。
pub fn pill_tabs(
    ui: &mut Ui,
    id_salt: &str,
    _t: &OnyxTokens,
    labels: &[&str],
    selected: usize,
    disabled: &[bool],
) -> Option<usize> {
    let tp = active_palette();
    let font = sans(12.0);
    let widths: Vec<f32> = labels
        .iter()
        .map(|l| text_width(ui.painter(), l, font.clone()) + 20.0)
        .collect();
    let total = widths.iter().sum::<f32>() + 2.0 * (labels.len().saturating_sub(1)) as f32 + 4.0;
    let (rect, _) = ui.allocate_exact_size(vec2(total.ceil(), 30.0), Sense::hover());
    let p = ui.painter().clone();
    let outer_r = if tp.use_chamfer {
        3u8
    } else if tp.is_light {
        5u8
    } else {
        15u8
    };
    let inner_r = if tp.use_chamfer {
        2u8
    } else if tp.is_light {
        4u8
    } else {
        12u8
    };
    p.rect_filled(
        rect,
        CornerRadius::same(outer_r),
        palette::with_alpha(tp.surface_2, if tp.is_light { 196 } else { 160 }),
    );
    p.rect_stroke(
        rect,
        CornerRadius::same(outer_r),
        Stroke::new(tp.border_width.max(0.75), tp.hairline),
        StrokeKind::Inside,
    );
    let mut x = rect.left() + 2.0;
    let mut clicked = None;
    for (i, label) in labels.iter().enumerate() {
        let r = Rect::from_min_size(pos2(x, rect.top() + 2.0), vec2(widths[i], 24.0));
        x += widths[i] + 2.0;
        let off = disabled.get(i).copied().unwrap_or(false);
        let resp = ui.interact(
            r,
            Id::new(("pt_pill_tab", id_salt, i)),
            if off { Sense::hover() } else { Sense::click() },
        );
        let active = i == selected;
        if active {
            p.rect_filled(
                r,
                CornerRadius::same(inner_r),
                if tp.is_light {
                    tp.surface_1
                } else {
                    tp.surface_3
                },
            );
            if tp.is_light {
                p.rect_stroke(
                    r,
                    CornerRadius::same(inner_r),
                    Stroke::new(0.75_f32, palette::with_alpha(tp.accent_primary, 150)),
                    StrokeKind::Inside,
                );
            }
        } else if resp.hovered() && !off {
            p.rect_filled(r, CornerRadius::same(inner_r), alpha(tp.text_primary, 0.06));
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        let col = if off {
            opacity(tp.text_muted, 0.5)
        } else if active {
            if tp.is_light {
                tp.accent_primary
            } else {
                tp.text_primary
            }
        } else {
            tp.text_secondary
        };
        p.text(r.center(), Align2::CENTER_CENTER, *label, font.clone(), col);
        if resp.clicked() && !off {
            clicked = Some(i);
        }
    }
    clicked
}

/// 分段开关（价格口径 `正式标准价 | 含 API 优惠`）。
pub fn segmented(
    ui: &mut Ui,
    id_salt: &str,
    t: &OnyxTokens,
    labels: &[&str],
    selected: usize,
) -> Option<usize> {
    let tp = active_palette();
    let font = sans(12.0);
    let widths: Vec<f32> = labels
        .iter()
        .map(|l| text_width(ui.painter(), l, font.clone()) + 18.0)
        .collect();
    let total = widths.iter().sum::<f32>() + 2.0 * (labels.len().saturating_sub(1)) as f32 + 4.0;
    let (rect, _) = ui.allocate_exact_size(vec2(total.ceil(), 30.0), Sense::hover());
    let p = ui.painter().clone();
    let outer_r = if tp.use_chamfer {
        3u8
    } else if tp.is_light {
        5u8
    } else {
        8u8
    };
    let inner_r = if tp.use_chamfer {
        2u8
    } else if tp.is_light {
        4u8
    } else {
        6u8
    };
    p.rect_filled(rect, CornerRadius::same(outer_r), t.segmented_track());
    p.rect_stroke(
        rect,
        CornerRadius::same(outer_r),
        Stroke::new(tp.border_width.max(0.75), tp.hairline),
        StrokeKind::Inside,
    );
    let mut x = rect.left() + 2.0;
    let mut clicked = None;
    for (i, label) in labels.iter().enumerate() {
        let r = Rect::from_min_size(
            pos2(x, rect.top() + 2.0),
            vec2(widths[i], rect.height() - 4.0),
        );
        x += widths[i] + 2.0;
        let resp = ui.interact(r, Id::new(("pt_segmented", id_salt, i)), Sense::click());
        let active = i == selected;
        if active {
            if !tp.is_light {
                p.rect_filled(
                    r.translate(vec2(0.0, 1.0)),
                    CornerRadius::same(inner_r),
                    palette::with_alpha(tp.bg_deep, 64),
                );
            }
            p.rect_filled(r, CornerRadius::same(inner_r), tp.surface_1);
            p.rect_stroke(
                r,
                CornerRadius::same(inner_r),
                Stroke::new(0.8_f32, palette::with_alpha(tp.accent_primary, 130)),
                StrokeKind::Inside,
            );
        }
        if resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        let col = if active {
            if tp.is_light {
                tp.accent_primary
            } else {
                tp.text_primary
            }
        } else if resp.hovered() {
            tp.text_primary
        } else {
            tp.text_muted
        };
        p.text(r.center(), Align2::CENTER_CENTER, *label, font.clone(), col);
        if resp.clicked() && !active {
            clicked = Some(i);
        }
    }
    clicked
}

/// Onyx 风格下拉选择（`.pt-field`：34px 高、8px 圆角）。`options` 为 `(值, 显示名)`，返回新选中的值。
pub fn onyx_select(
    ui: &mut Ui,
    id_salt: impl Hash,
    t: &OnyxTokens,
    selected_value: &str,
    options: &[(String, String)],
    min_w: f32,
    max_w: f32,
) -> Option<String> {
    let id = ui.make_persistent_id(id_salt);
    let popup_id = id.with("popup");
    let font = sans(13.0);
    let current = options
        .iter()
        .find(|(v, _)| v == selected_value)
        .map(|(_, l)| l.as_str())
        .unwrap_or(selected_value);
    let w = (text_width(ui.painter(), current, font.clone()) + 10.0 + 30.0)
        .clamp(min_w, max_w.max(min_w));
    let (rect, resp) = ui.allocate_exact_size(vec2(w.ceil(), 34.0), Sense::click());
    let open = ui.memory(|m| m.is_popup_open(popup_id));
    let hov =
        crate::ui_motion::animate_bool(ui.ctx(), id.with("hov"), resp.hovered() || open, 0.12);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    {
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::same(8), mix(t.secondary, t.card, hov));
        p.rect_stroke(
            rect,
            CornerRadius::same(8),
            Stroke::new(1.0_f32, mix(t.field_hover_border(), t.border, hov)),
            StrokeKind::Inside,
        );
        let text_rect = Rect::from_min_max(
            pos2(rect.left() + 10.0, rect.top()),
            pos2(rect.right() - 26.0, rect.bottom()),
        );
        text_in(
            p,
            text_rect,
            Align2::LEFT_CENTER,
            current,
            font.clone(),
            t.foreground,
        );
        paint_onyx_icon(
            p,
            pos2(rect.right() - 13.0, rect.center().y),
            12.0,
            OnyxIcon::ChevronDown,
            t.muted_foreground,
            2.0,
            0.0,
            false,
        );
    }
    if resp.clicked() {
        ui.memory_mut(|m| m.toggle_popup(popup_id));
    }

    let mut picked = None;
    if ui.memory(|m| m.is_popup_open(popup_id)) {
        let list_w = rect.width().max(160.0);
        let area = egui::Area::new(popup_id)
            .order(Order::Foreground)
            .fixed_pos(rect.left_bottom() + vec2(0.0, 4.0))
            .show(ui.ctx(), |ui| {
                apply_onyx_style(ui.style_mut(), t);
                Frame::NONE
                    .fill(t.card)
                    .stroke(Stroke::new(1.0_f32, t.border))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::same(4))
                    .shadow(popup_shadow())
                    .show(ui, |ui| {
                        ui.set_min_width(list_w - 8.0);
                        ui.spacing_mut().item_spacing = vec2(0.0, 1.0);
                        ScrollArea::vertical()
                            .id_salt(id.with("scroll"))
                            .max_height(280.0)
                            .show(ui, |ui| {
                                for (value, label) in options {
                                    let row_w = (list_w - 8.0).max(ui.available_width());
                                    let (r, row) =
                                        ui.allocate_exact_size(vec2(row_w, 28.0), Sense::click());
                                    let sel = value == selected_value;
                                    if row.hovered() {
                                        ui.painter().rect_filled(
                                            r,
                                            CornerRadius::same(6),
                                            t.secondary,
                                        );
                                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                    }
                                    let text_rect = Rect::from_min_max(
                                        pos2(r.left() + 8.0, r.top()),
                                        pos2(r.right() - 24.0, r.bottom()),
                                    );
                                    text_in(
                                        ui.painter(),
                                        text_rect,
                                        Align2::LEFT_CENTER,
                                        label,
                                        sans(12.5),
                                        if sel {
                                            t.foreground
                                        } else {
                                            t.secondary_foreground
                                        },
                                    );
                                    if sel {
                                        paint_onyx_icon(
                                            ui.painter(),
                                            pos2(r.right() - 12.0, r.center().y),
                                            12.0,
                                            OnyxIcon::Check,
                                            t.primary,
                                            2.2,
                                            0.0,
                                            false,
                                        );
                                    }
                                    if row.clicked() {
                                        picked = Some(value.clone());
                                    }
                                }
                            });
                    });
            });
        let escape = ui.input(|i| i.key_pressed(Key::Escape));
        if picked.is_some()
            || escape
            || (resp.clicked_elsewhere() && area.response.clicked_elsewhere())
        {
            ui.memory_mut(|m| m.close_popup());
        }
    }
    picked.filter(|v| v != selected_value)
}

/// 搜索框（`.pt-search`）：聚焦时 1px 主色边 + 2px 16% 主色光晕。
pub fn search_box(
    ui: &mut Ui,
    id_salt: impl Hash,
    t: &OnyxTokens,
    text: &mut String,
    hint: &str,
    width: f32,
) -> Response {
    let (rect, _) = ui.allocate_exact_size(vec2(width, 34.0), Sense::hover());
    let id = ui.make_persistent_id(id_salt);
    let focused = ui.memory(|m| m.has_focus(id));
    {
        let p = ui.painter();
        if focused {
            p.rect_filled(rect.expand(2.0), CornerRadius::same(10), t.focus_ring());
        }
        p.rect_filled(rect, CornerRadius::same(8), t.card);
        p.rect_stroke(
            rect,
            CornerRadius::same(8),
            Stroke::new(1.0_f32, if focused { t.primary } else { t.border }),
            StrokeKind::Inside,
        );
        paint_onyx_icon(
            p,
            pos2(rect.left() + 18.0, rect.center().y),
            15.0,
            OnyxIcon::Search,
            t.muted_foreground,
            2.0,
            0.0,
            false,
        );
    }
    let edit_rect = Rect::from_min_max(
        pos2(rect.left() + 32.0, rect.top() + 1.0),
        pos2(rect.right() - 8.0, rect.bottom() - 1.0),
    );
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(edit_rect));
    apply_onyx_style(child.style_mut(), t);
    let out = egui::TextEdit::singleline(text)
        .id(id)
        .frame(false)
        .hint_text(egui::RichText::new(hint).color(t.muted_foreground))
        .font(sans(13.0))
        .text_color(t.foreground)
        .desired_width(edit_rect.width())
        .vertical_align(egui::Align::Center)
        .min_size(vec2(edit_rect.width(), edit_rect.height()))
        .show(&mut child);
    out.response
}

/// 数字输入格（价格编辑）：等宽字体、右对齐，`invalid` 时红框。
pub fn number_field(
    ui: &mut Ui,
    id: Id,
    t: &OnyxTokens,
    text: &mut String,
    width: f32,
    invalid: bool,
    hint: &str,
) -> Response {
    let (rect, _) = ui.allocate_exact_size(vec2(width, 26.0), Sense::hover());
    let focused = ui.memory(|m| m.has_focus(id));
    {
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::same(6), t.background);
        let border = if invalid {
            t.error
        } else if focused {
            t.primary
        } else {
            t.border
        };
        p.rect_stroke(
            rect,
            CornerRadius::same(6),
            Stroke::new(1.0_f32, border),
            StrokeKind::Inside,
        );
    }
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(vec2(6.0, 1.0))));
    apply_onyx_style(child.style_mut(), t);
    egui::TextEdit::singleline(text)
        .id(id)
        .frame(false)
        .hint_text(egui::RichText::new(hint).color(opacity(t.muted_foreground, 0.7)))
        .font(mono(12.0))
        .text_color(t.foreground)
        .horizontal_align(egui::Align::Max)
        .vertical_align(egui::Align::Center)
        .desired_width(rect.width() - 12.0)
        .min_size(vec2(rect.width() - 12.0, rect.height() - 2.0))
        .show(&mut child)
        .response
}

/// 普通文字输入格（价格编辑里的模型名、分组、思考深度）。
pub fn text_field(
    ui: &mut Ui,
    id: Id,
    t: &OnyxTokens,
    text: &mut String,
    width: f32,
    invalid: bool,
    hint: &str,
) -> Response {
    let (rect, _) = ui.allocate_exact_size(vec2(width, 26.0), Sense::hover());
    let focused = ui.memory(|m| m.has_focus(id));
    {
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::same(6), t.background);
        let border = if invalid {
            t.error
        } else if focused {
            t.primary
        } else {
            t.border
        };
        p.rect_stroke(
            rect,
            CornerRadius::same(6),
            Stroke::new(1.0_f32, border),
            StrokeKind::Inside,
        );
    }
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(vec2(6.0, 1.0))));
    apply_onyx_style(child.style_mut(), t);
    egui::TextEdit::singleline(text)
        .id(id)
        .frame(false)
        .hint_text(egui::RichText::new(hint).color(opacity(t.muted_foreground, 0.7)))
        .font(sans(12.5))
        .text_color(t.foreground)
        .vertical_align(egui::Align::Center)
        .desired_width(rect.width() - 12.0)
        .min_size(vec2(rect.width() - 12.0, rect.height() - 2.0))
        .show(&mut child)
        .response
}

/// 空态 / 错误态卡片：标题 + 说明 + 可选操作按钮，返回按钮是否被点击。
pub fn empty_state(
    ui: &mut Ui,
    t: &OnyxTokens,
    icon: OnyxIcon,
    title: &str,
    detail: &str,
    action: Option<&str>,
) -> bool {
    let mut clicked = false;
    card_frame(t)
        .inner_margin(Margin::symmetric(18, 22))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical_centered(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::hover());
                ui.painter()
                    .rect_filled(r, CornerRadius::same(10), t.icon_box());
                paint_onyx_icon(
                    ui.painter(),
                    r.center(),
                    18.0,
                    icon,
                    t.primary,
                    1.9,
                    0.0,
                    false,
                );
                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new(title)
                        .font(sans(13.5))
                        .color(t.foreground),
                );
                if !detail.is_empty() {
                    ui.add_space(2.0);
                    ui.label(
                        egui::RichText::new(detail)
                            .font(sans(12.0))
                            .color(t.muted_foreground),
                    );
                }
                if let Some(label) = action {
                    ui.add_space(10.0);
                    if secondary_button(ui, t, label, true).clicked() {
                        clicked = true;
                    }
                }
            });
        });
    clicked
}

/// 一行弱化提示（例如「暂无数据」）。
pub fn muted_line(ui: &mut Ui, t: &OnyxTokens, text: &str) {
    ui.label(
        egui::RichText::new(text)
            .font(sans(12.0))
            .color(t.muted_foreground),
    );
}
