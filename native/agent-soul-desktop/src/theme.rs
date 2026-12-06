//! AgentSoulNative v2.2「一母多相」设计系统单一真相源 (Design Token SSOT) 与三阶排印骨相。
//!
//! 四界旗舰矩阵：
//! - `AstralLiquidGlass`（方向 A · 星穹液璃书房，夜间默认）：92% 低饱和墨曜阶梯 + 冰蝶蓝/星纱紫 + 暖灯琥珀；
//! - `NeoCeladonEditorial`（方向 C · 天青宋韵编辑部，白昼旗舰）：93% 暖月白宣纸 + 松烟墨 + 汝窑深青瓷 + 朱砂篆印红；
//! - `KineticMonolith`（方向 B · 玄曜精密仪轨，极客态）：93% 零偏色碳黑灰 + 翡翠玉青/冷电蓝 + 45° 精密斜切角；
//! - `DeepSeekWhale`（深海鲸歌 v2 重制版）：低噪深海阶梯 + 清爽鲸歌青蓝 + 鎏金贝壳。
//!
//! 所有旧版配置名（`yanqing_obsidian` / `moonlight_glass` / `celadon_light` / `deepseek_whale` 等）
//! 均通过 `serde(alias)` 与 `ThemeId::from_str_id` 100% 向后兼容无缝反序列化。

use crate::config::{
    discover_bold_cjk_font_paths, discover_cjk_font_paths, discover_mono_font_paths,
    discover_serif_font_paths,
};
use egui::{
    vec2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Frame, Margin,
    Shadow, Stroke, Style, TextStyle, Visuals,
};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

/// 严格收口的 6 档排印字号阶梯（全局小字下限 11.0px，舒适默认正文 14.0px，消灭 8.5–10.5px 蚂蚁字）。
#[allow(dead_code)]
pub mod type_scale {
    pub const MICRO: f32 = 11.0;
    pub const CAPTION: f32 = 12.5;
    pub const BODY: f32 = 14.0;
    pub const SUBTITLE: f32 = 16.0;
    pub const TITLE: f32 = 20.0;
    pub const HERO: f32 = 26.0;
}

/// 真 Bold 字重字体族名（供 Markdown `**加粗**`、标题与关键指标使用）。
pub const FONT_FAMILY_BOLD: &str = "Bold";
/// 展示衬线字体族名（供宋韵宣纸编辑部标题与引文使用）。
pub const FONT_FAMILY_SERIF: &str = "Serif";

#[inline]
pub fn font_family_bold() -> FontFamily {
    FontFamily::Name(FONT_FAMILY_BOLD.into())
}

#[inline]
pub fn font_family_serif() -> FontFamily {
    FontFamily::Name(FONT_FAMILY_SERIF.into())
}

/// AgentSoulNative v2.2「一母多相」四界旗舰主题枚举（100% 向后兼容旧版 JSON 配置名）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ThemeId {
    /// 方向 A · 星穹液璃书房（夜间默认旗舰）
    #[default]
    #[serde(
        rename = "astral-liquid-glass",
        alias = "astral_liquid_glass",
        alias = "AstralLiquidGlass",
        alias = "yanqing-obsidian",
        alias = "yanqing_obsidian",
        alias = "YanqingObsidian",
        alias = "moonlight-glass",
        alias = "moonlight_glass",
        alias = "MoonlightGlass"
    )]
    AstralLiquidGlass,
    /// 方向 C · 天青宋韵编辑部（白昼宣纸旗舰）
    #[serde(
        rename = "neo-celadon-editorial",
        alias = "neo_celadon_editorial",
        alias = "NeoCeladonEditorial",
        alias = "celadon-light",
        alias = "celadon_light",
        alias = "CeladonLight"
    )]
    NeoCeladonEditorial,
    /// 方向 B · 玄曜精密仪轨（极客碳黑 + 45° 斜切角）
    #[serde(
        rename = "kinetic-monolith",
        alias = "kinetic_monolith",
        alias = "KineticMonolith"
    )]
    KineticMonolith,
    /// 深海鲸歌 v2 重制版
    #[serde(
        rename = "deepseek-whale",
        alias = "deepseek_whale",
        alias = "DeepSeekWhale"
    )]
    DeepSeekWhale,
}

/// 统一单一真相源 `ThemePalette`：涵盖 5 级表面阶梯、深浅自适应语义色、材质特征与环境光权重。
#[allow(dead_code)]
#[derive(Debug, Clone, Copy)]
pub struct ThemePalette {
    #[allow(dead_code)]
    pub id: ThemeId,

    // ── 5 级表面阶梯 (Surface 0..4) ───────────────────────────────────────
    pub surface_0: Color32,
    pub surface_1: Color32,
    pub surface_2: Color32,
    pub surface_3: Color32,
    pub surface_4: Color32,

    // ── 经典兼容背景槽（与 surface_0..2 同源对齐） ─────────────────────────
    pub bg_void: Color32,
    pub bg_deep: Color32,
    pub bg_card: Color32,
    pub bg_elevated: Color32,
    pub bg_input: Color32,
    pub bg_chrome: Color32,
    pub bg_glass: Color32,
    pub bg_glass_strong: Color32,
    pub bg_tray: Color32,

    // ── 边线与光学反光 ────────────────────────────────────────────────────
    pub hairline: Color32,
    pub specular_rim: Color32,
    pub border_glass: Color32,
    pub border_glow: Color32,

    // ── 品牌主辅色阶 ──────────────────────────────────────────────────────
    pub accent_primary: Color32,
    pub accent_secondary: Color32,
    pub accent_highlight: Color32,
    pub accent_warm: Color32,

    // ── 全套深浅自适应语义色槽（全部通过 WCAG 2.1 >= 4.5:1 门禁） ────────
    pub semantic_ok: Color32,
    pub semantic_warn: Color32,
    pub semantic_err: Color32,
    pub semantic_info: Color32,
    pub semantic_accent_soft: Color32,
    pub seal_red: Color32,

    // ── 代码与排印文字阶 ──────────────────────────────────────────────────
    pub code_bg: Color32,
    pub code_text: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,

    // ── 形态与环境光特征 ──────────────────────────────────────────────────
    pub is_light: bool,
    pub use_chamfer: bool,
    pub chamfer_px: f32,
    pub ambient_mult: [f32; 3],
    pub ambient_screen: [f32; 3],
}

static ACTIVE_THEME: AtomicU8 = AtomicU8::new(0);

impl ThemeId {
    /// 向后兼容常量别名（新代码统一使用 `AstralLiquidGlass` / `NeoCeladonEditorial` / `KineticMonolith` / `DeepSeekWhale`）。
    #[allow(non_upper_case_globals, dead_code)]
    pub const YanqingObsidian: Self = Self::AstralLiquidGlass;
    #[allow(non_upper_case_globals, dead_code)]
    pub const CeladonLight: Self = Self::NeoCeladonEditorial;
    #[allow(non_upper_case_globals, dead_code)]
    pub const MoonlightGlass: Self = Self::AstralLiquidGlass;

