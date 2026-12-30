//! AgentSoulNative v3.0「十六旗舰」设计系统单一真相源 (Design Token SSOT)、5 轴主题定制底座与三阶排印骨相。
//!
//! 旗舰皮肤矩阵。默认主题为 `IonTide`，旧版主题编号与偏好均保留。
//! - `17` `IonTide`（ION · 月蝶星潮）深海、冰青、星金与月蝶礼裙。
//! - `04` `AbyssalBiolume`（深海鲸歌 · 生物荧光）：海渊深蓝阶梯 + 荧光青/电光蓝 + 鎏金贝壳；
//! - `01` `ObsidianPrism`（玄曜棱镜 · 终末仪轨）：零偏色碳黑 + 翡翠棱镜青 + 45° 非对称精密斜切角；
//! - `02` `SpatialAstralStudy`（星穹液璃书房）：星夜深空阶梯 + 冰蝶蓝/星纱紫 + 20px 液态折射玻璃与居中悬浮灵动岛；
//! - `03` `NeoCeladonEditorial`（天青宋韵宣纸，白昼）：暖宣纸 + 0.5px 乌丝栏细墨线 + 松烟墨 + 汝窑青瓷 + 朱砂篆印；
//! - `08` `SunlitConservatory`（白昼温室 · 建筑手账，白昼）：暖奶油活页纸 + 燕尾彩色书签索引 + 深鼠尾草绿；
//! - `09` `AstrolabeLattice`（星象仪轨 · 量子天文台）：皇家深靛 + 6px 菱形切角 + 香槟星金外框与内缩双细线；
//! - `10` `GoldenDuskStudy`（暖暮书斋 · 黄昏电车）：暖烟紫红磨砂玻璃 + 落日橘金琥珀 + 暖金声波微谱；
//! - `11` `GeminiStarcat`（Gemini 星语猫娘 · Starcat）：深午夜蓝星穹 + 异色瞳星辉金×蔷薇粉 + 极光双细线；
//! - `12` `P3rReload`（午夜电青 · P3R Reload）：深钴午夜 `#050C1F` + 冰电青 `#49E6FF` + 绯红印记 `#E11D48` + 锐利战术斜切；
//! - `13` `HorizonPorcelain`（视界瓷白 · Horizon Porcelain，白昼）：瓷白晴空液态玻璃 + 深渊钴蓝水墨 + 悬浮灵动岛与内棱镜高光；
//! - `14` `HorizonVoid`（事件视界 · Horizon Void）：深空黑洞暗色液态玻璃 + 极光星环青紫强调 + 光学内棱镜高光。
//!
//! 所有旧版配置名（`yanqing_obsidian` / `moonlight_glass` / `celadon_light` / `deepseek_whale` / `kinetic_monolith` / `astral-liquid-glass` 等）
//! 均通过 `serde(alias)`、旧关联常量别名与 `ThemeId::from_str_id` 100% 向后兼容无缝反序列化。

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
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering};

use std::sync::{Arc, OnceLock, RwLock};

/// 严格收口的 8 档 ION v2.0 排印字号阶梯（全局小字下限抬升至 11.5px，舒适正文 14–15px，彻底消灭蚂蚁字）。
#[allow(dead_code)]
pub mod type_scale {
    pub const MICRO: f32 = 11.5;
    pub const EYEBROW_MONO: f32 = 12.0;
    pub const CAPTION: f32 = 12.5;
    pub const BODY: f32 = 14.0;
    pub const READING_BODY: f32 = 15.0;
    pub const SUBTITLE: f32 = 16.0;
    pub const TITLE: f32 = 20.0;
    pub const HERO: f32 = 26.0;
    pub const HERO_GREETING: f32 = 36.0;
}

/// 真 Bold 字重字体族名（供 Markdown `**加粗**`、标题与关键指标使用）。
pub const FONT_FAMILY_BOLD: &str = "Bold";
/// 展示衬线字体族名（供宋韵宣纸与温室手账标题引文使用）。
pub const FONT_FAMILY_SERIF: &str = "Serif";

#[inline]
pub fn font_family_bold() -> FontFamily {
    FontFamily::Name(FONT_FAMILY_BOLD.into())
}

#[inline]
pub fn font_family_serif() -> FontFamily {
    FontFamily::Name(FONT_FAMILY_SERIF.into())
}

/// 零锁排印字号缩放缓存（与 `ThemeOverrides::font_scale` 同步，供 `scaled_px` 每帧高频读取）。
static ACTIVE_FONT_SCALE: AtomicU32 = AtomicU32::new(1.0_f32.to_bits());
/// 零锁动效模式缓存（0=Full, 1=Reduced, 2=Off，供 `ui_motion` / `stage` 每帧零锁读取）。
static ACTIVE_MOTION_MODE: AtomicU8 = AtomicU8::new(0);
/// 零锁纯白极简低功耗模式标志（开启时物理禁止加载 `.microrig` / 2K-4K 壁纸 / GLSL 着色器并强制 `MotionMode::Off`）。
static ACTIVE_LOW_POWER_LITE_MODE: AtomicBool = AtomicBool::new(false);

/// 8+ 档语义排印角色（全仓统一经 `scaled_px` 响应 0.85x–1.35x 缩放，保留旧变体向后兼容）。
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FontRole {
    /// 36.0px * scale（首页诗意问候主标题，ION/纸墨家族走 Serif，战术类走 Bold）
    HeroGreeting,
    /// 26.0px * scale（Hero / KPI 大数字）
    Display,
    /// 20.0px * scale（页头主标题，ION 无框与纸墨家族自动走 Serif，战术类走 Bold）
    Title,
    /// 16.0px * scale（分区 / 弹窗标题，Bold）
    Subtitle,
    /// 15.0px * scale（长对话 / 记忆阅读专栏正文，Proportional，推荐行高 1.85）
    ReadingBody,
    /// 14.0px * scale（舒适正文，Proportional）
    Body,
    /// 12.5px * scale（按钮 / 次级说明，Proportional）
    Caption,
    /// 12.0px * scale（眉标 / 时间戳 / 遥测指标，Monospace tabular-nums）
    EyebrowMono,
    /// 12.0px * scale（代码 / 遥测 / 延迟数字，Monospace）
    Mono,
    /// 11.5px * scale（徽章 / 键帽 / 注脚，受下限 11.5px 保护）
    Micro,
}

#[inline]
pub fn font_scale() -> f32 {
    let raw = f32::from_bits(ACTIVE_FONT_SCALE.load(Ordering::Relaxed));
    if raw.is_finite() {
        raw.clamp(0.85, 1.35)
    } else {
        1.0
    }
}

#[inline]
pub fn scaled_px(base_px: f32) -> f32 {
    // 11.5px 硬地板：任何 font_scale（含 0.85x）都不得跌破 MICRO，彻底消灭蛛丝字。
    (base_px * font_scale()).max(type_scale::MICRO).min(52.0)
}

#[allow(dead_code)]
pub fn font_id(ctx: &egui::Context, role: FontRole) -> FontId {
    let tp = active_palette();
    // 仅由家系语义决定衬线标题，浅色战术主题不再被 `is_light` 强套衬线。
    let prefers_serif = tp.archetype().prefers_serif_headings();
    match role {
        FontRole::HeroGreeting => FontId::new(
            scaled_px(type_scale::HERO_GREETING),
            if prefers_serif {
                serif_family_for(ctx)
            } else {
                bold_family_for(ctx)
            },
        ),
        FontRole::Display => {
            let ready = ctx.data(|d| {
                d.get_temp::<bool>(egui::Id::new(FONT_FAMILIES_READY_KEY))
                    .unwrap_or(false)
            });
            let fam = if ready {
                let disp = crate::theme_runtime_v11::display_font_family(ctx);
                if matches!(disp, FontFamily::Proportional) {
                    if prefers_serif {
                        serif_family_for(ctx)
                    } else {
                        bold_family_for(ctx)
                    }
                } else {
                    disp
                }
            } else if prefers_serif {
                serif_family_for(ctx)
            } else {
                bold_family_for(ctx)
            };
            FontId::new(scaled_px(type_scale::HERO), fam)
        }
        FontRole::Title => FontId::new(
            scaled_px(type_scale::TITLE),
            if prefers_serif {
                serif_family_for(ctx)
            } else {
                bold_family_for(ctx)
            },
        ),
        FontRole::Subtitle => FontId::new(scaled_px(type_scale::SUBTITLE), bold_family_for(ctx)),
        FontRole::ReadingBody => FontId::proportional(scaled_px(type_scale::READING_BODY)),
        FontRole::Body => FontId::proportional(scaled_px(type_scale::BODY)),
        FontRole::Caption => FontId::proportional(scaled_px(type_scale::CAPTION)),
        FontRole::EyebrowMono => FontId::monospace(scaled_px(type_scale::EYEBROW_MONO)),
        FontRole::Mono => FontId::monospace(scaled_px(12.0)),
        FontRole::Micro => FontId::proportional(scaled_px(type_scale::MICRO)),
    }
}

/// ION Style v2.0 三档玻璃密度（与空间层级 `SurfaceRole` 解耦，严守墨水明度成对标定）。
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GlassDensityTier {
    /// 氛围外舱（顶栏灵动岛 / 左轨 / 首页输入舱 / 右下角标牌）：暗 `0.62/0.44`，亮 `0.72/0.54`
    #[default]
    Ambient,
    /// 表列与观察页（记忆 / 协作 / 自动化 / 扩展 / 治理）：暗 `0.78/0.66`，亮 `0.84/0.74`
    Table,
    /// 密集表单与 L2 模态主体（设置 / 供应商 / 主题定制 / 权限抽屉）：暗 `0.88/0.80`，亮 `0.92/0.86`
    DenseForm,
}

/// 每一档玻璃密度的精确光学参数包（供 `soul_gfx` 与面板构面消费）。
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlassDensitySpec {
    pub shell_alpha: u8,
    pub sub_alpha: u8,
    pub blur_mix: f32,
    pub max_refraction: f32,
    pub border_alpha: u8,
    pub glass_gloss: f32,
}

#[allow(dead_code)]
impl GlassDensityTier {
    #[inline]
    pub const fn spec(self, is_light: bool) -> GlassDensitySpec {
        match (self, is_light) {
            (Self::Ambient, false) => GlassDensitySpec {
                shell_alpha: 158,
                sub_alpha: 112,
                blur_mix: 0.46,
                max_refraction: 0.052,
                border_alpha: 37,
                glass_gloss: 0.85,
            },
            (Self::Ambient, true) => GlassDensitySpec {
                shell_alpha: 184,
                sub_alpha: 138,
                blur_mix: 0.36,
                max_refraction: 0.045,
                border_alpha: 61,
                glass_gloss: 0.72,
            },
            (Self::Table, false) => GlassDensitySpec {
                shell_alpha: 199,
                sub_alpha: 168,
                blur_mix: 0.28,
                max_refraction: 0.030,
                border_alpha: 46,
                glass_gloss: 0.55,
            },
            (Self::Table, true) => GlassDensitySpec {
                shell_alpha: 214,
                sub_alpha: 189,
                blur_mix: 0.20,
                max_refraction: 0.025,
                border_alpha: 71,
                glass_gloss: 0.48,
            },
            (Self::DenseForm, false) => GlassDensitySpec {
                shell_alpha: 224,
                sub_alpha: 204,
                blur_mix: 0.14,
                max_refraction: 0.0,
                border_alpha: 56,
                glass_gloss: 0.35,
            },
            (Self::DenseForm, true) => GlassDensitySpec {
                shell_alpha: 235,
                sub_alpha: 219,
                blur_mix: 0.10,
                max_refraction: 0.0,
                border_alpha: 82,
                glass_gloss: 0.28,
            },
        }
    }

    /// 返回当前主题在指定密度档下的 `(fill_rgba, border_rgba)` 成对颜色。
    #[inline]
    pub fn surface_colors(
        self,
        tp: &ThemePalette,
        is_sub_surface: bool,
    ) -> (Color32, Color32) {
        let s = self.spec(tp.is_light);
        let fill_base = if is_sub_surface {
            tp.surface_2
        } else {
            tp.surface_1
        };
        let fill_alpha = if tp.archetype().is_editorial_paper() || is_low_power_lite_mode() {
            255
        } else if is_sub_surface {
            s.sub_alpha
        } else {
            s.shell_alpha
        };
        let border_base = if tp.is_light {
            tp.hairline
        } else {
            tp.border_glass
        };
        (
            palette::with_alpha(fill_base, fill_alpha),
            palette::with_alpha(border_base, s.border_alpha),
        )
    }
}

/// 16 套主题的 4 大家族骨相分类：共享零穿帮光学基线，同时绝不洗白各自鲜明个性。
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ThemeArchetype {
    /// A. 原生无框 ION v2.0（IonTide / SpatialAstralStudy / HorizonPorcelain / HorizonVoid）
    IonFrameless,
    /// B. 强角色战术骨架 × 零穿帮玻璃（P3rReload / EndfieldIndustrial / ObsidianPrism / GeminiStarcat）
    CharacterTactical,
    /// C. 氛围玻璃书斋（AbyssalBiolume / AstrolabeLattice / GoldenDuskStudy）
    AtmosphericGlass,
    /// D. 纸墨书卷 / AAA 护眼阅读（WeaveLinenDay / WeaveIndigoNight / NeoCeladonEditorial / SunlitConservatory / TideLetterR2）
    EditorialPaper,
}

#[allow(dead_code)]
impl ThemeArchetype {
    /// 是否对主标题与首页问候优先启用展示衬线（`Noto Serif SC` / 静态宋体）。
    #[inline]
    pub const fn prefers_serif_headings(self) -> bool {
        matches!(self, Self::IonFrameless | Self::EditorialPaper)
    }

    /// 原生是否采用液态玻璃外舱。
    #[inline]
    pub const fn uses_native_glass(self) -> bool {
        matches!(self, Self::IonFrameless | Self::AtmosphericGlass)
    }

    /// 是否为纯净纸墨护眼家族（默认 `blur_mix = 0.0`）。
    #[inline]
    pub const fn is_editorial_paper(self) -> bool {
        matches!(self, Self::EditorialPaper)
    }

    /// ION Style v3.0：是否强制零模糊/零折射（纯净纸墨家族与工业战术 HUD 基底）。
    #[inline]
    pub const fn uses_zero_blur(self) -> bool {
        matches!(self, Self::EditorialPaper)
    }

    /// ION Style v3.0：是否采用纯透明度水墨渐显（无位移、k=180, zeta=1.08）。
    #[inline]
    pub const fn uses_opacity_only_transition(self) -> bool {
        matches!(self, Self::EditorialPaper)
    }

    /// ION Style v3.0 四大家族中文建筑方言标签。
    #[inline]
    pub const fn dialect_label_zh(self) -> &'static str {
        match self {
            Self::IonFrameless => "A · ION 液态无框玻璃",
            Self::CharacterTactical => "B · 战术机能骨架",
            Self::AtmosphericGlass => "C · 氛围磨砂书斋",
            Self::EditorialPaper => "D · 零模糊宣纸墨韵",
        }
    }
}

/// 十六旗舰主题专属舞台视觉仪轨风格枚举（驱动 `soul_gfx::stage_widgets`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StageWidgetStyle {
    /// 04 深海鲸歌：实时声呐波形 + 80K 三水位深度标尺
    AbyssalSonarGauge,
    /// 01 玄曜棱镜：六边形棱镜核芯 + 45° 折线拓扑连接器
    PrismHexTopology,
    /// 02 星穹液璃：液态星环微光与悬浮灵动岛
    SpatialAstralHalo,
    /// 03 天青宋韵：0.5px 乌丝栏细墨线 + 朱砂篆印章框
    CeladonCinnabarSeal,
    /// 08 白昼温室：右上燕尾彩色书签索引
    SunlitSwallowtailBookmark,
    /// 09 星象仪轨：0.75px 黄铜浑天星象细弧与星座连线
    AstrolabeBrassArcs,
    /// 10 暖暮书斋：落日暖金音频微频谱柱阵
    GoldenDuskSpectrum,
    /// 11 Gemini 星语猫娘：异色瞳双星轨 + 四芒星徽 + 极光弧
    StarcatConstellation,
    /// 12 午夜电青 · P3R Reload：锐利电青与绯红战术斜切刻度微标
    P3rTacticalSlash,
    /// 13 / 14 HORIZON 视界瓷白 & 事件视界：引力透镜黑洞光子环与戴森轨道细弧
    HorizonEventHorizon,
    /// 16 终末纪元 · Endfield：静态低对比度分段电平条 + 工业斜纹微角饰
    EndfieldTelemetry,
}

/// AgentSoulNative 旗舰主题枚举（新安装默认使用 ION · 月蝶星潮，100% 向后兼容旧版 JSON 配置名）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ThemeId {
    /// 04 · 深海鲸歌 · 生物荧光（开源大肥鱼主场）
    #[serde(
        rename = "abyssal-biolume",
        alias = "abyssal_biolume",
        alias = "AbyssalBiolume",
        alias = "abyssal-whale-song",
        alias = "deepseek-whale",
        alias = "deepseek_whale",
        alias = "DeepSeekWhale"
    )]
    AbyssalBiolume,

    /// 01 · 玄曜棱镜 · 终末仪轨（极客碳黑 + 非对称 45° 斜切角 + 六边形棱镜核芯）
    #[serde(
        rename = "obsidian-prism",
        alias = "obsidian_prism",
        alias = "ObsidianPrism",
        alias = "kinetic-monolith",
        alias = "kinetic_monolith",
        alias = "KineticMonolith"
    )]
    ObsidianPrism,

    /// 02 · 星穹液璃书房（星夜深空阶梯 + 20px 液态折射玻璃 + 居中悬浮灵动岛）
    #[serde(
        rename = "spatial-astral-study",
        alias = "spatial_astral_study",
        alias = "SpatialAstralStudy",
        alias = "astral-liquid-glass",
        alias = "astral_liquid_glass",
        alias = "AstralLiquidGlass",
        alias = "yanqing-obsidian",
        alias = "yanqing_obsidian",
        alias = "YanqingObsidian",
        alias = "moonlight-glass",
        alias = "moonlight_glass",
        alias = "MoonlightGlass"
    )]
    SpatialAstralStudy,

    /// 03 · 天青宋韵宣纸（白昼宣纸旗舰 + 0.5px 乌丝栏 + 朱砂篆印）
    #[serde(
        rename = "neo-celadon-editorial",
        alias = "neo_celadon_editorial",
        alias = "NeoCeladonEditorial",
        alias = "celadon-light",
        alias = "celadon_light",
        alias = "CeladonLight"
    )]
    NeoCeladonEditorial,

    /// 08 · 白昼温室 · 建筑手账（白昼暖奶油活页纸 + 燕尾彩色书签 + 鼠尾草绿）
    #[serde(
        rename = "sunlit-conservatory",
        alias = "sunlit_conservatory",
        alias = "SunlitConservatory"
    )]
    SunlitConservatory,

    /// 09 · 星象仪轨 · 量子天文台（皇家深靛 + 6px 菱形微切角 + 香槟金双细线框）
    #[serde(
        rename = "astrolabe-lattice",
        alias = "astrolabe_lattice",
        alias = "AstrolabeLattice"
    )]
    AstrolabeLattice,

    /// 10 · 暖暮书斋 · 黄昏电车（暖烟紫红磨砂玻璃 + 落日橘金琥珀 + 暖金音频微谱）
    #[serde(
        rename = "golden-dusk-study",
        alias = "golden_dusk_study",
        alias = "GoldenDuskStudy"
    )]
    GoldenDuskStudy,

    /// 11 · Gemini 星语猫娘 · Starcat（深午夜蓝星穹 + 异色瞳星辉金×蔷薇粉 + 极光双细线）
    #[serde(
        rename = "gemini-starcat",
        alias = "gemini_starcat",
        alias = "GeminiStarcat",
        alias = "starcat"
    )]
    GeminiStarcat,

    /// 12 · P3R ION · P3R Reload（深钴午夜 + 冰电青 + 星穹紫 + 安全明黄 + 绯红印记）
    #[serde(
        rename = "p3r-reload",
        alias = "p3r_reload",
        alias = "P3rReload",
        alias = "p3r",
        alias = "persona3",
        alias = "reload"
    )]
    P3rReload,

    /// 13 · 视界瓷白 · Horizon Porcelain（瓷白晴空液态玻璃 + 悬浮灵动岛 + 光学内棱镜高光）
    #[serde(
        rename = "horizon-porcelain",
        alias = "horizon_porcelain",
        alias = "HorizonPorcelain",
        alias = "horizon",
        alias = "porcelain"
    )]
    HorizonPorcelain,

    /// 14 · 事件视界 · Horizon Void（深空黑洞液态玻璃 + 极光星环青紫强调 + 光学内棱镜高光）
    #[serde(
        rename = "horizon-void",
        alias = "horizon_void",
        alias = "HorizonVoid",
        alias = "event-horizon",
        alias = "blackhole"
    )]
    HorizonVoid,
    /// 潮汐来信 · Tide R2 海岸邮局纸面主题。
    #[serde(
        rename = "tide-letter-r2",
        alias = "tide_letter_r2",
        alias = "TideLetterR2"
    )]
    TideLetterR2,
    /// 16 · 终末纪元 · Endfield（工业协议蓝图：深钛炭黑 + 安全明黄 + 战术青 + 非对称切角）
    #[serde(
        rename = "endfield-industrial",
        alias = "endfield_industrial",
        alias = "EndfieldIndustrial",
        alias = "endfield",
        alias = "arknights-endfield"
    )]
    EndfieldIndustrial,

    /// 17 · 月蝶星潮礼裙，沿用原始六音标识。
    #[serde(rename = "agentsoul-ion", alias = "ion-star-tide", alias = "IonTide")]
    #[default]
    IonTide,

    /// 18 · 暖亚麻昼织 · Weave Linen（JOUSKA 织我白昼纸墨 AAA：#F7F2E8/#FCF9F2 暖亚麻 + #231B15 14.8:1 墨色 + #234B7A 织蓝）
    #[serde(
        rename = "weave-linen-day",
        alias = "weave_linen_day",
        alias = "WeaveLinenDay",
        alias = "weave-day",
        alias = "warm-linen"
    )]
    WeaveLinenDay,

    /// 19 · 深海靛夜织 · Weave Indigo（JOUSKA 织我深夜纸墨 AAA：#0D1522/#142033 深海靛 + #F1EADF 13.9:1 暖白 + #7AB4F5 靛青）
    #[serde(
        rename = "weave-indigo-night",
        alias = "weave_indigo_night",
        alias = "WeaveIndigoNight",
        alias = "weave-night",
        alias = "deep-indigo"
    )]
    WeaveIndigoNight,
}

/// 统一单一真相源 `ThemePalette`：涵盖 5 级表面阶梯、深浅自适应 WCAG 语义色、`decor_*` 非文本装饰色与 `soul-gfx` SDF 材质特征。
#[allow(dead_code)]
#[derive(Debug, Clone, Copy)]
pub struct ThemePalette {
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

    // ── 品牌主辅色阶（全部通过 WCAG 2.1 >= 4.5:1 前景门禁） ───────────────
    pub accent_primary: Color32,
    pub accent_secondary: Color32,
    pub accent_highlight: Color32,
    pub accent_warm: Color32,

    // ── 全套深浅自适应前景语义色槽（全部通过 WCAG 2.1 >= 4.5:1 门禁） ─────
    pub semantic_ok: Color32,
    pub semantic_warn: Color32,
    pub semantic_err: Color32,
    pub semantic_info: Color32,
    pub semantic_accent_soft: Color32,
    pub seal_red: Color32,

    // ── 纯图形装饰色槽（供印章框/燕尾彩色书签/香槟双细线使用，不直接作正文前景） ──
    pub decor_seal: Color32,
    pub decor_bookmark_primary: Color32,
    pub decor_bookmark_secondary: Color32,
    pub decor_double_rim: Color32,

    // ── 代码与排印文字阶 ──────────────────────────────────────────────────
    pub code_bg: Color32,
    pub code_text: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,

    // ── `soul-gfx` SDF 几何、光学折射与环境光特征 ─────────────────────────
    pub is_light: bool,
    pub use_chamfer: bool,
    pub chamfer_px: f32,
    /// 四角 45° 斜切像素 `[top_left, top_right, bottom_right, bottom_left]`
    pub chamfer_corners: [f32; 4],
    /// 非切角主题的标准卡片圆角半径（如 02 液璃 20px / 03 宣纸 6px / 08 手账 12px）
    pub card_radius: f32,
    /// 外描边线宽（如 03 乌丝栏 0.6px / 常规 1.0px）
    pub border_width: f32,
    /// 内缩双细线间距（如 09 星象仪轨 3.5px 香槟金双线框；0.0 表示关闭）
    pub double_border_inset: f32,
    /// L1/L2 Dual-Kawase 毛玻璃折射采样混合强度 (`0.0..=0.65`)
    pub glass_refraction: f32,
    /// 屏幕空间高频光学微噪点幅度（默认 `0.03` 即 3%）
    pub noise_amount: f32,
    /// 是否启用 VisionOS 居中悬浮灵动岛顶栏 Chrome（`02 SpatialAstralStudy` 专属）
    pub floating_island_chrome: bool,
    pub ambient_mult: [f32; 3],
    pub ambient_screen: [f32; 3],
}

#[allow(dead_code)]
impl ThemePalette {
    /// 当前调色板归属的 4 大家族骨相分类。
    #[inline]
    pub const fn archetype(&self) -> ThemeArchetype {
        self.id.archetype()
    }

    /// ION Style v3.0：是否强制零模糊/零折射渲染。
    #[inline]
    pub const fn uses_zero_blur(&self) -> bool {
        self.archetype().uses_zero_blur() || self.glass_refraction <= 0.001
    }

    /// `EndfieldIndustrial` 专属 24px 工业微栅格与 `[2, 14, 2, 14]` 斜切标记。
    #[inline]
    pub const fn uses_24px_microgrid(&self) -> bool {
        matches!(self.id, ThemeId::EndfieldIndustrial)
    }

    /// `P3rReload` 专属斜向钴蓝转场 wipe（仅在切换瞬间绘制）。
    #[inline]
    pub const fn uses_cobalt_wipe(&self) -> bool {
        matches!(self.id, ThemeId::P3rReload)
    }

    /// ION Style v3.0 `derivedTokenOverrides`：
    /// `p3r-reload.strokeStrong = #4C74B7` 严格限定仅作用于 `surface0-2` 基础层级描边；
    /// `surface3-4` 与其他主题保持原有 `hairline` 语义，绝不全局染蓝。
    #[inline]
    pub const fn surface_layer_stroke(&self, surface_level: u8) -> Color32 {
        if matches!(self.id, ThemeId::P3rReload) && surface_level <= 2 {
            Color32::from_rgb(0x4C, 0x74, 0xB7)
        } else {
            self.hairline
        }
    }
}

/// 面向渲染管线与皮肤画廊的完整 `ThemeSpec` 描述体。
#[allow(dead_code)]
#[derive(Debug, Clone, Copy)]
pub struct ThemeSpec {
    pub id: ThemeId,
    pub code_num: &'static str,
    pub slug: &'static str,
    pub display_name: &'static str,
    pub short_label_zh: &'static str,
    pub subtitle: &'static str,
    pub badge_id: &'static str,
    pub widget_style: StageWidgetStyle,
    pub palette: ThemePalette,
}

static ACTIVE_THEME: AtomicU8 = AtomicU8::new(ThemeId::IonTide.slot_index() as u8);

/// Orthogonal desktop shell selection. Theme palettes and artwork remain owned by `ThemeId`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DesktopShellMode {
    #[default]
    Classic,
    TideArc,
}

// The layout ID owns the frame. Deriving the old host prevents mismatched
// atomic reads when switching between Tide R2 and ION.
static ACTIVE_UI_PRESET_KIND: AtomicU8 = AtomicU8::new(0);

pub fn active_ui_preset() -> crate::ui_preset::UiPreset {
    use crate::ui_preset::UiPreset;
    UiPreset::ALL.get(ACTIVE_UI_PRESET_KIND.load(Ordering::Relaxed) as usize)
        .copied().unwrap_or(UiPreset::Classic)
}

pub fn active_desktop_shell_mode() -> DesktopShellMode {
    active_ui_preset().profile().host
}

#[allow(dead_code)]
pub fn set_active_desktop_shell_mode(mode: DesktopShellMode) {
    set_active_ui_preset(crate::ui_preset::UiPreset::from_host(mode));
}

pub fn set_active_ui_preset(preset: crate::ui_preset::UiPreset) {
    ACTIVE_UI_PRESET_KIND.store(preset as u8, Ordering::Relaxed);
}

#[inline]
pub fn active_ui_preset_id() -> &'static str {
    active_ui_preset().profile().id
}

#[allow(dead_code)]
pub fn set_active_ui_preset_id(raw: &str) {
    use crate::ui_preset::UiPreset;
    set_active_ui_preset(UiPreset::parse(raw).unwrap_or(UiPreset::Classic));
}

#[inline]
pub fn is_tide_arc_shell() -> bool {
    active_ui_preset() == crate::ui_preset::UiPreset::TideArc
}

impl ThemeId {
    // ── 100% 向后兼容旧关联常量别名（支持表达式求值与 match 分支模式匹配） ──
    #[allow(non_upper_case_globals, dead_code)]
    pub const DeepSeekWhale: Self = Self::AbyssalBiolume;
    #[allow(non_upper_case_globals, dead_code)]
    pub const KineticMonolith: Self = Self::ObsidianPrism;
    #[allow(non_upper_case_globals, dead_code)]
    pub const AstralLiquidGlass: Self = Self::SpatialAstralStudy;
    #[allow(non_upper_case_globals, dead_code)]
    pub const YanqingObsidian: Self = Self::SpatialAstralStudy;
    #[allow(non_upper_case_globals, dead_code)]
    pub const MoonlightGlass: Self = Self::SpatialAstralStudy;
    #[allow(non_upper_case_globals, dead_code)]
    pub const CeladonLight: Self = Self::NeoCeladonEditorial;

    pub const COUNT: usize = 16;

    pub const ALL: [ThemeId; Self::COUNT] = [
        ThemeId::AbyssalBiolume,
        ThemeId::ObsidianPrism,
        ThemeId::SpatialAstralStudy,
        ThemeId::NeoCeladonEditorial,
        ThemeId::SunlitConservatory,
        ThemeId::AstrolabeLattice,
        ThemeId::GoldenDuskStudy,
        ThemeId::GeminiStarcat,
        ThemeId::P3rReload,
        ThemeId::HorizonPorcelain,
        ThemeId::HorizonVoid,
        ThemeId::TideLetterR2,
        ThemeId::EndfieldIndustrial,
        ThemeId::IonTide,
        ThemeId::WeaveLinenDay,
        ThemeId::WeaveIndigoNight,
    ];

    #[inline]
    pub const fn slot_index(self) -> usize {
        match self {
            ThemeId::AbyssalBiolume => 0,
            ThemeId::ObsidianPrism => 1,
            ThemeId::SpatialAstralStudy => 2,
            ThemeId::NeoCeladonEditorial => 3,
            ThemeId::SunlitConservatory => 4,
            ThemeId::AstrolabeLattice => 5,
            ThemeId::GoldenDuskStudy => 6,
            ThemeId::GeminiStarcat => 7,
            ThemeId::P3rReload => 8,
            ThemeId::HorizonPorcelain => 9,
            ThemeId::HorizonVoid => 10,
            ThemeId::TideLetterR2 => 11,
            ThemeId::EndfieldIndustrial => 12,
            ThemeId::IonTide => 13,
            ThemeId::WeaveLinenDay => 14,
            ThemeId::WeaveIndigoNight => 15,
        }
    }

    #[inline]
    pub fn from_slot_index(code: u8) -> Self {
        match code {
            0 => ThemeId::AbyssalBiolume,
            1 => ThemeId::ObsidianPrism,
            2 => ThemeId::SpatialAstralStudy,
            3 => ThemeId::NeoCeladonEditorial,
            4 => ThemeId::SunlitConservatory,
            5 => ThemeId::AstrolabeLattice,
            6 => ThemeId::GoldenDuskStudy,
            7 => ThemeId::GeminiStarcat,
            8 => ThemeId::P3rReload,
            9 => ThemeId::HorizonPorcelain,
            10 => ThemeId::HorizonVoid,
            11 => ThemeId::TideLetterR2,
            12 => ThemeId::EndfieldIndustrial,
            13 => ThemeId::IonTide,
            14 => ThemeId::WeaveLinenDay,
            15 => ThemeId::WeaveIndigoNight,
            _ => ThemeId::default(),
        }
    }

