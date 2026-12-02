use crate::config::discover_cjk_font_paths;
use egui::{Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Frame, Margin, Stroke, Style, Visuals};
use std::fs;
use std::sync::Arc;

/// 墨曜极光深色原生视觉色板（精确对齐 AgentSoul v4 设计规范）
pub mod palette {
    use egui::Color32;

    pub const BG_VOID: Color32 = Color32::from_rgb(0x08, 0x0B, 0x12);       // #080B12
    pub const BG_CARD: Color32 = Color32::from_rgb(0x0F, 0x14, 0x20);       // #0F1420
    pub const BG_ELEVATED: Color32 = Color32::from_rgb(0x14, 0x1B, 0x2C);   // #141B2C
    pub const BG_INPUT: Color32 = Color32::from_rgb(0x0A, 0x0F, 0x1B);      // #0A0F1B
    pub const BORDER_GLASS: Color32 = Color32::from_rgb(0x1E, 0x29, 0x3B);  // #1E293B

    pub const NEON_CYAN: Color32 = Color32::from_rgb(0x3D, 0xD9, 0xB3);     // #3DD9B3
    pub const ICE_BLUE: Color32 = Color32::from_rgb(0x76, 0xA9, 0xFA);      // #76A9FA
    pub const VIOLET: Color32 = Color32::from_rgb(0xA7, 0x8B, 0xFA);        // #A78BFA
    pub const AMBER: Color32 = Color32::from_rgb(0xF5, 0xB8, 0x41);         // #F5B841
    pub const SOFT_RED: Color32 = Color32::from_rgb(0xF8, 0x71, 0x71);      // #F87171

    pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(0xEE, 0xF3, 0xFF);  // #EEF3FF
    pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(0xA6, 0xB4, 0xD0);// #A6B4D0
    pub const TEXT_MUTED: Color32 = Color32::from_rgb(0x6C, 0x7C, 0x9D);    // #6C7C9D
}

#[derive(Debug, Clone)]
pub struct FontLoadReport {
    pub loaded: bool,
    pub font_name: Option<String>,
    pub bytes: usize,
    pub candidates_found: usize,
}

/// 构建墨曜极光深色 `egui::Visuals`（可用于 GUI 渲染与无头自检）。
pub fn build_dark_visuals() -> Visuals {
    let mut v = Visuals::dark();
    v.dark_mode = true;
    v.override_text_color = Some(palette::TEXT_PRIMARY);
    v.panel_fill = palette::BG_VOID;
    v.window_fill = palette::BG_CARD;
    v.faint_bg_color = palette::BG_ELEVATED;
    v.extreme_bg_color = palette::BG_INPUT;
    v.code_bg_color = palette::BG_INPUT;
    v.hyperlink_color = palette::ICE_BLUE;
    v.warn_fg_color = palette::AMBER;
    v.error_fg_color = palette::SOFT_RED;
    v.selection.bg_fill = Color32::from_rgba_unmultiplied(0x76, 0xA9, 0xFA, 0x44);
    v.selection.stroke = Stroke::new(1.0_f32, palette::ICE_BLUE);

    v.window_corner_radius = CornerRadius::same(14);
    v.window_stroke = Stroke::new(1.0_f32, palette::BORDER_GLASS);

    v.widgets.noninteractive.bg_fill = palette::BG_CARD;
    v.widgets.noninteractive.weak_bg_fill = palette::BG_CARD;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, palette::BORDER_GLASS);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, palette::TEXT_SECONDARY);
    v.widgets.noninteractive.corner_radius = CornerRadius::same(10);

    v.widgets.inactive.bg_fill = palette::BG_ELEVATED;
    v.widgets.inactive.weak_bg_fill = palette::BG_ELEVATED;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, palette::BORDER_GLASS);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, palette::TEXT_PRIMARY);
    v.widgets.inactive.corner_radius = CornerRadius::same(10);

    v.widgets.hovered.bg_fill = Color32::from_rgb(0x1B, 0x26, 0x3E);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(0x1B, 0x26, 0x3E);
    v.widgets.hovered.bg_stroke = Stroke::new(1.2_f32, palette::ICE_BLUE);
    v.widgets.hovered.fg_stroke = Stroke::new(1.2_f32, palette::TEXT_PRIMARY);
    v.widgets.hovered.corner_radius = CornerRadius::same(10);

    v.widgets.active.bg_fill = Color32::from_rgb(0x22, 0x33, 0x54);
    v.widgets.active.weak_bg_fill = Color32::from_rgb(0x22, 0x33, 0x54);
    v.widgets.active.bg_stroke = Stroke::new(1.4_f32, palette::NEON_CYAN);
    v.widgets.active.fg_stroke = Stroke::new(1.4_f32, palette::TEXT_PRIMARY);
    v.widgets.active.corner_radius = CornerRadius::same(10);

    v.widgets.open.bg_fill = palette::BG_ELEVATED;
    v.widgets.open.bg_stroke = Stroke::new(1.2_f32, palette::VIOLET);
    v.widgets.open.fg_stroke = Stroke::new(1.0_f32, palette::TEXT_PRIMARY);
    v.widgets.open.corner_radius = CornerRadius::same(10);

    v
}

