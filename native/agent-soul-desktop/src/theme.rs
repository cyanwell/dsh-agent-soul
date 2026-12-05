use crate::config::discover_cjk_font_paths;
use egui::{
    vec2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Frame, Margin,
    Shadow, Stroke, Style, TextStyle, Visuals,
};
use std::fs;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

/// AgentSoul v4 Final（v2.0.0）四界原生美学主题枚举：
/// - `YanqingObsidian`：墨曜蝶影 · 暗夜极光（冰蓝渐紫、蓝紫晶蝶银链、墨曜书房暖灯）
/// - `DeepSeekWhale`：大肥鱼 · 深海鲸歌（DeepSeek 钴蓝鲸尾、海沫丁达尔光、鎏金贝壳蕾丝）
/// - `MoonlightGlass`：星穹月光 · 液态玻璃（深午夜靛紫虚空、冰蓝蝶紫虹彩玻璃边、银白星穹排版）
/// - `CeladonLight`：月白青釉 · 浅色宣纸琉璃（温润月白宣纸面、宋青瓷翠与靛石板点缀、高对比墨韵排版）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemeId {
    #[default]
    YanqingObsidian,
    DeepSeekWhale,
    MoonlightGlass,
    CeladonLight,
}

#[derive(Debug, Clone, Copy)]
pub struct ThemePalette {
    #[allow(dead_code)]
    pub id: ThemeId,
    pub bg_void: Color32,
    pub bg_deep: Color32,
    pub bg_card: Color32,
    pub bg_elevated: Color32,
    pub bg_input: Color32,
    pub bg_chrome: Color32,
    pub bg_glass: Color32,
    pub bg_glass_strong: Color32,
    pub bg_tray: Color32,
    pub border_glass: Color32,
    pub border_glow: Color32,
    pub accent_primary: Color32,
    pub accent_secondary: Color32,
    pub accent_highlight: Color32,
    pub accent_warm: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
}

static ACTIVE_THEME: AtomicU8 = AtomicU8::new(0);

impl ThemeId {
    pub const ALL: [ThemeId; 4] = [
        ThemeId::YanqingObsidian,
        ThemeId::DeepSeekWhale,
        ThemeId::MoonlightGlass,
        ThemeId::CeladonLight,
    ];

