#[allow(unused_imports)]
use crate::*;
pub(crate) const TOPBAR_MIN_GAP: f32 = 10.0;
pub(crate) const THEME_CAPSULE_MAX_TEXT_W: f32 = 76.0;

/// 顶栏 4 档响应式密度（实测驱动，按 Wide → Medium → Compact → UltraCompact 自动降级）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TopBarDensity {
    Wide,
    Medium,
    Compact,
    UltraCompact,
}

impl TopBarDensity {
    pub(crate) const ALL: [TopBarDensity; 4] = [
        TopBarDensity::Wide,
        TopBarDensity::Medium,
        TopBarDensity::Compact,
        TopBarDensity::UltraCompact,
    ];

    #[inline]
    pub(crate) fn nav_compact(self) -> bool {
        matches!(self, TopBarDensity::Compact | TopBarDensity::UltraCompact)
    }

    #[inline]
    pub(crate) fn is_ultra_compact(self) -> bool {
        self == TopBarDensity::UltraCompact
    }

    #[inline]
    pub(crate) fn astral_right_spacing(self) -> f32 {
        if self.is_ultra_compact() {
            3.5
        } else {
            4.5
        }
    }
}

/// 顶栏三区（左品牌 / 中导航或灵动岛 / 右工具栏）纯几何隔离槽位。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct TopBarSlots {
    pub(crate) left: Rect,
    pub(crate) center: Rect,
    pub(crate) right: Rect,
}

/// 密度选择结果（含实测三区宽与最终分配槽位）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct TopBarDensityChoice {
    pub(crate) density: TopBarDensity,
    pub(crate) left_w: f32,
    pub(crate) center_w: f32,
    pub(crate) right_w: f32,
    pub(crate) slots: TopBarSlots,
}

/// 纯几何三区槽位分配：
/// - `right` 严格右对齐；`left` 严格左对齐；
/// - `center` 在 `[left.right() + gap, right.left() - gap]` 安全通道内尝试相对 `bar` 视觉居中并 clamp；
/// - 保证零负宽、零溢出、`left.right() <= center.left()` 且（当 `bar` 足够容纳 `right + gap` 时）`center.right() + min_gap <= right.left()`。
pub(crate) fn compute_topbar_slots(
    bar: Rect,
    left_w: f32,
    center_w: f32,
    right_w: f32,
    min_gap: f32,
) -> TopBarSlots {
    let gap = min_gap.max(0.0);
    let total_w = bar.width().max(0.0);
    let top = bar.top();
    let bottom = bar.bottom();

    let right_w_clamped = right_w.max(0.0).min(total_w);
    let right_left = (bar.right() - right_w_clamped).max(bar.left());
    let right = Rect::from_min_max(pos2(right_left, top), pos2(bar.right(), bottom));

    let center_max_right = (right.left() - gap).max(bar.left());

    let left_w_req = left_w.max(0.0);
    let left_w_clamped = if left_w_req <= 0.0 {
        0.0
    } else {
        left_w_req.min((center_max_right - bar.left()).max(0.0))
    };
    let left_right = bar.left() + left_w_clamped;
    let left = Rect::from_min_max(pos2(bar.left(), top), pos2(left_right, bottom));

    let left_gap = if left_w_clamped > 0.0 { gap } else { 0.0 };
    let chan_left = (left.right() + left_gap).min(center_max_right);
    let chan_right = center_max_right;
    let chan_w = (chan_right - chan_left).max(0.0);

    let center_w_clamped = center_w.max(0.0).min(chan_w);
    let ideal_center_left = bar.center().x - center_w_clamped * 0.5;
    let max_center_left = (chan_right - center_w_clamped).max(chan_left);
    let center_left = ideal_center_left.clamp(chan_left, max_center_left);
    let center_right = (center_left + center_w_clamped).min(chan_right);
    let center = Rect::from_min_max(pos2(center_left, top), pos2(center_right, bottom));

    TopBarSlots {
        left,
        center,
        right,
    }
}