    pub const ALL: [ThemeId; 4] = [
        ThemeId::AstralLiquidGlass,
        ThemeId::NeoCeladonEditorial,
        ThemeId::KineticMonolith,
        ThemeId::DeepSeekWhale,
    ];

    pub fn is_light(self) -> bool {
        matches!(self, ThemeId::NeoCeladonEditorial)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            ThemeId::AstralLiquidGlass => "astral-liquid-glass",
            ThemeId::NeoCeladonEditorial => "neo-celadon-editorial",
            ThemeId::KineticMonolith => "kinetic-monolith",
            ThemeId::DeepSeekWhale => "deepseek-whale",
        }
    }

    /// 100% 向后兼容字符串解析（覆盖全部 v2.0/v2.1 旧配置名与中文别名）。
    pub fn from_str_id(raw: &str) -> Self {
        let s = raw.trim().to_ascii_lowercase();
        if s.contains("whale") || s.contains("deepseek") || s.contains("fish") || s.contains("鲸") {
            ThemeId::DeepSeekWhale
        } else if s.contains("kinetic")
            || s.contains("monolith")
            || s.contains("carbon")
            || s.contains("玄曜")
            || s.contains("仪轨")
        {
            ThemeId::KineticMonolith
        } else if s.contains("moonlight")
            || s.contains("astral")
            || s.contains("liquid")
            || s.contains("obsidian")
            || s.contains("yanqing")
            || s.contains("星穹")
            || s.contains("液璃")
            || s.contains("蝶影")
            || s.contains("月光")
        {
            ThemeId::AstralLiquidGlass
        } else if s.contains("celadon")
            || s.contains("editorial")
            || s == "light"
            || s.ends_with("-light")
            || s.ends_with("_light")
            || s.contains("青釉")
            || s.contains("天青")
            || s.contains("月白")
            || s.contains("宣纸")
            || s.contains("宋韵")
        {
            ThemeId::NeoCeladonEditorial
        } else {
            ThemeId::AstralLiquidGlass
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            ThemeId::AstralLiquidGlass => "星穹液璃书房 · Astral",
            ThemeId::NeoCeladonEditorial => "天青宋韵编辑部 · Celadon",
            ThemeId::KineticMonolith => "玄曜精密仪轨 · Monolith",
            ThemeId::DeepSeekWhale => "深海鲸歌 v2 · Whale",
        }
    }

    pub fn short_label_zh(self) -> &'static str {
        match self {
            ThemeId::AstralLiquidGlass => "星穹",
            ThemeId::NeoCeladonEditorial => "天青",
            ThemeId::KineticMonolith => "仪轨",
            ThemeId::DeepSeekWhale => "鲸歌",
        }
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            ThemeId::AstralLiquidGlass => "墨曜深空阶梯 · 冰蝶蓝星纱紫 · 液态光学玻璃",
            ThemeId::NeoCeladonEditorial => "暖月白宣纸 · 松烟墨正体 · 汝窑青瓷与朱砂印",
            ThemeId::KineticMonolith => "零偏色纯碳黑 · 翡翠玉青 · 45度精密斜切仪轨",
            ThemeId::DeepSeekWhale => "低噪深海梯阶 · 清爽钴青主色 · 鎏金潮汐水殿",
        }
    }

    pub fn avatar_id(self) -> &'static str {
        match self {
            ThemeId::AstralLiquidGlass => "yanqing-obsidian",
            ThemeId::NeoCeladonEditorial => "yanqing-obsidian",
            ThemeId::KineticMonolith => "yanqing-obsidian",
            ThemeId::DeepSeekWhale => "deepseek-whale",
        }
    }

    /// 四界专属 2048×1152 高定 WebP 舞台背景文件名（`assets/v22/`）。
    pub fn backdrop_filename(self) -> &'static str {
        match self {
            ThemeId::AstralLiquidGlass => "bg-astral-study-v22.webp",
            ThemeId::NeoCeladonEditorial => "bg-celadon-editorial-v22.webp",
            ThemeId::KineticMonolith => "bg-kinetic-monolith-v22.webp",
            ThemeId::DeepSeekWhale => "bg-deep-whale-v22.webp",
        }
    }

    /// 旧版双世界舞台背景兜底文件名（仅当 `assets/v22/` 缺失时优雅回退）。
    pub fn legacy_backdrop_filename(self) -> &'static str {
        match self {
            ThemeId::AstralLiquidGlass
            | ThemeId::NeoCeladonEditorial
            | ThemeId::KineticMonolith => "bg-yanqing-sanctum.jpg",
            ThemeId::DeepSeekWhale => "bg-whale-abyss.jpg",
        }
    }

    pub fn next(self) -> Self {
        match self {
            ThemeId::AstralLiquidGlass => ThemeId::NeoCeladonEditorial,
            ThemeId::NeoCeladonEditorial => ThemeId::KineticMonolith,
            ThemeId::KineticMonolith => ThemeId::DeepSeekWhale,
            ThemeId::DeepSeekWhale => ThemeId::AstralLiquidGlass,
        }
    }

    pub fn palette(self) -> ThemePalette {
        match self {
            // ── 方向 A · 星穹液璃书房（夜间默认旗舰） ──────────────────────
            // 92% 低饱和墨曜阶梯 #07090F -> #0C101A -> #121826 -> #182032
            // + 8% 冰蝶蓝 #78B4FF / 星纱紫 #A98CFF + 暖灯琥珀 #E6B86A
            ThemeId::AstralLiquidGlass => ThemePalette {
                id: self,
                surface_0: Color32::from_rgb(0x07, 0x09, 0x0F),
                surface_1: Color32::from_rgb(0x0C, 0x10, 0x1A),
                surface_2: Color32::from_rgb(0x12, 0x18, 0x26),
                surface_3: Color32::from_rgb(0x18, 0x20, 0x32),
                surface_4: Color32::from_rgb(0x1F, 0x29, 0x40),
                bg_void: Color32::from_rgb(0x07, 0x09, 0x0F),
                bg_deep: Color32::from_rgb(0x05, 0x07, 0x0C),
                bg_card: Color32::from_rgb(0x0C, 0x10, 0x1A),
                bg_elevated: Color32::from_rgb(0x12, 0x18, 0x26),
                bg_input: Color32::from_rgb(0x0A, 0x0E, 0x17),
                bg_chrome: Color32::from_rgba_unmultiplied(10, 14, 23, 240),
                bg_glass: Color32::from_rgba_unmultiplied(12, 16, 26, 218),
                bg_glass_strong: Color32::from_rgba_unmultiplied(15, 21, 34, 238),
                bg_tray: Color32::from_rgba_unmultiplied(8, 11, 19, 232),
                hairline: Color32::from_rgb(0x23, 0x2E, 0x44),
                specular_rim: Color32::from_rgb(0xDF, 0xEC, 0xFF),
                border_glass: Color32::from_rgb(0x23, 0x2E, 0x44),
                border_glow: Color32::from_rgba_unmultiplied(120, 180, 255, 132),
                accent_primary: Color32::from_rgb(0x78, 0xB4, 0xFF),   // 冰蝶蓝
                accent_secondary: Color32::from_rgb(0xA9, 0x8C, 0xFF), // 星纱紫
                accent_highlight: Color32::from_rgb(0x52, 0xDF, 0xC4), // 极光青玉
                accent_warm: Color32::from_rgb(0xE6, 0xB8, 0x6A),      // 暖灯琥珀
                semantic_ok: Color32::from_rgb(0x4A, 0xDE, 0xB8),
                semantic_warn: Color32::from_rgb(0xF0, 0xBC, 0x5E),
                semantic_err: Color32::from_rgb(0xFF, 0x82, 0x82),
                semantic_info: Color32::from_rgb(0x78, 0xB4, 0xFF),
                semantic_accent_soft: Color32::from_rgba_unmultiplied(120, 180, 255, 36),
                seal_red: Color32::from_rgb(0xEB, 0x76, 0x6C),
                code_bg: Color32::from_rgb(0x08, 0x0C, 0x15),
                code_text: Color32::from_rgb(0xDC, 0xE8, 0xFF),
                text_primary: Color32::from_rgb(0xEE, 0xF3, 0xFF),
                text_secondary: Color32::from_rgb(0xA6, 0xB5, 0xD4),
                text_muted: Color32::from_rgb(0x7A, 0x8B, 0xAE),
                is_light: false,
                use_chamfer: false,
                chamfer_px: 0.0,
                ambient_mult: [0.92, 0.95, 1.04],
                ambient_screen: [0.05, 0.08, 0.14],
            },

            // ── 方向 C · 天青宋韵编辑部（白昼旗舰） ────────────────────────
            // 93% 暖月白宣纸 #F4F3EE / #FAF9F5 / #ECEBE4 + 松烟墨 #181C1B
            // + 7% 汝窑深青瓷 #2D6E68 / 远山靛 #3D5C7A + <=2% 朱砂篆印红 #B84335
            ThemeId::NeoCeladonEditorial => ThemePalette {
                id: self,
                surface_0: Color32::from_rgb(0xF4, 0xF3, 0xEE),
                surface_1: Color32::from_rgb(0xFA, 0xF9, 0xF5),
                surface_2: Color32::from_rgb(0xEC, 0xEB, 0xE4),
                surface_3: Color32::from_rgb(0xE2, 0xE1, 0xD8),
                surface_4: Color32::from_rgb(0xFF, 0xFF, 0xFC),
                bg_void: Color32::from_rgb(0xF4, 0xF3, 0xEE),
                bg_deep: Color32::from_rgb(0xE5, 0xE4, 0xDC),
                bg_card: Color32::from_rgb(0xFA, 0xF9, 0xF5),
                bg_elevated: Color32::from_rgb(0xEC, 0xEB, 0xE4),
                bg_input: Color32::from_rgb(0xFF, 0xFF, 0xFD),
                bg_chrome: Color32::from_rgba_unmultiplied(244, 243, 238, 246),
                bg_glass: Color32::from_rgba_unmultiplied(250, 249, 245, 238),
                bg_glass_strong: Color32::from_rgba_unmultiplied(253, 252, 249, 248),
                bg_tray: Color32::from_rgba_unmultiplied(234, 233, 226, 242),
                hairline: Color32::from_rgb(0xCF, 0xD1, 0xC8),
                specular_rim: Color32::from_rgb(0xFF, 0xFF, 0xFF),
                border_glass: Color32::from_rgb(0xC9, 0xCD, 0xC4),
                border_glow: Color32::from_rgba_unmultiplied(45, 110, 104, 128),
                accent_primary: Color32::from_rgb(0x2D, 0x6E, 0x68),   // 汝窑深青瓷
                accent_secondary: Color32::from_rgb(0x3D, 0x5C, 0x7A), // 远山靛
                accent_highlight: Color32::from_rgb(0x1F, 0x66, 0x61), // 深影青
                accent_warm: Color32::from_rgb(0x8F, 0x4B, 0x08),      // 秋檀琥珀
                semantic_ok: Color32::from_rgb(0x1B, 0x6B, 0x4F),      // 松石青绿
                semantic_warn: Color32::from_rgb(0x94, 0x51, 0x09),    // 深秋琥珀
                semantic_err: Color32::from_rgb(0xA8, 0x2E, 0x24),     // 朱砂警示红
                semantic_info: Color32::from_rgb(0x2B, 0x54, 0x7E),    // 青花远山靛
                semantic_accent_soft: Color32::from_rgba_unmultiplied(45, 110, 104, 28),
                seal_red: Color32::from_rgb(0xB8, 0x43, 0x35),         // 朱砂篆印红
                code_bg: Color32::from_rgb(0xEB, 0xEA, 0xE2),
                code_text: Color32::from_rgb(0x1C, 0x24, 0x23),
                text_primary: Color32::from_rgb(0x18, 0x1C, 0x1B),     // 松烟墨
                text_secondary: Color32::from_rgb(0x3E, 0x48, 0x46),   // 淡松烟
                text_muted: Color32::from_rgb(0x57, 0x62, 0x5F),       // 砚灰
                is_light: true,
                use_chamfer: false,
                chamfer_px: 0.0,
                ambient_mult: [1.02, 1.01, 0.98],
                ambient_screen: [0.02, 0.04, 0.03],
            },

            // ── 方向 B · 玄曜精密仪轨（极客碳黑 + 45° 斜切角） ──────────────
            // 93% 零偏色纯碳黑灰 #060708 -> #0D0F12 -> #14171C -> #1D2128
            // + 7% 翡翠玉青 #2ED4B5 / 冷电蓝 #69A9FF / 朱砂告警 #E5533D
            ThemeId::KineticMonolith => ThemePalette {
                id: self,
                surface_0: Color32::from_rgb(0x06, 0x07, 0x08),
                surface_1: Color32::from_rgb(0x0D, 0x0F, 0x12),
                surface_2: Color32::from_rgb(0x14, 0x17, 0x1C),
                surface_3: Color32::from_rgb(0x1D, 0x21, 0x28),
                surface_4: Color32::from_rgb(0x26, 0x2B, 0x34),
                bg_void: Color32::from_rgb(0x06, 0x07, 0x08),
                bg_deep: Color32::from_rgb(0x04, 0x05, 0x06),
                bg_card: Color32::from_rgb(0x0D, 0x0F, 0x12),
                bg_elevated: Color32::from_rgb(0x14, 0x17, 0x1C),
                bg_input: Color32::from_rgb(0x0A, 0x0C, 0x0E),
                bg_chrome: Color32::from_rgba_unmultiplied(10, 12, 14, 244),
                bg_glass: Color32::from_rgba_unmultiplied(13, 15, 18, 228),
                bg_glass_strong: Color32::from_rgba_unmultiplied(17, 20, 24, 242),
                bg_tray: Color32::from_rgba_unmultiplied(8, 10, 12, 238),
                hairline: Color32::from_rgb(0x27, 0x2C, 0x35),
                specular_rim: Color32::from_rgb(0xE8, 0xF0, 0xF6),
                border_glass: Color32::from_rgb(0x27, 0x2C, 0x35),
                border_glow: Color32::from_rgba_unmultiplied(46, 212, 181, 136),
                accent_primary: Color32::from_rgb(0x2E, 0xD4, 0xB5),   // 翡翠玉青
                accent_secondary: Color32::from_rgb(0x69, 0xA9, 0xFF), // 冷电蓝
                accent_highlight: Color32::from_rgb(0x2E, 0xD4, 0xB5),
                accent_warm: Color32::from_rgb(0xF2, 0xB6, 0x49),
                semantic_ok: Color32::from_rgb(0x2E, 0xD4, 0xB5),
                semantic_warn: Color32::from_rgb(0xF2, 0xB6, 0x49),
                semantic_err: Color32::from_rgb(0xE5, 0x53, 0x3D),     // 朱砂告警
                semantic_info: Color32::from_rgb(0x69, 0xA9, 0xFF),    // 冷电蓝
                semantic_accent_soft: Color32::from_rgba_unmultiplied(46, 212, 181, 32),
                seal_red: Color32::from_rgb(0xE5, 0x53, 0x3D),
                code_bg: Color32::from_rgb(0x08, 0x0A, 0x0C),
                code_text: Color32::from_rgb(0xE4, 0xEA, 0xF2),
                text_primary: Color32::from_rgb(0xF1, 0xF3, 0xF6),
                text_secondary: Color32::from_rgb(0xA7, 0xB0, 0xBC),
                text_muted: Color32::from_rgb(0x7C, 0x85, 0x94),
                is_light: false,
                use_chamfer: true,
                chamfer_px: 6.0,
                ambient_mult: [0.96, 0.98, 0.98],
                ambient_screen: [0.02, 0.05, 0.05],
            },

            // ── 深海鲸歌 v2 重制版 ─────────────────────────────────────────
            ThemeId::DeepSeekWhale => ThemePalette {
                id: self,
                surface_0: Color32::from_rgb(0x05, 0x0C, 0x18),
                surface_1: Color32::from_rgb(0x0A, 0x16, 0x2B),
                surface_2: Color32::from_rgb(0x10, 0x22, 0x40),
                surface_3: Color32::from_rgb(0x16, 0x2E, 0x54),
                surface_4: Color32::from_rgb(0x1D, 0x3B, 0x6B),
                bg_void: Color32::from_rgb(0x05, 0x0C, 0x18),
                bg_deep: Color32::from_rgb(0x03, 0x08, 0x12),
                bg_card: Color32::from_rgb(0x0A, 0x16, 0x2B),
                bg_elevated: Color32::from_rgb(0x10, 0x22, 0x40),
                bg_input: Color32::from_rgb(0x07, 0x12, 0x24),
                bg_chrome: Color32::from_rgba_unmultiplied(7, 17, 34, 240),
                bg_glass: Color32::from_rgba_unmultiplied(10, 22, 43, 218),
                bg_glass_strong: Color32::from_rgba_unmultiplied(12, 27, 52, 238),
                bg_tray: Color32::from_rgba_unmultiplied(6, 14, 29, 232),
                hairline: Color32::from_rgb(0x1E, 0x3A, 0x62),
                specular_rim: Color32::from_rgb(0xDE, 0xF0, 0xFF),
                border_glass: Color32::from_rgb(0x1E, 0x3A, 0x62),
                border_glow: Color32::from_rgba_unmultiplied(90, 168, 255, 136),
                accent_primary: Color32::from_rgb(0x5A, 0xA8, 0xFF),   // 清爽鲸歌蓝
                accent_secondary: Color32::from_rgb(0x4A, 0xD2, 0xF8), // 海沫青蓝
                accent_highlight: Color32::from_rgb(0x4C, 0xE0, 0xC6), // 深海磷光青
                accent_warm: Color32::from_rgb(0xF0, 0xC0, 0x6D),      // 鎏金贝壳
                semantic_ok: Color32::from_rgb(0x47, 0xDF, 0xAF),
                semantic_warn: Color32::from_rgb(0xF2, 0xC1, 0x5E),
                semantic_err: Color32::from_rgb(0xFF, 0x85, 0x85),
                semantic_info: Color32::from_rgb(0x5A, 0xA8, 0xFF),
                semantic_accent_soft: Color32::from_rgba_unmultiplied(90, 168, 255, 36),
                seal_red: Color32::from_rgb(0xF0, 0x76, 0x6A),
                code_bg: Color32::from_rgb(0x06, 0x10, 0x20),
                code_text: Color32::from_rgb(0xE0, 0xEE, 0xFF),
                text_primary: Color32::from_rgb(0xEF, 0xF6, 0xFF),
                text_secondary: Color32::from_rgb(0xA6, 0xC4, 0xE6),
                text_muted: Color32::from_rgb(0x78, 0x9B, 0xC4),
                is_light: false,
                use_chamfer: false,
                chamfer_px: 0.0,
                ambient_mult: [0.88, 0.96, 1.08],
                ambient_screen: [0.03, 0.09, 0.16],
            },
        }
    }
}