    #[inline]
    pub fn code_num(self) -> &'static str {
        match self {
            ThemeId::ObsidianPrism => "01",
            ThemeId::SpatialAstralStudy => "02",
            ThemeId::NeoCeladonEditorial => "03",
            ThemeId::AbyssalBiolume => "04",
            ThemeId::SunlitConservatory => "08",
            ThemeId::AstrolabeLattice => "09",
            ThemeId::GoldenDuskStudy => "10",
            ThemeId::GeminiStarcat => "11",
            ThemeId::P3rReload => "12",
            ThemeId::HorizonPorcelain => "13",
            ThemeId::HorizonVoid => "14",
            ThemeId::TideLetterR2 => "15",
            ThemeId::EndfieldIndustrial => "16",
            ThemeId::IonTide => "17",
            ThemeId::WeaveLinenDay => "18",
            ThemeId::WeaveIndigoNight => "19",
        }
    }

    #[inline]
    pub const fn archetype(self) -> ThemeArchetype {
        match self {
            ThemeId::IonTide
            | ThemeId::SpatialAstralStudy
            | ThemeId::HorizonPorcelain
            | ThemeId::HorizonVoid => ThemeArchetype::IonFrameless,
            ThemeId::P3rReload
            | ThemeId::EndfieldIndustrial
            | ThemeId::ObsidianPrism
            | ThemeId::GeminiStarcat => ThemeArchetype::CharacterTactical,
            ThemeId::AbyssalBiolume
            | ThemeId::AstrolabeLattice
            | ThemeId::GoldenDuskStudy => ThemeArchetype::AtmosphericGlass,
            ThemeId::WeaveLinenDay
            | ThemeId::WeaveIndigoNight
            | ThemeId::NeoCeladonEditorial
            | ThemeId::SunlitConservatory
            | ThemeId::TideLetterR2 => ThemeArchetype::EditorialPaper,
        }
    }

    #[inline]
    pub fn is_light(self) -> bool {
        matches!(
            self,
            ThemeId::NeoCeladonEditorial
                | ThemeId::SunlitConservatory
                | ThemeId::HorizonPorcelain
                | ThemeId::TideLetterR2
                | ThemeId::WeaveLinenDay
        )
    }

    pub fn as_str(self) -> &'static str {
        match self {
            ThemeId::AbyssalBiolume => "abyssal-biolume",
            ThemeId::ObsidianPrism => "obsidian-prism",
            ThemeId::SpatialAstralStudy => "spatial-astral-study",
            ThemeId::NeoCeladonEditorial => "neo-celadon-editorial",
            ThemeId::SunlitConservatory => "sunlit-conservatory",
            ThemeId::AstrolabeLattice => "astrolabe-lattice",
            ThemeId::GoldenDuskStudy => "golden-dusk-study",
            ThemeId::GeminiStarcat => "gemini-starcat",
            ThemeId::P3rReload => "p3r-reload",
            ThemeId::HorizonPorcelain => "horizon-porcelain",
            ThemeId::HorizonVoid => "horizon-void",
            ThemeId::TideLetterR2 => "tide-letter-r2",
            ThemeId::EndfieldIndustrial => "endfield-industrial",
            ThemeId::IonTide => "agentsoul-ion",
            ThemeId::WeaveLinenDay => "weave-linen-day",
            ThemeId::WeaveIndigoNight => "weave-indigo-night",
        }
    }

    /// 100% 向后兼容字符串解析（覆盖全部 v2.0..v2.6 新旧配置名与中文别名，未知值回退产品默认 `IonTide`）。
    pub fn from_str_id(raw: &str) -> Self {
        let s = raw.trim().to_ascii_lowercase();
        if matches!(
            s.as_str(),
            "agentsoul-ion"
                | "ion-star-tide"
                | "iontide"
                | "ion"
                | "星潮"
                | "月蝶星潮"
                | "17"
                | "17 星潮"
                | "ion · 月蝶星潮"
        ) {
            ThemeId::IonTide
        } else if s.contains("weave-linen")
            || s.contains("weave_linen")
            || s.contains("weave-day")
            || s.contains("warm-linen")
            || s.contains("暖亚麻")
            || s.contains("昼织")
            || s == "18"
            || s == "18 昼织"
        {
            ThemeId::WeaveLinenDay
        } else if s.contains("weave-indigo")
            || s.contains("weave_indigo")
            || s.contains("weave-night")
            || s.contains("deep-indigo")
            || s.contains("深海靛")
            || s.contains("夜织")
            || s == "19"
            || s == "19 夜织"
        {
            ThemeId::WeaveIndigoNight
        } else if s.contains("endfield")
            || s.contains("终末纪元")
            || s.contains("终末地")
            || s == "16"
            || s == "16 终末"
        {
            ThemeId::EndfieldIndustrial
        } else if s.contains("p3r")
            || s.contains("persona3")
            || s.contains("reload")
            || s.contains("午夜电青")
        {
            ThemeId::P3rReload
        } else if s.contains("horizon-void")
            || s.contains("horizon_void")
            || s.contains("event-horizon")
            || s.contains("event_horizon")
            || s.contains("blackhole")
            || s.contains("事件视界")
        {
            ThemeId::HorizonVoid
        } else if s.contains("horizon-porcelain")
            || s.contains("horizon_porcelain")
            || s.contains("porcelain")
            || s.contains("horizon")
            || s.contains("视界瓷白")
            || s.contains("瓷白")
        {
            ThemeId::HorizonPorcelain
        } else if s.contains("tide-letter-r2") || s.contains("潮汐来信") || s.contains("海岸邮局")
        {
            ThemeId::TideLetterR2
        } else if s.contains("starcat")
            || s.contains("gemini")
            || s.contains("星语")
            || s.contains("猫娘")
        {
            ThemeId::GeminiStarcat
        } else if s.contains("sunlit")
            || s.contains("conservatory")
            || s.contains("温室")
            || s.contains("花房")
            || s.contains("手账")
        {
            ThemeId::SunlitConservatory
        } else if s.contains("astrolabe")
            || s.contains("lattice")
            || s.contains("星象")
            || s.contains("天文台")
            || s.contains("浑天")
        {
            ThemeId::AstrolabeLattice
        } else if s.contains("dusk")
            || s.contains("golden-dusk")
            || s.contains("golden_dusk")
            || s.contains("暖暮")
            || s.contains("黄昏")
            || s.contains("晚霞")
        {
            ThemeId::GoldenDuskStudy
        } else if s.contains("prism")
            || s.contains("kinetic")
            || s.contains("monolith")
            || s.contains("carbon")
            || s.contains("棱镜")
            || s.contains("玄曜")
            || s.contains("终末")
            || s.contains("仪轨")
        {
            ThemeId::ObsidianPrism
        } else if s.contains("spatial")
            || s.contains("moonlight")
            || s.contains("astral")
            || s.contains("liquid")
            || s.contains("yanqing")
            || s == "yanqing-obsidian"
            || s == "yanqing_obsidian"
            || s.contains("星穹")
            || s.contains("液璃")
            || s.contains("蝶影")
            || s.contains("月光")
        {
            ThemeId::SpatialAstralStudy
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
        } else if s.contains("abyssal")
            || s.contains("biolume")
            || s.contains("whale")
            || s.contains("deepseek")
            || s.contains("fish")
            || s.contains("鲸")
            || s.contains("深海")
        {
            ThemeId::AbyssalBiolume
        } else {
            ThemeId::default()
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            ThemeId::AbyssalBiolume => "深海鲸歌 · Abyssal",
            ThemeId::ObsidianPrism => "玄曜棱镜 · Prism",
            ThemeId::SpatialAstralStudy => "星穹液璃 · Astral",
            ThemeId::NeoCeladonEditorial => "天青宋韵 · Celadon",
            ThemeId::SunlitConservatory => "白昼温室 · Sunlit",
            ThemeId::AstrolabeLattice => "星象仪轨 · Astrolabe",
            ThemeId::GoldenDuskStudy => "暖暮书斋 · Dusk",
            ThemeId::GeminiStarcat => "Gemini 星语猫娘 · Starcat",
            ThemeId::P3rReload => "P3R ION · Midnight Signal",
            ThemeId::HorizonPorcelain => "视界瓷白 · Horizon Porcelain",
            ThemeId::HorizonVoid => "事件视界 · Horizon Void",
            ThemeId::TideLetterR2 => "潮汐来信 · Tide R2",
            ThemeId::EndfieldIndustrial => "终末纪元 · Endfield",
            ThemeId::IonTide => "ION · 月蝶星潮",
            ThemeId::WeaveLinenDay => "暖亚麻昼织 · Weave Linen",
            ThemeId::WeaveIndigoNight => "深海靛夜织 · Weave Indigo",
        }
    }

    pub fn short_label_zh(self) -> &'static str {
        match self {
            ThemeId::AbyssalBiolume => "鲸歌",
            ThemeId::ObsidianPrism => "棱镜",
            ThemeId::SpatialAstralStudy => "星穹",
            ThemeId::NeoCeladonEditorial => "天青",
            ThemeId::SunlitConservatory => "温室",
            ThemeId::AstrolabeLattice => "星象",
            ThemeId::GoldenDuskStudy => "暖暮",
            ThemeId::GeminiStarcat => "星语猫娘",
            ThemeId::P3rReload => "P3R ION",
            ThemeId::HorizonPorcelain => "视界瓷白",
            ThemeId::HorizonVoid => "事件视界",
            ThemeId::TideLetterR2 => "潮汐来信",
            ThemeId::EndfieldIndustrial => "16 终末",
            ThemeId::IonTide => "17 星潮",
            ThemeId::WeaveLinenDay => "18 昼织",
            ThemeId::WeaveIndigoNight => "19 夜织",
        }
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            ThemeId::AbyssalBiolume => "海渊生物荧光 · 声呐水位标尺 · 开源大肥鱼旗舰",
            ThemeId::ObsidianPrism => "零偏色碳黑 · 翡翠棱镜青 · 45度斜切终末仪轨",
            ThemeId::SpatialAstralStudy => "星夜深空阶梯 · 冰蝶蓝星纱紫 · 悬浮灵动岛液璃",
            ThemeId::NeoCeladonEditorial => "暖宣纸乌丝栏 · 松烟墨正体 · 汝窑青瓷与朱砂印",
            ThemeId::SunlitConservatory => "暖奶油活页纸 · 燕尾彩色书签 · 鼠尾草绿日光花房",
            ThemeId::AstrolabeLattice => "皇家深靛天球 · 香槟金双细线 · 6px菱形切角星轨",
            ThemeId::GoldenDuskStudy => "落日暖烟紫红 · 橘金逆光琥珀 · 暖金声波陪伴书斋",
            ThemeId::GeminiStarcat => "深午夜蓝星穹 · 异色瞳星辉金×蔷薇粉 · 极光双细线",
            ThemeId::P3rReload => "P3R 专属 ION 信号系统 · 冰电青回声 · 星穹紫记忆 · 安全明黄确认",
            ThemeId::HorizonPorcelain => "瓷白晴空液态玻璃 · 深渊钴蓝水墨 · 悬浮灵动岛与内棱镜",
            ThemeId::HorizonVoid => "深空黑洞引力视界 · 极光星环青紫 · 液态折射与内棱镜高光",
            ThemeId::TideLetterR2 => "海岸邮局 · 克莱因蓝与信纸纸面",
            ThemeId::EndfieldIndustrial => "深钛炭黑基底 · 安全明黄协议标尺 · 非对称切角战术美学",
            ThemeId::IonTide => "星潮 · 月蝶礼裙 · 冰青回声 · 六音星轨",
            ThemeId::WeaveLinenDay => "织我白昼纸墨 · WCAG AAA 14.8:1 暖亚麻 · 虚线缝合长文书房",
            ThemeId::WeaveIndigoNight => "织我深夜纸墨 · WCAG AAA 13.9:1 深海靛 · 护眼月光靛夜读",
        }
    }

    pub fn badge_id(self) -> &'static str {
        match self {
            ThemeId::AbyssalBiolume => "deep_whale_song",
            ThemeId::ObsidianPrism => "kinetic_monolith",
            ThemeId::SpatialAstralStudy => "astral_study",
            ThemeId::NeoCeladonEditorial => "ru_celadon",
            ThemeId::SunlitConservatory => "jade_pendant",
            ThemeId::AstrolabeLattice => "compass_astrolabe",
            ThemeId::GoldenDuskStudy => "lantern_warmth",
            ThemeId::GeminiStarcat => "starcat",
            ThemeId::P3rReload => "kinetic_monolith",
            ThemeId::HorizonPorcelain => "astral_study",
            ThemeId::HorizonVoid => "echo_constellation",
            ThemeId::TideLetterR2 => "coastal_postmark",
            ThemeId::EndfieldIndustrial => "kinetic_monolith",
            ThemeId::IonTide => "echo_constellation",
            ThemeId::WeaveLinenDay => "ru_celadon",
            ThemeId::WeaveIndigoNight => "lantern_warmth",
        }
    }

    pub fn widget_style(self) -> StageWidgetStyle {
        match self {
            ThemeId::AbyssalBiolume => StageWidgetStyle::AbyssalSonarGauge,
            ThemeId::ObsidianPrism => StageWidgetStyle::PrismHexTopology,
            ThemeId::SpatialAstralStudy => StageWidgetStyle::SpatialAstralHalo,
            ThemeId::NeoCeladonEditorial | ThemeId::WeaveLinenDay => {
                StageWidgetStyle::CeladonCinnabarSeal
            }
            ThemeId::SunlitConservatory => StageWidgetStyle::SunlitSwallowtailBookmark,
            ThemeId::AstrolabeLattice | ThemeId::WeaveIndigoNight => {
                StageWidgetStyle::AstrolabeBrassArcs
            }
            ThemeId::GoldenDuskStudy => StageWidgetStyle::GoldenDuskSpectrum,
            ThemeId::GeminiStarcat => StageWidgetStyle::StarcatConstellation,
            ThemeId::P3rReload => StageWidgetStyle::P3rTacticalSlash,
            ThemeId::HorizonPorcelain | ThemeId::HorizonVoid | ThemeId::TideLetterR2 => {
                StageWidgetStyle::HorizonEventHorizon
            }
            ThemeId::EndfieldIndustrial => StageWidgetStyle::EndfieldTelemetry,
            ThemeId::IonTide => StageWidgetStyle::SpatialAstralHalo,
        }
    }

    pub fn avatar_id(self) -> &'static str {
        match self {
            ThemeId::AbyssalBiolume | ThemeId::P3rReload => "deepseek-whale",
            ThemeId::GeminiStarcat => "gemini-starcat",
            ThemeId::ObsidianPrism
            | ThemeId::SpatialAstralStudy
            | ThemeId::NeoCeladonEditorial
            | ThemeId::SunlitConservatory
            | ThemeId::AstrolabeLattice
            | ThemeId::GoldenDuskStudy
            | ThemeId::HorizonPorcelain
            | ThemeId::HorizonVoid
            | ThemeId::TideLetterR2
            | ThemeId::IonTide
            | ThemeId::EndfieldIndustrial
            | ThemeId::WeaveLinenDay
            | ThemeId::WeaveIndigoNight => "yanqing-obsidian",
        }
    }

    /// 十六旗舰专属目录规范 2048×1152 高定 WebP 舞台背景相对路径（`assets/v22/themes/<slug>/backdrop-2k.webp`）。
    pub fn backdrop_filename(self) -> &'static str {
        match self {
            ThemeId::AbyssalBiolume => "themes/abyssal-biolume/backdrop-2k.webp",
            ThemeId::ObsidianPrism => "themes/obsidian-prism/backdrop-2k.webp",
            ThemeId::SpatialAstralStudy => "themes/spatial-astral-study/backdrop-2k.webp",
            ThemeId::NeoCeladonEditorial => "themes/neo-celadon-editorial/backdrop-2k.webp",
            ThemeId::SunlitConservatory => "themes/sunlit-conservatory/backdrop-2k.webp",
            ThemeId::AstrolabeLattice => "themes/astrolabe-lattice/backdrop-2k.webp",
            ThemeId::GoldenDuskStudy => "themes/golden-dusk-study/backdrop-2k.webp",
            ThemeId::GeminiStarcat => "themes/gemini-starcat/backdrop-2k.webp",
            ThemeId::P3rReload => "themes/p3r-reload/backdrop-2k.webp",
            ThemeId::HorizonPorcelain => "themes/horizon-porcelain/backdrop-2k.webp",
            ThemeId::HorizonVoid => "themes/horizon-void/backdrop-2k.webp",
            ThemeId::TideLetterR2 | ThemeId::WeaveLinenDay | ThemeId::WeaveIndigoNight => "",
            ThemeId::EndfieldIndustrial => "themes/endfield-industrial/backdrop-2k.webp",
            ThemeId::IonTide => "themes/agentsoul-ion/backdrop-2k.webp",
        }
    }

    /// 新目录规范对应的主题立绘相对路径（`themes/<slug>/stage-mascot.png`）。
    pub fn stage_mascot_relpath(self) -> &'static str {
        match self {
            ThemeId::AbyssalBiolume => "themes/abyssal-biolume/stage-mascot.png",
            ThemeId::ObsidianPrism => "themes/obsidian-prism/stage-mascot.png",
            ThemeId::SpatialAstralStudy => "themes/spatial-astral-study/stage-mascot.png",
            ThemeId::NeoCeladonEditorial => "themes/neo-celadon-editorial/stage-mascot.png",
            ThemeId::SunlitConservatory => "themes/sunlit-conservatory/stage-mascot.png",
            ThemeId::AstrolabeLattice => "themes/astrolabe-lattice/stage-mascot.png",
            ThemeId::GoldenDuskStudy => "themes/golden-dusk-study/stage-mascot.png",
            ThemeId::GeminiStarcat => "themes/gemini-starcat/stage-mascot.png",
            ThemeId::P3rReload => "themes/p3r-reload/stage-mascot.png",
            ThemeId::HorizonPorcelain => "themes/horizon-porcelain/stage-mascot.png",
            ThemeId::HorizonVoid => "themes/horizon-void/stage-mascot.png",
            ThemeId::TideLetterR2 | ThemeId::WeaveLinenDay | ThemeId::WeaveIndigoNight => "",
            ThemeId::EndfieldIndustrial => "themes/endfield-industrial/stage-mascot.png",
            ThemeId::IonTide => "themes/agentsoul-ion/stage-mascot.webp",
        }
    }

    /// 仓库内置 `assets/v22/` 共享高清 WebP 回退候选。
    pub fn v22_shared_backdrop_candidates(self) -> &'static [&'static str] {
        match self {
            ThemeId::AbyssalBiolume | ThemeId::P3rReload => &[
                "bg-deep-whale-v22.webp",
                "bg-deepseek-whale-v2.webp",
                "bg-deep-whale-v22.png",
            ],
            ThemeId::ObsidianPrism => &[
                "bg-kinetic-monolith-v22.webp",
                "bg-kinetic-monolith.webp",
                "bg-kinetic-monolith-v22.png",
            ],
            ThemeId::SpatialAstralStudy | ThemeId::HorizonVoid | ThemeId::WeaveIndigoNight => &[
                "bg-astral-study-v22.webp",
                "bg-astral-liquid-glass.webp",
                "bg-astral-study-v22.png",
            ],
            ThemeId::NeoCeladonEditorial
            | ThemeId::SunlitConservatory
            | ThemeId::HorizonPorcelain
            | ThemeId::TideLetterR2
            | ThemeId::WeaveLinenDay => &[
                "bg-celadon-editorial-v22.webp",
                "bg-neo-celadon-editorial.webp",
                "bg-celadon-editorial-v22.png",
            ],
            ThemeId::AstrolabeLattice | ThemeId::GoldenDuskStudy => &[
                "bg-astral-study-v22.webp",
                "bg-kinetic-monolith-v22.webp",
                "bg-astral-study-v22.png",
            ],
            ThemeId::GeminiStarcat => &[
                "themes/gemini-starcat/backdrop-2k.webp",
                "bg-astral-study-v22.webp",
                "bg-astral-study-v22.png",
            ],
            ThemeId::IonTide => &["themes/agentsoul-ion/backdrop-2k.webp"],
            ThemeId::EndfieldIndustrial => &[
                "endfield-p3r.jpg",
                "endfield-p3r.webp",
                "endfield-p3r.png",
                "themes/endfield-industrial/backdrop-2k.webp",
                "bg-kinetic-monolith-v22.webp",
            ],
        }
    }

    /// 旧版双世界舞台背景兜底文件名（仅当 `assets/v22/` 缺失时优雅回退）。
    pub fn legacy_backdrop_filename(self) -> &'static str {
        match self {
            ThemeId::AbyssalBiolume | ThemeId::P3rReload => "bg-whale-abyss.jpg",
            ThemeId::GeminiStarcat | ThemeId::HorizonVoid => "bg-nebula-ink.jpg",
            ThemeId::TideLetterR2
            | ThemeId::EndfieldIndustrial
            | ThemeId::IonTide
            | ThemeId::WeaveLinenDay
            | ThemeId::WeaveIndigoNight => "",
            ThemeId::ObsidianPrism
            | ThemeId::SpatialAstralStudy
            | ThemeId::NeoCeladonEditorial
            | ThemeId::SunlitConservatory
            | ThemeId::AstrolabeLattice
            | ThemeId::GoldenDuskStudy
            | ThemeId::HorizonPorcelain => "bg-yanqing-sanctum.jpg",
        }
    }

    pub fn next(self) -> Self {
        let next_idx = (self.slot_index() + 1) % Self::ALL.len();
        Self::ALL[next_idx]
    }

    pub fn spec(self) -> ThemeSpec {
        ThemeSpec {
            id: self,
            code_num: self.code_num(),
            slug: self.as_str(),
            display_name: self.display_name(),
            short_label_zh: self.short_label_zh(),
            subtitle: self.subtitle(),
            badge_id: self.badge_id(),
            widget_style: self.widget_style(),
            palette: self.palette(),
        }
    }

    pub fn palette(self) -> ThemePalette {
        match self {
            ThemeId::IonTide => ThemePalette {
                id: self,
                surface_0: Color32::from_rgb(0x04, 0x0D, 0x22),
                surface_1: Color32::from_rgb(0x0A, 0x1C, 0x36),
                surface_2: Color32::from_rgb(0x0C, 0x20, 0x3A),
                surface_3: Color32::from_rgb(0x0E, 0x24, 0x41),
                surface_4: Color32::from_rgb(0x10, 0x29, 0x49),
                bg_void: Color32::from_rgb(0x04, 0x0D, 0x22),
                bg_deep: Color32::from_rgb(0x04, 0x0D, 0x22),
                bg_card: Color32::from_rgb(0x0A, 0x1C, 0x36),
                bg_elevated: Color32::from_rgb(0x10, 0x29, 0x49),
                bg_input: Color32::from_rgb(0x06, 0x15, 0x2D),
                bg_chrome: Color32::from_rgba_unmultiplied(4, 13, 34, 225),
                bg_glass: Color32::from_rgba_unmultiplied(10, 28, 54, 183),
                bg_glass_strong: Color32::from_rgba_unmultiplied(15, 35, 65, 217),
                bg_tray: Color32::from_rgba_unmultiplied(4, 13, 34, 232),
                hairline: Color32::from_rgb(0x38, 0x5D, 0x7C),
                specular_rim: Color32::from_rgb(0xB3, 0xF5, 0xFF),
                border_glass: Color32::from_rgb(0x38, 0x5D, 0x7C),
                border_glow: Color32::from_rgba_unmultiplied(85, 201, 214, 185),
                accent_primary: Color32::from_rgb(0x55, 0xF4, 0xF1),
                accent_secondary: Color32::from_rgb(0x8F, 0xAE, 0xFF),
                accent_highlight: Color32::from_rgb(0xAD, 0xFF, 0xFC),
                accent_warm: Color32::from_rgb(0xFF, 0xCC, 0x80),
                semantic_ok: Color32::from_rgb(0x66, 0xE6, 0xBB),
                semantic_warn: Color32::from_rgb(0xFF, 0xCC, 0x80),
                semantic_err: Color32::from_rgb(0xFF, 0x95, 0xA1),
                semantic_info: Color32::from_rgb(0x8F, 0xAE, 0xFF),
                semantic_accent_soft: Color32::from_rgba_unmultiplied(85, 244, 241, 38),
                seal_red: Color32::from_rgb(0xFF, 0x95, 0xA1),
                decor_seal: Color32::from_rgb(0xFF, 0xCC, 0x80),
                decor_bookmark_primary: Color32::from_rgb(0x55, 0xF4, 0xF1),
                decor_bookmark_secondary: Color32::from_rgb(0x8F, 0xAE, 0xFF),
                decor_double_rim: Color32::from_rgba_unmultiplied(0, 0, 0, 0),
                code_bg: Color32::from_rgb(0x06, 0x13, 0x2A),
                code_text: Color32::from_rgb(0xDC, 0xF6, 0xFF),
                text_primary: Color32::from_rgb(0xEF, 0xF8, 0xFF),
                text_secondary: Color32::from_rgb(0xB5, 0xCC, 0xE5),
                text_muted: Color32::from_rgb(0x8F, 0xAF, 0xCC),
                is_light: false,
                use_chamfer: false,
                chamfer_px: 0.0,
                chamfer_corners: [0.0; 4],
                card_radius: 19.0,
                border_width: 0.85,
                double_border_inset: 0.0,
                glass_refraction: 0.052,
                noise_amount: 0.006,
                floating_island_chrome: true,
                ambient_mult: [0.9, 0.97, 1.08],
                ambient_screen: [0.02, 0.07, 0.14],
            },
            // ── 04 · 深海鲸歌 · 生物荧光（大肥鱼主场） ──
            // 海渊深蓝阶梯 #040D16 -> #081726 -> #0E2238 + 荧光青 #2CE6D8 / 电光蓝 #54ACFF + 鎏金贝壳 #EBC278
            ThemeId::AbyssalBiolume => ThemePalette {
                id: self,
                surface_0: Color32::from_rgb(0x04, 0x0D, 0x16),
                surface_1: Color32::from_rgb(0x08, 0x17, 0x26),
                surface_2: Color32::from_rgb(0x0E, 0x22, 0x38),
                surface_3: Color32::from_rgb(0x15, 0x30, 0x4D),
                surface_4: Color32::from_rgb(0x1C, 0x3E, 0x63),
                bg_void: Color32::from_rgb(0x04, 0x0D, 0x16),
                bg_deep: Color32::from_rgb(0x02, 0x08, 0x0E),
                bg_card: Color32::from_rgb(0x08, 0x17, 0x26),
                bg_elevated: Color32::from_rgb(0x0E, 0x22, 0x38),
                bg_input: Color32::from_rgb(0x06, 0x12, 0x20),
                bg_chrome: Color32::from_rgba_unmultiplied(6, 17, 30, 238),
                bg_glass: Color32::from_rgba_unmultiplied(8, 23, 38, 168),
                bg_glass_strong: Color32::from_rgba_unmultiplied(11, 28, 46, 194),
                bg_tray: Color32::from_rgba_unmultiplied(5, 14, 25, 224),
                hairline: Color32::from_rgb(0x21, 0x45, 0x69),
                specular_rim: Color32::from_rgb(0xDA, 0xF5, 0xFF),
                border_glass: Color32::from_rgb(0x21, 0x45, 0x69),
                border_glow: Color32::from_rgba_unmultiplied(44, 230, 216, 138),
                accent_primary: Color32::from_rgb(0x2C, 0xE6, 0xD8), // 生物荧光青
                accent_secondary: Color32::from_rgb(0x54, 0xAC, 0xFF), // 深海电光蓝
                accent_highlight: Color32::from_rgb(0x5C, 0xEB, 0xDF), // 海沫磷光
                accent_warm: Color32::from_rgb(0xEB, 0xC2, 0x78),    // 鎏金贝壳
                semantic_ok: Color32::from_rgb(0x36, 0xE5, 0xBA),
                semantic_warn: Color32::from_rgb(0xF2, 0xC1, 0x5E),
                semantic_err: Color32::from_rgb(0xFF, 0x82, 0x88),
                semantic_info: Color32::from_rgb(0x5A, 0xB0, 0xFF),
                semantic_accent_soft: Color32::from_rgba_unmultiplied(44, 230, 216, 36),
                seal_red: Color32::from_rgb(0xFF, 0x8A, 0x80),
                decor_seal: Color32::from_rgb(0xEB, 0xC2, 0x78),
                decor_bookmark_primary: Color32::from_rgb(0x2C, 0xE6, 0xD8),
                decor_bookmark_secondary: Color32::from_rgb(0x3A, 0x9C, 0xFF),
                decor_double_rim: Color32::TRANSPARENT,
                code_bg: Color32::from_rgb(0x05, 0x10, 0x1C),
                code_text: Color32::from_rgb(0xE0, 0xF2, 0xFF),
                text_primary: Color32::from_rgb(0xEF, 0xF7, 0xFF),
                text_secondary: Color32::from_rgb(0xA4, 0xC6, 0xE4),
                text_muted: Color32::from_rgb(0x8C, 0xB2, 0xD6),
                is_light: false,
                use_chamfer: false,
                chamfer_px: 0.0,
                chamfer_corners: [0.0; 4],
                card_radius: 16.0,
                border_width: 1.0,
                double_border_inset: 0.0,
                glass_refraction: 0.05,
                noise_amount: 0.0078,
                floating_island_chrome: false,
                ambient_mult: [0.88, 0.97, 1.08],
                ambient_screen: [0.03, 0.09, 0.16],
            },

            // ── 01 · 玄曜棱镜 · 终末仪轨（极客碳黑 + 非对称 45° 斜切角） ──────
            // 零偏色纯碳黑 #090C0E -> #101418 -> #171D23 + 翡翠棱镜青 #1CE5A8 / 信号橙 #F5A63D
            ThemeId::ObsidianPrism => ThemePalette {
                id: self,
                surface_0: Color32::from_rgb(0x09, 0x0C, 0x0E),
                surface_1: Color32::from_rgb(0x10, 0x14, 0x18),
                surface_2: Color32::from_rgb(0x17, 0x1D, 0x23),
                surface_3: Color32::from_rgb(0x20, 0x28, 0x30),
                surface_4: Color32::from_rgb(0x2A, 0x34, 0x3E),
                bg_void: Color32::from_rgb(0x09, 0x0C, 0x0E),
                bg_deep: Color32::from_rgb(0x05, 0x07, 0x08),
                bg_card: Color32::from_rgb(0x10, 0x14, 0x18),
                bg_elevated: Color32::from_rgb(0x17, 0x1D, 0x23),
                bg_input: Color32::from_rgb(0x0C, 0x0F, 0x12),
                bg_chrome: Color32::from_rgba_unmultiplied(11, 14, 17, 246),
                bg_glass: Color32::from_rgba_unmultiplied(16, 20, 24, 204),
                bg_glass_strong: Color32::from_rgba_unmultiplied(20, 25, 31, 222),
                bg_tray: Color32::from_rgba_unmultiplied(9, 12, 15, 236),
                hairline: Color32::from_rgb(0x32, 0x3E, 0x4A),
                specular_rim: Color32::from_rgb(0xE8, 0xF4, 0xF2),
                border_glass: Color32::from_rgb(0x32, 0x3E, 0x4A),
                border_glow: Color32::from_rgba_unmultiplied(28, 229, 168, 140),
                accent_primary: Color32::from_rgb(0x1C, 0xE5, 0xA8), // 翡翠棱镜青
                accent_secondary: Color32::from_rgb(0x69, 0xB4, 0xFF), // 战术冷电蓝
                accent_highlight: Color32::from_rgb(0x36, 0xEB, 0xB5),
                accent_warm: Color32::from_rgb(0xF5, 0x9E, 0x3D), // 终末信号橙
                semantic_ok: Color32::from_rgb(0x1C, 0xE5, 0xA8),
                semantic_warn: Color32::from_rgb(0xF5, 0xA6, 0x3D),
                semantic_err: Color32::from_rgb(0xFF, 0x6B, 0x78),
                semantic_info: Color32::from_rgb(0x69, 0xB4, 0xFF),
                semantic_accent_soft: Color32::from_rgba_unmultiplied(28, 229, 168, 32),
                seal_red: Color32::from_rgb(0xFF, 0x7B, 0x87),
                decor_seal: Color32::from_rgb(0xF2, 0x49, 0x57),
                decor_bookmark_primary: Color32::from_rgb(0x1C, 0xE5, 0xA8),
                decor_bookmark_secondary: Color32::from_rgb(0xF5, 0x9E, 0x3D),
                decor_double_rim: Color32::TRANSPARENT,
                code_bg: Color32::from_rgb(0x0A, 0x0D, 0x10),
                code_text: Color32::from_rgb(0xE4, 0xEE, 0xF4),
                text_primary: Color32::from_rgb(0xF2, 0xF5, 0xF8),
                text_secondary: Color32::from_rgb(0xAA, 0xB4, 0xC0),
                text_muted: Color32::from_rgb(0x92, 0x9E, 0xAD),
                is_light: false,
                use_chamfer: true,
                chamfer_px: 8.0,
                // 非对称战术切角：右上与左下大 45° 斜切 (10px)，左上与右下精密微切 (3px)
                chamfer_corners: [3.0, 10.0, 3.0, 10.0],
                card_radius: 0.0,
                border_width: 1.0,
                double_border_inset: 0.0,
                glass_refraction: 0.048,
                noise_amount: 0.0078,
                floating_island_chrome: false,
                ambient_mult: [0.96, 0.99, 0.98],
                ambient_screen: [0.02, 0.05, 0.04],
            },

            // ── 02 · 星穹液璃书房（Apple VisionOS 20px 液态折射玻璃 + 悬浮灵动岛） ──
            // 星夜蓝 #070B14 -> #0C1220 -> #121A2E + 冰蝶蓝 #6BB8FF / 星纱紫 #A98CFF / 暖琥珀 #E6B86A
            ThemeId::SpatialAstralStudy => ThemePalette {
                id: self,
                surface_0: Color32::from_rgb(0x07, 0x0B, 0x14),
                surface_1: Color32::from_rgb(0x0C, 0x12, 0x20),
                surface_2: Color32::from_rgb(0x12, 0x1A, 0x2E),
                surface_3: Color32::from_rgb(0x19, 0x24, 0x3E),
                surface_4: Color32::from_rgb(0x21, 0x2F, 0x50),
                bg_void: Color32::from_rgb(0x07, 0x0B, 0x14),
                bg_deep: Color32::from_rgb(0x04, 0x07, 0x0E),
                bg_card: Color32::from_rgb(0x0C, 0x12, 0x20),
                bg_elevated: Color32::from_rgb(0x12, 0x1A, 0x2E),
                bg_input: Color32::from_rgb(0x09, 0x0E, 0x1B),
                bg_chrome: Color32::from_rgba_unmultiplied(10, 15, 28, 224),
                bg_glass: Color32::from_rgba_unmultiplied(12, 18, 32, 148),
                bg_glass_strong: Color32::from_rgba_unmultiplied(15, 22, 38, 178),
                bg_tray: Color32::from_rgba_unmultiplied(8, 12, 23, 210),
                hairline: Color32::from_rgb(0x2E, 0x40, 0x63),
                specular_rim: Color32::from_rgb(0xE2, 0xEE, 0xFF),
                border_glass: Color32::from_rgb(0x2E, 0x40, 0x63),
                border_glow: Color32::from_rgba_unmultiplied(107, 184, 255, 140),
                accent_primary: Color32::from_rgb(0x6B, 0xB8, 0xFF), // 冰蝶蓝
                accent_secondary: Color32::from_rgb(0xA9, 0x8C, 0xFF), // 星纱紫
                accent_highlight: Color32::from_rgb(0x52, 0xDF, 0xC4), // 极光青玉
                accent_warm: Color32::from_rgb(0xE6, 0xB8, 0x6A),    // 暖灯琥珀
                semantic_ok: Color32::from_rgb(0x4A, 0xDE, 0xB8),
                semantic_warn: Color32::from_rgb(0xF0, 0xBC, 0x5E),
                semantic_err: Color32::from_rgb(0xFF, 0x82, 0x82),
                semantic_info: Color32::from_rgb(0x6B, 0xB8, 0xFF),
                semantic_accent_soft: Color32::from_rgba_unmultiplied(107, 184, 255, 36),
                seal_red: Color32::from_rgb(0xEB, 0x76, 0x6C),
                decor_seal: Color32::from_rgb(0xEB, 0x76, 0x6C),
                decor_bookmark_primary: Color32::from_rgb(0x6B, 0xB8, 0xFF),
                decor_bookmark_secondary: Color32::from_rgb(0xA9, 0x8C, 0xFF),
                decor_double_rim: Color32::TRANSPARENT,
                code_bg: Color32::from_rgb(0x08, 0x0C, 0x17),
                code_text: Color32::from_rgb(0xDC, 0xEA, 0xFF),
                text_primary: Color32::from_rgb(0xEE, 0xF3, 0xFF),
                text_secondary: Color32::from_rgb(0xA8, 0xB7, 0xD8),
                text_muted: Color32::from_rgb(0x8F, 0xA2, 0xC9),
                is_light: false,
                use_chamfer: false,
                chamfer_px: 0.0,
                chamfer_corners: [0.0; 4],
                card_radius: 20.0,
                border_width: 1.0,
                double_border_inset: 0.0,
                glass_refraction: 0.06,
                noise_amount: 0.0078,
                floating_island_chrome: true,
                ambient_mult: [0.92, 0.95, 1.05],
                ambient_screen: [0.05, 0.08, 0.14],
            },

            // ── 03 · 天青宋韵宣纸（白昼旗舰 · 0.5px 乌丝栏 + 朱砂篆印 decor_seal） ──
            // 暖月白宣纸 #F4F1EA / #FAF8F3 / #EBE8DF + 松烟墨 #1E2421 + 汝窑深青 #246A63
            ThemeId::NeoCeladonEditorial => ThemePalette {
                id: self,
                surface_0: Color32::from_rgb(0xF4, 0xF1, 0xEA),
                surface_1: Color32::from_rgb(0xFA, 0xF8, 0xF3),
                surface_2: Color32::from_rgb(0xEB, 0xE8, 0xDF),
                surface_3: Color32::from_rgb(0xE1, 0xDE, 0xD3),
                surface_4: Color32::from_rgb(0xFF, 0xFE, 0xFA),
                bg_void: Color32::from_rgb(0xF4, 0xF1, 0xEA),
                bg_deep: Color32::from_rgb(0xE4, 0xE0, 0xD5),
                bg_card: Color32::from_rgb(0xFA, 0xF8, 0xF3),
                bg_elevated: Color32::from_rgb(0xEB, 0xE8, 0xDF),
                bg_input: Color32::from_rgb(0xFF, 0xFE, 0xFB),
                bg_chrome: Color32::from_rgba_unmultiplied(244, 241, 234, 246),
                bg_glass: Color32::from_rgba_unmultiplied(250, 248, 243, 242),
                bg_glass_strong: Color32::from_rgba_unmultiplied(253, 251, 247, 249),
                bg_tray: Color32::from_rgba_unmultiplied(233, 230, 221, 244),
                hairline: Color32::from_rgb(0xBC, 0xBF, 0xB4), // 乌丝栏细墨线色
                specular_rim: Color32::from_rgb(0xFF, 0xFF, 0xFF),
                border_glass: Color32::from_rgb(0xBA, 0xBE, 0xB2),
                border_glow: Color32::from_rgba_unmultiplied(36, 106, 99, 128),
                accent_primary: Color32::from_rgb(0x20, 0x62, 0x5B), // 汝窑深青瓷 (>= 5.6:1)
                accent_secondary: Color32::from_rgb(0x2F, 0x50, 0x70), // 远山深靛 (>= 6.6:1)
                accent_highlight: Color32::from_rgb(0x1B, 0x5E, 0x58), // 深影青
                accent_warm: Color32::from_rgb(0x82, 0x45, 0x08),    // 秋檀琥珀
                semantic_ok: Color32::from_rgb(0x19, 0x63, 0x48),    // 松石青绿 (>= 5.9:1)
                semantic_warn: Color32::from_rgb(0x87, 0x49, 0x08),  // 深秋琥珀 (>= 5.5:1)
                semantic_err: Color32::from_rgb(0x9C, 0x2B, 0x21),   // 殷红警示 (>= 5.9:1)
                semantic_info: Color32::from_rgb(0x24, 0x4D, 0x75),  // 青花深靛 (>= 6.8:1)
                semantic_accent_soft: Color32::from_rgba_unmultiplied(36, 106, 99, 28),
                seal_red: Color32::from_rgb(0x9C, 0x2B, 0x21),
                decor_seal: Color32::from_rgb(0xB8, 0x3E, 0x32), // 正统朱砂篆印装饰色
                decor_bookmark_primary: Color32::from_rgb(0x24, 0x6A, 0x63),
                decor_bookmark_secondary: Color32::from_rgb(0xB8, 0x3E, 0x32),
                decor_double_rim: Color32::from_rgba_unmultiplied(158, 162, 150, 96),
                code_bg: Color32::from_rgb(0xEA, 0xE7, 0xDE),
                code_text: Color32::from_rgb(0x1B, 0x22, 0x20),
                text_primary: Color32::from_rgb(0x1E, 0x24, 0x21), // 松烟墨 (~14:1)
                text_secondary: Color32::from_rgb(0x3B, 0x46, 0x43), // 淡松烟 (>= 7.5:1)
                text_muted: Color32::from_rgb(0x54, 0x60, 0x5C),   // 砚灰
                is_light: true,
                use_chamfer: false,
                chamfer_px: 0.0,
                chamfer_corners: [0.0; 4],
                card_radius: 6.0,
                border_width: 0.5,
                double_border_inset: 0.0,
                glass_refraction: 0.0,
                noise_amount: 0.0078,
                floating_island_chrome: false,
                ambient_mult: [1.02, 1.01, 0.98],
                ambient_screen: [0.02, 0.04, 0.03],
            },

            // ── 08 · 白昼温室 · 建筑手账（白昼暖奶油活页纸 + 燕尾彩色书签） ────
            // 暖奶油白 #F7F3EB / #FCF9F3 / #EDE8DE + 浓咖墨 #29241E + 深鼠尾草绿 #245F4A
            // 陶土橙 #C46A45 与明亮鼠尾草绿 #4D8B71 置入 decor_* 供燕尾书签使用，前景语义色 100% >= 5.5:1
            ThemeId::SunlitConservatory => ThemePalette {
                id: self,
                surface_0: Color32::from_rgb(0xF7, 0xF3, 0xEB),
                surface_1: Color32::from_rgb(0xFC, 0xF9, 0xF3),
                surface_2: Color32::from_rgb(0xED, 0xE8, 0xDE),
                surface_3: Color32::from_rgb(0xE3, 0xDC, 0xCF),
                surface_4: Color32::from_rgb(0xFF, 0xFD, 0xF9),
                bg_void: Color32::from_rgb(0xF7, 0xF3, 0xEB),
                bg_deep: Color32::from_rgb(0xE8, 0xE1, 0xD3),
                bg_card: Color32::from_rgb(0xFC, 0xF9, 0xF3),
                bg_elevated: Color32::from_rgb(0xED, 0xE8, 0xDE),
                bg_input: Color32::from_rgb(0xFF, 0xFD, 0xF9),
                bg_chrome: Color32::from_rgba_unmultiplied(247, 243, 235, 246),
                bg_glass: Color32::from_rgba_unmultiplied(252, 249, 243, 242),
                bg_glass_strong: Color32::from_rgba_unmultiplied(254, 252, 248, 250),
                bg_tray: Color32::from_rgba_unmultiplied(236, 230, 219, 244),
                hairline: Color32::from_rgb(0xC6, 0xBB, 0xA8),
                specular_rim: Color32::from_rgb(0xFF, 0xFF, 0xFF),
                border_glass: Color32::from_rgb(0xC2, 0xB6, 0xA3),
                border_glow: Color32::from_rgba_unmultiplied(62, 117, 94, 122),
                accent_primary: Color32::from_rgb(0x24, 0x5F, 0x4A), // 深鼠尾草绿 (>= 5.9:1)
                accent_secondary: Color32::from_rgb(0x6E, 0x47, 0x26), // 烘焙胡桃木 (>= 6.4:1)
                accent_highlight: Color32::from_rgb(0x1E, 0x5C, 0x46),
                accent_warm: Color32::from_rgb(0x85, 0x46, 0x16), // 焦糖暖棕
                semantic_ok: Color32::from_rgb(0x1F, 0x63, 0x47), // 花房深叶绿 (>= 5.8:1)
                semantic_warn: Color32::from_rgb(0x84, 0x48, 0x0A), // 琥珀茶棕 (>= 5.6:1)
                semantic_err: Color32::from_rgb(0x9A, 0x2D, 0x22), // 深赤陶红 (>= 5.9:1)
                semantic_info: Color32::from_rgb(0x25, 0x4F, 0x73), // 温室晴空深蓝 (>= 6.6:1)
                semantic_accent_soft: Color32::from_rgba_unmultiplied(62, 117, 94, 28),
                seal_red: Color32::from_rgb(0x9A, 0x2D, 0x22),
                decor_seal: Color32::from_rgb(0xC4, 0x6A, 0x45), // 温暖赤陶印记色
                decor_bookmark_primary: Color32::from_rgb(0xC4, 0x6A, 0x45), // 赤陶橙燕尾书签
                decor_bookmark_secondary: Color32::from_rgb(0x4D, 0x8B, 0x71), // 鼠尾草绿燕尾书签
                decor_double_rim: Color32::TRANSPARENT,
                code_bg: Color32::from_rgb(0xEC, 0xE6, 0xDB),
                code_text: Color32::from_rgb(0x26, 0x21, 0x1B),
                text_primary: Color32::from_rgb(0x29, 0x24, 0x1E), // 浓咖墨 (~12.8:1)
                text_secondary: Color32::from_rgb(0x4E, 0x45, 0x3B), // 暖咖灰 (>= 7.1:1)
                text_muted: Color32::from_rgb(0x68, 0x5D, 0x51),   // 亚麻灰棕
                is_light: true,
                use_chamfer: false,
                chamfer_px: 0.0,
                chamfer_corners: [0.0; 4],
                card_radius: 12.0,
                border_width: 1.0,
                double_border_inset: 0.0,
                glass_refraction: 0.0,
                noise_amount: 0.0078,
                floating_island_chrome: false,
                ambient_mult: [1.03, 1.01, 0.96],
                ambient_screen: [0.04, 0.03, 0.01],
            },

            // ── 09 · 星象仪轨 · 量子天文台（皇家深靛 + 6px 菱形切角 + 香槟金双细线） ──
            // 皇家深靛 #070A18 -> #0D1228 -> #141C3B + 香槟星金 #E4C380 / 量子冰蓝 #52C7FF
            ThemeId::AstrolabeLattice => ThemePalette {
                id: self,
                surface_0: Color32::from_rgb(0x07, 0x0A, 0x18),
                surface_1: Color32::from_rgb(0x0D, 0x12, 0x28),
                surface_2: Color32::from_rgb(0x14, 0x1C, 0x3B),
                surface_3: Color32::from_rgb(0x1C, 0x27, 0x50),
                surface_4: Color32::from_rgb(0x25, 0x33, 0x66),
                bg_void: Color32::from_rgb(0x07, 0x0A, 0x18),
                bg_deep: Color32::from_rgb(0x04, 0x06, 0x10),
                bg_card: Color32::from_rgb(0x0D, 0x12, 0x28),
                bg_elevated: Color32::from_rgb(0x14, 0x1C, 0x3B),
                bg_input: Color32::from_rgb(0x0A, 0x0E, 0x20),
                bg_chrome: Color32::from_rgba_unmultiplied(10, 14, 32, 242),
                bg_glass: Color32::from_rgba_unmultiplied(13, 18, 40, 176),
                bg_glass_strong: Color32::from_rgba_unmultiplied(16, 23, 48, 200),
                bg_tray: Color32::from_rgba_unmultiplied(8, 12, 27, 228),
                hairline: Color32::from_rgb(0x3F, 0x3D, 0x5E),
                specular_rim: Color32::from_rgb(0xF6, 0xE6, 0xC2), // 香槟星辉迎光边
                border_glass: Color32::from_rgb(0x4A, 0x44, 0x66),
                border_glow: Color32::from_rgba_unmultiplied(228, 195, 128, 142),
                accent_primary: Color32::from_rgb(0xE4, 0xC3, 0x80), // 香槟星金 (>= 9.5:1)
                accent_secondary: Color32::from_rgb(0x52, 0xC7, 0xFF), // 量子冰蓝 (>= 8.8:1)
                accent_highlight: Color32::from_rgb(0x9D, 0x82, 0xFF), // 星云紫
                accent_warm: Color32::from_rgb(0xF0, 0xCB, 0x85),
                semantic_ok: Color32::from_rgb(0x4E, 0xE0, 0xBA),
                semantic_warn: Color32::from_rgb(0xF2, 0xC2, 0x65),
                semantic_err: Color32::from_rgb(0xFF, 0x85, 0x8E),
                semantic_info: Color32::from_rgb(0x52, 0xC7, 0xFF),
                semantic_accent_soft: Color32::from_rgba_unmultiplied(228, 195, 128, 34),
                seal_red: Color32::from_rgb(0xFF, 0x88, 0x90),
                decor_seal: Color32::from_rgb(0xE4, 0xC3, 0x80),
                decor_bookmark_primary: Color32::from_rgb(0xE4, 0xC3, 0x80),
                decor_bookmark_secondary: Color32::from_rgb(0x52, 0xC7, 0xFF),
                decor_double_rim: Color32::from_rgba_unmultiplied(228, 195, 128, 136), // 内缩双金线
                code_bg: Color32::from_rgb(0x08, 0x0C, 0x1D),
                code_text: Color32::from_rgb(0xEA, 0xEE, 0xFF),
                text_primary: Color32::from_rgb(0xF2, 0xF4, 0xFF),
                text_secondary: Color32::from_rgb(0xAE, 0xB9, 0xDC),
                text_muted: Color32::from_rgb(0x96, 0xA4, 0xCE),
                is_light: false,
                use_chamfer: true,
                chamfer_px: 6.0,
                chamfer_corners: [6.0, 6.0, 6.0, 6.0],
                card_radius: 0.0,
                border_width: 1.0,
                double_border_inset: 3.5,
                glass_refraction: 0.04,
                noise_amount: 0.0078,
                floating_island_chrome: false,
                ambient_mult: [0.96, 0.95, 1.06],
                ambient_screen: [0.05, 0.05, 0.12],
            },

            // ── 10 · 暖暮书斋 · 黄昏电车（暖烟紫红磨砂玻璃 + 落日橘金琥珀） ─────
            // 暖烟紫红 #16111D -> #1F1829 -> #292036 + 暖霞白 #FDF4EC + 落日琥珀 #F49B60 / 暮云紫 #C4A1F5
            ThemeId::GoldenDuskStudy => ThemePalette {
                id: self,
                surface_0: Color32::from_rgb(0x16, 0x11, 0x1D),
                surface_1: Color32::from_rgb(0x1F, 0x18, 0x29),
                surface_2: Color32::from_rgb(0x29, 0x20, 0x36),
                surface_3: Color32::from_rgb(0x35, 0x29, 0x45),
                surface_4: Color32::from_rgb(0x41, 0x32, 0x54),
                bg_void: Color32::from_rgb(0x16, 0x11, 0x1D),
                bg_deep: Color32::from_rgb(0x0E, 0x0A, 0x14),
                bg_card: Color32::from_rgb(0x1F, 0x18, 0x29),
                bg_elevated: Color32::from_rgb(0x29, 0x20, 0x36),
                bg_input: Color32::from_rgb(0x19, 0x13, 0x22),
                bg_chrome: Color32::from_rgba_unmultiplied(24, 18, 33, 236),
                bg_glass: Color32::from_rgba_unmultiplied(31, 24, 41, 182),
                bg_glass_strong: Color32::from_rgba_unmultiplied(37, 28, 49, 198),
                bg_tray: Color32::from_rgba_unmultiplied(20, 15, 28, 224),
                hairline: Color32::from_rgb(0x51, 0x3F, 0x64),
                specular_rim: Color32::from_rgb(0xFF, 0xE6, 0xCF), // 夕阳金霞迎光边
                border_glass: Color32::from_rgb(0x55, 0x42, 0x68),
                border_glow: Color32::from_rgba_unmultiplied(244, 155, 96, 138),
                accent_primary: Color32::from_rgb(0xF4, 0x9B, 0x60), // 落日橘金琥珀 (>= 7.1:1)
                accent_secondary: Color32::from_rgb(0xC4, 0xA1, 0xF5), // 暮云薰衣紫 (>= 7.0:1)
                accent_highlight: Color32::from_rgb(0xFF, 0xB8, 0x7A), // 逆光暖金
                accent_warm: Color32::from_rgb(0xF7, 0xB2, 0x6A),
                semantic_ok: Color32::from_rgb(0x5C, 0xE0, 0xB8),
                semantic_warn: Color32::from_rgb(0xF7, 0xBA, 0x58),
                semantic_err: Color32::from_rgb(0xFF, 0x8C, 0x8C),
                semantic_info: Color32::from_rgb(0x82, 0xBE, 0xFF),
                semantic_accent_soft: Color32::from_rgba_unmultiplied(244, 155, 96, 38),
                seal_red: Color32::from_rgb(0xFF, 0x90, 0x8A),
                decor_seal: Color32::from_rgb(0xF0, 0x94, 0x58),
                decor_bookmark_primary: Color32::from_rgb(0xF4, 0x9B, 0x60),
                decor_bookmark_secondary: Color32::from_rgb(0xC4, 0xA1, 0xF5),
                decor_double_rim: Color32::TRANSPARENT,
                code_bg: Color32::from_rgb(0x18, 0x12, 0x20),
                code_text: Color32::from_rgb(0xFB, 0xEC, 0xE1),
                text_primary: Color32::from_rgb(0xFD, 0xF4, 0xEC), // 暖霞白 (~14:1)
                text_secondary: Color32::from_rgb(0xD5, 0xC2, 0xD1), // 柔暮粉灰 (>= 8.8:1)
                text_muted: Color32::from_rgb(0xB9, 0xA6, 0xBF),
                is_light: false,
                use_chamfer: false,
                chamfer_px: 0.0,
                chamfer_corners: [0.0; 4],
                card_radius: 16.0,
                border_width: 1.0,
                double_border_inset: 0.0,
                glass_refraction: 0.05,
                noise_amount: 0.0078,
                floating_island_chrome: false,
                ambient_mult: [1.06, 0.96, 0.94],
                ambient_screen: [0.11, 0.06, 0.07],
            },

            // ── 11 · Gemini 星语猫娘 · Starcat（深午夜蓝星穹 + 异色瞳星辉金×蔷薇粉 + 极光双细线） ──
            ThemeId::GeminiStarcat => ThemePalette {
                id: self,
                surface_0: Color32::from_rgb(0x06, 0x09, 0x18),
                surface_1: Color32::from_rgb(0x0B, 0x10, 0x24),
                surface_2: Color32::from_rgb(0x13, 0x1B, 0x3A),
                surface_3: Color32::from_rgb(0x1A, 0x24, 0x4A),
                surface_4: Color32::from_rgb(0x22, 0x2F, 0x5E),
                bg_void: Color32::from_rgb(0x06, 0x09, 0x18),
                bg_deep: Color32::from_rgb(0x03, 0x05, 0x10),
                bg_card: Color32::from_rgb(0x0B, 0x10, 0x24),
                bg_elevated: Color32::from_rgb(0x13, 0x1B, 0x3A),
                bg_input: Color32::from_rgb(0x08, 0x0D, 0x20),
                bg_chrome: Color32::from_rgba_unmultiplied(9, 13, 30, 236),
                bg_glass: Color32::from_rgba_unmultiplied(11, 16, 36, 174),
                bg_glass_strong: Color32::from_rgba_unmultiplied(15, 22, 48, 206),
                bg_tray: Color32::from_rgba_unmultiplied(8, 12, 28, 226),
                hairline: Color32::from_rgb(0x31, 0x3D, 0x6B),
                specular_rim: Color32::from_rgb(0xF6, 0xEC, 0xFF),
                border_glass: Color32::from_rgb(0x36, 0x43, 0x73),
                border_glow: Color32::from_rgba_unmultiplied(245, 154, 194, 140),
                accent_primary: Color32::from_rgb(0xF6, 0xC8, 0x6E), // 异色瞳星辉金
                accent_secondary: Color32::from_rgb(0xF5, 0x9A, 0xC2), // 异色瞳蔷薇粉
                accent_highlight: Color32::from_rgb(0xC7, 0xA6, 0xFF), // 极光丁香紫
                accent_warm: Color32::from_rgb(0xF6, 0xC8, 0x6E),
                semantic_ok: Color32::from_rgb(0x5C, 0xE6, 0xC8),
                semantic_warn: Color32::from_rgb(0xF6, 0xC8, 0x6E),
                semantic_err: Color32::from_rgb(0xFF, 0x8A, 0xA8),
                semantic_info: Color32::from_rgb(0x9B, 0xB6, 0xFF),
                semantic_accent_soft: Color32::from_rgba_unmultiplied(0xD4, 0xBA, 0xFF, 38),
                seal_red: Color32::from_rgb(0xFF, 0x8A, 0xA8),
                decor_seal: Color32::from_rgb(0xF5, 0x9A, 0xC2),
                decor_bookmark_primary: Color32::from_rgb(0xF6, 0xC8, 0x6E),
                decor_bookmark_secondary: Color32::from_rgb(0xF5, 0x9A, 0xC2),
                decor_double_rim: Color32::from_rgba_unmultiplied(0xF6, 0xC8, 0x6E, 140),
                code_bg: Color32::from_rgb(0x07, 0x0B, 0x1C),
                code_text: Color32::from_rgb(0xE6, 0xEC, 0xFF),
                text_primary: Color32::from_rgb(0xF3, 0xF5, 0xFF),
                text_secondary: Color32::from_rgb(0xB8, 0xC3, 0xE6),
                text_muted: Color32::from_rgb(0x8F, 0x9D, 0xC6),
                is_light: false,
                use_chamfer: false,
                chamfer_px: 0.0,
                chamfer_corners: [0.0; 4],
                card_radius: 16.0,
                border_width: 1.0,
                double_border_inset: 3.0,
                glass_refraction: 0.05,
                noise_amount: 0.0078,
                floating_island_chrome: false,
                ambient_mult: [0.95, 0.94, 1.04],
                ambient_screen: [0.03, 0.02, 0.06],
            },

            // ── 12 · P3R ION · P3R Reload（深钴午夜 #050C1F + 冰电青 #49E6FF + 星穹紫 #AE9DFF + 安全明黄 #FFE100 + 绯红印记 #E11D48） ──
            ThemeId::P3rReload => ThemePalette {
                id: self,
                surface_0: Color32::from_rgb(0x05, 0x0C, 0x1F),
                surface_1: Color32::from_rgb(0x08, 0x15, 0x38),
                surface_2: Color32::from_rgb(0x0D, 0x1F, 0x4F),
                surface_3: Color32::from_rgb(0x13, 0x2B, 0x69),
                surface_4: Color32::from_rgb(0x1A, 0x37, 0x80),
                bg_void: Color32::from_rgb(0x03, 0x07, 0x14),
                bg_deep: Color32::from_rgb(0x02, 0x05, 0x10),
                bg_card: Color32::from_rgb(0x08, 0x15, 0x38),
                bg_elevated: Color32::from_rgb(0x0E, 0x24, 0x5E),
                bg_input: Color32::from_rgb(0x06, 0x10, 0x29),
                bg_chrome: Color32::from_rgba_unmultiplied(5, 12, 31, 240),
                bg_glass: Color32::from_rgba_unmultiplied(8, 21, 56, 198),
                bg_glass_strong: Color32::from_rgba_unmultiplied(8, 21, 56, 228),
                bg_tray: Color32::from_rgba_unmultiplied(5, 13, 34, 232),
                hairline: Color32::from_rgb(0x2D, 0x56, 0xA3),
                specular_rim: Color32::from_rgb(0xDD, 0xF9, 0xFF),
                border_glass: Color32::from_rgb(0x24, 0x4B, 0x94),
                border_glow: Color32::from_rgba_unmultiplied(73, 230, 255, 158),
                accent_primary: Color32::from_rgb(0x49, 0xE6, 0xFF), // 冰电青 (AAA)
                accent_secondary: Color32::from_rgb(0xAE, 0x9D, 0xFF), // 星穹紫 (>= 5.2:1 on surface_4)
                accent_highlight: Color32::from_rgb(0x7A, 0xF0, 0xFF), // 高能电光青
                accent_warm: Color32::from_rgb(0xFF, 0xE1, 0x00),      // P3R 安全明黄完成与确认
                semantic_ok: Color32::from_rgb(0x3B, 0xE8, 0xB0),
                semantic_warn: Color32::from_rgb(0xFF, 0xBE, 0x55),
                semantic_err: Color32::from_rgb(0xFF, 0x7C, 0x9A),
                semantic_info: Color32::from_rgb(0x49, 0xE6, 0xFF),
                semantic_accent_soft: Color32::from_rgba_unmultiplied(73, 230, 255, 38),
                seal_red: Color32::from_rgb(0xFF, 0x7C, 0x9A),
                decor_seal: Color32::from_rgb(0xE1, 0x1D, 0x48), // 战术绯红印记 (#E11D48)
                decor_bookmark_primary: Color32::from_rgb(0x49, 0xE6, 0xFF),
                decor_bookmark_secondary: Color32::from_rgb(0xE1, 0x1D, 0x48),
                decor_double_rim: Color32::TRANSPARENT,
                code_bg: Color32::from_rgb(0x04, 0x0A, 0x1A),
                code_text: Color32::from_rgb(0xE6, 0xF4, 0xFF),
                text_primary: Color32::from_rgb(0xF5, 0xFA, 0xFF), // 冰白正文 (AAA)
                text_secondary: Color32::from_rgb(0xB6, 0xD8, 0xFA),
                text_muted: Color32::from_rgb(0x9A, 0xC0, 0xEA),
                is_light: false,
                use_chamfer: false,
                chamfer_px: 10.0,
                chamfer_corners: [0.0, 12.0, 0.0, 12.0],
                card_radius: 14.0,
                border_width: 1.2,
                double_border_inset: 0.0,
                glass_refraction: 0.05,
                noise_amount: 0.0078,
                floating_island_chrome: false,
                ambient_mult: [0.88, 0.96, 1.12],
                ambient_screen: [0.03, 0.08, 0.20],
            },

            // ── 13 · 视界瓷白 · Horizon Porcelain（瓷白晴空液态玻璃 + 悬浮灵动岛 + 光学内棱镜高光） ──
            ThemeId::HorizonPorcelain => ThemePalette {
                id: self,
                surface_0: Color32::from_rgb(0xF3, 0xF7, 0xFD),
                surface_1: Color32::from_rgb(0xFB, 0xFD, 0xFF),
                surface_2: Color32::from_rgb(0xEA, 0xF0, 0xFA),
                surface_3: Color32::from_rgb(0xDF, 0xE9, 0xF7),
                surface_4: Color32::from_rgb(0xFF, 0xFF, 0xFF),
                bg_void: Color32::from_rgb(0xE6, 0xEF, 0xFA),
                bg_deep: Color32::from_rgb(0xD8, 0xE5, 0xF6),
                bg_card: Color32::from_rgb(0xFB, 0xFD, 0xFF),
                bg_elevated: Color32::from_rgb(0xE8, 0xF0, 0xFC),
                bg_input: Color32::from_rgb(0xFF, 0xFF, 0xFF),
                bg_chrome: Color32::from_rgba_unmultiplied(246, 250, 255, 240),
                bg_glass: Color32::from_rgba_unmultiplied(255, 255, 255, 198),
                bg_glass_strong: Color32::from_rgba_unmultiplied(255, 255, 255, 232),
                bg_tray: Color32::from_rgba_unmultiplied(234, 242, 252, 238),
                hairline: Color32::from_rgb(0x98, 0xB3, 0xDB),
                specular_rim: Color32::from_rgb(0xFF, 0xFF, 0xFF),
                border_glass: Color32::from_rgb(0xD8, 0xE6, 0xFA),
                border_glow: Color32::from_rgba_unmultiplied(29, 91, 255, 126),
                accent_primary: Color32::from_rgb(0x16, 0x46, 0xCC), // 皇家钴蓝 (>= 6.2:1 on surface_3)
                accent_secondary: Color32::from_rgb(0x03, 0x5E, 0x91), // 晴空深蓝 (>= 5.6:1 on surface_3)
                accent_highlight: Color32::from_rgb(0x13, 0x3E, 0xB0),
                accent_warm: Color32::from_rgb(0x96, 0x44, 0x06),
                semantic_ok: Color32::from_rgb(0x04, 0x6A, 0x4C),
                semantic_warn: Color32::from_rgb(0x96, 0x44, 0x06),
                semantic_err: Color32::from_rgb(0xAE, 0x12, 0x38),
                semantic_info: Color32::from_rgb(0x03, 0x5E, 0x91),
                semantic_accent_soft: Color32::from_rgba_unmultiplied(24, 79, 224, 28),
                seal_red: Color32::from_rgb(0xAE, 0x12, 0x38),
                decor_seal: Color32::from_rgb(0x18, 0x4F, 0xE0),
                decor_bookmark_primary: Color32::from_rgb(0x18, 0x4F, 0xE0),
                decor_bookmark_secondary: Color32::from_rgb(0x02, 0x84, 0xC7),
                decor_double_rim: Color32::from_rgba_unmultiplied(255, 255, 255, 224), // 光学内棱镜白光边
                code_bg: Color32::from_rgb(0xED, 0xF3, 0xFC),
                code_text: Color32::from_rgb(0x0D, 0x23, 0x56),
                text_primary: Color32::from_rgb(0x0B, 0x1E, 0x46), // 深渊钴蓝水墨 (AAA)
                text_secondary: Color32::from_rgb(0x23, 0x41, 0x70),
                text_muted: Color32::from_rgb(0x3D, 0x5B, 0x88),
                is_light: true,
                use_chamfer: false,
                chamfer_px: 0.0,
                chamfer_corners: [0.0; 4],
                card_radius: 18.0,
                border_width: 1.0,
                double_border_inset: 1.5,
                glass_refraction: 0.06,
                noise_amount: 0.0078,
                floating_island_chrome: true,
                ambient_mult: [0.99, 1.01, 1.04],
                ambient_screen: [0.02, 0.04, 0.08],
            },

            // ── 14 · 事件视界 · Horizon Void（深空黑洞暗色液态玻璃 + 极光星环青紫 + 光学内棱镜高光） ──
            ThemeId::HorizonVoid => ThemePalette {
                id: self,
                surface_0: Color32::from_rgb(0x03, 0x08, 0x16),
                surface_1: Color32::from_rgb(0x09, 0x16, 0x34),
                surface_2: Color32::from_rgb(0x0F, 0x21, 0x49),
                surface_3: Color32::from_rgb(0x16, 0x2D, 0x5E),
                surface_4: Color32::from_rgb(0x1E, 0x3A, 0x75),
                bg_void: Color32::from_rgb(0x01, 0x03, 0x0A),
                bg_deep: Color32::from_rgb(0x01, 0x02, 0x07),
                bg_card: Color32::from_rgb(0x09, 0x16, 0x34),
                bg_elevated: Color32::from_rgb(0x10, 0x24, 0x4E),
                bg_input: Color32::from_rgb(0x05, 0x0E, 0x22),
                bg_chrome: Color32::from_rgba_unmultiplied(6, 14, 34, 228),
                bg_glass: Color32::from_rgba_unmultiplied(9, 22, 52, 162),
                bg_glass_strong: Color32::from_rgba_unmultiplied(9, 22, 52, 214),
                bg_tray: Color32::from_rgba_unmultiplied(6, 15, 36, 222),
                hairline: Color32::from_rgb(0x2E, 0x57, 0x92),
                specular_rim: Color32::from_rgb(0xC4, 0xEC, 0xFF),
                border_glass: Color32::from_rgb(0x28, 0x50, 0x8A),
                border_glow: Color32::from_rgba_unmultiplied(145, 212, 255, 146),
                accent_primary: Color32::from_rgb(0x38, 0xBD, 0xF8), // 冰川蓝移主色
                accent_secondary: Color32::from_rgb(0x78, 0xB8, 0xFF), // 纯正深空冰蓝 (WCAG >= 4.5:1 on surface_4)
                accent_highlight: Color32::from_rgb(0x6E, 0xE7, 0xB7), // 翡翠活跃信号
                accent_warm: Color32::from_rgb(0xFB, 0xBF, 0x24),      // 引力红移琥珀
                semantic_ok: Color32::from_rgb(0x6E, 0xE7, 0xB7),
                semantic_warn: Color32::from_rgb(0xFB, 0xBF, 0x24),
                semantic_err: Color32::from_rgb(0xFF, 0x82, 0x98),
                semantic_info: Color32::from_rgb(0x7D, 0xD3, 0xFC),
                semantic_accent_soft: Color32::from_rgba_unmultiplied(56, 189, 248, 38),
                seal_red: Color32::from_rgb(0xFF, 0x82, 0x98),
                decor_seal: Color32::from_rgb(0x38, 0xBD, 0xF8),
                decor_bookmark_primary: Color32::from_rgb(0x38, 0xBD, 0xF8),
                decor_bookmark_secondary: Color32::from_rgb(0x6E, 0xE7, 0xB7),
                decor_double_rim: Color32::from_rgba_unmultiplied(145, 212, 255, 118), // 光学内棱镜冰蓝边
                code_bg: Color32::from_rgb(0x04, 0x0C, 0x1E),
                code_text: Color32::from_rgb(0xE6, 0xF4, 0xFF),
                text_primary: Color32::from_rgb(0xF4, 0xF9, 0xFF), // 深空星白 (AAA)
                text_secondary: Color32::from_rgb(0xBF, 0xD7, 0xF0),
                text_muted: Color32::from_rgb(0x98, 0xBA, 0xDE),
                is_light: false,
                use_chamfer: false,
                chamfer_px: 0.0,
                chamfer_corners: [0.0; 4],
                card_radius: 18.0,
                border_width: 1.0,
                double_border_inset: 1.5,
                glass_refraction: 0.06,
                noise_amount: 0.0078,
                floating_island_chrome: true,
                ambient_mult: [0.89, 0.95, 1.10],
                ambient_screen: [0.02, 0.07, 0.16],
            },
            ThemeId::TideLetterR2 => tide_r2_palette_for(self),

            // ── 16 · 终末纪元 · Endfield（工业协议蓝图：深钛炭黑 #0B0D10/#121519/#191D23 + 安全明黄 #FFE100 + 战术青 #00D4AA） ──
            ThemeId::EndfieldIndustrial => ThemePalette {
                id: self,
                surface_0: Color32::from_rgb(0x0B, 0x0D, 0x10),
                surface_1: Color32::from_rgb(0x12, 0x15, 0x19),
                surface_2: Color32::from_rgb(0x19, 0x1D, 0x23),
                surface_3: Color32::from_rgb(0x1E, 0x23, 0x2A),
                surface_4: Color32::from_rgb(0x23, 0x29, 0x31),
                bg_void: Color32::from_rgb(0x0B, 0x0D, 0x10),
                bg_deep: Color32::from_rgb(0x07, 0x09, 0x0B),
                bg_card: Color32::from_rgb(0x12, 0x15, 0x19),
                bg_elevated: Color32::from_rgb(0x19, 0x1D, 0x23),
                bg_input: Color32::from_rgb(0x0E, 0x11, 0x15),
                bg_chrome: Color32::from_rgba_unmultiplied(11, 13, 16, 246),
                bg_glass: Color32::from_rgba_unmultiplied(15, 18, 23, 214),
                bg_glass_strong: Color32::from_rgba_unmultiplied(19, 23, 29, 228),
                bg_tray: Color32::from_rgba_unmultiplied(11, 13, 16, 238),
                hairline: Color32::from_rgb(0x3A, 0x43, 0x4E), // 建筑钢灰标尺边线 (>= 1.83:1 on surface_1)
                specular_rim: Color32::from_rgb(0xE8, 0xEC, 0xF0),
                border_glass: Color32::from_rgb(0x4F, 0x5A, 0x66), // 建筑钢灰强标尺边线
                border_glow: Color32::from_rgba_unmultiplied(255, 225, 0, 152),
                accent_primary: Color32::from_rgb(0xFF, 0xE1, 0x00), // 工业安全明黄 (> 14:1 on #0B0D10, > 11:1 on surface_4)
                accent_secondary: Color32::from_rgb(0x00, 0xD4, 0xAA), // 战术青 (> 7.7:1 on surface_4)
                accent_highlight: Color32::from_rgb(0xFF, 0xEE, 0x55),
                accent_warm: Color32::from_rgb(0xFF, 0xE1, 0x00),
                semantic_ok: Color32::from_rgb(0x00, 0xD4, 0xAA), // 战术青
                semantic_warn: Color32::from_rgb(0xFF, 0xE1, 0x00), // 安全明黄
                semantic_err: Color32::from_rgb(0xFF, 0x6B, 0x4A), // 警报橙红高亮前景 (>= 5.1:1 on surface_4)
                semantic_info: Color32::from_rgb(0x5C, 0xC8, 0xFF),
                semantic_accent_soft: Color32::from_rgba_unmultiplied(255, 225, 0, 34),
                seal_red: Color32::from_rgb(0xFF, 0x6B, 0x4A),
                decor_seal: Color32::from_rgb(0xFF, 0x4D, 0x2D), // 原生终末地警报橙红印记 (#FF4D2D)
                decor_bookmark_primary: Color32::from_rgb(0xFF, 0xE1, 0x00),
                decor_bookmark_secondary: Color32::from_rgb(0x00, 0xD4, 0xAA),
                decor_double_rim: Color32::TRANSPARENT,
                code_bg: Color32::from_rgb(0x0B, 0x0D, 0x10),
                code_text: Color32::from_rgb(0xE8, 0xEC, 0xF0),
                text_primary: Color32::from_rgb(0xE8, 0xEC, 0xF0), // 冷白钛灰 (> 11.4:1 on surface_4)
                text_secondary: Color32::from_rgb(0x9A, 0xA5, 0xB1), // 次正文 (> 5.4:1 on surface_4)
                text_muted: Color32::from_rgb(0x8B, 0x97, 0xA4),   // 弱元信息 (>= 4.9:1 on surface_4)
                is_light: false,
                use_chamfer: true,
                chamfer_px: 14.0,
                chamfer_corners: [2.0, 14.0, 2.0, 14.0],
                card_radius: 0.0,
                border_width: 1.15,
                double_border_inset: 0.0,
                glass_refraction: 0.0,
                noise_amount: 0.0078,
                floating_island_chrome: false,
                ambient_mult: [0.97, 0.98, 0.99],
                ambient_screen: [0.03, 0.03, 0.01],
            },

            // ── 18 · 暖亚麻昼织 · Weave Linen（JOUSKA 织我 WCAG 2.1 AAA 昼读纸墨） ──
            // 暖亚麻 #F7F2E8/#FCF9F2 + 松烟深墨 #231B15 (14.82:1) + 织蓝 #234B7A (8.61:1) + 虚线缝合分隔
            ThemeId::WeaveLinenDay => ThemePalette {
                id: self,
                surface_0: Color32::from_rgb(0xF7, 0xF2, 0xE8),
                surface_1: Color32::from_rgb(0xFC, 0xF9, 0xF2),
                surface_2: Color32::from_rgb(0xF5, 0xEF, 0xE3),
                surface_3: Color32::from_rgb(0xEF, 0xE8, 0xDB),
                surface_4: Color32::from_rgb(0xEA, 0xE1, 0xD1),
                bg_void: Color32::from_rgb(0xF7, 0xF2, 0xE8),
                bg_deep: Color32::from_rgb(0xEF, 0xE8, 0xDB),
                bg_card: Color32::from_rgb(0xFC, 0xF9, 0xF2),
                bg_elevated: Color32::from_rgb(0xFF, 0xFD, 0xF8),
                bg_input: Color32::from_rgb(0xFF, 0xFD, 0xF9),
                bg_chrome: Color32::from_rgba_unmultiplied(247, 242, 232, 244),
                bg_glass: Color32::from_rgba_unmultiplied(252, 249, 242, 234),
                bg_glass_strong: Color32::from_rgba_unmultiplied(255, 253, 248, 246),
                bg_tray: Color32::from_rgba_unmultiplied(239, 232, 219, 236),
                hairline: Color32::from_rgb(0x9E, 0x89, 0x74), // 橡木细线 (>= 3.0:1 on #FCF9F2)
                specular_rim: Color32::from_rgb(0xFF, 0xFD, 0xF8),
                border_glass: Color32::from_rgb(0xB8, 0xA4, 0x8E),
                border_glow: Color32::from_rgba_unmultiplied(35, 75, 122, 118),
                accent_primary: Color32::from_rgb(0x23, 0x4B, 0x7A), // 织蓝 AAA (8.61:1 on #F7F2E8)
                accent_secondary: Color32::from_rgb(0x8C, 0x4E, 0x12), // 暖橡木琥珀 (>= 5.2:1 on surface_4)
                accent_highlight: Color32::from_rgb(0x1A, 0x3B, 0x63),
                accent_warm: Color32::from_rgb(0x8C, 0x4E, 0x12),
                semantic_ok: Color32::from_rgb(0x23, 0x5A, 0x38), // 深鼠尾草绿
                semantic_warn: Color32::from_rgb(0x87, 0x4B, 0x0E), // 深暖琥珀
                semantic_err: Color32::from_rgb(0x99, 0x2F, 0x28), // 锈红朱印
                semantic_info: Color32::from_rgb(0x23, 0x4B, 0x7A),
                semantic_accent_soft: Color32::from_rgba_unmultiplied(35, 75, 122, 26),
                seal_red: Color32::from_rgb(0x99, 0x2F, 0x28),
                decor_seal: Color32::from_rgb(0xA6, 0x3A, 0x32),
                decor_bookmark_primary: Color32::from_rgb(0x23, 0x4B, 0x7A),
                decor_bookmark_secondary: Color32::from_rgb(0x9C, 0x5D, 0x16),
                decor_double_rim: Color32::TRANSPARENT,
                code_bg: Color32::from_rgb(0xF2, 0xEC, 0xE0),
                code_text: Color32::from_rgb(0x23, 0x1B, 0x15),
                text_primary: Color32::from_rgb(0x23, 0x1B, 0x15), // 14.82:1 AAA
                text_secondary: Color32::from_rgb(0x4E, 0x3F, 0x33), // >= 7.8:1 AAA
                text_muted: Color32::from_rgb(0x63, 0x52, 0x44), // >= 5.3:1 AA+ on surface_4
                is_light: true,
                use_chamfer: false,
                chamfer_px: 0.0,
                chamfer_corners: [0.0; 4],
                card_radius: 10.0,
                border_width: 0.9,
                double_border_inset: 0.0,
                glass_refraction: 0.0,
                noise_amount: 0.0078,
                floating_island_chrome: false,
                ambient_mult: [1.02, 1.0, 0.96],
                ambient_screen: [0.03, 0.02, 0.0],
            },

            // ── 19 · 深海靛夜织 · Weave Indigo（JOUSKA 织我 WCAG 2.1 AAA 夜读纸墨） ──
            // 深海靛 #0D1522/#142033 + 暖羊皮白 #F1EADF (13.91:1) + 月光靛青 #7AB4F5 (7.45:1) + 暖灯琥珀 #F2BE6B
            ThemeId::WeaveIndigoNight => ThemePalette {
                id: self,
                surface_0: Color32::from_rgb(0x0D, 0x15, 0x22),
                surface_1: Color32::from_rgb(0x14, 0x20, 0x33),
                surface_2: Color32::from_rgb(0x1A, 0x28, 0x40),
                surface_3: Color32::from_rgb(0x1E, 0x2E, 0x47),
                surface_4: Color32::from_rgb(0x23, 0x35, 0x52),
                bg_void: Color32::from_rgb(0x0D, 0x15, 0x22),
                bg_deep: Color32::from_rgb(0x09, 0x0F, 0x19),
                bg_card: Color32::from_rgb(0x14, 0x20, 0x33),
                bg_elevated: Color32::from_rgb(0x1E, 0x2E, 0x47),
                bg_input: Color32::from_rgb(0x10, 0x1A, 0x2A),
                bg_chrome: Color32::from_rgba_unmultiplied(13, 21, 34, 244),
                bg_glass: Color32::from_rgba_unmultiplied(20, 32, 51, 224),
                bg_glass_strong: Color32::from_rgba_unmultiplied(26, 40, 64, 238),
                bg_tray: Color32::from_rgba_unmultiplied(13, 21, 34, 236),
                hairline: Color32::from_rgb(0x43, 0x5B, 0x7D), // 深靛细线 (>= 2.2:1 on #142033)
                specular_rim: Color32::from_rgb(0xD8, 0xE6, 0xF8),
                border_glass: Color32::from_rgb(0x37, 0x4E, 0x6E),
                border_glow: Color32::from_rgba_unmultiplied(122, 180, 245, 128),
                accent_primary: Color32::from_rgb(0x7A, 0xB4, 0xF5), // 月光靛青 AAA
                accent_secondary: Color32::from_rgb(0xF2, 0xBE, 0x6B), // 暖灯琥珀
                accent_highlight: Color32::from_rgb(0x9B, 0xC9, 0xFF),
                accent_warm: Color32::from_rgb(0xF2, 0xBE, 0x6B),
                semantic_ok: Color32::from_rgb(0x7F, 0xD1, 0xA1), // 夜雾鼠尾草
                semantic_warn: Color32::from_rgb(0xF2, 0xBE, 0x6B), // 暖灯琥珀
                semantic_err: Color32::from_rgb(0xF4, 0x94, 0x8C), // 珊瑚朱印
                semantic_info: Color32::from_rgb(0x8A, 0xBD, 0xF7),
                semantic_accent_soft: Color32::from_rgba_unmultiplied(122, 180, 245, 32),
                seal_red: Color32::from_rgb(0xF4, 0x94, 0x8C),
                decor_seal: Color32::from_rgb(0xF2, 0xBE, 0x6B),
                decor_bookmark_primary: Color32::from_rgb(0x7A, 0xB4, 0xF5),
                decor_bookmark_secondary: Color32::from_rgb(0xF2, 0xBE, 0x6B),
                decor_double_rim: Color32::TRANSPARENT,
                code_bg: Color32::from_rgb(0x0A, 0x11, 0x1C),
                code_text: Color32::from_rgb(0xF1, 0xEA, 0xDF),
                text_primary: Color32::from_rgb(0xF1, 0xEA, 0xDF), // 13.91:1 AAA
                text_secondary: Color32::from_rgb(0xC5, 0xD1, 0xE3), // >= 8.5:1 AAA
                text_muted: Color32::from_rgb(0x9A, 0xB0, 0xCE), // >= 6.0:1 AA+ on surface_4
                is_light: false,
                use_chamfer: false,
                chamfer_px: 0.0,
                chamfer_corners: [0.0; 4],
                card_radius: 10.0,
                border_width: 0.9,
                double_border_inset: 0.0,
                glass_refraction: 0.0,
                noise_amount: 0.0078,
                floating_island_chrome: false,
                ambient_mult: [0.92, 0.96, 1.05],
                ambient_screen: [0.02, 0.04, 0.09],
            },
        }
    }
}