    pub fn is_light(self) -> bool {
        matches!(self, ThemeId::CeladonLight)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            ThemeId::YanqingObsidian => "yanqing-obsidian",
            ThemeId::DeepSeekWhale => "deepseek-whale",
            ThemeId::MoonlightGlass => "moonlight-glass",
            ThemeId::CeladonLight => "celadon-light",
        }
    }

    pub fn from_str_id(raw: &str) -> Self {
        let s = raw.trim().to_ascii_lowercase();
        if s.contains("whale") || s.contains("deepseek") || s.contains("fish") || s.contains("鲸") {
            ThemeId::DeepSeekWhale
        } else if s.contains("moonlight") || s.contains("glass") || s.contains("星穹") || s.contains("月光") {
            ThemeId::MoonlightGlass
        } else if s.contains("celadon") || s.contains("light") || s.contains("青釉") || s.contains("月白") || s.contains("宣纸") {
            ThemeId::CeladonLight
        } else {
            ThemeId::YanqingObsidian
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            ThemeId::YanqingObsidian => "墨曜蝶影 · Obsidian",
            ThemeId::DeepSeekWhale => "大肥鱼 · 深海鲸歌",
            ThemeId::MoonlightGlass => "星穹月光 · 液态玻璃",
            ThemeId::CeladonLight => "月白青釉 · 浅色宣纸",
        }
    }

    pub fn short_label_zh(self) -> &'static str {
        match self {
            ThemeId::YanqingObsidian => "蝶影",
            ThemeId::DeepSeekWhale => "鲸歌",
            ThemeId::MoonlightGlass => "月璃",
            ThemeId::CeladonLight => "青釉",
        }
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            ThemeId::YanqingObsidian => "冰蓝紫发 · 晶蝶银链 · 墨曜天文书房",
            ThemeId::DeepSeekWhale => "钴蓝鲸尾 · 鎏金贝壳 · 深海极光水殿",
            ThemeId::MoonlightGlass => "午夜靛紫 · 冰蓝蝶紫液态玻璃 · 星穹月晕",
            ThemeId::CeladonLight => "温润宣纸 · 宋瓷影青琉璃 · 墨韵高对比",
        }
    }

    pub fn avatar_id(self) -> &'static str {
        match self {
            ThemeId::YanqingObsidian => "yanqing-obsidian",
            ThemeId::DeepSeekWhale => "deepseek-whale",
            ThemeId::MoonlightGlass => "yanqing-obsidian",
            ThemeId::CeladonLight => "yanqing-obsidian",
        }
    }

    pub fn backdrop_filename(self) -> &'static str {
        match self {
            ThemeId::YanqingObsidian => "bg-yanqing-sanctum.jpg",
            ThemeId::DeepSeekWhale => "bg-whale-abyss.jpg",
            ThemeId::MoonlightGlass => "bg-yanqing-sanctum.jpg",
            ThemeId::CeladonLight => "bg-yanqing-sanctum.jpg",
        }
    }

    pub fn next(self) -> Self {
        match self {
            ThemeId::YanqingObsidian => ThemeId::DeepSeekWhale,
            ThemeId::DeepSeekWhale => ThemeId::MoonlightGlass,
            ThemeId::MoonlightGlass => ThemeId::CeladonLight,
            ThemeId::CeladonLight => ThemeId::YanqingObsidian,
        }
    }

    pub fn palette(self) -> ThemePalette {
        match self {
            ThemeId::YanqingObsidian => ThemePalette {
                id: self,
                bg_void: palette::BG_VOID,
                bg_deep: palette::BG_DEEP,
                bg_card: palette::BG_CARD,
                bg_elevated: palette::BG_ELEVATED,
                bg_input: palette::BG_INPUT,
                bg_chrome: palette::BG_CHROME,
                bg_glass: palette::BG_GLASS,
                bg_glass_strong: palette::BG_GLASS_STRONG,
                bg_tray: palette::BG_TRAY,
                border_glass: palette::BORDER_GLASS,
                border_glow: palette::BORDER_GLOW,
                accent_primary: palette::VIOLET,
                accent_secondary: palette::ICE_BLUE,
                accent_highlight: palette::NEON_CYAN,
                accent_warm: palette::AMBER,
                text_primary: palette::TEXT_PRIMARY,
                text_secondary: palette::TEXT_SECONDARY,
                text_muted: palette::TEXT_MUTED,
            },
            ThemeId::DeepSeekWhale => ThemePalette {
                id: self,
                bg_void: Color32::from_rgb(0x05, 0x0E, 0x1E),
                bg_deep: Color32::from_rgb(0x03, 0x09, 0x15),
                bg_card: Color32::from_rgb(0x0B, 0x1A, 0x34),
                bg_elevated: Color32::from_rgb(0x11, 0x25, 0x47),
                bg_input: Color32::from_rgb(0x07, 0x14, 0x29),
                bg_chrome: Color32::from_rgba_premultiplied(7, 18, 37, 238),
                bg_glass: Color32::from_rgba_premultiplied(10, 24, 48, 214),
                bg_glass_strong: Color32::from_rgba_premultiplied(12, 28, 56, 236),
                bg_tray: Color32::from_rgba_premultiplied(6, 15, 32, 230),
                border_glass: Color32::from_rgb(0x1E, 0x3A, 0x63),
                border_glow: Color32::from_rgba_premultiplied(59, 130, 246, 128),
                accent_primary: Color32::from_rgb(0x3B, 0x82, 0xF6),
                accent_secondary: Color32::from_rgb(0x38, 0xBD, 0xF8),
                accent_highlight: Color32::from_rgb(0xEA, 0xB3, 0x64),
                accent_warm: Color32::from_rgb(0xF0, 0xF6, 0xFF),
                text_primary: Color32::from_rgb(0xF0, 0xF6, 0xFF),
                text_secondary: Color32::from_rgb(0xA8, 0xC5, 0xE6),
                text_muted: Color32::from_rgb(0x6D, 0x8F, 0xB8),
            },
            ThemeId::MoonlightGlass => ThemePalette {
                id: self,
                bg_void: Color32::from_rgb(0x0A, 0x09, 0x1D),
                bg_deep: Color32::from_rgb(0x05, 0x04, 0x12),
                bg_card: Color32::from_rgb(0x13, 0x12, 0x2F),
                bg_elevated: Color32::from_rgb(0x1C, 0x1B, 0x42),
                bg_input: Color32::from_rgb(0x0E, 0x0D, 0x26),
                bg_chrome: Color32::from_rgba_premultiplied(13, 12, 34, 236),
                bg_glass: Color32::from_rgba_premultiplied(18, 17, 46, 206),
                bg_glass_strong: Color32::from_rgba_premultiplied(21, 20, 52, 232),
                bg_tray: Color32::from_rgba_premultiplied(10, 9, 28, 226),
                border_glass: Color32::from_rgb(0x33, 0x35, 0x6B),
                border_glow: Color32::from_rgba_premultiplied(147, 197, 253, 148),
                accent_primary: Color32::from_rgb(0x9A, 0x8C, 0xFF),
                accent_secondary: Color32::from_rgb(0x7D, 0xD3, 0xFC),
                accent_highlight: Color32::from_rgb(0xC4, 0xB5, 0xFD),
                accent_warm: Color32::from_rgb(0xF8, 0xFA, 0xFF),
                text_primary: Color32::from_rgb(0xF5, 0xF8, 0xFF),
                text_secondary: Color32::from_rgb(0xBC, 0xC8, 0xEE),
                text_muted: Color32::from_rgb(0x7F, 0x8D, 0xBD),
            },
            ThemeId::CeladonLight => ThemePalette {
                id: self,
                bg_void: Color32::from_rgb(0xF3, 0xF7, 0xF4),
                bg_deep: Color32::from_rgb(0xE1, 0xEB, 0xE6),
                bg_card: Color32::from_rgb(0xFA, 0xFC, 0xFB),
                bg_elevated: Color32::from_rgb(0xEC, 0xF3, 0xF0),
                bg_input: Color32::from_rgb(0xFF, 0xFF, 0xFF),
                bg_chrome: Color32::from_rgba_unmultiplied(245, 249, 247, 244),
                bg_glass: Color32::from_rgba_unmultiplied(250, 253, 251, 232),
                bg_glass_strong: Color32::from_rgba_unmultiplied(253, 254, 253, 246),
                bg_tray: Color32::from_rgba_unmultiplied(228, 238, 234, 238),
                border_glass: Color32::from_rgb(0xBC, 0xD1, 0xC9),
                border_glow: Color32::from_rgba_unmultiplied(31, 122, 110, 126),
                accent_primary: Color32::from_rgb(0x1E, 0x7A, 0x6E),
                accent_secondary: Color32::from_rgb(0x2B, 0x5E, 0x87),
                accent_highlight: Color32::from_rgb(0x0E, 0x74, 0x90),
                accent_warm: Color32::from_rgb(0xB4, 0x53, 0x09),
                text_primary: Color32::from_rgb(0x12, 0x22, 0x26),
                text_secondary: Color32::from_rgb(0x31, 0x49, 0x4E),
                text_muted: Color32::from_rgb(0x55, 0x6D, 0x72),
            },
        }
    }
}