pub fn active_theme() -> ThemeId {
    match ACTIVE_THEME.load(Ordering::Relaxed) {
        1 => ThemeId::NeoCeladonEditorial,
        2 => ThemeId::KineticMonolith,
        3 => ThemeId::DeepSeekWhale,
        _ => ThemeId::AstralLiquidGlass,
    }
}

pub fn active_palette() -> ThemePalette {
    active_theme().palette()
}

pub fn set_active_theme(id: ThemeId) {
    let code = match id {
        ThemeId::AstralLiquidGlass => 0,
        ThemeId::NeoCeladonEditorial => 1,
        ThemeId::KineticMonolith => 2,
        ThemeId::DeepSeekWhale => 3,
    };
    ACTIVE_THEME.store(code, Ordering::Relaxed);
}

/// WCAG 2.1 相对亮度计算（sRGB 线性化）。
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

/// WCAG 2.1 对比度计算（返回值 `1.0..=21.0`）。
pub fn wcag_contrast_ratio(fg: Color32, bg: Color32) -> f32 {
    let l1 = wcag_relative_luminance(fg);
    let l2 = wcag_relative_luminance(bg);
    let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
    (hi + 0.05) / (lo + 0.05)
}

/// 强制 WCAG 2.1 自动对比度门禁校验：
/// 遍历全部 4 个主题的所有 `(text_primary, text_secondary, semantic_ok, semantic_warn, semantic_err, semantic_info, accent_primary)`
/// 在 `(surface_0, surface_1, surface_2)` 上，全部必须 `>= 4.5:1`，且主正文 `text_primary` 必须 `>= 7.0:1`。
pub fn verify_all_themes_wcag_compliance() -> Result<(), Vec<String>> {
    let mut violations = Vec::new();
    for theme in ThemeId::ALL {
        let tp = theme.palette();
        let surfaces = [
            ("surface_0", tp.surface_0),
            ("surface_1", tp.surface_1),
            ("surface_2", tp.surface_2),
        ];
        let foregrounds = [
            ("text_primary", tp.text_primary, 7.0_f32),
            ("text_secondary", tp.text_secondary, 4.5_f32),
            ("semantic_ok", tp.semantic_ok, 4.5_f32),
            ("semantic_warn", tp.semantic_warn, 4.5_f32),
            ("semantic_err", tp.semantic_err, 4.5_f32),
            ("semantic_info", tp.semantic_info, 4.5_f32),
            ("accent_primary", tp.accent_primary, 4.5_f32),
        ];
        for (s_name, bg) in surfaces {
            for (f_name, fg, min_ratio) in foregrounds {
                let ratio = wcag_contrast_ratio(fg, bg);
                if ratio < min_ratio {
                    violations.push(format!(
                        "{:?} {f_name} on {s_name}: contrast {ratio:.2}:1 < {min_ratio:.1}:1",
                        theme
                    ));
                }
            }
        }
    }
    if violations.is_empty() {
        Ok(())
    } else {
        Err(violations)
    }
}