/// 逐档实测 `[Wide, Medium, Compact, UltraCompact]`，选出首个完全放得下的最舒展档位；
/// 若窗口极窄连 `UltraCompact` 也超出，则稳定回落至 `UltraCompact`（仍受 `compute_topbar_slots` 几何零穿透保护）。
pub(crate) fn select_topbar_density(
    bar: Rect,
    min_gap: f32,
    mut measure: impl FnMut(TopBarDensity) -> (f32, f32, f32),
) -> TopBarDensityChoice {
    let gap = min_gap.max(0.0);
    let mut fallback: Option<TopBarDensityChoice> = None;
    for density in TopBarDensity::ALL {
        let (left_w, center_w, right_w) = measure(density);
        let gap_count = if left_w > 0.0 { 2.0 } else { 1.0 };
        let needed = left_w + center_w + right_w + gap_count * gap;
        let slots = compute_topbar_slots(bar, left_w, center_w, right_w, gap);
        let choice = TopBarDensityChoice {
            density,
            left_w,
            center_w,
            right_w,
            slots,
        };
        if needed <= bar.width() + 0.5 {
            return choice;
        }
        fallback = Some(choice);
    }
    fallback.expect("TopBarDensity::ALL is non-empty")
}

pub(crate) struct AstralTopBarLabels {
    pub(crate) core_text: String,
    pub(crate) ion_label: &'static str,
    pub(crate) settings_label: &'static str,
}

pub(crate) fn build_astral_topbar_labels(
    density: TopBarDensity,
    online: bool,
    port: u16,
    last_latency_ms: Option<u64>,
    ion_mode: ion::IonWindowMode,
) -> AstralTopBarLabels {
    let nav_compact = density.nav_compact();
    let core_text = if online {
        match last_latency_ms {
            Some(ms) if !nav_compact => format!("{port} · {ms}MS"),
            Some(ms) => format!("{ms}ms"),
            None if !nav_compact => "ONLINE".to_string(),
            None => "在线".to_string(),
        }
    } else if !nav_compact {
        "OFFLINE".to_string()
    } else {
        "离线".to_string()
    };
    let ion_label = if density.is_ultra_compact() {
        ""
    } else {
        ion_mode.label()
    };
    let settings_label = match density {
        TopBarDensity::Wide | TopBarDensity::Medium => "设置",
        TopBarDensity::Compact | TopBarDensity::UltraCompact => "",
    };
    AstralTopBarLabels {
        core_text,
        ion_label,
        settings_label,
    }
}

pub(crate) fn measure_role_avatar_entry_width(ui: &Ui, role_name: &str, ultra_compact: bool) -> f32 {
    if ultra_compact || role_name.trim().is_empty() {
        return 30.0_f32;
    }
    let g = ui.painter().layout_no_wrap(
        role_name.to_string(),
        FontId::new(theme::scaled_px(12.5), theme::font_family_bold()),
        Color32::WHITE,
    );
    (3.0 + 24.0 + 6.0 + g.size().x + 10.0).ceil().min(138.0)
}

#[allow(dead_code)]
pub(crate) fn measure_version_chip_width(ui: &Ui, version: &str) -> f32 {
    let txt = format!("v{version}");
    let galley = ui.painter().layout_no_wrap(
        txt,
        FontId::proportional(theme::scaled_px(11.0)),
        Color32::WHITE,
    );
    (galley.size().x + 12.0).ceil()
}

pub(crate) fn measure_astral_micro_icon_btn_width(ui: &Ui, label: &str) -> f32 {
    if label.is_empty() {
        return 28.0_f32;
    }
    let galley = ui.painter().layout_no_wrap(
        label.to_string(),
        FontId::proportional(11.0),
        Color32::WHITE,
    );
    (8.0 + 13.0 + 5.0 + galley.size().x + 9.0).ceil()
}

// Reserve enough space to keep navigation targets still between latency polls.
pub(crate) fn island_core_width(ui: &Ui, theme: ThemeId, compact: bool, actual: f32) -> f32 {
    let width = if theme == ThemeId::IonTide {
        let sample = if compact { "8888ms" } else { "88888 · 8888MS" };
        actual.max(
            ui.painter()
                .layout_no_wrap(sample.into(), FontId::monospace(11.), Color32::WHITE)
                .size()
                .x,
        )
    } else {
        actual
    };
    (24. + width).ceil()
}