/// Tide R2's desktop palette, applied through the dynamic `ThemeKey::Custom("tide-r2")`
/// path so the compiled `ThemeId` enum and its legacy match sites stay stable.
pub fn tide_r2_palette() -> ThemePalette {
    tide_r2_palette_for(ThemeId::TideLetterR2)
}

fn tide_r2_palette_for(id: ThemeId) -> ThemePalette {
    let mut p = ThemeId::HorizonPorcelain.palette();
    let c = |r, g, b| Color32::from_rgb(r, g, b);
    p.id = id;
    p.surface_0 = c(0xEC, 0xF1, 0xF3);
    p.surface_1 = c(0xF5, 0xFA, 0xF6);
    p.surface_2 = c(0xFF, 0xFF, 0xFF);
    p.surface_3 = c(0xF5, 0xFA, 0xF6);
    p.surface_4 = c(0xEC, 0xF1, 0xF3);
    p.bg_void = c(0xEC, 0xF1, 0xF3);
    p.bg_deep = c(0xEC, 0xF1, 0xF3);
    p.bg_card = c(0xF5, 0xFA, 0xF6);
    p.bg_elevated = c(0xFF, 0xFF, 0xFF);
    p.bg_input = c(0xFF, 0xFF, 0xFF);
    p.bg_chrome = c(0xEC, 0xF1, 0xF3);
    p.bg_glass = c(0xF5, 0xFA, 0xF6);
    p.bg_glass_strong = c(0xF5, 0xFA, 0xF6);
    p.bg_tray = c(0xF5, 0xFA, 0xF6);
    p.hairline = c(0x96, 0xA9, 0xBB);
    p.border_glass = c(0x96, 0xA9, 0xBB);
    p.border_glow = c(0x96, 0xA9, 0xBB);
    p.accent_primary = c(0x00, 0x2F, 0xA7);
    p.accent_secondary = c(0x3A, 0x5B, 0x79);
    p.accent_highlight = c(0x00, 0x2F, 0xA7);
    p.accent_warm = c(0x84, 0x40, 0x08);
    p.semantic_ok = c(0x00, 0x5E, 0x53);
    p.semantic_warn = c(0x84, 0x40, 0x08);
    p.semantic_err = c(0x98, 0x26, 0x23);
    p.semantic_info = c(0x3F, 0x50, 0x66);
    p.semantic_accent_soft = Color32::from_rgba_unmultiplied(0, 47, 167, 20);
    p.seal_red = c(0x98, 0x26, 0x23);
    p.decor_seal = c(0x10, 0x23, 0x2C);
    p.decor_bookmark_primary = c(0x00, 0x2F, 0xA7);
    p.decor_bookmark_secondary = c(0x3A, 0x5B, 0x79);
    p.decor_double_rim = Color32::TRANSPARENT;
    p.code_bg = c(0xF5, 0xFA, 0xF6);
    p.code_text = c(0x08, 0x19, 0x22);
    p.text_primary = c(0x08, 0x19, 0x22);
    p.text_secondary = c(0x3F, 0x50, 0x66);
    p.text_muted = c(0x3F, 0x50, 0x66);
    p.is_light = true;
    p.use_chamfer = false;
    p.chamfer_px = 0.0;
    p.chamfer_corners = [0.0; 4];
    p.card_radius = 2.0;
    p.border_width = 1.0;
    p.double_border_inset = 0.0;
    p.glass_refraction = 0.0;
    p.noise_amount = 0.0;
    p.floating_island_chrome = false;
    p
}