/// 颜色混色工具函数及兼容常量（业务面板严禁直接硬编码本模块中的暗色荧光常量，必须通过 `ThemePalette` 语义槽取色）。
#[allow(dead_code)]
pub mod palette {
    use egui::Color32;

    // ── 兼容常量（仅保留给遗留基准测试与过渡期兼容；UI 业务代码统一读取 active_palette()） ──
    pub const BG_VOID: Color32 = Color32::from_rgb(0x07, 0x09, 0x0F);
    pub const BG_CARD: Color32 = Color32::from_rgb(0x0C, 0x10, 0x1A);
    pub const BG_ELEVATED: Color32 = Color32::from_rgb(0x12, 0x18, 0x26);
    pub const BG_INPUT: Color32 = Color32::from_rgb(0x0A, 0x0E, 0x17);
    pub const BORDER_GLASS: Color32 = Color32::from_rgb(0x23, 0x2E, 0x44);

    pub const NEON_CYAN: Color32 = Color32::from_rgb(0x3D, 0xD9, 0xB3);
    pub const ICE_BLUE: Color32 = Color32::from_rgb(0x76, 0xA9, 0xFA);
    pub const VIOLET: Color32 = Color32::from_rgb(0xA7, 0x8B, 0xFA);
    pub const AMBER: Color32 = Color32::from_rgb(0xF5, 0xB8, 0x41);
    pub const SOFT_RED: Color32 = Color32::from_rgb(0xF8, 0x71, 0x71);

    pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(0xEE, 0xF3, 0xFF);
    pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(0xA6, 0xB5, 0xD4);
    pub const TEXT_MUTED: Color32 = Color32::from_rgb(0x7A, 0x8B, 0xAE);

    pub const BG_DEEP: Color32 = Color32::from_rgb(0x05, 0x07, 0x0C);
    pub const BG_CHROME: Color32 = Color32::from_rgba_premultiplied(10, 14, 23, 240);
    pub const BG_GLASS: Color32 = Color32::from_rgba_premultiplied(12, 16, 26, 218);
    pub const BG_GLASS_STRONG: Color32 = Color32::from_rgba_premultiplied(15, 21, 34, 238);
    pub const BG_GLASS_HOVER: Color32 = Color32::from_rgba_premultiplied(22, 32, 52, 230);
    pub const BG_GLASS_ACTIVE: Color32 = Color32::from_rgba_premultiplied(26, 40, 65, 240);

    pub const BORDER_SUBTLE: Color32 = Color32::from_rgba_premultiplied(23, 26, 29, 40);
    pub const BORDER_GLOW: Color32 = Color32::from_rgba_premultiplied(56, 80, 118, 120);
    pub const BORDER_SHIMMER: Color32 = Color32::from_rgba_premultiplied(51, 54, 58, 58);

    pub const AURORA_TEAL: Color32 = Color32::from_rgb(0x2D, 0xD4, 0xBF);
    pub const AURORA_INDIGO: Color32 = Color32::from_rgb(0x63, 0x66, 0xF1);
    pub const ROSE_GOLD: Color32 = Color32::from_rgb(0xF4, 0xA8, 0xC4);
    pub const STARLIGHT: Color32 = Color32::from_rgb(0xE2, 0xEC, 0xFF);
    pub const SHADOW_DEEP: Color32 = Color32::from_rgba_premultiplied(1, 3, 7, 184);

    pub const BG_TRAY: Color32 = Color32::from_rgba_premultiplied(8, 11, 19, 232);
    pub const BORDER_TRAY: Color32 = Color32::from_rgba_premultiplied(36, 52, 78, 128);
    pub const CODE_SURFACE: Color32 = Color32::from_rgb(0x08, 0x0C, 0x15);
    pub const DEEP_OCEAN: Color32 = Color32::from_rgb(0x4E, 0x8F, 0xF5);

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

    /// 对 RGB 通道施加细微偏移（用于暗/浅玻璃竖向微渐变，自动钳制 0..=255）。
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
    pub bold_font_name: Option<String>,
    pub mono_font_name: Option<String>,
    pub serif_font_name: Option<String>,
}

/// 构建默认夜间旗舰（`AstralLiquidGlass`）`egui::Visuals`。
pub fn build_dark_visuals() -> Visuals {
    build_visuals_for(ThemeId::AstralLiquidGlass)
}