/// 实测方案 B 极简 3 域灵动岛顶栏三区真实宽度 `(left_avatar_w, island_center_w, right_4_anchors_w)`。
#[allow(clippy::too_many_arguments)]
pub(crate) fn measure_astral_topbar_zones(
    ui: &Ui,
    density: TopBarDensity,
    cur_theme: ThemeId,
    role_name: &str,
    active_domain: Option<PrimaryNavDomain>,
    online: bool,
    port: u16,
    last_latency_ms: Option<u64>,
    has_core_mismatch: bool,
    ion_mode: ion::IonWindowMode,
    _settings_active: bool,
) -> (f32, f32, f32) {
    let nav_compact = density.nav_compact();
    let ultra_compact = density.is_ultra_compact();
    let labels = build_astral_topbar_labels(density, online, port, last_latency_ms, ion_mode);

    let left_w = measure_role_avatar_entry_width(ui, role_name, ultra_compact);

    let pad_x = if nav_compact { 8.0_f32 } else { 12.0_f32 };
    let gap = if nav_compact { 4.0_f32 } else { 6.0_f32 };
    let mut item_count = 0usize;
    let mut inner_w = 0.0_f32;

    // 3 大直觉主域：工作台 / 记忆 / 工具
    for domain in PrimaryNavDomain::ALL {
        inner_w += measure_nav_pill_in_tray_width(
            ui,
            domain.label_zh(),
            active_domain == Some(domain),
            nav_compact,
        );
        item_count += 1;
    }

    // 右侧分隔线
    inner_w += 1.0;
    item_count += 1;

    // 岛内 Core 延迟呼吸点
    let core_g =
        ui.painter()
            .layout_no_wrap(labels.core_text, FontId::monospace(11.0), Color32::WHITE);
    inner_w += island_core_width(ui, cur_theme, nav_compact, core_g.size().x);
    item_count += 1;

    // G-059：版本不一致微角标
    if has_core_mismatch {
        inner_w += 54.0;
        item_count += 1;
    }

    let center_w =
        (pad_x * 2.0 + inner_w + gap * item_count.saturating_sub(1) as f32 + 4.0).ceil();

    // 右侧 4 锚：··· / 设置 / 主题胶囊 / ION 三态胶囊
    let right_gap = density.astral_right_spacing();
    let right_items = [
        measure_action_pill_width(ui, false, "···", false),
        measure_astral_micro_icon_btn_width(ui, labels.settings_label),
        measure_theme_capsule_width(ui, cur_theme, ultra_compact),
        measure_astral_micro_icon_btn_width(ui, labels.ion_label),
    ];

    let right_w = (right_items.iter().sum::<f32>()
        + right_gap * right_items.len().saturating_sub(1) as f32
        + 2.0)
        .ceil();

    (left_w, center_w, right_w)
}

pub(crate) fn paint_thin_vertical_sep(ui: &mut Ui, height: f32, color: Color32) {
    let (r, _) = ui.allocate_exact_size(vec2(1.0, height), Sense::hover());
    ui.painter().line_segment(
        [r.center_top(), r.center_bottom()],
        Stroke::new(1.0_f32, color),
    );
}