// ═════════════════════════════════════════════════════════════════════════════
// 5 轴主题定制底座 (ThemeOverrides: 配色 / 背景 / 表面材质 / 动效 / 排印字号)
// ═════════════════════════════════════════════════════════════════════════════

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BackdropMode {
    #[default]
    Image,
    Ambient,
    Minimal,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SurfaceStyleOverride {
    Glass,
    LiquidGlass,
    Paper,
    Chamfer,
    Bookmark,
    DoubleRim,
    Solid,
    #[serde(alias = "tactical-hud", alias = "tactical_hud", alias = "TacticalHud")]
    TacticalHud,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MotionMode {
    #[default]
    Full,
    Reduced,
    Off,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ThemeOverrides {
    pub palette_theme_id: Option<ThemeId>,
    pub backdrop_mode: BackdropMode,
    pub backdrop_opacity: f32,
    pub surface_style: Option<SurfaceStyleOverride>,
    pub glass_blur_px: Option<u8>,
    pub motion_mode: MotionMode,
    pub font_scale: f32,
    pub sync_avatar_on_theme_change: bool,
    /// 读写态背景自动降噪（对话/记忆/日志阅读时将背景透明度压低至 `<= 0.20`，灵境舞台保持全氛围）。
    #[serde(default = "default_true")]
    pub reading_dim_backdrop: bool,
    /// HORIZON 绕边情绪流光边框开关。
    #[serde(default = "default_true")]
    pub mood_border_beam: bool,
    /// 当前选用的 P3R 角色高清壁纸 slug（例如 `"deepseek_s2"`）。
    #[serde(default)]
    pub p3r_wallpaper_slug: Option<String>,
    /// 当前选用的 P3R 九姐妹角色专属色板 ID（`"gemini" | "deepseek" | "gpt" | "claude" | "kimi" | "qwen" | "minimax" | "grok" | "glm"`）。
    #[serde(default)]
    pub p3r_cast_id: Option<String>,
}

#[inline]
fn default_true() -> bool {
    true
}

impl Default for ThemeOverrides {
    fn default() -> Self {
        Self {
            palette_theme_id: None,
            backdrop_mode: BackdropMode::Image,
            backdrop_opacity: 1.0,
            surface_style: None,
            glass_blur_px: None,
            motion_mode: MotionMode::Full,
            font_scale: 1.0,
            sync_avatar_on_theme_change: true,
            reading_dim_backdrop: true,
            mood_border_beam: true,
            p3r_wallpaper_slug: None,
            p3r_cast_id: None,
        }
    }
}

impl ThemeOverrides {
    /// 清洗越界数值与 NaN，确保运行时永不出现非法透明度、模糊度、字体比例或路径穿越 slug。
    pub fn sanitized(mut self) -> Self {
        self.backdrop_opacity = if self.backdrop_opacity.is_finite() {
            self.backdrop_opacity.clamp(0.0, 1.0)
        } else {
            1.0
        };
        self.glass_blur_px = self.glass_blur_px.map(|px| px.min(48));
        self.font_scale = if self.font_scale.is_finite() {
            self.font_scale.clamp(0.85, 1.35)
        } else {
            1.0
        };
        self.p3r_wallpaper_slug = self
            .p3r_wallpaper_slug
            .as_deref()
            .map(str::trim)
            .filter(|s| {
                !s.is_empty()
                    && !s.contains("..")
                    && !s.contains('/')
                    && !s.contains('\\')
                    && s.len() <= 64
            })
            .map(str::to_string);
        self.p3r_cast_id = self
            .p3r_cast_id
            .as_deref()
            .and_then(normalize_p3r_cast_id)
            .map(str::to_string);
        self
    }

    /// 计算当前标签页下的生效背景不透明度：
    /// 当处于读写阅读视图且 `reading_dim_backdrop == true` 时自动压低至 `<= 0.20`，灵境舞台保持原始透明度。
    #[inline]
    #[allow(dead_code)]
    pub fn effective_backdrop_opacity(&self, is_reading_surface: bool) -> f32 {
        let base = if self.backdrop_opacity.is_finite() {
            self.backdrop_opacity.clamp(0.0, 1.0)
        } else {
            1.0
        };
        if is_reading_surface && self.reading_dim_backdrop {
            base.min(0.20)
        } else {
            base
        }
    }

    pub fn is_default(&self) -> bool {
        self.palette_theme_id.is_none()
            && self.backdrop_mode == BackdropMode::Image
            && (self.backdrop_opacity - 1.0).abs() < 1e-4
            && self.surface_style.is_none()
            && self.glass_blur_px.is_none()
            && self.motion_mode == MotionMode::Full
            && (self.font_scale - 1.0).abs() < 1e-4
            && self.sync_avatar_on_theme_change
            && self.reading_dim_backdrop
            && self.mood_border_beam
            && self.p3r_wallpaper_slug.is_none()
            && self.p3r_cast_id.is_none()
    }
}

impl ThemePalette {
    /// 统一交互芯片圆角半径：切角(3/4) / 宣纸(4) / 温室(6) / 玻璃(10)，消灭胖圆药丸串味。
    #[inline]
    pub fn chip_radius(&self) -> u8 {
        if self.use_chamfer {
            if self.chamfer_corners[0] >= 5.5 {
                4
            } else {
                3
            }
        } else if self.card_radius <= 8.0 {
            4
        } else if self.card_radius <= 13.0 {
            6
        } else {
            10
        }
    }

    /// 统一语义徽章圆角半径：切角(2/4) / 宣纸(3) / 温室(5) / 玻璃(9)。
    #[inline]
    pub fn badge_radius(&self) -> u8 {
        if self.use_chamfer {
            if self.chamfer_corners[0] >= 5.5 {
                4
            } else {
                2
            }
        } else if self.card_radius <= 8.0 {
            3
        } else if self.card_radius <= 13.0 {
            5
        } else {
            9
        }
    }

    /// 240ms 主题切换全量色板线性插值（非预乘 sRGB 四通道 + 连续几何浮点 + 离散布尔中点翻面）。
    pub fn lerp(from: &Self, to: &Self, t: f32) -> Self {
        let k = if t.is_finite() {
            t.clamp(0.0, 1.0)
        } else {
            1.0
        };
        if k <= 0.0001 {
            return *from;
        }
        if k >= 0.9999 {
            return *to;
        }
        let inv = 1.0 - k;
        let lc = |a: Color32, b: Color32| -> Color32 {
            let [ar, ag, ab, aa] = a.to_srgba_unmultiplied();
            let [br, bg, bb, ba] = b.to_srgba_unmultiplied();
            Color32::from_rgba_unmultiplied(
                (ar as f32 * inv + br as f32 * k).round() as u8,
                (ag as f32 * inv + bg as f32 * k).round() as u8,
                (ab as f32 * inv + bb as f32 * k).round() as u8,
                (aa as f32 * inv + ba as f32 * k).round() as u8,
            )
        };
        let lf = |a: f32, b: f32| -> f32 { a * inv + b * k };
        let half = k >= 0.5;
        Self {
            id: if half { to.id } else { from.id },
            surface_0: lc(from.surface_0, to.surface_0),
            surface_1: lc(from.surface_1, to.surface_1),
            surface_2: lc(from.surface_2, to.surface_2),
            surface_3: lc(from.surface_3, to.surface_3),
            surface_4: lc(from.surface_4, to.surface_4),
            bg_void: lc(from.bg_void, to.bg_void),
            bg_deep: lc(from.bg_deep, to.bg_deep),
            bg_card: lc(from.bg_card, to.bg_card),
            bg_elevated: lc(from.bg_elevated, to.bg_elevated),
            bg_input: lc(from.bg_input, to.bg_input),
            bg_chrome: lc(from.bg_chrome, to.bg_chrome),
            bg_glass: lc(from.bg_glass, to.bg_glass),
            bg_glass_strong: lc(from.bg_glass_strong, to.bg_glass_strong),
            bg_tray: lc(from.bg_tray, to.bg_tray),
            hairline: lc(from.hairline, to.hairline),
            specular_rim: lc(from.specular_rim, to.specular_rim),
            border_glass: lc(from.border_glass, to.border_glass),
            border_glow: lc(from.border_glow, to.border_glow),
            accent_primary: lc(from.accent_primary, to.accent_primary),
            accent_secondary: lc(from.accent_secondary, to.accent_secondary),
            accent_highlight: lc(from.accent_highlight, to.accent_highlight),
            accent_warm: lc(from.accent_warm, to.accent_warm),
            semantic_ok: lc(from.semantic_ok, to.semantic_ok),
            semantic_warn: lc(from.semantic_warn, to.semantic_warn),
            semantic_err: lc(from.semantic_err, to.semantic_err),
            semantic_info: lc(from.semantic_info, to.semantic_info),
            semantic_accent_soft: lc(from.semantic_accent_soft, to.semantic_accent_soft),
            seal_red: lc(from.seal_red, to.seal_red),
            decor_seal: lc(from.decor_seal, to.decor_seal),
            decor_bookmark_primary: lc(from.decor_bookmark_primary, to.decor_bookmark_primary),
            decor_bookmark_secondary: lc(
                from.decor_bookmark_secondary,
                to.decor_bookmark_secondary,
            ),
            decor_double_rim: lc(from.decor_double_rim, to.decor_double_rim),
            code_bg: lc(from.code_bg, to.code_bg),
            code_text: lc(from.code_text, to.code_text),
            text_primary: lc(from.text_primary, to.text_primary),
            text_secondary: lc(from.text_secondary, to.text_secondary),
            text_muted: lc(from.text_muted, to.text_muted),
            is_light: if half { to.is_light } else { from.is_light },
            use_chamfer: if half {
                to.use_chamfer
            } else {
                from.use_chamfer
            },
            chamfer_px: lf(from.chamfer_px, to.chamfer_px),
            chamfer_corners: [
                lf(from.chamfer_corners[0], to.chamfer_corners[0]),
                lf(from.chamfer_corners[1], to.chamfer_corners[1]),
                lf(from.chamfer_corners[2], to.chamfer_corners[2]),
                lf(from.chamfer_corners[3], to.chamfer_corners[3]),
            ],
            card_radius: lf(from.card_radius, to.card_radius),
            border_width: lf(from.border_width, to.border_width),
            double_border_inset: lf(from.double_border_inset, to.double_border_inset),
            glass_refraction: lf(from.glass_refraction, to.glass_refraction),
            noise_amount: lf(from.noise_amount, to.noise_amount),
            floating_island_chrome: if half {
                to.floating_island_chrome
            } else {
                from.floating_island_chrome
            },
            ambient_mult: [
                lf(from.ambient_mult[0], to.ambient_mult[0]),
                lf(from.ambient_mult[1], to.ambient_mult[1]),
                lf(from.ambient_mult[2], to.ambient_mult[2]),
            ],
            ambient_screen: [
                lf(from.ambient_screen[0], to.ambient_screen[0]),
                lf(from.ambient_screen[1], to.ambient_screen[1]),
                lf(from.ambient_screen[2], to.ambient_screen[2]),
            ],
        }
    }
}

static ACTIVE_THEME_OVERRIDES: OnceLock<RwLock<ThemeOverrides>> = OnceLock::new();
static ACTIVE_RENDER_PALETTE: OnceLock<RwLock<Option<ThemePalette>>> = OnceLock::new();
static ACTIVE_CUSTOM_THEME_PALETTE: OnceLock<RwLock<Option<ThemePalette>>> = OnceLock::new();
static ACTIVE_CUSTOM_THEME_ID: OnceLock<RwLock<Option<String>>> = OnceLock::new();
static ACTIVE_THEME_ICON_SVGS: OnceLock<
    RwLock<std::collections::HashMap<crate::ui_kit::IconKind, String>>,
> = OnceLock::new();
static ACTIVE_PALETTE_EPOCH: AtomicU64 = AtomicU64::new(1);

pub(crate) fn palette_epoch() -> u64 {
    ACTIVE_PALETTE_EPOCH.load(Ordering::Acquire)
}

std::thread_local! {
    static CACHED_ACTIVE_PALETTE: std::cell::Cell<(u64, bool, ThemePalette)> =
        std::cell::Cell::new((0, false, ThemeId::IonTide.palette()));
}

#[inline]
fn bump_palette_epoch() {
    ACTIVE_PALETTE_EPOCH.fetch_add(1, Ordering::Release);
}

fn overrides_lock() -> &'static RwLock<ThemeOverrides> {
    ACTIVE_THEME_OVERRIDES.get_or_init(|| RwLock::new(ThemeOverrides::default()))
}

fn render_palette_lock() -> &'static RwLock<Option<ThemePalette>> {
    ACTIVE_RENDER_PALETTE.get_or_init(|| RwLock::new(None))
}

fn custom_theme_palette_lock() -> &'static RwLock<Option<ThemePalette>> {
    ACTIVE_CUSTOM_THEME_PALETTE.get_or_init(|| RwLock::new(None))
}

fn custom_theme_id_lock() -> &'static RwLock<Option<String>> {
    ACTIVE_CUSTOM_THEME_ID.get_or_init(|| RwLock::new(None))
}

fn theme_icon_svgs_lock(
) -> &'static RwLock<std::collections::HashMap<crate::ui_kit::IconKind, String>> {
    ACTIVE_THEME_ICON_SVGS.get_or_init(|| RwLock::new(std::collections::HashMap::new()))
}

/// Wave 9 P1-21：更新当前激活主题经 `resolve_icon_svg_from_dir` 校验通过的合法 SVG 图标缓存。
pub fn set_active_theme_icon_svgs(
    svgs: std::collections::HashMap<crate::ui_kit::IconKind, String>,
) {
    if let Ok(mut g) = theme_icon_svgs_lock().write() {
        *g = svgs;
    }
}

/// Wave 9 P1-21：查询当前主题是否为指定 `IconKind` 提供了校验通过的自定义 SVG；无则返回 `None` 回退原生 `paint_icon`。
#[allow(dead_code)]
pub fn active_theme_icon_svg(kind: crate::ui_kit::IconKind) -> Option<String> {
    theme_icon_svgs_lock()
        .read()
        .ok()
        .and_then(|g| g.get(&kind).cloned())
}

/// 写入或清除当前激活的动态社区主题（`ThemeKey::Custom`）运行时色板；
/// 传入 `(None, None)` 后完全还原为内置 16 主题渲染管线。
pub fn set_custom_theme_runtime(id: Option<String>, palette: Option<ThemePalette>) {
    if let Ok(mut g) = custom_theme_id_lock().write() {
        *g = id;
    }
    if let Ok(mut g) = custom_theme_palette_lock().write() {
        *g = palette;
    }
    bump_palette_epoch();
}

/// 若当前生效的是非内置社区动态主题，返回其 slug（如 `"sunset-custom"`）；内置主题返回 `None`。
#[allow(dead_code)]
pub fn active_custom_theme_id() -> Option<String> {
    custom_theme_id_lock().read().ok().and_then(|g| g.clone())
}

#[inline]
fn motion_mode_to_u8(m: MotionMode) -> u8 {
    match m {
        MotionMode::Full => 0,
        MotionMode::Reduced => 1,
        MotionMode::Off => 2,
    }
}