pub fn active_theme() -> ThemeId {
    match ACTIVE_THEME.load(Ordering::Relaxed) {
        1 => ThemeId::DeepSeekWhale,
        2 => ThemeId::MoonlightGlass,
        3 => ThemeId::CeladonLight,
        _ => ThemeId::YanqingObsidian,
    }
}

pub fn active_palette() -> ThemePalette {
    active_theme().palette()
}

pub fn set_active_theme(id: ThemeId) {
    let code = match id {
        ThemeId::YanqingObsidian => 0,
        ThemeId::DeepSeekWhale => 1,
        ThemeId::MoonlightGlass => 2,
        ThemeId::CeladonLight => 3,
    };
    ACTIVE_THEME.store(code, Ordering::Relaxed);
}

/// WCAG 2.1 相对亮度与对比度计算（供浅色宣纸与深色玻璃可读性门禁校验）。
pub fn wcag_relative_luminance(c: Color32) -> f32 {
    let to_lin = |v: u8| -> f32 {
        let s = v as f32 / 255.0;
        if s <= 0.03928 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * to_lin(c.r()) + 0.7152 * to_lin(c.g()) + 0.0722 * to_lin(c.b())
}

pub fn wcag_contrast_ratio(fg: Color32, bg: Color32) -> f32 {
    let l1 = wcag_relative_luminance(fg);
    let l2 = wcag_relative_luminance(bg);
    let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
    (hi + 0.05) / (lo + 0.05)
}

/// 墨曜极光深色原生视觉色板（Obsidian Aurora v2 · 精确对齐 AgentSoul v4 设计规范）
#[allow(dead_code)]
pub mod palette {
    use egui::Color32;

    // ── 核心底色（保留全部既有常量与精确色值，兼容自检与既有面板） ─────────
    pub const BG_VOID: Color32 = Color32::from_rgb(0x08, 0x0B, 0x12);       // #080B12
    pub const BG_CARD: Color32 = Color32::from_rgb(0x0F, 0x14, 0x20);       // #0F1420
    pub const BG_ELEVATED: Color32 = Color32::from_rgb(0x14, 0x1B, 0x2C);   // #141B2C
    pub const BG_INPUT: Color32 = Color32::from_rgb(0x0A, 0x0F, 0x1B);      // #0A0F1B
    pub const BORDER_GLASS: Color32 = Color32::from_rgb(0x1E, 0x29, 0x3B);  // #1E293B

    // ── 极光主色阶 ──────────────────────────────────────────────────────────
    pub const NEON_CYAN: Color32 = Color32::from_rgb(0x3D, 0xD9, 0xB3);     // #3DD9B3
    pub const ICE_BLUE: Color32 = Color32::from_rgb(0x76, 0xA9, 0xFA);      // #76A9FA
    pub const VIOLET: Color32 = Color32::from_rgb(0xA7, 0x8B, 0xFA);        // #A78BFA
    pub const AMBER: Color32 = Color32::from_rgb(0xF5, 0xB8, 0x41);         // #F5B841
    pub const SOFT_RED: Color32 = Color32::from_rgb(0xF8, 0x71, 0x71);      // #F87171

    // ── 排版文字阶 ──────────────────────────────────────────────────────────
    pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(0xEE, 0xF3, 0xFF);  // #EEF3FF
    pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(0xA6, 0xB4, 0xD0);// #A6B4D0
    pub const TEXT_MUTED: Color32 = Color32::from_rgb(0x6C, 0x7C, 0x9D);    // #6C7C9D

    // ── Obsidian Aurora v2 扩展玻璃层次、微光描边与星辉渐变辅色 ─────────────
    pub const BG_DEEP: Color32 = Color32::from_rgb(0x05, 0x07, 0x0D);       // #05070D
    pub const BG_CHROME: Color32 = Color32::from_rgba_premultiplied(10, 15, 25, 238);
    pub const BG_GLASS: Color32 = Color32::from_rgba_premultiplied(12, 17, 30, 212);
    pub const BG_GLASS_STRONG: Color32 = Color32::from_rgba_premultiplied(15, 22, 39, 234);
    pub const BG_GLASS_HOVER: Color32 = Color32::from_rgba_premultiplied(22, 32, 52, 230);
    pub const BG_GLASS_ACTIVE: Color32 = Color32::from_rgba_premultiplied(26, 40, 65, 240);

    pub const BORDER_SUBTLE: Color32 = Color32::from_rgba_premultiplied(23, 26, 29, 40);
    pub const BORDER_GLOW: Color32 = Color32::from_rgba_premultiplied(56, 80, 118, 120);
    pub const BORDER_SHIMMER: Color32 = Color32::from_rgba_premultiplied(51, 54, 58, 58);

    pub const AURORA_TEAL: Color32 = Color32::from_rgb(0x2D, 0xD4, 0xBF);   // #2DD4BF
    pub const AURORA_INDIGO: Color32 = Color32::from_rgb(0x63, 0x66, 0xF1); // #6366F1
    pub const ROSE_GOLD: Color32 = Color32::from_rgb(0xF4, 0xA8, 0xC4);     // #F4A8C4
    pub const STARLIGHT: Color32 = Color32::from_rgb(0xE2, 0xEC, 0xFF);     // #E2ECFF
    pub const SHADOW_DEEP: Color32 = Color32::from_rgba_premultiplied(1, 3, 7, 184);

    // ── Obsidian Aurora v3 凹槽托盘、水晶反光与代码块深空表面 ──────────────
    pub const BG_TRAY: Color32 = Color32::from_rgba_premultiplied(7, 11, 20, 228);
    pub const BORDER_TRAY: Color32 = Color32::from_rgba_premultiplied(36, 52, 78, 128);
    pub const CODE_SURFACE: Color32 = Color32::from_rgb(0x07, 0x0B, 0x15);  // #070B15
    pub const DEEP_OCEAN: Color32 = Color32::from_rgb(0x4E, 0x8F, 0xF5);    // #4E8FF5

    /// 返回修改 Alpha 通道后的颜色（自动还原非预乘 RGB，避免对半透明色二次变暗）。
    #[inline]
    pub fn with_alpha(c: Color32, alpha: u8) -> Color32 {
        let [r, g, b, _] = c.to_srgba_unmultiplied();
        Color32::from_rgba_unmultiplied(r, g, b, alpha)
    }

    /// 按比例 `t` (0.0..=1.0) 在两种 RGB 颜色间线性混色，输出指定透明度。
    #[inline]
    pub fn mix_color(a: Color32, b: Color32, t: f32, alpha: u8) -> Color32 {
        let [ar, ag, ab, _] = a.to_srgba_unmultiplied();
        let [br, bg, bb, _] = b.to_srgba_unmultiplied();
        let k = t.clamp(0.0, 1.0);
        let inv = 1.0 - k;
        let r = (ar as f32 * inv + br as f32 * k).round() as u8;
        let g = (ag as f32 * inv + bg as f32 * k).round() as u8;
        let bl = (ab as f32 * inv + bb as f32 * k).round() as u8;
        Color32::from_rgba_unmultiplied(r, g, bl, alpha)
    }

    /// 对 RGB 通道施加细微偏移（用于黑曜石暗玻璃竖向星辉微渐变，自动钳制 0..=255）。
    #[inline]
    pub fn shift_rgb(c: Color32, dr: i16, dg: i16, db: i16, alpha: u8) -> Color32 {
        let [r, g, b, _] = c.to_srgba_unmultiplied();
        let nr = (r as i16 + dr).clamp(0, 255) as u8;
        let ng = (g as i16 + dg).clamp(0, 255) as u8;
        let nb = (b as i16 + db).clamp(0, 255) as u8;
        Color32::from_rgba_unmultiplied(nr, ng, nb, alpha)
    }
}

#[derive(Debug, Clone)]
pub struct FontLoadReport {
    pub loaded: bool,
    pub font_name: Option<String>,
    pub bytes: usize,
    pub candidates_found: usize,
}

/// 构建墨曜极光 v2 深色 `egui::Visuals`（彻底消灭默认白底/亮灰控件与刺眼纯色块）。
pub fn build_dark_visuals() -> Visuals {
    let mut v = Visuals::dark();
    v.dark_mode = true;
    v.override_text_color = Some(palette::TEXT_PRIMARY);
    v.panel_fill = palette::BG_VOID;
    v.window_fill = palette::BG_CARD;
    v.faint_bg_color = Color32::from_rgb(0x11, 0x18, 0x28);
    v.extreme_bg_color = palette::BG_INPUT;
    v.code_bg_color = palette::BG_INPUT;
    v.hyperlink_color = palette::ICE_BLUE;
    v.warn_fg_color = palette::AMBER;
    v.error_fg_color = palette::SOFT_RED;

    // 选区采用低饱和暗极光半透明，杜绝刺眼纯青/纯蓝死底
    v.selection.bg_fill = Color32::from_rgba_unmultiplied(0x22, 0x43, 0x5E, 0x88);
    v.selection.stroke = Stroke::new(1.0_f32, palette::with_alpha(palette::ICE_BLUE, 0xB8));

    v.window_corner_radius = CornerRadius::same(14);
    v.window_stroke = Stroke::new(1.0_f32, palette::BORDER_GLASS);
    v.menu_corner_radius = CornerRadius::same(10);
    v.window_shadow = Shadow {
        offset: [0, 10],
        blur: 28,
        spread: 0,
        color: Color32::from_rgba_unmultiplied(0x02, 0x04, 0x0A, 0xA8),
    };
    v.popup_shadow = Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: Color32::from_rgba_unmultiplied(0x02, 0x04, 0x0A, 0x9C),
    };
    v.text_cursor.stroke = Stroke::new(1.5_f32, palette::NEON_CYAN);
    v.resize_corner_size = 8.0;
    v.clip_rect_margin = 4.0;
    v.button_frame = true;
    v.collapsing_header_frame = true;

    // 非交互容器控件
    v.widgets.noninteractive.bg_fill = palette::BG_CARD;
    v.widgets.noninteractive.weak_bg_fill = Color32::from_rgb(0x0C, 0x11, 0x1D);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, palette::BORDER_SUBTLE);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, palette::TEXT_SECONDARY);
    v.widgets.noninteractive.corner_radius = CornerRadius::same(10);
    v.widgets.noninteractive.expansion = 0.0;

    // 静息可交互控件（确保 small_button / button / checkbox / combo 均为深空暗玻璃）
    v.widgets.inactive.bg_fill = Color32::from_rgb(0x13, 0x1B, 0x2C);
    v.widgets.inactive.weak_bg_fill = Color32::from_rgb(0x11, 0x18, 0x27);
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, palette::BORDER_GLASS);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, palette::TEXT_PRIMARY);
    v.widgets.inactive.corner_radius = CornerRadius::same(10);
    v.widgets.inactive.expansion = 0.0;

    // 悬停控件（柔和极光蓝提亮描边 + 暗蓝玻璃底）
    v.widgets.hovered.bg_fill = Color32::from_rgb(0x1A, 0x25, 0x3C);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(0x17, 0x21, 0x36);
    v.widgets.hovered.bg_stroke = Stroke::new(1.1_f32, palette::with_alpha(palette::ICE_BLUE, 0xC0));
    v.widgets.hovered.fg_stroke = Stroke::new(1.1_f32, palette::STARLIGHT);
    v.widgets.hovered.corner_radius = CornerRadius::same(10);
    v.widgets.hovered.expansion = 0.4;

    // 按下/激活控件（深邃星海蓝底 + 极光青描边，绝不发白）
    v.widgets.active.bg_fill = Color32::from_rgb(0x1E, 0x2E, 0x4A);
    v.widgets.active.weak_bg_fill = Color32::from_rgb(0x1B, 0x29, 0x42);
    v.widgets.active.bg_stroke = Stroke::new(1.25_f32, palette::NEON_CYAN);
    v.widgets.active.fg_stroke = Stroke::new(1.2_f32, palette::STARLIGHT);
    v.widgets.active.corner_radius = CornerRadius::same(10);
    v.widgets.active.expansion = 0.0;

    // 展开态菜单 / ComboBox（同时覆写 weak_bg_fill 杜绝浅灰发白）
    v.widgets.open.bg_fill = Color32::from_rgb(0x15, 0x1F, 0x34);
    v.widgets.open.weak_bg_fill = Color32::from_rgb(0x13, 0x1C, 0x2F);
    v.widgets.open.bg_stroke = Stroke::new(1.1_f32, palette::with_alpha(palette::VIOLET, 0xC0));
    v.widgets.open.fg_stroke = Stroke::new(1.0_f32, palette::TEXT_PRIMARY);
    v.widgets.open.corner_radius = CornerRadius::same(10);
    v.widgets.open.expansion = 0.0;

    v
}