pub(crate) fn layout_theme_capsule_galley(
    ui: &Ui,
    label: &str,
    color: Color32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::single_section(
        label.to_string(),
        egui::TextFormat {
            font_id: FontId::proportional(theme::scaled_px(11.5)),
            color,
            ..Default::default()
        },
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(THEME_CAPSULE_MAX_TEXT_W);
    ui.painter().layout_job(job)
}

/// 精确测量顶栏右侧「当前主题胶囊」真实宽度（与 `render_theme_capsule_btn` 同源，受 `max_text_w = 76.0` 上限硬保护）。
pub(crate) fn measure_theme_capsule_width(ui: &Ui, cur_theme: ThemeId, ultra_compact: bool) -> f32 {
    if ultra_compact {
        return 28.0_f32;
    }
    let label = cur_theme.short_label_zh();
    if label.is_empty() {
        return 28.0_f32;
    }
    let g = layout_theme_capsule_galley(ui, label, Color32::WHITE);
    let text_w = g.size().x.min(THEME_CAPSULE_MAX_TEXT_W);
    (10.0_f32 + 8.0 + 6.0 + text_w + 10.0).ceil()
}

/// 顶栏右侧精致「当前主题胶囊」：显示主题主色圆点 + 主题短名（左键开主题中心，右键快切肤）。
/// 强制施加 `max_text_w = 76.0` 截断上限（`ultra_compact` 下收为纯色点圆钮），绝不被长主题名撑破。
pub(crate) fn render_theme_capsule_btn(
    ui: &mut Ui,
    cur_theme: ThemeId,
    active: bool,
    ultra_compact: bool,
    astral_mode: bool,
) -> egui::Response {
    let tp = active_palette();
    let theme_pal = cur_theme.palette();
    let dot_col = theme_pal.accent_highlight;
    let label = if ultra_compact {
        ""
    } else {
        cur_theme.short_label_zh()
    };
    let galley = if !label.is_empty() {
        Some(layout_theme_capsule_galley(ui, label, tp.text_primary))
    } else {
        None
    };
    let w = if let Some(ref g) = galley {
        let text_w = g.size().x.min(THEME_CAPSULE_MAX_TEXT_W);
        (10.0 + 8.0 + 6.0 + text_w + 10.0).ceil()
    } else {
        28.0_f32
    };
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 26.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let radius = if astral_mode {
            13
        } else if tp.use_chamfer {
            4
        } else if tp.is_light {
            8
        } else {
            13
        };
        let fill = if active {
            palette::mix_color(
                tp.bg_elevated,
                tp.accent_primary,
                0.24,
                if astral_mode { 196 } else { 236 },
            )
        } else if resp.hovered() {
            palette::mix_color(
                tp.bg_elevated,
                dot_col,
                0.16,
                if astral_mode { 166 } else { 224 },
            )
        } else if astral_mode {
            palette::with_alpha(tp.bg_glass, 98)
        } else {
            palette::with_alpha(tp.bg_elevated, if tp.is_light { 224 } else { 192 })
        };
        let bd = if active {
            palette::with_alpha(tp.accent_primary, 215)
        } else if resp.hovered() {
            palette::with_alpha(dot_col, 190)
        } else {
            palette::with_alpha(tp.border_glass, if astral_mode { 104 } else { 155 })
        };
        p.rect_filled(rect, CornerRadius::same(radius), fill);
        p.rect_stroke(
            rect,
            CornerRadius::same(radius),
            Stroke::new(0.9_f32, bd),
            StrokeKind::Inside,
        );

        let dot_center = if galley.is_some() {
            pos2(rect.left() + 13.0, rect.center().y)
        } else {
            rect.center()
        };
        p.circle_filled(dot_center, 6.0, palette::with_alpha(dot_col, 56));
        p.circle_filled(dot_center, 3.8, dot_col);
        p.circle_stroke(
            dot_center,
            4.2,
            Stroke::new(0.8_f32, palette::with_alpha(tp.text_primary, 96)),
        );

        if let Some(g) = galley {
            let text_clip = Rect::from_min_max(
                pos2(rect.left() + 22.0, rect.top()),
                pos2((rect.right() - 6.0).max(rect.left() + 22.0), rect.bottom()),
            );
            p.with_clip_rect(text_clip).galley(
                pos2(rect.left() + 23.0, rect.center().y - g.size().y * 0.5),
                g,
                if active || resp.hovered() {
                    tp.text_primary
                } else {
                    tp.text_secondary
                },
            );
        }
    }
    resp
}