/// 基于单一真相源 `ThemePalette` 统一构建四界 `egui::Visuals`（3 暗界严守暗玻璃亮度红线；白昼宣纸 >= 7:1 墨韵高对比度）。
pub fn build_visuals_for(theme: ThemeId) -> Visuals {
    let tp = theme.palette();
    let cr_win = CornerRadius::same(if tp.use_chamfer { 4 } else { 14 });
    let cr_widget = CornerRadius::same(if tp.use_chamfer { 4 } else { 10 });

    if tp.is_light {
        let mut v = Visuals::light();
        v.dark_mode = false;
        v.override_text_color = Some(tp.text_primary);
        v.panel_fill = tp.surface_0;
        v.window_fill = tp.surface_1;
        v.faint_bg_color = tp.surface_2;
        v.extreme_bg_color = tp.bg_input;
        v.code_bg_color = tp.code_bg;
        v.hyperlink_color = tp.accent_secondary;
        v.warn_fg_color = tp.semantic_warn;
        v.error_fg_color = tp.semantic_err;

        v.selection.bg_fill = palette::mix_color(tp.surface_1, tp.accent_primary, 0.24, 210);
        v.selection.stroke = Stroke::new(1.0_f32, palette::with_alpha(tp.accent_primary, 200));

        v.window_corner_radius = cr_win;
        v.window_stroke = Stroke::new(1.0_f32, tp.hairline);
        v.menu_corner_radius = cr_widget;
        v.window_shadow = Shadow {
            offset: [0, 8],
            blur: 24,
            spread: 0,
            color: Color32::from_rgba_unmultiplied(0x18, 0x24, 0x22, 0x22),
        };
        v.popup_shadow = Shadow {
            offset: [0, 5],
            blur: 16,
            spread: 0,
            color: Color32::from_rgba_unmultiplied(0x18, 0x24, 0x22, 0x1E),
        };
        v.text_cursor.stroke = Stroke::new(1.5_f32, tp.accent_primary);
        v.resize_corner_size = 8.0;
        v.clip_rect_margin = 4.0;
        v.button_frame = true;
        v.collapsing_header_frame = true;

        v.widgets.noninteractive.bg_fill = tp.surface_1;
        v.widgets.noninteractive.weak_bg_fill = tp.surface_0;
        v.widgets.noninteractive.bg_stroke =
            Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 180));
        v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, tp.text_secondary);
        v.widgets.noninteractive.corner_radius = cr_widget;
        v.widgets.noninteractive.expansion = 0.0;

        v.widgets.inactive.bg_fill = tp.surface_2;
        v.widgets.inactive.weak_bg_fill = palette::mix_color(tp.surface_1, tp.surface_2, 0.65, 255);
        v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, tp.hairline);
        v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, tp.text_primary);
        v.widgets.inactive.corner_radius = cr_widget;
        v.widgets.inactive.expansion = 0.0;

        v.widgets.hovered.bg_fill = tp.surface_3;
        v.widgets.hovered.weak_bg_fill = palette::mix_color(tp.surface_2, tp.surface_3, 0.65, 255);
        v.widgets.hovered.bg_stroke =
            Stroke::new(1.1_f32, palette::with_alpha(tp.accent_primary, 204));
        v.widgets.hovered.fg_stroke = Stroke::new(1.1_f32, tp.text_primary);
        v.widgets.hovered.corner_radius = cr_widget;
        v.widgets.hovered.expansion = 0.3;

        v.widgets.active.bg_fill = palette::mix_color(tp.surface_2, tp.accent_primary, 0.14, 255);
        v.widgets.active.weak_bg_fill = palette::mix_color(tp.surface_2, tp.accent_primary, 0.10, 255);
        v.widgets.active.bg_stroke = Stroke::new(1.25_f32, tp.accent_primary);
        v.widgets.active.fg_stroke = Stroke::new(1.2_f32, tp.text_primary);
        v.widgets.active.corner_radius = cr_widget;
        v.widgets.active.expansion = 0.0;

        v.widgets.open.bg_fill = tp.surface_2;
        v.widgets.open.weak_bg_fill = tp.surface_1;
        v.widgets.open.bg_stroke =
            Stroke::new(1.1_f32, palette::with_alpha(tp.accent_secondary, 204));
        v.widgets.open.fg_stroke = Stroke::new(1.0_f32, tp.text_primary);
        v.widgets.open.corner_radius = cr_widget;
        v.widgets.open.expansion = 0.0;

        return v;
    }

    let mut v = Visuals::dark();
    v.dark_mode = true;
    v.override_text_color = Some(tp.text_primary);
    v.panel_fill = tp.surface_0;
    v.window_fill = tp.surface_1;
    v.faint_bg_color = tp.surface_2;
    v.extreme_bg_color = tp.bg_input;
    v.code_bg_color = tp.code_bg;
    v.hyperlink_color = tp.accent_primary;
    v.warn_fg_color = tp.semantic_warn;
    v.error_fg_color = tp.semantic_err;

    v.selection.bg_fill = palette::mix_color(tp.surface_2, tp.accent_primary, 0.28, 152);
    v.selection.stroke = Stroke::new(1.0_f32, palette::with_alpha(tp.accent_primary, 198));

    v.window_corner_radius = cr_win;
    v.window_stroke = Stroke::new(1.0_f32, tp.hairline);
    v.menu_corner_radius = cr_widget;
    v.window_shadow = Shadow {
        offset: [0, 10],
        blur: 28,
        spread: 0,
        color: Color32::from_rgba_unmultiplied(0x01, 0x04, 0x0A, 0xAE),
    };
    v.popup_shadow = Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: Color32::from_rgba_unmultiplied(0x01, 0x04, 0x0A, 0xA0),
    };
    v.text_cursor.stroke = Stroke::new(1.5_f32, tp.accent_primary);
    v.resize_corner_size = 8.0;
    v.clip_rect_margin = 4.0;
    v.button_frame = true;
    v.collapsing_header_frame = true;

    v.widgets.noninteractive.bg_fill = tp.surface_1;
    v.widgets.noninteractive.weak_bg_fill = tp.bg_input;
    v.widgets.noninteractive.bg_stroke =
        Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 148));
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, tp.text_secondary);
    v.widgets.noninteractive.corner_radius = cr_widget;
    v.widgets.noninteractive.expansion = 0.0;

    v.widgets.inactive.bg_fill = tp.surface_2;
    v.widgets.inactive.weak_bg_fill = palette::mix_color(tp.surface_1, tp.surface_2, 0.72, 255);
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, tp.hairline);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, tp.text_primary);
    v.widgets.inactive.corner_radius = cr_widget;
    v.widgets.inactive.expansion = 0.0;

    v.widgets.hovered.bg_fill = tp.surface_3;
    v.widgets.hovered.weak_bg_fill = palette::mix_color(tp.surface_2, tp.surface_3, 0.72, 255);
    v.widgets.hovered.bg_stroke =
        Stroke::new(1.1_f32, palette::with_alpha(tp.accent_primary, 204));
    v.widgets.hovered.fg_stroke = Stroke::new(1.1_f32, tp.text_primary);
    v.widgets.hovered.corner_radius = cr_widget;
    v.widgets.hovered.expansion = 0.3;

    v.widgets.active.bg_fill = tp.surface_4;
    v.widgets.active.weak_bg_fill = tp.surface_3;
    v.widgets.active.bg_stroke = Stroke::new(1.25_f32, tp.accent_primary);
    v.widgets.active.fg_stroke = Stroke::new(1.2_f32, tp.text_primary);
    v.widgets.active.corner_radius = cr_widget;
    v.widgets.active.expansion = 0.0;

    v.widgets.open.bg_fill = tp.surface_3;
    v.widgets.open.weak_bg_fill = tp.surface_2;
    v.widgets.open.bg_stroke =
        Stroke::new(1.1_f32, palette::with_alpha(tp.accent_secondary, 204));
    v.widgets.open.fg_stroke = Stroke::new(1.0_f32, tp.text_primary);
    v.widgets.open.corner_radius = cr_widget;
    v.widgets.open.expansion = 0.0;

    v
}