#[cfg(test)]
std::thread_local! {
    static TEST_LITE_MODE_OVERRIDE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

#[inline]
pub fn is_low_power_lite_mode() -> bool {
    #[cfg(test)]
    if let Some(v) = TEST_LITE_MODE_OVERRIDE.with(|c| c.get()) {
        return v;
    }
    ACTIVE_LOW_POWER_LITE_MODE.load(Ordering::Relaxed)
}

#[inline]
pub fn set_low_power_lite_mode(enabled: bool) {
    ACTIVE_LOW_POWER_LITE_MODE.store(enabled, Ordering::Relaxed);
    bump_palette_epoch();
}

#[cfg(test)]
pub fn with_test_low_power_lite_mode<R>(enabled: bool, f: impl FnOnce() -> R) -> R {
    struct Guard(Option<bool>);
    impl Drop for Guard {
        fn drop(&mut self) {
            TEST_LITE_MODE_OVERRIDE.with(|c| c.set(self.0));
        }
    }
    let prev = TEST_LITE_MODE_OVERRIDE.with(|c| c.replace(Some(enabled)));
    let _guard = Guard(prev);
    f()
}

static ACTIVE_ION_WINDOW_MODE: AtomicU8 = AtomicU8::new(1);

#[inline]
pub fn active_ion_window_mode() -> crate::ion::IonWindowMode {
    match ACTIVE_ION_WINDOW_MODE.load(Ordering::Relaxed) {
        0 => crate::ion::IonWindowMode::Home,
        2 => crate::ion::IonWindowMode::Focus,
        _ => crate::ion::IonWindowMode::Together,
    }
}

#[inline]
pub fn set_active_ion_window_mode(mode: crate::ion::IonWindowMode) {
    let encoded = match mode {
        crate::ion::IonWindowMode::Home => 0,
        crate::ion::IonWindowMode::Together => 1,
        crate::ion::IonWindowMode::Focus => 2,
    };
    ACTIVE_ION_WINDOW_MODE.store(encoded, Ordering::Relaxed);
}

#[inline]
pub fn active_motion_mode() -> MotionMode {
    if is_low_power_lite_mode() || crate::ion::is_focus_solid_canvas(active_ion_window_mode()) {
        return MotionMode::Off;
    }
    match ACTIVE_MOTION_MODE.load(Ordering::Relaxed) {
        1 => MotionMode::Reduced,
        2 => MotionMode::Off,
        _ => MotionMode::Full,
    }
}

/// 仅供测试或瞬时状态切换直接同步动效模式缓存。
#[allow(dead_code)]
pub fn set_active_motion_mode(mode: MotionMode) {
    ACTIVE_MOTION_MODE.store(motion_mode_to_u8(mode), Ordering::Relaxed);
    if let Ok(mut g) = overrides_lock().write() {
        g.motion_mode = mode;
    }
}

/// 供 240ms 主题平滑插值期间写入当前帧混合色板；收敛后传入 `None` 还原常规读取。
pub fn set_render_palette_override(palette: Option<ThemePalette>) {
    if let Ok(mut g) = render_palette_lock().write() {
        *g = palette;
    }
    bump_palette_epoch();
}

/// 零堆分配读取当前全局 `ThemeOverrides`（避免热路径反复克隆 `p3r_wallpaper_slug` / `p3r_cast_id`）。
#[inline]
pub fn with_active_theme_overrides<R>(f: impl FnOnce(&ThemeOverrides) -> R) -> R {
    if let Ok(g) = overrides_lock().read() {
        f(&g)
    } else {
        let default = ThemeOverrides::default();
        f(&default)
    }
}

/// 零堆分配读取当前生效的表面材质工艺覆盖枚举。
#[inline]
pub fn active_surface_style_override() -> Option<SurfaceStyleOverride> {
    with_active_theme_overrides(|ov| ov.surface_style)
}

/// 零堆分配计算当前主题最终生效的表面材质工艺。
#[inline]
pub fn active_effective_surface_style(tp: &ThemePalette) -> SurfaceStyleOverride {
    with_active_theme_overrides(|ov| effective_surface_style(tp, ov))
}

pub fn active_theme_overrides() -> ThemeOverrides {
    overrides_lock()
        .read()
        .map(|g| g.clone())
        .unwrap_or_default()
}

pub fn set_active_theme_overrides(overrides: ThemeOverrides) {
    let clean = overrides.sanitized();
    ACTIVE_FONT_SCALE.store(clean.font_scale.to_bits(), Ordering::Relaxed);
    ACTIVE_MOTION_MODE.store(motion_mode_to_u8(clean.motion_mode), Ordering::Relaxed);
    if let Ok(mut g) = overrides_lock().write() {
        *g = clean;
    }
    bump_palette_epoch();
}

// ═════════════════════════════════════════════════════════════════════════════
// P3R Reload 九大旗舰角色独立原生主题色板引擎（100% 满足 WCAG 2.1 AA/AAA 对比度，
// 含 ChatGPT & Qwen 高调浅色模式自动切换）
// ═════════════════════════════════════════════════════════════════════════════

/// P3R Reload 九位 AI 娘独立原生主题规格。
#[derive(Debug, Clone, Copy)]
pub struct P3rCastThemeSpec {
    pub id: &'static str,
    pub num: &'static str,
    pub name_zh: &'static str,
    pub en: &'static str,
    pub title_zh: &'static str,
    pub arcana: &'static str,
    pub tagline: &'static str,
    pub is_light: bool,
    pub surface_0: Color32,
    pub surface_1: Color32,
    pub accent_primary: Color32,
    pub accent_secondary: Color32,
    pub seal: Color32,
}

pub const P3R_CAST_THEMES: [P3rCastThemeSpec; 9] = [
    P3rCastThemeSpec {
        id: "gemini",
        num: "01",
        name_zh: "Gemini",
        en: "GEMINI",
        title_zh: "P3R 星海紫玫",
        arcana: "ARCANA XVII // THE STAR",
        tagline: "午夜星海紫底 · 玫粉星芒 · 多模态长上下文旗舰",
        is_light: false,
        surface_0: Color32::from_rgb(0x13, 0x09, 0x33),
        surface_1: Color32::from_rgb(0x1D, 0x10, 0x4D),
        accent_primary: Color32::from_rgb(0xFF, 0x72, 0xBF),
        accent_secondary: Color32::from_rgb(0xA9, 0x97, 0xFF),
        seal: Color32::from_rgb(0xFF, 0x6E, 0xC7),
    },
    P3rCastThemeSpec {
        id: "deepseek",
        num: "02",
        name_zh: "DeepSeek",
        en: "DEEPSEEK",
        title_zh: "P3R 深海钴青",
        arcana: "ARCANA IX // THE HERMIT",
        tagline: "深海钴蓝主调 · 冰电青高光 · 开源深度推理旗舰",
        is_light: false,
        surface_0: Color32::from_rgb(0x05, 0x0C, 0x1F),
        surface_1: Color32::from_rgb(0x09, 0x17, 0x38),
        accent_primary: Color32::from_rgb(0x38, 0xDC, 0xFF),
        accent_secondary: Color32::from_rgb(0x5C, 0xB4, 0xFF),
        seal: Color32::from_rgb(0xE1, 0x1D, 0x48),
    },
    P3rCastThemeSpec {
        id: "gpt",
        num: "03",
        name_zh: "ChatGPT",
        en: "CHATGPT",
        title_zh: "P3R 冰银秩序",
        arcana: "ARCANA XI // JUSTICE",
        tagline: "高调冰银雪白 · 深墨蓝正文 · 全能秩序护航",
        is_light: true,
        surface_0: Color32::from_rgb(0xE8, 0xEE, 0xF8),
        surface_1: Color32::from_rgb(0xF4, 0xF7, 0xFD),
        accent_primary: Color32::from_rgb(0x32, 0x44, 0xC2),
        accent_secondary: Color32::from_rgb(0x3E, 0x4D, 0xC0),
        seal: Color32::from_rgb(0x20, 0x26, 0x44),
    },
    P3rCastThemeSpec {
        id: "claude",
        num: "04",
        name_zh: "Claude",
        en: "CLAUDE",
        title_zh: "P3R 赤陶暖橘",
        arcana: "ARCANA I // THE MAGICIAN",
        tagline: "浓缩赤陶深底 · 琥珀暖橘 · 精密丝网克制美学",
        is_light: false,
        surface_0: Color32::from_rgb(0x1D, 0x0B, 0x05),
        surface_1: Color32::from_rgb(0x2C, 0x12, 0x09),
        accent_primary: Color32::from_rgb(0xFF, 0x9B, 0x42),
        accent_secondary: Color32::from_rgb(0xFF, 0xBB, 0x55),
        seal: Color32::from_rgb(0xE8, 0x59, 0x1C),
    },
    P3rCastThemeSpec {
        id: "kimi",
        num: "05",
        name_zh: "Kimi",
        en: "KIMI",
        title_zh: "P3R 暗月银虹",
        arcana: "ARCANA XVIII // THE MOON",
        tagline: "深邃暗月夜空 · 棱镜银蓝微光 · 百万长文扫书",
        is_light: false,
        surface_0: Color32::from_rgb(0x0B, 0x0C, 0x16),
        surface_1: Color32::from_rgb(0x14, 0x16, 0x28),
        accent_primary: Color32::from_rgb(0xA8, 0xC4, 0xFF),
        accent_secondary: Color32::from_rgb(0xC4, 0xB5, 0xFD),
        seal: Color32::from_rgb(0x38, 0xBD, 0xF8),
    },
    P3rCastThemeSpec {
        id: "qwen",
        num: "06",
        name_zh: "Qwen",
        en: "QWEN",
        title_zh: "P3R 青花瓷白",
        arcana: "ARCANA II // THE PRIESTESS",
        tagline: "高调青花瓷白 · 景泰靛蓝折扇 · 东方雅韵全栈",
        is_light: true,
        surface_0: Color32::from_rgb(0xEB, 0xF0, 0xFA),
        surface_1: Color32::from_rgb(0xF6, 0xF9, 0xFE),
        accent_primary: Color32::from_rgb(0x2B, 0x45, 0xC7),
        accent_secondary: Color32::from_rgb(0x36, 0x51, 0xD1),
        seal: Color32::from_rgb(0x1D, 0x35, 0x8A),
    },
    P3rCastThemeSpec {
        id: "minimax",
        num: "07",
        name_zh: "MiniMax",
        en: "MINIMAX",
        title_zh: "P3R 珊瑚暖绯",
        arcana: "ARCANA III // THE EMPRESS",
        tagline: "深绯酒红底色 · 珊瑚暖粉与蜜金 · 音画多模态旗舰",
        is_light: false,
        surface_0: Color32::from_rgb(0x27, 0x0B, 0x10),
        surface_1: Color32::from_rgb(0x3A, 0x12, 0x19),
        accent_primary: Color32::from_rgb(0xFF, 0x8F, 0x7D),
        accent_secondary: Color32::from_rgb(0xFF, 0xE0, 0xB5),
        seal: Color32::from_rgb(0xF2, 0x72, 0x62),
    },
    P3rCastThemeSpec {
        id: "grok",
        num: "08",
        name_zh: "Grok",
        en: "GROK",
        title_zh: "P3R 绯红熔金",
        arcana: "ARCANA 0 // THE FOOL",
        tagline: "暗红哥特墨底 · 绯红刃光与熔金王冠 · 破界先锋",
        is_light: false,
        surface_0: Color32::from_rgb(0x16, 0x09, 0x0D),
        surface_1: Color32::from_rgb(0x25, 0x0D, 0x15),
        accent_primary: Color32::from_rgb(0xFF, 0x75, 0x96),
        accent_secondary: Color32::from_rgb(0xF5, 0xC5, 0x42),
        seal: Color32::from_rgb(0xE1, 0x1D, 0x48),
    },
    P3rCastThemeSpec {
        id: "glm",
        num: "09",
        name_zh: "GLM",
        en: "GLM",
        title_zh: "P3R 墨炭翠玉",
        arcana: "ARCANA VII // THE CHARIOT",
        tagline: "冷冽深墨翠底 · 电玉翠光与冷银灰 · 全栈智谱旗舰",
        is_light: false,
        surface_0: Color32::from_rgb(0x0D, 0x14, 0x13),
        surface_1: Color32::from_rgb(0x14, 0x1E, 0x1C),
        accent_primary: Color32::from_rgb(0x34, 0xE8, 0x9E),
        accent_secondary: Color32::from_rgb(0xA3, 0xD9, 0xC9),
        seal: Color32::from_rgb(0x10, 0xB9, 0x81),
    },
];

/// 清洗并归一化 P3R 角色 ID（支持 `"claude"`、`"p3r-claude"`、`"chatgpt"`、`"p3r-chatgpt"` 等写法）。
pub fn normalize_p3r_cast_id(raw: &str) -> Option<&'static str> {
    let lower = raw.trim().to_ascii_lowercase();
    let stripped = lower
        .strip_prefix("p3r-")
        .or_else(|| lower.strip_prefix("p3r_"))
        .unwrap_or(&lower);
    match stripped {
        "gemini" => Some("gemini"),
        "deepseek" => Some("deepseek"),
        "gpt" | "chatgpt" => Some("gpt"),
        "claude" => Some("claude"),
        "kimi" => Some("kimi"),
        "qwen" => Some("qwen"),
        "minimax" => Some("minimax"),
        "grok" | "ani" => Some("grok"),
        "glm" => Some("glm"),
        _ => None,
    }
}

/// 按角色 ID 查找 `P3rCastThemeSpec`。
pub fn p3r_cast_spec(cast_id: &str) -> Option<&'static P3rCastThemeSpec> {
    let norm = normalize_p3r_cast_id(cast_id)?;
    P3R_CAST_THEMES.iter().find(|s| s.id == norm)
}

/// 构造指定 P3R 角色的完整原生 `ThemePalette`（保留 P3R 招牌斜切 `[0.0, 12.0, 0.0, 12.0]`，
/// 100% 通过 `verify_palette_wcag_compliance` 全部表面对比度门禁）。
pub fn p3r_cast_palette(cast_id: &str) -> Option<ThemePalette> {
    let norm = normalize_p3r_cast_id(cast_id)?;
    let spec = P3R_CAST_THEMES.iter().find(|s| s.id == norm)?;
    let pal = match norm {
        // 01 Gemini · P3R 星海紫玫（深色）
        "gemini" => ThemePalette {
            id: ThemeId::P3rReload,
            surface_0: Color32::from_rgb(0x13, 0x09, 0x33),
            surface_1: Color32::from_rgb(0x1D, 0x10, 0x4D),
            surface_2: Color32::from_rgb(0x22, 0x13, 0x57),
            surface_3: Color32::from_rgb(0x27, 0x17, 0x61),
            surface_4: Color32::from_rgb(0x2D, 0x1B, 0x6E),
            bg_void: Color32::from_rgb(0x0E, 0x06, 0x26),
            bg_deep: Color32::from_rgb(0x0A, 0x04, 0x1C),
            bg_card: Color32::from_rgb(0x1D, 0x10, 0x4D),
            bg_elevated: Color32::from_rgb(0x24, 0x14, 0x5E),
            bg_input: Color32::from_rgb(0x16, 0x0B, 0x3C),
            bg_chrome: Color32::from_rgba_unmultiplied(19, 9, 51, 240),
            bg_glass: Color32::from_rgba_unmultiplied(29, 16, 77, 198),
            bg_glass_strong: Color32::from_rgba_unmultiplied(29, 16, 77, 228),
            bg_tray: Color32::from_rgba_unmultiplied(22, 11, 60, 234),
            hairline: Color32::from_rgb(0x52, 0x3E, 0x99),
            specular_rim: Color32::from_rgb(0xFF, 0xE6, 0xF5),
            border_glass: Color32::from_rgb(0x47, 0x34, 0x8A),
            border_glow: Color32::from_rgba_unmultiplied(245, 75, 166, 160),
            accent_primary: spec.accent_primary,
            accent_secondary: spec.accent_secondary,
            accent_highlight: Color32::from_rgb(0xFF, 0x9C, 0xD2),
            accent_warm: Color32::from_rgb(0xFF, 0xCE, 0x73),
            semantic_ok: Color32::from_rgb(0x4E, 0xEC, 0xC2),
            semantic_warn: Color32::from_rgb(0xFF, 0xC8, 0x62),
            semantic_err: Color32::from_rgb(0xFF, 0x85, 0xA6),
            semantic_info: Color32::from_rgb(0x88, 0xCC, 0xFF),
            semantic_accent_soft: Color32::from_rgba_unmultiplied(245, 75, 166, 40),
            seal_red: Color32::from_rgb(0xFF, 0x85, 0xA6),
            decor_seal: spec.seal,
            decor_bookmark_primary: Color32::from_rgb(0xF5, 0x4B, 0xA6),
            decor_bookmark_secondary: Color32::from_rgb(0x82, 0x68, 0xFF),
            decor_double_rim: Color32::TRANSPARENT,
            code_bg: Color32::from_rgb(0x0F, 0x07, 0x2B),
            code_text: Color32::from_rgb(0xF6, 0xEE, 0xFF),
            text_primary: Color32::from_rgb(0xFA, 0xF5, 0xFF),
            text_secondary: Color32::from_rgb(0xD5, 0xC7, 0xF5),
            text_muted: Color32::from_rgb(0xB4, 0xA2, 0xDF),
            is_light: false,
            use_chamfer: true,
            chamfer_px: 10.0,
            chamfer_corners: [0.0, 12.0, 0.0, 12.0],
            card_radius: 0.0,
            border_width: 1.2,
            double_border_inset: 0.0,
            glass_refraction: 0.05,
            noise_amount: 0.0078,
            floating_island_chrome: false,
            ambient_mult: [1.02, 0.92, 1.12],
            ambient_screen: [0.10, 0.04, 0.18],
        },
        // 02 DeepSeek · P3R 深海钴青（深色）
        "deepseek" => ThemePalette {
            id: ThemeId::P3rReload,
            surface_0: Color32::from_rgb(0x05, 0x0C, 0x1F),
            surface_1: Color32::from_rgb(0x09, 0x17, 0x38),
            surface_2: Color32::from_rgb(0x0D, 0x1F, 0x4A),
            surface_3: Color32::from_rgb(0x12, 0x29, 0x5E),
            surface_4: Color32::from_rgb(0x17, 0x33, 0x70),
            bg_void: Color32::from_rgb(0x03, 0x07, 0x14),
            bg_deep: Color32::from_rgb(0x02, 0x05, 0x10),
            bg_card: Color32::from_rgb(0x09, 0x17, 0x38),
            bg_elevated: Color32::from_rgb(0x0E, 0x23, 0x54),
            bg_input: Color32::from_rgb(0x06, 0x10, 0x29),
            bg_chrome: Color32::from_rgba_unmultiplied(5, 12, 31, 240),
            bg_glass: Color32::from_rgba_unmultiplied(9, 23, 56, 198),
            bg_glass_strong: Color32::from_rgba_unmultiplied(9, 23, 56, 228),
            bg_tray: Color32::from_rgba_unmultiplied(6, 14, 36, 234),
            hairline: Color32::from_rgb(0x2D, 0x56, 0xA3),
            specular_rim: Color32::from_rgb(0xDD, 0xF9, 0xFF),
            border_glass: Color32::from_rgb(0x24, 0x4B, 0x94),
            border_glow: Color32::from_rgba_unmultiplied(56, 220, 255, 158),
            accent_primary: spec.accent_primary,
            accent_secondary: spec.accent_secondary,
            accent_highlight: Color32::from_rgb(0x7A, 0xF0, 0xFF),
            accent_warm: Color32::from_rgb(0xFF, 0x7A, 0xA8),
            semantic_ok: Color32::from_rgb(0x3B, 0xE8, 0xB0),
            semantic_warn: Color32::from_rgb(0xFF, 0xBE, 0x55),
            semantic_err: Color32::from_rgb(0xFF, 0x7C, 0x9A),
            semantic_info: Color32::from_rgb(0x38, 0xDC, 0xFF),
            semantic_accent_soft: Color32::from_rgba_unmultiplied(56, 220, 255, 38),
            seal_red: Color32::from_rgb(0xFF, 0x7C, 0x9A),
            decor_seal: spec.seal,
            decor_bookmark_primary: Color32::from_rgb(0x38, 0xDC, 0xFF),
            decor_bookmark_secondary: Color32::from_rgb(0x14, 0x8E, 0xFF),
            decor_double_rim: Color32::TRANSPARENT,
            code_bg: Color32::from_rgb(0x04, 0x0A, 0x1A),
            code_text: Color32::from_rgb(0xE6, 0xF4, 0xFF),
            text_primary: Color32::from_rgb(0xF5, 0xFA, 0xFF),
            text_secondary: Color32::from_rgb(0xB6, 0xD8, 0xFA),
            text_muted: Color32::from_rgb(0x9A, 0xC0, 0xEA),
            is_light: false,
            use_chamfer: true,
            chamfer_px: 10.0,
            chamfer_corners: [0.0, 12.0, 0.0, 12.0],
            card_radius: 0.0,
            border_width: 1.2,
            double_border_inset: 0.0,
            glass_refraction: 0.05,
            noise_amount: 0.0078,
            floating_island_chrome: false,
            ambient_mult: [0.88, 0.96, 1.12],
            ambient_screen: [0.03, 0.08, 0.20],
        },
        // 03 ChatGPT · P3R 冰银秩序（浅色高调模式 is_light = true）
        "gpt" => ThemePalette {
            id: ThemeId::P3rReload,
            surface_0: Color32::from_rgb(0xE8, 0xEE, 0xF8),
            surface_1: Color32::from_rgb(0xF4, 0xF7, 0xFD),
            surface_2: Color32::from_rgb(0xDE, 0xE6, 0xF5),
            surface_3: Color32::from_rgb(0xD3, 0xDE, 0xF1),
            surface_4: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            bg_void: Color32::from_rgb(0xE0, 0xE8, 0xF6),
            bg_deep: Color32::from_rgb(0xD0, 0xDC, 0xF0),
            bg_card: Color32::from_rgb(0xF4, 0xF7, 0xFD),
            bg_elevated: Color32::from_rgb(0xE2, 0xEA, 0xF7),
            bg_input: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            bg_chrome: Color32::from_rgba_unmultiplied(238, 243, 252, 244),
            bg_glass: Color32::from_rgba_unmultiplied(244, 247, 253, 224),
            bg_glass_strong: Color32::from_rgba_unmultiplied(249, 251, 255, 242),
            bg_tray: Color32::from_rgba_unmultiplied(226, 234, 248, 240),
            hairline: Color32::from_rgb(0x94, 0xA6, 0xCC),
            specular_rim: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            border_glass: Color32::from_rgb(0xA4, 0xB6, 0xDA),
            border_glow: Color32::from_rgba_unmultiplied(61, 79, 212, 132),
            accent_primary: spec.accent_primary,
            accent_secondary: spec.accent_secondary,
            accent_highlight: Color32::from_rgb(0x28, 0x39, 0xB0),
            accent_warm: Color32::from_rgb(0x8C, 0x42, 0x06),
            semantic_ok: Color32::from_rgb(0x09, 0x62, 0x48),
            semantic_warn: Color32::from_rgb(0x8C, 0x42, 0x06),
            semantic_err: Color32::from_rgb(0xA6, 0x16, 0x38),
            semantic_info: Color32::from_rgb(0x1E, 0x4D, 0x9C),
            semantic_accent_soft: Color32::from_rgba_unmultiplied(61, 79, 212, 28),
            seal_red: Color32::from_rgb(0xA6, 0x16, 0x38),
            decor_seal: spec.seal,
            decor_bookmark_primary: Color32::from_rgb(0x3D, 0x4F, 0xD4),
            decor_bookmark_secondary: Color32::from_rgb(0x5A, 0x6C, 0xE0),
            decor_double_rim: Color32::TRANSPARENT,
            code_bg: Color32::from_rgb(0xE2, 0xEA, 0xF8),
            code_text: Color32::from_rgb(0x10, 0x19, 0x35),
            text_primary: Color32::from_rgb(0x10, 0x19, 0x35),
            text_secondary: Color32::from_rgb(0x27, 0x36, 0x5E),
            text_muted: Color32::from_rgb(0x3B, 0x4D, 0x7A),
            is_light: true,
            use_chamfer: true,
            chamfer_px: 10.0,
            chamfer_corners: [0.0, 12.0, 0.0, 12.0],
            card_radius: 0.0,
            border_width: 1.2,
            double_border_inset: 0.0,
            glass_refraction: 0.04,
            noise_amount: 0.0078,
            floating_island_chrome: false,
            ambient_mult: [0.98, 0.99, 1.04],
            ambient_screen: [0.03, 0.04, 0.09],
        },
        // 04 Claude · P3R 赤陶暖橘（深色）
        "claude" => ThemePalette {
            id: ThemeId::P3rReload,
            surface_0: Color32::from_rgb(0x1D, 0x0B, 0x05),
            surface_1: Color32::from_rgb(0x2C, 0x12, 0x09),
            surface_2: Color32::from_rgb(0x36, 0x17, 0x0C),
            surface_3: Color32::from_rgb(0x41, 0x1D, 0x10),
            surface_4: Color32::from_rgb(0x4D, 0x23, 0x14),
            bg_void: Color32::from_rgb(0x16, 0x08, 0x03),
            bg_deep: Color32::from_rgb(0x10, 0x05, 0x02),
            bg_card: Color32::from_rgb(0x2C, 0x12, 0x09),
            bg_elevated: Color32::from_rgb(0x38, 0x18, 0x0D),
            bg_input: Color32::from_rgb(0x22, 0x0D, 0x06),
            bg_chrome: Color32::from_rgba_unmultiplied(29, 11, 5, 240),
            bg_glass: Color32::from_rgba_unmultiplied(44, 18, 9, 200),
            bg_glass_strong: Color32::from_rgba_unmultiplied(44, 18, 9, 230),
            bg_tray: Color32::from_rgba_unmultiplied(33, 13, 6, 234),
            hairline: Color32::from_rgb(0x7A, 0x45, 0x2B),
            specular_rim: Color32::from_rgb(0xFF, 0xEC, 0xD6),
            border_glass: Color32::from_rgb(0x6E, 0x3D, 0x24),
            border_glow: Color32::from_rgba_unmultiplied(255, 155, 66, 156),
            accent_primary: spec.accent_primary,
            accent_secondary: spec.accent_secondary,
            accent_highlight: Color32::from_rgb(0xFF, 0xCE, 0x7A),
            accent_warm: Color32::from_rgb(0xFF, 0xBB, 0x55),
            semantic_ok: Color32::from_rgb(0x5E, 0xE6, 0xB8),
            semantic_warn: Color32::from_rgb(0xFF, 0xC6, 0x5E),
            semantic_err: Color32::from_rgb(0xFF, 0x8F, 0x8A),
            semantic_info: Color32::from_rgb(0x8A, 0xCB, 0xFF),
            semantic_accent_soft: Color32::from_rgba_unmultiplied(255, 155, 66, 40),
            seal_red: Color32::from_rgb(0xFF, 0x8F, 0x8A),
            decor_seal: spec.seal,
            decor_bookmark_primary: Color32::from_rgb(0xFF, 0x9B, 0x42),
            decor_bookmark_secondary: Color32::from_rgb(0xE8, 0x59, 0x1C),
            decor_double_rim: Color32::TRANSPARENT,
            code_bg: Color32::from_rgb(0x18, 0x09, 0x04),
            code_text: Color32::from_rgb(0xFF, 0xF1, 0xE4),
            text_primary: Color32::from_rgb(0xFF, 0xF6, 0xEE),
            text_secondary: Color32::from_rgb(0xE8, 0xC7, 0xB2),
            text_muted: Color32::from_rgb(0xCE, 0xA6, 0x8E),
            is_light: false,
            use_chamfer: true,
            chamfer_px: 10.0,
            chamfer_corners: [0.0, 12.0, 0.0, 12.0],
            card_radius: 0.0,
            border_width: 1.2,
            double_border_inset: 0.0,
            glass_refraction: 0.05,
            noise_amount: 0.0078,
            floating_island_chrome: false,
            ambient_mult: [1.08, 0.95, 0.88],
            ambient_screen: [0.14, 0.06, 0.02],
        },
        // 05 Kimi · P3R 暗月银虹（深色）
        "kimi" => ThemePalette {
            id: ThemeId::P3rReload,
            surface_0: Color32::from_rgb(0x0B, 0x0C, 0x16),
            surface_1: Color32::from_rgb(0x14, 0x16, 0x28),
            surface_2: Color32::from_rgb(0x1C, 0x1F, 0x37),
            surface_3: Color32::from_rgb(0x24, 0x28, 0x46),
            surface_4: Color32::from_rgb(0x2D, 0x32, 0x56),
            bg_void: Color32::from_rgb(0x08, 0x09, 0x12),
            bg_deep: Color32::from_rgb(0x05, 0x06, 0x0D),
            bg_card: Color32::from_rgb(0x14, 0x16, 0x28),
            bg_elevated: Color32::from_rgb(0x1D, 0x20, 0x39),
            bg_input: Color32::from_rgb(0x0E, 0x10, 0x1E),
            bg_chrome: Color32::from_rgba_unmultiplied(11, 12, 22, 240),
            bg_glass: Color32::from_rgba_unmultiplied(20, 22, 40, 198),
            bg_glass_strong: Color32::from_rgba_unmultiplied(20, 22, 40, 228),
            bg_tray: Color32::from_rgba_unmultiplied(14, 16, 30, 234),
            hairline: Color32::from_rgb(0x45, 0x4C, 0x7A),
            specular_rim: Color32::from_rgb(0xEE, 0xF3, 0xFF),
            border_glass: Color32::from_rgb(0x3C, 0x42, 0x6D),
            border_glow: Color32::from_rgba_unmultiplied(168, 196, 255, 152),
            accent_primary: spec.accent_primary,
            accent_secondary: spec.accent_secondary,
            accent_highlight: Color32::from_rgb(0x7D, 0xD3, 0xFC),
            accent_warm: Color32::from_rgb(0xF6, 0xCA, 0x78),
            semantic_ok: Color32::from_rgb(0x52, 0xE5, 0xC2),
            semantic_warn: Color32::from_rgb(0xF6, 0xCA, 0x78),
            semantic_err: Color32::from_rgb(0xFF, 0x88, 0xA0),
            semantic_info: Color32::from_rgb(0x7D, 0xD3, 0xFC),
            semantic_accent_soft: Color32::from_rgba_unmultiplied(168, 196, 255, 38),
            seal_red: Color32::from_rgb(0xFF, 0x88, 0xA0),
            decor_seal: spec.seal,
            decor_bookmark_primary: Color32::from_rgb(0xA8, 0xC4, 0xFF),
            decor_bookmark_secondary: Color32::from_rgb(0xC4, 0xB5, 0xFD),
            decor_double_rim: Color32::TRANSPARENT,
            code_bg: Color32::from_rgb(0x0A, 0x0B, 0x15),
            code_text: Color32::from_rgb(0xEC, 0xF0, 0xFF),
            text_primary: Color32::from_rgb(0xF5, 0xF7, 0xFF),
            text_secondary: Color32::from_rgb(0xC2, 0xCA, 0xE6),
            text_muted: Color32::from_rgb(0xA4, 0xAE, 0xD2),
            is_light: false,
            use_chamfer: true,
            chamfer_px: 10.0,
            chamfer_corners: [0.0, 12.0, 0.0, 12.0],
            card_radius: 0.0,
            border_width: 1.2,
            double_border_inset: 0.0,
            glass_refraction: 0.05,
            noise_amount: 0.0078,
            floating_island_chrome: false,
            ambient_mult: [0.94, 0.95, 1.08],
            ambient_screen: [0.04, 0.05, 0.14],
        },
        // 06 Qwen · P3R 青花瓷白（浅色高调模式 is_light = true）
        "qwen" => ThemePalette {
            id: ThemeId::P3rReload,
            surface_0: Color32::from_rgb(0xEB, 0xF0, 0xFA),
            surface_1: Color32::from_rgb(0xF6, 0xF9, 0xFE),
            surface_2: Color32::from_rgb(0xE0, 0xE7, 0xF6),
            surface_3: Color32::from_rgb(0xD5, 0xE0, 0xF3),
            surface_4: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            bg_void: Color32::from_rgb(0xE3, 0xEB, 0xF8),
            bg_deep: Color32::from_rgb(0xD2, 0xDD, 0xF2),
            bg_card: Color32::from_rgb(0xF6, 0xF9, 0xFE),
            bg_elevated: Color32::from_rgb(0xE4, 0xEC, 0xFA),
            bg_input: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            bg_chrome: Color32::from_rgba_unmultiplied(240, 245, 253, 244),
            bg_glass: Color32::from_rgba_unmultiplied(246, 249, 254, 224),
            bg_glass_strong: Color32::from_rgba_unmultiplied(250, 252, 255, 244),
            bg_tray: Color32::from_rgba_unmultiplied(229, 236, 249, 240),
            hairline: Color32::from_rgb(0x91, 0xA4, 0xCF),
            specular_rim: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            border_glass: Color32::from_rgb(0xA2, 0xB4, 0xDC),
            border_glow: Color32::from_rgba_unmultiplied(43, 69, 199, 134),
            accent_primary: spec.accent_primary,
            accent_secondary: spec.accent_secondary,
            accent_highlight: Color32::from_rgb(0x1D, 0x35, 0x8A),
            accent_warm: Color32::from_rgb(0x8D, 0x41, 0x06),
            semantic_ok: Color32::from_rgb(0x07, 0x63, 0x49),
            semantic_warn: Color32::from_rgb(0x8D, 0x41, 0x06),
            semantic_err: Color32::from_rgb(0xA8, 0x15, 0x36),
            semantic_info: Color32::from_rgb(0x1A, 0x4B, 0x9E),
            semantic_accent_soft: Color32::from_rgba_unmultiplied(43, 69, 199, 28),
            seal_red: Color32::from_rgb(0xA8, 0x15, 0x36),
            decor_seal: spec.seal,
            decor_bookmark_primary: Color32::from_rgb(0x2B, 0x45, 0xC7),
            decor_bookmark_secondary: Color32::from_rgb(0x43, 0x61, 0xEE),
            decor_double_rim: Color32::TRANSPARENT,
            code_bg: Color32::from_rgb(0xE4, 0xEC, 0xF9),
            code_text: Color32::from_rgb(0x0F, 0x1A, 0x45),
            text_primary: Color32::from_rgb(0x0F, 0x1A, 0x45),
            text_secondary: Color32::from_rgb(0x24, 0x34, 0x66),
            text_muted: Color32::from_rgb(0x3A, 0x4B, 0x80),
            is_light: true,
            use_chamfer: true,
            chamfer_px: 10.0,
            chamfer_corners: [0.0, 12.0, 0.0, 12.0],
            card_radius: 0.0,
            border_width: 1.2,
            double_border_inset: 0.0,
            glass_refraction: 0.04,
            noise_amount: 0.0078,
            floating_island_chrome: false,
            ambient_mult: [0.97, 0.99, 1.05],
            ambient_screen: [0.02, 0.04, 0.10],
        },
        // 07 MiniMax · P3R 珊瑚暖绯（深色）
        "minimax" => ThemePalette {
            id: ThemeId::P3rReload,
            surface_0: Color32::from_rgb(0x27, 0x0B, 0x10),
            surface_1: Color32::from_rgb(0x3A, 0x12, 0x19),
            surface_2: Color32::from_rgb(0x44, 0x16, 0x1F),
            surface_3: Color32::from_rgb(0x4F, 0x1B, 0x25),
            surface_4: Color32::from_rgb(0x5A, 0x20, 0x2B),
            bg_void: Color32::from_rgb(0x1E, 0x08, 0x0C),
            bg_deep: Color32::from_rgb(0x16, 0x05, 0x08),
            bg_card: Color32::from_rgb(0x3A, 0x12, 0x19),
            bg_elevated: Color32::from_rgb(0x46, 0x17, 0x20),
            bg_input: Color32::from_rgb(0x2E, 0x0D, 0x13),
            bg_chrome: Color32::from_rgba_unmultiplied(39, 11, 16, 240),
            bg_glass: Color32::from_rgba_unmultiplied(58, 18, 25, 200),
            bg_glass_strong: Color32::from_rgba_unmultiplied(58, 18, 25, 230),
            bg_tray: Color32::from_rgba_unmultiplied(45, 13, 19, 234),
            hairline: Color32::from_rgb(0x8A, 0x44, 0x4E),
            specular_rim: Color32::from_rgb(0xFF, 0xEC, 0xE6),
            border_glass: Color32::from_rgb(0x7D, 0x3C, 0x46),
            border_glow: Color32::from_rgba_unmultiplied(255, 143, 125, 156),
            accent_primary: spec.accent_primary,
            accent_secondary: spec.accent_secondary,
            accent_highlight: Color32::from_rgb(0xFF, 0xB8, 0xA8),
            accent_warm: Color32::from_rgb(0xFF, 0xE0, 0xB5),
            semantic_ok: Color32::from_rgb(0x6C, 0xEC, 0xC4),
            semantic_warn: Color32::from_rgb(0xFF, 0xD2, 0x72),
            semantic_err: Color32::from_rgb(0xFF, 0x94, 0x9C),
            semantic_info: Color32::from_rgb(0x94, 0xD2, 0xFF),
            semantic_accent_soft: Color32::from_rgba_unmultiplied(255, 143, 125, 40),
            seal_red: Color32::from_rgb(0xFF, 0x94, 0x9C),
            decor_seal: spec.seal,
            decor_bookmark_primary: Color32::from_rgb(0xFF, 0x8F, 0x7D),
            decor_bookmark_secondary: Color32::from_rgb(0xFF, 0xE0, 0xB5),
            decor_double_rim: Color32::TRANSPARENT,
            code_bg: Color32::from_rgb(0x21, 0x09, 0x0E),
            code_text: Color32::from_rgb(0xFF, 0xF0, 0xEC),
            text_primary: Color32::from_rgb(0xFF, 0xF5, 0xF2),
            text_secondary: Color32::from_rgb(0xF0, 0xCB, 0xC8),
            text_muted: Color32::from_rgb(0xD8, 0xAC, 0xAC),
            is_light: false,
            use_chamfer: true,
            chamfer_px: 10.0,
            chamfer_corners: [0.0, 12.0, 0.0, 12.0],
            card_radius: 0.0,
            border_width: 1.2,
            double_border_inset: 0.0,
            glass_refraction: 0.05,
            noise_amount: 0.0078,
            floating_island_chrome: false,
            ambient_mult: [1.09, 0.94, 0.92],
            ambient_screen: [0.16, 0.04, 0.05],
        },
        // 08 Grok · P3R 绯红熔金（深色）
        "grok" => ThemePalette {
            id: ThemeId::P3rReload,
            surface_0: Color32::from_rgb(0x16, 0x09, 0x0D),
            surface_1: Color32::from_rgb(0x25, 0x0D, 0x15),
            surface_2: Color32::from_rgb(0x30, 0x12, 0x1C),
            surface_3: Color32::from_rgb(0x3B, 0x17, 0x24),
            surface_4: Color32::from_rgb(0x46, 0x1D, 0x2C),
            bg_void: Color32::from_rgb(0x10, 0x06, 0x09),
            bg_deep: Color32::from_rgb(0x0A, 0x04, 0x06),
            bg_card: Color32::from_rgb(0x25, 0x0D, 0x15),
            bg_elevated: Color32::from_rgb(0x32, 0x13, 0x1E),
            bg_input: Color32::from_rgb(0x1B, 0x0A, 0x10),
            bg_chrome: Color32::from_rgba_unmultiplied(22, 9, 13, 242),
            bg_glass: Color32::from_rgba_unmultiplied(37, 13, 21, 202),
            bg_glass_strong: Color32::from_rgba_unmultiplied(37, 13, 21, 232),
            bg_tray: Color32::from_rgba_unmultiplied(26, 10, 16, 236),
            hairline: Color32::from_rgb(0x78, 0x3A, 0x4E),
            specular_rim: Color32::from_rgb(0xFF, 0xEB, 0xF0),
            border_glass: Color32::from_rgb(0x6B, 0x32, 0x45),
            border_glow: Color32::from_rgba_unmultiplied(255, 79, 120, 160),
            accent_primary: spec.accent_primary,
            accent_secondary: spec.accent_secondary,
            accent_highlight: Color32::from_rgb(0xFF, 0xA4, 0xBA),
            accent_warm: Color32::from_rgb(0xF5, 0xC5, 0x42),
            semantic_ok: Color32::from_rgb(0x52, 0xE6, 0xBC),
            semantic_warn: Color32::from_rgb(0xF5, 0xC5, 0x42),
            semantic_err: Color32::from_rgb(0xFF, 0x82, 0xA0),
            semantic_info: Color32::from_rgb(0x88, 0xCA, 0xFF),
            semantic_accent_soft: Color32::from_rgba_unmultiplied(255, 79, 120, 42),
            seal_red: Color32::from_rgb(0xFF, 0x82, 0xA0),
            decor_seal: spec.seal,
            decor_bookmark_primary: Color32::from_rgb(0xFF, 0x4F, 0x78),
            decor_bookmark_secondary: Color32::from_rgb(0xF5, 0xC5, 0x42),
            decor_double_rim: Color32::TRANSPARENT,
            code_bg: Color32::from_rgb(0x12, 0x07, 0x0B),
            code_text: Color32::from_rgb(0xFC, 0xEE, 0xF2),
            text_primary: Color32::from_rgb(0xFF, 0xF4, 0xF7),
            text_secondary: Color32::from_rgb(0xE2, 0xC0, 0xCA),
            text_muted: Color32::from_rgb(0xC8, 0x9F, 0xAC),
            is_light: false,
            use_chamfer: true,
            chamfer_px: 10.0,
            chamfer_corners: [0.0, 12.0, 0.0, 12.0],
            card_radius: 0.0,
            border_width: 1.2,
            double_border_inset: 0.0,
            glass_refraction: 0.05,
            noise_amount: 0.0078,
            floating_island_chrome: false,
            ambient_mult: [1.08, 0.92, 0.94],
            ambient_screen: [0.14, 0.03, 0.05],
        },
        // 09 GLM · P3R 墨炭翠玉（深色，独立电玉翠色相，彻底区分于 02 DeepSeek 深海钴青）
        "glm" => ThemePalette {
            id: ThemeId::P3rReload,
            surface_0: Color32::from_rgb(0x0D, 0x14, 0x13),
            surface_1: Color32::from_rgb(0x14, 0x1E, 0x1C),
            surface_2: Color32::from_rgb(0x1B, 0x28, 0x25),
            surface_3: Color32::from_rgb(0x22, 0x32, 0x2E),
            surface_4: Color32::from_rgb(0x29, 0x3C, 0x38),
            bg_void: Color32::from_rgb(0x08, 0x0E, 0x0D),
            bg_deep: Color32::from_rgb(0x05, 0x09, 0x08),
            bg_card: Color32::from_rgb(0x14, 0x1E, 0x1C),
            bg_elevated: Color32::from_rgb(0x1C, 0x2A, 0x27),
            bg_input: Color32::from_rgb(0x0F, 0x17, 0x16),
            bg_chrome: Color32::from_rgba_unmultiplied(13, 20, 19, 242),
            bg_glass: Color32::from_rgba_unmultiplied(20, 30, 28, 204),
            bg_glass_strong: Color32::from_rgba_unmultiplied(20, 30, 28, 232),
            bg_tray: Color32::from_rgba_unmultiplied(16, 24, 22, 236),
            hairline: Color32::from_rgb(0x42, 0x5E, 0x56),
            specular_rim: Color32::from_rgb(0xE2, 0xFC, 0xF2),
            border_glass: Color32::from_rgb(0x36, 0x52, 0x4B),
            border_glow: Color32::from_rgba_unmultiplied(52, 232, 158, 152),
            accent_primary: spec.accent_primary,
            accent_secondary: spec.accent_secondary,
            accent_highlight: Color32::from_rgb(0x6E, 0xF5, 0xBE),
            accent_warm: Color32::from_rgb(0xF5, 0xC6, 0x6E),
            semantic_ok: Color32::from_rgb(0x4E, 0xEB, 0xC0),
            semantic_warn: Color32::from_rgb(0xF5, 0xC6, 0x6E),
            semantic_err: Color32::from_rgb(0xFF, 0x8C, 0x9C),
            semantic_info: Color32::from_rgb(0x7D, 0xD3, 0xFC),
            semantic_accent_soft: Color32::from_rgba_unmultiplied(52, 232, 158, 36),
            seal_red: Color32::from_rgb(0xFF, 0x8C, 0x9C),
            decor_seal: spec.seal,
            decor_bookmark_primary: Color32::from_rgb(0x34, 0xE8, 0x9E),
            decor_bookmark_secondary: Color32::from_rgb(0xA3, 0xD9, 0xC9),
            decor_double_rim: Color32::TRANSPARENT,
            code_bg: Color32::from_rgb(0x0A, 0x10, 0x0F),
            code_text: Color32::from_rgb(0xEB, 0xF7, 0xF3),
            text_primary: Color32::from_rgb(0xF2, 0xFA, 0xF7),
            text_secondary: Color32::from_rgb(0xBD, 0xD4, 0xCC),
            text_muted: Color32::from_rgb(0xA2, 0xBC, 0xB4),
            is_light: false,
            use_chamfer: true,
            chamfer_px: 10.0,
            chamfer_corners: [0.0, 12.0, 0.0, 12.0],
            card_radius: 0.0,
            border_width: 1.2,
            double_border_inset: 0.0,
            glass_refraction: 0.05,
            noise_amount: 0.0078,
            floating_island_chrome: false,
            ambient_mult: [0.92, 1.03, 0.98],
            ambient_screen: [0.02, 0.08, 0.06],
        },
        _ => return None,
    };
    // 保留各角色（哈基米 / 终末地 / 结城理 …）自身的切角与圆角人格，
    // 不再全局抹平 use_chamfer / card_radius，让 P3R 舞台差异化真实可见。
    Some(pal)
}