/// 02 星穹液璃右侧轻量半透微钮（融入星夜背景，悬停微亮）。
pub(crate) fn render_astral_micro_icon_btn(
    ui: &mut Ui,
    icon: IconKind,
    label: &str,
    accent: Color32,
    active: bool,
    elapsed: f32,
) -> egui::Response {
    let tp = active_palette();
    let has_lbl = !label.is_empty();
    let galley = if has_lbl {
        Some(ui.painter().layout_no_wrap(
            label.to_string(),
            FontId::proportional(11.0),
            tp.text_primary,
        ))
    } else {
        None
    };
    let w = if let Some(ref g) = galley {
        (8.0 + 13.0 + 5.0 + g.size().x + 9.0).ceil()
    } else {
        28.0_f32
    };
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 26.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let fill = if active {
            palette::mix_color(tp.bg_glass_strong, accent, 0.24, 178)
        } else if resp.hovered() {
            palette::mix_color(tp.bg_glass_strong, accent, 0.14, 152)
        } else {
            palette::with_alpha(tp.bg_glass, 92)
        };
        let bd = if active || resp.hovered() {
            palette::with_alpha(accent, 185)
        } else {
            palette::with_alpha(tp.border_glass, 92)
        };
        p.rect_filled(rect, CornerRadius::same(13), fill);
        p.rect_stroke(
            rect,
            CornerRadius::same(13),
            Stroke::new(0.85_f32, bd),
            StrokeKind::Inside,
        );
        let ic_col = if active || resp.hovered() {
            accent
        } else {
            tp.text_secondary
        };
        if let Some(g) = galley {
            paint_icon(
                p,
                pos2(rect.left() + 14.5, rect.center().y),
                12.5,
                icon,
                ic_col,
                elapsed,
            );
            p.galley(
                pos2(rect.left() + 25.0, rect.center().y - g.size().y * 0.5),
                g,
                if active || resp.hovered() {
                    tp.text_primary
                } else {
                    tp.text_secondary
                },
            );
        } else {
            paint_icon(p, rect.center(), 13.0, icon, ic_col, elapsed);
        }
    }
    resp
}

/// 01 玄曜棱镜底栏右下原图同款：斜线分段式负载指示条（`LOAD` + 16 段 45° 斜杠，末段点亮信号橙）。
pub(crate) fn render_obsidian_slanted_load_meter(ui: &mut Ui, ratio: f32, tp: &theme::ThemePalette) {
    let segs = 16usize;
    let active_segs = ((ratio.clamp(0.05, 1.0) * segs as f32).round() as usize).clamp(1, segs);
    let seg_w = 4.2_f32;
    let seg_gap = 2.6_f32;
    let skew = 3.2_f32;
    let meter_w = segs as f32 * (seg_w + seg_gap) + skew + 4.0;
    let (mr, _) = ui.allocate_exact_size(vec2(meter_w, 16.0), Sense::hover());
    let p = ui.painter();
    let y_top = mr.top() + 3.0;
    let y_bot = mr.bottom() - 3.0;
    let orange = tp.accent_warm;
    for i in 0..segs {
        let x0 = mr.left() + i as f32 * (seg_w + seg_gap);
        let pts = vec![
            pos2(x0 + skew, y_top),
            pos2(x0 + skew + seg_w, y_top),
            pos2(x0 + seg_w, y_bot),
            pos2(x0, y_bot),
        ];
        let col = if i < active_segs {
            if i + 3 >= active_segs {
                orange
            } else {
                palette::mix_color(tp.text_muted, tp.accent_primary, 0.35, 175)
            }
        } else {
            palette::with_alpha(tp.hairline, 88)
        };
        p.add(Shape::convex_polygon(pts, col, Stroke::NONE));
    }
    ui.label(
        RichText::new("LOAD")
            .font(FontId::monospace(11.0))
            .color(tp.text_muted),
    );
}

/// L2 双光轨内核诊断弹窗标题左侧：双平行四边形绯红斜杠徽标。
pub(crate) fn paint_dual_slash_badge(painter: &egui::Painter, rect: Rect, color: Color32) {
    let h = rect.height();
    let skew = h * 0.32;
    for i in 0..2 {
        let x = rect.left() + i as f32 * 9.5;
        let w = 5.4_f32;
        let pts = vec![
            pos2(x + skew, rect.top() + 1.0),
            pos2(x + skew + w, rect.top() + 1.0),
            pos2(x + w, rect.bottom() - 1.0),
            pos2(x, rect.bottom() - 1.0),
        ];
        painter.add(Shape::convex_polygon(pts, color, Stroke::NONE));
    }
}