const FONT_FAMILIES_READY_KEY: &str = "as_v22_custom_font_families_ready";
const FONT_FAMILIES_ACTIVE_KEY: &str = "as_v22_custom_font_families_active";

/// 确保 `FontFamily::Name("Bold")` 与 `FontFamily::Name("Serif")` 在任意 `egui::Context`
/// （含未显式调用 `install_cjk_fonts` 的无头渲染测试上下文）中均已安全绑定，杜绝 panic。
pub fn ensure_custom_font_families(ctx: &egui::Context) {
    let id = egui::Id::new(FONT_FAMILIES_READY_KEY);
    let already = ctx.data(|d| d.get_temp::<bool>(id).unwrap_or(false));
    if already {
        return;
    }
    let mut defs = FontDefinitions::default();
    let prop_chain = defs
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    defs.families.insert(font_family_bold(), prop_chain.clone());
    defs.families.insert(font_family_serif(), prop_chain);
    ctx.set_fonts(defs);
    ctx.data_mut(|d| d.insert_temp(id, true));
}

/// 在当前帧中安全解析真 Bold 字体族：
/// 仅当当前 `egui::Context` 已实际生效 `"Bold"` 字体族时返回 `font_family_bold()`，
/// 否则无感回退 `FontFamily::Proportional`（零 panic，兼容任意未初始化主题的无头测试上下文）。
#[inline]
pub fn bold_family_for(ctx: &egui::Context) -> FontFamily {
    let active_id = egui::Id::new(FONT_FAMILIES_ACTIVE_KEY);
    if ctx.data(|d| d.get_temp::<bool>(active_id).unwrap_or(false)) {
        return font_family_bold();
    }
    let ready_id = egui::Id::new(FONT_FAMILIES_READY_KEY);
    if ctx.data(|d| d.get_temp::<bool>(ready_id).unwrap_or(false))
        && ctx.fonts(|f| f.families().iter().any(|fam| *fam == font_family_bold()))
    {
        ctx.data_mut(|d| d.insert_temp(active_id, true));
        return font_family_bold();
    }
    FontFamily::Proportional
}

/// 在当前帧中安全解析展示衬线字体族：未注册时自动回退 `FontFamily::Proportional`。
#[inline]
pub fn serif_family_for(ctx: &egui::Context) -> FontFamily {
    let active_id = egui::Id::new(FONT_FAMILIES_ACTIVE_KEY);
    if ctx.data(|d| d.get_temp::<bool>(active_id).unwrap_or(false)) {
        return font_family_serif();
    }
    let ready_id = egui::Id::new(FONT_FAMILIES_READY_KEY);
    if ctx.data(|d| d.get_temp::<bool>(ready_id).unwrap_or(false))
        && ctx.fonts(|f| f.families().iter().any(|fam| *fam == font_family_serif()))
    {
        ctx.data_mut(|d| d.insert_temp(active_id, true));
        return font_family_serif();
    }
    FontFamily::Proportional
}

pub fn apply_theme_for(ctx: &egui::Context, theme: ThemeId) {
    ensure_custom_font_families(ctx);
    set_active_theme(theme);
    let mut style = Style::default();
    style.visuals = build_visuals_for(theme);

    // 严格对齐 6 档 Type Scale + 真 Bold 标题
    style.text_styles.insert(
        TextStyle::Heading,
        FontId::new(type_scale::TITLE, font_family_bold()),
    );
    style
        .text_styles
        .insert(TextStyle::Body, FontId::proportional(type_scale::BODY));
    style
        .text_styles
        .insert(TextStyle::Button, FontId::proportional(type_scale::CAPTION));
    style
        .text_styles
        .insert(TextStyle::Small, FontId::proportional(type_scale::MICRO));
    style
        .text_styles
        .insert(TextStyle::Monospace, FontId::monospace(type_scale::CAPTION));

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

fn load_first_valid_font(candidates: &[PathBuf]) -> Option<(String, Vec<u8>)> {
    for path in candidates {
        if let Ok(bytes) = fs::read(path) {
            if bytes.len() > 16 * 1024 {
                let name = path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("system-font")
                    .to_string();
                return Some((name, bytes));
            }
        }
    }
    None
}

/// 构造三阶排印骨相 `egui::FontDefinitions`：
/// - `Proportional`：常规体 CJK（优先 MiSans / HarmonyOS Sans / msyh.ttc），注册键 `"system_cjk"`；
/// - `FontFamily::Name("Bold")`：真 Bold 字重（msyhbd.ttc / MiSans-Bold 等），缺失时自动回退常规体；
/// - `Monospace`：等宽代码/遥测字体（CascadiaMono / JetBrainsMono / consola.ttf）+ `"system_cjk"` 中文无方块回退；
/// - `FontFamily::Name("Serif")`：展示衬线体（思源宋体 / STSong / simsun.ttc）+ `"system_cjk"` 回退。
pub fn build_cjk_font_definitions() -> (FontDefinitions, FontLoadReport) {
    let mut fonts = FontDefinitions::default();
    let regular_candidates = discover_cjk_font_paths();
    let bold_candidates = discover_bold_cjk_font_paths();
    let mono_candidates = discover_mono_font_paths();
    let serif_candidates = discover_serif_font_paths();

    let mut report = FontLoadReport {
        loaded: false,
        font_name: None,
        bytes: 0,
        candidates_found: regular_candidates.len(),
        bold_font_name: None,
        mono_font_name: None,
        serif_font_name: None,
    };

    // 1. 常规体 CJK（注册为 "system_cjk"）
    let mut has_regular = false;
    if let Some((name, bytes)) = load_first_valid_font(&regular_candidates) {
        report.loaded = true;
        report.bytes = bytes.len();
        report.font_name = Some(name);
        has_regular = true;

        let key = "system_cjk".to_string();
        fonts
            .font_data
            .insert(key.clone(), Arc::new(FontData::from_owned(bytes)));
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, key.clone());
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .push(key);
    }

    // 2. 等宽代码/遥测字体（置于 Monospace 首项，后跟 "system_cjk" 保证中英文俱佳）
    if let Some((name, bytes)) = load_first_valid_font(&mono_candidates) {
        report.mono_font_name = Some(name);
        let key = "system_mono".to_string();
        fonts
            .font_data
            .insert(key.clone(), Arc::new(FontData::from_owned(bytes)));
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .insert(0, key);
    }

    // 3. 真 Bold 字体族（FontFamily::Name("Bold")）
    let mut bold_chain = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    if let Some((name, bytes)) = load_first_valid_font(&bold_candidates) {
        report.bold_font_name = Some(name);
        let key = "system_cjk_bold".to_string();
        fonts
            .font_data
            .insert(key.clone(), Arc::new(FontData::from_owned(bytes)));
        bold_chain.insert(0, key);
    }
    fonts.families.insert(font_family_bold(), bold_chain);

    // 4. 展示衬线字体族（FontFamily::Name("Serif")）
    let mut serif_chain = Vec::new();
    if let Some((name, bytes)) = load_first_valid_font(&serif_candidates) {
        report.serif_font_name = Some(name);
        let key = "system_serif".to_string();
        fonts
            .font_data
            .insert(key.clone(), Arc::new(FontData::from_owned(bytes)));
        serif_chain.push(key);
    }
    if has_regular {
        serif_chain.push("system_cjk".to_string());
    }
    if let Some(prop) = fonts.families.get(&FontFamily::Proportional) {
        for k in prop {
            if !serif_chain.contains(k) {
                serif_chain.push(k.clone());
            }
        }
    }
    fonts.families.insert(font_family_serif(), serif_chain);

    (fonts, report)
}