/// 纯白极简低功耗模式专用色板（高对比纯白办公纸面、零毛玻璃模糊、零噪点、100% 通过 WCAG 2.1 AA+/AAA 门禁）。
pub fn minimal_white_lite_palette() -> ThemePalette {
    ThemePalette {
        id: ThemeId::NeoCeladonEditorial,
        surface_0: Color32::from_rgb(0xFF, 0xFF, 0xFF), // 纯白主底
        surface_1: Color32::from_rgb(0xF8, 0xFA, 0xFC), // 微冷白卡片
        surface_2: Color32::from_rgb(0xF1, 0xF5, 0xF9), // 清爽浮层/工具条
        surface_3: Color32::from_rgb(0xE2, 0xE8, 0xF0), // 轻盈分割与悬停阶梯
        surface_4: Color32::from_rgb(0xFF, 0xFF, 0xFF), // 纯白输入区
        bg_void: Color32::from_rgb(0xFF, 0xFF, 0xFF),
        bg_deep: Color32::from_rgb(0xF1, 0xF5, 0xF9),
        bg_card: Color32::from_rgb(0xF8, 0xFA, 0xFC),
        bg_elevated: Color32::from_rgb(0xF1, 0xF5, 0xF9),
        bg_input: Color32::from_rgb(0xFF, 0xFF, 0xFF),
        bg_chrome: Color32::from_rgb(0xF8, 0xFA, 0xFC),
        bg_glass: Color32::from_rgb(0xFF, 0xFF, 0xFF),
        bg_glass_strong: Color32::from_rgb(0xFF, 0xFF, 0xFF),
        bg_tray: Color32::from_rgb(0xF1, 0xF5, 0xF9),
        hairline: Color32::from_rgb(0x94, 0xA3, 0xB8), // 清晰细线 (>= 2.4:1 on surface_1)
        specular_rim: Color32::from_rgb(0xFF, 0xFF, 0xFF),
        border_glass: Color32::from_rgb(0xCB, 0xD5, 0xE1),
        border_glow: Color32::from_rgb(0x0F, 0x76, 0x6E),
        accent_primary: Color32::from_rgb(0x0F, 0x6E, 0x66), // 青瓷深碧 (>= 4.8:1 on surface_3)
        accent_secondary: Color32::from_rgb(0x1D, 0x4E, 0xD8), // 钴蓝强调 (>= 5.4:1 on surface_3)
        accent_highlight: Color32::from_rgb(0x0E, 0x64, 0x7A), // 深湖青
        accent_warm: Color32::from_rgb(0x9A, 0x34, 0x12),    // 沉稳琥珀棕
        semantic_ok: Color32::from_rgb(0x16, 0x65, 0x34),    // 深翠绿 (>= 5.8:1 on surface_3)
        semantic_warn: Color32::from_rgb(0x92, 0x40, 0x0E),  // 深琥珀 (>= 5.5:1 on surface_3)
        semantic_err: Color32::from_rgb(0xB9, 0x1C, 0x1C),   // 殷红警示 (>= 5.2:1 on surface_3)
        semantic_info: Color32::from_rgb(0x1E, 0x40, 0xAF),  // 深靛蓝 (>= 6.8:1 on surface_3)
        semantic_accent_soft: Color32::from_rgba_unmultiplied(15, 110, 102, 24),
        seal_red: Color32::from_rgb(0xB9, 0x1C, 0x1C),
        decor_seal: Color32::from_rgb(0xB8, 0x3E, 0x32),
        decor_bookmark_primary: Color32::from_rgb(0x0F, 0x6E, 0x66),
        decor_bookmark_secondary: Color32::from_rgb(0x1D, 0x4E, 0xD8),
        decor_double_rim: Color32::TRANSPARENT,
        code_bg: Color32::from_rgb(0xF1, 0xF5, 0xF9),
        code_text: Color32::from_rgb(0x0F, 0x17, 0x2A), // 深石板墨 (> 15:1 on code_bg)
        text_primary: Color32::from_rgb(0x0F, 0x17, 0x2A), // 深石板墨 (> 13:1 on surface_3)
        text_secondary: Color32::from_rgb(0x33, 0x41, 0x55), // 深板岩灰 (> 7.5:1 on surface_3)
        text_muted: Color32::from_rgb(0x47, 0x55, 0x69), // 沉静中灰 (> 5.5:1 on surface_3)
        is_light: true,
        use_chamfer: false,
        chamfer_px: 0.0,
        chamfer_corners: [0.0; 4],
        card_radius: 8.0,
        border_width: 1.0,
        double_border_inset: 0.0,
        glass_refraction: 0.0,
        noise_amount: 0.0,
        floating_island_chrome: false,
        ambient_mult: [1.0, 1.0, 1.0],
        ambient_screen: [0.0, 0.0, 0.0],
    }
}

/// 计算当前生效的表面材质工艺：
/// 优先使用 `ov.surface_style` 显式覆写；否则在低功耗纯白模式返回 `Solid`，
/// 其余情况按基础主题 `tp.id` 自动推导原生工艺。
pub fn effective_surface_style(
    tp: &ThemePalette,
    ov: &ThemeOverrides,
) -> SurfaceStyleOverride {
    if let Some(surface) = ov.surface_style {
        return surface;
    }
    if is_low_power_lite_mode() {
        return SurfaceStyleOverride::Solid;
    }
    match tp.id {
        ThemeId::ObsidianPrism | ThemeId::P3rReload => SurfaceStyleOverride::Chamfer,
        ThemeId::IonTide => SurfaceStyleOverride::LiquidGlass,
        ThemeId::SpatialAstralStudy | ThemeId::HorizonPorcelain | ThemeId::HorizonVoid => {
            SurfaceStyleOverride::LiquidGlass
        }
        ThemeId::NeoCeladonEditorial
        | ThemeId::TideLetterR2
        | ThemeId::WeaveLinenDay
        | ThemeId::WeaveIndigoNight => SurfaceStyleOverride::Paper,
        ThemeId::SunlitConservatory => SurfaceStyleOverride::Bookmark,
        ThemeId::AstrolabeLattice | ThemeId::GeminiStarcat => SurfaceStyleOverride::DoubleRim,
        ThemeId::AbyssalBiolume | ThemeId::GoldenDuskStudy => SurfaceStyleOverride::Glass,
        ThemeId::EndfieldIndustrial => SurfaceStyleOverride::TacticalHud,
    }
}

/// 按基础主题 + 5 轴覆写计算最终生效的 `ThemePalette`：
/// 0. 若当前启用了纯白极简低功耗模式，直接返回零模糊零噪点的高对比纯白色板；
/// 1. 若当前为 `ThemeId::P3rReload` 且指定了合法 `p3r_cast_id`，直接以该 P3R 角色完整色板为基底（含浅/深自动切）；
/// 2. 若指定 `palette_theme_id`，套用其色板槽位同时保留基础主题的几何工艺；
/// 3. 若指定 `surface_style`，覆写切角/圆角/双细线/折射工艺参数；
/// 4. 若指定 `glass_blur_px`，将其线性映射至 `glass_refraction` (`0.0..=0.06`，严守 ST-LG-1 上限)。
pub fn effective_palette_for(theme: ThemeId, overrides: &ThemeOverrides) -> ThemePalette {
    if is_low_power_lite_mode() {
        return minimal_white_lite_palette();
    }
    let base = if theme == ThemeId::P3rReload {
        overrides
            .p3r_cast_id
            .as_deref()
            .and_then(p3r_cast_palette)
            .unwrap_or_else(|| theme.palette())
    } else {
        theme.palette()
    };
    let mut p = if let Some(pal_theme) = overrides.palette_theme_id {
        let mut swapped = pal_theme.palette();
        swapped.id = base.id;
        swapped.use_chamfer = base.use_chamfer;
        swapped.chamfer_px = base.chamfer_px;
        swapped.chamfer_corners = base.chamfer_corners;
        swapped.card_radius = base.card_radius;
        swapped.border_width = base.border_width;
        swapped.double_border_inset = base.double_border_inset;
        if swapped.double_border_inset > 0.0 && swapped.decor_double_rim.a() == 0 {
            swapped.decor_double_rim = palette::with_alpha(swapped.accent_primary, 136);
        }
        swapped.glass_refraction = base.glass_refraction;
        swapped.noise_amount = base.noise_amount;
        swapped.floating_island_chrome = base.floating_island_chrome;
        swapped
    } else {
        base
    };

    if let Some(surface) = overrides.surface_style {
        match surface {
            SurfaceStyleOverride::Glass => {
                p.use_chamfer = false;
                p.chamfer_px = 0.0;
                p.chamfer_corners = [0.0; 4];
                p.card_radius = 16.0;
                p.border_width = 1.0;
                p.double_border_inset = 0.0;
                p.glass_refraction = 0.048;
                p.noise_amount = p.noise_amount.max(0.022);
                p.floating_island_chrome = false;
            }
            SurfaceStyleOverride::LiquidGlass => {
                p.use_chamfer = false;
                p.chamfer_px = 0.0;
                p.chamfer_corners = [0.0; 4];
                p.card_radius = 20.0;
                p.border_width = 1.15;
                p.double_border_inset = 0.0;
                p.glass_refraction = 0.06;
                p.noise_amount = 0.012;
                p.floating_island_chrome = true;
            }
            SurfaceStyleOverride::Paper => {
                p.use_chamfer = false;
                p.chamfer_px = 0.0;
                p.chamfer_corners = [0.0; 4];
                p.card_radius = 4.0;
                p.border_width = 0.5;
                p.double_border_inset = 3.5;
                if p.decor_double_rim.a() == 0 {
                    p.decor_double_rim =
                        palette::with_alpha(p.hairline, if p.is_light { 165 } else { 132 });
                }
                p.glass_refraction = 0.0;
                p.noise_amount = 0.042;
                p.floating_island_chrome = false;
            }
            SurfaceStyleOverride::Chamfer => {
                p.use_chamfer = true;
                p.chamfer_px = 14.0;
                p.chamfer_corners = [5.0, 14.0, 5.0, 14.0];
                p.card_radius = 0.0;
                p.border_width = 1.35;
                p.double_border_inset = 0.0;
                p.glass_refraction = 0.036;
                p.noise_amount = p.noise_amount.max(0.015);
                p.floating_island_chrome = false;
            }
            SurfaceStyleOverride::Bookmark => {
                p.use_chamfer = false;
                p.chamfer_px = 0.0;
                p.chamfer_corners = [0.0; 4];
                p.card_radius = 12.0;
                p.border_width = 1.0;
                p.double_border_inset = 0.0;
                p.glass_refraction = 0.02;
                p.noise_amount = p.noise_amount.max(0.024);
                p.floating_island_chrome = false;
            }
            SurfaceStyleOverride::DoubleRim => {
                p.use_chamfer = false;
                p.chamfer_px = 0.0;
                p.chamfer_corners = [0.0; 4];
                p.card_radius = 16.0;
                p.border_width = 1.25;
                p.double_border_inset = 3.5;
                p.decor_double_rim = palette::mix_color(
                    p.accent_primary,
                    p.accent_secondary,
                    0.35,
                    if p.is_light { 196 } else { 188 },
                );
                p.glass_refraction = 0.045;
                p.floating_island_chrome = false;
            }
            SurfaceStyleOverride::Solid => {
                p.use_chamfer = false;
                p.chamfer_px = 0.0;
                p.chamfer_corners = [0.0; 4];
                p.card_radius = 10.0;
                p.border_width = 1.0;
                p.double_border_inset = 0.0;
                p.glass_refraction = 0.0;
                p.noise_amount = 0.0;
                p.floating_island_chrome = false;
                p.bg_glass = p.surface_1;
                p.bg_glass_strong = p.surface_2;
            }
            SurfaceStyleOverride::TacticalHud => {
                p.use_chamfer = true;
                p.chamfer_px = 14.0;
                p.chamfer_corners = [2.0, 14.0, 2.0, 14.0];
                p.card_radius = 0.0;
                p.border_width = 1.15;
                p.double_border_inset = 0.0;
                p.glass_refraction = 0.0;
                p.noise_amount = p.noise_amount.max(0.014);
                p.floating_island_chrome = false;
            }
        }
    }

    let eff_surface = effective_surface_style(&p, overrides);
    if matches!(
        eff_surface,
        SurfaceStyleOverride::Solid
            | SurfaceStyleOverride::TacticalHud
            | SurfaceStyleOverride::Paper
    ) || (p.archetype().is_editorial_paper() && overrides.surface_style.is_none())
    {
        p.glass_refraction = 0.0;
        if eff_surface == SurfaceStyleOverride::Solid {
            p.noise_amount = 0.0;
        }
    } else if let Some(blur_px) = overrides.glass_blur_px {
        let clamped = blur_px.min(48) as f32;
        p.glass_refraction = if clamped <= 0.5 {
            0.0
        } else {
            (clamped / 48.0 * 0.06).clamp(0.0, 0.06)
        };
    }

    p
}

pub fn active_theme() -> ThemeId {
    ThemeId::from_slot_index(ACTIVE_THEME.load(Ordering::Relaxed))
}

fn compute_active_palette_uncached(lite: bool) -> ThemePalette {
    if let Ok(g) = render_palette_lock().read() {
        if let Some(blended) = *g {
            return blended;
        }
    }
    if lite {
        return minimal_white_lite_palette();
    }
    if let Ok(g) = custom_theme_palette_lock().read() {
        if let Some(custom_pal) = *g {
            return custom_pal;
        }
    }
    with_active_theme_overrides(|ov| effective_palette_for(active_theme(), ov))
}

pub fn active_palette() -> ThemePalette {
    let epoch = ACTIVE_PALETTE_EPOCH.load(Ordering::Acquire);
    let lite = is_low_power_lite_mode();
    let cached = CACHED_ACTIVE_PALETTE.with(|cell| {
        let (e, l, pal) = cell.get();
        (e == epoch && l == lite).then_some(pal)
    });
    if let Some(pal) = cached {
        return pal;
    }
    let pal = compute_active_palette_uncached(lite);
    if ACTIVE_PALETTE_EPOCH.load(Ordering::Acquire) == epoch {
        CACHED_ACTIVE_PALETTE.with(|cell| cell.set((epoch, lite, pal)));
    }
    pal
}

/// 基于 `theme_runtime_v11::ResolvedRuntimeTheme` 计算最终生效色板：
/// - `ThemeKey::Builtin(id)` 100% 沿用既有 `effective_palette_for`，确保内置 16 主题零回归；
/// - `ThemeKey::Custom(_)` 完整保留 `.soultheme` v1.1 的语义调色板与 `surface` 几何参数，不再强制回落默认内置配色。
pub fn effective_palette_for_runtime_theme(
    resolved: &crate::theme_runtime_v11::ResolvedRuntimeTheme,
    overrides: &ThemeOverrides,
) -> ThemePalette {
    if is_low_power_lite_mode() {
        return minimal_white_lite_palette();
    }
    match resolved.key {
        crate::theme_runtime_v11::ThemeKey::Builtin(id) => effective_palette_for(id, overrides),
        crate::theme_runtime_v11::ThemeKey::Custom(_) => {
            let mut p = resolved.palette;
            if let Some(surface) = overrides.surface_style {
                match surface {
                    SurfaceStyleOverride::Glass => {
                        p.use_chamfer = false;
                        p.chamfer_px = 0.0;
                        p.chamfer_corners = [0.0; 4];
                        p.card_radius = resolved.surface.radius_px.clamp(8.0, 24.0);
                        p.glass_refraction = 0.05;
                    }
                    SurfaceStyleOverride::LiquidGlass => {
                        p.use_chamfer = false;
                        p.chamfer_px = 0.0;
                        p.chamfer_corners = [0.0; 4];
                        p.card_radius = resolved.surface.radius_px.max(18.0).min(28.0);
                        p.glass_refraction = 0.06;
                        p.floating_island_chrome = true;
                    }
                    SurfaceStyleOverride::Paper => {
                        p.use_chamfer = false;
                        p.chamfer_px = 0.0;
                        p.chamfer_corners = [0.0; 4];
                        p.card_radius = 4.0;
                        p.border_width = 0.5;
                        p.double_border_inset = 3.5;
                        if p.decor_double_rim.a() == 0 {
                            p.decor_double_rim =
                                palette::with_alpha(p.hairline, if p.is_light { 165 } else { 132 });
                        }
                        p.noise_amount = 0.042;
                        p.glass_refraction = 0.0;
                    }
                    SurfaceStyleOverride::Chamfer => {
                        p.use_chamfer = true;
                        p.chamfer_px = resolved.surface.chamfer_px.max(14.0);
                        p.chamfer_corners = [5.0, 14.0, 5.0, 14.0];
                        p.card_radius = 0.0;
                        p.border_width = 1.35;
                        p.double_border_inset = 0.0;
                        p.glass_refraction = p.glass_refraction.min(0.04);
                    }
                    SurfaceStyleOverride::Bookmark => {
                        p.use_chamfer = false;
                        p.card_radius = 12.0;
                        p.border_width = 1.0;
                        p.double_border_inset = 0.0;
                        p.glass_refraction = 0.02;
                    }
                    SurfaceStyleOverride::DoubleRim => {
                        p.use_chamfer = false;
                        p.card_radius = 16.0;
                        p.border_width = 1.25;
                        p.double_border_inset = resolved.surface.double_rim_inset_px.max(3.5);
                        p.decor_double_rim = palette::mix_color(
                            p.accent_primary,
                            p.accent_secondary,
                            0.35,
                            if p.is_light { 196 } else { 188 },
                        );
                        p.glass_refraction = p.glass_refraction.min(0.05);
                    }
                    SurfaceStyleOverride::Solid => {
                        p.use_chamfer = false;
                        p.chamfer_px = 0.0;
                        p.chamfer_corners = [0.0; 4];
                        p.card_radius = 10.0;
                        p.border_width = 1.0;
                        p.double_border_inset = 0.0;
                        p.glass_refraction = 0.0;
                        p.noise_amount = 0.0;
                        p.floating_island_chrome = false;
                        p.bg_glass = p.surface_1;
                        p.bg_glass_strong = p.surface_2;
                    }
                    SurfaceStyleOverride::TacticalHud => {
                        p.use_chamfer = true;
                        p.chamfer_px = resolved.surface.chamfer_px.max(14.0);
                        p.chamfer_corners = [2.0, 14.0, 2.0, 14.0];
                        p.card_radius = 0.0;
                        p.border_width = 1.15;
                        p.double_border_inset = 0.0;
                        p.glass_refraction = 0.0;
                        p.noise_amount = p.noise_amount.max(0.014);
                        p.floating_island_chrome = false;
                    }
                }
            }
            let eff_surface = effective_surface_style(&p, overrides);
            if matches!(
                eff_surface,
                SurfaceStyleOverride::Solid
                    | SurfaceStyleOverride::TacticalHud
                    | SurfaceStyleOverride::Paper
            ) {
                p.glass_refraction = 0.0;
                if eff_surface == SurfaceStyleOverride::Solid {
                    p.noise_amount = 0.0;
                }
            } else if let Some(blur_px) = overrides.glass_blur_px {
                let clamped = blur_px.min(48) as f32;
                p.glass_refraction = if clamped <= 0.5 {
                    0.0
                } else {
                    (clamped / 48.0 * 0.06).clamp(0.0, 0.06)
                };
            }
            p.glass_refraction = p.glass_refraction.clamp(0.0, 0.06);
            // 全局噪点上限：所有主题/覆盖态噪点收敛至 <= 0.0078，杜绝脏雾感。
            p.noise_amount = p.noise_amount.clamp(0.0, 0.0078);
            p
        }
    }
}

/// 竖图负空间构图薄桥接：调用 `theme_runtime_v11::compute_scene_slot_rect_for_spec` /
/// `compute_scene_slot_rect` 保护角色头部不被宽屏裁切，并完整尊重 `anchor` 与 `negativeSpaceFill`。
#[allow(dead_code)]
pub fn compute_portrait_scene_framing(
    viewport: egui::Rect,
    image_size: [u32; 2],
    slot: Option<&crate::theme_runtime_v11::SceneSlotSpec>,
    fallback_fill: Color32,
) -> crate::theme_runtime_v11::SceneFramingResult {
    if let Some(spec) = slot {
        return crate::theme_runtime_v11::compute_scene_slot_rect_for_spec(
            viewport, image_size, spec,
        );
    }
    crate::theme_runtime_v11::compute_scene_slot_rect(
        viewport,
        image_size,
        crate::theme_runtime_v11::NormalizedPoint::default(),
        crate::theme_runtime_v11::SceneFitMode::SafeCover,
        None,
        fallback_fill,
    )
}

#[allow(dead_code)]
pub fn active_spec() -> ThemeSpec {
    let mut spec = active_theme().spec();
    spec.palette = active_palette();
    spec
}