pub fn apply_theme(ctx: &egui::Context) {
    let mut style = Style::default();
    style.visuals = build_dark_visuals();
    style.spacing.item_spacing = egui::vec2(10.0, 8.0);
    style.spacing.button_padding = egui::vec2(12.0, 6.0);
    style.spacing.window_margin = Margin::same(12);
    ctx.set_style(style);
}

/// 构造含 Windows 系统 CJK 字体的 `egui::FontDefinitions`（同时覆盖 Proportional 与 Monospace）。
pub fn build_cjk_font_definitions() -> (FontDefinitions, FontLoadReport) {
    let mut fonts = FontDefinitions::default();
    let candidates = discover_cjk_font_paths();

    for path in &candidates {
        if let Ok(bytes) = fs::read(path) {
            if bytes.len() > 16 * 1024 {
                let len = bytes.len();
                let name = path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("system-cjk")
                    .to_string();
                let key = "system_cjk".to_string();
                fonts
                    .font_data
                    .insert(key.clone(), Arc::new(FontData::from_owned(bytes)));

                // Proportional 优先采用系统中文无衬线字体，确保中文与英文均清晰锐利
                fonts
                    .families
                    .entry(FontFamily::Proportional)
                    .or_default()
                    .insert(0, key.clone());
                // Monospace 在拉丁等宽字体后追加中文字体回退，确保代码/日志中的中文无方块
                fonts
                    .families
                    .entry(FontFamily::Monospace)
                    .or_default()
                    .push(key);

                return (
                    fonts,
                    FontLoadReport {
                        loaded: true,
                        font_name: Some(name),
                        bytes: len,
                        candidates_found: candidates.len(),
                    },
                );
            }
        }
    }

    (
        fonts,
        FontLoadReport {
            loaded: false,
            font_name: None,
            bytes: 0,
            candidates_found: candidates.len(),
        },
    )
}

pub fn install_cjk_fonts(ctx: &egui::Context) -> FontLoadReport {
    let (fonts, report) = build_cjk_font_definitions();
    ctx.set_fonts(fonts);
    report
}

/// 墨曜玻璃卡片容器
pub fn glass_card_frame(accent: Option<Color32>) -> Frame {
    let stroke_color = accent
        .map(|c| Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), 110))
        .unwrap_or(palette::BORDER_GLASS);
    Frame::NONE
        .fill(palette::BG_CARD)
        .stroke(Stroke::new(1.0_f32, stroke_color))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(14))
}

/// 渲染语义状态徽章胶囊
pub fn status_pill(ui: &mut egui::Ui, text: &str, color: Color32) {
    let bg = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 30);
    let border = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 110);
    Frame::NONE
        .fill(bg)
        .stroke(Stroke::new(1.0_f32, border))
        .corner_radius(CornerRadius::same(20))
        .inner_margin(Margin::symmetric(9, 3))
        .show(ui, |ui| {
            ui.label(
                egui::RichText::new(text)
                    .size(11.5)
                    .strong()
                    .color(color),
            );
        });
}

/// 渲染发光 KPI 磁贴
pub fn metric_tile(
    ui: &mut egui::Ui,
    title: &str,
    value: &str,
    subtitle: &str,
    accent: Color32,
) {
    glass_card_frame(Some(accent)).show(ui, |ui| {
        ui.set_min_width(180.0);
        ui.vertical(|ui| {
            ui.label(
                egui::RichText::new(title)
                    .size(11.5)
                    .color(palette::TEXT_MUTED),
            );
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(value)
                    .size(21.0)
                    .strong()
                    .color(accent),
            );
            ui.add_space(2.0);
            ui.label(
                egui::RichText::new(subtitle)
                    .size(11.0)
                    .color(palette::TEXT_SECONDARY),
            );
        });
    });
}