pub fn install_cjk_fonts(ctx: &egui::Context) -> FontLoadReport {
    let (fonts, report) = build_cjk_font_definitions();
    ctx.set_fonts(fonts);
    ctx.data_mut(|d| d.insert_temp(egui::Id::new(FONT_FAMILIES_READY_KEY), true));
    report
}

/// 主题自适应玻璃卡片容器（自动跟随一母多相四界色板与切角圆角语义）。
pub fn glass_card_frame(accent: Option<Color32>) -> Frame {
    let tp = active_palette();
    let stroke_color = accent
        .map(|c| palette::with_alpha(c, if tp.is_light { 128 } else { 104 }))
        .unwrap_or(tp.hairline);
    let fill = accent
        .map(|c| {
            palette::mix_color(
                tp.surface_1,
                c,
                if tp.is_light { 0.04 } else { 0.055 },
                if tp.is_light { 244 } else { 234 },
            )
        })
        .unwrap_or(tp.bg_glass_strong);
    let cr = CornerRadius::same(if tp.use_chamfer { 4 } else { 14 });
    Frame::NONE
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, stroke_color))
        .corner_radius(cr)
        .inner_margin(Margin::same(15))
}

/// 渲染语义状态徽章胶囊（全主题对比度自适应）。
pub fn status_pill(ui: &mut egui::Ui, text: &str, color: Color32) {
    let tp = active_palette();
    let bg = palette::mix_color(
        tp.surface_1,
        color,
        if tp.is_light { 0.10 } else { 0.14 },
        if tp.is_light { 238 } else { 218 },
    );
    let border = palette::with_alpha(color, if tp.is_light { 138 } else { 118 });
    let cr = CornerRadius::same(if tp.use_chamfer { 4 } else { 20 });
    Frame::NONE
        .fill(bg)
        .stroke(Stroke::new(1.0_f32, border))
        .corner_radius(cr)
        .inner_margin(Margin::symmetric(10, 3))
        .show(ui, |ui| {
            let fam = bold_family_for(ui.ctx());
            ui.label(
                egui::RichText::new(text)
                    .font(FontId::new(type_scale::MICRO, fam))
                    .color(color),
            );
        });
}

/// 渲染 KPI 磁贴（严格对齐 6 档排印与真 Bold 字重）。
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
                    .size(type_scale::MICRO)
                    .color(tp.text_muted),
            );
            ui.add_space(4.0);
            let fam = bold_family_for(ui.ctx());
            ui.label(
                egui::RichText::new(value)
                    .font(FontId::new(type_scale::TITLE, fam))
                    .color(accent),
            );
            ui.add_space(3.0);
            ui.label(
                egui::RichText::new(subtitle)
                    .size(type_scale::MICRO)
                    .color(tp.text_secondary),
            );
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wcag_gate_all_four_themes_all_semantic_tokens_pass() {
        if let Err(violations) = verify_all_themes_wcag_compliance() {
            panic!(
                "WCAG 2.1 contrast gate failed with {} violations:\n{}",
                violations.len(),
                violations.join("\n")
            );
        }
    }

    #[test]
    fn theme_id_backward_compatible_serde_and_from_str() {
        let cases: &[(&str, ThemeId)] = &[
            ("\"yanqing_obsidian\"", ThemeId::AstralLiquidGlass),
            ("\"yanqing-obsidian\"", ThemeId::AstralLiquidGlass),
            ("\"moonlight_glass\"", ThemeId::AstralLiquidGlass),
            ("\"moonlight-glass\"", ThemeId::AstralLiquidGlass),
            ("\"astral-liquid-glass\"", ThemeId::AstralLiquidGlass),
            ("\"celadon_light\"", ThemeId::NeoCeladonEditorial),
            ("\"celadon-light\"", ThemeId::NeoCeladonEditorial),
            ("\"neo-celadon-editorial\"", ThemeId::NeoCeladonEditorial),
            ("\"kinetic_monolith\"", ThemeId::KineticMonolith),
            ("\"kinetic-monolith\"", ThemeId::KineticMonolith),
            ("\"deepseek_whale\"", ThemeId::DeepSeekWhale),
            ("\"deepseek-whale\"", ThemeId::DeepSeekWhale),
        ];
        for &(json_str, expected) in cases {
            let parsed: ThemeId = serde_json::from_str(json_str)
                .unwrap_or_else(|e| panic!("failed to deserialize {json_str}: {e}"));
            assert_eq!(parsed, expected, "serde mismatch for {json_str}");
        }

        assert_eq!(ThemeId::from_str_id("yanqing_obsidian"), ThemeId::AstralLiquidGlass);
        assert_eq!(ThemeId::from_str_id("moonlight_glass"), ThemeId::AstralLiquidGlass);
        assert_eq!(ThemeId::from_str_id("celadon_light"), ThemeId::NeoCeladonEditorial);
        assert_eq!(ThemeId::from_str_id("deepseek_whale"), ThemeId::DeepSeekWhale);
        assert_eq!(ThemeId::from_str_id("kinetic_monolith"), ThemeId::KineticMonolith);
    }

    #[test]
    fn font_definitions_register_bold_mono_and_serif_families() {
        let (defs, rep) = build_cjk_font_definitions();
        assert!(rep.loaded);
        assert!(defs.families.contains_key(&font_family_bold()));
        assert!(defs.families.contains_key(&font_family_serif()));
        assert!(
            !defs.families[&font_family_bold()].is_empty(),
            "Bold family must have fallback chain"
        );
        assert!(
            !defs.families[&font_family_serif()].is_empty(),
            "Serif family must have fallback chain"
        );
    }

    #[test]
    fn kinetic_monolith_has_chamfer_and_celadon_is_light() {
        let mono = ThemeId::KineticMonolith.palette();
        assert!(mono.use_chamfer);
        assert!(mono.chamfer_px > 0.0);
        assert!(!mono.is_light);

        let cel = ThemeId::NeoCeladonEditorial.palette();
        assert!(cel.is_light);
        assert!(!cel.use_chamfer);
    }
}