/// 01 玄曜内核弹窗次行右侧 3 道微斜战术刻度纹。
pub(crate) fn paint_obsidian_tactical_ticks(painter: &egui::Painter, rect: Rect, color: Color32) {
    for i in 0..3 {
        let x = rect.left() + i as f32 * 8.0;
        let pts = vec![
            pos2(x + 4.0, rect.top() + 3.0),
            pos2(x + 8.0, rect.top() + 3.0),
            pos2(x + 4.0, rect.bottom() - 3.0),
            pos2(x, rect.bottom() - 3.0),
        ];
        painter.add(Shape::convex_polygon(pts, color, Stroke::NONE));
    }
}

/// 内核诊断弹窗底部主题变形操作按钮（在 01 玄曜下呈 45° 斜切战术按键，重启 Core 为绯红实心高亮）。
pub(crate) fn render_kernel_modal_action_btn(
    ui: &mut Ui,
    label: &str,
    icon: Option<IconKind>,
    size: Vec2,
    role: ControlRole,
    accent: Color32,
    elapsed: f32,
) -> egui::Response {
    let tp = active_palette();
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let is_danger = role == ControlRole::DangerCta;
        let is_primary = role == ControlRole::PrimaryCta;
        if is_danger && tp.id == ThemeId::ObsidianPrism && !tp.is_light {
            // 01 玄曜压轴斜切实心高亮重启键（全面走 tp.seal_red 与 theme::contrast_on，零硬编码）
            let cut = 8.0_f32;
            let fill = if resp.hovered() {
                tp.seal_red
            } else {
                palette::shift_rgb(tp.seal_red, -22, -16, -12, 255)
            };
            let mut st = soul_gfx::SdfSurfaceStyle::from_theme(
                &tp,
                None,
                Some(fill),
                Some(accent),
                None,
                true,
                None,
            );
            st.shape = soul_gfx::ClipShape::Chamfer45 {
                corners: [cut, 2.0, cut, 2.0],
            };
            st.border_color = palette::shift_rgb(tp.seal_red, 28, 36, 42, 255);
            st.border_width = 1.1;
            st.dual_rail_glow = if resp.hovered() { 0.45 } else { 0.25 };
            st.shadow_blur = 0.0;
            st.shadow_color = Color32::TRANSPARENT;
            st.refraction_strength = 0.0;
            st.blur_layer = soul_gfx::BlurSourceLayer::None;
            soul_gfx::paint_sdf_surface(p, rect, &st);
        } else {
            paint_themed_control_surface(
                p,
                rect,
                &tp,
                role,
                accent,
                is_primary || is_danger,
                resp.hovered(),
                None,
            );
        }

        let txt_col = if is_danger && tp.id == ThemeId::ObsidianPrism && !tp.is_light {
            let fill = if resp.hovered() {
                tp.seal_red
            } else {
                palette::shift_rgb(tp.seal_red, -22, -16, -12, 255)
            };
            theme::contrast_on(fill)
        } else if (is_primary || is_danger) && tp.is_light {
            accent
        } else if is_primary || is_danger || resp.hovered() {
            tp.text_primary
        } else {
            tp.text_secondary
        };
        let font = if is_primary || is_danger {
            FontId::new(12.5, theme::bold_family_for(ui.ctx()))
        } else {
            FontId::proportional(12.5)
        };
        let galley = p.layout_no_wrap(label.to_string(), font, txt_col);
        let ic_w = if icon.is_some() { 14.0 } else { 0.0 };
        let gap = if icon.is_some() { 6.0 } else { 0.0 };
        let content_w = ic_w + gap + galley.size().x;
        let mut cx = rect.center().x - content_w * 0.5;
        if let Some(kind) = icon {
            paint_icon(
                p,
                pos2(cx + 6.5, rect.center().y),
                13.0,
                kind,
                txt_col,
                elapsed,
            );
            cx += ic_w + gap;
        }
        p.galley(
            pos2(cx, rect.center().y - galley.size().y * 0.5),
            galley,
            txt_col,
        );
    }
    resp
}