/// 构建指定主题的 `egui::Visuals`（3 深色玻璃主题严守暗玻璃亮度红线；`CeladonLight` 采用 `Visuals::light()` 与 >= 7:1 墨韵高对比度）。
pub fn build_visuals_for(theme: ThemeId) -> Visuals {
    if theme == ThemeId::YanqingObsidian {
        return build_dark_visuals();
    }
    let tp = theme.palette();

    if theme == ThemeId::CeladonLight {
        let mut v = Visuals::light();
        v.dark_mode = false;
        v.override_text_color = Some(tp.text_primary);
        v.panel_fill = tp.bg_void;
        v.window_fill = tp.bg_card;
        v.faint_bg_color = Color32::from_rgb(0xE8, 0xF1, 0xED);
        v.extreme_bg_color = tp.bg_input;
        v.code_bg_color = Color32::from_rgb(0xEC, 0xF3, 0xF0);
        v.hyperlink_color = tp.accent_secondary;
        v.warn_fg_color = tp.accent_warm;
        v.error_fg_color = Color32::from_rgb(0xB9, 0x1C, 0x1C);

        v.selection.bg_fill = Color32::from_rgba_unmultiplied(0xC6, 0xE6, 0xDF, 0xCC);
        v.selection.stroke = Stroke::new(1.0_f32, palette::with_alpha(tp.accent_primary, 0xC8));

        v.window_corner_radius = CornerRadius::same(14);
        v.window_stroke = Stroke::new(1.0_f32, tp.border_glass);
        v.menu_corner_radius = CornerRadius::same(10);
        v.window_shadow = Shadow {
            offset: [0, 8],
            blur: 24,
            spread: 0,
            color: Color32::from_rgba_unmultiplied(0x16, 0x35, 0x33, 0x24),
        };
        v.popup_shadow = Shadow {
            offset: [0, 5],
            blur: 16,
            spread: 0,
            color: Color32::from_rgba_unmultiplied(0x16, 0x35, 0x33, 0x20),
        };
        v.text_cursor.stroke = Stroke::new(1.5_f32, tp.accent_primary);
        v.resize_corner_size = 8.0;
        v.clip_rect_margin = 4.0;
        v.button_frame = true;
        v.collapsing_header_frame = true;

        v.widgets.noninteractive.bg_fill = tp.bg_card;
        v.widgets.noninteractive.weak_bg_fill = Color32::from_rgb(0xEF, 0xF5, 0xF2);
        v.widgets.noninteractive.bg_stroke =
            Stroke::new(1.0_f32, palette::with_alpha(tp.border_glass, 165));
        v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, tp.text_secondary);
        v.widgets.noninteractive.corner_radius = CornerRadius::same(10);
        v.widgets.noninteractive.expansion = 0.0;

        v.widgets.inactive.bg_fill = Color32::from_rgb(0xE9, 0xF2, 0xEE);
        v.widgets.inactive.weak_bg_fill = Color32::from_rgb(0xEE, 0xF5, 0xF2);
        v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, tp.border_glass);
        v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, tp.text_primary);
        v.widgets.inactive.corner_radius = CornerRadius::same(10);
        v.widgets.inactive.expansion = 0.0;

        v.widgets.hovered.bg_fill = Color32::from_rgb(0xDC, 0xEC, 0xE6);
        v.widgets.hovered.weak_bg_fill = Color32::from_rgb(0xE3, 0xF0, 0xEB);
        v.widgets.hovered.bg_stroke =
            Stroke::new(1.1_f32, palette::with_alpha(tp.accent_primary, 0xCC));
        v.widgets.hovered.fg_stroke = Stroke::new(1.1_f32, tp.text_primary);
        v.widgets.hovered.corner_radius = CornerRadius::same(10);
        v.widgets.hovered.expansion = 0.4;

        v.widgets.active.bg_fill = Color32::from_rgb(0xCE, 0xE5, 0xDD);
        v.widgets.active.weak_bg_fill = Color32::from_rgb(0xD7, 0xEA, 0xE3);
        v.widgets.active.bg_stroke = Stroke::new(1.25_f32, tp.accent_primary);
        v.widgets.active.fg_stroke = Stroke::new(1.2_f32, tp.text_primary);
        v.widgets.active.corner_radius = CornerRadius::same(10);
        v.widgets.active.expansion = 0.0;

        v.widgets.open.bg_fill = Color32::from_rgb(0xE2, 0xEE, 0xE9);
        v.widgets.open.weak_bg_fill = Color32::from_rgb(0xE8, 0xF2, 0xEE);
        v.widgets.open.bg_stroke =
            Stroke::new(1.1_f32, palette::with_alpha(tp.accent_secondary, 0xCC));
        v.widgets.open.fg_stroke = Stroke::new(1.0_f32, tp.text_primary);
        v.widgets.open.corner_radius = CornerRadius::same(10);
        v.widgets.open.expansion = 0.0;

        return v;
    }

    let mut v = Visuals::dark();
    v.dark_mode = true;
    v.override_text_color = Some(tp.text_primary);
    v.panel_fill = tp.bg_void;
    v.window_fill = tp.bg_card;
    let is_moon = theme == ThemeId::MoonlightGlass;
    v.faint_bg_color = if is_moon {
        Color32::from_rgb(0x16, 0x15, 0x36)
    } else {
        Color32::from_rgb(0x0E, 0x20, 0x3D)
    };
    v.extreme_bg_color = tp.bg_input;
    v.code_bg_color = tp.bg_input;
    v.hyperlink_color = tp.accent_secondary;
    v.warn_fg_color = tp.accent_highlight;
    v.error_fg_color = palette::SOFT_RED;

    v.selection.bg_fill = if is_moon {
        Color32::from_rgba_unmultiplied(0x2F, 0x31, 0x6E, 0x96)
    } else {
        Color32::from_rgba_unmultiplied(0x1D, 0x4E, 0x89, 0x8E)
    };
    v.selection.stroke = Stroke::new(1.0_f32, palette::with_alpha(tp.accent_secondary, 0xC8));

    v.window_corner_radius = CornerRadius::same(14);
    v.window_stroke = Stroke::new(1.0_f32, tp.border_glass);
    v.menu_corner_radius = CornerRadius::same(10);
    v.window_shadow = Shadow {
        offset: [0, 10],
        blur: 28,
        spread: 0,
        color: Color32::from_rgba_unmultiplied(0x01, 0x05, 0x10, 0xAE),
    };
    v.popup_shadow = Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: Color32::from_rgba_unmultiplied(0x01, 0x05, 0x10, 0xA0),
    };
    v.text_cursor.stroke = Stroke::new(1.5_f32, tp.accent_secondary);
    v.resize_corner_size = 8.0;
    v.clip_rect_margin = 4.0;
    v.button_frame = true;
    v.collapsing_header_frame = true;

    v.widgets.noninteractive.bg_fill = tp.bg_card;
    v.widgets.noninteractive.weak_bg_fill = if is_moon {
        Color32::from_rgb(0x0E, 0x0D, 0x25)
    } else {
        Color32::from_rgb(0x08, 0x15, 0x2B)
    };
    v.widgets.noninteractive.bg_stroke =
        Stroke::new(1.0_f32, palette::with_alpha(tp.border_glass, 140));
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, tp.text_secondary);
    v.widgets.noninteractive.corner_radius = CornerRadius::same(10);
    v.widgets.noninteractive.expansion = 0.0;

    v.widgets.inactive.bg_fill = if is_moon {
        Color32::from_rgb(0x18, 0x17, 0x3B)
    } else {
        Color32::from_rgb(0x0F, 0x22, 0x42)
    };
    v.widgets.inactive.weak_bg_fill = if is_moon {
        Color32::from_rgb(0x14, 0x13, 0x33)
    } else {
        Color32::from_rgb(0x0D, 0x1E, 0x3A)
    };
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, tp.border_glass);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, tp.text_primary);
    v.widgets.inactive.corner_radius = CornerRadius::same(10);
    v.widgets.inactive.expansion = 0.0;

    v.widgets.hovered.bg_fill = if is_moon {
        Color32::from_rgb(0x22, 0x21, 0x52)
    } else {
        Color32::from_rgb(0x16, 0x30, 0x5A)
    };
    v.widgets.hovered.weak_bg_fill = if is_moon {
        Color32::from_rgb(0x1D, 0x1C, 0x47)
    } else {
        Color32::from_rgb(0x13, 0x2A, 0x50)
    };
    v.widgets.hovered.bg_stroke =
        Stroke::new(1.1_f32, palette::with_alpha(tp.accent_secondary, 0xCC));
    v.widgets.hovered.fg_stroke = Stroke::new(1.1_f32, tp.accent_warm);
    v.widgets.hovered.corner_radius = CornerRadius::same(10);
    v.widgets.hovered.expansion = 0.4;

    v.widgets.active.bg_fill = if is_moon {
        Color32::from_rgb(0x2A, 0x28, 0x62)
    } else {
        Color32::from_rgb(0x1B, 0x3B, 0x6E)
    };
    v.widgets.active.weak_bg_fill = if is_moon {
        Color32::from_rgb(0x24, 0x22, 0x56)
    } else {
        Color32::from_rgb(0x17, 0x34, 0x61)
    };
    v.widgets.active.bg_stroke = Stroke::new(1.25_f32, tp.accent_highlight);
    v.widgets.active.fg_stroke = Stroke::new(1.2_f32, tp.accent_warm);
    v.widgets.active.corner_radius = CornerRadius::same(10);
    v.widgets.active.expansion = 0.0;

    v.widgets.open.bg_fill = if is_moon {
        Color32::from_rgb(0x1A, 0x19, 0x40)
    } else {
        Color32::from_rgb(0x10, 0x24, 0x46)
    };
    v.widgets.open.weak_bg_fill = if is_moon {
        Color32::from_rgb(0x16, 0x15, 0x38)
    } else {
        Color32::from_rgb(0x0E, 0x20, 0x3F)
    };
    v.widgets.open.bg_stroke = Stroke::new(1.1_f32, palette::with_alpha(tp.accent_primary, 0xCC));
    v.widgets.open.fg_stroke = Stroke::new(1.0_f32, tp.text_primary);
    v.widgets.open.corner_radius = CornerRadius::same(10);
    v.widgets.open.expansion = 0.0;

    v
}