pub fn set_active_theme(id: ThemeId) {
    ACTIVE_THEME.store(id.slot_index() as u8, Ordering::Relaxed);
    bump_palette_epoch();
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

/// 统一实心填充背景上的高对比度反色前景色选择（数学保证总是取 WCAG 对比度更高的一侧）。
#[inline]
pub fn contrast_on(bg: Color32) -> Color32 {
    const DARK_INK: Color32 = Color32::from_rgb(0x0B, 0x10, 0x12);
    const LIGHT_INK: Color32 = Color32::from_rgb(0xF8, 0xFA, 0xFC);
    if wcag_contrast_ratio(DARK_INK, bg) >= wcag_contrast_ratio(LIGHT_INK, bg) {
        DARK_INK
    } else {
        LIGHT_INK
    }
}

/// 单个 `ThemePalette` 的 WCAG 2.1 强制对比度门禁校验：
/// 所有 `(text_primary, text_secondary, text_muted, accent_primary, accent_secondary, semantic_ok, semantic_warn, semantic_err, semantic_info, seal_red)`
/// 在 `(surface_0..=surface_4)` 上全部必须 `>= 4.5:1`（`text_primary >= 7.0:1`），
/// 且 `code_text / code_bg >= 7.0:1`、`hairline / surface_1 >= 1.65:1`。
pub fn verify_palette_wcag_compliance(label: &str, tp: &ThemePalette) -> Result<(), Vec<String>> {
    let mut violations = Vec::new();
    let surfaces = [
        ("surface_0", tp.surface_0),
        ("surface_1", tp.surface_1),
        ("surface_2", tp.surface_2),
        ("surface_3", tp.surface_3),
        ("surface_4", tp.surface_4),
    ];
    let foregrounds = [
        ("text_primary", tp.text_primary, 7.0_f32),
        ("text_secondary", tp.text_secondary, 4.5_f32),
        ("text_muted", tp.text_muted, 4.5_f32),
        ("accent_primary", tp.accent_primary, 4.5_f32),
        ("accent_secondary", tp.accent_secondary, 4.5_f32),
        ("semantic_ok", tp.semantic_ok, 4.5_f32),
        ("semantic_warn", tp.semantic_warn, 4.5_f32),
        ("semantic_err", tp.semantic_err, 4.5_f32),
        ("semantic_info", tp.semantic_info, 4.5_f32),
        ("seal_red", tp.seal_red, 4.5_f32),
    ];
    for (s_name, bg) in surfaces {
        for (f_name, fg, min_ratio) in foregrounds {
            let ratio = wcag_contrast_ratio(fg, bg);
            if ratio < min_ratio {
                violations.push(format!(
                    "{label} {f_name} on {s_name}: contrast {ratio:.2}:1 < {min_ratio:.1}:1"
                ));
            }
        }
    }
    let code_ratio = wcag_contrast_ratio(tp.code_text, tp.code_bg);
    if code_ratio < 7.0 {
        violations.push(format!(
            "{label} code_text on code_bg: contrast {code_ratio:.2}:1 < 7.0:1"
        ));
    }
    let hairline_ratio = wcag_contrast_ratio(tp.hairline, tp.surface_1);
    if hairline_ratio < 1.65 {
        violations.push(format!(
            "{label} hairline on surface_1: contrast {hairline_ratio:.2}:1 < 1.65:1"
        ));
    }
    if violations.is_empty() {
        Ok(())
    } else {
        Err(violations)
    }
}

/// 强制 WCAG 2.1 自动对比度门禁校验：
/// 遍历全部旗舰主题的所有前景语义色在 `(surface_0..=surface_4)` 上的对比度。
pub fn verify_all_themes_wcag_compliance() -> Result<(), Vec<String>> {
    let mut violations = Vec::new();
    for theme in ThemeId::ALL {
        let tp = theme.palette();
        if let Err(mut errs) = verify_palette_wcag_compliance(&format!("{theme:?}"), &tp) {
            violations.append(&mut errs);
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

/// 构建默认产品夜间旗舰（ION · 月蝶星潮）`egui::Visuals`。
pub fn build_dark_visuals() -> Visuals {
    build_visuals_for(ThemeId::default())
}

/// 基于单一真相源 `ThemePalette` 统一构建十六旗舰 `egui::Visuals`（四大家族各具识别骨相，严守 WCAG 与零穿帮红线）。
pub fn build_visuals_for(theme: ThemeId) -> Visuals {
    build_visuals_for_palette(theme.palette())
}

/// 基于任意已合成的 `ThemePalette` 构建 `egui::Visuals`（供 5 轴 `ThemeOverrides` 实时渲染）。
pub fn build_visuals_for_palette(tp: ThemePalette) -> Visuals {
    let base_r = tp.card_radius.clamp(4.0, 20.0).round() as u8;
    let cr_win = CornerRadius::same(if tp.use_chamfer { 4 } else { base_r });
    let cr_widget = CornerRadius::same(if tp.use_chamfer { 4 } else { base_r.min(10) });
    let is_paper = tp.archetype().is_editorial_paper();
    let s0_stroke = tp.surface_layer_stroke(0);
    let s1_stroke = tp.surface_layer_stroke(1);
    let s2_stroke = tp.surface_layer_stroke(2);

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
        v.window_stroke = Stroke::new(tp.border_width, s0_stroke);
        v.menu_corner_radius = cr_widget;
        v.window_shadow = if is_paper {
            Shadow::NONE
        } else {
            Shadow {
                offset: [0, 8],
                blur: 24,
                spread: 0,
                color: Color32::from_rgba_unmultiplied(0x18, 0x20, 0x1E, 0x20),
            }
        };
        v.popup_shadow = if is_paper {
            Shadow::NONE
        } else {
            Shadow {
                offset: [0, 5],
                blur: 16,
                spread: 0,
                color: Color32::from_rgba_unmultiplied(0x18, 0x20, 0x1E, 0x1B),
            }
        };
        v.text_cursor.stroke = Stroke::new(1.5_f32, tp.accent_primary);
        v.resize_corner_size = 8.0;
        v.clip_rect_margin = 4.0;
        v.button_frame = true;
        v.collapsing_header_frame = true;

        v.widgets.noninteractive.bg_fill = tp.surface_1;
        v.widgets.noninteractive.weak_bg_fill = tp.surface_0;
        v.widgets.noninteractive.bg_stroke =
            Stroke::new(tp.border_width, palette::with_alpha(s1_stroke, 180));
        v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, tp.text_secondary);
        v.widgets.noninteractive.corner_radius = cr_widget;
        v.widgets.noninteractive.expansion = 0.0;

        v.widgets.inactive.bg_fill = tp.surface_2;
        v.widgets.inactive.weak_bg_fill = palette::mix_color(tp.surface_1, tp.surface_2, 0.65, 255);
        v.widgets.inactive.bg_stroke = Stroke::new(tp.border_width, s2_stroke);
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
        v.widgets.active.weak_bg_fill =
            palette::mix_color(tp.surface_2, tp.accent_primary, 0.10, 255);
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

        set_disabled_widget_visuals(&mut v, tp, cr_widget);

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

    v.selection.bg_fill = palette::mix_color(tp.surface_2, tp.accent_primary, 0.24, 152);
    v.selection.stroke = Stroke::new(1.0_f32, palette::with_alpha(tp.accent_primary, 198));

    v.window_corner_radius = cr_win;
    v.window_stroke = Stroke::new(tp.border_width, s0_stroke);
    v.menu_corner_radius = cr_widget;
    v.window_shadow = if is_paper || tp.uses_24px_microgrid() {
        Shadow::NONE
    } else {
        Shadow {
            offset: [0, 10],
            blur: 28,
            spread: 0,
            color: Color32::from_rgba_unmultiplied(0x01, 0x04, 0x0A, 0xAE),
        }
    };
    v.popup_shadow = if is_paper || tp.uses_24px_microgrid() {
        Shadow::NONE
    } else {
        Shadow {
            offset: [0, 6],
            blur: 18,
            spread: 0,
            color: Color32::from_rgba_unmultiplied(0x01, 0x04, 0x0A, 0xA0),
        }
    };
    v.text_cursor.stroke = Stroke::new(1.5_f32, tp.accent_primary);
    v.resize_corner_size = 8.0;
    v.clip_rect_margin = 4.0;
    v.button_frame = true;
    v.collapsing_header_frame = true;

    v.widgets.noninteractive.bg_fill = tp.surface_1;
    v.widgets.noninteractive.weak_bg_fill = tp.bg_input;
    v.widgets.noninteractive.bg_stroke = Stroke::new(
        if is_paper { tp.border_width } else { 1.0_f32 },
        palette::with_alpha(s1_stroke, 148),
    );
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, tp.text_secondary);
    v.widgets.noninteractive.corner_radius = cr_widget;
    v.widgets.noninteractive.expansion = 0.0;

    v.widgets.inactive.bg_fill = tp.surface_2;
    v.widgets.inactive.weak_bg_fill = palette::mix_color(tp.surface_1, tp.surface_2, 0.72, 255);
    v.widgets.inactive.bg_stroke = Stroke::new(
        if is_paper { tp.border_width } else { 1.0_f32 },
        s2_stroke,
    );
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, tp.text_primary);
    v.widgets.inactive.corner_radius = cr_widget;
    v.widgets.inactive.expansion = 0.0;

    v.widgets.hovered.bg_fill = tp.surface_3;
    v.widgets.hovered.weak_bg_fill = palette::mix_color(tp.surface_2, tp.surface_3, 0.72, 255);
    v.widgets.hovered.bg_stroke = Stroke::new(1.1_f32, palette::with_alpha(tp.accent_primary, 204));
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
    v.widgets.open.bg_stroke = Stroke::new(1.1_f32, palette::with_alpha(tp.accent_secondary, 204));
    v.widgets.open.fg_stroke = Stroke::new(1.0_f32, tp.text_primary);
    v.widgets.open.corner_radius = cr_widget;
    v.widgets.open.expansion = 0.0;

    set_disabled_widget_visuals(&mut v, tp, cr_widget);

    v
}

fn set_disabled_widget_visuals(v: &mut Visuals, tp: ThemePalette, cr_widget: CornerRadius) {
    // egui 0.31 does not expose a `widgets.disabled` slot. Disabled UIs use the
    // noninteractive visuals and fade toward `weak_bg_fill`, so theme that state here.
    v.widgets.noninteractive.bg_fill = tp.surface_1;
    v.widgets.noninteractive.weak_bg_fill = if tp.is_light {
        tp.surface_0
    } else {
        tp.bg_input
    };
    v.widgets.noninteractive.bg_stroke =
        Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 96));
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, tp.text_muted);
    v.widgets.noninteractive.corner_radius = cr_widget;
    v.widgets.noninteractive.expansion = 0.0;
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
    for family in [font_family_bold(), font_family_serif()] {
        let chain = defs.families.entry(family).or_default();
        if chain.is_empty() { *chain = prop_chain.clone(); }
    }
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

fn apply_component_metrics(style: &mut Style, id: ThemeId) {
    let preset = active_ui_preset();
    let component=preset.style_for(id.as_str());
    let profile=preset.profile();
    style.spacing.item_spacing=vec2(component.gap,(component.gap-3.0).clamp(6.0,9.0));
    style.spacing.button_padding=vec2(component.gap,(profile.control_height-12.0)/4.0);
    style.spacing.window_margin=Margin::same(profile.gutter as i8);
    style.animation_time=match active_motion_mode(){
        MotionMode::Off=>0.0,
        MotionMode::Reduced=>0.09,
        _=>f32::from(component.motion_ms)/1000.0,
    };
}

pub(crate) fn sync_component_metrics(ctx:&egui::Context) {
    let stamp=(active_ui_preset(),active_theme(),active_motion_mode());
    let key=egui::Id::new("agentsoul.component-style-v1");
    let changed=ctx.data_mut(|data|{
        if data.get_temp::<(crate::ui_preset::UiPreset,ThemeId,MotionMode)>(key)==Some(stamp) {return false;}
        data.insert_temp(key,stamp);
        true
    });
    if changed{ctx.style_mut(|style|apply_component_metrics(style,stamp.1));}
}

fn build_style_for_palette_and_scale(tp: ThemePalette, _scale: f32) -> Style {
    let mut style = Style::default();
    style.visuals = build_visuals_for_palette(tp);

    // 严格对齐 6 档 Type Scale + 真 Bold 标题，并响应用户排印字号缩放覆写
    style.text_styles.insert(
        TextStyle::Heading,
        FontId::new(scaled_px(type_scale::TITLE), font_family_bold()),
    );
    style.text_styles.insert(
        TextStyle::Body,
        FontId::proportional(scaled_px(type_scale::BODY)),
    );
    style.text_styles.insert(
        TextStyle::Button,
        FontId::proportional(scaled_px(type_scale::CAPTION)),
    );
    style.text_styles.insert(
        TextStyle::Small,
        FontId::proportional(scaled_px(type_scale::MICRO)),
    );
    style.text_styles.insert(
        TextStyle::Monospace,
        FontId::monospace(scaled_px(type_scale::CAPTION)),
    );

    apply_component_metrics(&mut style,tp.id);
    style.spacing.interact_size = vec2(36.0, 26.0);
    style.spacing.scroll.bar_width = 5.5;
    style.spacing.scroll.bar_inner_margin = 4.0;
    style.spacing.scroll.bar_outer_margin = 2.0;
    style.spacing.scroll.handle_min_length = 28.0;
    style.spacing.scroll.floating = true;
    style
}

pub fn apply_theme_with_overrides(ctx: &egui::Context, theme: ThemeId, overrides: &ThemeOverrides) {
    ensure_custom_font_families(ctx);
    set_custom_theme_runtime(None, None);
    let clean = overrides.clone().sanitized();
    set_active_theme(theme);
    set_active_theme_overrides(clean.clone());
    let tp = effective_palette_for(theme, &clean);
    let scale = clean.font_scale.clamp(0.85, 1.35);
    // A late Windows appearance event may otherwise replace the widget
    // colors after the app palette has already been applied.
    ctx.set_theme(if tp.is_light {
        egui::Theme::Light
    } else {
        egui::Theme::Dark
    });
    ctx.set_style(build_style_for_palette_and_scale(tp, scale));
}

/// 将 `theme_runtime_v11::ResolvedRuntimeTheme`（含社区自定义 `.soultheme` v1.1 与内置主题）
/// 统一应用到 `egui::Context` 与全局主题色板槽，收敛旧双回退路径。
pub fn apply_resolved_runtime_theme(
    ctx: &egui::Context,
    resolved: &crate::theme_runtime_v11::ResolvedRuntimeTheme,
    overrides: &ThemeOverrides,
) {
    match &resolved.key {
        crate::theme_runtime_v11::ThemeKey::Builtin(id) => {
            apply_theme_with_overrides(ctx, *id, overrides);
        }
        crate::theme_runtime_v11::ThemeKey::Custom(slug) => {
            ensure_custom_font_families(ctx);
            let mut clean = overrides.clone().sanitized();
            let user_scale_override =
                ((clean.font_scale - 1.0).abs() > 1e-4).then_some(clean.font_scale);
            let eff_scale = crate::theme_runtime_v11::clamp_font_scale(
                user_scale_override.unwrap_or(resolved.typography.scale),
            );
            clean.font_scale = eff_scale;
            if clean.motion_mode == MotionMode::Full && resolved.motion != MotionMode::Full {
                clean.motion_mode = resolved.motion;
            }
            set_active_theme(resolved.base_theme);
            set_active_theme_overrides(clean.clone());
            let tp = effective_palette_for_runtime_theme(resolved, &clean);
            set_custom_theme_runtime(Some(slug.clone()), Some(tp));
            ctx.set_theme(if tp.is_light {
                egui::Theme::Light
            } else {
                egui::Theme::Dark
            });
            ctx.set_style(build_style_for_palette_and_scale(tp, eff_scale));
        }
    }
}

/// 将 `DynamicThemeRuntime` 当前激活快照（预览态优先，否则已提交态）应用到桌面上下文。
#[allow(dead_code)]
pub fn apply_dynamic_theme_runtime(
    ctx: &egui::Context,
    runtime: &crate::theme_runtime_v11::DynamicThemeRuntime,
    overrides: &ThemeOverrides,
) {
    apply_resolved_runtime_theme(ctx, runtime.active(), overrides);
}

pub fn apply_theme_for(ctx: &egui::Context, theme: ThemeId) {
    let overrides = active_theme_overrides();
    apply_theme_with_overrides(ctx, theme, &overrides);
}

#[allow(dead_code)]
pub fn apply_theme(ctx: &egui::Context) {
    apply_theme_for(ctx, active_theme());
}

/// 校验字体文件字节是否可被 `egui / ab_glyph` 安全清晰渲染：
/// 1. 文件名黑名单拒绝 `*-VF.*` / `*_VF.*` 可变字体；
/// 2. 通过 `ttf_parser::Face` 与 `ab_glyph::FontRef`（含 `.ttc` index 0）校验有效 SFNT 结构；
/// 3. 拦截 `fvar` `wght` 默认轴 `< 300` 或 OS/2 极细字重 `< 300`（防止 `ab_glyph` 渲染成 `wght=100/200` 蛛丝字）。
pub(crate) fn validate_static_font_bytes(name: &str, bytes: &[u8]) -> Result<(), &'static str> {
    if bytes.len() <= 16 * 1024 {
        return Err("font file too small");
    }
    if crate::config::is_variable_font_filename(name) {
        return Err("variable font filename blacklisted");
    }
    let face = ttf_parser::Face::parse(bytes, 0).map_err(|_| "invalid SFNT/TTC face")?;
    if ab_glyph::FontRef::try_from_slice_and_index(bytes, 0).is_err() {
        return Err("ab_glyph cannot parse font");
    }
    if face.is_variable() {
        let wght_tag = ttf_parser::Tag::from_bytes(b"wght");
        for axis in face.variation_axes() {
            if axis.tag == wght_tag && axis.def_value < 300.0 {
                return Err("variable font default wght < 300 (too thin for ab_glyph)");
            }
        }
        // 即便未找到 wght 轴，只要是可变字体且 OS/2 字重 < 300 也一并拦截
        if face.weight().to_number() < 300 {
            return Err("variable font OS/2 weight < 300");
        }
    } else if face.weight().to_number() < 250 {
        return Err("static ultra-thin font weight < 250");
    }
    Ok(())
}