pub fn apply_theme_for(ctx: &egui::Context, theme: ThemeId) {
    set_active_theme(theme);
    let mut style = Style::default();
    style.visuals = build_visuals_for(theme);

    // 清晰排版字阶与呼吸间距
    style.text_styles.insert(TextStyle::Heading, FontId::proportional(19.5));
    style.text_styles.insert(TextStyle::Body, FontId::proportional(13.0));
    style.text_styles.insert(TextStyle::Button, FontId::proportional(12.5));
    style.text_styles.insert(TextStyle::Small, FontId::proportional(11.0));
    style.text_styles.insert(TextStyle::Monospace, FontId::monospace(12.0));

    style.spacing.item_spacing = vec2(10.0, 8.0);
    style.spacing.button_padding = vec2(12.0, 6.0);
    style.spacing.window_margin = Margin::same(16);
    style.spacing.interact_size = vec2(36.0, 26.0);
    style.spacing.scroll.bar_width = 5.5;
    style.spacing.scroll.bar_inner_margin = 4.0;
    style.spacing.scroll.bar_outer_margin = 2.0;
    style.spacing.scroll.handle_min_length = 28.0;
    style.spacing.scroll.floating = true;

    ctx.set_style(style);
}

#[allow(dead_code)]
pub fn apply_theme(ctx: &egui::Context) {
    apply_theme_for(ctx, active_theme());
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

/// 主题自适应暗玻璃卡片容器（自动跟随墨曜蝶影 / 大肥鱼·深海鲸歌双主题切换）
pub fn glass_card_frame(accent: Option<Color32>) -> Frame {
    let tp = active_palette();
    let stroke_color = accent
        .map(|c| palette::with_alpha(c, 96))
        .unwrap_or(tp.border_glass);
    let fill = accent
        .map(|c| palette::mix_color(tp.bg_card, c, 0.05, 232))
        .unwrap_or(tp.bg_glass_strong);
    Frame::NONE
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, stroke_color))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::same(15))
}

/// 渲染语义状态徽章胶囊（暗极光玻璃底 + 1px 微光边框）
pub fn status_pill(ui: &mut egui::Ui, text: &str, color: Color32) {
    let tp = active_palette();
    let bg = palette::mix_color(tp.bg_card, color, 0.14, 215);
    let border = palette::with_alpha(color, 118);
    Frame::NONE
        .fill(bg)
        .stroke(Stroke::new(1.0_f32, border))
        .corner_radius(CornerRadius::same(20))
        .inner_margin(Margin::symmetric(10, 3))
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
    let tp = active_palette();
    glass_card_frame(Some(accent)).show(ui, |ui| {
        ui.set_min_width(184.0);
        ui.vertical(|ui| {
            ui.label(
                egui::RichText::new(title)
                    .size(11.5)
                    .color(tp.text_muted),
            );
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(value)
                    .size(21.0)
                    .strong()
                    .color(accent),
            );
            ui.add_space(3.0);
            ui.label(
                egui::RichText::new(subtitle)
                    .size(11.0)
                    .color(tp.text_secondary),
            );
        });
    });
}