fn load_first_valid_font(candidates: &[PathBuf]) -> Option<(String, Vec<u8>)> {
    for path in candidates {
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("system-font")
            .to_string();
        if crate::config::is_variable_font_filename(&name) {
            continue;
        }
        if let Ok(bytes) = fs::read(path) {
            if validate_static_font_bytes(&name, &bytes).is_ok() {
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
    build_cjk_font_definitions_for(active_theme())
}

pub fn build_cjk_font_definitions_for(theme: ThemeId) -> (FontDefinitions, FontLoadReport) {
    let mut fonts = FontDefinitions::default();
    let regular_candidates = discover_cjk_font_paths();
    let bold_candidates = discover_bold_cjk_font_paths();
    let mono_candidates = discover_mono_font_paths();
    let mut serif_candidates = discover_serif_font_paths();
    // 拉丁衬线优先（Georgia / Cambria），再回退 CJK 衬线，避免英文标题被宋体拉宽。
    {
        let win_fonts = std::env::var_os("WINDIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
            .join("Fonts");
        let mut latin_serif: Vec<PathBuf> = Vec::new();
        for name in ["georgia.ttf", "cambria.ttc"] {
            let p = win_fonts.join(name);
            if p.is_file() {
                latin_serif.push(p);
            }
        }
        if !latin_serif.is_empty() {
            latin_serif.append(&mut serif_candidates);
            serif_candidates = latin_serif;
        }
    }
    if let Some(custom_serif) = std::env::var_os("AGENT_SOUL_SERIF_FONT")
        .map(PathBuf::from)
        .filter(|p| p.is_file())
    {
        serif_candidates.insert(0, custom_serif);
    }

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

    // 2. 等宽代码/遥测字体（置于 Monospace 首项，微调字高使 Consolas 与 Noto Sans SC 协调一致）
    if let Some((name, bytes)) = load_first_valid_font(&mono_candidates) {
        report.mono_font_name = Some(name.clone());
        let key = "system_mono".to_string();
        let mut fd = FontData::from_owned(bytes);
        let mono_lower = name.to_ascii_lowercase();
        if mono_lower.contains("consola") {
            fd.tweak.scale = 0.96;
            fd.tweak.y_offset_factor = 0.0;
        } else if mono_lower.contains("plex")
            || mono_lower.contains("cascadia")
            || mono_lower.contains("jetbrains")
        {
            // 非 Consolas 等宽体统一 0.95 字高微调，与 CJK 正文基线对齐。
            fd.tweak.scale = 0.95;
            fd.tweak.y_offset_factor = 0.0;
        }
        fonts.font_data.insert(key.clone(), Arc::new(fd));
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .insert(0, key);
        // 把 system_cjk 提到 system_mono 之后、内置 "Hack" 之前，
        // 避免 Hack 的字宽/基线把中文等宽回退拖歪。
        if let Some(chain) = fonts.families.get_mut(&FontFamily::Monospace) {
            if let Some(pos) = chain.iter().position(|k| k == "system_cjk") {
                let cjk = chain.remove(pos);
                let insert_at = 1.min(chain.len());
                chain.insert(insert_at, cjk);
            }
        }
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
    if has_regular {
        if let Some(pos) = bold_chain.iter().position(|k| k == "Ubuntu-Light") {
            let ubuntu = bold_chain.remove(pos);
            bold_chain.push(ubuntu);
        }
        if let Some(prop) = fonts.families.get_mut(&FontFamily::Proportional) {
            if let Some(pos) = prop.iter().position(|k| k == "Ubuntu-Light") {
                let ubuntu = prop.remove(pos);
                prop.push(ubuntu);
            }
        }
    }
    fonts.families.insert(font_family_bold(), bold_chain);

    // Optional user-owned display font. The file stays outside the repository and
    // is accepted only after SFNT validation, with the platform stack as fallback.
    let local_display_font = std::env::var_os("AGENT_SOUL_DISPLAY_FONT")
        .map(PathBuf::from)
        .or_else(|| {
            (theme == ThemeId::TideLetterR2)
                .then(|| std::env::var_os("USERPROFILE").map(PathBuf::from))
                .flatten()
                .map(|profile| {
                    profile
                        .join("Downloads")
                        .join("5d26daa43b46a1562827428.ttf")
                })
        });
    if let Some(path) = local_display_font {
        if let Ok(bytes) = fs::read(&path) {
            if bytes.len() <= crate::theme_runtime_v11::MAX_LOCAL_FONT_BYTES
                && crate::theme_runtime_v11::validate_sfnt_font_bytes(&bytes).is_ok()
            {
                let key = "user_local_display_font".to_string();
                fonts
                    .font_data
                    .insert(key.clone(), Arc::new(FontData::from_owned(bytes)));
                let display_family = FontFamily::Name("Display".into());
                let fallback_chain = fonts
                    .families
                    .get(&FontFamily::Proportional)
                    .cloned()
                    .unwrap_or_default();
                let display_chain = fonts
                    .families
                    .entry(display_family)
                    .or_insert(fallback_chain);
                display_chain.insert(0, key);
            }
        }
    }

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

/// P0-4 内存瘦身：从基础 `FontDefinitions` 浅克隆派生 `TideLetterR2` 字体表，
/// 100% 共享同一批系统字体 `Arc<FontData>`（零重复磁盘读，直省 ~52.8 MB 常驻 CPU RAM），
/// 仅在存在可选用户 Display 字体时追加注册。
pub fn derive_tide_r2_font_definitions(
    base: &FontDefinitions,
    base_report: &FontLoadReport,
) -> (FontDefinitions, FontLoadReport) {
    let mut fonts = base.clone();
    let report = base_report.clone();
    if !fonts.font_data.contains_key("user_local_display_font") {
        let local_display_font = std::env::var_os("AGENT_SOUL_DISPLAY_FONT")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("USERPROFILE")
                    .map(PathBuf::from)
                    .map(|profile| {
                        profile
                            .join("Downloads")
                            .join("5d26daa43b46a1562827428.ttf")
                    })
            });
        if let Some(path) = local_display_font {
            if let Ok(bytes) = fs::read(&path) {
                if bytes.len() <= crate::theme_runtime_v11::MAX_LOCAL_FONT_BYTES
                    && crate::theme_runtime_v11::validate_sfnt_font_bytes(&bytes).is_ok()
                {
                    let key = "user_local_display_font".to_string();
                    fonts
                        .font_data
                        .insert(key.clone(), Arc::new(FontData::from_owned(bytes)));
                    let display_family = FontFamily::Name("Display".into());
                    let fallback_chain = fonts
                        .families
                        .get(&FontFamily::Proportional)
                        .cloned()
                        .unwrap_or_default();
                    let display_chain = fonts
                        .families
                        .entry(display_family)
                        .or_insert(fallback_chain);
                    display_chain.insert(0, key);
                }
            }
        }
    }
    (fonts, report)
}

#[allow(dead_code)]
pub fn install_cjk_fonts(ctx: &egui::Context) -> FontLoadReport {
    let (fonts, report) = build_cjk_font_definitions();
    ctx.set_fonts(fonts);
    ctx.data_mut(|d| d.insert_temp(egui::Id::new(FONT_FAMILIES_READY_KEY), true));
    report
}

/// 主题自适应玻璃卡片容器（自动跟随十六旗舰色板与切角圆角语义）。
pub fn glass_card_frame(accent: Option<Color32>) -> Frame {
    let tp = active_palette();
    let stroke_color = accent
        .map(|c| palette::with_alpha(c, if tp.is_light { 128 } else { 104 }))
        .unwrap_or_else(|| tp.surface_layer_stroke(1));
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
    let r = tp.card_radius.clamp(4.0, 20.0).round() as u8;
    let cr = CornerRadius::same(if tp.use_chamfer { 4 } else { r });
    Frame::NONE
        .fill(fill)
        .stroke(Stroke::new(tp.border_width, stroke_color))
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
    let cr = CornerRadius::same(tp.badge_radius());
    Frame::NONE
        .fill(bg)
        .stroke(Stroke::new(1.0_f32, border))
        .corner_radius(cr)
        .inner_margin(Margin::symmetric(10, 3))
        .show(ui, |ui| {
            let fam = bold_family_for(ui.ctx());
            ui.label(
                egui::RichText::new(text)
                    .font(FontId::new(scaled_px(type_scale::MICRO), fam))
                    .color(color),
            );
        });
}

/// 渲染 KPI 磁贴（严格对齐 6 档排印与真 Bold 字重，响应 `font_scale`；TideArc 壳下自动切换为蓝图纸面无框中框样式）。
pub fn metric_tile(ui: &mut egui::Ui, title: &str, value: &str, subtitle: &str, accent: Color32) {
    let tp = active_palette();
    if is_tide_arc_shell() {
        let tokens = crate::tide_r2::ArcBlueprintTokens::from_palette(
            &tp,
            tp.id == ThemeId::TideLetterR2,
        );
        let tile_bg = tokens.surface_clean;
        let inner = Frame::NONE
            .fill(tile_bg)
            .inner_margin(Margin::symmetric(14, 11))
            .show(ui, |ui| {
                ui.set_min_width(176.0);
                ui.vertical(|ui| {
                    ui.label(
                        egui::RichText::new(title)
                            .size(scaled_px(type_scale::MICRO))
                            .color(tokens.steel_decor),
                    );
                    ui.add_space(4.0);
                    let fam = bold_family_for(ui.ctx());
                    ui.label(
                        egui::RichText::new(value)
                            .font(FontId::new(scaled_px(type_scale::TITLE), fam))
                            .color(tokens.ink_primary),
                    );
                    ui.add_space(3.0);
                    ui.label(
                        egui::RichText::new(subtitle)
                            .size(scaled_px(type_scale::MICRO))
                            .color(tokens.ink_secondary),
                    );
                });
            });
        let rect = inner.response.rect;
        let p = ui.painter();
        p.line_segment(
            [rect.left_top(), rect.right_top()],
            Stroke::new(1.0_f32, tokens.hairline_muted),
        );
        p.rect_filled(
            egui::Rect::from_min_size(rect.left_top(), vec2(18.0, 2.5)),
            CornerRadius::ZERO,
            accent,
        );
        return;
    }
    crate::ui_kit::block_card(ui, &tp, Some(accent), |ui| {
        ui.set_min_width(184.0);
        ui.vertical(|ui| {
            ui.label(
                egui::RichText::new(title)
                    .size(scaled_px(type_scale::MICRO))
                    .color(tp.text_muted),
            );
            ui.add_space(4.0);
            let fam = bold_family_for(ui.ctx());
            ui.label(
                egui::RichText::new(value)
                    .font(FontId::new(scaled_px(type_scale::TITLE), fam))
                    .color(accent),
            );
            ui.add_space(3.0);
            ui.label(
                egui::RichText::new(subtitle)
                    .size(scaled_px(type_scale::MICRO))
                    .color(tp.text_secondary),
            );
        });
    });
}

#[cfg(test)]
pub(crate) static TEST_GLOBAL_THEME_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn p2_02_disabled_widget_visuals_follow_dark_and_light_palettes() {
        let was_low_power = is_low_power_lite_mode();
        set_low_power_lite_mode(false);
        for theme in [ThemeId::P3rReload, ThemeId::TideLetterR2] {
            let tp = theme.palette();
            let visuals = build_visuals_for_palette(tp);
            let disabled = visuals.widgets.noninteractive;
            assert_eq!(disabled.bg_fill, tp.surface_1);
            assert_eq!(
                disabled.weak_bg_fill,
                if tp.is_light {
                    tp.surface_0
                } else {
                    tp.bg_input
                }
            );
            assert_eq!(
                disabled.bg_stroke.color,
                palette::with_alpha(tp.hairline, 96)
            );
            assert_eq!(disabled.fg_stroke.color, tp.text_muted);
            assert_eq!(
                disabled.corner_radius,
                CornerRadius::same(if tp.use_chamfer {
                    4
                } else {
                    (tp.card_radius.clamp(4.0, 20.0).round() as u8).min(10)
                })
            );
            assert_eq!(disabled.expansion, 0.0);
            assert_eq!(visuals.fade_out_to_color(), disabled.weak_bg_fill);
        }
        set_low_power_lite_mode(was_low_power);
    }

    #[test]
    fn v423_tide_letter_r2_tokens_and_contrast_are_exact() {
        let p = ThemeId::TideLetterR2.palette();
        assert_eq!(p.bg_deep, Color32::from_rgb(0xEC, 0xF1, 0xF3));
        assert_eq!(p.bg_card, Color32::from_rgb(0xF5, 0xFA, 0xF6));
        assert_eq!(p.bg_elevated, Color32::WHITE);
        assert_eq!(p.text_primary, Color32::from_rgb(0x08, 0x19, 0x22));
        assert_eq!(p.text_secondary, Color32::from_rgb(0x3F, 0x50, 0x66));
        assert_eq!(p.accent_primary, Color32::from_rgb(0x00, 0x2F, 0xA7));
        assert_eq!(p.accent_secondary, Color32::from_rgb(0x3A, 0x5B, 0x79));
        assert_eq!(p.decor_seal, Color32::from_rgb(0x10, 0x23, 0x2C));
        assert_eq!(p.semantic_ok, Color32::from_rgb(0x00, 0x5E, 0x53));
        assert_eq!(p.semantic_warn, Color32::from_rgb(0x84, 0x40, 0x08));
        assert_eq!(p.semantic_err, Color32::from_rgb(0x98, 0x26, 0x23));
        assert_eq!(p.hairline, Color32::from_rgb(0x96, 0xA9, 0xBB));
        assert!(p.is_light && !p.use_chamfer);
        assert_eq!(p.card_radius, 2.0);
        assert_eq!(p.border_width, 1.0);
        assert_eq!(p.glass_refraction, 0.0);
        let lum = |c: Color32| {
            let [r, g, b, _] = c.to_srgba_unmultiplied();
            let f = |v: u8| {
                let x = v as f32 / 255.0;
                if x <= 0.04045 {
                    x / 12.92
                } else {
                    ((x + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b)
        };
        let (fg, bg) = (lum(p.text_primary), lum(p.bg_card));
        assert!((bg.max(fg) + 0.05) / (bg.min(fg) + 0.05) > 14.0);
    }

    #[test]
    fn default_theme_is_ion_tide() {
        assert_eq!(ThemeId::default(), ThemeId::IonTide);
        assert_eq!(ThemeId::default().as_str(), "agentsoul-ion");
        assert_eq!(ThemeId::from_slot_index(8), ThemeId::P3rReload);
        for (i, id) in ThemeId::ALL.into_iter().enumerate() {
            assert_eq!(id.slot_index(), i);
            assert_eq!(ThemeId::from_slot_index(i as u8), id);
            assert_eq!(ThemeId::from_str_id(id.as_str()), id);
        }
        assert_eq!(ThemeId::COUNT, 16);
        assert_eq!(ThemeId::ALL.len(), 16);
        assert_eq!(
            ThemeId::from_str_id("unknown-random-theme"),
            ThemeId::IonTide
        );
    }

    #[test]
    fn wcag_gate_all_eight_themes_all_semantic_tokens_pass() {
        if let Err(violations) = verify_all_themes_wcag_compliance() {
            panic!(
                "WCAG 2.1 contrast gate failed across {} themes with {} violations:\n{}",
                ThemeId::COUNT,
                violations.len(),
                violations.join("\n")
            );
        }
    }

    #[test]
    fn tide_r2_palette_passes_all_five_surface_wcag_gates() {
        let tide = tide_r2_palette();
        verify_palette_wcag_compliance("tide-r2", &tide).unwrap_or_else(|violations| {
            panic!("Tide R2 WCAG gate failed: {}", violations.join("\n"))
        });
        assert!(tide.is_light);
        assert!(tide.noise_amount <= 0.0078);
        assert_eq!(tide.double_border_inset, 0.0);
        assert_eq!(tide.card_radius, 2.0);
        assert_eq!(tide.border_width, 1.0);
    }

    #[test]
    fn theme_id_backward_compatible_serde_and_from_str() {
        let cases: &[(&str, ThemeId)] = &[
            ("\"abyssal-biolume\"", ThemeId::AbyssalBiolume),
            ("\"deepseek_whale\"", ThemeId::AbyssalBiolume),
            ("\"deepseek-whale\"", ThemeId::AbyssalBiolume),
            ("\"obsidian-prism\"", ThemeId::ObsidianPrism),
            ("\"kinetic_monolith\"", ThemeId::ObsidianPrism),
            ("\"kinetic-monolith\"", ThemeId::ObsidianPrism),
            ("\"spatial-astral-study\"", ThemeId::SpatialAstralStudy),
            ("\"yanqing_obsidian\"", ThemeId::SpatialAstralStudy),
            ("\"yanqing-obsidian\"", ThemeId::SpatialAstralStudy),
            ("\"moonlight_glass\"", ThemeId::SpatialAstralStudy),
            ("\"moonlight-glass\"", ThemeId::SpatialAstralStudy),
            ("\"astral-liquid-glass\"", ThemeId::SpatialAstralStudy),
            ("\"celadon_light\"", ThemeId::NeoCeladonEditorial),
            ("\"celadon-light\"", ThemeId::NeoCeladonEditorial),
            ("\"neo-celadon-editorial\"", ThemeId::NeoCeladonEditorial),
            ("\"sunlit-conservatory\"", ThemeId::SunlitConservatory),
            ("\"astrolabe-lattice\"", ThemeId::AstrolabeLattice),
            ("\"golden-dusk-study\"", ThemeId::GoldenDuskStudy),
            ("\"gemini-starcat\"", ThemeId::GeminiStarcat),
            ("\"gemini_starcat\"", ThemeId::GeminiStarcat),
            ("\"GeminiStarcat\"", ThemeId::GeminiStarcat),
            ("\"starcat\"", ThemeId::GeminiStarcat),
            ("\"p3r-reload\"", ThemeId::P3rReload),
            ("\"p3r_reload\"", ThemeId::P3rReload),
            ("\"p3r\"", ThemeId::P3rReload),
            ("\"horizon-porcelain\"", ThemeId::HorizonPorcelain),
            ("\"horizon_porcelain\"", ThemeId::HorizonPorcelain),
            ("\"porcelain\"", ThemeId::HorizonPorcelain),
            ("\"horizon-void\"", ThemeId::HorizonVoid),
            ("\"horizon_void\"", ThemeId::HorizonVoid),
            ("\"event-horizon\"", ThemeId::HorizonVoid),
            ("\"blackhole\"", ThemeId::HorizonVoid),
        ];
        for &(json_str, expected) in cases {
            let parsed: ThemeId = serde_json::from_str(json_str)
                .unwrap_or_else(|e| panic!("failed to deserialize {json_str}: {e}"));
            assert_eq!(parsed, expected, "serde mismatch for {json_str}");
        }

        assert_eq!(
            ThemeId::from_str_id("yanqing_obsidian"),
            ThemeId::SpatialAstralStudy
        );
        assert_eq!(
            ThemeId::from_str_id("moonlight_glass"),
            ThemeId::SpatialAstralStudy
        );
        assert_eq!(
            ThemeId::from_str_id("celadon_light"),
            ThemeId::NeoCeladonEditorial
        );
        assert_eq!(
            ThemeId::from_str_id("deepseek_whale"),
            ThemeId::AbyssalBiolume
        );
        assert_eq!(
            ThemeId::from_str_id("kinetic_monolith"),
            ThemeId::ObsidianPrism
        );
        assert_eq!(
            ThemeId::from_str_id("sunlit-conservatory"),
            ThemeId::SunlitConservatory
        );
        assert_eq!(
            ThemeId::from_str_id("astrolabe-lattice"),
            ThemeId::AstrolabeLattice
        );
        assert_eq!(
            ThemeId::from_str_id("golden-dusk-study"),
            ThemeId::GoldenDuskStudy
        );
        assert_eq!(
            ThemeId::from_str_id("gemini-starcat"),
            ThemeId::GeminiStarcat
        );
        assert_eq!(ThemeId::from_str_id("starcat"), ThemeId::GeminiStarcat);
        assert_eq!(ThemeId::from_str_id("星语猫娘"), ThemeId::GeminiStarcat);
        assert_eq!(ThemeId::from_str_id("p3r-reload"), ThemeId::P3rReload);
        assert_eq!(ThemeId::from_str_id("午夜电青"), ThemeId::P3rReload);
        assert_eq!(
            ThemeId::from_str_id("horizon-porcelain"),
            ThemeId::HorizonPorcelain
        );
        assert_eq!(ThemeId::from_str_id("视界瓷白"), ThemeId::HorizonPorcelain);
        assert_eq!(ThemeId::from_str_id("horizon-void"), ThemeId::HorizonVoid);
        assert_eq!(ThemeId::from_str_id("事件视界"), ThemeId::HorizonVoid);
        assert_eq!(
            ThemeId::from_str_id("tide-letter-r2"),
            ThemeId::TideLetterR2
        );
        assert_eq!(ThemeId::from_str_id("潮汐来信"), ThemeId::TideLetterR2);

        // 校验全部 16 套主题序列化再反序列化闭环无损
        for theme in ThemeId::ALL {
            let encoded = serde_json::to_string(&theme).unwrap();
            let decoded: ThemeId = serde_json::from_str(&encoded).unwrap();
            assert_eq!(decoded, theme);
            assert_eq!(ThemeId::from_str_id(theme.as_str()), theme);
            assert_eq!(ThemeId::from_slot_index(theme.slot_index() as u8), theme);
        }
    }

    #[test]
    fn theme_overrides_sanitize_effective_palette_and_font_scale() {
        let _guard = TEST_GLOBAL_THEME_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let dirty = ThemeOverrides {
            palette_theme_id: Some(ThemeId::GeminiStarcat),
            backdrop_mode: BackdropMode::Ambient,
            backdrop_opacity: f32::NAN,
            surface_style: Some(SurfaceStyleOverride::Chamfer),
            glass_blur_px: Some(99),
            motion_mode: MotionMode::Reduced,
            font_scale: 2.5,
            sync_avatar_on_theme_change: false,
            reading_dim_backdrop: true,
            mood_border_beam: false,
            p3r_wallpaper_slug: Some(" ../evil ".to_string()),
            p3r_cast_id: Some("not-a-valid-cast".to_string()),
        };
        let clean = dirty.sanitized();
        assert!(!clean.is_default());
        assert!((clean.backdrop_opacity - 1.0).abs() < 1e-5);
        assert_eq!(clean.glass_blur_px, Some(48));
        assert!((clean.font_scale - 1.35).abs() < 1e-5);
        assert!(clean.p3r_wallpaper_slug.is_none());
        assert!(clean.p3r_cast_id.is_none());
        assert!((clean.effective_backdrop_opacity(true) - 0.20).abs() < 1e-5);
        assert!((clean.effective_backdrop_opacity(false) - 1.0).abs() < 1e-5);

        // 验证旧版 JSON（缺少 v2.6 新增 3 字段）反序列化 100% 向后兼容
        let legacy_json = r#"{"backdropMode":"image","backdropOpacity":0.8,"fontScale":1.0}"#;
        let parsed_legacy: ThemeOverrides = serde_json::from_str(legacy_json).unwrap();
        assert!(parsed_legacy.reading_dim_backdrop);
        assert!(parsed_legacy.mood_border_beam);
        assert!(parsed_legacy.p3r_wallpaper_slug.is_none());

        let eff = effective_palette_for(ThemeId::AbyssalBiolume, &clean);
        assert_eq!(eff.id, ThemeId::AbyssalBiolume);
        assert_eq!(
            eff.accent_primary,
            ThemeId::GeminiStarcat.palette().accent_primary
        );
        assert!(eff.use_chamfer);
        assert!(
            eff.glass_refraction > 0.02 && eff.glass_refraction <= 0.06,
            "ST-LG-1 glass_refraction must be clamped <= 0.06, got {}",
            eff.glass_refraction
        );

        let prev_theme = active_theme();
        let prev_ov = active_theme_overrides();
        let ctx = egui::Context::default();
        apply_theme_with_overrides(&ctx, ThemeId::GeminiStarcat, &clean);
        let body_size = ctx.style().text_styles[&TextStyle::Body].size;
        assert!((body_size - type_scale::BODY * 1.35).abs() < 0.05);
        // 恢复默认全局状态，避免污染其他并行测试
        set_active_theme(prev_theme);
        set_active_theme_overrides(prev_ov);
    }

    #[test]
    fn font_definitions_register_bold_mono_and_serif_families() {
        let (defs, rep) = build_cjk_font_definitions();
        assert!(rep.loaded);
        assert!(defs.families.contains_key(&font_family_bold()));
        assert!(defs.families.contains_key(&font_family_serif()));
        assert!(!defs.families[&font_family_bold()].is_empty());
        assert!(!defs.families[&font_family_serif()].is_empty());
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
    fn seven_themes_geometry_and_light_dark_flags_match_specs() {
        let prism = ThemeId::ObsidianPrism.palette();
        assert!(prism.use_chamfer);
        assert!(prism.chamfer_px > 0.0);
        assert!(!prism.is_light);

        let astrolabe = ThemeId::AstrolabeLattice.palette();
        assert!(astrolabe.use_chamfer);
        assert_eq!(astrolabe.chamfer_corners, [6.0, 6.0, 6.0, 6.0]);
        assert!(astrolabe.double_border_inset > 1.0);
        assert!(!astrolabe.is_light);

        let astral = ThemeId::SpatialAstralStudy.palette();
        assert!(astral.floating_island_chrome);
        assert!((astral.card_radius - 20.0).abs() < 0.01);

        let cel = ThemeId::NeoCeladonEditorial.palette();
        assert!(cel.is_light);
        assert!(!cel.use_chamfer);
        assert!(cel.border_width < 0.8);

        let sunlit = ThemeId::SunlitConservatory.palette();
        assert!(sunlit.is_light);
        assert!(!sunlit.use_chamfer);

        let dusk = ThemeId::GoldenDuskStudy.palette();
        assert!(!dusk.is_light);

        let starcat = ThemeId::GeminiStarcat.palette();
        assert!(!starcat.is_light);
        assert!(!starcat.use_chamfer);
        assert!((starcat.card_radius - 16.0).abs() < 0.01);
        assert!((starcat.double_border_inset - 3.0).abs() < 0.01);
        assert_eq!(ThemeId::GeminiStarcat.code_num(), "11");
        assert_eq!(ThemeId::GeminiStarcat.avatar_id(), "gemini-starcat");
        assert_eq!(
            ThemeId::GeminiStarcat.widget_style(),
            StageWidgetStyle::StarcatConstellation
        );

        let p3r = ThemeId::P3rReload.palette();
        assert!(!p3r.is_light);
        assert!(!p3r.use_chamfer);
        assert_eq!(p3r.chamfer_corners, [0.0, 12.0, 0.0, 12.0]);
        assert_eq!(p3r.decor_seal, Color32::from_rgb(0xE1, 0x1D, 0x48));
        assert_eq!(
            ThemeId::P3rReload.widget_style(),
            StageWidgetStyle::P3rTacticalSlash
        );

        let porcelain = ThemeId::HorizonPorcelain.palette();
        assert!(porcelain.is_light);
        assert!(!porcelain.use_chamfer);
        assert!(porcelain.floating_island_chrome);
        assert!(porcelain.double_border_inset > 1.0);
        assert_eq!(
            ThemeId::HorizonPorcelain.widget_style(),
            StageWidgetStyle::HorizonEventHorizon
        );

        let void = ThemeId::HorizonVoid.palette();
        assert!(!void.is_light);
        assert!(!void.use_chamfer);
        assert!(void.floating_island_chrome);
        assert!(void.double_border_inset > 1.0);
        assert_eq!(
            ThemeId::HorizonVoid.widget_style(),
            StageWidgetStyle::HorizonEventHorizon
        );
    }

    #[test]
    fn theme_palette_lerp_and_contrast_on_are_accurate() {
        let dark = ThemeId::ObsidianPrism.palette();
        let light = ThemeId::NeoCeladonEditorial.palette();

        let p0 = ThemePalette::lerp(&dark, &light, 0.0);
        assert_eq!(p0.surface_0, dark.surface_0);
        assert!(!p0.is_light);
        assert!(p0.use_chamfer);

        let p1 = ThemePalette::lerp(&dark, &light, 1.0);
        assert_eq!(p1.surface_0, light.surface_0);
        assert!(p1.is_light);
        assert!(!p1.use_chamfer);

        let mid = ThemePalette::lerp(&dark, &light, 0.5);
        assert!(mid.is_light);
        assert!(mid.surface_0.r() > dark.surface_0.r() && mid.surface_0.r() < light.surface_0.r());
        assert!((mid.card_radius - 3.0).abs() < 0.05);

        // 验证 contrast_on 在全部 8 主题的语义色上均 >= 4.5:1
        for t in ThemeId::ALL {
            let tp = t.palette();
            for bg in [
                tp.accent_primary,
                tp.accent_secondary,
                tp.semantic_ok,
                tp.semantic_warn,
                tp.semantic_err,
                tp.seal_red,
            ] {
                let fg = contrast_on(bg);
                let ratio = wcag_contrast_ratio(fg, bg);
                assert!(
                    ratio >= 4.5,
                    "{:?}: contrast_on({bg:?}) returned {fg:?} with ratio {ratio:.2}:1 < 4.5:1",
                    t
                );
            }
        }
    }

    #[test]
    fn font_scale_bounds_and_roles_scale_monotonically() {
        let _guard = TEST_GLOBAL_THEME_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let prev = active_theme_overrides();
        let ctx = egui::Context::default();
        let mut ov = prev.clone();

        ov.font_scale = 0.50; // 低于下限应钳制到 0.85
        set_active_theme_overrides(ov.clone());
        assert!((font_scale() - 0.85).abs() < 1e-4);
        let s_min = scaled_px(type_scale::BODY);
        let micro_min = scaled_px(type_scale::MICRO);
        assert!(
            micro_min >= 9.5,
            "micro font must obey 9.5px floor: {micro_min}"
        );

        ov.font_scale = 1.00;
        set_active_theme_overrides(ov.clone());
        let s_mid = scaled_px(type_scale::BODY);

        ov.font_scale = 1.90; // 高于上限应钳制到 1.35
        set_active_theme_overrides(ov);
        assert!((font_scale() - 1.35).abs() < 1e-4);
        let s_max = scaled_px(type_scale::BODY);

        assert!(
            s_min < s_mid && s_mid < s_max,
            "{s_min} < {s_mid} < {s_max}"
        );
        assert!(font_id(&ctx, FontRole::Display).size > font_id(&ctx, FontRole::Body).size);

        set_active_theme_overrides(prev);
    }

    #[test]
    fn p3r_all_nine_cast_palettes_pass_wcag_and_auto_switch_light_dark() {
        assert_eq!(P3R_CAST_THEMES.len(), 9);
        assert_eq!(ThemeId::COUNT, 16);

        let mut violations = Vec::new();
        for spec in &P3R_CAST_THEMES {
            let pal = p3r_cast_palette(spec.id)
                .unwrap_or_else(|| panic!("missing p3r_cast_palette for {}", spec.id));
            assert_eq!(pal.id, ThemeId::P3rReload);
            // v4.6.1: 保留各角色自身切角与圆角人格，不再全局抹平为 false / 14.0
            assert!(pal.card_radius >= 0.0 && pal.card_radius <= 24.0);
            assert_eq!(pal.is_light, spec.is_light);
            if let Err(mut errs) =
                verify_palette_wcag_compliance(&format!("P3R({})", spec.id), &pal)
            {
                violations.append(&mut errs);
            }

            let ov = ThemeOverrides {
                p3r_cast_id: Some(format!("p3r-{}", spec.id)),
                ..ThemeOverrides::default()
            }
            .sanitized();
            assert_eq!(ov.p3r_cast_id.as_deref(), Some(spec.id));
            let eff = effective_palette_for(ThemeId::P3rReload, &ov);
            assert_eq!(eff.surface_0, pal.surface_0);
            assert_eq!(eff.is_light, spec.is_light);
            let vis = build_visuals_for_palette(eff);
            assert_eq!(vis.dark_mode, !spec.is_light);
        }
        assert!(
            violations.is_empty(),
            "P3R 9 cast themes WCAG 2.1 gate failed with {} violations:\n{}",
            violations.len(),
            violations.join("\n")
        );

        // 校验全部 16 套内置主题均严守 ST-LG-1 折射上限 <= 0.06
        for t in ThemeId::ALL {
            assert!(
                t.palette().glass_refraction <= 0.06,
                "{:?} glass_refraction exceeded 0.06: {}",
                t,
                t.palette().glass_refraction
            );
        }
        assert!(tide_r2_palette().glass_refraction <= 0.06);

        // 校验 9 位旗舰角色展示名正式规范化（零旧昵称），且 02 DeepSeek 与 09 GLM 色相不撞青
        let expected_names = [
            "Gemini", "DeepSeek", "ChatGPT", "Claude", "Kimi", "Qwen", "MiniMax", "Grok", "GLM",
        ];
        let actual_names: Vec<&str> = P3R_CAST_THEMES.iter().map(|s| s.name_zh).collect();
        assert_eq!(actual_names, expected_names);
        assert_eq!(p3r_cast_spec("gpt").unwrap().en, "CHATGPT");
        let ds_acc = p3r_cast_palette("deepseek").unwrap().accent_primary;
        let glm_acc = p3r_cast_palette("glm").unwrap().accent_primary;
        assert!(
            (ds_acc.b() as i16 - glm_acc.b() as i16).abs() >= 60,
            "02 DeepSeek ({ds_acc:?}) and 09 GLM ({glm_acc:?}) must not collide in cyan"
        );
        for spec in &P3R_CAST_THEMES {
            let pal = p3r_cast_palette(spec.id).unwrap();
            assert!(
                pal.glass_refraction <= 0.06,
                "P3R({}) glass_refraction exceeded 0.06: {}",
                spec.id,
                pal.glass_refraction
            );
        }

        // 验证 ChatGPT & Qwen 为高调浅色，其余 7 位为深色
        assert!(p3r_cast_palette("gpt").unwrap().is_light);
        assert!(p3r_cast_palette("chatgpt").unwrap().is_light);
        assert!(p3r_cast_palette("qwen").unwrap().is_light);
        assert!(!p3r_cast_palette("gemini").unwrap().is_light);
        assert!(!p3r_cast_palette("deepseek").unwrap().is_light);
        assert!(!p3r_cast_palette("claude").unwrap().is_light);
        assert!(!p3r_cast_palette("kimi").unwrap().is_light);
        assert!(!p3r_cast_palette("minimax").unwrap().is_light);
        assert!(!p3r_cast_palette("grok").unwrap().is_light);
        assert!(!p3r_cast_palette("glm").unwrap().is_light);
    }

    #[test]
    fn minimal_white_lite_palette_passes_wcag_and_disables_blur_and_motion() {
        let lite = minimal_white_lite_palette();
        assert!(lite.is_light);
        assert_eq!(lite.surface_0, Color32::from_rgb(0xFF, 0xFF, 0xFF));
        assert_eq!(lite.bg_void, Color32::from_rgb(0xFF, 0xFF, 0xFF));
        assert_eq!(lite.glass_refraction, 0.0);
        assert_eq!(lite.noise_amount, 0.0);
        assert!(!lite.floating_island_chrome);
        assert!(!lite.use_chamfer);

        let wcag_res = verify_palette_wcag_compliance("MinimalWhiteLite", &lite);
        assert!(
            wcag_res.is_ok(),
            "MinimalWhiteLite palette WCAG failed: {:?}",
            wcag_res.err()
        );

        with_test_low_power_lite_mode(true, || {
            assert!(is_low_power_lite_mode());
            assert_eq!(active_motion_mode(), MotionMode::Off);
            let eff = effective_palette_for(ThemeId::AbyssalBiolume, &ThemeOverrides::default());
            assert_eq!(eff.surface_0, Color32::from_rgb(0xFF, 0xFF, 0xFF));
            assert_eq!(eff.glass_refraction, 0.0);
        });
    }

    #[test]
    fn custom_v11_runtime_theme_preserves_tokens_and_reverts_cleanly_to_builtin() {
        let _guard = TEST_GLOBAL_THEME_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let prev_theme = active_theme();
        let prev_ov = active_theme_overrides();
        let ctx = egui::Context::default();

        let snap = crate::theme_runtime_v11::ThemeSnapshot {
            revision: 7,
            digest: "sha256:custom-violet-v11".to_string(),
            active_theme_id: "aurora-violet-community".to_string(),
            manifest: serde_json::json!({
                "name": "极光紫域",
                "colorScheme": "dark",
                "tokens": {
                    "surface": { "canvas": "#140B24", "card": "#1F1236" },
                    "text": { "primary": "#F4EEFF" },
                    "accent": { "primary": "#D966FF" }
                },
                "surface": { "style": "chamfer", "chamferPx": 10.0, "radiusPx": 0.0 },
                "typography": { "scale": 1.15 }
            }),
            overrides: None,
        };
        let mut rt = crate::theme_runtime_v11::DynamicThemeRuntime::default();
        let resolved = rt.apply_snapshot(&snap).expect("custom v1.1 snapshot");
        apply_dynamic_theme_runtime(&ctx, &rt, &ThemeOverrides::default());

        assert_eq!(
            active_custom_theme_id().as_deref(),
            Some("aurora-violet-community")
        );
        let custom_pal = active_palette();
        assert_eq!(custom_pal.surface_0, Color32::from_rgb(0x14, 0x0B, 0x24));
        assert_eq!(
            custom_pal.accent_primary,
            Color32::from_rgb(0xD9, 0x66, 0xFF)
        );
        assert!(custom_pal.use_chamfer);
        assert!((font_scale() - 1.15).abs() < 1e-4);

        // 竖图负空间构图薄桥接保护角色头部
        let framing = compute_portrait_scene_framing(
            egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1920.0, 1080.0)),
            [1080, 1920],
            resolved
                .scenes
                .get(&crate::theme_runtime_v11::SceneSlotKind::Home),
            custom_pal.surface_0,
        );
        assert!(framing.head_protected);
        assert!(framing.has_negative_space);

        // 切回内置主题后必须 100% 清除自定义覆盖并恢复内置配色
        apply_theme_with_overrides(&ctx, prev_theme, &prev_ov);
        assert!(active_custom_theme_id().is_none());
        assert_eq!(
            active_palette().surface_0,
            effective_palette_for(prev_theme, &prev_ov).surface_0
        );
    }

    #[test]
    fn v43_endfield_industrial_tokens_wcag_serde_and_tactical_hud_mapping() {
        let tid = ThemeId::EndfieldIndustrial;
        assert_eq!(tid.code_num(), "16");
        assert_eq!(tid.display_name(), "终末纪元 · Endfield");
        assert_eq!(tid.short_label_zh(), "16 终末");
        assert_eq!(tid.as_str(), "endfield-industrial");
        assert_eq!(tid.widget_style(), StageWidgetStyle::EndfieldTelemetry);
        assert!(!tid.is_light());

        let tp = tid.palette();
        assert_eq!(tp.surface_0, Color32::from_rgb(0x0B, 0x0D, 0x10));
        assert_eq!(tp.surface_1, Color32::from_rgb(0x12, 0x15, 0x19));
        assert_eq!(tp.surface_2, Color32::from_rgb(0x19, 0x1D, 0x23));
        assert_eq!(tp.accent_primary, Color32::from_rgb(0xFF, 0xE1, 0x00));
        assert_eq!(tp.accent_secondary, Color32::from_rgb(0x00, 0xD4, 0xAA));
        assert_eq!(tp.text_primary, Color32::from_rgb(0xE8, 0xEC, 0xF0));
        assert_eq!(tp.text_secondary, Color32::from_rgb(0x9A, 0xA5, 0xB1));
        assert_eq!(tp.decor_seal, Color32::from_rgb(0xFF, 0x4D, 0x2D));
        assert!(tp.use_chamfer);
        assert_eq!(tp.chamfer_corners, [2.0, 14.0, 2.0, 14.0]);
        assert!((tp.border_width - 1.15).abs() < 1e-4);
        assert_eq!(tp.glass_refraction, 0.0);

        // #FFE100 安全明黄上深炭黑反色文字对比度必须 > 14:1
        let on_yellow = contrast_on(tp.accent_primary);
        let ratio_on_yellow = wcag_contrast_ratio(on_yellow, tp.accent_primary);
        assert!(
            ratio_on_yellow > 14.0,
            "contrast on #FFE100 must exceed 14:1, got {ratio_on_yellow:.2}:1"
        );

        // 全 16 套主题 WCAG 对比度门禁 100% 通过
        verify_all_themes_wcag_compliance().expect("all themes must pass WCAG gate");

        // 默认表面工艺映射为 TacticalHud
        assert_eq!(
            effective_surface_style(&tp, &ThemeOverrides::default()),
            SurfaceStyleOverride::TacticalHud
        );

        // ThemeId 与 SurfaceStyleOverride::TacticalHud 序列化/反序列化往返
        let encoded_tid = serde_json::to_string(&tid).unwrap();
        assert_eq!(encoded_tid, "\"endfield-industrial\"");
        assert_eq!(serde_json::from_str::<ThemeId>(&encoded_tid).unwrap(), tid);
        assert_eq!(ThemeId::from_str_id("endfield"), tid);
        assert_eq!(ThemeId::from_str_id("终末纪元"), tid);
        assert_eq!(ThemeId::from_str_id("终末仪轨"), ThemeId::ObsidianPrism);

        let encoded_surf = serde_json::to_string(&SurfaceStyleOverride::TacticalHud).unwrap();
        assert_eq!(encoded_surf, "\"tacticalHud\"");
        assert_eq!(
            serde_json::from_str::<SurfaceStyleOverride>(&encoded_surf).unwrap(),
            SurfaceStyleOverride::TacticalHud
        );
        assert_eq!(
            serde_json::from_str::<SurfaceStyleOverride>("\"tactical-hud\"").unwrap(),
            SurfaceStyleOverride::TacticalHud
        );
    }

    #[test]
    fn v43_endfield_default_surface_blocks_glass_blur_px_leakage() {
        let overrides = ThemeOverrides {
            surface_style: None,
            glass_blur_px: Some(28),
            ..ThemeOverrides::default()
        };
        let eff = effective_palette_for(ThemeId::EndfieldIndustrial, &overrides);
        assert_eq!(
            effective_surface_style(&eff, &overrides),
            SurfaceStyleOverride::TacticalHud
        );
        assert_eq!(
            eff.glass_refraction, 0.0,
            "default EndfieldIndustrial (surface_style: None) must suppress glass_blur_px leakage"
        );
    }

    #[test]
    fn v45_weave_linen_day_and_indigo_night_pass_wcag_aaa_and_serde() {
        let day = ThemeId::WeaveLinenDay;
        let night = ThemeId::WeaveIndigoNight;
        assert_eq!(day.code_num(), "18");
        assert_eq!(night.code_num(), "19");
        assert!(day.is_light());
        assert!(!night.is_light());
        assert_eq!(ThemeId::from_str_id("weave-day"), day);
        assert_eq!(ThemeId::from_str_id("暖亚麻昼织"), day);
        assert_eq!(ThemeId::from_str_id("weave-night"), night);
        assert_eq!(ThemeId::from_str_id("深海靛夜织"), night);
        assert_eq!(
            serde_json::from_str::<ThemeId>(&serde_json::to_string(&day).unwrap()).unwrap(),
            day
        );
        assert_eq!(
            serde_json::from_str::<ThemeId>(&serde_json::to_string(&night).unwrap()).unwrap(),
            night
        );

        let dp = day.palette();
        let np = night.palette();
        verify_palette_wcag_compliance("WeaveLinenDay", &dp).expect("WeaveLinenDay WCAG pass");
        verify_palette_wcag_compliance("WeaveIndigoNight", &np)
            .expect("WeaveIndigoNight WCAG pass");
        assert!(
            wcag_contrast_ratio(dp.text_primary, dp.surface_0) >= 14.0,
            "WeaveLinenDay primary contrast must exceed 14:1"
        );
        assert!(
            wcag_contrast_ratio(np.text_primary, np.surface_0) >= 13.5,
            "WeaveIndigoNight primary contrast must exceed 13.5:1"
        );
    }

    #[test]
    fn v451_ion_v2_density_tiers_archetypes_typography_and_vf_guard() {
        // 1. 三档玻璃密度精确对齐规格（Ambient .62/.44, Table .78/.66, DenseForm .88/.80）
        let amb_dark = GlassDensityTier::Ambient.spec(false);
        assert_eq!(amb_dark.shell_alpha, 158);
        assert_eq!(amb_dark.sub_alpha, 112);
        assert!(amb_dark.max_refraction <= 0.06);

        let tbl_dark = GlassDensityTier::Table.spec(false);
        assert_eq!(tbl_dark.shell_alpha, 199);
        assert_eq!(tbl_dark.sub_alpha, 168);

        let dense_dark = GlassDensityTier::DenseForm.spec(false);
        assert_eq!(dense_dark.shell_alpha, 224);
        assert_eq!(dense_dark.sub_alpha, 204);
        assert_eq!(dense_dark.max_refraction, 0.0);

        // 2. 16 套主题 4 大家族精确覆盖（4 + 4 + 3 + 5 = 16）
        let mut counts = [0usize; 4];
        for t in ThemeId::ALL {
            match t.archetype() {
                ThemeArchetype::IonFrameless => counts[0] += 1,
                ThemeArchetype::CharacterTactical => counts[1] += 1,
                ThemeArchetype::AtmosphericGlass => counts[2] += 1,
                ThemeArchetype::EditorialPaper => counts[3] += 1,
            }
        }
        assert_eq!(counts, [4, 4, 3, 5]);
        assert!(ThemeId::IonTide.archetype().prefers_serif_headings());
        assert!(!ThemeId::P3rReload.archetype().prefers_serif_headings());
        assert!(ThemeId::WeaveLinenDay.archetype().is_editorial_paper());

        // 3. 8 档字阶与 11.5px 下限
        let _guard = TEST_GLOBAL_THEME_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let prev_theme = active_theme();
        let prev_ov = active_theme_overrides();
        set_active_theme(ThemeId::IonTide);
        let mut ov = prev_ov.clone();
        ov.font_scale = 0.85;
        set_active_theme_overrides(ov.clone());
        assert!(scaled_px(type_scale::MICRO) >= 11.5);
        assert!(scaled_px(type_scale::EYEBROW_MONO) >= 11.5);
        ov.font_scale = 1.0;
        set_active_theme_overrides(ov);
        let ctx = egui::Context::default();
        assert!(font_id(&ctx, FontRole::HeroGreeting).size > font_id(&ctx, FontRole::Display).size);
        assert!(font_id(&ctx, FontRole::ReadingBody).size > font_id(&ctx, FontRole::Body).size);
        assert_eq!(font_id(&ctx, FontRole::EyebrowMono).family, FontFamily::Monospace);

        // 4. VF 黑名单拦截
        assert!(validate_static_font_bytes("NotoSansSC-VF.ttf", &[0u8; 32_768]).is_err());
        assert!(validate_static_font_bytes("NotoSerifSC-VF.ttf", &[0u8; 32_768]).is_err());

        set_active_theme(prev_theme);
        set_active_theme_overrides(prev_ov);
    }

    #[test]
    fn ion_v3_four_archetype_differentiation_and_p3r_stroke_scope() {
        // 1. EditorialPaper 零模糊 / 零阴影 / 纯透明度水墨过渡
        for tid in [
            ThemeId::NeoCeladonEditorial,
            ThemeId::SunlitConservatory,
            ThemeId::TideLetterR2,
            ThemeId::WeaveLinenDay,
            ThemeId::WeaveIndigoNight,
        ] {
            let pal = tid.palette();
            assert_eq!(pal.glass_refraction, 0.0, "{tid:?} must enforce zero blur");
            assert!(pal.uses_zero_blur());
            assert!(pal.archetype().uses_opacity_only_transition());
            let vis = build_visuals_for_palette(pal);
            assert_eq!(vis.window_shadow, Shadow::NONE);
            assert_eq!(vis.popup_shadow, Shadow::NONE);
        }
        let cel = ThemeId::NeoCeladonEditorial.palette();
        assert!((cel.border_width - 0.5).abs() < 0.01);

        // 2. EndfieldIndustrial 24px 微栅格与 [2, 14, 2, 14] 切角
        let endfield = ThemeId::EndfieldIndustrial.palette();
        assert!(endfield.uses_24px_microgrid());
        assert!(endfield.use_chamfer);
        assert_eq!(endfield.chamfer_corners, [2.0, 14.0, 2.0, 14.0]);

        // 3. P3rReload #4C74B7 仅限定于 surface0-2，且 tp.use_chamfer 保持单一真相源
        let p3r = ThemeId::P3rReload.palette();
        assert!(p3r.uses_cobalt_wipe());
        let expected_cobalt = Color32::from_rgb(0x4C, 0x74, 0xB7);
        assert_eq!(p3r.surface_layer_stroke(0), expected_cobalt);
        assert_eq!(p3r.surface_layer_stroke(1), expected_cobalt);
        assert_eq!(p3r.surface_layer_stroke(2), expected_cobalt);
        assert_eq!(p3r.surface_layer_stroke(3), p3r.hairline);
        assert_eq!(p3r.surface_layer_stroke(4), p3r.hairline);
        let p3r_vis = build_visuals_for_palette(p3r);
        assert_eq!(p3r_vis.window_stroke.color, expected_cobalt);
        assert_eq!(p3r_vis.widgets.inactive.bg_stroke.color, expected_cobalt);
        assert_ne!(p3r_vis.widgets.hovered.bg_stroke.color, expected_cobalt);
        assert_ne!(p3r_vis.widgets.active.bg_stroke.color, expected_cobalt);
        // 其他主题不受 #4C74B7 溢出影响
        assert_ne!(
            ThemeId::IonTide.palette().surface_layer_stroke(0),
            expected_cobalt
        );
    }

    #[test]
    fn active_palette_epoch_cache_invalidates_across_all_mutators_without_cloning() {
        let _guard = TEST_GLOBAL_THEME_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let prev_theme = active_theme();
        let prev_ov = active_theme_overrides();

        set_active_theme(ThemeId::IonTide);
        let p_ion = active_palette();
        assert_eq!(p_ion.id, ThemeId::IonTide);
        assert_eq!(active_palette().accent_primary, p_ion.accent_primary);

        set_active_theme(ThemeId::EndfieldIndustrial);
        assert_eq!(active_palette().id, ThemeId::EndfieldIndustrial);

        let mut ov = prev_ov.clone();
        ov.surface_style = Some(SurfaceStyleOverride::Solid);
        set_active_theme_overrides(ov);
        assert_eq!(
            active_surface_style_override(),
            Some(SurfaceStyleOverride::Solid)
        );
        assert_eq!(
            active_effective_surface_style(&active_palette()),
            SurfaceStyleOverride::Solid
        );

        let custom = ThemeId::GoldenDuskStudy.palette();
        set_render_palette_override(Some(custom));
        assert_eq!(active_palette().id, ThemeId::GoldenDuskStudy);
        set_render_palette_override(None);
        assert_eq!(active_palette().id, ThemeId::EndfieldIndustrial);

        with_test_low_power_lite_mode(true, || {
            assert_eq!(active_palette().is_light, true);
        });
        assert_eq!(active_palette().id, ThemeId::EndfieldIndustrial);

        set_active_theme(prev_theme);
        set_active_theme_overrides(prev_ov);
    }
}
