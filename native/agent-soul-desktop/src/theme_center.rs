//! AgentSoulNative v2.6.0 旗舰四分页原生主题中心 (`theme_center.rs`)。
//!
//! 工业级旗舰原生 `egui` 主题工作台，顶部清晰 4 分页导航：
//! 1. **旗舰十六曜 (`Flagship11`)**：展示全部 16 套原生旗舰主题（含 ION · 月蝶星潮）、
//!    高定标本卡、P3R 18 张高清双画风壁纸速切黄金双栏舞台、WCAG 2.1 对比度徽章、6 色票复制、JSON 导出导入、微缩桌面仿真预览与实时试穿；
//! 2. **在线社区商店 (`OnlineStore`)**：对接 Core `GET /api/themes/store` 拉取 `v4main/themes/registry.json`，
//!    支持拉取刷新、10 秒实时试穿（可 `Esc` 提前还原）、一键安装/卸载、按需下载 4K 扩展包（`externalAssetUrl`）及本地社区库管理；
//! 3. **五维深度工坊 (`FiveAxisWorkshop`)**：独立大视野五维混搭微调 + 前往 P3R 高清双画风速切舞台快捷入口 +
//!    阅读降暗背景开关 (`reading_dim_backdrop`) + 实时情绪流光边框开关 (`mood_border_beam`) + Win32 桌面动态壁纸层挂载开关；
//! 4. **打包投稿与 PR 发布 (`PackageAndPr`)**：自定义 6 色调色工坊 + 实时 WCAG 2.1 AA 校验 + `.soultheme` 打包导入 +
//!    `.microrig` 活体校验台 + GitHub CLI (`gh`) 一键提 PR (`POST /api/github/theme-pr`) 与本地投稿包生成。

use crate::live2d::Live2DTextureBank;
use crate::models::{MicroRigValidateResponse, ThemePackageResponse, ThemePreparePrResponse};
use crate::soul_gfx::{self, BlurSourceLayer, SdfSurfaceStyle};
use crate::theme::{
    active_desktop_shell_mode, active_palette, bold_family_for, effective_palette_for,
    normalize_p3r_cast_id, p3r_cast_palette, p3r_cast_spec, palette, scaled_px, serif_family_for,
    type_scale, wcag_contrast_ratio, BackdropMode, DesktopShellMode, MotionMode, P3rCastThemeSpec,
    StageWidgetStyle, SurfaceStyleOverride, ThemeId, ThemeOverrides, ThemePalette, P3R_CAST_THEMES,
};
use crate::theme_runtime_v11::ThemeKey;
use crate::ui_assets::{
    compute_contain_rect, compute_cover_uv, paint_context_atlas_badge,
    paint_negative_space_wallpaper, paint_rounded_image, NegativeSpaceScene, P3rWallpaperCatalog,
    P3rWallpaperEntry, P3rWallpaperStyle, TextureLruCache, V22AssetLocator,
};
use crate::ui_kit::{
    action_pill_button, action_pill_button_enabled, bold_text, interactive_chip, mono_meta,
    paint_fading_hairline, paint_icon, paint_radial_glow, semantic_badge, toggle_pill_switch,
    IconKind,
};
use egui::{
    pos2, vec2, Align, Color32, CornerRadius, CursorIcon, FontId, Frame, Key, Layout, Margin,
    Modifiers, Painter, Rect, RichText, Sense, Shape, Stroke, StrokeKind, TextEdit, TextureId, Ui,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
mod layers;
pub use layers::AppearanceLayer;

/// 供 `--self-check` 零豆腐块审计的原生主题中心静态中文标签清单（严禁箭头/星形/Emoji 易乱码符号）。
#[allow(dead_code)]
pub(crate) const THEME_CENTER_UI_LABELS: &[&str] = &[
    "原生主题中心",
    "整套界面壳模式",
    "Tide Arc · 全十六主题通用",
    "沉浸航线壳 · Tide Arc",
    "经典工作台壳",
    "一键启用潮汐来信",
    "切回原界面",
    "十六旗舰画廊 · 在线社区商店 · 五维深度工坊 · 投稿 PR",
    "旗舰十六曜",
    "在线社区商店",
    "五维深度工坊",
    "打包投稿与 PR",
    "全部主题 (16)",
    "深色静谧 (11)",
    "浅色书房 (5)",
    "角色与联动 (4)",
    "深色静谧",
    "浅色书房",
    "五维混搭微调",
    "收起五维微调",
    "复制配置 JSON",
    "导入剪贴板 JSON",
    "重置微调",
    "重置五维微调",
    "前往灵境舞台",
    "舞台与陪伴立绘联动",
    "当前生效",
    "试穿中",
    "实时试穿",
    "立即应用",
    "取消并还原 (Esc)",
    "确认应用并保存",
    "色板混搭",
    "表面材质工艺",
    "背景呈现模式",
    "全局动效节奏",
    "排印字号缩放",
    "跟随主题",
    "跟随主题默认",
    "原画壁纸",
    "氛围星云",
    "极简渐变",
    "纯净无图",
    "全动效",
    "减弱动效",
    "关闭动效",
    "玻璃模糊半径",
    "背景透明度",
    "切换主题时自动联动舞台立绘",
    "搜索主题名 / 编号 / 标识 / 风格...",
    "清空",
    "未匹配到符合条件的主题，可清空检索词查看全部旗舰主题。",
    "磨砂玻璃",
    "液态折射",
    "宣纸乌丝",
    "战术斜切",
    "手账书签",
    "极光双线",
    "纯色素面",
    "战术终端",
    "主题工坊 · 自定义与打包投稿",
    "收起主题工坊",
    "同步社区主题",
    "从当前主题克隆",
    "保存到本地主题库",
    "一键打包 .soultheme",
    "一键导入 .soultheme",
    "生成本地 PR 投稿包",
    "通过 GitHub CLI 一键提 PR",
    "打开 GitHub PR 提交页",
    "活体 .microrig 预览校验台",
    "校验 .microrig",
    "社区与自制主题画廊",
    "应用此主题",
    "载入工坊",
    "删除",
    "拉取最新商店",
    "10秒实时试穿",
    "一键安装",
    "一键卸载",
    "按需下载 4K 扩展包",
    "已内置",
    "已安装",
    "阅读场景自动降暗背景",
    "实时情绪流光边框",
    "Win32 桌面动态壁纸层挂载",
    "P3R 18 张高清双画风壁纸速切（3200×1800 / 1600×2400）",
    "16:9 总攻击风 · 3200×1800",
    "2:3 负空间立绘 · 1600×2400",
    "切换同角色双风",
    "随机",
    "还原默认",
    "设为当前壁纸",
    "已设为当前壁纸",
    "当前预览生效中",
    "本地尚未安装 P3R 高清壁纸",
    "前往在线商店一键下载",
    "前往 P3R 高清双画风速切舞台",
    "终末纪元 P3R",
    "深色战术",
    "浅色高调",
    "生效中",
    "选人 · 左右切换构图 · Enter 应用",
    "免重编译动态主题",
    "本地字体提示",
    "拖拽 .soultheme v1.1 即可免重编译导入",
    "支持本地字体环境变量 AGENT_SOUL_DISPLAY_FONT（不打包受限字体）",
];

/// 主题中心顶部 4 分页导航枚举。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemeCenterTab {
    #[default]
    Flagship11,
    OnlineStore,
    FiveAxisWorkshop,
    PackageAndPr,
}

impl ThemeCenterTab {
    pub const ALL: [Self; 4] = [
        Self::Flagship11,
        Self::OnlineStore,
        Self::FiveAxisWorkshop,
        Self::PackageAndPr,
    ];

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Flagship11 => "旗舰十六曜",
            Self::OnlineStore => "在线社区商店",
            Self::FiveAxisWorkshop => "五维深度工坊",
            Self::PackageAndPr => "打包投稿与 PR",
        }
    }

    #[allow(dead_code)]
    pub fn subtitle_zh(self) -> &'static str {
        match self {
            Self::Flagship11 => "16 套原生旗舰 · 织我昼夜 AAA · P3R 黄金双栏舞台",
            Self::OnlineStore => "v4main 商店清单 · 一键安装卸载 · 4K 扩展包",
            Self::FiveAxisWorkshop => "五维混搭 · 阅读降暗 · 流光边框 · 动态桌面",
            Self::PackageAndPr => "调色工坊 · .soultheme · .microrig · gh 一键提 PR",
        }
    }

    #[allow(dead_code)]
    pub fn icon(self) -> IconKind {
        match self {
            Self::Flagship11 => IconKind::Galaxy,
            Self::OnlineStore => IconKind::FederationMesh,
            Self::FiveAxisWorkshop => IconKind::Layers,
            Self::PackageAndPr => IconKind::Sparkles,
        }
    }
}

/// 主题中心画廊筛选标签。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemeFilterTab {
    #[default]
    All,
    Dark,
    Light,
    Character,
}

impl ThemeFilterTab {
    pub const ALL: [Self; 4] = [Self::All, Self::Dark, Self::Light, Self::Character];

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::All => "全部主题 (16)",
            Self::Dark => "深色静谧 (11)",
            Self::Light => "浅色书房 (5)",
            Self::Character => "角色与联动 (4)",
        }
    }

    pub fn matches(self, theme: ThemeId) -> bool {
        match self {
            Self::All => true,
            Self::Dark => !theme.is_light(),
            Self::Light => theme.is_light(),
            Self::Character => matches!(
                theme,
                ThemeId::AbyssalBiolume | ThemeId::GeminiStarcat | ThemeId::P3rReload | ThemeId::IonTide
            ),
        }
    }
}

/// 主题中心内联提示反馈条。
#[derive(Debug, Clone)]
pub struct ThemeCenterFeedback {
    pub message: String,
    pub is_ok: bool,
    pub until: f32,
}

/// 远端或社区自定义主题条目（来自 `GET /api/themes`）。
#[derive(Debug, Clone)]
pub struct CommunityThemeEntry {
    pub id: String,
    pub name: String,
    pub author: String,
    pub color_scheme: String,
    pub surface_style: String,
    #[allow(dead_code)]
    pub builtin: bool,
    pub swatches: [Color32; 5],
    pub raw_manifest: Value,
}

/// 在线社区主题商店条目（解析自 Core `GET /api/themes/store` 返回的 `themes` 数组）。
#[derive(Debug, Clone)]
pub struct StoreThemeEntry {
    pub id: String,
    pub name: String,
    pub author: String,
    pub version: String,
    pub description: String,
    pub color_scheme: String,
    pub surface_style: String,
    pub installed: bool,
    pub builtin: bool,
    pub external_asset_url: Option<String>,
    pub external_asset_label: Option<String>,
    pub swatches: [Color32; 5],
    pub raw: Value,
}

/// 主题工坊可编辑草稿（从当前主题克隆新建，实时计算 WCAG 2.1 AA 对比度）。
#[derive(Debug, Clone)]
pub struct ThemeWorkshopDraft {
    pub id: String,
    pub name: String,
    pub author: String,
    pub color_scheme: String,
    pub surface_style: String,
    pub radius_px: f32,
    pub canvas_hex: String,
    pub card_hex: String,
    pub text_hex: String,
    pub text_muted_hex: String,
    pub accent_hex: String,
    pub accent_secondary_hex: String,
}

impl Default for ThemeWorkshopDraft {
    fn default() -> Self {
        Self::from_theme_palette(ThemeId::default(), &ThemeId::default().palette())
    }
}

impl ThemeWorkshopDraft {
    pub fn from_theme_palette(theme: ThemeId, pal: &ThemePalette) -> Self {
        Self {
            id: format!("{}-custom", theme.as_str()),
            name: format!("{} · 定制版", theme.short_label_zh()),
            author: "Community".to_string(),
            color_scheme: if pal.is_light {
                "light".to_string()
            } else {
                "dark".to_string()
            },
            surface_style: if pal.id == ThemeId::EndfieldIndustrial {
                "tactical-hud".to_string()
            } else if pal.use_chamfer {
                "chamfer".to_string()
            } else if pal.floating_island_chrome {
                "liquid-glass".to_string()
            } else if pal.is_light && pal.border_width < 0.8 {
                "paper".to_string()
            } else if pal.double_border_inset > 0.5 {
                "double-rim".to_string()
            } else {
                "glass".to_string()
            },
            radius_px: if pal.use_chamfer { 4.0 } else { 12.0 },
            canvas_hex: format_hex(pal.surface_0),
            card_hex: format_hex(pal.surface_1),
            text_hex: format_hex(pal.text_primary),
            text_muted_hex: format_hex(pal.text_secondary),
            accent_hex: format_hex(pal.accent_primary),
            accent_secondary_hex: format_hex(pal.accent_secondary),
        }
    }

    pub fn from_community_entry(entry: &CommunityThemeEntry) -> Self {
        let mut d = Self {
            id: entry.id.clone(),
            name: entry.name.clone(),
            author: entry.author.clone(),
            color_scheme: entry.color_scheme.clone(),
            surface_style: entry.surface_style.clone(),
            radius_px: entry
                .raw_manifest
                .pointer("/surface/radiusPx")
                .and_then(|v| v.as_f64())
                .unwrap_or(12.0) as f32,
            canvas_hex: format_hex(entry.swatches[0]),
            card_hex: format_hex(entry.swatches[1]),
            text_hex: format_hex(entry.swatches[4]),
            text_muted_hex: format_hex(entry.swatches[4]),
            accent_hex: format_hex(entry.swatches[2]),
            accent_secondary_hex: format_hex(entry.swatches[3]),
        };
        if let Some(s) = entry
            .raw_manifest
            .pointer("/tokens/text/secondary")
            .and_then(|v| v.as_str())
        {
            d.text_muted_hex = s.to_string();
        }
        d
    }

    /// 构造严格符合 `agentsoul.theme/v1` 规范的 manifest JSON。
    pub fn build_manifest_value(&self) -> Value {
        let id = self.id.trim().to_ascii_lowercase();
        let name = if self.name.trim().is_empty() {
            "Custom Theme"
        } else {
            self.name.trim()
        };
        let author = if self.author.trim().is_empty() {
            "Community"
        } else {
            self.author.trim()
        };
        let scheme = if self.color_scheme.eq_ignore_ascii_case("light") {
            "light"
        } else {
            "dark"
        };
        serde_json::json!({
            "schema": "agentsoul.theme/v1",
            "id": id,
            "name": name,
            "author": author,
            "version": "1.0.0",
            "colorScheme": scheme,
            "surface": {
                "style": self.surface_style.trim(),
                "radiusPx": self.radius_px.round() as i32,
            },
            "backdrop": {
                "mode": "ambient",
                "opacity": 0.72,
            },
            "tokens": {
                "surface": {
                    "void": self.canvas_hex.trim(),
                    "canvas": self.canvas_hex.trim(),
                    "card": self.card_hex.trim(),
                    "elevated": self.card_hex.trim(),
                },
                "text": {
                    "primary": self.text_hex.trim(),
                    "secondary": self.text_muted_hex.trim(),
                    "muted": self.text_muted_hex.trim(),
                },
                "accent": {
                    "primary": self.accent_hex.trim(),
                    "secondary": self.accent_secondary_hex.trim(),
                    "highlight": self.accent_hex.trim(),
                }
            }
        })
    }

    /// 计算核心 3 组实时 WCAG 2.1 对比度（正文/卡片、次字/卡片、强调/底色）。
    pub fn wcag_preview(&self) -> Option<(f32, f32, f32)> {
        let bg = parse_hex_color(&self.canvas_hex)?;
        let card = parse_hex_color(&self.card_hex).unwrap_or(bg);
        let text = parse_hex_color(&self.text_hex)?;
        let muted = parse_hex_color(&self.text_muted_hex)?;
        let accent = parse_hex_color(&self.accent_hex)?;
        Some((
            wcag_contrast_ratio(text, card),
            wcag_contrast_ratio(muted, card),
            wcag_contrast_ratio(accent, bg),
        ))
    }
}

#[cfg(test)]
#[test]
fn hex_color_rejects_non_ascii_without_panicking() {
    assert!(parse_hex_color("#é00").is_none());
}
fn parse_hex_color(raw: &str) -> Option<Color32> {
    let hex = raw.trim().trim_start_matches('#');
    if !hex.is_ascii() { return None; }
    if hex.len() == 6 {
        let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
        let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
        let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
        Some(Color32::from_rgb(r, g, b))
    } else if hex.len() == 3 {
        let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
        let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
        let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
        Some(Color32::from_rgb(r, g, b))
    } else {
        None
    }
}

/// 原生主题中心持久化与试穿交互状态（挂于 `AgentSoulApp`）。
#[derive(Debug, Clone)]
pub struct ThemeCenterState {
    pub active_tab: ThemeCenterTab,
    pub appearance_layer: AppearanceLayer,
    pub wallpapers: crate::app_background::Selections,
    pub filter: ThemeFilterTab,
    pub search_query: String,
    pub persisted_theme: ThemeId,
    pub persisted_overrides: ThemeOverrides,
    pub persisted_shell_mode: DesktopShellMode,
    pub draft_shell_mode: DesktopShellMode,
    pub persisted_ui_preset: String,
    pub draft_ui_preset: String,
    pub preview_ui_preset_snapshot: Option<String>,
    pub persisted_ui_preset_layout: Value,
    pub draft_ui_preset_layout: Value,
    pub preview_ui_preset_layout_snapshot: Option<Value>,
    pub preview_shell_snapshot: Option<DesktopShellMode>,
    pub low_power_lite_mode: bool,
    /// 进入试穿前记录的已持久化快照；按 `Esc` 或「取消并还原」时无痕回退至此状态。
    pub preview_snapshot: Option<(ThemeId, ThemeOverrides)>,
    pub draft_theme: ThemeId,
    pub draft_overrides: ThemeOverrides,
    /// Wave 9 P1-18: 动态主题身份锚点（支持 `ThemeKey::Builtin` 与 `ThemeKey::Custom`，防止自定义主题在预览/撤销/保存时被打回内置 `ThemeId`）。
    pub persisted_theme_key: ThemeKey,
    pub draft_theme_key: ThemeKey,
    pub preview_key_snapshot: Option<(ThemeKey, ThemeId, ThemeOverrides)>,
    /// 向后兼容字段：在 `Flagship11` 下保留支持，或在点击工坊按钮时联动。
    pub customize_expanded: bool,
    pub feedback: Option<ThemeCenterFeedback>,
    pub copy_hex_toast: Option<(String, f32)>,
    pub remote_sync_status: Option<(String, bool)>,

    // Wave 4 · Track 5 & 提案 D：社区主题库 + 主题工坊 + 打包投稿 + MicroRig 活体校验台
    pub remote_themes_loaded: bool,
    pub remote_themes: Vec<CommunityThemeEntry>,
    pub active_remote_theme_id: Option<String>,
    pub workshop_open: bool,
    pub workshop: ThemeWorkshopDraft,
    pub import_file_path: String,
    pub package_busy: bool,
    pub last_package: Option<ThemePackageResponse>,
    pub pr_busy: bool,
    pub last_pr: Option<ThemePreparePrResponse>,
    pub microrig_path: String,
    pub microrig_busy: bool,
    pub last_microrig: Option<MicroRigValidateResponse>,

    // v2.6.0 四分页升级：在线社区商店 + P3R 高清壁纸速切 + Win32 动态壁纸层挂载 + GitHub CLI PR
    pub store_loaded: bool,
    pub store_busy: bool,
    pub store_error: Option<String>,
    pub store_themes: Vec<StoreThemeEntry>,
    pub store_installing_id: Option<String>,
    pub external_asset_busy_id: Option<String>,
    pub store_search_query: String,
    pub store_source_label: Option<String>,
    pub wallpaper_mounted: bool,
    pub wallpaper_status_msg: Option<String>,
    pub gh_pr_busy: bool,
    pub last_gh_pr_url: Option<String>,
    pub last_gh_pr_msg: Option<String>,
    pub gh_pr_title: String,
    pub gh_pr_notes: String,
    /// 10 秒在线商店实时试穿倒计时截止时间戳（`elapsed` 秒）；到期自动无痕还原。
    pub store_preview_until: Option<f32>,
    /// 当前 P3R 高清双画风黄金双栏舞台选中的角色下标（`0..9`，自动与 `p3r_cast_id` 对齐）。
    pub p3r_selected_idx: usize,
    /// 当前 P3R 高清壁纸面板筛选画风（总攻击 16:9 / 负空间立绘）。
    pub p3r_style_filter: P3rWallpaperStyle,
    /// 向后兼容保留字段（旧展开态标记，已由 Flagship11 唯一黄金双栏舞台取代）。
    #[allow(dead_code)]
    pub p3r_panel_force_open: bool,
    /// 切换 P3R 高清壁纸时触发的对角线战术斜切转场截止时间戳（供本面板与外部舞台读取）。
    pub p3r_slash_wipe_until: Option<f32>,
    /// 本机硬件探测摘要（用于顶部「纯白极简低功耗模式」性能开关卡片展示）。
    pub hardware_summary_zh: String,
    /// 本机硬件是否推荐开启纯白极简低功耗模式（核显 / 轻薄本 / <= 12 GB 无独显）。
    pub hardware_recommend_lite: bool,
    /// 预计显存与内存节省提示文案。
    pub hardware_saving_zh: String,
}

impl Default for ThemeCenterState {
    fn default() -> Self {
        Self::new(ThemeId::default(), ThemeOverrides::default())
    }
}

/// 主题中心回传给 `main.rs` 的高内聚动作枚举（100% 兼容既有全部变体）。
#[derive(Debug, Clone, PartialEq)]
pub enum ThemeCenterAction {
    SetUiPreset(String),
    SetBackground(crate::app_background::Wallpaper),
    ExportUiPreset(Value),
    /// 实时热试穿：即时全局刷新主题与 5 轴覆写，不写入磁盘。
    Preview {
        theme: ThemeId,
        overrides: ThemeOverrides,
    },
    /// 商店自定义主题预览，携带在线条目的 manifest 供运行时验证和渲染。
    PreviewStore {
        theme: ThemeId,
        key: ThemeKey,
        overrides: ThemeOverrides,
        manifest: Option<Value>,
    },
    /// 确认应用并持久化至 `desktop-prefs.json`，并异步尝试同步 Core `/api/themes/active`。
    ApplyAndSave {
        theme: ThemeId,
        overrides: ThemeOverrides,
    },
    /// 取消试穿并还原至试穿前已持久化快照（`Esc` 或按钮触发）。
    RevertPreview {
        theme: ThemeId,
        overrides: ThemeOverrides,
    },
    /// 跳转至灵境 Live2D 舞台检视联动陪伴立绘。
    OpenStage,
    /// 刷新 Core `/api/themes`（拉取全部社区/自制主题）。
    RefreshRemoteThemes,
    /// 激活指定远端社区主题。
    ActivateRemoteTheme(String),
    /// 删除指定用户自定义主题（`DELETE /api/themes/:id`）。
    DeleteRemoteTheme(String),
    /// 一键打包 `.soultheme`（`POST /api/themes/package`）。
    PackageTheme(Value),
    /// 导入 `.soultheme` 或工坊 manifest JSON（`POST /api/themes/import`）。
    ImportThemePayload(Value),
    /// 生成社区 PR 投稿目录与模板（`POST /api/themes/prepare-pr`）。
    PrepareThemePr(Value),
    /// 校验 `.microrig` 活体动作容器（`POST /api/themes/validate-microrig`）。
    ValidateMicroRig(String),
    /// 打开受信任的外部 https 链接（如 GitHub PR 提交页）。
    OpenExternalUrl(String),

    // ── v2.6.0 新增动作变体 ──────────────────────────────────────────────────
    /// 拉取在线社区商店清单（`GET /api/themes/store`；`force_refresh = true` 时附加 `?fresh=1`）。
    FetchThemeStore {
        force_refresh: bool,
    },
    /// 从商店一键安装社区主题（`POST /api/themes/store/install`）。
    InstallStoreTheme {
        id: String,
        raw_manifest: Option<Value>,
    },
    /// 安全卸载用户已安装的社区主题（`POST /api/themes/store/uninstall`）。
    UninstallStoreTheme(String),
    /// 按需下载并安全解压主题外置 4K 扩展包（`POST /api/themes/store/external-asset`）。
    DownloadExternalAsset {
        theme_id: String,
        url: String,
    },
    /// 通过 GitHub CLI 一键提交主题 PR（`POST /api/github/theme-pr`）。
    SubmitThemePrViaGh {
        manifest: Value,
        title: String,
        notes: String,
    },
    /// 切换 Win32 桌面动态壁纸层挂载（`true` = 挂载至 WorkerW，`false` = 无损恢复普通窗口）。
    ToggleWallpaperMount(bool),
    /// 一键切换「纯白极简低功耗模式」（`true` = 切纯白极简 + 关闭动效 + 物理禁用/释放活体与壁纸显存；`false` = 恢复华丽主题）。
    ToggleLowPowerLiteMode(bool),
}

/// `render_theme_center` 每帧渲染输出。
#[derive(Debug, Default)]
pub struct ThemeCenterOutput {
    pub action: Option<ThemeCenterAction>,
}

/// 可选本地图形资产上下文（缺席时全部立绘与背景缩略图自动回退纯矢量绘制，无头测试零依赖）。
pub struct ThemeCenterAssets<'a> {
    pub v22_assets: &'a V22AssetLocator,
    pub tex_cache: &'a mut TextureLruCache,
    pub live2d_bank: &'a Live2DTextureBank,
    pub p3r_catalog: Option<&'a P3rWallpaperCatalog>,
    pub tide_r2_assets: &'a mut crate::tide_r2::TideR2Assets,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExportedThemeCenterConfig {
    schema: String,
    theme: ThemeId,
    overrides: ThemeOverrides,
    shell_mode: String,
    ui_preset: String,
    ui_preset_layout: Value,
}

fn normalize_ui_preset_id(raw: &str) -> String {
    let normalized = raw.trim().to_ascii_lowercase();
    // Preserve authored IDs (including astral-island) in portable theme files.
    // UiPreset::parse resolves aliases only at the rendering boundary.
    if normalized.is_empty()
        || normalized.len() > 64
        || !normalized.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
    {
        "classic".to_string()
    } else {
        normalized
    }
}

fn shell_mode_id(mode: DesktopShellMode) -> &'static str {
    match mode {
        DesktopShellMode::Classic => "classic",
        DesktopShellMode::TideArc => "tide-arc",
    }
}

fn default_ui_preset_layout(preset: &str) -> Value {
    crate::theme_runtime_v11::normalize_ui_preset(&Value::String(preset.to_string()), None)
        .map(|normalized| normalized.layout)
        .unwrap_or_else(|| serde_json::json!({
            "homeArc": false,
            "floatingTopBar": false,
            "sidebarStyle": "classic",
            "welcomeLayout": "classic"
        }))
}

pub fn build_ui_preset_theme_manifest(
    theme_id: &str,
    theme_name: &str,
    preset_id: &str,
    mode: DesktopShellMode,
    layout: &Value,
    palette: &ThemePalette,
) -> Value {
    let color = |value: Color32| format!("#{:02X}{:02X}{:02X}", value.r(), value.g(), value.b());
    let profile = match mode {
        DesktopShellMode::Classic if preset_id == "astral-island" => "astral-island",
        DesktopShellMode::Classic if preset_id == "ion-star-tide" => "ion-star-tide",
        DesktopShellMode::TideArc if preset_id == "ion-star-tide" => "ion-star-tide",
        DesktopShellMode::Classic => "classic",
        DesktopShellMode::TideArc => "tide-arc",
    };
    serde_json::json!({
        "schema": "agentsoul.theme/v1.2",
        "id": theme_id,
        "name": format!("{} UI Preset", theme_name),
        "colorScheme": if palette.is_light { "light" } else { "dark" },
        "tokens": {
            "surface": { "canvas": color(palette.surface_0), "card": color(palette.surface_1), "input": color(palette.bg_input) },
            "text": { "primary": color(palette.text_primary), "secondary": color(palette.text_secondary), "muted": color(palette.text_muted) },
            "accent": { "primary": color(palette.accent_primary), "secondary": color(palette.accent_secondary), "highlight": color(palette.accent_highlight), "warm": color(palette.accent_warm) },
            "border": { "default": color(palette.hairline), "glow": color(palette.border_glow) },
            "semantic": { "ok": color(palette.semantic_ok), "warn": color(palette.semantic_warn), "err": color(palette.semantic_err), "info": color(palette.semantic_info) }
        },
        "shellProfile": profile,
        "uiPreset": {
            "id": normalize_ui_preset_id(preset_id),
            "shellProfile": profile,
            "layout": layout
        }
    })
}

impl ThemeCenterState {
    pub fn new(theme: ThemeId, overrides: ThemeOverrides) -> Self {
        let clean = overrides.sanitized();
        let initial_p3r_idx = p3r_cast_index_from_overrides(&clean).unwrap_or(0);
        let initial_profile = crate::ui_preset::UiPreset::resolve(None, None, None, theme).profile();
        let initial_p3r_style =
            p3r_style_from_overrides(&clean).unwrap_or(P3rWallpaperStyle::AllOut);
        Self {
            active_tab: ThemeCenterTab::Flagship11,
            appearance_layer: AppearanceLayer::Theme,
            wallpapers: Default::default(),
            filter: ThemeFilterTab::All,
            search_query: String::new(),
            persisted_theme: theme,
            persisted_overrides: clean.clone(),
            persisted_shell_mode: initial_profile.host,
            draft_shell_mode: initial_profile.host,
            persisted_ui_preset: initial_profile.id.into(),
            draft_ui_preset: initial_profile.id.into(),
            preview_ui_preset_snapshot: None,
            persisted_ui_preset_layout: default_ui_preset_layout(initial_profile.id),
            draft_ui_preset_layout: default_ui_preset_layout(initial_profile.id),
            preview_ui_preset_layout_snapshot: None,
            preview_shell_snapshot: None,
            low_power_lite_mode: false,
            preview_snapshot: None,
            draft_theme: theme,
            draft_overrides: clean,
            persisted_theme_key: ThemeKey::Builtin(theme),
            draft_theme_key: ThemeKey::Builtin(theme),
            preview_key_snapshot: None,
            customize_expanded: false,
            feedback: None,
            copy_hex_toast: None,
            remote_sync_status: None,
            remote_themes_loaded: false,
            remote_themes: Vec::new(),
            active_remote_theme_id: None,
            workshop_open: false,
            workshop: ThemeWorkshopDraft::from_theme_palette(theme, &theme.palette()),
            import_file_path: String::new(),
            package_busy: false,
            last_package: None,
            pr_busy: false,
            last_pr: None,
            microrig_path: String::new(),
            microrig_busy: false,
            last_microrig: None,
            store_loaded: false,
            store_busy: false,
            store_error: None,
            store_themes: Vec::new(),
            store_installing_id: None,
            external_asset_busy_id: None,
            store_search_query: String::new(),
            store_source_label: None,
            wallpaper_mounted: false,
            wallpaper_status_msg: None,
            gh_pr_busy: false,
            last_gh_pr_url: None,
            last_gh_pr_msg: None,
            gh_pr_title: String::new(),
            gh_pr_notes: String::new(),
            store_preview_until: None,
            p3r_selected_idx: initial_p3r_idx,
            p3r_style_filter: initial_p3r_style,
            p3r_panel_force_open: false,
            p3r_slash_wipe_until: None,
            hardware_summary_zh: String::new(),
            hardware_recommend_lite: false,
            hardware_saving_zh: "预计节省 > 800 MB 显存与 60% 内存".to_string(),
        }
    }

    /// 在 P3R 九角色间循环移动选中下标（`delta = -1` 上一位，`+1` 下一位）。
    pub fn step_p3r_selected(&mut self, delta: isize) -> usize {
        let len = P3R_CAST_THEMES.len() as isize;
        let cur = self.p3r_selected_idx.min(P3R_CAST_THEMES.len() - 1) as isize;
        let next = (cur + delta).rem_euclid(len) as usize;
        self.p3r_selected_idx = next;
        next
    }

    /// 在 P3R 双画风（`16:9 总攻击风` / `2:3 负空间立绘`）间切换并返回新画风。
    pub fn toggle_p3r_style_filter(&mut self) -> P3rWallpaperStyle {
        self.p3r_style_filter = match self.p3r_style_filter {
            P3rWallpaperStyle::AllOut => P3rWallpaperStyle::Portrait,
            P3rWallpaperStyle::Portrait => P3rWallpaperStyle::AllOut,
        };
        self.p3r_style_filter
    }

    fn sync_p3r_stage_from_overrides(&mut self, sync_style: bool) {
        if let Some(idx) = p3r_cast_index_from_overrides(&self.draft_overrides) {
            self.p3r_selected_idx = idx;
        }
        if sync_style {
            if let Some(style) = p3r_style_from_overrides(&self.draft_overrides) {
                self.p3r_style_filter = style;
            }
        }
    }

    /// 解析 Core `GET /api/themes/store`（或直接 `registry.json`）返回体并更新在线商店列表。
    pub fn update_store_catalog_from_value(&mut self, val: &Value) {
        self.store_busy = false;
        self.store_loaded = true;

        if val.get("ok").and_then(|v| v.as_bool()) == Some(false) {
            let err = val
                .get("error")
                .and_then(|v| v.as_str())
                .unwrap_or("在线商店清单拉取失败")
                .to_string();
            self.store_error = Some(err);
            return;
        }

        self.store_error = None;
        let source = val
            .get("source")
            .and_then(|v| v.as_str())
            .unwrap_or("remote");
        let warning = val.get("warning").and_then(|v| v.as_str());
        self.store_source_label = Some(match (source, warning) {
            ("remote", _) => "远端实时清单 (v4main)".to_string(),
            ("cache", _) => "本地缓存 (10分钟 TTL)".to_string(),
            ("cache-fallback", Some(w)) => format!("离线缓存回退 · {w}"),
            ("local-fallback", Some(w)) => format!("内置仓库清单回退 · {w}"),
            ("cache-fallback", None) => "离线缓存回退".to_string(),
            ("local-fallback", None) => "内置仓库清单回退".to_string(),
            (other, _) => format!("来源: {other}"),
        });

        let Some(arr) = val.get("themes").and_then(|v| v.as_array()) else {
            return;
        };

        let mut parsed = Vec::with_capacity(arr.len());
        for item in arr {
            if let Some(entry) = parse_store_theme_entry(item, &self.remote_themes) {
                parsed.push(entry);
            }
        }
        self.store_themes = parsed;
    }

    /// 从 Core 主题列表更新社区画廊，并保留本地 Tide R2 桌面主题入口。
    pub fn update_remote_themes_from_values(&mut self, themes: &[Value], active_id: Option<&str>) {
        self.remote_themes_loaded = true;
        if let Some(aid) = active_id {
            if matches!(&self.draft_theme_key, ThemeKey::Custom(id) if id.eq_ignore_ascii_case("tide-r2"))
            {
                self.active_remote_theme_id = Some("tide-r2".to_string());
            } else {
                self.active_remote_theme_id = Some(aid.to_string());
            }
        }
        let mut parsed = Vec::new();
        for item in themes {
            let Some(obj) = item.as_object() else {
                continue;
            };
            let id = obj
                .get("id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if id.is_empty() {
                continue;
            }
            let builtin = obj
                .get("builtin")
                .and_then(|v| v.as_bool())
                .unwrap_or_else(|| {
                    ThemeId::ALL
                        .iter()
                        .any(|t| t.as_str().eq_ignore_ascii_case(&id))
                });
            if builtin {
                continue;
            }
            let name = obj
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or(&id)
                .to_string();
            let author = obj
                .get("author")
                .and_then(|v| v.as_str())
                .unwrap_or("Community")
                .to_string();
            let color_scheme = obj
                .get("colorScheme")
                .and_then(|v| v.as_str())
                .unwrap_or("dark")
                .to_string();
            let surface_style = item
                .pointer("/surface/style")
                .and_then(|v| v.as_str())
                .unwrap_or("glass")
                .to_string();
            let pick_col = |ptr: &str, fb: Color32| {
                item.pointer(ptr)
                    .and_then(|v| v.as_str())
                    .and_then(parse_hex_color)
                    .unwrap_or(fb)
            };
            let def_pal = ThemeId::default().palette();
            let swatches = [
                pick_col("/tokens/surface/canvas", def_pal.surface_0),
                pick_col("/tokens/surface/card", def_pal.surface_1),
                pick_col("/tokens/accent/primary", def_pal.accent_primary),
                pick_col("/tokens/accent/secondary", def_pal.accent_secondary),
                pick_col("/tokens/text/primary", def_pal.text_primary),
            ];
            parsed.push(CommunityThemeEntry {
                id,
                name,
                author,
                color_scheme,
                surface_style,
                builtin: false,
                swatches,
                raw_manifest: item.clone(),
            });
        }
        parsed.retain(|entry| !entry.id.eq_ignore_ascii_case("tide-r2"));
        {
            let tide = crate::theme::tide_r2_palette();
            parsed.push(CommunityThemeEntry {
                id: "tide-r2".to_string(),
                name: "潮汐来信 · Tide R2".to_string(),
                author: "AgentSoul 本地桌面主题".to_string(),
                color_scheme: "light".to_string(),
                surface_style: "liquid-glass".to_string(),
                builtin: true,
                swatches: [
                    tide.surface_0,
                    tide.surface_1,
                    tide.accent_primary,
                    tide.accent_secondary,
                    tide.text_primary,
                ],
                raw_manifest: serde_json::json!({
                    "id": "tide-r2",
                    "name": "潮汐来信 · Tide R2",
                    "author": "AgentSoul 本地桌面主题",
                    "colorScheme": "light",
                    "surface": { "style": "liquid-glass", "radiusPx": 16.0 },
                }),
            });
        }
        self.remote_themes = parsed;
    }

    /// 外部通道（顶栏切换 / `Ctrl+Shift+T` / 灵犀指令板）正式提交新主题时同步锚点。
    pub fn sync_external_committed(&mut self, theme: ThemeId, overrides: ThemeOverrides) {
        self.sync_external_committed_key(ThemeKey::Builtin(theme), theme, overrides);
    }

    /// Wave 9 P1-18: 统一以 `ThemeKey`（内置或任意社区自定义 ID）同步已持久化锚点。
    pub fn sync_external_committed_key(
        &mut self,
        key: ThemeKey,
        base_theme: ThemeId,
        overrides: ThemeOverrides,
    ) {
        let clean = overrides.sanitized();
        self.persisted_theme = base_theme;
        self.persisted_overrides = clean.clone();
        self.draft_theme = base_theme;
        self.draft_overrides = clean;
        self.persisted_theme_key = key.clone();
        self.draft_theme_key = key.clone();
        self.active_remote_theme_id = match key {
            ThemeKey::Custom(id) => Some(id),
            ThemeKey::Builtin(_) => None,
        };
        self.preview_snapshot = None;
        self.preview_key_snapshot = None;
        self.draft_shell_mode = self.persisted_shell_mode;
        self.draft_ui_preset = self.persisted_ui_preset.clone();
        self.draft_ui_preset_layout = self.persisted_ui_preset_layout.clone();
        self.preview_shell_snapshot = None;
        self.preview_ui_preset_snapshot = None;
        self.preview_ui_preset_layout_snapshot = None;
        self.store_preview_until = None;
        self.sync_p3r_stage_from_overrides(true);
    }

    /// 返回当前生效（草稿/预览或已提交）的动态主题身份 `ThemeKey`。
    pub fn active_theme_key(&self) -> &ThemeKey {
        &self.draft_theme_key
    }

    /// 当前是否处于未保存的实时试穿或五维微调预览态。
    pub fn is_previewing(&self) -> bool {
        self.preview_snapshot.is_some()
            || self.preview_key_snapshot.is_some()
            || self.draft_shell_mode != self.persisted_shell_mode
            || self.draft_ui_preset != self.persisted_ui_preset
            || self.draft_ui_preset_layout != self.persisted_ui_preset_layout
            || self.draft_theme_key != self.persisted_theme_key
            || self.draft_theme != self.persisted_theme
            || self.draft_overrides != self.persisted_overrides
    }

    /// 进入或更新实时试穿态（首次偏离持久化状态时自动锁定回退快照）。
    pub fn enter_preview(&mut self, next_theme: ThemeId, next_overrides: ThemeOverrides) {
        let next_key = if next_theme == self.draft_theme {
            self.draft_theme_key.clone()
        } else {
            ThemeKey::Builtin(next_theme)
        };
        self.enter_preview_key(next_key, next_theme, next_overrides);
    }

    /// Wave 9 P1-18: 支持任意 `ThemeKey`（含自定义社区主题）进入预览态，完整保留原身份回退快照。
    pub fn enter_preview_key(
        &mut self,
        next_key: ThemeKey,
        next_base_theme: ThemeId,
        next_overrides: ThemeOverrides,
    ) {
        let clean = next_overrides.sanitized();
        if self.preview_snapshot.is_none() {
            self.preview_snapshot = Some((self.persisted_theme, self.persisted_overrides.clone()));
        }
        if self.preview_key_snapshot.is_none() {
            self.preview_key_snapshot = Some((
                self.persisted_theme_key.clone(),
                self.persisted_theme,
                self.persisted_overrides.clone(),
            ));
        }
        if self.preview_shell_snapshot.is_none() {
            self.preview_shell_snapshot = Some(self.persisted_shell_mode);
        }
        self.draft_theme = next_base_theme;
        self.draft_theme_key = next_key.clone();
        self.draft_overrides = clean;
        self.active_remote_theme_id = match next_key {
            ThemeKey::Custom(id) => Some(id),
            ThemeKey::Builtin(_) => None,
        };
        self.sync_p3r_stage_from_overrides(false);
        if self.draft_theme_key == self.persisted_theme_key
            && self.draft_theme == self.persisted_theme
            && self.draft_overrides == self.persisted_overrides
        {
            self.preview_snapshot = None;
            self.preview_key_snapshot = None;
            self.preview_shell_snapshot = None;
            self.store_preview_until = None;
        }
    }

    /// Wave 9 P1-18: 原子切换并提交内置主题，确保 `draft_theme_key` / `persisted_theme_key` 与 `ThemeId` 绝不分裂。
    /// 切换目标旗舰主题时自动清除旧主题遗留的 `palette_theme_id` 混搭覆写，避免暗色主题被旧色板劫持（如潮汐白底）；
    /// 用户之后仍可在「五维深度工坊」中显式混搭任意色板。
    pub fn select_builtin_and_commit(&mut self, tid: ThemeId) -> (ThemeId, ThemeOverrides) {
        if self.draft_theme != tid || self.draft_overrides.palette_theme_id != Some(tid) {
            self.draft_overrides.palette_theme_id = None;
        }
        self.draft_theme = tid;
        self.draft_theme_key = ThemeKey::Builtin(tid);
        self.commit_current()
    }

    /// 将当前草稿正式提交为已持久化基线（保留内置兼容返回签名）。
    pub fn commit_current(&mut self) -> (ThemeId, ThemeOverrides) {
        if matches!(self.draft_theme_key, ThemeKey::Builtin(cur) if cur != self.draft_theme) {
            self.draft_theme_key = ThemeKey::Builtin(self.draft_theme);
        }
        let (_key, base_theme, overrides) = self.commit_current_key();
        (base_theme, overrides)
    }

    /// Wave 9 P1-18: 将当前草稿（含自定义 `ThemeKey::Custom`）正式提交为已持久化基线。
    pub fn commit_current_key(&mut self) -> (ThemeKey, ThemeId, ThemeOverrides) {
        if matches!(self.draft_theme_key, ThemeKey::Builtin(cur) if cur != self.draft_theme) {
            self.draft_theme_key = ThemeKey::Builtin(self.draft_theme);
        }
        self.draft_overrides = self.draft_overrides.clone().sanitized();
        self.persisted_theme = self.draft_theme;
        self.persisted_theme_key = self.draft_theme_key.clone();
        self.persisted_overrides = self.draft_overrides.clone();
        self.active_remote_theme_id = match &self.persisted_theme_key {
            ThemeKey::Custom(id) => Some(id.clone()),
            ThemeKey::Builtin(_) => None,
        };
        self.preview_snapshot = None;
        self.preview_key_snapshot = None;
        self.persisted_shell_mode = self.draft_shell_mode;
        self.persisted_ui_preset = self.draft_ui_preset.clone();
        self.persisted_ui_preset_layout = self.draft_ui_preset_layout.clone();
        self.preview_shell_snapshot = None;
        self.preview_ui_preset_snapshot = None;
        self.preview_ui_preset_layout_snapshot = None;
        self.store_preview_until = None;
        self.sync_p3r_stage_from_overrides(false);
        (
            self.persisted_theme_key.clone(),
            self.persisted_theme,
            self.persisted_overrides.clone(),
        )
    }

    /// 还原试穿前快照并返回应恢复的 `(ThemeId, ThemeOverrides)`（内置兼容签名）。
    pub fn revert_preview(&mut self) -> Option<(ThemeId, ThemeOverrides)> {
        self.revert_preview_key()
            .map(|(_key, base_theme, overrides)| (base_theme, overrides))
    }

    /// Wave 9 P1-18: 无痕还原试穿前完整动态身份 `(ThemeKey, ThemeId, ThemeOverrides)`，确保自定义主题不被打回内置枚举。
    pub fn revert_preview_key(&mut self) -> Option<(ThemeKey, ThemeId, ThemeOverrides)> {
        self.store_preview_until = None;
        if !self.is_previewing() {
            return None;
        }
        let (orig_key, orig_theme, orig_overrides) =
            if let Some(snap) = self.preview_key_snapshot.take() {
                self.preview_snapshot = None;
                snap
            } else if let Some((t, ov)) = self.preview_snapshot.take() {
                (self.persisted_theme_key.clone(), t, ov)
            } else {
                (
                    self.persisted_theme_key.clone(),
                    self.persisted_theme,
                    self.persisted_overrides.clone(),
                )
            };
        let clean = orig_overrides.sanitized();
        self.draft_shell_mode = self
            .preview_shell_snapshot
            .take()
            .unwrap_or(self.persisted_shell_mode);
        self.draft_ui_preset = self.preview_ui_preset_snapshot
            .take()
            .unwrap_or_else(|| self.persisted_ui_preset.clone());
        self.draft_ui_preset_layout = self.preview_ui_preset_layout_snapshot
            .take()
            .unwrap_or_else(|| self.persisted_ui_preset_layout.clone());
        self.persisted_theme = orig_theme;
        self.persisted_theme_key = orig_key.clone();
        self.persisted_overrides = clean.clone();
        self.draft_theme = orig_theme;
        self.draft_theme_key = orig_key.clone();
        self.draft_overrides = clean.clone();
        self.active_remote_theme_id = match &orig_key {
            ThemeKey::Custom(id) => Some(id.clone()),
            ThemeKey::Builtin(_) => None,
        };
        self.sync_p3r_stage_from_overrides(true);
        Some((orig_key, orig_theme, clean))
    }

    #[allow(dead_code)] // public legacy two-host adapter
    pub fn commit_shell_mode(&mut self, mode: DesktopShellMode) {
        self.persisted_shell_mode = mode;
        self.draft_shell_mode = mode;
        self.preview_shell_snapshot = None;
        self.commit_ui_preset(shell_mode_id(mode));
    }

    pub fn preview_shell_mode(&mut self, mode: DesktopShellMode) {
        if self.preview_shell_snapshot.is_none() {
            self.preview_shell_snapshot = Some(self.persisted_shell_mode);
        }
        self.draft_shell_mode = mode;
        self.preview_ui_preset(shell_mode_id(mode), mode);
    }

    pub fn commit_ui_preset(&mut self, preset: &str) {
        let preset = normalize_ui_preset_id(preset);
        self.persisted_ui_preset = preset.clone();
        self.draft_ui_preset = preset;
        self.persisted_ui_preset_layout = default_ui_preset_layout(&self.persisted_ui_preset);
        self.draft_ui_preset_layout = self.persisted_ui_preset_layout.clone();
        self.preview_ui_preset_snapshot = None;
        self.preview_ui_preset_layout_snapshot = None;
    }

    pub fn preview_ui_preset(&mut self, preset: &str, mode: DesktopShellMode) {
        if self.preview_ui_preset_snapshot.is_none() {
            self.preview_ui_preset_snapshot = Some(self.persisted_ui_preset.clone());
            self.preview_ui_preset_layout_snapshot = Some(self.persisted_ui_preset_layout.clone());
        }
        if self.preview_shell_snapshot.is_none() {
            self.preview_shell_snapshot = Some(self.persisted_shell_mode);
        }
        self.draft_ui_preset = normalize_ui_preset_id(preset);
        self.draft_shell_mode = mode;
        self.draft_ui_preset_layout = default_ui_preset_layout(&self.draft_ui_preset);
    }

    pub fn commit_ui_preset_with_layout(
        &mut self,
        preset: &str,
        mode: DesktopShellMode,
        layout: Value,
    ) {
        self.persisted_shell_mode = mode;
        self.draft_shell_mode = mode;
        self.preview_shell_snapshot = None;
        self.commit_ui_preset(preset);
        if let Some(normalized) = crate::theme_runtime_v11::normalize_ui_preset(
            &serde_json::json!({
                "id": self.persisted_ui_preset.clone(),
                "shellProfile": shell_mode_id(mode),
                "layout": layout
            }),
            None,
        ) {
            self.persisted_ui_preset_layout = normalized.layout.clone();
            self.draft_ui_preset_layout = normalized.layout;
        }
    }

    pub fn preview_ui_preset_with_layout(
        &mut self,
        preset: &str,
        mode: DesktopShellMode,
        layout: Value,
    ) {
        self.preview_ui_preset(preset, mode);
        if let Some(normalized) = crate::theme_runtime_v11::normalize_ui_preset(
            &serde_json::json!({
                "id": self.draft_ui_preset.clone(),
                "shellProfile": shell_mode_id(mode),
                "layout": layout
            }),
            None,
        ) {
            self.draft_ui_preset_layout = normalized.layout;
        }
    }

    pub fn set_feedback(&mut self, message: impl Into<String>, is_ok: bool, elapsed: f32) {
        self.feedback = Some(ThemeCenterFeedback {
            message: message.into(),
            is_ok,
            until: elapsed + 4.2,
        });
    }

    /// 按当前筛选标签 + 搜索关键词过滤十六旗舰主题列表。
    pub fn filtered_themes(&self) -> Vec<ThemeId> {
        let q = self.search_query.trim().to_lowercase();
        ThemeId::ALL
            .into_iter()
            .filter(|&t| {
                if !self.filter.matches(t) {
                    return false;
                }
                if q.is_empty() {
                    return true;
                }
                let blob = format!(
                    "{} {} {} {} {} {} {}",
                    t.code_num(),
                    t.display_name(),
                    t.short_label_zh(),
                    t.as_str(),
                    t.subtitle(),
                    t.avatar_id(),
                    avatar_display_name(t),
                )
                .to_lowercase();
                q.split_whitespace().all(|tok| blob.contains(tok))
            })
            .collect()
    }

    /// 导出当前主题与 5 轴覆写为标准格式化 JSON。
    pub fn export_config_json(&self) -> String {
        let pkg = ExportedThemeCenterConfig {
            schema: "agentsoul.theme-center/v1.2".to_string(),
            theme: self.draft_theme,
            overrides: self.draft_overrides.clone().sanitized(),
            shell_mode: shell_mode_id(self.draft_shell_mode).to_string(),
            ui_preset: self.draft_ui_preset.clone(),
            ui_preset_layout: self.draft_ui_preset_layout.clone(),
        };
        serde_json::to_string_pretty(&pkg).unwrap_or_else(|_| "{}".to_string())
    }

    /// 解析并导入 JSON 配置（兼容 `{ theme, overrides }`、`{ activeThemeId, overrides }` 与 kebab-case `surfaceStyle`），
    /// 合法时立刻进入实时试穿预览态，非法时返回清晰中文错误并不破坏现有状态。
    pub fn import_config_json(&mut self, raw: &str) -> Result<(ThemeId, ThemeOverrides), String> {
        let trimmed = raw.trim().trim_start_matches('\u{feff}');
        if trimmed.is_empty() {
            return Err("剪贴板内容为空，未检测到主题配置 JSON".to_string());
        }
        let val: Value =
            serde_json::from_str(trimmed).map_err(|e| format!("JSON 语法解析失败: {e}"))?;
        let obj = val.as_object().ok_or_else(|| {
            "主题配置必须是 JSON 对象（例如包含 theme 与 overrides 字段）".to_string()
        })?;

        // 校验至少包含一个可识别的主题中心键，拒绝任意无关 JSON 对象
        let has_theme_key = obj.contains_key("theme")
            || obj.contains_key("activeThemeId")
            || obj.contains_key("active_theme_id");
        let has_ui_preset = obj.contains_key("uiPreset")
            || obj.contains_key("ui_preset")
            || obj.contains_key("shellProfile")
            || obj.contains_key("shell_profile")
            || obj.contains_key("shellMode")
            || obj.contains_key("shell_mode");
        let has_overrides_key = obj.contains_key("overrides")
            || obj.contains_key("themeOverrides")
            || obj.contains_key("paletteThemeId")
            || obj.contains_key("backdropMode")
            || obj.contains_key("surfaceStyle")
            || obj.contains_key("motionMode")
            || obj.contains_key("fontScale")
            || obj.contains_key("readingDimBackdrop")
            || obj.contains_key("moodBorderBeam")
            || obj.contains_key("p3rWallpaperSlug")
            || obj.contains_key("p3rCastId");
        if !has_theme_key && !has_overrides_key && !has_ui_preset {
            return Err("未检测到 theme 或 overrides 字段，请确认已复制主题配置 JSON".to_string());
        }

        let target_theme = obj
            .get("theme")
            .or_else(|| obj.get("activeThemeId"))
            .or_else(|| obj.get("active_theme_id"))
            .and_then(|v| v.as_str())
            .map(parse_theme_id_strict)
            .transpose()?
            .unwrap_or(self.draft_theme);

        let overrides_val = obj
            .get("overrides")
            .or_else(|| obj.get("themeOverrides"))
            .cloned()
            .unwrap_or_else(|| val.clone());

        let parsed_overrides = parse_overrides_lenient(&overrides_val)?;
        if has_ui_preset {
            let shell_profile = obj
                .get("shellProfile")
                .or_else(|| obj.get("shell_profile"))
                .and_then(Value::as_str);
            let mut preset_value = obj
                .get("uiPreset")
                .or_else(|| obj.get("ui_preset"))
                .cloned()
                .unwrap_or(Value::Null);
            if let Some(layout) = obj
                .get("uiPresetLayout")
                .or_else(|| obj.get("ui_preset_layout"))
            {
                if let Some(preset_object) = preset_value.as_object_mut() {
                    preset_object.entry("layout").or_insert_with(|| layout.clone());
                } else if let Some(preset_id) = preset_value.as_str() {
                    preset_value = serde_json::json!({ "id": preset_id, "layout": layout });
                }
            }
            let normalized = crate::theme_runtime_v11::normalize_ui_preset(
                &preset_value,
                shell_profile,
            );
            let imported_layout = normalized.as_ref().map(|preset| preset.layout.clone());
            let (preset_id, mode) = if let Some(preset) = normalized {
                (
                    preset.id,
                    if preset.shell_profile == "classic" {
                        DesktopShellMode::Classic
                    } else {
                        DesktopShellMode::TideArc
                    },
                )
            } else if let Some(raw_mode) = obj
                .get("shellMode")
                .or_else(|| obj.get("shell_mode"))
                .and_then(Value::as_str)
            {
                match raw_mode.trim().to_ascii_lowercase().as_str() {
                    "classic" => ("classic".to_string(), DesktopShellMode::Classic),
                    "tide-arc" | "astral-island" | "ion-star-tide" => {
                        (raw_mode.trim().to_ascii_lowercase(), DesktopShellMode::TideArc)
                    }
                    _ => return Err("UI preset shell mode is invalid".to_string()),
                }
            } else {
                return Err("UI preset identifier is invalid".to_string());
            };
            if let Some(layout) = imported_layout {
                self.preview_ui_preset_with_layout(&preset_id, mode, layout);
            } else {
                self.preview_ui_preset(&preset_id, mode);
            }
        }
        self.enter_preview(target_theme, parsed_overrides.clone());
        Ok((target_theme, parsed_overrides))
    }
}

fn parse_store_theme_entry(
    item: &Value,
    local_remote_themes: &[CommunityThemeEntry],
) -> Option<StoreThemeEntry> {
    let obj = item.as_object()?;
    let id = obj
        .get("id")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if id.is_empty() {
        return None;
    }

    let name = obj
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or(&id)
        .to_string();
    let author = obj
        .get("author")
        .and_then(|v| v.as_str())
        .unwrap_or("Community")
        .to_string();
    let version = obj
        .get("version")
        .and_then(|v| v.as_str())
        .unwrap_or("1.0.0")
        .to_string();
    let color_scheme = obj
        .get("colorScheme")
        .or_else(|| obj.get("color_scheme"))
        .and_then(|v| v.as_str())
        .unwrap_or("dark")
        .to_string();

    let builtin = obj
        .get("builtin")
        .and_then(|v| v.as_bool())
        .unwrap_or_else(|| {
            obj.get("official")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
                || obj
                    .get("installedScope")
                    .and_then(|v| v.as_str())
                    .is_some_and(|s| s.eq_ignore_ascii_case("builtin"))
        });

    let installed = obj
        .get("installed")
        .and_then(|v| v.as_bool())
        .unwrap_or_else(|| {
            builtin
                || local_remote_themes
                    .iter()
                    .any(|e| e.id.eq_ignore_ascii_case(&id))
        });

    let matched_builtin_theme = parse_theme_id_strict(&id).ok();

    let surface_style = item
        .pointer("/surface/style")
        .or_else(|| obj.get("surfaceStyle"))
        .or_else(|| obj.get("surface_style"))
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .or_else(|| {
            obj.get("tags").and_then(|v| v.as_array()).and_then(|tags| {
                tags.iter().filter_map(|t| t.as_str()).find_map(|tag| {
                    match tag.to_ascii_lowercase().as_str() {
                        "tactical-hud" | "tacticalhud" | "tactical_hud" => {
                            Some("tactical-hud".to_string())
                        }
                        "chamfer" => Some("chamfer".to_string()),
                        "liquid-glass" => Some("liquid-glass".to_string()),
                        "paper" => Some("paper".to_string()),
                        "bookmark" => Some("bookmark".to_string()),
                        "double-rim" => Some("double-rim".to_string()),
                        "solid" => Some("solid".to_string()),
                        "glass" => Some("glass".to_string()),
                        _ => None,
                    }
                })
            })
        })
        .or_else(|| {
            matched_builtin_theme.map(|t| {
                let p = t.palette();
                if t == ThemeId::EndfieldIndustrial {
                    "tactical-hud".to_string()
                } else if p.use_chamfer {
                    "chamfer".to_string()
                } else if p.floating_island_chrome {
                    "liquid-glass".to_string()
                } else if p.double_border_inset > 0.5 {
                    "double-rim".to_string()
                } else if p.is_light && p.border_width < 0.8 {
                    "paper".to_string()
                } else if p.is_light {
                    "bookmark".to_string()
                } else {
                    "glass".to_string()
                }
            })
        })
        .unwrap_or_else(|| "glass".to_string());

    let description = obj
        .get("description")
        .or_else(|| obj.get("subtitle"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| matched_builtin_theme.map(|t| t.subtitle().to_string()))
        .unwrap_or_else(|| {
            if let Some(tags) = obj.get("tags").and_then(|v| v.as_array()) {
                let joined: Vec<&str> = tags.iter().filter_map(|t| t.as_str()).take(5).collect();
                if !joined.is_empty() {
                    return format!("标签: {}", joined.join(" / "));
                }
            }
            "社区共享 agentsoul.theme/v1 主题包".to_string()
        });

    let mut external_asset_url = obj
        .get("externalAssetUrl")
        .or_else(|| obj.get("external_asset_url"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let mut external_asset_label = obj
        .get("externalAssetLabel")
        .or_else(|| obj.get("external_asset_label"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    // 兼容 theme-store-http.mjs 返回的 externalAssets 摘要映射
    if let Some(ext_map) = obj.get("externalAssets").and_then(|v| v.as_object()) {
        for (asset_key, spec) in ext_map {
            let Some(spec_obj) = spec.as_object() else {
                continue;
            };
            if external_asset_url.is_none() {
                if let Some(u) = spec_obj
                    .get("url")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    external_asset_url = Some(u.to_string());
                } else if spec_obj
                    .get("hasUrl")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false)
                {
                    external_asset_url = Some(format!("asset://{asset_key}"));
                }
            }
            if external_asset_label.is_none() {
                let fname = spec_obj
                    .get("filename")
                    .and_then(|v| v.as_str())
                    .unwrap_or(asset_key.as_str());
                let size_part = spec_obj
                    .get("sizeBytes")
                    .and_then(|v| v.as_u64())
                    .map(|b| format!(" ({:.1} MB)", b as f64 / (1024.0 * 1024.0)))
                    .unwrap_or_default();
                let desc = spec_obj
                    .get("description")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let composed = match desc {
                    Some(d) => format!("{fname}{size_part} · {d}"),
                    None => format!("{fname}{size_part}"),
                };
                external_asset_label = Some(composed);
            }
            if external_asset_url.is_some() && external_asset_label.is_some() {
                break;
            }
        }
    }

    let swatches = extract_store_swatches(item, &color_scheme, matched_builtin_theme);

    Some(StoreThemeEntry {
        id,
        name,
        author,
        version,
        description,
        color_scheme,
        surface_style,
        installed,
        builtin,
        external_asset_url,
        external_asset_label,
        swatches,
        raw: item.clone(),
    })
}

fn extract_store_swatches(
    item: &Value,
    color_scheme: &str,
    matched_builtin: Option<ThemeId>,
) -> [Color32; 5] {
    let fallback_pal = matched_builtin.map(ThemeId::palette).unwrap_or_else(|| {
        if color_scheme.eq_ignore_ascii_case("light") {
            ThemeId::NeoCeladonEditorial.palette()
        } else {
            ThemeId::AbyssalBiolume.palette()
        }
    });
    let defaults = [
        fallback_pal.surface_0,
        fallback_pal.surface_1,
        fallback_pal.accent_primary,
        fallback_pal.accent_secondary,
        fallback_pal.text_primary,
    ];

    // 优先读取显式 swatches Hex 数组
    if let Some(arr) = item.get("swatches").and_then(|v| v.as_array()) {
        if arr.len() >= 5 {
            let mut out = defaults;
            let mut ok_count = 0usize;
            for i in 0..5 {
                if let Some(c) = arr[i].as_str().and_then(parse_hex_color) {
                    out[i] = c;
                    ok_count += 1;
                }
            }
            if ok_count >= 3 {
                return out;
            }
        }
    }

    let pick = |ptr: &str, fb: Color32| {
        item.pointer(ptr)
            .and_then(|v| v.as_str())
            .and_then(parse_hex_color)
            .unwrap_or(fb)
    };
    [
        pick("/tokens/surface/canvas", defaults[0]),
        pick("/tokens/surface/card", defaults[1]),
        pick("/tokens/accent/primary", defaults[2]),
        pick("/tokens/accent/secondary", defaults[3]),
        pick("/tokens/text/primary", defaults[4]),
    ]
}

fn parse_theme_id_strict(raw: &str) -> Result<ThemeId, String> {
    if let Ok(t) = serde_json::from_value::<ThemeId>(Value::String(raw.trim().to_string())) {
        return Ok(t);
    }
    let s = raw.trim().to_ascii_lowercase();
    if s.is_empty() {
        return Err("theme 字段不能为空".to_string());
    }
    if matches!(s.as_str(), "agentsoul-ion" | "ion-star-tide" | "iontide" | "ion" | "星潮" | "月蝶星潮" | "17" | "17 星潮" | "ion · 月蝶星潮") {
        return Ok(ThemeId::IonTide);
    }
    let known = [
        "abyssal",
        "biolume",
        "whale",
        "deepseek",
        "prism",
        "obsidian",
        "kinetic",
        "monolith",
        "spatial",
        "astral",
        "liquid",
        "yanqing",
        "moonlight",
        "celadon",
        "editorial",
        "light",
        "sunlit",
        "conservatory",
        "astrolabe",
        "lattice",
        "dusk",
        "golden",
        "starcat",
        "gemini",
        "p3r",
        "reload",
        "persona",
        "horizon",
        "porcelain",
        "void",
        "blackhole",
        "鲸",
        "棱镜",
        "星穹",
        "天青",
        "宣纸",
        "温室",
        "星象",
        "暖暮",
        "猫娘",
        "午夜",
        "视界",
        "瓷白",
        "黑洞",
        "潮汐来信",
        "海岸邮局",
        "tide-letter-r2",
        "endfield",
        "endfield-industrial",
        "终末纪元",
        "终末地",
        "weave-linen",
        "weave-day",
        "warm-linen",
        "暖亚麻",
        "昼织",
        "weave-indigo",
        "weave-night",
        "deep-indigo",
        "深海靛",
        "夜织",
    ];
    if known.iter().any(|k| s.contains(k)) {
        if s.contains("weave-linen")
            || s.contains("weave-day")
            || s.contains("warm-linen")
            || s.contains("暖亚麻")
            || s.contains("昼织")
        {
            Ok(ThemeId::WeaveLinenDay)
        } else if s.contains("weave-indigo")
            || s.contains("weave-night")
            || s.contains("deep-indigo")
            || s.contains("深海靛")
            || s.contains("夜织")
        {
            Ok(ThemeId::WeaveIndigoNight)
        } else if s.contains("endfield") || s.contains("终末纪元") || s.contains("终末地") {
            Ok(ThemeId::EndfieldIndustrial)
        } else if s.contains("horizon")
            && (s.contains("void") || s.contains("黑洞") || s.contains("事件"))
        {
            Ok(ThemeId::HorizonVoid)
        } else if s.contains("void") || s.contains("黑洞") {
            Ok(ThemeId::HorizonVoid)
        } else if s.contains("潮汐来信") || s.contains("海岸邮局") || s.contains("tide-letter-r2")
        {
            Ok(ThemeId::TideLetterR2)
        } else if s.contains("persona") || s.contains("午夜") {
            Ok(ThemeId::P3rReload)
        } else if s.contains("视界") || s.contains("瓷白") {
            Ok(ThemeId::HorizonPorcelain)
        } else {
            Ok(ThemeId::from_str_id(raw))
        }
    } else {
        Err(format!("无法识别的主题标识: {raw}"))
    }
}

fn parse_overrides_lenient(val: &Value) -> Result<ThemeOverrides, String> {
    let mut obj = match val.as_object() {
        Some(m) => m.clone(),
        None => return Ok(ThemeOverrides::default()),
    };
    // 兼容 7310 后端 kebab-case 表面工艺写法 ("liquid-glass" / "double-rim")
    if let Some(ss) = obj.get("surfaceStyle").and_then(|v| v.as_str()) {
        let normalized = match ss.trim().to_ascii_lowercase().as_str() {
            "glass" => Some("glass"),
            "liquid-glass" | "liquidglass" | "liquid_glass" => Some("liquidGlass"),
            "paper" => Some("paper"),
            "chamfer" => Some("chamfer"),
            "bookmark" => Some("bookmark"),
            "double-rim" | "doublerim" | "double_rim" => Some("doubleRim"),
            "solid" => Some("solid"),
            "tactical-hud" | "tacticalhud" | "tactical_hud" => Some("tacticalHud"),
            "" => None,
            other => return Err(format!("不支持的 surfaceStyle 值: {other}")),
        };
        match normalized {
            Some(norm) => {
                obj.insert("surfaceStyle".to_string(), Value::String(norm.to_string()));
            }
            None => {
                obj.insert("surfaceStyle".to_string(), Value::Null);
            }
        }
    }
    let parsed: ThemeOverrides = serde_json::from_value(Value::Object(obj))
        .map_err(|e| format!("五维覆写参数格式非法: {e}"))?;
    Ok(parsed.sanitized())
}

fn parse_surface_style_override_str(raw: &str) -> Option<SurfaceStyleOverride> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "glass" => Some(SurfaceStyleOverride::Glass),
        "liquid-glass" | "liquidglass" | "liquid_glass" => Some(SurfaceStyleOverride::LiquidGlass),
        "paper" => Some(SurfaceStyleOverride::Paper),
        "chamfer" => Some(SurfaceStyleOverride::Chamfer),
        "bookmark" => Some(SurfaceStyleOverride::Bookmark),
        "double-rim" | "doublerim" | "double_rim" => Some(SurfaceStyleOverride::DoubleRim),
        "solid" => Some(SurfaceStyleOverride::Solid),
        "tactical-hud" | "tacticalhud" | "tactical_hud" => {
            Some(SurfaceStyleOverride::TacticalHud)
        }
        _ => None,
    }
}

fn format_hex(c: Color32) -> String {
    let [r, g, b, _] = c.to_srgba_unmultiplied();
    format!("#{r:02X}{g:02X}{b:02X}")
}

fn theme_icon(theme: ThemeId) -> IconKind {
    match theme {
        ThemeId::AbyssalBiolume => IconKind::Whale,
        ThemeId::ObsidianPrism => IconKind::Layers,
        ThemeId::SpatialAstralStudy => IconKind::MoonGlass,
        ThemeId::NeoCeladonEditorial => IconKind::CeladonLeaf,
        ThemeId::SunlitConservatory => IconKind::VitalPulse,
        ThemeId::AstrolabeLattice => IconKind::Galaxy,
        ThemeId::GoldenDuskStudy => IconKind::VoiceWave,
        ThemeId::GeminiStarcat => IconKind::Sparkles,
        ThemeId::P3rReload => IconKind::Sparkles,
        ThemeId::HorizonPorcelain => IconKind::MoonGlass,
        ThemeId::HorizonVoid => IconKind::Galaxy,
        ThemeId::TideLetterR2 => IconKind::SearchEcho,
        ThemeId::EndfieldIndustrial => IconKind::Layers,
        ThemeId::IonTide => IconKind::MoonGlass,
        ThemeId::WeaveLinenDay => IconKind::CeladonLeaf,
        ThemeId::WeaveIndigoNight => IconKind::MoonGlass,
    }
}

fn avatar_display_name(theme: ThemeId) -> &'static str {
    match theme.avatar_id() {
        "deepseek-whale" => "大肥鱼 · DeepSeek Whale",
        "gemini-starcat" => "星语猫娘 · Gemini Starcat",
        _ => "灵境星伴 · Astral Companion",
    }
}

fn widget_style_label(style: StageWidgetStyle) -> &'static str {
    match style {
        StageWidgetStyle::AbyssalSonarGauge => "声呐波形与 80K 三水位标尺",
        StageWidgetStyle::PrismHexTopology => "六边形棱镜核芯与 45度 折线拓扑",
        StageWidgetStyle::SpatialAstralHalo => "液态星环微光与悬浮灵动岛",
        StageWidgetStyle::CeladonCinnabarSeal => "0.5px 乌丝栏与朱砂篆印章框",
        StageWidgetStyle::SunlitSwallowtailBookmark => "右上燕尾彩色书签索引",
        StageWidgetStyle::AstrolabeBrassArcs => "黄铜浑天星象细弧与星座连线",
        StageWidgetStyle::GoldenDuskSpectrum => "落日暖金音频微频谱柱阵",
        StageWidgetStyle::StarcatConstellation => "异色瞳双星轨与四芒星极光弧",
        StageWidgetStyle::P3rTacticalSlash => "冰电青与绯红 45度 战术斜切仪轨",
        StageWidgetStyle::HorizonEventHorizon => "黑洞引力透镜光子环与戴森轨道细弧",
        StageWidgetStyle::EndfieldTelemetry => "静态工业遥测电平条与斜纹微角饰",
    }
}

fn surface_craft_label(
    pal: &ThemePalette,
    override_style: Option<SurfaceStyleOverride>,
) -> &'static str {
    if let Some(st) = override_style {
        return surface_override_label(st);
    }
    if pal.id == ThemeId::EndfieldIndustrial {
        "非对称切角 · 战术终端"
    } else if pal.use_chamfer && pal.double_border_inset > 0.5 {
        "6px 菱形切角 · 双细线框"
    } else if pal.use_chamfer {
        "45度 战术斜切仪轨"
    } else if pal.floating_island_chrome {
        "20px 液态折射玻璃"
    } else if pal.double_border_inset > 0.5 {
        "极光双细线玻璃"
    } else if pal.is_light && pal.border_width < 0.8 {
        "暖宣纸 0.65px 乌丝栏"
    } else if pal.is_light {
        "奶油活页纸 · 燕尾书签"
    } else {
        "Dual-Kawase 磨砂玻璃"
    }
}

fn surface_override_label(st: SurfaceStyleOverride) -> &'static str {
    match st {
        SurfaceStyleOverride::Glass => "磨砂玻璃",
        SurfaceStyleOverride::LiquidGlass => "液态折射",
        SurfaceStyleOverride::Paper => "宣纸乌丝",
        SurfaceStyleOverride::Chamfer => "战术斜切",
        SurfaceStyleOverride::Bookmark => "手账书签",
        SurfaceStyleOverride::DoubleRim => "极光双线",
        SurfaceStyleOverride::Solid => "纯色素面",
        SurfaceStyleOverride::TacticalHud => "战术终端",
    }
}

fn backdrop_mode_label(mode: BackdropMode) -> &'static str {
    match mode {
        BackdropMode::Image => "原画壁纸",
        BackdropMode::Ambient => "氛围星云",
        BackdropMode::Minimal => "极简渐变",
        BackdropMode::None => "纯净无图",
    }
}

fn motion_mode_label(mode: MotionMode) -> &'static str {
    match mode {
        MotionMode::Full => "全动效",
        MotionMode::Reduced => "减弱动效",
        MotionMode::Off => "关闭动效",
    }
}

fn count_active_overrides(ov: &ThemeOverrides) -> usize {
    let mut n = 0usize;
    if ov.palette_theme_id.is_some() {
        n += 1;
    }
    if ov.surface_style.is_some() || ov.glass_blur_px.is_some() {
        n += 1;
    }
    if ov.backdrop_mode != BackdropMode::Image || (ov.backdrop_opacity - 1.0).abs() > 1e-3 {
        n += 1;
    }
    if ov.motion_mode != MotionMode::Full {
        n += 1;
    }
    if (ov.font_scale - 1.0).abs() > 1e-3 || !ov.sync_avatar_on_theme_change {
        n += 1;
    }
    if !ov.reading_dim_backdrop
        || !ov.mood_border_beam
        || ov.p3r_wallpaper_slug.is_some()
        || ov.p3r_cast_id.is_some()
    {
        n += 1;
    }
    n
}

fn wcag_badge_info(ratio: f32, tp: &ThemePalette) -> (String, Color32) {
    if ratio >= 7.0 {
        (format!("WCAG AAA · {ratio:.1}:1"), tp.semantic_ok)
    } else if ratio >= 4.5 {
        (format!("WCAG AA · {ratio:.1}:1"), tp.semantic_info)
    } else {
        (format!("WCAG LOW · {ratio:.1}:1"), tp.semantic_warn)
    }
}

fn resolve_backdrop_thumb(
    ctx: &egui::Context,
    assets: &mut Option<ThemeCenterAssets<'_>>,
    theme: ThemeId,
) -> Option<(TextureId, [usize; 2])> {
    let a = assets.as_mut()?;
    if theme == ThemeId::TideLetterR2 {
        return a.tide_r2_assets.ensure_preview(ctx);
    }
    if let Some(h) = a.live2d_bank.backdrop_for_theme(theme) {
        return Some((h.id(), h.size()));
    }
    a.tex_cache.load_theme_backdrop(ctx, a.v22_assets, theme)
}

fn resolve_mascot_thumb(
    ctx: &egui::Context,
    assets: &mut Option<ThemeCenterAssets<'_>>,
    theme: ThemeId,
) -> Option<(TextureId, [usize; 2])> {
    let a = assets.as_mut()?;
    if let Some((id, sz, _)) = a
        .tex_cache
        .load_theme_stage_mascot(ctx, a.v22_assets, theme)
    {
        return Some((id, sz));
    }
    None
}

/// 绘制统一 SDF 主题容器卡（完整响应七大表面材质工艺与工艺微饰）。
fn themed_sdf_section(
    ui: &mut Ui,
    tp: &ThemePalette,
    accent: Color32,
    pad: i8,
    add_contents: impl FnOnce(&mut Ui),
) {
    let slot = ui.painter().add(Shape::Noop);
    let inner = Frame::NONE
        .inner_margin(Margin::same(pad))
        .show(ui, add_contents);
    let rect = inner.response.rect;
    let fill = palette::mix_color(
        tp.bg_glass_strong,
        accent,
        if tp.is_light { 0.03 } else { 0.045 },
        if tp.is_light { 246 } else { 226 },
    );
    let hover_pos = ui
        .ctx()
        .input(|i| i.pointer.hover_pos())
        .filter(|&m| rect.expand(52.0).contains(m));
    let ov = crate::theme::active_theme_overrides();
    let eff_surface = crate::theme::effective_surface_style(tp, &ov);
    let st = SdfSurfaceStyle::from_theme_with_overrides(
        tp,
        &ov,
        None,
        Some(fill),
        Some(accent),
        None,
        true,
        hover_pos,
    );
    soul_gfx::paint_sdf_surface_into_slot(ui.painter(), slot, rect, &st);
    let elapsed = ui.ctx().input(|i| i.time as f32);
    crate::soul_gfx::stage_widgets::paint_surface_style_craft_overlay(
        ui.painter(),
        rect,
        tp,
        eff_surface,
        elapsed,
    );
}

/// 渲染原生旗舰四分页主题中心主面板顶部的 JOUSKA 三大 UI 预设展示卡与快捷操作条。
fn render_shell_architecture_card(
    ui: &mut Ui,
    state: &ThemeCenterState,
) -> Option<ThemeCenterAction> {
    let current_theme = state.draft_theme;
    let tp = active_palette();
    let current_mode = active_desktop_shell_mode();
    let mut action = None;

    let preset_cards = [
        crate::tide_r2::UiPresetShowcaseCard {
            code: "01",
            en_label: "ORIGINAL / CORE",
            zh_title: "经典工作台",
            subtitle: "传统多标签与全功能底栏，熟悉稳定、低学习成本",
            active: state.draft_ui_preset == "classic",
        },
        crate::tide_r2::UiPresetShowcaseCard {
            code: "02",
            en_label: "TIDAL LETTERS / ARC",
            zh_title: "潮汐来信 · Tide R2",
            subtitle: "蓝图侧栏、阅读留白与分栏导航",
            active: state.draft_ui_preset == "tide-arc",
        },
        crate::tide_r2::UiPresetShowcaseCard {
            code: "03",
            en_label: "ION // STAR-TIDE",
            zh_title: "ION · 星潮光学协议",
            subtitle: "五层纵向导航、切角控件与实时光学参数台",
            active: state.draft_ui_preset == "ion-star-tide"
                || state.draft_ui_preset == "astral-island",
        },
    ];
    if let Some(clicked_idx) = crate::tide_r2::render_ui_preset_showcase_cards(ui, &preset_cards) {
        let preset_id = match clicked_idx {
            0 => "classic",
            1 => "tide-arc",
            _ => "ion-star-tide",
        };
        action = Some(ThemeCenterAction::SetUiPreset(preset_id.to_string()));
    }

    if state.draft_ui_preset == "ion-star-tide"
        || state.draft_ui_preset == "astral-island"
    {
        ui.add_space(6.0);
        let _ = crate::ion::render_ion_optics_control_panel(ui, &tp, false);
    }

    ui.add_space(6.0);
    Frame::NONE
        .fill(palette::with_alpha(tp.surface_1, 224))
        .stroke(Stroke::new(1.0_f32, tp.hairline))
        .corner_radius(CornerRadius::same(2))
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new("界面预设 · F8 在经典和上次使用的潮汐或 ION 间切换，主题保持不变")
                        .size(12.0)
                        .color(tp.text_secondary),
                );
                ui.add_space(10.0);
                if action_pill_button(
                    ui,
                    Some(IconKind::InkLedger),
                    "导出当前 UI 预设",
                    tp.accent_secondary,
                    false,
                    0.0,
                )
                .on_hover_text("复制 JSON 并生成包含当前配色与布局参数的 .soultheme 包")
                .clicked()
                {
                    let manifest = build_ui_preset_theme_manifest(
                        state.draft_theme_key.as_str(),
                        current_theme.display_name(),
                        &state.draft_ui_preset,
                        current_mode,
                        &state.draft_ui_preset_layout,
                        &tp,
                    );
                    action = Some(ThemeCenterAction::ExportUiPreset(manifest));
                }
            });
        });
    ui.add_space(6.0);
    action
}

pub fn render_theme_center(
    ui: &mut Ui,
    state: &mut ThemeCenterState,
    mut assets: Option<ThemeCenterAssets<'_>>,
    elapsed: f32,
) -> ThemeCenterOutput {
    let mut out = ThemeCenterOutput::default();
    let tp = active_palette();
    let cur_theme = state.draft_theme;
    let eff_pal = effective_palette_for(cur_theme, &state.draft_overrides);

    // 0a. 商店 10 秒实时试穿自动到期检测与无痕还原
    if let Some(until) = state.store_preview_until {
        if elapsed >= until {
            state.store_preview_until = None;
            if let Some((orig_theme, orig_ov)) = state.revert_preview() {
                state.set_feedback(
                    "商店 10 秒实时试穿已结束，已自动还原为原主题",
                    true,
                    elapsed,
                );
                out.action = Some(ThemeCenterAction::RevertPreview {
                    theme: orig_theme,
                    overrides: orig_ov,
                });
            }
        } else {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(120));
        }
    }

    // 0b. 键盘 Esc 自动取消试穿并还原快照（仅当无输入框持有焦点时触发）
    if state.is_previewing()
        && !ui.ctx().wants_keyboard_input()
        && ui
            .ctx()
            .input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
    {
        if let Some((orig_theme, orig_ov)) = state.revert_preview() {
            out.action = Some(ThemeCenterAction::RevertPreview {
                theme: orig_theme,
                overrides: orig_ov,
            });
        }
    }

    // Keep unrelated panels out of the frame. Hidden theme controls must
    // never receive input while changing layouts or wallpaper.
    layers::navigation(ui,state);
    if state.appearance_layer != AppearanceLayer::Theme && state.is_previewing() {
        state.store_preview_until=None;
        if let Some((theme,overrides))=state.revert_preview(){
            out.action=Some(ThemeCenterAction::RevertPreview{theme,overrides});
        }
    }
    if out.action.is_some(){return out;}
    match state.appearance_layer {
        AppearanceLayer::Preset=>{
            out.action=render_shell_architecture_card(ui,state);
            return out;
        }
        AppearanceLayer::Wallpaper=>{
            out.action=layers::gallery(ui,state,&mut assets);
            return out;
        }
        AppearanceLayer::Theme=>{}
    }
    let p3r_open=ui.ctx().data(|d|d.get_temp::<bool>(egui::Id::new("theme_center_p3r_expanded"))
        .unwrap_or(cur_theme == ThemeId::P3rReload));
    // Tab always moves focus. Only an open stage may handle its shortcuts.
    let mut p3r_consumed_nav_key = false;
    if p3r_open && state.active_tab == ThemeCenterTab::Flagship11 && !ui.ctx().wants_keyboard_input() {
        let mut kb_up = false;
        let mut kb_down = false;
        let mut kb_tab = false;
        let mut kb_enter = false;
        ui.ctx().input_mut(|i| {
            if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                kb_up = true;
            } else if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                kb_down = true;
            } else if i.consume_key(Modifiers::NONE, Key::ArrowRight)
                || i.consume_key(Modifiers::NONE, Key::ArrowLeft) {
                kb_tab = true;
            } else if i.consume_key(Modifiers::NONE, Key::Enter) {
                kb_enter = true;
            }
        });
        let catalog_ref = assets.as_ref().and_then(|a| a.p3r_catalog);
        if kb_up {
            p3r_consumed_nav_key = true;
            let next_idx = state.step_p3r_selected(-1);
            trigger_p3r_stage_preview(
                state,
                catalog_ref,
                next_idx,
                state.p3r_style_filter,
                elapsed,
                &mut out,
            );
        } else if kb_down {
            p3r_consumed_nav_key = true;
            let next_idx = state.step_p3r_selected(1);
            trigger_p3r_stage_preview(
                state,
                catalog_ref,
                next_idx,
                state.p3r_style_filter,
                elapsed,
                &mut out,
            );
        } else if kb_tab {
            p3r_consumed_nav_key = true;
            let next_style = state.toggle_p3r_style_filter();
            trigger_p3r_stage_preview(
                state,
                catalog_ref,
                state.p3r_selected_idx,
                next_style,
                elapsed,
                &mut out,
            );
        } else if kb_enter {
            p3r_consumed_nav_key = true;
            trigger_p3r_stage_apply(
                state,
                catalog_ref,
                state.p3r_selected_idx,
                state.p3r_style_filter,
                elapsed,
                &mut out,
            );
        }
    }

    // 1. 顶部清晰 4 分页导航栏
    render_top_four_tab_nav(ui, state, &tp, &eff_pal, elapsed, &mut out);
    ui.add_space(4.0);

    // 2. 顶部反馈提示条（复制色值 / JSON 导入导出 / 商店与工坊回执）
    let active_toast: Option<(String, bool)> =
        if let Some((ref hex_msg, until)) = state.copy_hex_toast {
            if elapsed < until {
                Some((hex_msg.clone(), true))
            } else {
                None
            }
        } else if let Some(ref fb) = state.feedback {
            if elapsed < fb.until {
                Some((fb.message.clone(), fb.is_ok))
            } else {
                None
            }
        } else {
            None
        };

    if let Some((msg, is_ok)) = active_toast {
        crate::ui_kit::render_floating_toast_layer(ui.ctx(), &msg, is_ok);
    }

    // 3. 分页主内容区路由
    match state.active_tab {
        ThemeCenterTab::Flagship11 => {
            let hero_open = ui.ctx().data(|d| {
                d.get_temp::<bool>(egui::Id::new("theme_center_summary_expanded"))
                    .unwrap_or(false)
            });
            render_compact_theme_summary(ui, state, &eff_pal, elapsed, hero_open);
            if hero_open {
                render_hero_specimen_card(ui, state, &tp, &eff_pal, &mut assets, elapsed, &mut out);
                ui.add_space(6.0);
            }

            // 向后兼容：若测试或旧入口显式打开 customize_expanded / workshop_open，仍支持在当前页渲染
            if state.customize_expanded {
                render_five_axis_drawer(ui, state, &tp, elapsed, &mut out);
                ui.add_space(12.0);
            }
            if state.workshop_open {
                render_theme_workshop_drawer(ui, state, &tp, &eff_pal, elapsed, &mut out);
                ui.add_space(12.0);
            }

            // 唯一的 P3R 高清双画风壁纸速切 · 主机级黄金双栏舞台（置于旗舰页核心焦点位，杜绝重复铺排）
            let p3r_expanded = ui.ctx().data(|d| {
                d.get_temp::<bool>(egui::Id::new("theme_center_p3r_expanded"))
                    .unwrap_or(cur_theme == ThemeId::P3rReload)
            });
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("P3R 黄金双栏舞台")
                        .size(12.5)
                        .color(tp.text_secondary),
                );
                if crate::ui_kit::interactive_chip(
                    ui,
                    &tp,
                    if p3r_expanded {
                        "收起舞台"
                    } else {
                        "展开舞台"
                    },
                    p3r_expanded,
                    eff_pal.accent_primary,
                )
                .clicked()
                {
                    ui.ctx().data_mut(|d| {
                        d.insert_temp(egui::Id::new("theme_center_p3r_expanded"), !p3r_expanded)
                    });
                }
            });
            if p3r_expanded {
                render_p3r_gold_stage_section(ui, state, &tp, &mut assets, elapsed, &mut out);
                ui.add_space(6.0);
            }
            ui.horizontal_wrapped(|ui| {
                if interactive_chip(ui, &tp, "恢复默认 · 月蝶星潮", false, tp.accent_primary)
                    .on_hover_text("切回 ION，保留字号、阅读降暗、动效和布局偏好")
                    .clicked()
                {
                    state.filter = ThemeFilterTab::All;
                    state.search_query.clear();
                    let (theme, overrides) = state.select_builtin_and_commit(ThemeId::default());
                    out.action = Some(ThemeCenterAction::ApplyAndSave { theme, overrides });
                }
                ui.label(RichText::new("17  ION · 月蝶星潮").color(tp.text_secondary));
            });
            render_filter_and_search_bar(ui, state, &tp, elapsed);
            ui.add_space(6.0);

            render_flagship_gallery_grid(ui, state, &tp, &mut assets, elapsed, &mut out);
        }
        ThemeCenterTab::OnlineStore => {
            render_online_store_tab(ui, state, &tp, &eff_pal, elapsed, &mut out);
        }
        ThemeCenterTab::FiveAxisWorkshop => {
            render_five_axis_workshop_tab(ui, state, &tp, &eff_pal, elapsed, &mut out);
        }
        ThemeCenterTab::PackageAndPr => {
            render_package_and_pr_tab(ui, state, &tp, &eff_pal, elapsed, &mut out);
        }
    }

    // 4. P3R 高清壁纸切换对角线斜切扫屏特效叠加层（280ms 瞬时动效，遵循 MotionMode）
    // 斜切转场仅在舞台画布内单层绘制；此处只维护计时与重绘节奏，避免双层叠加。
    if let Some(wipe_until) = state.p3r_slash_wipe_until {
        let remaining = wipe_until - elapsed;
        if remaining <= 0.0 {
            state.p3r_slash_wipe_until = None;
        } else if crate::theme::active_motion_mode() != MotionMode::Off {
            ui.ctx().request_repaint();
        }
    }

    // 5. 底部实时试穿控制坞（跨 4 分页常驻，DrawerSlide 浮起/收回动画，严格响应 MotionMode）
    let dock_t = crate::ui_motion::animate_bool(
        ui.ctx(),
        egui::Id::new("theme_center_live_preview_dock_t"),
        state.is_previewing(),
        0.20,
    );
    if dock_t > 0.01 {
        let slide_y = if crate::theme::active_motion_mode() == crate::theme::MotionMode::Full {
            (1.0 - dock_t) * 28.0
        } else {
            0.0
        };
        ui.add_space(12.0 + slide_y);
        ui.scope(|ui| {
            ui.multiply_opacity(dock_t);
            render_live_preview_dock(ui, state, &tp, elapsed, &mut out);
        });
    }

    // 防止 egui 内置 Tab/Arrow 焦点遍历在 P3R 快捷键被消费后顺手把焦点挂给按钮，保证连续按键（↑↓ -> Tab -> Enter）永不断链
    if p3r_consumed_nav_key {
        ui.ctx().memory_mut(|m| {
            if let Some(fid) = m.focused() {
                m.surrender_focus(fid);
            }
        });
    }

    out
}

fn render_compact_theme_summary(
    ui: &mut Ui,
    state: &mut ThemeCenterState,
    theme: &ThemePalette,
    elapsed: f32,
    expanded: bool,
) {
    let tp = active_palette();
    Frame::NONE
        .fill(palette::with_alpha(
            tp.surface_1,
            if tp.is_light { 238 } else { 218 },
        ))
        .stroke(Stroke::new(0.75_f32, palette::with_alpha(tp.hairline, 120)))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(10, 5))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(bold_text(theme.id.short_label_zh(), 13.0, tp.text_primary));
                ui.add_space(6.0);
                for color in [
                    theme.accent_primary,
                    theme.accent_secondary,
                    theme.accent_highlight,
                    theme.accent_warm,
                    theme.bg_card,
                    theme.text_primary,
                ] {
                    let (rect, response) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::click());
                    ui.painter().rect_filled(rect, CornerRadius::same(4), color);
                    ui.painter().rect_stroke(
                        rect,
                        CornerRadius::same(4),
                        Stroke::new(0.75_f32, palette::with_alpha(tp.hairline, 150)),
                        StrokeKind::Inside,
                    );
                    let [r, g, b, _] = color.to_array();
                    let hex = format!("#{r:02X}{g:02X}{b:02X}");
                    if response.on_hover_text(format!("复制 {hex}")).clicked() {
                        ui.ctx().copy_text(hex.clone());
                        state.copy_hex_toast = Some((format!("已复制 {hex}"), elapsed + 1.8));
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if crate::ui_kit::interactive_chip(
                        ui,
                        &tp,
                        if expanded {
                            "收起主题详情"
                        } else {
                            "展开主题详情"
                        },
                        expanded,
                        theme.accent_primary,
                    )
                    .clicked()
                    {
                        ui.ctx().data_mut(|d| {
                            d.insert_temp(egui::Id::new("theme_center_summary_expanded"), !expanded)
                        });
                    }
                });
            });
        });
}

/// 顶部 4 分页导航栏。
fn render_top_four_tab_nav(
    ui: &mut Ui,
    state: &mut ThemeCenterState,
    tp: &ThemePalette,
    eff_pal: &ThemePalette,
    elapsed: f32,
    out: &mut ThemeCenterOutput,
) {
    let ov_count = count_active_overrides(&state.draft_overrides);
    let tabs: Vec<_> = ThemeCenterTab::ALL
        .iter()
        .map(|tab| {
            let label = match tab {
                ThemeCenterTab::Flagship11 => format!("{} ({})", tab.label_zh(), ThemeId::ALL.len()),
                ThemeCenterTab::OnlineStore
                    if state.store_loaded && !state.store_themes.is_empty() =>
                {
                    format!("{} ({})", tab.label_zh(), state.store_themes.len())
                }
                ThemeCenterTab::FiveAxisWorkshop if ov_count > 0 => {
                    format!("{} ({ov_count})", tab.label_zh())
                }
                _ => tab.label_zh().to_string(),
            };
            (
                label,
                *tab,
                match tab {
                    ThemeCenterTab::Flagship11 => eff_pal.accent_primary,
                    ThemeCenterTab::OnlineStore => eff_pal.accent_secondary,
                    ThemeCenterTab::FiveAxisWorkshop => eff_pal.accent_highlight,
                    ThemeCenterTab::PackageAndPr => tp.semantic_ok,
                },
            )
        })
        .collect();
    let view: Vec<_> = tabs
        .iter()
        .map(|(label, tab, accent)| (label.as_str(), state.active_tab == *tab, *accent))
        .collect();
    let chosen = crate::ui_kit::compact_toolbar_header(
        ui,
        tp,
        IconKind::Layers,
        "主题中心",
        &view,
        eff_pal.accent_primary,
        elapsed,
        |ui| {
            if state.active_tab == ThemeCenterTab::OnlineStore
                && crate::ui_kit::action_pill_button(
                    ui,
                    Some(IconKind::RefreshSync),
                    "刷新商店",
                    eff_pal.accent_secondary,
                    false,
                    elapsed,
                )
                .clicked()
            {
                out.action = Some(ThemeCenterAction::FetchThemeStore {
                    force_refresh: true,
                });
                state.store_busy = true;
            }
        },
    );
    if let Some(idx) = chosen {
        if let Some((_, tab, _)) = tabs.get(idx) {
            let previous = state.active_tab;
            state.active_tab = *tab;
            if *tab == ThemeCenterTab::OnlineStore
                && previous != *tab
                && !state.store_loaded
                && !state.store_busy
            {
                state.store_busy = true;
                out.action = Some(ThemeCenterAction::FetchThemeStore {
                    force_refresh: false,
                });
            }
        }
    }
}
#[allow(clippy::too_many_arguments)]
fn render_hero_specimen_card(
    ui: &mut Ui,
    state: &mut ThemeCenterState,
    tp: &ThemePalette,
    eff_pal: &ThemePalette,
    assets: &mut Option<ThemeCenterAssets<'_>>,
    elapsed: f32,
    out: &mut ThemeCenterOutput,
) {
    let cur_theme = state.draft_theme;
    let avail_w = ui.available_width().max(320.0);
    let side_by_side = avail_w >= 760.0;

    themed_sdf_section(ui, tp, eff_pal.accent_primary, 16, |ui| {
        if side_by_side {
            let gap = 16.0_f32;
            let right_w = (avail_w * 0.34).clamp(250.0, 340.0);
            let left_w = (ui.available_width() - right_w - gap).max(320.0);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                ui.allocate_ui_with_layout(vec2(left_w, 0.0), Layout::top_down(Align::Min), |ui| {
                    render_hero_left_column(ui, state, tp, eff_pal, elapsed, out);
                });
                ui.allocate_ui_with_layout(
                    vec2(right_w, 0.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        render_hero_companion_card(
                            ui, cur_theme, tp, eff_pal, assets, elapsed, out,
                        );
                    },
                );
            });
        } else {
            render_hero_left_column(ui, state, tp, eff_pal, elapsed, out);
            ui.add_space(12.0);
            render_hero_companion_card(ui, cur_theme, tp, eff_pal, assets, elapsed, out);
        }
    });
}

fn render_hero_left_column(
    ui: &mut Ui,
    state: &mut ThemeCenterState,
    tp: &ThemePalette,
    eff_pal: &ThemePalette,
    elapsed: f32,
    out: &mut ThemeCenterOutput,
) {
    let cur_theme = state.draft_theme;
    let ratio = wcag_contrast_ratio(eff_pal.text_primary, eff_pal.surface_1);
    let (wcag_txt, wcag_col) = wcag_badge_info(ratio, tp);
    let polarity_txt = if eff_pal.is_light {
        "浅色书房"
    } else {
        "深色静谧"
    };
    let craft_txt = surface_craft_label(eff_pal, state.draft_overrides.surface_style);

    // 标题行：主题编号 + 徽章 + 标题 + 状态胶囊
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(7.0, 5.0);
        let (ir, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
        let drew = paint_context_atlas_badge(
            ui.ctx(),
            ui.painter(),
            ir,
            cur_theme.badge_id(),
            5.0,
            Color32::WHITE,
        );
        if !drew {
            paint_icon(
                ui.painter(),
                ir.center(),
                18.0,
                theme_icon(cur_theme),
                eff_pal.accent_primary,
                elapsed,
            );
        }
        semantic_badge(ui, tp, cur_theme.code_num(), eff_pal.accent_primary);
        let title_fam = if eff_pal.is_light {
            serif_family_for(ui.ctx())
        } else {
            bold_family_for(ui.ctx())
        };
        ui.label(
            RichText::new(cur_theme.display_name())
                .font(FontId::new(type_scale::TITLE, title_fam))
                .color(tp.text_primary),
        );
        if state.is_previewing() {
            semantic_badge(ui, tp, "试穿中", tp.semantic_warn);
        } else {
            semantic_badge(ui, tp, "当前生效", tp.semantic_ok);
        }
    });

    ui.add_space(5.0);
    ui.label(
        RichText::new(cur_theme.subtitle())
            .size(type_scale::CAPTION)
            .color(tp.text_secondary),
    );
    ui.add_space(8.0);

    // 极性 / 工艺 / 实时 WCAG 2.1 对比度 / 同步状态徽章条
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 5.0);
        semantic_badge(ui, tp, polarity_txt, eff_pal.accent_secondary);
        semantic_badge(ui, tp, craft_txt, eff_pal.accent_highlight);
        semantic_badge(ui, tp, &wcag_txt, wcag_col);
        if let Some(ref cast_id) = state.draft_overrides.p3r_cast_id {
            if cur_theme == ThemeId::P3rReload {
                if let Some(spec) = p3r_cast_spec(cast_id) {
                    semantic_badge(
                        ui,
                        tp,
                        &format!("{} {} · {}", spec.num, spec.name_zh, spec.title_zh),
                        eff_pal.accent_primary,
                    );
                }
            }
        }
        if let Some(ref slug) = state.draft_overrides.p3r_wallpaper_slug {
            if cur_theme == ThemeId::P3rReload {
                semantic_badge(ui, tp, &format!("高清壁纸: {slug}"), eff_pal.accent_primary);
            }
        }
        if let Some((ref sync_txt, sync_ok)) = state.remote_sync_status {
            semantic_badge(
                ui,
                tp,
                sync_txt,
                if sync_ok {
                    tp.text_muted
                } else {
                    tp.semantic_warn
                },
            );
        }
    });

    ui.add_space(10.0);

    // 6 枚可点击复制 #RRGGBB 的实测色票
    let specimens: [(&str, Color32); 6] = [
        ("主底", eff_pal.surface_0),
        ("卡片", eff_pal.surface_1),
        ("主强调", eff_pal.accent_primary),
        ("辅强调", eff_pal.accent_secondary),
        ("高光", eff_pal.accent_highlight),
        ("正文", eff_pal.text_primary),
    ];
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        for (label, col) in specimens {
            let hex = format_hex(col);
            let pill_txt = format!("{label} {hex}");
            let galley = ui.painter().layout_no_wrap(
                pill_txt,
                FontId::monospace(type_scale::CAPTION),
                tp.text_primary,
            );
            let w = (10.0 + 12.0 + 6.0 + galley.size().x + 10.0).ceil();
            let (rect, resp) = ui.allocate_exact_size(vec2(w, 26.0), Sense::click());
            if resp.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            if ui.is_rect_visible(rect) {
                let p = ui.painter();
                let cr = CornerRadius::same(if tp.use_chamfer { 3 } else { 8 });
                let fill = if resp.hovered() {
                    palette::mix_color(tp.surface_2, col, 0.14, 232)
                } else {
                    palette::with_alpha(tp.surface_2, 210)
                };
                let bd = if resp.hovered() {
                    palette::with_alpha(tp.accent_primary, 200)
                } else {
                    tp.hairline
                };
                p.rect_filled(rect, cr, fill);
                p.rect_stroke(rect, cr, Stroke::new(1.0_f32, bd), StrokeKind::Inside);
                let dot_rect = Rect::from_center_size(
                    pos2(rect.left() + 14.0, rect.center().y),
                    vec2(12.0, 12.0),
                );
                p.rect_filled(dot_rect, CornerRadius::same(3), col);
                p.rect_stroke(
                    dot_rect,
                    CornerRadius::same(3),
                    Stroke::new(0.8_f32, palette::with_alpha(tp.text_primary, 96)),
                    StrokeKind::Inside,
                );
                p.galley(
                    pos2(rect.left() + 25.0, rect.center().y - galley.size().y * 0.5),
                    galley,
                    tp.text_primary,
                );
            }
            if resp
                .on_hover_text(format!("点击复制 {label} 色值 {hex}"))
                .clicked()
            {
                ui.ctx().copy_text(hex.clone());
                state.copy_hex_toast = Some((format!("已复制 {label} 色值 {hex}"), elapsed + 3.0));
            }
        }
    });

    ui.add_space(12.0);

    // 快捷操作栏：直达五维工坊 / 直达打包投稿 / 复制 JSON / 导入 JSON / 重置微调
    let ov_count = count_active_overrides(&state.draft_overrides);
    let mix_lbl = if ov_count > 0 {
        format!("五维深度工坊 ({ov_count})")
    } else {
        "五维深度工坊".to_string()
    };

    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
        if action_pill_button(
            ui,
            Some(IconKind::Layers),
            &mix_lbl,
            eff_pal.accent_primary,
            ov_count > 0,
            elapsed,
        )
        .on_hover_text(
            "前往五维深度工坊（色板 / 材质 / 背景 / P3R 高清壁纸 / 情绪流光 / 动态桌面）",
        )
        .clicked()
        {
            state.active_tab = ThemeCenterTab::FiveAxisWorkshop;
        }

        if action_pill_button(
            ui,
            Some(IconKind::Sparkles),
            "打包投稿与 PR",
            eff_pal.accent_highlight,
            false,
            elapsed,
        )
        .on_hover_text("前往自定义调色工坊、.soultheme 打包、.microrig 校验与 GitHub CLI 一键提 PR")
        .clicked()
        {
            state.active_tab = ThemeCenterTab::PackageAndPr;
        }

        if action_pill_button(
            ui,
            Some(IconKind::InkLedger),
            "复制配置 JSON",
            eff_pal.accent_secondary,
            false,
            elapsed,
        )
        .on_hover_text("将当前主题与五维微调配置复制为 JSON 文本")
        .clicked()
        {
            let json = state.export_config_json();
            ui.ctx().copy_text(json);
            state.set_feedback("已将当前主题与五维配置 JSON 复制到剪贴板", true, elapsed);
        }

        if action_pill_button(
            ui,
            Some(IconKind::Sparkles),
            "导入剪贴板 JSON",
            eff_pal.accent_highlight,
            false,
            elapsed,
        )
        .on_hover_text("从系统剪贴板读取主题配置 JSON 并进入实时试穿")
        .clicked()
        {
            let clip_res = arboard::Clipboard::new()
                .map_err(|e| format!("无法访问系统剪贴板: {e}"))
                .and_then(|mut cb| {
                    cb.get_text()
                        .map_err(|e| format!("读取剪贴板文本失败: {e}"))
                });
            match clip_res.and_then(|txt| state.import_config_json(&txt)) {
                Ok((imported_theme, imported_ov)) => {
                    state.set_feedback(
                        format!(
                            "已导入并实时试穿 {}，可按 Esc 还原或点击底部保存",
                            imported_theme.display_name()
                        ),
                        true,
                        elapsed,
                    );
                    out.action = Some(ThemeCenterAction::Preview {
                        theme: imported_theme,
                        overrides: imported_ov,
                    });
                }
                Err(err) => {
                    state.set_feedback(err, false, elapsed);
                }
            }
        }

        if !state.draft_overrides.is_default()
            && action_pill_button(
                ui,
                Some(IconKind::RefreshSync),
                "重置微调",
                tp.semantic_warn,
                false,
                elapsed,
            )
            .on_hover_text("恢复五维覆写为当前主题出厂默认值并实时预览")
            .clicked()
        {
            let default_ov = ThemeOverrides::default();
            state.enter_preview(state.draft_theme, default_ov.clone());
            out.action = Some(ThemeCenterAction::Preview {
                theme: state.draft_theme,
                overrides: default_ov,
            });
        }
    });
}

fn render_hero_companion_card(
    ui: &mut Ui,
    theme: ThemeId,
    tp: &ThemePalette,
    eff_pal: &ThemePalette,
    assets: &mut Option<ThemeCenterAssets<'_>>,
    elapsed: f32,
    out: &mut ThemeCenterOutput,
) {
    let slot = ui.painter().add(Shape::Noop);
    let inner = Frame::NONE.inner_margin(Margin::same(12)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(bold_text(
                "舞台与陪伴立绘联动",
                type_scale::CAPTION,
                tp.text_primary,
            ));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(mono_meta(
                    theme.avatar_id(),
                    type_scale::CAPTION,
                    eff_pal.accent_secondary,
                ));
            });
        });
        ui.add_space(8.0);

        // 微缩舞台底图 + 陪伴立绘预览框
        let preview_w = ui.available_width().max(200.0);
        let preview_h = 112.0_f32;
        let (rect, _) = ui.allocate_exact_size(vec2(preview_w, preview_h), Sense::hover());
        if ui.is_rect_visible(rect) {
            let p = ui.painter();
            let rounding = if eff_pal.use_chamfer { 3.0 } else { 10.0 };
            let cr = CornerRadius::same(rounding as u8);
            p.rect_filled(rect, cr, eff_pal.surface_0);

            // 背景缩略图
            if let Some((bg_id, bg_sz)) = resolve_backdrop_thumb(ui.ctx(), assets, theme) {
                let uv = compute_cover_uv(rect, bg_sz, 0.5, 0.45);
                paint_rounded_image(
                    p,
                    rect,
                    bg_id,
                    uv,
                    rounding,
                    Color32::from_rgba_unmultiplied(255, 255, 255, 195),
                );
                p.rect_filled(
                    rect,
                    cr,
                    palette::with_alpha(eff_pal.surface_0, if eff_pal.is_light { 74 } else { 108 }),
                );
            } else {
                let clipped = p.with_clip_rect(rect);
                paint_radial_glow(
                    &clipped,
                    pos2(rect.left() + rect.width() * 0.25, rect.center().y),
                    78.0,
                    eff_pal.accent_primary,
                    48,
                );
                paint_radial_glow(
                    &clipped,
                    pos2(rect.right() - rect.width() * 0.2, rect.top() + 26.0),
                    68.0,
                    eff_pal.accent_secondary,
                    38,
                );
            }

            // 左侧立绘缩略图（若本地资产可用）或矢量徽章兜底
            let portrait_rect = Rect::from_min_max(
                pos2(rect.left() + 12.0, rect.top() + 8.0),
                pos2(rect.left() + 104.0, rect.bottom() - 8.0),
            );
            if let Some((m_id, m_sz)) = resolve_mascot_thumb(ui.ctx(), assets, theme) {
                let uv = compute_cover_uv(portrait_rect, m_sz, 0.5, 0.22);
                paint_rounded_image(p, portrait_rect, m_id, uv, 8.0, Color32::WHITE);
                p.rect_stroke(
                    portrait_rect,
                    CornerRadius::same(8),
                    Stroke::new(1.0_f32, palette::with_alpha(eff_pal.accent_primary, 165)),
                    StrokeKind::Inside,
                );
            } else {
                let center = portrait_rect.center();
                p.rect_filled(
                    portrait_rect,
                    CornerRadius::same(8),
                    palette::mix_color(eff_pal.surface_1, eff_pal.accent_primary, 0.14, 215),
                );
                p.rect_stroke(
                    portrait_rect,
                    CornerRadius::same(8),
                    Stroke::new(1.0_f32, palette::with_alpha(eff_pal.accent_primary, 160)),
                    StrokeKind::Inside,
                );
                paint_radial_glow(p, center, 34.0, eff_pal.accent_primary, 64);
                paint_icon(
                    p,
                    center,
                    30.0,
                    theme_icon(theme),
                    eff_pal.accent_primary,
                    elapsed,
                );
            }

            // 右侧信息排印（在预览画布内叠印）
            let info_x = portrait_rect.right() + 12.0;
            let info_w = (rect.right() - info_x - 10.0).max(80.0);
            let name_g = p.layout(
                avatar_display_name(theme).to_string(),
                FontId::new(type_scale::CAPTION, bold_family_for(ui.ctx())),
                eff_pal.text_primary,
                info_w,
            );
            p.galley(
                pos2(info_x, rect.top() + 18.0),
                name_g,
                eff_pal.text_primary,
            );

            let style_g = p.layout(
                format!("舞台仪轨: {}", widget_style_label(theme.widget_style())),
                FontId::proportional(type_scale::CAPTION),
                eff_pal.text_secondary,
                info_w,
            );
            p.galley(
                pos2(info_x, rect.top() + 44.0),
                style_g,
                eff_pal.text_secondary,
            );

            p.rect_stroke(
                rect,
                cr,
                Stroke::new(
                    eff_pal.border_width.max(0.8),
                    palette::with_alpha(eff_pal.accent_primary, 130),
                ),
                StrokeKind::Inside,
            );
        }

        ui.add_space(9.0);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(if theme.is_light() {
                    "日间静读舞台配色"
                } else {
                    "夜幕星穹舞台配色"
                })
                .size(type_scale::CAPTION)
                .color(tp.text_muted),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if action_pill_button(
                    ui,
                    Some(IconKind::Galaxy),
                    "前往灵境舞台",
                    eff_pal.accent_primary,
                    true,
                    elapsed,
                )
                .on_hover_text("切换至灵境舞台查看当前主题的实时立绘与仪轨效果")
                .clicked()
                {
                    out.action = Some(ThemeCenterAction::OpenStage);
                }
            });
        });
    });

    let card_rect = inner.response.rect;
    let ov = crate::theme::active_theme_overrides();
    let eff_surface = crate::theme::effective_surface_style(tp, &ov);
    let st = SdfSurfaceStyle::from_theme_with_overrides(
        tp,
        &ov,
        None,
        Some(palette::mix_color(
            tp.surface_1,
            eff_pal.accent_secondary,
            if tp.is_light { 0.04 } else { 0.07 },
            232,
        )),
        Some(eff_pal.accent_secondary),
        None,
        false,
        None,
    );
    soul_gfx::paint_sdf_surface_into_slot(ui.painter(), slot, card_rect, &st);
    crate::soul_gfx::stage_widgets::paint_surface_style_craft_overlay(
        ui.painter(),
        card_rect,
        tp,
        eff_surface,
        elapsed,
    );
}

// ═════════════════════════════════════════════════════════════════════════════
// Tab 2: 在线社区商店 (OnlineStore)
// ═════════════════════════════════════════════════════════════════════════════

fn render_online_store_tab(
    ui: &mut Ui,
    state: &mut ThemeCenterState,
    tp: &ThemePalette,
    eff_pal: &ThemePalette,
    elapsed: f32,
    out: &mut ThemeCenterOutput,
) {
    // 顶部商店栏
    themed_sdf_section(ui, tp, eff_pal.accent_secondary, 14, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
            let (ir, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
            paint_icon(
                ui.painter(),
                ir.center(),
                16.0,
                IconKind::FederationMesh,
                eff_pal.accent_secondary,
                elapsed,
            );
            ui.label(bold_text(
                "在线社区主题商店",
                type_scale::SUBTITLE,
                tp.text_primary,
            ));
            semantic_badge(
                ui,
                tp,
                "v4main/themes/registry.json",
                eff_pal.accent_primary,
            );
            if let Some(ref src) = state.store_source_label {
                semantic_badge(ui, tp, src, tp.accent_highlight);
            }
            if let Some(until) = state.store_preview_until {
                let left = (until - elapsed).max(0.0).ceil() as i32;
                semantic_badge(
                    ui,
                    tp,
                    &format!("10秒实时试穿剩余 {left}s (Esc 还原)"),
                    tp.semantic_warn,
                );
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if action_pill_button(
                    ui,
                    Some(IconKind::RefreshSync),
                    if state.store_busy {
                        "拉取中..."
                    } else {
                        "拉取最新商店"
                    },
                    eff_pal.accent_primary,
                    !state.store_busy,
                    elapsed,
                )
                .on_hover_text("从 Core GET /api/themes/store?fresh=1 强制拉取最新社区主题商店清单")
                .clicked()
                    && !state.store_busy
                {
                    state.store_busy = true;
                    state.store_error = None;
                    out.action = Some(ThemeCenterAction::FetchThemeStore {
                        force_refresh: true,
                    });
                }

                if action_pill_button(
                    ui,
                    Some(IconKind::Layers),
                    "同步社区主题",
                    tp.text_secondary,
                    false,
                    elapsed,
                )
                .on_hover_text("同步本机已安装与自制的社区主题列表")
                .clicked()
                {
                    out.action = Some(ThemeCenterAction::RefreshRemoteThemes);
                }
            });
        });

        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
            ui.label(
                RichText::new("白名单拉取、WCAG 2.1 AA+ 门禁与隐私脱敏校验后原子安装；支持 10 秒实时试穿与按需下载 4K 扩展包。")
                    .size(scaled_px(type_scale::CAPTION))
                    .color(tp.text_secondary),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if !state.store_search_query.is_empty()
                    && interactive_chip(ui, tp, "清空", false, tp.semantic_warn).clicked()
                {
                    state.store_search_query.clear();
                }
                Frame::NONE
                    .fill(tp.bg_input)
                    .stroke(Stroke::new(1.0_f32, tp.hairline))
                    .corner_radius(CornerRadius::same(if tp.use_chamfer { 3 } else { 8 }))
                    .inner_margin(Margin::symmetric(9, 4))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (ir, _) = ui.allocate_exact_size(vec2(13.0, 13.0), Sense::hover());
                            paint_icon(
                                ui.painter(),
                                ir.center(),
                                12.0,
                                IconKind::SearchEcho,
                                tp.text_muted,
                                elapsed,
                            );
                            ui.add(
                                TextEdit::singleline(&mut state.store_search_query)
                                    .frame(false)
                                    .desired_width(180.0)
                                    .hint_text("筛选商店主题名 / 作者 / 标识..."),
                            );
                        });
                    });
            });
        });
    });

    ui.add_space(12.0);

    // 错误状态栏
    if let Some(ref err) = state.store_error.clone() {
        Frame::NONE
            .fill(palette::mix_color(tp.surface_2, tp.semantic_err, 0.12, 232))
            .stroke(Stroke::new(
                1.0_f32,
                palette::with_alpha(tp.semantic_err, 180),
            ))
            .corner_radius(tp.chip_radius())
            .inner_margin(Margin::symmetric(12, 9))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    semantic_badge(ui, tp, "拉取异常", tp.semantic_err);
                    ui.label(
                        RichText::new(err)
                            .size(scaled_px(type_scale::CAPTION))
                            .color(tp.text_primary),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if interactive_chip(ui, tp, "重试拉取", false, tp.accent_primary).clicked()
                            && !state.store_busy
                        {
                            state.store_busy = true;
                            state.store_error = None;
                            out.action = Some(ThemeCenterAction::FetchThemeStore {
                                force_refresh: true,
                            });
                        }
                    });
                });
            });
        ui.add_space(10.0);
    }

    // 空状态 / 首次加载引导
    if state.store_themes.is_empty() {
        themed_sdf_section(ui, tp, tp.accent_secondary, 16, |ui| {
            ui.horizontal_wrapped(|ui| {
                let msg = if state.store_busy {
                    "正在从 Core /api/themes/store 拉取社区主题商店清单..."
                } else if !state.store_loaded {
                    "尚未拉取在线社区商店清单，点击右侧「拉取最新商店」立即获取。"
                } else {
                    "当前商店清单为空，可稍后点击「拉取最新商店」重试。"
                };
                ui.label(
                    RichText::new(msg)
                        .size(scaled_px(type_scale::BODY))
                        .color(tp.text_secondary),
                );
                if !state.store_busy {
                    if action_pill_button(
                        ui,
                        Some(IconKind::RefreshSync),
                        "拉取最新商店",
                        tp.accent_primary,
                        true,
                        elapsed,
                    )
                    .clicked()
                    {
                        state.store_busy = true;
                        out.action = Some(ThemeCenterAction::FetchThemeStore {
                            force_refresh: false,
                        });
                    }
                }
            });
        });
    } else {
        let q = state.store_search_query.trim().to_lowercase();
        let filtered: Vec<StoreThemeEntry> = state
            .store_themes
            .iter()
            .filter(|e| {
                if q.is_empty() {
                    return true;
                }
                let blob = format!(
                    "{} {} {} {} {} {}",
                    e.id, e.name, e.author, e.description, e.color_scheme, e.surface_style
                )
                .to_lowercase();
                q.split_whitespace().all(|tok| blob.contains(tok))
            })
            .cloned()
            .collect();

        if filtered.is_empty() {
            themed_sdf_section(ui, tp, tp.semantic_warn, 14, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("未在在线商店中找到匹配的主题。")
                            .size(scaled_px(type_scale::BODY))
                            .color(tp.text_secondary),
                    );
                    if interactive_chip(ui, tp, "清空", false, tp.accent_primary).clicked() {
                        state.store_search_query.clear();
                    }
                });
            });
        } else {
            let avail_w = ui.available_width().max(320.0);
            let cols = if avail_w >= 820.0 { 2usize } else { 1usize };
            let gap = 12.0_f32;
            let card_w = ((avail_w - gap * (cols as f32 - 1.0)) / cols as f32).max(280.0);

            for row in filtered.chunks(cols) {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for entry in row {
                        ui.allocate_ui_with_layout(
                            vec2(card_w, 0.0),
                            Layout::top_down(Align::Min),
                            |ui| {
                                render_store_theme_card(ui, state, entry, tp, card_w, elapsed, out);
                            },
                        );
                    }
                });
                ui.add_space(10.0);
            }
        }
    }

    // 本机已安装的社区与自制主题分组
    if !state.remote_themes.is_empty() {
        ui.add_space(12.0);
        render_community_themes_gallery(ui, state, tp, elapsed, out);
    }
}

fn render_store_theme_card(
    ui: &mut Ui,
    state: &mut ThemeCenterState,
    entry: &StoreThemeEntry,
    tp: &ThemePalette,
    card_w: f32,
    elapsed: f32,
    out: &mut ThemeCenterOutput,
) {
    let is_installing = state
        .store_installing_id
        .as_deref()
        .is_some_and(|id| id.eq_ignore_ascii_case(&entry.id));
    let is_ext_busy = state
        .external_asset_busy_id
        .as_deref()
        .is_some_and(|id| id.eq_ignore_ascii_case(&entry.id));
    let matched_native = parse_theme_id_strict(&entry.id).ok();
    let matched_p3r_cast = normalize_p3r_cast_id(&entry.id);
    let is_store_previewing = state.store_preview_until.is_some()
        && if let Some(cast) = matched_p3r_cast {
            state.draft_theme_key == ThemeKey::Builtin(ThemeId::P3rReload)
                && state
                    .draft_overrides
                    .p3r_cast_id
                    .as_deref()
                    .is_some_and(|c| c == cast)
        } else {
            matched_native.is_some_and(|t| state.draft_theme_key == ThemeKey::Builtin(t))
        };

    let accent = entry.swatches[2];
    let slot = ui.painter().add(Shape::Noop);
    let inner = Frame::NONE.inner_margin(Margin::same(13)).show(ui, |ui| {
        ui.set_width((card_w - 26.0).max(240.0));

        // 标题 + 状态徽章
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
            ui.label(bold_text(
                entry.name.as_str(),
                type_scale::BODY,
                tp.text_primary,
            ));
            ui.label(mono_meta(
                format!("v{}", entry.version),
                type_scale::CAPTION,
                tp.text_muted,
            ));
            if entry.builtin {
                semantic_badge(ui, tp, "已内置", tp.accent_primary);
            } else if entry.installed {
                semantic_badge(ui, tp, "已安装", tp.semantic_ok);
            } else {
                semantic_badge(ui, tp, "可安装", tp.accent_secondary);
            }
        });

        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
            ui.label(mono_meta(
                format!("{} · by {}", entry.id, entry.author),
                type_scale::CAPTION,
                tp.text_secondary,
            ));
            semantic_badge(
                ui,
                tp,
                if entry.color_scheme.eq_ignore_ascii_case("light") {
                    "浅色"
                } else {
                    "深色"
                },
                tp.accent_secondary,
            );
            semantic_badge(ui, tp, &entry.surface_style, tp.accent_highlight);
        });

        ui.add_space(6.0);
        // 5 色配色色带
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            for col in entry.swatches {
                let (sr, _) = ui.allocate_exact_size(vec2(26.0, 11.0), Sense::hover());
                let cr = CornerRadius::same(if tp.use_chamfer { 1 } else { 3 });
                ui.painter().rect_filled(sr, cr, col);
                ui.painter().rect_stroke(
                    sr,
                    cr,
                    Stroke::new(0.8_f32, palette::with_alpha(tp.text_primary, 88)),
                    StrokeKind::Inside,
                );
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(mono_meta(
                    format_hex(entry.swatches[2]),
                    type_scale::CAPTION,
                    tp.text_muted,
                ));
            });
        });

        ui.add_space(6.0);
        ui.label(
            RichText::new(&entry.description)
                .size(scaled_px(type_scale::CAPTION))
                .color(tp.text_secondary),
        );

        // 外链 4K 扩展包提示区
        if entry.external_asset_label.is_some() || entry.external_asset_url.is_some() {
            ui.add_space(7.0);
            Frame::NONE
                .fill(palette::mix_color(
                    tp.surface_2,
                    tp.accent_highlight,
                    0.08,
                    220,
                ))
                .stroke(Stroke::new(
                    0.9_f32,
                    palette::with_alpha(tp.accent_highlight, 145),
                ))
                .corner_radius(tp.badge_radius())
                .inner_margin(Margin::symmetric(8, 6))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                        semantic_badge(ui, tp, "外置扩展包", tp.accent_highlight);
                        if let Some(ref lbl) = entry.external_asset_label {
                            ui.label(
                                RichText::new(lbl)
                                    .size(scaled_px(type_scale::CAPTION))
                                    .color(tp.text_primary),
                            );
                        }
                    });
                    if let Some(ref ext_url) = entry.external_asset_url {
                        ui.add_space(5.0);
                        if action_pill_button(
                            ui,
                            Some(IconKind::Sparkles),
                            if is_ext_busy {
                                "下载扩展包中..."
                            } else {
                                "按需下载 4K 扩展包"
                            },
                            tp.accent_highlight,
                            !is_ext_busy,
                            elapsed,
                        )
                        .on_hover_text(
                            "通过 Core 白名单下载并校验 SHA-256 + 安全解压外置 4K 资源包",
                        )
                        .clicked()
                            && !is_ext_busy
                        {
                            state.external_asset_busy_id = Some(entry.id.clone());
                            let trimmed_ext = ext_url.trim();
                            let download_url = if trimmed_ext.starts_with("https://")
                                || trimmed_ext.starts_with("asset://")
                            {
                                trimmed_ext.to_string()
                            } else {
                                String::new()
                            };
                            out.action = Some(ThemeCenterAction::DownloadExternalAsset {
                                theme_id: entry.id.clone(),
                                url: download_url,
                            });
                        }
                    }
                });
        }

        ui.add_space(9.0);
        let sep_y = ui.cursor().top();
        paint_fading_hairline(
            ui.painter(),
            ui.max_rect().left(),
            ui.max_rect().right(),
            sep_y,
            0.8,
            palette::with_alpha(tp.hairline, 160),
        );
        ui.add_space(8.0);

        // 操作按钮行：10 秒实时试穿 / 一键安装 / 一键卸载 / 立即应用
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(7.0, 5.0);
            let preview_lbl = if is_store_previewing {
                let left = state
                    .store_preview_until
                    .map(|u| (u - elapsed).max(0.0).ceil() as i32)
                    .unwrap_or(0);
                format!("试穿中 ({left}s)")
            } else {
                "10秒实时试穿".to_string()
            };
            if action_pill_button_enabled(
                ui,
                Some(IconKind::EyeDejaVu),
                &preview_lbl,
                tp.accent_secondary,
                is_store_previewing,
                !state.low_power_lite_mode && !is_store_previewing,
                elapsed,
            )
            .on_hover_text(if state.low_power_lite_mode {
                "请先退出纯白极简模式再试穿"
            } else {
                "立即实时试穿 10 秒，到期自动还原或随时按 Esc 还原"
            })
            .clicked()
            {
                let (preview_key, preview_theme, preview_ov, custom_manifest) =
                    if let Some(cast_id) = matched_p3r_cast {
                        let mut ov = state.draft_overrides.clone();
                        ov.p3r_cast_id = Some(cast_id.to_string());
                        ov.p3r_wallpaper_slug = None;
                        ov.backdrop_mode = BackdropMode::Image;
                        state.p3r_slash_wipe_until = Some(elapsed + p3r_wipe_duration(crate::theme::active_motion_mode()));
                        (
                            ThemeKey::Builtin(ThemeId::P3rReload),
                            ThemeId::P3rReload,
                            ov.sanitized(),
                            None,
                        )
                    } else if let Some(tid) = matched_native {
                        // P1-18: Store builtin match MUST explicitly switch draft_theme_key to Builtin(tid)
                        (
                            ThemeKey::Builtin(tid),
                            tid,
                            state.draft_overrides.clone(),
                            None,
                        )
                    } else {
                        let base = if entry.color_scheme.eq_ignore_ascii_case("light") {
                            ThemeId::NeoCeladonEditorial
                        } else {
                            ThemeId::AbyssalBiolume
                        };
                        let mut ov = state.draft_overrides.clone();
                        if let Some(ss) = parse_surface_style_override_str(&entry.surface_style) {
                            ov.surface_style = Some(ss);
                        }
                        let Ok(custom_key) = ThemeKey::parse(&entry.id) else {
                            state.set_feedback("商店主题 ID 无效，无法安全预览", false, elapsed);
                            return;
                        };
                        (custom_key, base, ov, Some(entry.raw.clone()))
                    };
                state.enter_preview_key(preview_key.clone(), preview_theme, preview_ov.clone());
                state.store_preview_until = Some(elapsed + 10.0);
                state.set_feedback(
                    format!("已开启「{}」10 秒实时试穿，按 Esc 可立即还原", entry.name),
                    true,
                    elapsed,
                );
                out.action = Some(if let Some(manifest) = custom_manifest {
                    ThemeCenterAction::PreviewStore {
                        theme: preview_theme,
                        key: preview_key,
                        overrides: preview_ov,
                        manifest: Some(manifest),
                    }
                } else {
                    ThemeCenterAction::Preview {
                        theme: preview_theme,
                        overrides: preview_ov,
                    }
                });
            }
            if state.low_power_lite_mode {
                ui.label(
                    RichText::new("请先退出纯白极简模式再试穿")
                        .size(scaled_px(type_scale::CAPTION))
                        .color(tp.semantic_warn),
                );
            }

            if !entry.builtin && !entry.installed {
                if action_pill_button(
                    ui,
                    Some(IconKind::Check),
                    if is_installing {
                        "安装中..."
                    } else {
                        "一键安装"
                    },
                    tp.semantic_ok,
                    !is_installing,
                    elapsed,
                )
                .on_hover_text("从白名单拉取 manifest 与轻资产，通过 WCAG 与隐私门禁后原子安装")
                .clicked()
                    && !is_installing
                {
                    state.store_installing_id = Some(entry.id.clone());
                    out.action = Some(ThemeCenterAction::InstallStoreTheme {
                        id: entry.id.clone(),
                        raw_manifest: Some(entry.raw.clone()),
                    });
                }
            } else if entry.installed && !entry.builtin {
                if action_pill_button(
                    ui,
                    Some(IconKind::Check),
                    "应用此主题",
                    tp.accent_primary,
                    true,
                    elapsed,
                )
                .clicked()
                {
                    if matched_p3r_cast.is_some() {
                        state.p3r_slash_wipe_until = Some(elapsed + p3r_wipe_duration(crate::theme::active_motion_mode()));
                        out.action = Some(ThemeCenterAction::ActivateRemoteTheme(entry.id.clone()));
                    } else if let Some(tid) = matched_native {
                        let (saved_t, saved_ov) = state.select_builtin_and_commit(tid);
                        out.action = Some(ThemeCenterAction::ApplyAndSave {
                            theme: saved_t,
                            overrides: saved_ov,
                        });
                    } else {
                        out.action = Some(ThemeCenterAction::ActivateRemoteTheme(entry.id.clone()));
                    }
                }
                if interactive_chip(ui, tp, "一键卸载", false, tp.semantic_err)
                    .on_hover_text("从本机用户主题目录安全卸载此社区主题并回退默认主题")
                    .clicked()
                {
                    out.action = Some(ThemeCenterAction::UninstallStoreTheme(entry.id.clone()));
                }
            } else if let Some(tid) = matched_native {
                let is_builtin_active =
                    state.persisted_theme_key == ThemeKey::Builtin(tid) && !state.is_previewing();
                if action_pill_button(
                    ui,
                    Some(IconKind::Check),
                    if is_builtin_active {
                        "当前生效"
                    } else {
                        "立即应用"
                    },
                    tp.accent_primary,
                    !is_builtin_active,
                    elapsed,
                )
                .clicked()
                {
                    let (saved_t, saved_ov) = state.select_builtin_and_commit(tid);
                    out.action = Some(ThemeCenterAction::ApplyAndSave {
                        theme: saved_t,
                        overrides: saved_ov,
                    });
                }
            }
        });
    });

    let card_rect = inner.response.rect;
    let hover_pos = ui
        .ctx()
        .input(|i| i.pointer.hover_pos())
        .filter(|&m| card_rect.expand(40.0).contains(m));
    let ov = crate::theme::active_theme_overrides();
    let eff_surface = crate::theme::effective_surface_style(tp, &ov);
    let st = SdfSurfaceStyle::from_theme_with_overrides(
        tp,
        &ov,
        None,
        Some(palette::mix_color(
            tp.bg_card,
            accent,
            if entry.installed { 0.06 } else { 0.03 },
            238,
        )),
        Some(accent),
        if is_store_previewing {
            Some(tp.semantic_warn)
        } else if entry.installed {
            Some(tp.semantic_ok)
        } else {
            None
        },
        is_store_previewing || hover_pos.is_some(),
        hover_pos,
    );
    soul_gfx::paint_sdf_surface_into_slot(ui.painter(), slot, card_rect, &st);
    crate::soul_gfx::stage_widgets::paint_surface_style_craft_overlay(
        ui.painter(),
        card_rect,
        tp,
        eff_surface,
        elapsed,
    );
}

// ═════════════════════════════════════════════════════════════════════════════
// Tab 3: 五维深度工坊 (FiveAxisWorkshop) + v2.6.0 专属高定开关 & P3R 舞台直达
// ═════════════════════════════════════════════════════════════════════════════

fn render_five_axis_workshop_tab(
    ui: &mut Ui,
    state: &mut ThemeCenterState,
    tp: &ThemePalette,
    eff_pal: &ThemePalette,
    elapsed: f32,
    out: &mut ThemeCenterOutput,
) {
    // 1. 完整大视野五维混搭微调面板（直接展开，无需折叠抽屉）
    render_five_axis_drawer(ui, state, tp, elapsed, out);
    ui.add_space(12.0);

    // 2. v2.6.0 三大专属高定开关（阅读降透明度 / 实时情绪流光边框 / Win32 动态壁纸层挂载）
    render_v26_exclusive_switches_card(ui, state, tp, eff_pal, elapsed, out);
    ui.add_space(12.0);

    // 3. P3R 高清双画风黄金双栏舞台单入口跳转条（唯一舞台收拢于「旗舰十六曜」，绝不重复铺排）
    let p3r_accent = ThemeId::P3rReload.palette().accent_primary;
    themed_sdf_section(ui, tp, p3r_accent, 13, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
            let (ir, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
            paint_icon(
                ui.painter(),
                ir.center(),
                15.0,
                IconKind::Sparkles,
                p3r_accent,
                elapsed,
            );
            ui.label(bold_text(
                "P3R 18 张高清双画风速切",
                type_scale::BODY,
                tp.text_primary,
            ));
            semantic_badge(ui, tp, "黄金双栏舞台 · 9 角色 x 双画风", p3r_accent);
            ui.label(
                RichText::new(
                    "已在「旗舰十六曜」顶部就位，支持上下键选人、左右键切换构图。",
                )
                .size(scaled_px(type_scale::CAPTION))
                .color(tp.text_secondary),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if action_pill_button(
                    ui,
                    Some(IconKind::ChevronRight),
                    "前往 P3R 高清双画风速切舞台",
                    p3r_accent,
                    true,
                    elapsed,
                )
                .clicked()
                {
                    state.active_tab = ThemeCenterTab::Flagship11;
                }
            });
        });
    });
}

fn render_v26_exclusive_switches_card(
    ui: &mut Ui,
    state: &mut ThemeCenterState,
    tp: &ThemePalette,
    eff_pal: &ThemePalette,
    elapsed: f32,
    out: &mut ThemeCenterOutput,
) {
    let mut ov = state.draft_overrides.clone();
    let mut ov_changed = false;

    themed_sdf_section(ui, tp, eff_pal.accent_highlight, 15, |ui| {
        ui.horizontal_wrapped(|ui| {
            let (ir, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
            paint_icon(
                ui.painter(),
                ir.center(),
                15.0,
                IconKind::Sparkles,
                eff_pal.accent_highlight,
                elapsed,
            );
            ui.label(bold_text(
                "v2.6.0 视觉沉浸与动态桌面增强",
                type_scale::SUBTITLE,
                tp.text_primary,
            ));
            semantic_badge(ui, tp, "低功耗硬件级调度", eff_pal.accent_primary);
        });
        ui.add_space(10.0);

        // 开关 1：阅读场景自动降暗背景 (`reading_dim_backdrop`)
        Frame::NONE
            .fill(palette::with_alpha(tp.surface_2, 206))
            .stroke(Stroke::new(1.0_f32, tp.hairline))
            .corner_radius(tp.chip_radius())
            .inner_margin(Margin::symmetric(12, 9))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(10.0, 5.0);
                    if toggle_pill_switch(
                        ui,
                        &mut ov.reading_dim_backdrop,
                        "阅读场景自动降暗背景",
                        eff_pal.accent_primary,
                    )
                    .changed()
                    {
                        ov_changed = true;
                    }
                    semantic_badge(
                        ui,
                        tp,
                        if ov.reading_dim_backdrop {
                            "阅读页 <= 20%"
                        } else {
                            "全页统一透明度"
                        },
                        if ov.reading_dim_backdrop {
                            tp.semantic_ok
                        } else {
                            tp.text_muted
                        },
                    );
                });
                ui.add_space(4.0);
                ui.label(
                    RichText::new("进入对话/记忆/事件/日志阅读页时自动压低背景不透明度至 <= 0.20，灵境舞台保持全画幅沉浸。")
                        .size(scaled_px(type_scale::CAPTION))
                        .color(tp.text_secondary),
                );
            });

        ui.add_space(8.0);

        // 开关 2：实时情绪流光边框 (`mood_border_beam`)
        Frame::NONE
            .fill(palette::with_alpha(tp.surface_2, 206))
            .stroke(Stroke::new(1.0_f32, tp.hairline))
            .corner_radius(tp.chip_radius())
            .inner_margin(Margin::symmetric(12, 9))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(10.0, 5.0);
                    if toggle_pill_switch(
                        ui,
                        &mut ov.mood_border_beam,
                        "实时情绪流光边框",
                        eff_pal.accent_secondary,
                    )
                    .changed()
                    {
                        ov_changed = true;
                    }
                    semantic_badge(
                        ui,
                        tp,
                        if ov.mood_border_beam {
                            "流光呼吸开启"
                        } else {
                            "已关闭"
                        },
                        if ov.mood_border_beam {
                            eff_pal.accent_secondary
                        } else {
                            tp.text_muted
                        },
                    );
                });
                ui.add_space(4.0);
                ui.label(
                    RichText::new("联动常驻意图与情绪池，窗口边缘呈现低功耗流光呼吸。")
                        .size(scaled_px(type_scale::CAPTION))
                        .color(tp.text_secondary),
                );
            });

        ui.add_space(8.0);

        // 开关 3：Win32 桌面动态壁纸层挂载 (`wallpaper_mounted`)
        let wp_col = if state.wallpaper_mounted {
            tp.semantic_ok
        } else {
            eff_pal.accent_highlight
        };
        Frame::NONE
            .fill(palette::mix_color(
                tp.surface_2,
                wp_col,
                if state.wallpaper_mounted { 0.10 } else { 0.03 },
                214,
            ))
            .stroke(Stroke::new(
                1.0_f32,
                if state.wallpaper_mounted {
                    palette::with_alpha(tp.semantic_ok, 185)
                } else {
                    tp.hairline
                },
            ))
            .corner_radius(tp.chip_radius())
            .inner_margin(Margin::symmetric(12, 9))
            .show(ui, |ui| {
                let mut mounted = state.wallpaper_mounted;
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(10.0, 5.0);
                    if toggle_pill_switch(
                        ui,
                        &mut mounted,
                        "Win32 桌面动态壁纸层挂载",
                        wp_col,
                    )
                    .changed()
                    {
                        state.wallpaper_mounted = mounted;
                        out.action = Some(ThemeCenterAction::ToggleWallpaperMount(mounted));
                    }
                    semantic_badge(
                        ui,
                        tp,
                        if state.wallpaper_mounted {
                            "已挂载至 WorkerW 壁纸层"
                        } else {
                            "常规窗口模式"
                        },
                        if state.wallpaper_mounted {
                            tp.semantic_ok
                        } else {
                            tp.text_muted
                        },
                    );
                });
                ui.add_space(4.0);
                ui.label(
                    RichText::new("兼容 Win10 / Win11 24H2，全屏窗口遮挡自动 0% GPU 休眠，点击即可无损恢复普通窗口。")
                        .size(scaled_px(type_scale::CAPTION))
                        .color(tp.text_secondary),
                );
                if let Some(ref status_msg) = state.wallpaper_status_msg {
                    ui.add_space(3.0);
                    ui.label(mono_meta(
                        format!("挂载状态: {status_msg}"),
                        type_scale::CAPTION,
                        wp_col,
                    ));
                }
            });
    });

    if ov_changed {
        let clean = ov.sanitized();
        state.enter_preview(state.draft_theme, clean.clone());
        out.action = Some(ThemeCenterAction::Preview {
            theme: state.draft_theme,
            overrides: clean,
        });
    }
}

// ═════════════════════════════════════════════════════════════════════════════
// Tab 4: 打包投稿与 PR 发布 (PackageAndPr)
// ═════════════════════════════════════════════════════════════════════════════

fn render_package_and_pr_tab(
    ui: &mut Ui,
    state: &mut ThemeCenterState,
    tp: &ThemePalette,
    eff_pal: &ThemePalette,
    elapsed: f32,
    out: &mut ThemeCenterOutput,
) {
    render_theme_workshop_drawer(ui, state, tp, eff_pal, elapsed, out);
    if !state.remote_themes.is_empty() {
        ui.add_space(12.0);
        render_community_themes_gallery(ui, state, tp, elapsed, out);
    }
}

/// 原生十六旗舰主题自适应精密滑轨控件（替代原生 `egui::Slider`，全面遵循 11px 排印下限与切角/圆角骨相）。
pub(crate) fn themed_range_slider(
    ui: &mut Ui,
    tp: &ThemePalette,
    value: &mut f32,
    min: f32,
    max: f32,
    step: f32,
    readout: &str,
    accent: Color32,
) -> bool {
    let mut changed = false;
    let track_w = 148.0_f32;
    let total_h = 24.0_f32;
    let (track_rect, resp) =
        ui.allocate_exact_size(vec2(track_w, total_h), Sense::click_and_drag());
    if resp.hovered() || resp.dragged() {
        ui.ctx().set_cursor_icon(CursorIcon::Grab);
    }

    let span = (max - min).max(f32::EPSILON);
    if resp.clicked() || resp.dragged() {
        if let Some(pointer_pos) = resp.interact_pointer_pos() {
            let pad = 7.0_f32;
            let usable = (track_rect.width() - pad * 2.0).max(1.0);
            let t = ((pointer_pos.x - (track_rect.left() + pad)) / usable).clamp(0.0, 1.0);
            let raw = min + t * span;
            let snapped = if step > 0.0 {
                (min + ((raw - min) / step).round() * step).clamp(min, max)
            } else {
                raw.clamp(min, max)
            };
            if (snapped - *value).abs() > 1e-4 {
                *value = snapped;
                changed = true;
            }
        }
    }

    if ui.is_rect_visible(track_rect) {
        let p = ui.painter();
        let pad = 7.0_f32;
        let frac = ((*value - min) / span).clamp(0.0, 1.0);
        let bar_h = 6.0_f32;
        let bar_rect = Rect::from_min_max(
            pos2(track_rect.left() + pad, track_rect.center().y - bar_h * 0.5),
            pos2(
                track_rect.right() - pad,
                track_rect.center().y + bar_h * 0.5,
            ),
        );
        let bar_cr = CornerRadius::same(if tp.use_chamfer { 1 } else { 3 });
        p.rect_filled(bar_rect, bar_cr, tp.surface_2);
        p.rect_stroke(
            bar_rect,
            bar_cr,
            Stroke::new(0.8_f32, palette::with_alpha(tp.hairline, 195)),
            StrokeKind::Inside,
        );

        let fill_w = (bar_rect.width() * frac).max(0.0);
        if fill_w > 0.5 {
            let fill_rect = Rect::from_min_size(bar_rect.min, vec2(fill_w, bar_h));
            p.rect_filled(fill_rect, bar_cr, accent);
        }

        let thumb_x = bar_rect.left() + fill_w;
        let thumb_c = pos2(thumb_x, bar_rect.center().y);
        if resp.hovered() || resp.dragged() {
            paint_radial_glow(p, thumb_c, 12.0, accent, 72);
        }
        if tp.use_chamfer {
            let tr = Rect::from_center_size(thumb_c, vec2(11.0, 13.0));
            p.rect_filled(tr, CornerRadius::same(1), tp.surface_4);
            p.rect_stroke(
                tr,
                CornerRadius::same(1),
                Stroke::new(1.3_f32, accent),
                StrokeKind::Inside,
            );
        } else {
            p.circle_filled(thumb_c, 6.2, tp.surface_4);
            p.circle_stroke(thumb_c, 6.2, Stroke::new(1.5_f32, accent));
        }
    }

    ui.label(mono_meta(readout, type_scale::CAPTION, tp.text_primary));
    changed
}

fn render_five_axis_drawer(
    ui: &mut Ui,
    state: &mut ThemeCenterState,
    tp: &ThemePalette,
    elapsed: f32,
    out: &mut ThemeCenterOutput,
) {
    let mut ov = state.draft_overrides.clone();
    let mut changed = false;

    themed_sdf_section(ui, tp, tp.accent_secondary, 15, |ui| {
        ui.horizontal_wrapped(|ui| {
            let (ir, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
            paint_icon(
                ui.painter(),
                ir.center(),
                14.5,
                IconKind::Layers,
                tp.accent_secondary,
                elapsed,
            );
            ui.label(bold_text(
                "五维混搭微调",
                type_scale::SUBTITLE,
                tp.text_primary,
            ));
            ui.label(
                RichText::new(
                    "调整任意维度即刻全站实时试穿，满意后再点击底部「确认应用并保存」落盘",
                )
                .size(type_scale::CAPTION)
                .color(tp.text_muted),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if action_pill_button(
                    ui,
                    Some(IconKind::RefreshSync),
                    "重置五维微调",
                    tp.semantic_warn,
                    false,
                    elapsed,
                )
                .clicked()
                {
                    ov = ThemeOverrides::default();
                    changed = true;
                }
            });
        });
        ui.add_space(10.0);

        // 轴 1：色板混搭（全部 16 套旗舰色板）
        ui.label(bold_text(
            "1. 色板混搭",
            type_scale::CAPTION,
            tp.text_primary,
        ));
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 5.0);
            if interactive_chip(
                ui,
                tp,
                "跟随主题",
                ov.palette_theme_id.is_none(),
                tp.accent_primary,
            )
            .clicked()
            {
                if ov.palette_theme_id.is_some() {
                    ov.palette_theme_id = None;
                    changed = true;
                }
            }
            for t in ThemeId::ALL {
                let active = ov.palette_theme_id == Some(t);
                let pal_t = t.palette();
                let lbl = format!("{} {}", t.code_num(), t.short_label_zh());
                if interactive_chip(ui, tp, &lbl, active, pal_t.accent_primary)
                    .on_hover_text(format!(
                        "借用「{}」色板，同时保留当前基础主题背景与几何工艺",
                        t.display_name()
                    ))
                    .clicked()
                {
                    ov.palette_theme_id = Some(t);
                    changed = true;
                }
            }
        });
        ui.add_space(10.0);

        // 轴 2：表面材质工艺 + 玻璃模糊半径
        ui.label(bold_text(
            "2. 表面材质工艺",
            type_scale::CAPTION,
            tp.text_primary,
        ));
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 5.0);
            if interactive_chip(
                ui,
                tp,
                "跟随主题",
                ov.surface_style.is_none(),
                tp.accent_primary,
            )
            .clicked()
            {
                if ov.surface_style.is_some() {
                    ov.surface_style = None;
                    changed = true;
                }
            }
            const ALL_SURFACES: [SurfaceStyleOverride; 8] = [
                SurfaceStyleOverride::Glass,
                SurfaceStyleOverride::LiquidGlass,
                SurfaceStyleOverride::Paper,
                SurfaceStyleOverride::Chamfer,
                SurfaceStyleOverride::Bookmark,
                SurfaceStyleOverride::DoubleRim,
                SurfaceStyleOverride::Solid,
                SurfaceStyleOverride::TacticalHud,
            ];
            for s in ALL_SURFACES {
                let active = ov.surface_style == Some(s);
                if interactive_chip(
                    ui,
                    tp,
                    surface_override_label(s),
                    active,
                    tp.accent_secondary,
                )
                .clicked()
                {
                    ov.surface_style = Some(s);
                    changed = true;
                }
            }
        });
        ui.add_space(10.0);
        let eff_pal_for_surface = effective_palette_for(state.draft_theme, &ov);
        let eff_surface = crate::theme::effective_surface_style(&eff_pal_for_surface, &ov);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
            ui.label(
                RichText::new("玻璃模糊半径")
                    .size(type_scale::CAPTION)
                    .color(tp.text_secondary),
            );
            let blur_disabled = matches!(
                eff_surface,
                SurfaceStyleOverride::Solid | SurfaceStyleOverride::TacticalHud
            );
            let default_blur_px = if blur_disabled {
                0u8
            } else {
                (eff_pal_for_surface.glass_refraction / 0.06 * 48.0)
                    .round()
                    .clamp(0.0, 48.0) as u8
            };
            let mut blur_f = if blur_disabled {
                0.0
            } else {
                ov.glass_blur_px.unwrap_or(default_blur_px) as f32
            };
            let blur_lbl = format!("{} px", blur_f.round() as u8);
            let slider_changed = ui
                .add_enabled_ui(!blur_disabled, |ui| {
                    themed_range_slider(
                        ui,
                        tp,
                        &mut blur_f,
                        0.0,
                        48.0,
                        1.0,
                        &blur_lbl,
                        tp.accent_secondary,
                    )
                })
                .inner;
            if !blur_disabled && slider_changed {
                ov.glass_blur_px = Some(blur_f.round().clamp(0.0, 48.0) as u8);
                changed = true;
            }
            if interactive_chip(
                ui,
                tp,
                "跟随主题默认",
                ov.glass_blur_px.is_none(),
                tp.accent_highlight,
            )
            .clicked()
            {
                if ov.glass_blur_px.is_some() {
                    ov.glass_blur_px = None;
                    changed = true;
                }
            }
        });
        ui.add_space(10.0);
        // 实时表面材质工艺样板预览（走完整 SdfSurfaceStyle + paint_surface_style_craft_overlay）
        {
            let sample_pal = effective_palette_for(state.draft_theme, &ov);
            let sample_surface = crate::theme::effective_surface_style(&sample_pal, &ov);
            let sample_blur_px = if matches!(
                sample_surface,
                SurfaceStyleOverride::Solid | SurfaceStyleOverride::TacticalHud
            ) {
                0u8
            } else {
                ov.glass_blur_px.unwrap_or_else(|| {
                    (sample_pal.glass_refraction / 0.06 * 48.0)
                        .round()
                        .clamp(0.0, 48.0) as u8
                })
            };
            let sample_style = SdfSurfaceStyle::from_theme_with_overrides(
                &sample_pal,
                &ov,
                None,
                None,
                Some(sample_pal.accent_primary),
                None,
                true,
                None,
            );
            let avail_w = ui.available_width().max(260.0);
            let (stage_rect, _) = ui.allocate_exact_size(vec2(avail_w, 72.0), Sense::hover());
            let p = ui.painter();
            // 预览底布：微妙主题双色斜光带，令磨砂/液态折射通透度与纯色素面瞬间可辨
            p.rect_filled(
                stage_rect,
                CornerRadius::same(10),
                palette::with_alpha(sample_pal.surface_0, 232),
            );
            p.rect_stroke(
                stage_rect,
                CornerRadius::same(10),
                Stroke::new(0.8_f32, palette::with_alpha(sample_pal.hairline, 120)),
                StrokeKind::Inside,
            );
            paint_radial_glow(
                p,
                pos2(stage_rect.left() + stage_rect.width() * 0.24, stage_rect.center().y),
                stage_rect.height() * 0.95,
                sample_pal.accent_primary,
                if sample_pal.is_light { 54 } else { 78 },
            );
            paint_radial_glow(
                p,
                pos2(stage_rect.right() - stage_rect.width() * 0.22, stage_rect.center().y),
                stage_rect.height() * 0.95,
                sample_pal.accent_secondary,
                if sample_pal.is_light { 46 } else { 70 },
            );

            let card_rect = stage_rect.shrink2(vec2(10.0, 6.0));
            soul_gfx::paint_sdf_surface(p, card_rect, &sample_style);
            crate::soul_gfx::stage_widgets::paint_surface_style_craft_overlay(
                p,
                card_rect,
                &sample_pal,
                sample_surface,
                elapsed,
            );

            let (craft_en, craft_desc) = match sample_surface {
                SurfaceStyleOverride::Glass => (
                    "Glass",
                    "16px 柔角 · L1 磨砂通透折射 · 细腻微噪点与顶棱白光",
                ),
                SurfaceStyleOverride::LiquidGlass => (
                    "LiquidGlass",
                    "20px 饱满圆角 · 强液态光学折射 · 双轨镜面流光与深悬浮影",
                ),
                SurfaceStyleOverride::Paper => (
                    "Paper",
                    "4px 书卷微角 · 0.75px 宋韵乌丝双框 · 宣纸纤维噪点与朱砂印",
                ),
                SurfaceStyleOverride::Chamfer => (
                    "Chamfer",
                    "非对称 45° 战术斜切 · 1.35px 战术边线 · L 形校准角标",
                ),
                SurfaceStyleOverride::Bookmark => (
                    "Bookmark",
                    "12px 温润纸感圆角 · 手账虚线针脚框 · 右上双色燕尾书签",
                ),
                SurfaceStyleOverride::DoubleRim => (
                    "DoubleRim",
                    "16px 圆角 · 3.5px 内缩极光双细线 · 双轨对角流光描边",
                ),
                SurfaceStyleOverride::Solid => (
                    "Solid",
                    "纯色实底极简平面 · 零模糊 · 零折射 · 零阴影 · 零噪点",
                ),
                SurfaceStyleOverride::TacticalHud => (
                    "TacticalHud",
                    "非对称切角 · 24px 微点阵 · 顶缘刻度标尺与四角准星 · 零模糊 0Hz",
                ),
            };
            let shape_badge = match sample_style.shape {
                soul_gfx::ClipShape::Chamfer45 { corners } => {
                    format!("45°斜切 {:.0}/{:.0}px", corners[0], corners[1])
                }
                soul_gfx::ClipShape::RoundedRect { radius } => format!("圆角 {:.0}px", radius),
                soul_gfx::ClipShape::Hexagon { .. } => "六边形".to_string(),
            };
            let optics_badge = if sample_style.blur_layer != BlurSourceLayer::None {
                format!("L1折射 · {}px", sample_blur_px)
            } else {
                format!("无模糊 · {}px", sample_blur_px)
            };
            let title_str = format!(
                "实时样板 · {} ({})",
                surface_override_label(sample_surface),
                craft_en
            );
            p.text(
                pos2(card_rect.left() + 14.0, card_rect.top() + 20.0),
                egui::Align2::LEFT_CENTER,
                title_str,
                FontId::new(scaled_px(type_scale::CAPTION), bold_family_for(ui.ctx())),
                sample_pal.text_primary,
            );
            p.text(
                pos2(card_rect.left() + 14.0, card_rect.bottom() - 16.0),
                egui::Align2::LEFT_CENTER,
                craft_desc,
                FontId::proportional(scaled_px(type_scale::CAPTION)),
                sample_pal.text_secondary,
            );
            let meta_str = format!(
                "{}  ·  {}  ·  边宽 {:.2}px",
                shape_badge, optics_badge, sample_style.border_width
            );
            p.text(
                pos2(card_rect.right() - 28.0, card_rect.top() + 20.0),
                egui::Align2::RIGHT_CENTER,
                meta_str,
                FontId::monospace(scaled_px(type_scale::CAPTION)),
                sample_pal.accent_primary,
            );
        }
        ui.add_space(10.0);

        // 轴 3：背景呈现模式 + 背景透明度
        ui.label(bold_text(
            "3. 背景呈现模式",
            type_scale::CAPTION,
            tp.text_primary,
        ));
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 5.0);
            const ALL_BACKDROPS: [BackdropMode; 4] = [
                BackdropMode::Image,
                BackdropMode::Ambient,
                BackdropMode::Minimal,
                BackdropMode::None,
            ];
            for mode in ALL_BACKDROPS {
                let active = ov.backdrop_mode == mode;
                if interactive_chip(ui, tp, backdrop_mode_label(mode), active, tp.accent_primary)
                    .clicked()
                {
                    ov.backdrop_mode = mode;
                    changed = true;
                }
            }
            ui.add_space(8.0);
            ui.label(
                RichText::new("背景透明度")
                    .size(type_scale::CAPTION)
                    .color(tp.text_secondary),
            );
            let mut pct_f = (ov.backdrop_opacity * 100.0).round().clamp(0.0, 100.0);
            let pct_lbl = format!("{}%", pct_f.round() as i32);
            if themed_range_slider(
                ui,
                tp,
                &mut pct_f,
                0.0,
                100.0,
                1.0,
                &pct_lbl,
                tp.accent_primary,
            ) {
                ov.backdrop_opacity = (pct_f / 100.0).clamp(0.0, 1.0);
                changed = true;
            }
        });
        ui.add_space(10.0);

        // 轴 4：全局动效节奏
        ui.label(bold_text(
            "4. 全局动效节奏",
            type_scale::CAPTION,
            tp.text_primary,
        ));
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 5.0);
            const ALL_MOTIONS: [MotionMode; 3] =
                [MotionMode::Full, MotionMode::Reduced, MotionMode::Off];
            for mode in ALL_MOTIONS {
                let active = ov.motion_mode == mode;
                if interactive_chip(ui, tp, motion_mode_label(mode), active, tp.accent_secondary)
                    .clicked()
                {
                    ov.motion_mode = mode;
                    changed = true;
                }
            }
        });
        ui.add_space(10.0);

        // 轴 5：排印字号缩放 + 舞台立绘联动
        ui.label(bold_text(
            "5. 排印字号缩放",
            type_scale::CAPTION,
            tp.text_primary,
        ));
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(10.0, 5.0);
            let mut scale_pct_f = (ov.font_scale * 100.0).round().clamp(85.0, 135.0);
            let scale_lbl = format!("{}%", scale_pct_f.round() as i32);
            if themed_range_slider(
                ui,
                tp,
                &mut scale_pct_f,
                85.0,
                135.0,
                1.0,
                &scale_lbl,
                tp.accent_primary,
            ) {
                ov.font_scale = (scale_pct_f / 100.0).clamp(0.85, 1.35);
                changed = true;
            }
            if (ov.font_scale - 1.0).abs() > 1e-3
                && interactive_chip(ui, tp, "100%", false, tp.accent_highlight).clicked()
            {
                ov.font_scale = 1.0;
                changed = true;
            }
            if toggle_pill_switch(
                ui,
                &mut ov.sync_avatar_on_theme_change,
                "切换主题时自动联动舞台立绘",
                tp.accent_primary,
            )
            .changed()
            {
                changed = true;
            }
        });
    });

    if changed {
        let clean = ov.sanitized();
        state.enter_preview(state.draft_theme, clean.clone());
        out.action = Some(ThemeCenterAction::Preview {
            theme: state.draft_theme,
            overrides: clean,
        });
    }
}

fn render_filter_and_search_bar(
    ui: &mut Ui,
    state: &mut ThemeCenterState,
    tp: &ThemePalette,
    elapsed: f32,
) {
    let slot = ui.painter().add(Shape::Noop);
    let inner = Frame::NONE
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                for tab in ThemeFilterTab::ALL {
                    let active = state.filter == tab;
                    if interactive_chip(ui, tp, tab.label_zh(), active, tp.accent_primary).clicked()
                    {
                        state.filter = tab;
                    }
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if !state.search_query.is_empty()
                        && interactive_chip(ui, tp, "清空", false, tp.semantic_warn).clicked()
                    {
                        state.search_query.clear();
                    }
                    let search_w = ui.available_width().clamp(160.0, 260.0);
                    Frame::NONE
                        .fill(tp.bg_input)
                        .stroke(Stroke::new(1.0_f32, tp.hairline))
                        .corner_radius(CornerRadius::same(if tp.use_chamfer { 3 } else { 8 }))
                        .inner_margin(Margin::symmetric(9, 4))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let (ir, _) =
                                    ui.allocate_exact_size(vec2(13.0, 13.0), Sense::hover());
                                paint_icon(
                                    ui.painter(),
                                    ir.center(),
                                    12.0,
                                    IconKind::SearchEcho,
                                    tp.text_muted,
                                    elapsed,
                                );
                                ui.add(
                                    TextEdit::singleline(&mut state.search_query)
                                        .frame(false)
                                        .desired_width((search_w - 30.0).max(110.0))
                                        .hint_text("搜索主题名 / 编号 / 标识 / 风格..."),
                                );
                            });
                        });
                });
            });
        });

    let rect = inner.response.rect;
    let ov = crate::theme::active_theme_overrides();
    let eff_surface = crate::theme::effective_surface_style(tp, &ov);
    let st = SdfSurfaceStyle::from_theme_with_overrides(
        tp,
        &ov,
        None,
        Some(tp.bg_glass_strong),
        Some(tp.accent_primary),
        None,
        false,
        None,
    );
    soul_gfx::paint_sdf_surface_into_slot(ui.painter(), slot, rect, &st);
    crate::soul_gfx::stage_widgets::paint_surface_style_craft_overlay(
        ui.painter(),
        rect,
        tp,
        eff_surface,
        elapsed,
    );
}

fn render_flagship_gallery_grid(
    ui: &mut Ui,
    state: &mut ThemeCenterState,
    tp: &ThemePalette,
    assets: &mut Option<ThemeCenterAssets<'_>>,
    elapsed: f32,
    out: &mut ThemeCenterOutput,
) {
    let mut themes = state.filtered_themes();
    // Presentation order only. Persisted slot indices stay stable.
    themes.sort_by_key(|id| *id != ThemeId::default());
    if themes.is_empty() {
        themed_sdf_section(ui, tp, tp.semantic_warn, 18, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("未匹配到符合条件的主题，可清空检索词查看全部旗舰主题。")
                        .size(type_scale::BODY)
                        .color(tp.text_secondary),
                );
                if interactive_chip(ui, tp, "清空", false, tp.accent_primary).clicked() {
                    state.search_query.clear();
                    state.filter = ThemeFilterTab::All;
                }
            });
        });
        return;
    }

    let avail_w = ui.available_width().max(320.0);
    let cols = if avail_w >= 960.0 {
        3usize
    } else if avail_w >= 580.0 {
        2usize
    } else {
        1usize
    };
    let gap = 12.0_f32;
    let card_w = ((avail_w - gap * (cols as f32 - 1.0)) / cols as f32).max(240.0);

    for row in themes.chunks(cols) {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for &tid in row {
                ui.allocate_ui_with_layout(vec2(card_w, 0.0), Layout::top_down(Align::Min), |ui| {
                    render_theme_gallery_card(ui, state, tid, card_w, assets, elapsed, out);
                });
            }
        });
        ui.add_space(12.0);
    }
}

/// 按 P3R 角色 ID 与优先画风（Style 2 为 3200×1800 / Style 1 为 1600×2400）匹配本机壁纸条目，
/// 自动兼容 `"gpt"` <-> `"chatgpt"` 目录标识。
fn find_p3r_wallpaper_for_cast<'a>(
    catalog: Option<&'a P3rWallpaperCatalog>,
    cast_id: &str,
    preferred_style: P3rWallpaperStyle,
) -> Option<&'a P3rWallpaperEntry> {
    let cat = catalog?;
    let matches_char = |e: &P3rWallpaperEntry| -> bool {
        e.character_id.eq_ignore_ascii_case(cast_id)
            || (cast_id == "gpt" && e.character_id.eq_ignore_ascii_case("chatgpt"))
            || normalize_p3r_cast_id(e.character_id) == Some(cast_id)
    };
    cat.entries()
        .iter()
        .find(|e| matches_char(e) && e.style == preferred_style)
        .or_else(|| cat.entries().iter().find(|e| matches_char(e)))
}

/// 严格按 P3R 角色 ID 与指定画风匹配本机高清壁纸条目（不做跨画风回退）。
fn find_p3r_wallpaper_exact_style<'a>(
    catalog: Option<&'a P3rWallpaperCatalog>,
    cast_id: &str,
    style: P3rWallpaperStyle,
) -> Option<&'a P3rWallpaperEntry> {
    let cat = catalog?;
    cat.entries().iter().find(|e| {
        e.style == style
            && (e.character_id.eq_ignore_ascii_case(cast_id)
                || (cast_id == "gpt" && e.character_id.eq_ignore_ascii_case("chatgpt"))
                || normalize_p3r_cast_id(e.character_id) == Some(cast_id))
    })
}

/// 将任意 P3R 角色标识解析为 `P3R_CAST_THEMES` 中的 `0..9` 下标。
fn p3r_cast_index(cast_id: &str) -> Option<usize> {
    let norm = normalize_p3r_cast_id(cast_id)?;
    P3R_CAST_THEMES.iter().position(|s| s.id == norm)
}

/// 从 `ThemeOverrides`（优先 `p3r_cast_id`，其次 `p3r_wallpaper_slug` 前缀）推断 `0..9` 下标。
fn p3r_cast_index_from_overrides(ov: &ThemeOverrides) -> Option<usize> {
    if let Some(ref cid) = ov.p3r_cast_id {
        if let Some(idx) = p3r_cast_index(cid) {
            return Some(idx);
        }
    }
    if let Some(ref slug) = ov.p3r_wallpaper_slug {
        let prefix = slug.split('_').next().unwrap_or(slug.as_str());
        if let Some(idx) = p3r_cast_index(prefix) {
            return Some(idx);
        }
    }
    None
}

/// 从 `p3r_wallpaper_slug` 后缀（`_s1` / `_s2`）推断画风。
fn p3r_style_from_overrides(ov: &ThemeOverrides) -> Option<P3rWallpaperStyle> {
    let slug = ov
        .p3r_wallpaper_slug
        .as_deref()?
        .trim()
        .to_ascii_lowercase();
    if slug.ends_with("_s1") {
        Some(P3rWallpaperStyle::Portrait)
    } else if slug.ends_with("_s2") {
        Some(P3rWallpaperStyle::AllOut)
    } else {
        None
    }
}

/// 返回九位 P3R 角色的主机级展示名与英文战术副标（零 Emoji、零易乱码符号）。
fn p3r_cast_display_meta(spec: &P3rCastThemeSpec) -> (&'static str, &'static str) {
    match spec.id {
        "gemini" => ("Gemini 哈基米", "GEMINI // STAR"),
        "deepseek" => ("DeepSeek 鲸禾", "DEEPSEEK // WHALE"),
        "gpt" => ("ChatGPT 白龙前辈", "CHATGPT // JUSTICE"),
        "claude" => ("Claude 小C", "CLAUDE // MAGICIAN"),
        "kimi" => ("Kimi 月之暗面", "KIMI // MOONSHOT"),
        "qwen" => ("Qwen 千问", "QWEN // PRIESTESS"),
        "minimax" => ("MiniMax 海螺娘", "MINIMAX // EMPRESS"),
        "grok" => ("Grok Ani", "GROK // FOOL"),
        "glm" => ("GLM Z狐娘", "GLM // CHARIOT"),
        _ => (spec.name_zh, spec.en),
    }
}

/// 格式化单张壁纸文件体积为紧凑微标（如 `4.2M` 或 `4.2 MB`）。
fn format_wallpaper_size(bytes: u64, compact: bool) -> String {
    let mb = bytes as f64 / (1024.0 * 1024.0);
    if compact {
        format!("{mb:.1}M")
    } else {
        format!("{mb:.1} MB")
    }
}

/// 统一构造切换某位 P3R 角色 + 指定画风后的 `ThemeOverrides`。
fn build_p3r_stage_overrides(
    base: &ThemeOverrides,
    spec: &P3rCastThemeSpec,
    catalog: Option<&P3rWallpaperCatalog>,
    style: P3rWallpaperStyle,
) -> ThemeOverrides {
    let mut next_ov = base.clone();
    next_ov.p3r_cast_id = Some(spec.id.to_string());
    next_ov.palette_theme_id = None;
    if let Some(entry) = find_p3r_wallpaper_for_cast(catalog, spec.id, style) {
        next_ov.p3r_wallpaper_slug = Some(entry.slug.clone());
        next_ov.backdrop_mode = BackdropMode::Image;
    } else {
        next_ov.p3r_wallpaper_slug = None;
    }
    next_ov.sanitized()
}

/// 触发 P3R 黄金双栏舞台的实时试穿 + 280ms 对角线斜切转场。
fn trigger_p3r_stage_preview(
    state: &mut ThemeCenterState,
    catalog: Option<&P3rWallpaperCatalog>,
    idx: usize,
    style: P3rWallpaperStyle,
    elapsed: f32,
    out: &mut ThemeCenterOutput,
) {
    if state.low_power_lite_mode {
        state.set_feedback("请先退出纯白极简模式再试穿", false, elapsed);
        return;
    }
    let clamped = idx.min(P3R_CAST_THEMES.len() - 1);
    state.p3r_selected_idx = clamped;
    state.p3r_style_filter = style;
    let spec = &P3R_CAST_THEMES[clamped];
    let clean = build_p3r_stage_overrides(&state.draft_overrides, spec, catalog, style);
    state.enter_preview(ThemeId::P3rReload, clean.clone());
    state.p3r_slash_wipe_until = Some(elapsed + p3r_wipe_duration(crate::theme::active_motion_mode()));
    out.action = Some(ThemeCenterAction::Preview {
        theme: ThemeId::P3rReload,
        overrides: clean,
    });
}

/// 触发 P3R 黄金双栏舞台的一键应用并持久化保存 + 280ms 斜切转场。
fn trigger_p3r_stage_apply(
    state: &mut ThemeCenterState,
    catalog: Option<&P3rWallpaperCatalog>,
    idx: usize,
    style: P3rWallpaperStyle,
    elapsed: f32,
    out: &mut ThemeCenterOutput,
) {
    if state.low_power_lite_mode {
        state.set_feedback("请先退出纯白极简模式再试穿", false, elapsed);
        return;
    }
    let clamped = idx.min(P3R_CAST_THEMES.len() - 1);
    state.p3r_selected_idx = clamped;
    state.p3r_style_filter = style;
    let spec = &P3R_CAST_THEMES[clamped];
    let (display_zh, _) = p3r_cast_display_meta(spec);
    let clean = build_p3r_stage_overrides(&state.draft_overrides, spec, catalog, style);
    state.draft_overrides = clean;
    let (saved_t, saved_ov) = state.select_builtin_and_commit(ThemeId::P3rReload);
    state.p3r_slash_wipe_until = Some(elapsed + p3r_wipe_duration(crate::theme::active_motion_mode()));
    let style_zh = match style {
        P3rWallpaperStyle::AllOut => "16:9 总攻击风",
        P3rWallpaperStyle::Portrait => "2:3 负空间立绘",
    };
    state.set_feedback(
        format!("已设为当前壁纸：{} {} · {}", spec.num, display_zh, style_zh),
        true,
        elapsed,
    );
    out.action = Some(ThemeCenterAction::ApplyAndSave {
        theme: saved_t,
        overrides: saved_ov,
    });
}

/// 在快捷键胶囊内用纯矢量绘出迷你上下方向小三角（视觉直观且 100% 规避 Unicode 箭头豆腐块）。
fn paint_p3r_up_down_keycap(painter: &Painter, rect: Rect, color: Color32) {
    let cx_up = rect.left() + rect.width() * 0.30;
    let cx_dn = rect.left() + rect.width() * 0.72;
    let cy = rect.center().y;
    let half_w = 3.2_f32;
    let half_h = 3.4_f32;
    painter.add(Shape::convex_polygon(
        vec![
            pos2(cx_up, cy - half_h),
            pos2(cx_up - half_w, cy + half_h),
            pos2(cx_up + half_w, cy + half_h),
        ],
        color,
        Stroke::NONE,
    ));
    painter.add(Shape::convex_polygon(
        vec![
            pos2(cx_dn, cy + half_h),
            pos2(cx_dn - half_w, cy - half_h),
            pos2(cx_dn + half_w, cy - half_h),
        ],
        color,
        Stroke::NONE,
    ));
}

/// 绘出角色专属 P3R 丝网斜切海报渐变底（用于无本地壁纸包或解码首帧占位）。
fn paint_p3r_stage_fallback_poster(
    painter: &Painter,
    rect: Rect,
    spec: &P3rCastThemeSpec,
    cast_pal: &ThemePalette,
    ctx: &egui::Context,
) {
    let clipped = painter.with_clip_rect(rect);
    clipped.rect_filled(rect, CornerRadius::ZERO, cast_pal.surface_0);

    let w = rect.width();
    let h = rect.height();
    let slant = h * 0.38;

    // 右侧大斜切角色主题色域
    clipped.add(Shape::convex_polygon(
        vec![
            pos2(rect.left() + w * 0.54, rect.top()),
            pos2(rect.right(), rect.top()),
            pos2(rect.right(), rect.bottom()),
            pos2(rect.left() + w * 0.54 - slant, rect.bottom()),
        ],
        palette::with_alpha(spec.accent_primary, if cast_pal.is_light { 36 } else { 44 }),
        Stroke::NONE,
    ));

    // 中锋绯红/印章斜切刃光带
    clipped.add(Shape::convex_polygon(
        vec![
            pos2(rect.left() + w * 0.48, rect.top()),
            pos2(rect.left() + w * 0.515, rect.top()),
            pos2(rect.left() + w * 0.515 - slant, rect.bottom()),
            pos2(rect.left() + w * 0.48 - slant, rect.bottom()),
        ],
        palette::with_alpha(spec.seal, 165),
        Stroke::NONE,
    ));

    // 柔焦角色辉光
    paint_radial_glow(
        &clipped,
        pos2(rect.left() + w * 0.24, rect.center().y),
        (h * 0.42).max(80.0),
        spec.accent_secondary,
        if cast_pal.is_light { 42 } else { 58 },
    );
    paint_radial_glow(
        &clipped,
        pos2(rect.right() - w * 0.22, rect.top() + h * 0.34),
        (h * 0.38).max(72.0),
        spec.accent_primary,
        if cast_pal.is_light { 36 } else { 50 },
    );

    // 左上角超大主机级编号水印
    clipped.text(
        pos2(rect.left() + 24.0, rect.top() + 18.0),
        egui::Align2::LEFT_TOP,
        spec.num,
        FontId::new(64.0, bold_family_for(ctx)),
        palette::with_alpha(spec.accent_primary, if cast_pal.is_light { 58 } else { 68 }),
    );
    clipped.text(
        pos2(rect.left() + 28.0, rect.top() + 86.0),
        egui::Align2::LEFT_TOP,
        spec.arcana,
        FontId::monospace(12.0),
        palette::with_alpha(cast_pal.text_secondary, 185),
    );
}

/// 方案 A · 主机级黄金双栏舞台：唯一的 P3R 18 张高清双画风壁纸速切总控区（放置于 `Flagship11` 核心焦点位）。
fn render_p3r_gold_stage_section(
    ui: &mut Ui,
    state: &mut ThemeCenterState,
    tp: &ThemePalette,
    assets: &mut Option<ThemeCenterAssets<'_>>,
    elapsed: f32,
    out: &mut ThemeCenterOutput,
) {
    state.p3r_selected_idx = state.p3r_selected_idx.min(P3R_CAST_THEMES.len() - 1);

    let catalog_ref: Option<&P3rWallpaperCatalog> = assets.as_ref().and_then(|a| a.p3r_catalog);
    let allout_count = catalog_ref
        .map(|c| {
            c.entries()
                .iter()
                .filter(|e| e.style == P3rWallpaperStyle::AllOut)
                .count()
        })
        .unwrap_or(0);
    let portrait_count = catalog_ref
        .map(|c| {
            c.entries()
                .iter()
                .filter(|e| e.style == P3rWallpaperStyle::Portrait)
                .count()
        })
        .unwrap_or(0);

    let active_spec = &P3R_CAST_THEMES[state.p3r_selected_idx];
    let p3r_base_pal = ThemeId::P3rReload.palette();
    let stage_accent = if state.draft_theme == ThemeId::P3rReload {
        active_spec.accent_primary
    } else {
        p3r_base_pal.accent_primary
    };

    themed_sdf_section(ui, tp, stage_accent, 14, |ui| {
        // 2. 顶部战术控制条（标题 + 当前生效胶囊 + 双风分段胶囊 + 轻操作钮）
        render_p3r_stage_top_bar(
            ui,
            state,
            tp,
            catalog_ref,
            allout_count,
            portrait_count,
            elapsed,
            out,
        );

        ui.add_space(10.0);

        // 3. 主体黄金双栏舞台（宽屏 >= 820px：左 28% 紧凑九人列 + 右 72% 实时高清大舞台，定高 504px 零滚屏；窄屏自动退让堆叠）
        let avail_w = ui.available_width().max(320.0);
        let side_by_side = avail_w >= 820.0;
        const STAGE_H: f32 = 504.0;

        if side_by_side {
            let gap = 12.0_f32;
            let left_w = (avail_w * 0.28).clamp(240.0, 280.0);
            let right_w = (avail_w - left_w - gap).max(360.0);

            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                ui.allocate_ui_with_layout(
                    vec2(left_w, STAGE_H),
                    Layout::top_down(Align::Min),
                    |ui| {
                        render_p3r_cast_list_column(
                            ui, state, tp, assets, left_w, STAGE_H, elapsed, out,
                        );
                    },
                );
                ui.allocate_ui_with_layout(
                    vec2(right_w, STAGE_H),
                    Layout::top_down(Align::Min),
                    |ui| {
                        render_p3r_live_stage_preview(
                            ui, state, tp, assets, right_w, STAGE_H, elapsed, out,
                        );
                    },
                );
            });
        } else {
            // 窄屏响应式自动退让：上方实时大舞台 + 下方 3 列九角色紧凑选择栏，零横向裁切
            let narrow_stage_h = 440.0_f32;
            render_p3r_live_stage_preview(
                ui,
                state,
                tp,
                assets,
                avail_w,
                narrow_stage_h,
                elapsed,
                out,
            );
            ui.add_space(10.0);
            render_p3r_cast_grid_compact(ui, state, tp, assets, avail_w, elapsed, out);
        }
    });
}

/// 顶部战术控制条：标题、生效状态胶囊、一体化双风分段胶囊与快捷轻钮。
#[allow(clippy::too_many_arguments)]
fn render_p3r_stage_top_bar(
    ui: &mut Ui,
    state: &mut ThemeCenterState,
    tp: &ThemePalette,
    catalog: Option<&P3rWallpaperCatalog>,
    allout_count: usize,
    portrait_count: usize,
    elapsed: f32,
    out: &mut ThemeCenterOutput,
) {
    let p3r_pal = ThemeId::P3rReload.palette();
    let p3r_cyan = p3r_pal.accent_primary;
    let p3r_crimson = p3r_pal.decor_seal;

    let selected_spec = &P3R_CAST_THEMES[state.p3r_selected_idx];
    let (sel_name_zh, _) = p3r_cast_display_meta(selected_spec);
    let active_style_short = match state.p3r_style_filter {
        P3rWallpaperStyle::AllOut => "16:9 总攻击风",
        P3rWallpaperStyle::Portrait => "2:3 负空间立绘",
    };

    let endfield_slug = crate::ui_assets::P3R_ENDFIELD_SLUG;
    let is_endfield_p3r_active = state.draft_theme == ThemeId::P3rReload
        && state
            .draft_overrides
            .p3r_wallpaper_slug
            .as_deref()
            .is_some_and(|s| s.eq_ignore_ascii_case(endfield_slug));

    let (status_label, status_col) = if is_endfield_p3r_active {
        (
            "当前生效：终末纪元 · P3R 专属壁纸".to_string(),
            Color32::from_rgb(0xF5, 0xD8, 0x00),
        )
    } else if state.draft_theme == ThemeId::P3rReload {
        if let Some(ref cid) = state.draft_overrides.p3r_cast_id {
            if let Some(spec) = p3r_cast_spec(cid) {
                let (nm, _) = p3r_cast_display_meta(spec);
                let style_txt = p3r_style_from_overrides(&state.draft_overrides)
                    .map(|st| match st {
                        P3rWallpaperStyle::AllOut => "16:9 总攻击风",
                        P3rWallpaperStyle::Portrait => "2:3 负空间立绘",
                    })
                    .unwrap_or(active_style_short);
                (
                    format!("当前生效：{} {} · {}", spec.num, nm, style_txt),
                    spec.accent_primary,
                )
            } else {
                (
                    format!("当前生效：P3R 默认 · {active_style_short}"),
                    p3r_cyan,
                )
            }
        } else {
            (
                format!("当前生效：P3R 默认 · {active_style_short}"),
                p3r_cyan,
            )
        }
    } else {
        (
            format!(
                "舞台聚焦：{} {} · {}",
                selected_spec.num, sel_name_zh, active_style_short
            ),
            selected_spec.accent_primary,
        )
    };

    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
        let (ir, _) = ui.allocate_exact_size(vec2(17.0, 17.0), Sense::hover());
        paint_icon(
            ui.painter(),
            ir.center(),
            15.5,
            IconKind::Sparkles,
            selected_spec.accent_primary,
            elapsed,
        );
        ui.label(bold_text(
            "P3R 18 张高清双画风壁纸速切",
            type_scale::SUBTITLE,
            tp.text_primary,
        ));
        semantic_badge(ui, tp, &status_label, status_col);
    });
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 5.0);

        // 一体化双风分段胶囊：`16:9 总攻击风 (N)` | `2:3 负空间立绘 (N)`
        Frame::NONE
            .fill(palette::with_alpha(
                tp.surface_0,
                if tp.is_light { 235 } else { 220 },
            ))
            .stroke(Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 210)))
            .corner_radius(CornerRadius::same(if tp.use_chamfer { 3 } else { 9 }))
            .inner_margin(Margin::symmetric(3, 3))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 3.0;
                    let portrait_lbl = format!("2:3 负空间立绘 ({portrait_count})");
                    let allout_lbl = format!("16:9 总攻击风 ({allout_count})");
                    if interactive_chip(
                        ui,
                        tp,
                        &allout_lbl,
                        state.p3r_style_filter == P3rWallpaperStyle::AllOut,
                        p3r_cyan,
                    )
                    .on_hover_text("切换至 16:9 总攻击终结技画风 · 3200×1800")
                    .clicked()
                    {
                        trigger_p3r_stage_preview(
                            state,
                            catalog,
                            state.p3r_selected_idx,
                            P3rWallpaperStyle::AllOut,
                            elapsed,
                            out,
                        );
                    }
                    if interactive_chip(
                        ui,
                        tp,
                        &portrait_lbl,
                        state.p3r_style_filter == P3rWallpaperStyle::Portrait,
                        p3r_crimson,
                    )
                    .on_hover_text("切换至 2:3 负空间全身立绘 · 1600×2400")
                    .clicked()
                    {
                        trigger_p3r_stage_preview(
                            state,
                            catalog,
                            state.p3r_selected_idx,
                            P3rWallpaperStyle::Portrait,
                            elapsed,
                            out,
                        );
                    }
                });
            });

        // 轻钮 1：切换同角色双风
        if interactive_chip(ui, tp, "切换同角色双风", false, p3r_cyan)
            .on_hover_text("保持当前角色不变，在 16:9 总攻击风与 2:3 负空间立绘间秒切 (Tab)")
            .clicked()
        {
            let next_style = state.toggle_p3r_style_filter();
            trigger_p3r_stage_preview(
                state,
                catalog,
                state.p3r_selected_idx,
                next_style,
                elapsed,
                out,
            );
        }

        // 轻钮 2：随机
        if interactive_chip(ui, tp, "随机", false, selected_spec.accent_secondary)
            .on_hover_text("随机抽取另一位 P3R 角色并秒切主题色板与高清壁纸")
            .clicked()
        {
            let seed = ((elapsed * 1000.0) as usize).wrapping_mul(2654435761)
                ^ (state.p3r_selected_idx.wrapping_mul(17) + 5);
            let mut next_idx = seed % P3R_CAST_THEMES.len();
            if next_idx == state.p3r_selected_idx {
                next_idx = (next_idx + 1) % P3R_CAST_THEMES.len();
            }
            trigger_p3r_stage_preview(
                state,
                catalog,
                next_idx,
                state.p3r_style_filter,
                elapsed,
                out,
            );
        }

        // 特约芯片：终末纪元 · P3R 专属壁纸一键选用
        let endfield_amber = Color32::from_rgb(0xF5, 0xD8, 0x00);
        if interactive_chip(ui, tp, "终末纪元 P3R", is_endfield_p3r_active, endfield_amber)
            .on_hover_text("选用终末纪元 · P3R 专属壁纸（endfield_s2）作为当前 P3R 舞台背景")
            .clicked()
        {
            let mut next_ov = state.draft_overrides.clone();
            next_ov.p3r_wallpaper_slug = Some(endfield_slug.to_string());
            next_ov.backdrop_mode = BackdropMode::Image;
            let clean = next_ov.sanitized();
            state.p3r_style_filter = P3rWallpaperStyle::AllOut;
            state.enter_preview(ThemeId::P3rReload, clean.clone());
            state.p3r_slash_wipe_until = Some(elapsed + p3r_wipe_duration(crate::theme::active_motion_mode()));
            state.set_feedback("已切换至终末纪元 · P3R 专属壁纸", true, elapsed);
            out.action = Some(ThemeCenterAction::Preview {
                theme: ThemeId::P3rReload,
                overrides: clean,
            });
        }

        // 轻钮 3：还原默认
        if interactive_chip(ui, tp, "还原默认", false, tp.semantic_warn)
            .on_hover_text("清除 P3R 角色定制色板与壁纸，恢复默认 P3R Reload 配置")
            .clicked()
        {
            let mut next_ov = state.draft_overrides.clone();
            next_ov.p3r_cast_id = None;
            next_ov.p3r_wallpaper_slug = None;
            let clean = next_ov.sanitized();
            state.enter_preview(ThemeId::P3rReload, clean.clone());
            state.p3r_slash_wipe_until = Some(elapsed + p3r_wipe_duration(crate::theme::active_motion_mode()));
            state.set_feedback("已还原 P3R 默认配色与默认背景", true, elapsed);
            out.action = Some(ThemeCenterAction::Preview {
                theme: ThemeId::P3rReload,
                overrides: clean,
            });
        }
    });
}

/// 左侧 28%（240..280px）九角色紧凑战术列表：9 行一屏完整展示，零垂直滚屏。
#[allow(clippy::too_many_arguments)]
fn render_p3r_cast_list_column(
    ui: &mut Ui,
    state: &mut ThemeCenterState,
    tp: &ThemePalette,
    assets: &mut Option<ThemeCenterAssets<'_>>,
    col_w: f32,
    total_h: f32,
    elapsed: f32,
    out: &mut ThemeCenterOutput,
) {
    let inner_pad = 6.0_f32;
    let list_w = (col_w - inner_pad * 2.0).max(200.0);
    // 9 行 + 8 处 5.5px 间距 + 上下 6px 内边距 = 9 * 49.7 + 44 + 12 ≈ 503.3px，精准齐平 504px 大舞台
    let row_gap = 5.5_f32;
    let row_h = ((total_h - inner_pad * 2.0 - row_gap * 8.0) / 9.0).clamp(46.0, 50.0);

    Frame::NONE
        .fill(palette::with_alpha(
            tp.surface_1,
            if tp.is_light { 232 } else { 205 },
        ))
        .stroke(Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 195)))
        .corner_radius(CornerRadius::same(if tp.use_chamfer { 3 } else { 10 }))
        .inner_margin(Margin::same(inner_pad as i8))
        .show(ui, |ui| {
            ui.set_width(list_w);
            ui.set_min_height((total_h - inner_pad * 2.0).max(400.0));
            ui.spacing_mut().item_spacing.y = row_gap;

            for (idx, spec) in P3R_CAST_THEMES.iter().enumerate() {
                render_p3r_cast_list_row(
                    ui, state, tp, assets, idx, spec, list_w, row_h, elapsed, out,
                );
            }
        });
}

/// 窄屏退让时底部 3 列紧凑角色网格（保证 9 角色依然紧凑易点、无横向裁切）。
#[allow(clippy::too_many_arguments)]
fn render_p3r_cast_grid_compact(
    ui: &mut Ui,
    state: &mut ThemeCenterState,
    tp: &ThemePalette,
    assets: &mut Option<ThemeCenterAssets<'_>>,
    avail_w: f32,
    elapsed: f32,
    out: &mut ThemeCenterOutput,
) {
    let cols = if avail_w >= 640.0 {
        3usize
    } else if avail_w >= 430.0 {
        2usize
    } else {
        1usize
    };
    let gap = 8.0_f32;
    let cell_w = ((avail_w - gap * (cols as f32 - 1.0)) / cols as f32).max(180.0);
    let row_h = 48.0_f32;

    for (row_idx, chunk) in P3R_CAST_THEMES.chunks(cols).enumerate() {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for (c, spec) in chunk.iter().enumerate() {
                let idx = row_idx * cols + c;
                render_p3r_cast_list_row(
                    ui, state, tp, assets, idx, spec, cell_w, row_h, elapsed, out,
                );
            }
        });
        ui.add_space(6.0);
    }
}

/// 单条紧凑战术角色行（46..50px 定高）：左侧 3.5px 竖色标 + 序号 + 迷你方角缩略图 + 中英双行 + 右侧大小/生效中/浅色极性点。
#[allow(clippy::too_many_arguments)]
fn render_p3r_cast_list_row(
    ui: &mut Ui,
    state: &mut ThemeCenterState,
    tp: &ThemePalette,
    assets: &mut Option<ThemeCenterAssets<'_>>,
    idx: usize,
    spec: &P3rCastThemeSpec,
    row_w: f32,
    row_h: f32,
    elapsed: f32,
    out: &mut ThemeCenterOutput,
) {
    let is_selected = idx == state.p3r_selected_idx;
    let is_applied = state.draft_theme == ThemeId::P3rReload
        && state
            .draft_overrides
            .p3r_cast_id
            .as_deref()
            .is_some_and(|c| c == spec.id);

    let matched_wp: Option<P3rWallpaperEntry> = assets
        .as_ref()
        .and_then(|a| a.p3r_catalog)
        .and_then(|cat| find_p3r_wallpaper_for_cast(Some(cat), spec.id, state.p3r_style_filter))
        .cloned();

    let (row_rect, resp) = ui.allocate_exact_size(vec2(row_w, row_h), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    if ui.is_rect_visible(row_rect) {
        let p = ui.painter();
        let clipped = p.with_clip_rect(row_rect);
        let cr = CornerRadius::same(if tp.use_chamfer { 2 } else { 7 });

        // 行底色与选中辉光
        let bg = if is_selected {
            palette::mix_color(
                tp.surface_2,
                spec.accent_primary,
                if tp.is_light { 0.14 } else { 0.21 },
                244,
            )
        } else if resp.hovered() {
            palette::mix_color(
                tp.surface_2,
                spec.accent_primary,
                if tp.is_light { 0.08 } else { 0.11 },
                232,
            )
        } else {
            palette::with_alpha(tp.surface_2, if tp.is_light { 168 } else { 132 })
        };
        clipped.rect_filled(row_rect, cr, bg);

        if is_selected {
            paint_radial_glow(
                &clipped,
                pos2(row_rect.left() + 26.0, row_rect.center().y),
                44.0,
                spec.accent_primary,
                if tp.is_light { 26 } else { 42 },
            );
        }

        let border_col = if is_selected {
            spec.accent_primary
        } else if resp.hovered() {
            palette::with_alpha(spec.accent_primary, 145)
        } else {
            palette::with_alpha(tp.hairline, 140)
        };
        clipped.rect_stroke(
            row_rect,
            cr,
            Stroke::new(if is_selected { 1.4_f32 } else { 0.8_f32 }, border_col),
            StrokeKind::Inside,
        );

        // 1. 左侧 3.5px 角色 accent_primary 竖色标
        let bar_rect = Rect::from_min_max(
            pos2(row_rect.left(), row_rect.top() + 3.0),
            pos2(row_rect.left() + 3.5, row_rect.bottom() - 3.0),
        );
        clipped.rect_filled(
            bar_rect,
            CornerRadius::same(1),
            palette::with_alpha(spec.accent_primary, if is_selected { 255 } else { 185 }),
        );

        // 2. 等宽序号 01..09
        let num_x = row_rect.left() + 10.0;
        clipped.text(
            pos2(num_x, row_rect.center().y),
            egui::Align2::LEFT_CENTER,
            spec.num,
            FontId::monospace(12.0),
            if is_selected {
                spec.accent_primary
            } else {
                tp.text_muted
            },
        );

        // 3. 迷你方角头像 / 色块缩略图（30x30px）
        let thumb_sz = 30.0_f32;
        let thumb_rect = Rect::from_center_size(
            pos2(row_rect.left() + 46.0, row_rect.center().y),
            vec2(thumb_sz, thumb_sz),
        );
        let thumb_cr = CornerRadius::same(if tp.use_chamfer { 2 } else { 5 });
        clipped.rect_filled(thumb_rect, thumb_cr, spec.surface_0);

        let thumb_tex = matched_wp.as_ref().and_then(|entry| {
            assets.as_mut().and_then(|a| {
                a.tex_cache
                    .load_p3r_wallpaper_thumbnail(ui.ctx(), entry, 128)
            })
        });
        if let Some((tex_id, sz)) = thumb_tex {
            let uv = compute_cover_uv(thumb_rect, sz, 0.5, 0.25);
            paint_rounded_image(
                &clipped,
                thumb_rect,
                tex_id,
                uv,
                if tp.use_chamfer { 2.0 } else { 5.0 },
                Color32::WHITE,
            );
        } else {
            // 无图时绘制精致双色斜切色板徽章
            let thumb_clip = clipped.with_clip_rect(thumb_rect);
            thumb_clip.add(Shape::convex_polygon(
                vec![
                    pos2(thumb_rect.left() + thumb_sz * 0.45, thumb_rect.top()),
                    thumb_rect.right_top(),
                    thumb_rect.right_bottom(),
                    pos2(thumb_rect.left() + thumb_sz * 0.15, thumb_rect.bottom()),
                ],
                spec.accent_primary,
                Stroke::NONE,
            ));
            thumb_clip.line_segment(
                [
                    pos2(thumb_rect.left() + thumb_sz * 0.42, thumb_rect.top()),
                    pos2(thumb_rect.left() + thumb_sz * 0.12, thumb_rect.bottom()),
                ],
                Stroke::new(2.0_f32, spec.seal),
            );
        }
        clipped.rect_stroke(
            thumb_rect,
            thumb_cr,
            Stroke::new(
                0.9_f32,
                if is_selected {
                    spec.accent_primary
                } else {
                    palette::with_alpha(spec.accent_primary, 130)
                },
            ),
            StrokeKind::Inside,
        );

        // 4. 右侧指示区（生效中青绿微标 / 文件体积 + 浅色极性光点）
        let right_reserve = if is_applied { 54.0 } else { 44.0 };
        let right_anchor_x = row_rect.right() - 8.0;

        if is_applied {
            let badge_rect = Rect::from_center_size(
                pos2(right_anchor_x - 22.0, row_rect.center().y),
                vec2(44.0, 18.0),
            );
            clipped.rect_filled(
                badge_rect,
                CornerRadius::same(4),
                palette::with_alpha(tp.semantic_ok, if tp.is_light { 34 } else { 44 }),
            );
            clipped.rect_stroke(
                badge_rect,
                CornerRadius::same(4),
                Stroke::new(0.9_f32, palette::with_alpha(tp.semantic_ok, 185)),
                StrokeKind::Inside,
            );
            clipped.text(
                badge_rect.center(),
                egui::Align2::CENTER_CENTER,
                "生效中",
                FontId::new(11.0, bold_family_for(ui.ctx())),
                tp.semantic_ok,
            );
        } else if let Some(ref wp) = matched_wp {
            if wp.file_size_bytes > 0 {
                clipped.text(
                    pos2(
                        right_anchor_x,
                        row_rect.center().y + if spec.is_light { 6.0 } else { 0.0 },
                    ),
                    egui::Align2::RIGHT_CENTER,
                    format_wallpaper_size(wp.file_size_bytes, true),
                    FontId::monospace(12.0),
                    tp.text_muted,
                );
            }
        }

        // 浅色高调极性微光点（白龙前辈 / 千问）
        if spec.is_light {
            let dot_pos = pos2(
                right_anchor_x - 4.0,
                if is_applied {
                    row_rect.top() + 8.0
                } else {
                    row_rect.center().y - 7.0
                },
            );
            clipped.circle_filled(dot_pos, 3.2, Color32::from_rgb(0xF5, 0xF8, 0xFF));
            clipped.circle_stroke(dot_pos, 3.2, Stroke::new(1.0_f32, spec.accent_primary));
        }

        // 5. 中间角色中文名 + 英文副标（严格裁切于左右留白之间，绝不重叠）
        let (display_zh, sub_en) = p3r_cast_display_meta(spec);
        let text_left = thumb_rect.right() + 9.0;
        let text_right = (row_rect.right() - right_reserve - 6.0).max(text_left + 40.0);
        let text_clip = clipped.with_clip_rect(Rect::from_min_max(
            pos2(text_left, row_rect.top()),
            pos2(text_right, row_rect.bottom()),
        ));

        text_clip.text(
            pos2(text_left, row_rect.center().y - 8.5),
            egui::Align2::LEFT_CENTER,
            display_zh,
            FontId::new(12.5, bold_family_for(ui.ctx())),
            if is_selected {
                tp.text_primary
            } else {
                palette::with_alpha(tp.text_primary, 235)
            },
        );
        text_clip.text(
            pos2(text_left, row_rect.center().y + 8.5),
            egui::Align2::LEFT_CENTER,
            sub_en,
            FontId::monospace(12.0),
            if is_selected {
                palette::mix_color(tp.text_secondary, spec.accent_primary, 0.35, 230)
            } else {
                tp.text_muted
            },
        );
    }

    let (display_zh, _) = p3r_cast_display_meta(spec);
    if resp
        .on_hover_text(format!(
            "点击秒切 {} {} 主题色板与高清壁纸 · {}",
            spec.num, display_zh, spec.title_zh
        ))
        .clicked()
    {
        let catalog_ref = assets.as_ref().and_then(|a| a.p3r_catalog);
        trigger_p3r_stage_preview(
            state,
            catalog_ref,
            idx,
            state.p3r_style_filter,
            elapsed,
            out,
        );
    }
}

/// 右侧 72% `LIVE STAGE PREVIEW` 实时高清大舞台（顶部战术细条 + 全异步高清画布 + 底部悬浮元数据与快捷键条）。
#[allow(clippy::too_many_arguments)]
fn p3r_wipe_duration(mode: MotionMode) -> f32 {
    match mode { MotionMode::Full => 0.28, MotionMode::Reduced => 0.09, MotionMode::Off => 0.0 }
}

fn render_p3r_live_stage_preview(
    ui: &mut Ui,
    state: &mut ThemeCenterState,
    tp: &ThemePalette,
    assets: &mut Option<ThemeCenterAssets<'_>>,
    stage_w: f32,
    total_h: f32,
    elapsed: f32,
    out: &mut ThemeCenterOutput,
) {
    let idx = state.p3r_selected_idx.min(P3R_CAST_THEMES.len() - 1);
    let spec = &P3R_CAST_THEMES[idx];
    let cast_pal = p3r_cast_palette(spec.id).unwrap_or_else(|| ThemeId::P3rReload.palette());
    let (display_zh, sub_en) = p3r_cast_display_meta(spec);

    let endfield_slug = crate::ui_assets::P3R_ENDFIELD_SLUG;
    let is_endfield_override = state.draft_theme == ThemeId::P3rReload
        && state
            .draft_overrides
            .p3r_wallpaper_slug
            .as_deref()
            .is_some_and(|s| s.eq_ignore_ascii_case(endfield_slug));

    let catalog_owned_has_any = assets
        .as_ref()
        .and_then(|a| a.p3r_catalog)
        .is_some_and(|c| !c.entries().is_empty());
    let exact_entry: Option<P3rWallpaperEntry> = if is_endfield_override {
        assets
            .as_ref()
            .and_then(|a| a.p3r_catalog)
            .and_then(|c| c.find_endfield_p3r())
            .cloned()
    } else {
        assets
            .as_ref()
            .and_then(|a| a.p3r_catalog)
            .and_then(|c| find_p3r_wallpaper_exact_style(Some(c), spec.id, state.p3r_style_filter))
            .cloned()
    };

    let is_persisted_exact = state.persisted_theme == ThemeId::P3rReload
        && !state.is_previewing()
        && state
            .persisted_overrides
            .p3r_cast_id
            .as_deref()
            .is_some_and(|c| c == spec.id)
        && exact_entry.as_ref().is_none_or(|e| {
            state
                .persisted_overrides
                .p3r_wallpaper_slug
                .as_deref()
                .is_some_and(|s| s.eq_ignore_ascii_case(&e.slug))
        });

    let is_draft_live = state.draft_theme == ThemeId::P3rReload
        && state
            .draft_overrides
            .p3r_cast_id
            .as_deref()
            .is_some_and(|c| c == spec.id);

    let cr = CornerRadius::same(if tp.use_chamfer { 3 } else { 10 });
    let header_h = 34.0_f32;
    let footer_h = 94.0_f32;
    let canvas_h = (total_h - header_h - footer_h - 4.0).max(220.0);

    Frame::NONE
        .fill(cast_pal.surface_0)
        .stroke(Stroke::new(
            1.2_f32,
            palette::with_alpha(spec.accent_primary, 175),
        ))
        .corner_radius(cr)
        .inner_margin(Margin::ZERO)
        .show(ui, |ui| {
            ui.set_width(stage_w);
            ui.set_min_height(total_h);
            ui.spacing_mut().item_spacing.y = 0.0;

            // ── A. 顶部战术细条（34px）──────────────────────────────────────
            let (hdr_rect, _) = ui.allocate_exact_size(vec2(stage_w, header_h), Sense::hover());
            if ui.is_rect_visible(hdr_rect) {
                let p = ui.painter();
                let clipped = p.with_clip_rect(hdr_rect);
                clipped.rect_filled(
                    hdr_rect,
                    CornerRadius {
                        nw: cr.nw,
                        ne: cr.ne,
                        sw: 0,
                        se: 0,
                    },
                    palette::with_alpha(cast_pal.surface_1, 240),
                );
                paint_fading_hairline(
                    &clipped,
                    hdr_rect.left(),
                    hdr_rect.right(),
                    hdr_rect.bottom() - 0.5,
                    1.0,
                    palette::with_alpha(spec.accent_primary, 115),
                );

                // 左侧脉动指示点 + LIVE STAGE PREVIEW + 当前预览生效中徽章
                let pulse = if crate::theme::active_motion_mode() == MotionMode::Full {
                    0.5 + 0.5 * (elapsed * 3.2).sin()
                } else { 0.5 };
                let dot_c = pos2(hdr_rect.left() + 14.0, hdr_rect.center().y);
                clipped.circle_filled(
                    dot_c,
                    4.0 + pulse * 1.4,
                    palette::with_alpha(spec.accent_primary, 65),
                );
                clipped.circle_filled(dot_c, 3.2, spec.accent_primary);

                clipped.text(
                    pos2(hdr_rect.left() + 26.0, hdr_rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    "LIVE STAGE PREVIEW",
                    FontId::monospace(12.0),
                    spec.accent_primary,
                );

                let live_badge_txt = if is_persisted_exact {
                    "已设为当前壁纸"
                } else if is_draft_live {
                    "当前预览生效中"
                } else {
                    "点击角色或按 Enter 应用"
                };
                let live_badge_col = if is_persisted_exact {
                    cast_pal.semantic_ok
                } else if is_draft_live {
                    spec.accent_primary
                } else {
                    cast_pal.text_secondary
                };
                let badge_galley = clipped.layout_no_wrap(
                    live_badge_txt.to_string(),
                    FontId::new(11.0, bold_family_for(ui.ctx())),
                    live_badge_col,
                );
                let badge_rect = Rect::from_min_size(
                    pos2(hdr_rect.left() + 178.0, hdr_rect.center().y - 9.5),
                    vec2(badge_galley.size().x + 14.0, 19.0),
                );
                if badge_rect.right() < hdr_rect.right() - 180.0 {
                    clipped.rect_filled(
                        badge_rect,
                        CornerRadius::same(4),
                        palette::with_alpha(live_badge_col, if cast_pal.is_light { 30 } else { 40 }),
                    );
                    clipped.rect_stroke(
                        badge_rect,
                        CornerRadius::same(4),
                        Stroke::new(0.8_f32, palette::with_alpha(live_badge_col, 150)),
                        StrokeKind::Inside,
                    );
                    clipped.galley(
                        pos2(
                            badge_rect.left() + 7.0,
                            badge_rect.center().y - badge_galley.size().y * 0.5,
                        ),
                        badge_galley,
                        live_badge_col,
                    );
                }

                // 右侧塔罗代号 + 极性标签
                let polarity_tag = if spec.is_light {
                    "浅色高调"
                } else {
                    "深色战术"
                };
                clipped.text(
                    pos2(hdr_rect.right() - 14.0, hdr_rect.center().y),
                    egui::Align2::RIGHT_CENTER,
                    format!("{} · {}", spec.arcana, polarity_tag),
                    FontId::monospace(12.0),
                    cast_pal.text_secondary,
                );
            }

            // ── B. 中间高清主预览画布（零卡顿异步解码 + 无缝托底 + 斜切转场）──
            let (canvas_rect, canvas_resp) =
                ui.allocate_exact_size(vec2(stage_w, canvas_h), Sense::click());
            if canvas_resp.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            if canvas_resp.clicked() {
                let catalog_ref = assets.as_ref().and_then(|a| a.p3r_catalog);
                trigger_p3r_stage_preview(
                    state,
                    catalog_ref,
                    idx,
                    state.p3r_style_filter,
                    elapsed,
                    out,
                );
            }
            if canvas_resp.double_clicked() {
                let catalog_ref = assets.as_ref().and_then(|a| a.p3r_catalog);
                trigger_p3r_stage_apply(
                    state,
                    catalog_ref,
                    idx,
                    state.p3r_style_filter,
                    elapsed,
                    out,
                );
            }

            let mut loaded_dims: Option<[usize; 2]> = None;
            let mut cast_backdrop_loaded = false;

            if ui.is_rect_visible(canvas_rect) {
                let p = ui.painter();
                let clipped = p.with_clip_rect(canvas_rect);

                if let Some(ref entry) = exact_entry {
                    let full_vis = assets
                        .as_mut()
                        .and_then(|a| a.tex_cache.load_p3r_wallpaper_full_with_meta(ui.ctx(), entry));

                    if let Some(vis) = full_vis {
                        loaded_dims = Some(vis.size);
                        if vis.is_portrait || entry.style == P3rWallpaperStyle::Portrait {
                            let edge_col = vis.edge_bg_color.unwrap_or(cast_pal.surface_0);
                            paint_negative_space_wallpaper(
                                &clipped,
                                canvas_rect,
                                vis.tex_id,
                                vis.size,
                                edge_col,
                                NegativeSpaceScene::ZenWallpaper,
                                1.0,
                            );
                        } else {
                            let uv = compute_cover_uv(canvas_rect, vis.size, 0.5, 0.45);
                            paint_rounded_image(
                                &clipped,
                                canvas_rect,
                                vis.tex_id,
                                uv,
                                0.0,
                                Color32::WHITE,
                            );
                        }
                    } else if let Some((thumb_id, thumb_sz)) = assets.as_mut().and_then(|a| {
                        a.tex_cache
                            .load_p3r_wallpaper_thumbnail(ui.ctx(), entry, 360)
                    }) {
                        // 全图异步解码首帧，用缩略图无缝托底杜绝黑闪
                        clipped.rect_filled(canvas_rect, CornerRadius::ZERO, cast_pal.surface_0);
                        if entry.style == P3rWallpaperStyle::Portrait {
                            let fit_rect = compute_contain_rect(canvas_rect, thumb_sz);
                            paint_rounded_image(
                                &clipped,
                                fit_rect,
                                thumb_id,
                                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                                0.0,
                                Color32::WHITE,
                            );
                        } else {
                            let uv = compute_cover_uv(canvas_rect, thumb_sz, 0.5, 0.45);
                            paint_rounded_image(
                                &clipped,
                                canvas_rect,
                                thumb_id,
                                uv,
                                0.0,
                                Color32::WHITE,
                            );
                        }
                        let tag_rect = Rect::from_min_size(
                            pos2(canvas_rect.left() + 12.0, canvas_rect.top() + 12.0),
                            vec2(108.0, 22.0),
                        );
                        clipped.rect_filled(
                            tag_rect,
                            CornerRadius::same(4),
                            palette::with_alpha(cast_pal.surface_0, 210),
                        );
                        clipped.text(
                            tag_rect.center(),
                            egui::Align2::CENTER_CENTER,
                            "高清异步解码中...",
                            FontId::monospace(12.0),
                            spec.accent_primary,
                        );
                    } else {
                        paint_p3r_stage_fallback_poster(
                            p,
                            canvas_rect,
                            spec,
                            &cast_pal,
                            ui.ctx(),
                        );
                    }
                } else {
                    // 双画风包缺失时，先展示该角色专属 themes/p3r-<cast>/backdrop.webp。
                    // 终末地覆盖激活但目录无 exact 条目时，禁止回落 spec.id（哈基米）串图。
                    let cast_backdrop = if is_endfield_override {
                        assets.as_mut().and_then(|a| {
                            a.tex_cache.load_theme_backdrop(ui.ctx(), a.v22_assets, ThemeId::EndfieldIndustrial)
                        })
                    } else {
                        assets.as_mut().and_then(|a| {
                            a.tex_cache.load_theme_backdrop_for_cast(
                                ui.ctx(),
                                a.v22_assets,
                                ThemeId::P3rReload,
                                Some(spec.id),
                            )
                        })
                    };
                    if let Some((tex_id, size)) = cast_backdrop {
                        loaded_dims = Some(size);
                        cast_backdrop_loaded = true;
                        let uv = compute_cover_uv(canvas_rect, size, 0.5, 0.45);
                        paint_rounded_image(&clipped, canvas_rect, tex_id, uv, 0.0, Color32::WHITE);
                    } else {
                        paint_p3r_stage_fallback_poster(
                            p,
                            canvas_rect,
                            spec,
                            &cast_pal,
                            ui.ctx(),
                        );
                    }
                }

                // 舞台内 280ms P3R 对角线斜切转场叠加
                if let Some(wipe_until) = state.p3r_slash_wipe_until {
                    let mode = crate::theme::active_motion_mode();
                    let remaining = wipe_until - elapsed;
                    if remaining > 0.0 && mode != MotionMode::Off {
                        let progress = (1.0 - remaining / p3r_wipe_duration(mode)).clamp(0.0, 1.0);
                        soul_gfx::paint_p3r_diagonal_wipe(
                            &clipped,
                            canvas_rect,
                            progress,
                            spec.accent_primary,
                            spec.seal,
                        );
                    }
                }

                // 画布四角克制战术准星与斜切短刃
                let corner_len = 14.0_f32;
                let corner_col = palette::with_alpha(spec.accent_primary, 175);
                clipped.line_segment(
                    [
                        pos2(canvas_rect.left() + 10.0, canvas_rect.top() + 10.0),
                        pos2(
                            canvas_rect.left() + 10.0 + corner_len,
                            canvas_rect.top() + 10.0,
                        ),
                    ],
                    Stroke::new(1.5_f32, corner_col),
                );
                clipped.line_segment(
                    [
                        pos2(canvas_rect.left() + 10.0, canvas_rect.top() + 10.0),
                        pos2(
                            canvas_rect.left() + 10.0,
                            canvas_rect.top() + 10.0 + corner_len,
                        ),
                    ],
                    Stroke::new(1.5_f32, corner_col),
                );
                clipped.line_segment(
                    [
                        pos2(canvas_rect.right() - 18.0, canvas_rect.top() + 2.0),
                        pos2(canvas_rect.right() - 2.0, canvas_rect.top() + 18.0),
                    ],
                    Stroke::new(2.2_f32, spec.seal),
                );
            }

            // 未安装本地高清壁纸包时，在舞台中央叠放精致引导浮卡与「前往在线商店一键下载」主按钮
            if exact_entry.is_none() && !cast_backdrop_loaded {
                let card_w = (stage_w - 48.0).clamp(260.0, 420.0);
                let card_h = 146.0_f32;
                let overlay_rect = Rect::from_center_size(canvas_rect.center(), vec2(card_w, card_h));
                let mut child = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(overlay_rect)
                        .layout(Layout::top_down(Align::Center)),
                );
                Frame::NONE
                    .fill(palette::with_alpha(
                        cast_pal.surface_1,
                        if cast_pal.is_light { 244 } else { 232 },
                    ))
                    .stroke(Stroke::new(
                        1.2_f32,
                        palette::with_alpha(spec.accent_primary, 195),
                    ))
                    .corner_radius(CornerRadius::same(if tp.use_chamfer { 3 } else { 10 }))
                    .inner_margin(Margin::symmetric(16, 14))
                    .show(&mut child, |ui| {
                        ui.set_width((card_w - 32.0).max(200.0));
                        ui.vertical_centered(|ui| {
                            ui.label(bold_text(
                                if catalog_owned_has_any {
                                    "当前画风下暂未找到该角色高清壁纸"
                                } else {
                                    "本地尚未安装 P3R 高清壁纸"
                                },
                                type_scale::BODY,
                                cast_pal.text_primary,
                            ));
                            ui.add_space(5.0);
                            ui.label(
                                RichText::new(if catalog_owned_has_any {
                                    "可按左右键切换构图，只有已安装的图片可用。"
                                } else {
                                    "9 位角色各含两种画风，分辨率为 3200×1800 与 1600×2400，安装后即可全屏切换。"
                                })
                                .size(scaled_px(type_scale::CAPTION))
                                .color(cast_pal.text_secondary),
                            );
                            ui.add_space(10.0);
                            if action_pill_button(
                                ui,
                                Some(IconKind::FederationMesh),
                                "前往在线商店一键下载",
                                spec.accent_primary,
                                true,
                                elapsed,
                            )
                            .clicked()
                            {
                                state.active_tab = ThemeCenterTab::OnlineStore;
                                if !state.store_loaded && !state.store_busy {
                                    state.store_busy = true;
                                    out.action = Some(ThemeCenterAction::FetchThemeStore {
                                        force_refresh: false,
                                    });
                                }
                            }
                        });
                    });
            }

            // ── C. 底部悬浮元数据与快捷键操作栏（94px）──────────────────────
            Frame::NONE
                .fill(palette::with_alpha(
                    cast_pal.surface_1,
                    if cast_pal.is_light { 246 } else { 238 },
                ))
                .stroke(Stroke::new(
                    0.8_f32,
                    palette::with_alpha(spec.accent_primary, 85),
                ))
                .corner_radius(CornerRadius {
                    nw: 0,
                    ne: 0,
                    sw: cr.sw,
                    se: cr.se,
                })
                .inner_margin(Margin::symmetric(14, 10))
                .show(ui, |ui| {
                    ui.set_width((stage_w - 28.0).max(240.0));
                    ui.set_min_height((footer_h - 20.0).max(68.0));

                    let style_tag = match state.p3r_style_filter {
                        P3rWallpaperStyle::AllOut => "16:9 总攻击风 · 3200×1800",
                        P3rWallpaperStyle::Portrait => "2:3 负空间立绘 · 1600×2400",
                    };
                    let res_meta = if let Some(ref entry) = exact_entry {
                        let dim_txt = if let Some([w, h]) = loaded_dims {
                            format!("{w}x{h}")
                        } else if entry.style == P3rWallpaperStyle::AllOut {
                            "3200×1800".to_string()
                        } else {
                            "1600×2400".to_string()
                        };
                        if entry.file_size_bytes > 0 {
                            format!(
                                "{dim_txt} · {}",
                                format_wallpaper_size(entry.file_size_bytes, false)
                            )
                        } else {
                            dim_txt
                        }
                    } else if let Some([w, h]) = loaded_dims {
                        format!("{w}×{h} · 角色主题回退底图")
                    } else {
                        "色板预览模式 · 高清双画风壁纸待安装".to_string()
                    };

                    // 上半行：左（大号序号 + 中英文角色名 + 画风胶囊） / 右（分辨率体积微标 + 快捷键胶囊）
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
                        ui.label(
                            RichText::new(spec.num)
                                .font(FontId::new(22.0, bold_family_for(ui.ctx())))
                                .color(spec.accent_primary),
                        );
                        ui.label(bold_text(
                            display_zh,
                            type_scale::SUBTITLE,
                            cast_pal.text_primary,
                        ));
                        ui.label(mono_meta(sub_en, type_scale::CAPTION, cast_pal.text_muted));
                        semantic_badge(ui, &cast_pal, style_tag, spec.accent_primary);

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;

                            // 键盘提示只在舞台展开后出现。
                            Frame::NONE
                                .fill(palette::with_alpha(cast_pal.surface_0, 215))
                                .stroke(Stroke::new(
                                    0.9_f32,
                                    palette::with_alpha(cast_pal.hairline, 195),
                                ))
                                .corner_radius(CornerRadius::same(5))
                                .inner_margin(Margin::symmetric(8, 3))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 5.0;
                                        let (kr, _) =
                                            ui.allocate_exact_size(vec2(18.0, 12.0), Sense::hover());
                                        paint_p3r_up_down_keycap(
                                            ui.painter(),
                                            kr,
                                            spec.accent_primary,
                                        );
                                        ui.label(mono_meta(
                                            "选人 · 左右切换构图 · Enter 应用",
                                            type_scale::CAPTION,
                                            cast_pal.text_secondary,
                                        ));
                                    });
                                });

                            ui.label(mono_meta(res_meta, type_scale::CAPTION, cast_pal.text_muted));
                        });
                    });

                    ui.add_space(5.0);

                    // 下半行：左（角色 tagline + 5 色票） / 右（设为当前壁纸主按钮）
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
                        for col in [
                            spec.surface_0,
                            spec.surface_1,
                            spec.accent_primary,
                            spec.accent_secondary,
                            spec.seal,
                        ] {
                            let (sr, _) = ui.allocate_exact_size(vec2(14.0, 10.0), Sense::hover());
                            ui.painter().rect_filled(sr, CornerRadius::same(2), col);
                            ui.painter().rect_stroke(
                                sr,
                                CornerRadius::same(2),
                                Stroke::new(
                                    0.75_f32,
                                    palette::with_alpha(cast_pal.text_primary, 92),
                                ),
                                StrokeKind::Inside,
                            );
                        }
                        ui.label(
                            RichText::new(spec.tagline)
                                .size(scaled_px(type_scale::CAPTION))
                                .color(cast_pal.text_secondary),
                        );

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let btn_lbl = if is_persisted_exact {
                                "已设为当前壁纸"
                            } else {
                                "设为当前壁纸"
                            };
                            if action_pill_button(
                                ui,
                                Some(IconKind::Check),
                                btn_lbl,
                                if is_persisted_exact {
                                    cast_pal.semantic_ok
                                } else {
                                    spec.accent_primary
                                },
                                !is_persisted_exact,
                                elapsed,
                            )
                            .on_hover_text(format!(
                                "将 {} {}（{}）设为当前桌面壁纸与主题色板并持久化保存 (Enter)",
                                spec.num, display_zh, style_tag
                            ))
                            .clicked()
                            {
                                let catalog_ref = assets.as_ref().and_then(|a| a.p3r_catalog);
                                trigger_p3r_stage_apply(
                                    state,
                                    catalog_ref,
                                    idx,
                                    state.p3r_style_filter,
                                    elapsed,
                                    out,
                                );
                            }
                        });
                    });
                });
        });
}

fn render_theme_gallery_card(
    ui: &mut Ui,
    state: &mut ThemeCenterState,
    tid: ThemeId,
    card_w: f32,
    assets: &mut Option<ThemeCenterAssets<'_>>,
    elapsed: f32,
    out: &mut ThemeCenterOutput,
) {
    let pal = tid.palette();
    let is_persisted = state.persisted_theme_key == ThemeKey::Builtin(tid);
    let is_preview_target =
        state.is_previewing() && state.draft_theme_key == ThemeKey::Builtin(tid);
    let is_highlighted = is_preview_target || (!state.is_previewing() && is_persisted);
    let ratio = wcag_contrast_ratio(pal.text_primary, pal.surface_1);
    let wcag_short = if ratio >= 7.0 {
        "AAA"
    } else if ratio >= 4.5 {
        "AA"
    } else {
        "LOW"
    };

    let card_slot = ui.painter().add(Shape::Noop);
    let inner = Frame::NONE.inner_margin(Margin::same(12)).show(ui, |ui| {
        ui.set_width((card_w - 24.0).max(200.0));

        // Tide R2 uses a taller real artwork preview so the two character silhouettes remain legible.
        let mock_w = (card_w - 24.0).max(200.0);
        let mock_h = if tid == ThemeId::TideLetterR2 {
            122.0
        } else {
            98.0
        };
        let (mock_rect, mock_resp) = ui.allocate_exact_size(vec2(mock_w, mock_h), Sense::click());
        if mock_resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if ui.is_rect_visible(mock_rect) {
            let bg_thumb = resolve_backdrop_thumb(ui.ctx(), assets, tid);
            paint_miniature_desktop_mockup(
                ui.painter(),
                mock_rect,
                tid,
                &pal,
                bg_thumb,
                is_persisted,
                is_preview_target,
                wcag_short,
                elapsed,
            );
        }
        if mock_resp
            .on_hover_text(if state.low_power_lite_mode {
                "请先退出纯白极简模式再试穿".to_string()
            } else {
                format!("点击实时试穿 {}", tid.display_name())
            })
            .clicked()
        {
            if state.low_power_lite_mode {
                state.set_feedback("请先退出纯白极简模式再试穿", false, elapsed);
            } else {
                state.enter_preview_key(ThemeKey::Builtin(tid), tid, state.draft_overrides.clone());
                if tid == ThemeId::P3rReload {
                    state.p3r_slash_wipe_until = Some(elapsed + p3r_wipe_duration(crate::theme::active_motion_mode()));
                }
                out.action = Some(ThemeCenterAction::Preview {
                    theme: tid,
                    overrides: state.draft_overrides.clone(),
                });
            }
        }

        if tid == ThemeId::TideLetterR2 {
            ui.add_space(3.0);
            ui.label(
                RichText::new("标准 1670 × 942   ·   高清 3340 × 1884")
                    .size(12.0)
                    .color(pal.text_secondary),
            );
            ui.add_space(6.0);
        }

        ui.add_space(9.0);

        // 2. 主题编号与名称
        ui.horizontal(|ui| {
            let (ir, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
            let drew = paint_context_atlas_badge(
                ui.ctx(),
                ui.painter(),
                ir,
                tid.badge_id(),
                4.0,
                Color32::WHITE,
            );
            if !drew {
                paint_icon(
                    ui.painter(),
                    ir.center(),
                    14.5,
                    theme_icon(tid),
                    pal.accent_primary,
                    elapsed,
                );
            }
            ui.label(mono_meta(
                tid.code_num(),
                type_scale::CAPTION,
                pal.accent_primary,
            ));
            ui.label(
                RichText::new(tid.display_name())
                    .font(FontId::new(
                        type_scale::CAPTION + 1.0,
                        bold_family_for(ui.ctx()),
                    ))
                    .color(pal.text_primary),
            );
        });

        ui.add_space(3.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 2.0);
            semantic_badge(
                ui,
                &pal,
                pal.archetype().dialect_label_zh(),
                pal.accent_secondary,
            );
        });
        ui.add_space(3.0);
        ui.label(
            RichText::new(tid.subtitle())
                .size(type_scale::CAPTION)
                .color(pal.text_secondary),
        );

        ui.add_space(8.0);

        // 3. 5 色核心色带 + 对比度标签
        ui.horizontal(|ui| {
            let swatches = [
                pal.surface_0,
                pal.surface_1,
                pal.accent_primary,
                pal.accent_secondary,
                pal.accent_highlight,
            ];
            for col in swatches {
                let (sr, _) = ui.allocate_exact_size(vec2(16.0, 10.0), Sense::hover());
                let cr = CornerRadius::same(if pal.use_chamfer { 1 } else { 3 });
                ui.painter().rect_filled(sr, cr, col);
                ui.painter().rect_stroke(
                    sr,
                    cr,
                    Stroke::new(0.7_f32, palette::with_alpha(pal.text_primary, 76)),
                    StrokeKind::Inside,
                );
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(mono_meta(
                    format!("{ratio:.1}:1"),
                    type_scale::CAPTION,
                    pal.semantic_ok,
                ));
            });
        });

        ui.add_space(9.0);
        let sep_y = ui.cursor().top();
        paint_fading_hairline(
            ui.painter(),
            ui.max_rect().left(),
            ui.max_rect().right(),
            sep_y,
            0.8,
            palette::with_alpha(pal.hairline, 165),
        );
        ui.add_space(8.0);

        // 4. 操作按钮：实时试穿 + 立即应用
        ui.horizontal(|ui| {
            if action_pill_button_enabled(
                ui,
                Some(IconKind::EyeDejaVu),
                if is_preview_target {
                    "试穿中"
                } else {
                    "实时试穿"
                },
                pal.accent_secondary,
                is_preview_target,
                !state.low_power_lite_mode,
                elapsed,
            )
            .on_hover_text(if state.low_power_lite_mode {
                "请先退出纯白极简模式再试穿"
            } else {
                "实时试穿此主题，按 Esc 可随时还原"
            })
            .clicked()
            {
                let mut preview_ov = state.draft_overrides.clone();
                if preview_ov.palette_theme_id != Some(tid) {
                    preview_ov.palette_theme_id = None;
                }
                state.enter_preview_key(ThemeKey::Builtin(tid), tid, preview_ov.clone());
                if tid == ThemeId::P3rReload {
                    state.p3r_slash_wipe_until = Some(elapsed + p3r_wipe_duration(crate::theme::active_motion_mode()));
                }
                out.action = Some(ThemeCenterAction::Preview {
                    theme: tid,
                    overrides: preview_ov,
                });
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let apply_lbl = if is_persisted && !state.is_previewing() {
                    "当前生效"
                } else {
                    "立即应用"
                };
                if action_pill_button(
                    ui,
                    Some(IconKind::Check),
                    apply_lbl,
                    pal.accent_primary,
                    is_persisted && !state.is_previewing(),
                    elapsed,
                )
                .clicked()
                {
                    let (saved_t, saved_ov) = state.select_builtin_and_commit(tid);
                    if tid == ThemeId::P3rReload {
                        state.p3r_slash_wipe_until = Some(elapsed + p3r_wipe_duration(crate::theme::active_motion_mode()));
                    }
                    out.action = Some(ThemeCenterAction::ApplyAndSave {
                        theme: saved_t,
                        overrides: saved_ov,
                    });
                }
            });
        });
    });

    let card_rect = inner.response.rect;
    let hover_pos = ui
        .ctx()
        .input(|i| i.pointer.hover_pos())
        .filter(|&m| card_rect.expand(40.0).contains(m));
    let ov = crate::theme::active_theme_overrides();
    let eff_surface = crate::theme::effective_surface_style(&pal, &ov);
    let mut card_st = SdfSurfaceStyle::from_theme_with_overrides(
        &pal,
        &ov,
        None,
        Some(palette::mix_color(
            pal.bg_card,
            pal.accent_primary,
            if is_highlighted { 0.09 } else { 0.03 },
            244,
        )),
        Some(pal.accent_primary),
        if is_highlighted {
            Some(pal.accent_primary)
        } else {
            None
        },
        is_highlighted || hover_pos.is_some(),
        hover_pos,
    );
    if pal.archetype().is_editorial_paper() {
        card_st.blur_layer = BlurSourceLayer::None;
        card_st.refraction_strength = 0.0;
        card_st.shadow_blur = 0.0;
        card_st.border_width = pal.border_width.min(0.65);
    } else if pal.uses_24px_microgrid() {
        if pal.use_chamfer {
            card_st.shape = soul_gfx::ClipShape::Chamfer45 {
                corners: pal.chamfer_corners,
            };
        }
        card_st.blur_layer = BlurSourceLayer::None;
        card_st.refraction_strength = 0.0;
    } else if pal.uses_cobalt_wipe() {
        if pal.use_chamfer {
            card_st.shape = soul_gfx::ClipShape::Chamfer45 {
                corners: pal.chamfer_corners,
            };
        }
        if !is_highlighted {
            card_st.border_color = pal.surface_layer_stroke(1);
        }
        card_st.refraction_strength = card_st.refraction_strength.clamp(0.0, 0.06);
    } else {
        card_st.refraction_strength = card_st.refraction_strength.clamp(0.0, 0.06);
    }
    if is_highlighted {
        card_st.border_width = card_st.border_width.max(1.5);
        card_st.border_color = palette::with_alpha(pal.accent_primary, 232);
    }
    soul_gfx::paint_sdf_surface_into_slot(ui.painter(), card_slot, card_rect, &card_st);
    // 将卡片工艺微饰严格裁切在底部「实时试穿 / 立即应用」操作栏之上，避免深海声呐/棱镜六角覆盖按钮文字
    let ornament_rect = Rect::from_min_max(
        card_rect.min,
        pos2(
            card_rect.right(),
            (card_rect.bottom() - 48.0).max(card_rect.top() + 40.0),
        ),
    );
    let clipped = ui.painter().with_clip_rect(ornament_rect);
    if pal.uses_24px_microgrid() {
        let grid_col = palette::with_alpha(pal.hairline, 44);
        let mut gx = ornament_rect.left() + 24.0;
        while gx < ornament_rect.right() - 8.0 {
            clipped.line_segment(
                [pos2(gx, ornament_rect.top()), pos2(gx, ornament_rect.bottom())],
                Stroke::new(0.5_f32, grid_col),
            );
            gx += 24.0;
        }
        let mut gy = ornament_rect.top() + 24.0;
        while gy < ornament_rect.bottom() - 8.0 {
            clipped.line_segment(
                [pos2(ornament_rect.left(), gy), pos2(ornament_rect.right(), gy)],
                Stroke::new(0.5_f32, grid_col),
            );
            gy += 24.0;
        }
        // 工业十字准星标尺刻痕
        let tick = palette::with_alpha(pal.accent_primary, 130);
        let c = ornament_rect.right_top() + vec2(-12.0, 12.0);
        clipped.line_segment([c + vec2(-4.0, 0.0), c + vec2(4.0, 0.0)], Stroke::new(1.0_f32, tick));
        clipped.line_segment([c + vec2(0.0, -4.0), c + vec2(0.0, 4.0)], Stroke::new(1.0_f32, tick));
    }
    crate::soul_gfx::stage_widgets::paint_surface_style_craft_overlay(
        &clipped,
        ornament_rect,
        &pal,
        eff_surface,
        elapsed,
    );
    crate::soul_gfx::stage_widgets::paint_card_theme_ornament(
        &clipped,
        ornament_rect,
        &pal,
        elapsed,
    );
}

#[allow(clippy::too_many_arguments)]
fn paint_miniature_desktop_mockup(
    painter: &Painter,
    rect: Rect,
    tid: ThemeId,
    pal: &ThemePalette,
    bg_thumb: Option<(TextureId, [usize; 2])>,
    is_persisted: bool,
    is_preview_target: bool,
    wcag_short: &str,
    _elapsed: f32,
) {
    let r = if tid == ThemeId::TideLetterR2 {
        2.0
    } else if pal.use_chamfer {
        0.0
    } else {
        pal.card_radius.clamp(4.0, 12.0)
    };
    let cr = CornerRadius::same(r as u8);

    // 1. 外轮廓与底色（Horizon 系列严禁叠任何照片底图，直接呈现纯正径向渐变 + V8 黑洞视界）
    if tid == ThemeId::TideLetterR2 {
        painter.rect_filled(rect, cr, pal.bg_deep);
        if let Some((tex_id, size)) = bg_thumb {
            let image_rect = crate::tide_r2::fit_image_rect(rect.shrink2(vec2(2.0, 2.0)), size);
            painter.image(
                tex_id,
                image_rect,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        painter.rect_stroke(
            rect,
            cr,
            Stroke::new(1.0_f32, pal.hairline),
            StrokeKind::Inside,
        );
    } else if tid == ThemeId::EndfieldIndustrial {
        let clipped = painter.with_clip_rect(rect);
        soul_gfx::paint_endfield_industrial_backdrop(&clipped, rect, pal, false, false);
        if let Some((tex_id, sz)) = bg_thumb {
            // 人物脸部黄金避让构图（不裁头、通透克制战术暗角）
            let uv = compute_cover_uv(rect, sz, 0.56, 0.16);
            clipped.image(
                tex_id,
                rect,
                uv,
                Color32::from_rgba_unmultiplied(255, 255, 255, 218),
            );
            soul_gfx::paint_endfield_wallpaper_tactical_frame(&clipped, rect, pal, false, false);
        }
        // 工业琥珀黄 × 冰青双轨斜切装饰边框
        let amber = Color32::from_rgb(0xF5, 0xD8, 0x00);
        let ice = Color32::from_rgb(0x38, 0xE8, 0xFF);
        painter.rect_stroke(
            rect,
            cr,
            Stroke::new(1.15_f32, palette::mix_color(pal.border_glass, amber, 0.42, 224)),
            StrokeKind::Inside,
        );
        clipped.line_segment(
            [
                pos2(rect.left() + 8.0, rect.top() + 1.5),
                pos2(rect.left() + rect.width() * 0.42, rect.top() + 1.5),
            ],
            Stroke::new(1.2_f32, palette::with_alpha(amber, 210)),
        );
        clipped.line_segment(
            [
                pos2(rect.left() + rect.width() * 0.45, rect.top() + 1.5),
                pos2(rect.right() - 12.0, rect.top() + 1.5),
            ],
            Stroke::new(1.0_f32, palette::with_alpha(ice, 185)),
        );
    } else if matches!(tid, ThemeId::HorizonVoid | ThemeId::HorizonPorcelain) {
        let clipped = painter.with_clip_rect(rect);
        soul_gfx::aesthetics::paint_horizon_radial_backdrop_gradient(&clipped, rect, pal.is_light);
        soul_gfx::aesthetics::paint_horizon_event_horizon_backdrop_scaled(
            &clipped,
            rect,
            pal,
            0.0,
            _elapsed,
            MotionMode::Off,
            0.90,
        );
    } else {
        painter.rect_filled(rect, cr, pal.surface_0);
        if let Some((tex_id, sz)) = bg_thumb {
            let uv = compute_cover_uv(rect, sz, 0.5, 0.5);
            paint_rounded_image(
                painter,
                rect,
                tex_id,
                uv,
                r,
                Color32::from_rgba_unmultiplied(
                    255,
                    255,
                    255,
                    if pal.is_light { 125 } else { 155 },
                ),
            );
            painter.rect_filled(
                rect,
                cr,
                palette::with_alpha(pal.surface_0, if pal.is_light { 120 } else { 132 }),
            );
        } else {
            let clipped = painter.with_clip_rect(rect);
            paint_radial_glow(
                &clipped,
                pos2(rect.right() - 28.0, rect.top() + 24.0),
                66.0,
                pal.accent_primary,
                if pal.is_light { 34 } else { 52 },
            );
            paint_radial_glow(
                &clipped,
                pos2(rect.left() + 34.0, rect.bottom() - 18.0),
                54.0,
                pal.accent_secondary,
                if pal.is_light { 24 } else { 38 },
            );
        }
    }

    // 2. 迷你顶栏（悬浮灵动岛或通栏）
    let top_rect = if pal.floating_island_chrome {
        Rect::from_min_max(
            pos2(rect.left() + rect.width() * 0.16, rect.top() + 5.0),
            pos2(rect.right() - rect.width() * 0.16, rect.top() + 18.0),
        )
    } else {
        Rect::from_min_max(
            pos2(rect.left() + 5.0, rect.top() + 5.0),
            pos2(rect.right() - 5.0, rect.top() + 17.0),
        )
    };
    let top_cr = CornerRadius::same(if pal.floating_island_chrome {
        7
    } else if pal.use_chamfer {
        1
    } else {
        4
    });
    painter.rect_filled(
        top_rect,
        top_cr,
        palette::with_alpha(pal.surface_1, if pal.is_light { 235 } else { 222 }),
    );
    painter.rect_stroke(
        top_rect,
        top_cr,
        Stroke::new(
            pal.border_width.max(0.6),
            palette::with_alpha(pal.hairline, 190),
        ),
        StrokeKind::Inside,
    );
    painter.circle_filled(
        pos2(top_rect.left() + 8.0, top_rect.center().y),
        2.6,
        pal.accent_primary,
    );
    painter.rect_filled(
        Rect::from_min_size(
            pos2(top_rect.left() + 16.0, top_rect.center().y - 2.0),
            vec2(26.0, 4.0),
        ),
        CornerRadius::same(2),
        palette::with_alpha(pal.text_primary, 185),
    );
    painter.rect_filled(
        Rect::from_min_size(
            pos2(top_rect.left() + 47.0, top_rect.center().y - 2.0),
            vec2(18.0, 4.0),
        ),
        CornerRadius::same(2),
        palette::with_alpha(pal.accent_secondary, 185),
    );

    // 3. 左侧会话轨 (`surface_1`) + 中央内容卡 (`surface_2`)
    let body_top = top_rect.bottom() + 5.0;
    let body_bot = rect.bottom() - 6.0;
    let rail_w = (rect.width() * 0.27).clamp(44.0, 68.0);
    let rail_rect = Rect::from_min_max(
        pos2(rect.left() + 6.0, body_top),
        pos2(rect.left() + 6.0 + rail_w, body_bot),
    );
    let main_rect = Rect::from_min_max(
        pos2(rail_rect.right() + 5.0, body_top),
        pos2(rect.right() - 6.0, body_bot),
    );
    let pane_cr = CornerRadius::same(if pal.use_chamfer { 1 } else { 5 });

    painter.rect_filled(
        rail_rect,
        pane_cr,
        palette::with_alpha(pal.surface_1, if pal.is_light { 236 } else { 216 }),
    );
    painter.rect_stroke(
        rail_rect,
        pane_cr,
        Stroke::new(
            pal.border_width.max(0.6),
            palette::with_alpha(pal.hairline, 180),
        ),
        StrokeKind::Inside,
    );
    for i in 0..3 {
        let y = rail_rect.top() + 8.0 + i as f32 * 15.0;
        if y + 6.0 > rail_rect.bottom() {
            break;
        }
        let col = if i == 0 {
            pal.accent_primary
        } else {
            palette::with_alpha(pal.text_muted, 140)
        };
        painter.rect_filled(
            Rect::from_min_size(
                pos2(rail_rect.left() + 6.0, y),
                vec2(
                    (rail_rect.width() - 12.0) * if i == 0 { 0.88 } else { 0.68 },
                    5.0,
                ),
            ),
            CornerRadius::same(2),
            col,
        );
    }

    // 中央工作卡
    painter.rect_filled(
        main_rect,
        pane_cr,
        palette::with_alpha(pal.surface_2, if pal.is_light { 238 } else { 218 }),
    );
    painter.rect_stroke(
        main_rect,
        pane_cr,
        Stroke::new(
            pal.border_width.max(0.6),
            palette::with_alpha(pal.hairline, 195),
        ),
        StrokeKind::Inside,
    );

    // 签名几何工艺点缀
    if pal.double_border_inset > 0.5 {
        let inner_rim = main_rect.shrink(3.0);
        let rim_col = if pal.decor_double_rim.a() > 0 {
            pal.decor_double_rim
        } else {
            palette::with_alpha(pal.accent_primary, 150)
        };
        painter.rect_stroke(
            inner_rim,
            pane_cr,
            Stroke::new(0.8_f32, rim_col),
            StrokeKind::Inside,
        );
    }
    if pal.use_chamfer {
        let cut = 7.0_f32;
        let st = Stroke::new(1.3_f32, pal.accent_primary);
        painter.line_segment(
            [
                pos2(main_rect.right() - cut, main_rect.top()),
                pos2(main_rect.right(), main_rect.top() + cut),
            ],
            st,
        );
        painter.line_segment(
            [
                pos2(main_rect.left(), main_rect.bottom() - cut),
                pos2(main_rect.left() + cut, main_rect.bottom()),
            ],
            st,
        );
        if tid == ThemeId::P3rReload {
            // P3R 绯红斜切印记副线
            painter.line_segment(
                [
                    pos2(main_rect.right() - cut - 4.0, main_rect.top()),
                    pos2(main_rect.right(), main_rect.top() + cut + 4.0),
                ],
                Stroke::new(1.1_f32, pal.decor_seal),
            );
        }
    }
    if tid == ThemeId::TideLetterR2 {
        let seal = Rect::from_min_size(
            pos2(main_rect.right() - 18.0, main_rect.top() + 5.0),
            vec2(12.0, 12.0),
        );
        painter.circle_stroke(seal.center(), 5.0, Stroke::new(1.0_f32, pal.decor_seal));
        painter.circle_stroke(seal.center(), 2.0, Stroke::new(0.8_f32, pal.accent_primary));
        painter.line_segment(
            [seal.left_center(), seal.right_center()],
            Stroke::new(0.8_f32, pal.hairline),
        );
        painter.line_segment(
            [seal.center_top(), seal.center_bottom()],
            Stroke::new(0.8_f32, pal.hairline),
        );
    } else if tid == ThemeId::NeoCeladonEditorial {
        let seal = Rect::from_min_size(
            pos2(main_rect.right() - 14.0, main_rect.top() + 5.0),
            vec2(9.0, 9.0),
        );
        painter.rect_stroke(
            seal,
            CornerRadius::same(1),
            Stroke::new(1.0_f32, pal.decor_seal),
            StrokeKind::Inside,
        );
    } else if tid == ThemeId::SunlitConservatory {
        soul_gfx::stage_widgets::paint_swallowtail_bookmark(
            painter,
            main_rect,
            pal.decor_bookmark_primary,
            Some(pal.decor_bookmark_secondary),
        );
    } else if matches!(tid, ThemeId::HorizonPorcelain | ThemeId::HorizonVoid) {
        // HORIZON 光子环微标
        let c = pos2(main_rect.right() - 14.0, main_rect.top() + 14.0);
        painter.circle_stroke(
            c,
            7.0,
            Stroke::new(1.1_f32, palette::with_alpha(pal.accent_primary, 200)),
        );
        painter.circle_filled(
            c,
            3.2,
            if tid == ThemeId::HorizonVoid {
                Color32::from_rgb(0x02, 0x04, 0x09)
            } else {
                palette::with_alpha(pal.accent_secondary, 150)
            },
        );
    }

    // 中央迷你排印线与主 CTA 胶囊
    painter.rect_filled(
        Rect::from_min_size(
            pos2(main_rect.left() + 8.0, main_rect.top() + 9.0),
            vec2((main_rect.width() * 0.56).max(28.0), 5.0),
        ),
        CornerRadius::same(2),
        palette::with_alpha(pal.text_primary, 215),
    );
    painter.rect_filled(
        Rect::from_min_size(
            pos2(main_rect.left() + 8.0, main_rect.top() + 20.0),
            vec2((main_rect.width() * 0.74).max(36.0), 4.0),
        ),
        CornerRadius::same(2),
        palette::with_alpha(pal.text_secondary, 165),
    );
    painter.rect_filled(
        Rect::from_min_size(
            pos2(main_rect.left() + 8.0, main_rect.bottom() - 18.0),
            vec2(38.0, 10.0),
        ),
        CornerRadius::same(if pal.use_chamfer { 1 } else { 5 }),
        pal.accent_primary,
    );
    painter.rect_filled(
        Rect::from_min_size(
            pos2(main_rect.left() + 52.0, main_rect.bottom() - 18.0),
            vec2(26.0, 10.0),
        ),
        CornerRadius::same(if pal.use_chamfer { 1 } else { 5 }),
        palette::with_alpha(pal.accent_secondary, 200),
    );

    // 4. 外描边与角标（当前生效 / 试穿中 + AAA）
    painter.rect_stroke(
        rect,
        cr,
        Stroke::new(
            pal.border_width.max(0.8),
            palette::with_alpha(
                pal.accent_primary,
                if is_persisted || is_preview_target {
                    220
                } else {
                    110
                },
            ),
        ),
        StrokeKind::Inside,
    );

    let paint_corner_tag = |x_right: f32, y_top: f32, txt: &str, col: Color32| -> f32 {
        let g = painter.layout_no_wrap(
            txt.to_string(),
            FontId::monospace(scaled_px(type_scale::CAPTION)),
            col,
        );
        let tw = g.size().x + 10.0;
        let th = (g.size().y + 5.0).max(17.0);
        let tr = Rect::from_min_size(pos2(x_right - tw, y_top), vec2(tw, th));
        painter.rect_filled(
            tr,
            CornerRadius::same(pal.badge_radius()),
            palette::mix_color(pal.surface_0, col, 0.18, 236),
        );
        painter.rect_stroke(
            tr,
            CornerRadius::same(pal.badge_radius()),
            Stroke::new(0.8_f32, palette::with_alpha(col, 190)),
            StrokeKind::Inside,
        );
        painter.galley(
            pos2(
                tr.center().x - g.size().x * 0.5,
                tr.center().y - g.size().y * 0.5,
            ),
            g,
            col,
        );
        tr.left() - 4.0
    };

    let next_x = paint_corner_tag(
        rect.right() - 6.0,
        rect.bottom() - 22.0,
        wcag_short,
        pal.semantic_ok,
    );
    if is_preview_target {
        let _ = paint_corner_tag(next_x, rect.bottom() - 22.0, "试穿中", pal.semantic_warn);
    } else if is_persisted {
        let _ = paint_corner_tag(next_x, rect.bottom() - 22.0, "当前生效", pal.accent_primary);
    }
}

fn render_live_preview_dock(
    ui: &mut Ui,
    state: &mut ThemeCenterState,
    tp: &ThemePalette,
    elapsed: f32,
    out: &mut ThemeCenterOutput,
) {
    let slot = ui.painter().add(Shape::Noop);
    let ov_n = count_active_overrides(&state.draft_overrides);
    let countdown_part = state
        .store_preview_until
        .map(|u| format!(" · 商店试穿剩余 {}s", (u - elapsed).max(0.0).ceil() as i32))
        .unwrap_or_default();
    let summary = if ov_n > 0 {
        format!(
            "实时试穿中 · {} · 微调 {} 项{countdown_part}（尚未落盘）",
            state.draft_theme.display_name(),
            ov_n
        )
    } else {
        format!(
            "实时试穿中 · {}{countdown_part}（尚未落盘）",
            state.draft_theme.display_name()
        )
    };

    let inner = Frame::NONE
        .inner_margin(Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                let (ir, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                paint_icon(
                    ui.painter(),
                    ir.center(),
                    14.5,
                    IconKind::Sparkles,
                    tp.semantic_warn,
                    elapsed,
                );
                ui.label(bold_text(summary, type_scale::CAPTION, tp.text_primary));

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if action_pill_button(
                        ui,
                        Some(IconKind::Check),
                        "确认应用并保存",
                        tp.semantic_ok,
                        true,
                        elapsed,
                    )
                    .clicked()
                    {
                        let (saved_t, saved_ov) = state.commit_current();
                        out.action = Some(ThemeCenterAction::ApplyAndSave {
                            theme: saved_t,
                            overrides: saved_ov,
                        });
                    }

                    if action_pill_button(
                        ui,
                        Some(IconKind::Close),
                        "取消并还原 (Esc)",
                        tp.semantic_warn,
                        false,
                        elapsed,
                    )
                    .clicked()
                    {
                        if let Some((orig_t, orig_ov)) = state.revert_preview() {
                            out.action = Some(ThemeCenterAction::RevertPreview {
                                theme: orig_t,
                                overrides: orig_ov,
                            });
                        }
                    }
                });
            });
        });

    let rect = inner.response.rect;
    let ov = crate::theme::active_theme_overrides();
    let eff_surface = crate::theme::effective_surface_style(tp, &ov);
    let mut st = SdfSurfaceStyle::from_theme_with_overrides(
        tp,
        &ov,
        None,
        Some(palette::mix_color(
            tp.bg_glass_strong,
            tp.semantic_warn,
            0.10,
            240,
        )),
        Some(tp.semantic_warn),
        Some(tp.semantic_warn),
        true,
        None,
    );
    st.border_width = 1.4;
    st.border_color = palette::with_alpha(tp.semantic_warn, 224);
    soul_gfx::paint_sdf_surface_into_slot(ui.painter(), slot, rect, &st);
    crate::soul_gfx::stage_widgets::paint_surface_style_craft_overlay(
        ui.painter(),
        rect,
        tp,
        eff_surface,
        elapsed,
    );
}

const WORKSHOP_SURFACE_STYLES: &[(&str, &str)] = &[
    ("glass", "磨砂玻璃"),
    ("liquid-glass", "液态折射"),
    ("paper", "宣纸乌丝"),
    ("chamfer", "战术斜切"),
    ("bookmark", "手账书签"),
    ("double-rim", "极光双线"),
    ("solid", "纯色素面"),
    ("tactical-hud", "战术终端"),
];

/// 自定义调色工坊 + `.soultheme` 打包导入 + `.microrig` 活体校验台 + GitHub CLI 一键提 PR。
fn render_theme_workshop_drawer(
    ui: &mut Ui,
    state: &mut ThemeCenterState,
    tp: &ThemePalette,
    eff_pal: &ThemePalette,
    elapsed: f32,
    out: &mut ThemeCenterOutput,
) {
    let dropped_paths: Vec<std::path::PathBuf> = ui.ctx().input(|i| {
        i.raw
            .dropped_files
            .iter()
            .filter_map(|f| f.path.clone())
            .collect()
    });
    for p in dropped_paths {
        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        if ext == "microrig" {
            state.microrig_path = p.display().to_string();
        } else if ext == "soultheme" || ext == "json" {
            state.import_file_path = p.display().to_string();
        }
    }

    let hovered_soultheme = ui.ctx().input(|i| !i.raw.hovered_files.is_empty());

    themed_sdf_section(ui, tp, eff_pal.accent_highlight, 15, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(bold_text(
                "主题工坊 · 自定义与打包投稿",
                type_scale::TITLE,
                tp.text_primary,
            ));
            semantic_badge(ui, tp, "agentsoul.theme/v1", eff_pal.accent_highlight);
            semantic_badge(ui, tp, "免重编译动态主题", eff_pal.accent_secondary);
            semantic_badge(ui, tp, "本地字体提示", tp.semantic_ok);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if action_pill_button(
                    ui,
                    Some(IconKind::RefreshSync),
                    "从当前主题克隆",
                    eff_pal.accent_primary,
                    true,
                    elapsed,
                )
                .on_hover_text("复制当前选中主题的 6 核心色板与表面工艺作为新主题起点")
                .clicked()
                {
                    state.workshop =
                        ThemeWorkshopDraft::from_theme_palette(state.draft_theme, eff_pal);
                    state.set_feedback("已从当前主题克隆至工坊草稿", true, elapsed);
                }
            });
        });

        ui.add_space(8.0);

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
            workshop_text_input(
                ui,
                tp,
                "主题 ID",
                &mut state.workshop.id,
                "如 my-aurora-study",
                150.0,
            );
            workshop_text_input(
                ui,
                tp,
                "名称",
                &mut state.workshop.name,
                "主题展示名称",
                150.0,
            );
            workshop_text_input(
                ui,
                tp,
                "作者",
                &mut state.workshop.author,
                "署名或 GitHub ID",
                120.0,
            );
        });

        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 5.0);
            ui.label(
                RichText::new("极性:")
                    .size(scaled_px(type_scale::CAPTION))
                    .color(tp.text_secondary),
            );
            for (val, lbl) in [("dark", "深色 (dark)"), ("light", "浅色 (light)")] {
                if interactive_chip(
                    ui,
                    tp,
                    lbl,
                    state.workshop.color_scheme.eq_ignore_ascii_case(val),
                    tp.accent_primary,
                )
                .clicked()
                {
                    state.workshop.color_scheme = val.to_string();
                }
            }
            ui.add_space(8.0);
            ui.label(
                RichText::new("表面工艺:")
                    .size(scaled_px(type_scale::CAPTION))
                    .color(tp.text_secondary),
            );
            for &(code, lbl) in WORKSHOP_SURFACE_STYLES {
                if interactive_chip(
                    ui,
                    tp,
                    lbl,
                    state.workshop.surface_style.eq_ignore_ascii_case(code),
                    tp.accent_secondary,
                )
                .clicked()
                {
                    state.workshop.surface_style = code.to_string();
                }
            }
            ui.add_space(8.0);
            ui.label(
                RichText::new("圆角:")
                    .size(scaled_px(type_scale::CAPTION))
                    .color(tp.text_secondary),
            );
            let rad_lbl = format!("{} px", state.workshop.radius_px.round() as i32);
            themed_range_slider(
                ui,
                tp,
                &mut state.workshop.radius_px,
                0.0,
                24.0,
                1.0,
                &rad_lbl,
                tp.accent_primary,
            );
        });

        ui.add_space(8.0);
        ui.label(
            RichText::new("核心 6 色 Token（输入 #RRGGBB 实时预览色块与 WCAG 2.1 对比度）:")
                .size(scaled_px(type_scale::CAPTION))
                .color(tp.text_secondary),
        );
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
            workshop_hex_field(ui, tp, "画布底色", &mut state.workshop.canvas_hex);
            workshop_hex_field(ui, tp, "卡片面", &mut state.workshop.card_hex);
            workshop_hex_field(ui, tp, "主正文", &mut state.workshop.text_hex);
            workshop_hex_field(ui, tp, "次正文", &mut state.workshop.text_muted_hex);
            workshop_hex_field(ui, tp, "主强调", &mut state.workshop.accent_hex);
            workshop_hex_field(ui, tp, "辅强调", &mut state.workshop.accent_secondary_hex);
        });

        ui.add_space(6.0);
        if let Some((r_text, r_muted, r_accent)) = state.workshop.wcag_preview() {
            let text_ok = r_text >= 4.5;
            let muted_ok = r_muted >= 4.5;
            let accent_ok = r_accent >= 3.0;
            let all_ok = text_ok && muted_ok;
            Frame::NONE
                .fill(palette::mix_color(
                    tp.surface_2,
                    if all_ok {
                        tp.semantic_ok
                    } else {
                        tp.semantic_warn
                    },
                    0.10,
                    224,
                ))
                .stroke(Stroke::new(
                    1.0_f32,
                    palette::with_alpha(
                        if all_ok {
                            tp.semantic_ok
                        } else {
                            tp.semantic_warn
                        },
                        160,
                    ),
                ))
                .corner_radius(tp.chip_radius())
                .inner_margin(Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
                        semantic_badge(
                            ui,
                            tp,
                            if all_ok {
                                "WCAG 2.1 AA 通过"
                            } else {
                                "WCAG 对比度不足"
                            },
                            if all_ok {
                                tp.semantic_ok
                            } else {
                                tp.semantic_err
                            },
                        );
                        ui.label(mono_meta(
                            format!("主正文/卡片 {r_text:.2}:1 (>=4.5)"),
                            type_scale::CAPTION,
                            if text_ok {
                                tp.semantic_ok
                            } else {
                                tp.semantic_err
                            },
                        ));
                        ui.label(mono_meta(
                            format!("次正文/卡片 {r_muted:.2}:1 (>=4.5)"),
                            type_scale::CAPTION,
                            if muted_ok {
                                tp.semantic_ok
                            } else {
                                tp.semantic_warn
                            },
                        ));
                        ui.label(mono_meta(
                            format!("主强调/底色 {r_accent:.2}:1 (>=3.0)"),
                            type_scale::CAPTION,
                            if accent_ok {
                                tp.accent_primary
                            } else {
                                tp.semantic_warn
                            },
                        ));
                    });
                });
        } else {
            ui.label(
                RichText::new("请输入合法 6 位 Hex 色值（如 #0E1624）以实时计算 WCAG 2.1 对比度。")
                    .size(scaled_px(type_scale::CAPTION))
                    .color(tp.semantic_warn),
            );
        }

        // ── PR 标题与投稿说明 + GitHub CLI 一键提 PR 主工作流 ──────────────────
        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
            workshop_text_input(
                ui,
                tp,
                "PR 标题",
                &mut state.gh_pr_title,
                "留空将自动生成 feat(themes): add community theme ...",
                260.0,
            );
            workshop_text_input(
                ui,
                tp,
                "投稿说明",
                &mut state.gh_pr_notes,
                "简述设计灵感、适用场景与配色特点（自动过隐私脱敏）...",
                280.0,
            );
        });

        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);

            if action_pill_button(
                ui,
                Some(IconKind::Sparkles),
                if state.gh_pr_busy {
                    "正在通过 gh 提交 PR..."
                } else {
                    "通过 GitHub CLI 一键提 PR"
                },
                tp.semantic_ok,
                !state.gh_pr_busy,
                elapsed,
            )
            .on_hover_text("调用 POST /api/github/theme-pr：自动校验 WCAG + <=2MB + 隐私门禁，通过本机 gh CLI 一键创建 PR（未登录自动降级 Web 引导链接）")
            .clicked()
                && !state.gh_pr_busy
            {
                state.gh_pr_busy = true;
                let manifest = state.workshop.build_manifest_value();
                let title = if state.gh_pr_title.trim().is_empty() {
                    format!(
                        "feat(themes): add community theme \"{}\" ({})",
                        state.workshop.name.trim(),
                        state.workshop.id.trim().to_ascii_lowercase()
                    )
                } else {
                    state.gh_pr_title.trim().to_string()
                };
                let notes = state.gh_pr_notes.trim().to_string();
                out.action = Some(ThemeCenterAction::SubmitThemePrViaGh {
                    manifest,
                    title,
                    notes,
                });
            }

            if action_pill_button(
                ui,
                Some(IconKind::Check),
                "保存到本地主题库",
                tp.accent_primary,
                false,
                elapsed,
            )
            .on_hover_text("校验并写入本地用户主题目录（POST /api/themes/import）")
            .clicked()
            {
                let manifest = state.workshop.build_manifest_value();
                out.action = Some(ThemeCenterAction::ImportThemePayload(serde_json::json!({
                    "manifest": manifest,
                    "activate": false,
                })));
            }

            if action_pill_button(
                ui,
                Some(IconKind::ArkShield),
                if state.package_busy {
                    "打包中..."
                } else {
                    "一键打包 .soultheme"
                },
                tp.accent_secondary,
                !state.package_busy,
                elapsed,
            )
            .on_hover_text("生成含 SHA256 与 2MB PR 体积体检的标准 .soultheme 单文件")
            .clicked()
                && !state.package_busy
            {
                state.package_busy = true;
                let manifest = state.workshop.build_manifest_value();
                out.action = Some(ThemeCenterAction::PackageTheme(serde_json::json!({
                    "manifest": manifest,
                })));
            }

            if action_pill_button(
                ui,
                Some(IconKind::InkLedger),
                if state.pr_busy {
                    "生成投稿包中..."
                } else {
                    "生成本地 PR 投稿包"
                },
                tp.accent_highlight,
                false,
                elapsed,
            )
            .on_hover_text("校验 <=2MB 与 WCAG 后导出本地投稿目录与 PR 模板（POST /api/themes/prepare-pr）")
            .clicked()
                && !state.pr_busy
            {
                state.pr_busy = true;
                let manifest = state.workshop.build_manifest_value();
                out.action = Some(ThemeCenterAction::PrepareThemePr(serde_json::json!({
                    "manifest": manifest,
                })));
            }
        });

        // GitHub CLI PR 回执展示区
        if state.last_gh_pr_url.is_some() || state.last_gh_pr_msg.is_some() {
            ui.add_space(8.0);
            let has_url = state
                .last_gh_pr_url
                .as_deref()
                .is_some_and(|u| u.starts_with("https://"));
            let col = if has_url {
                tp.semantic_ok
            } else {
                tp.semantic_warn
            };
            Frame::NONE
                .fill(palette::mix_color(tp.surface_2, col, 0.10, 226))
                .stroke(Stroke::new(1.0_f32, palette::with_alpha(col, 175)))
                .corner_radius(tp.chip_radius())
                .inner_margin(Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(8.0, 5.0);
                        semantic_badge(
                            ui,
                            tp,
                            if has_url {
                                "GitHub PR 链接已生成"
                            } else {
                                "GitHub CLI PR 回执"
                            },
                            col,
                        );
                        if let Some(ref msg) = state.last_gh_pr_msg {
                            ui.label(
                                RichText::new(msg)
                                    .size(scaled_px(type_scale::CAPTION))
                                    .color(tp.text_primary),
                            );
                        }
                    });
                    if let Some(ref pr_url) = state.last_gh_pr_url.clone() {
                        ui.add_space(5.0);
                        ui.label(mono_meta(
                            pr_url.as_str(),
                            type_scale::CAPTION,
                            tp.accent_primary,
                        ));
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            if interactive_chip(ui, tp, "复制 PR 链接", false, tp.accent_secondary)
                                .clicked()
                            {
                                ui.ctx().copy_text(pr_url.clone());
                                state.set_feedback("已复制 GitHub PR 链接", true, elapsed);
                            }
                            if pr_url.starts_with("https://")
                                && action_pill_button(
                                    ui,
                                    Some(IconKind::Sparkles),
                                    "打开 GitHub PR 提交页",
                                    tp.accent_primary,
                                    true,
                                    elapsed,
                                )
                                .clicked()
                            {
                                out.action =
                                    Some(ThemeCenterAction::OpenExternalUrl(pr_url.clone()));
                            }
                        });
                    }
                });
        }

        // 导入 .soultheme / .json 文件（含 Wave 9 v1.1 拖放导入与本地字体提示卡）
        ui.add_space(10.0);
        let drop_accent = if hovered_soultheme {
            tp.accent_primary
        } else {
            tp.accent_secondary
        };
        Frame::NONE
            .fill(palette::mix_color(
                tp.surface_2,
                drop_accent,
                if hovered_soultheme { 0.16 } else { 0.08 },
                228,
            ))
            .stroke(Stroke::new(
                if hovered_soultheme { 1.6_f32 } else { 1.0_f32 },
                palette::with_alpha(drop_accent, if hovered_soultheme { 220 } else { 150 }),
            ))
            .corner_radius(tp.chip_radius())
            .inner_margin(Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
                    semantic_badge(ui, tp, "免重编译动态主题", tp.accent_primary);
                    semantic_badge(ui, tp, "本地字体提示", tp.semantic_ok);
                    ui.label(bold_text(
                        "拖拽 .soultheme v1.1 即可免重编译导入",
                        type_scale::CAPTION,
                        tp.text_primary,
                    ));
                });
                ui.add_space(3.0);
                ui.label(
                    RichText::new("支持本地字体环境变量 AGENT_SOUL_DISPLAY_FONT（不打包受限字体）")
                        .size(scaled_px(type_scale::CAPTION))
                        .color(tp.text_secondary),
                );
            });
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 5.0);
            workshop_text_input(
                ui,
                tp,
                "导入文件路径",
                &mut state.import_file_path,
                "输入或拖入 .soultheme / .json 文件路径...",
                300.0,
            );
            if action_pill_button(
                ui,
                Some(IconKind::Layers),
                "一键导入 .soultheme",
                tp.accent_secondary,
                !state.import_file_path.trim().is_empty(),
                elapsed,
            )
            .clicked()
                && !state.import_file_path.trim().is_empty()
            {
                let p = state.import_file_path.trim().trim_matches('"');
                match std::fs::read_to_string(p) {
                    Ok(raw) => match serde_json::from_str::<Value>(&raw) {
                        Ok(val) => {
                            out.action = Some(ThemeCenterAction::ImportThemePayload(val));
                        }
                        Err(e) => {
                            state.set_feedback(
                                format!("解析主题文件 JSON 失败: {e}"),
                                false,
                                elapsed,
                            );
                        }
                    },
                    Err(e) => {
                        state.set_feedback(format!("读取主题文件失败: {e}"), false, elapsed);
                    }
                }
            }
        });

        if let Some(pkg) = state.last_package.clone() {
            ui.add_space(8.0);
            let col = if pkg.ok && pkg.pr_eligible {
                tp.semantic_ok
            } else if pkg.ok {
                tp.semantic_warn
            } else {
                tp.semantic_err
            };
            Frame::NONE
                .fill(palette::mix_color(tp.surface_2, col, 0.09, 224))
                .stroke(Stroke::new(1.0_f32, palette::with_alpha(col, 165)))
                .corner_radius(tp.chip_radius())
                .inner_margin(Margin::symmetric(10, 7))
                .show(ui, |ui| {
                    if pkg.ok {
                        ui.horizontal_wrapped(|ui| {
                            semantic_badge(ui, tp, ".soultheme 已打包", tp.semantic_ok);
                            semantic_badge(
                                ui,
                                tp,
                                if pkg.pr_eligible {
                                    "<= 2MB PR 绿灯"
                                } else {
                                    "超过 2MB · 建议外链资产"
                                },
                                if pkg.pr_eligible {
                                    tp.semantic_ok
                                } else {
                                    tp.semantic_warn
                                },
                            );
                            ui.label(mono_meta(
                                format!("{:.1} KB", pkg.size_bytes as f64 / 1024.0),
                                type_scale::CAPTION,
                                tp.text_secondary,
                            ));
                        });
                        ui.add_space(3.0);
                        ui.label(mono_meta(
                            format!("路径: {}", pkg.file_path),
                            type_scale::CAPTION,
                            tp.text_primary,
                        ));
                        let sha_short: String = pkg.sha256.chars().take(24).collect();
                        ui.horizontal_wrapped(|ui| {
                            ui.label(mono_meta(
                                format!("SHA256: {sha_short}..."),
                                type_scale::CAPTION,
                                tp.text_muted,
                            ));
                            if interactive_chip(ui, tp, "复制路径", false, tp.accent_secondary)
                                .clicked()
                            {
                                ui.ctx().copy_text(pkg.file_path.clone());
                                state.set_feedback("已复制 .soultheme 打包路径", true, elapsed);
                            }
                            if interactive_chip(ui, tp, "复制 SHA256", false, tp.accent_primary)
                                .clicked()
                            {
                                ui.ctx().copy_text(pkg.sha256.clone());
                                state.set_feedback("已复制 SHA256 校验值", true, elapsed);
                            }
                        });
                    } else {
                        ui.label(
                            RichText::new(format!(
                                "打包失败: {}",
                                pkg.error.as_deref().unwrap_or("校验未通过")
                            ))
                            .size(scaled_px(type_scale::CAPTION))
                            .color(tp.semantic_err),
                        );
                    }
                });
        }

        if let Some(pr) = state.last_pr.clone() {
            ui.add_space(8.0);
            let col = if pr.ok && pr.within_git_limit {
                tp.semantic_ok
            } else {
                tp.semantic_warn
            };
            Frame::NONE
                .fill(palette::mix_color(tp.surface_2, col, 0.09, 224))
                .stroke(Stroke::new(1.0_f32, palette::with_alpha(col, 165)))
                .corner_radius(tp.chip_radius())
                .inner_margin(Margin::symmetric(10, 7))
                .show(ui, |ui| {
                    if pr.ok {
                        ui.horizontal_wrapped(|ui| {
                            semantic_badge(ui, tp, "PR 投稿目录已就绪", tp.semantic_ok);
                            semantic_badge(
                                ui,
                                tp,
                                if pr.within_git_limit {
                                    "<= 2MB 绿灯"
                                } else {
                                    "超 2MB 需拆外链"
                                },
                                if pr.within_git_limit {
                                    tp.semantic_ok
                                } else {
                                    tp.semantic_warn
                                },
                            );
                            ui.label(mono_meta(
                                format!(
                                    "{} 个文件 · {:.1} KB",
                                    pr.files.len(),
                                    pr.size_bytes as f64 / 1024.0
                                ),
                                type_scale::CAPTION,
                                tp.text_secondary,
                            ));
                        });
                        ui.add_space(3.0);
                        ui.label(mono_meta(
                            format!("导出目录: {}", pr.submission_dir),
                            type_scale::CAPTION,
                            tp.text_primary,
                        ));
                        if !pr.gh_command.is_empty() {
                            ui.label(mono_meta(
                                format!("gh 命令: {}", pr.gh_command),
                                type_scale::CAPTION,
                                tp.text_muted,
                            ));
                        }
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            if !pr.gh_command.is_empty()
                                && interactive_chip(
                                    ui,
                                    tp,
                                    "复制 gh 命令",
                                    false,
                                    tp.accent_secondary,
                                )
                                .clicked()
                            {
                                ui.ctx().copy_text(pr.gh_command.clone());
                                state.set_feedback("已复制 gh PR 命令", true, elapsed);
                            }
                            if !pr.github_pr_url.is_empty()
                                && action_pill_button(
                                    ui,
                                    Some(IconKind::Sparkles),
                                    "打开 GitHub PR 提交页",
                                    tp.accent_primary,
                                    true,
                                    elapsed,
                                )
                                .clicked()
                            {
                                out.action = Some(ThemeCenterAction::OpenExternalUrl(
                                    pr.github_pr_url.clone(),
                                ));
                            }
                        });
                    } else {
                        ui.label(
                            RichText::new(format!(
                                "生成投稿包失败: {}",
                                pr.error.as_deref().unwrap_or("未通过门禁")
                            ))
                            .size(scaled_px(type_scale::CAPTION))
                            .color(tp.semantic_err),
                        );
                    }
                });
        }

        // ── 活体 `.microrig` 预览校验台 ──────────────────────────────────────
        ui.add_space(12.0);
        ui.separator();
        ui.add_space(10.0);

        ui.horizontal_wrapped(|ui| {
            ui.label(bold_text(
                "活体 .microrig 预览校验台",
                type_scale::BODY,
                tp.text_primary,
            ));
            semantic_badge(
                ui,
                tp,
                "MicroRig v4 · CRC32 & 隐私门禁",
                tp.accent_secondary,
            );
        });
        ui.add_space(5.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 5.0);
            workshop_text_input(
                ui,
                tp,
                ".microrig 路径",
                &mut state.microrig_path,
                "输入或拖入本地 .microrig 文件路径...",
                320.0,
            );
            if action_pill_button(
                ui,
                Some(IconKind::Check),
                if state.microrig_busy {
                    "校验中..."
                } else {
                    "校验 .microrig"
                },
                tp.accent_secondary,
                !state.microrig_busy && !state.microrig_path.trim().is_empty(),
                elapsed,
            )
            .clicked()
                && !state.microrig_busy
                && !state.microrig_path.trim().is_empty()
            {
                state.microrig_busy = true;
                out.action = Some(ThemeCenterAction::ValidateMicroRig(
                    state.microrig_path.trim().trim_matches('"').to_string(),
                ));
            }
        });

        if let Some(mr) = state.last_microrig.clone() {
            ui.add_space(8.0);
            let mr_ok = mr.ok && mr.crc_verified && mr.privacy_clean;
            let col = if mr_ok {
                tp.semantic_ok
            } else {
                tp.semantic_err
            };
            Frame::NONE
                .fill(palette::mix_color(tp.surface_2, col, 0.09, 224))
                .stroke(Stroke::new(1.0_f32, palette::with_alpha(col, 165)))
                .corner_radius(tp.chip_radius())
                .inner_margin(Margin::symmetric(10, 7))
                .show(ui, |ui| {
                    if mr.ok {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                            semantic_badge(
                                ui,
                                tp,
                                &format!(
                                    "格式 v{} / Schema v{}",
                                    mr.format_version, mr.schema_version
                                ),
                                tp.accent_primary,
                            );
                            semantic_badge(
                                ui,
                                tp,
                                if mr.crc_verified {
                                    "CRC32 通过"
                                } else {
                                    "CRC32 失败"
                                },
                                if mr.crc_verified {
                                    tp.semantic_ok
                                } else {
                                    tp.semantic_err
                                },
                            );
                            semantic_badge(
                                ui,
                                tp,
                                if mr.privacy_clean {
                                    "隐私零命中"
                                } else {
                                    "疑似含隐私路径"
                                },
                                if mr.privacy_clean {
                                    tp.semantic_ok
                                } else {
                                    tp.semantic_err
                                },
                            );
                            ui.label(mono_meta(
                                format!(
                                    "{} · {:.2} MB · {} 姿态 · {} 过渡视频 · {} Blob",
                                    mr.file_name,
                                    mr.size_bytes as f64 / (1024.0 * 1024.0),
                                    mr.pose_count,
                                    mr.transition_clip_count,
                                    mr.blob_count,
                                ),
                                type_scale::CAPTION,
                                tp.text_primary,
                            ));
                        });
                        if !mr.poses.is_empty() {
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.label(mono_meta(
                                    "姿态清单:",
                                    type_scale::CAPTION,
                                    tp.text_muted,
                                ));
                                for pose in &mr.poses {
                                    semantic_badge(ui, tp, pose, tp.accent_secondary);
                                }
                            });
                        }
                        if mr.requires_external_hosting {
                            let ext_tpl = serde_json::json!({
                                "externalAssets": {
                                    "microrig": {
                                        "url": format!("https://github.com/<owner>/<repo>/releases/download/v1/{}", mr.file_name),
                                        "sizeBytes": mr.size_bytes,
                                        "formatVersion": mr.format_version,
                                        "sha256": "<请填入本地计算的 sha256>"
                                    }
                                }
                            });
                            let ext_str = serde_json::to_string_pretty(&ext_tpl).unwrap_or_default();
                            ui.add_space(6.0);
                            ui.horizontal_wrapped(|ui| {
                                semantic_badge(
                                    ui,
                                    tp,
                                    "体积 > 2MB · 请使用外链托管",
                                    tp.semantic_warn,
                                );
                                if interactive_chip(
                                    ui,
                                    tp,
                                    "复制 externalAssets.microrig 模板",
                                    false,
                                    tp.accent_highlight,
                                )
                                .clicked()
                                {
                                    ui.ctx().copy_text(ext_str.clone());
                                    state.set_feedback(
                                        "已复制 externalAssets.microrig 外链模板",
                                        true,
                                        elapsed,
                                    );
                                }
                            });
                            ui.label(mono_meta(ext_str, type_scale::CAPTION, tp.text_secondary));
                        }
                    } else {
                        ui.label(
                            RichText::new(format!(
                                "活体容器校验未通过: {}",
                                mr.error.as_deref().unwrap_or("非法或损坏的 .microrig 文件")
                            ))
                            .size(scaled_px(type_scale::CAPTION))
                            .color(tp.semantic_err),
                        );
                    }
                });
        }
    });
}

fn workshop_text_input(
    ui: &mut Ui,
    tp: &ThemePalette,
    label: &str,
    val: &mut String,
    hint: &str,
    width: f32,
) {
    ui.label(
        RichText::new(format!("{label}:"))
            .size(scaled_px(type_scale::CAPTION))
            .color(tp.text_secondary),
    );
    Frame::NONE
        .fill(tp.bg_input)
        .stroke(Stroke::new(1.0_f32, tp.border_glass))
        .corner_radius(tp.badge_radius())
        .inner_margin(Margin::symmetric(8, 4))
        .show(ui, |ui| {
            ui.add(
                TextEdit::singleline(val)
                    .frame(false)
                    .hint_text(hint)
                    .desired_width(width),
            );
        });
}

fn workshop_hex_field(ui: &mut Ui, tp: &ThemePalette, label: &str, hex: &mut String) {
    let parsed = parse_hex_color(hex);
    Frame::NONE
        .fill(palette::with_alpha(tp.surface_2, 210))
        .stroke(Stroke::new(
            1.0_f32,
            if parsed.is_some() {
                tp.hairline
            } else {
                tp.semantic_err
            },
        ))
        .corner_radius(tp.badge_radius())
        .inner_margin(Margin::symmetric(7, 4))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                let (dot, _) = ui.allocate_exact_size(vec2(13.0, 13.0), Sense::hover());
                ui.painter().rect_filled(
                    dot,
                    CornerRadius::same(3),
                    parsed.unwrap_or(tp.semantic_err),
                );
                ui.painter().rect_stroke(
                    dot,
                    CornerRadius::same(3),
                    Stroke::new(0.8_f32, palette::with_alpha(tp.text_primary, 110)),
                    StrokeKind::Inside,
                );
                ui.label(
                    RichText::new(label)
                        .size(scaled_px(type_scale::CAPTION))
                        .color(tp.text_secondary),
                );
                ui.add(
                    TextEdit::singleline(hex)
                        .frame(false)
                        .font(FontId::monospace(scaled_px(type_scale::CAPTION)))
                        .desired_width(64.0),
                );
            });
        });
}

/// 社区与自制主题画廊（支持切换、载入工坊二次编辑、删除）。
fn render_community_themes_gallery(
    ui: &mut Ui,
    state: &mut ThemeCenterState,
    tp: &ThemePalette,
    elapsed: f32,
    out: &mut ThemeCenterOutput,
) {
    themed_sdf_section(ui, tp, tp.accent_secondary, 14, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(bold_text(
                format!("社区与本地主题画廊 ({})", state.remote_themes.len()),
                type_scale::BODY,
                tp.text_primary,
            ));
            semantic_badge(ui, tp, "支持切换 · 二次编辑", tp.accent_secondary);
        });
        ui.add_space(8.0);

        let entries = state.remote_themes.clone();
        for entry in &entries {
            let is_active = state
                .active_remote_theme_id
                .as_deref()
                .is_some_and(|a| a.eq_ignore_ascii_case(&entry.id));
            Frame::NONE
                .fill(if is_active {
                    palette::mix_color(tp.surface_2, tp.accent_primary, 0.12, 232)
                } else {
                    palette::with_alpha(tp.surface_2, 206)
                })
                .stroke(Stroke::new(
                    1.0_f32,
                    if is_active {
                        tp.accent_primary
                    } else {
                        tp.hairline
                    },
                ))
                .corner_radius(tp.chip_radius())
                .inner_margin(Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
                        for col in entry.swatches {
                            let (r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                            ui.painter().rect_filled(r, CornerRadius::same(3), col);
                            ui.painter().rect_stroke(
                                r,
                                CornerRadius::same(3),
                                Stroke::new(0.8_f32, palette::with_alpha(tp.text_primary, 96)),
                                StrokeKind::Inside,
                            );
                        }
                        ui.label(bold_text(
                            entry.name.as_str(),
                            type_scale::CAPTION,
                            tp.text_primary,
                        ));
                        ui.label(mono_meta(
                            format!(
                                "{} · by {} · {} · {}",
                                entry.id, entry.author, entry.color_scheme, entry.surface_style
                            ),
                            type_scale::CAPTION,
                            tp.text_muted,
                        ));
                        if is_active {
                            semantic_badge(ui, tp, "当前生效", tp.semantic_ok);
                        }
                        if entry.builtin {
                            semantic_badge(ui, tp, "本地主题", tp.accent_secondary);
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if !entry.builtin
                                && interactive_chip(ui, tp, "删除", false, tp.semantic_err)
                                    .on_hover_text("从用户主题目录删除此社区主题")
                                    .clicked()
                            {
                                out.action =
                                    Some(ThemeCenterAction::DeleteRemoteTheme(entry.id.clone()));
                            }
                            if interactive_chip(ui, tp, "载入工坊", false, tp.accent_secondary)
                                .on_hover_text("载入到打包投稿工坊继续调整并重新打包")
                                .clicked()
                            {
                                state.workshop = ThemeWorkshopDraft::from_community_entry(entry);
                                state.active_tab = ThemeCenterTab::PackageAndPr;
                                state.set_feedback(
                                    format!("已将「{}」载入打包投稿工坊", entry.name),
                                    true,
                                    elapsed,
                                );
                            }
                            if action_pill_button(
                                ui,
                                Some(IconKind::Check),
                                "应用此主题",
                                tp.accent_primary,
                                !is_active,
                                elapsed,
                            )
                            .clicked()
                            {
                                out.action =
                                    Some(ThemeCenterAction::ActivateRemoteTheme(entry.id.clone()));
                            }
                        });
                    });
                });
            ui.add_space(5.0);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{
        active_theme, active_theme_overrides, apply_theme_with_overrides, set_active_theme,
        set_active_theme_overrides,
    };
    use crate::ui_kit::check_text_no_tofu_symbols;
    use egui::{Event, RawInput};

    #[test]
    fn ui_preset_soultheme_export_roundtrips_layout_through_runtime_validation() {
        let source_theme = ThemeId::AbyssalBiolume;
        let layout = serde_json::json!({
            "homeArc": true,
            "floatingTopBar": false,
            "sidebarStyle": "island",
            "welcomeLayout": "island"
        });
        let manifest = build_ui_preset_theme_manifest(
            "community-ui-export",
            source_theme.display_name(),
            "astral-island",
            DesktopShellMode::TideArc,
            &layout,
            &source_theme.palette(),
        );
        assert_eq!(manifest["schema"], "agentsoul.theme/v1.2");
        assert_eq!(manifest["uiPreset"]["id"], "astral-island");
        let snapshot = crate::theme_runtime_v11::ThemeSnapshot {
            revision: 1,
            digest: "ui-preset-export-test".to_string(),
            active_theme_id: "community-ui-export".to_string(),
            manifest,
            overrides: None,
        };
        let resolved = crate::theme_runtime_v11::resolve_theme_snapshot(&snapshot)
            .expect("exported v1.2 preset manifest should pass runtime validation");
        assert_eq!(resolved.shell_profile.as_deref(), Some("tide-arc"));
        assert_eq!(resolved.ui_preset.as_ref().map(|preset| preset.id.as_str()), Some("astral-island"));
        assert_eq!(resolved.ui_preset.unwrap().layout, layout);
    }

    #[test]
    fn p2_04_tide_r2_preview_restores_the_original_shell_mode() {
        let mut state =
            ThemeCenterState::new(ThemeId::ObsidianPrism, ThemeOverrides::default());
        state.persisted_shell_mode = DesktopShellMode::Classic;
        state.draft_shell_mode = DesktopShellMode::Classic;
        state.enter_preview_key(
            ThemeKey::Builtin(ThemeId::TideLetterR2),
            ThemeId::TideLetterR2,
            ThemeOverrides::default(),
        );
        state.preview_shell_mode(DesktopShellMode::TideArc);

        assert_eq!(state.draft_shell_mode, DesktopShellMode::TideArc);
        assert!(state.revert_preview_key().is_some());
        assert_eq!(state.draft_shell_mode, DesktopShellMode::Classic);
        assert_eq!(state.persisted_shell_mode, DesktopShellMode::Classic);
        assert!(!state.is_previewing());
    }

    #[test]
    fn remote_gallery_keeps_local_tide_r2_entry_available() {
        let mut state = ThemeCenterState::new(ThemeId::default(), ThemeOverrides::default());
        state.update_remote_themes_from_values(&[], None);
        let tide = state
            .remote_themes
            .iter()
            .find(|entry| entry.id == "tide-r2")
            .expect("local Tide R2 entry should be present without Core data");
        assert!(tide.builtin);
        assert_eq!(tide.name, "潮汐来信 · Tide R2");
        assert_eq!(
            tide.swatches[2],
            crate::theme::tide_r2_palette().accent_primary
        );
    }

    #[test]
    fn theme_center_all_static_labels_zero_tofu() {
        for label in THEME_CENTER_UI_LABELS {
            assert!(
                check_text_no_tofu_symbols(label),
                "theme_center.rs 静态标签含易乱码符号: {label}"
            );
        }
        for tab in ThemeCenterTab::ALL {
            assert!(check_text_no_tofu_symbols(tab.label_zh()));
            assert!(check_text_no_tofu_symbols(tab.subtitle_zh()));
        }
        for tab in ThemeFilterTab::ALL {
            assert!(check_text_no_tofu_symbols(tab.label_zh()));
        }
        for t in ThemeId::ALL {
            assert!(check_text_no_tofu_symbols(avatar_display_name(t)));
            assert!(check_text_no_tofu_symbols(widget_style_label(
                t.widget_style()
            )));
            assert!(check_text_no_tofu_symbols(surface_craft_label(
                &t.palette(),
                None
            )));
        }
    }

    #[test]
    fn theme_center_headless_renders_all_eleven_themes_and_four_tabs_without_panic() {
        let _guard = crate::theme::TEST_GLOBAL_THEME_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let prev_theme = active_theme();
        let prev_ov = active_theme_overrides();
        let ctx = egui::Context::default();

        for theme in ThemeId::ALL {
            let ov = ThemeOverrides::default();
            apply_theme_with_overrides(&ctx, theme, &ov);
            let mut st = ThemeCenterState::new(theme, ov);
            st.customize_expanded = true;

            for tab in ThemeCenterTab::ALL {
                st.active_tab = tab;
                let output = ctx.run(RawInput::default(), |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let res = render_theme_center(ui, &mut st, None, 1.25);
                        assert!(res.action.is_none());
                    });
                });
                assert!(
                    !output.shapes.is_empty(),
                    "ThemeCenter 在主题 {:?} / 分页 {:?} 下应产出有效绘制图元",
                    theme,
                    tab
                );
            }
        }

        set_active_theme(prev_theme);
        set_active_theme_overrides(prev_ov);
    }

    #[test]
    fn theme_center_preview_and_esc_revert_restores_exact_snapshot() {
        let _guard = crate::theme::TEST_GLOBAL_THEME_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let prev_theme = active_theme();
        let prev_ov = active_theme_overrides();

        let orig_theme = ThemeId::AbyssalBiolume;
        let orig_ov = ThemeOverrides {
            backdrop_mode: BackdropMode::Ambient,
            font_scale: 1.05,
            ..ThemeOverrides::default()
        };
        let mut st = ThemeCenterState::new(orig_theme, orig_ov.clone());
        assert!(!st.is_previewing());

        let preview_ov = ThemeOverrides {
            palette_theme_id: Some(ThemeId::ObsidianPrism),
            surface_style: Some(SurfaceStyleOverride::DoubleRim),
            glass_blur_px: Some(28),
            backdrop_mode: BackdropMode::Minimal,
            backdrop_opacity: 0.65,
            motion_mode: MotionMode::Reduced,
            font_scale: 1.2,
            sync_avatar_on_theme_change: false,
            ..ThemeOverrides::default()
        };
        st.enter_preview(ThemeId::GeminiStarcat, preview_ov);
        assert!(st.is_previewing());
        assert_eq!(st.draft_theme, ThemeId::GeminiStarcat);

        // 模拟按下 Esc 键触发无痕还原
        let ctx = egui::Context::default();
        apply_theme_with_overrides(&ctx, st.draft_theme, &st.draft_overrides);
        let mut raw = RawInput::default();
        raw.events.push(Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        });

        let mut captured_action = None;
        let _ = ctx.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let res = render_theme_center(ui, &mut st, None, 2.0);
                captured_action = res.action;
            });
        });

        assert_eq!(
            captured_action,
            Some(ThemeCenterAction::RevertPreview {
                theme: orig_theme,
                overrides: orig_ov.clone(),
            })
        );
        assert!(!st.is_previewing());
        assert_eq!(st.draft_theme, orig_theme);
        assert_eq!(st.draft_overrides, orig_ov);

        set_active_theme(prev_theme);
        set_active_theme_overrides(prev_ov);
    }

    #[test]
    fn theme_center_filter_search_and_json_roundtrip() {
        let mut st = ThemeCenterState::new(ThemeId::GeminiStarcat, ThemeOverrides::default());

        assert_eq!(st.filtered_themes(), ThemeId::ALL);
        st.filter = ThemeFilterTab::Dark;
        assert_eq!(st.filtered_themes().len(), 11);
        st.filter = ThemeFilterTab::Light;
        assert_eq!(st.filtered_themes().len(), 5);
        st.filter = ThemeFilterTab::Character;
        assert_eq!(
            st.filtered_themes(),
            vec![
                ThemeId::AbyssalBiolume,
                ThemeId::GeminiStarcat,
                ThemeId::P3rReload,
                ThemeId::IonTide,
            ]
        );

        st.filter = ThemeFilterTab::All;
        st.search_query = "星潮 月蝶".to_string();
        assert_eq!(st.filtered_themes(), vec![ThemeId::IonTide]);
        st.search_query = "starcat".to_string();
        assert_eq!(st.filtered_themes(), vec![ThemeId::GeminiStarcat]);
        st.search_query = "03".to_string();
        assert_eq!(st.filtered_themes(), vec![ThemeId::NeoCeladonEditorial]);
        st.search_query = "p3r".to_string();
        assert_eq!(st.filtered_themes(), vec![ThemeId::P3rReload]);
        st.search_query = "porcelain".to_string();
        assert_eq!(st.filtered_themes(), vec![ThemeId::HorizonPorcelain]);
        st.search_query = "void".to_string();
        assert_eq!(st.filtered_themes(), vec![ThemeId::HorizonVoid]);
        st.search_query.clear();

        // JSON 导出 -> 导入闭环（含 v2.6.0 新增覆写字段）
        let custom_ov = ThemeOverrides {
            palette_theme_id: Some(ThemeId::AstrolabeLattice),
            backdrop_mode: BackdropMode::Ambient,
            backdrop_opacity: 0.72,
            surface_style: Some(SurfaceStyleOverride::LiquidGlass),
            glass_blur_px: Some(32),
            motion_mode: MotionMode::Reduced,
            font_scale: 1.15,
            sync_avatar_on_theme_change: false,
            reading_dim_backdrop: false,
            mood_border_beam: false,
            p3r_wallpaper_slug: Some("deepseek_s2".to_string()),
            p3r_cast_id: Some("claude".to_string()),
        };
        st.enter_preview(ThemeId::GoldenDuskStudy, custom_ov.clone());
        let layout = serde_json::json!({
            "homeArc": true,
            "floatingTopBar": false,
            "sidebarStyle": "island",
            "welcomeLayout": "island"
        });
        st.preview_ui_preset_with_layout(
            "astral-island",
            DesktopShellMode::TideArc,
            layout.clone(),
        );
        let exported = st.export_config_json();

        let mut target = ThemeCenterState::new(ThemeId::AbyssalBiolume, ThemeOverrides::default());
        let (imp_theme, imp_ov) = target
            .import_config_json(&exported)
            .expect("导出 JSON 应无损导入");
        assert_eq!(imp_theme, ThemeId::GoldenDuskStudy);
        assert_eq!(imp_ov, custom_ov);
        assert!(target.is_previewing());
        assert_eq!(target.draft_ui_preset, "astral-island");
        assert_eq!(target.draft_shell_mode, DesktopShellMode::TideArc);
        assert_eq!(target.draft_ui_preset_layout, layout);

        // 兼容 7310 kebab-case surfaceStyle
        let kebab_json = r#"{"activeThemeId":"gemini-starcat","overrides":{"surfaceStyle":"double-rim","backdropMode":"minimal","fontScale":1.1}}"#;
        let (kt, kov) = target
            .import_config_json(kebab_json)
            .expect("应兼容 kebab-case JSON");
        assert_eq!(kt, ThemeId::GeminiStarcat);
        assert_eq!(kov.surface_style, Some(SurfaceStyleOverride::DoubleRim));
        assert_eq!(kov.backdrop_mode, BackdropMode::Minimal);

        // 严格解析新增 3 套主题关键词
        for (raw, expected) in [
            ("p3r", ThemeId::P3rReload),
            ("reload", ThemeId::P3rReload),
            ("persona", ThemeId::P3rReload),
            ("午夜", ThemeId::P3rReload),
            ("horizon", ThemeId::HorizonPorcelain),
            ("porcelain", ThemeId::HorizonPorcelain),
            ("视界", ThemeId::HorizonPorcelain),
            ("瓷白", ThemeId::HorizonPorcelain),
            ("void", ThemeId::HorizonVoid),
            ("黑洞", ThemeId::HorizonVoid),
            ("horizon-void", ThemeId::HorizonVoid),
        ] {
            assert_eq!(
                parse_theme_id_strict(raw).unwrap_or_else(|e| panic!("应识别 {raw}: {e}")),
                expected
            );
        }

        // 拒绝非法 JSON 与无关对象
        assert!(target.import_config_json("").is_err());
        assert!(target.import_config_json("{broken").is_err());
        assert!(target.import_config_json(r#"{"foo":"bar"}"#).is_err());
        assert!(target
            .import_config_json(r#"{"theme":"nonexistent-theme-xyz"}"#)
            .is_err());
    }

    #[test]
    fn theme_center_store_catalog_parsing_and_10s_preview_auto_revert() {
        let _guard = crate::theme::TEST_GLOBAL_THEME_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let prev_theme = active_theme();
        let prev_ov = active_theme_overrides();
        let mut st = ThemeCenterState::new(ThemeId::AbyssalBiolume, ThemeOverrides::default());

        let payload = serde_json::json!({
            "ok": true,
            "source": "remote",
            "themes": [
                {
                    "id": "p3r-reload",
                    "name": "午夜电青 · P3R Reload",
                    "author": "AgentSoul P3R Contributors",
                    "version": "1.0.0",
                    "colorScheme": "dark",
                    "official": false,
                    "installed": true,
                    "tags": ["dark", "chamfer", "p3r"],
                    "externalAssets": {
                        "wallpapers4k": {
                            "filename": "AgentSoul-P3R-18-4K-Wallpapers.zip",
                            "description": "18 张高清双画风壁纸（3200×1800 / 1600×2400）",
                            "sizeBytes": 79457721,
                            "hasUrl": true
                        }
                    }
                },
                {
                    "id": "custom-aurora-glass",
                    "name": "极光玻璃",
                    "author": "Tester",
                    "version": "1.2.0",
                    "description": "通透极光深色社区主题",
                    "colorScheme": "dark",
                    "surface": { "style": "liquid-glass" },
                    "installed": false,
                    "builtin": false,
                    "externalAssetUrl": "https://github.com/cyanwell/dsh-agent-soul/releases/download/v2.6/aurora.zip",
                    "externalAssetLabel": "Aurora 4K Pack (42 MB)",
                    "tokens": {
                        "surface": { "canvas": "#070C18", "card": "#101A2E" },
                        "accent": { "primary": "#49E6FF", "secondary": "#9A85FF" },
                        "text": { "primary": "#F2F7FF" }
                    }
                }
            ]
        });

        st.update_store_catalog_from_value(&payload);
        assert!(st.store_loaded);
        assert!(!st.store_busy);
        assert!(st.store_error.is_none());
        assert_eq!(st.store_themes.len(), 2);

        let p3r = &st.store_themes[0];
        assert_eq!(p3r.id, "p3r-reload");
        assert_eq!(p3r.surface_style, "chamfer");
        assert!(p3r.installed);
        assert_eq!(
            p3r.external_asset_url.as_deref(),
            Some("asset://wallpapers4k")
        );
        assert!(p3r
            .external_asset_label
            .as_deref()
            .unwrap_or("")
            .contains("AgentSoul-P3R-18-4K-Wallpapers.zip"));

        let custom = &st.store_themes[1];
        assert_eq!(custom.id, "custom-aurora-glass");
        assert_eq!(custom.surface_style, "liquid-glass");
        assert!(!custom.installed);
        assert_eq!(
            custom.external_asset_url.as_deref(),
            Some("https://github.com/cyanwell/dsh-agent-soul/releases/download/v2.6/aurora.zip")
        );
        assert_eq!(
            custom.external_asset_label.as_deref(),
            Some("Aurora 4K Pack (42 MB)")
        );

        // 商店 10 秒试穿到期自动无痕还原
        st.active_tab = ThemeCenterTab::OnlineStore;
        st.enter_preview(ThemeId::P3rReload, ThemeOverrides::default());
        st.store_preview_until = Some(15.0);
        assert!(st.is_previewing());

        let ctx = egui::Context::default();
        apply_theme_with_overrides(&ctx, st.draft_theme, &st.draft_overrides);
        let mut captured = None;
        let _ = ctx.run(RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let res = render_theme_center(ui, &mut st, None, 15.5);
                captured = res.action;
            });
        });

        assert_eq!(
            captured,
            Some(ThemeCenterAction::RevertPreview {
                theme: ThemeId::AbyssalBiolume,
                overrides: ThemeOverrides::default(),
            })
        );
        assert!(!st.is_previewing());
        assert!(st.store_preview_until.is_none());

        // 商店错误 JSON 响应写入 store_error 且不清空已有状态
        st.update_store_catalog_from_value(&serde_json::json!({
            "ok": false,
            "error": "网络不可达"
        }));
        assert_eq!(st.store_error.as_deref(), Some("网络不可达"));

        set_active_theme(prev_theme);
        set_active_theme_overrides(prev_ov);
    }

    #[test]
    fn onyx_tokens_reflect_palette_theme_override_live() {
        let _guard = crate::theme::TEST_GLOBAL_THEME_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let prev_theme = active_theme();
        let prev_ov = active_theme_overrides();

        set_active_theme(ThemeId::AbyssalBiolume);
        set_active_theme_overrides(ThemeOverrides::default());
        assert_eq!(
            crate::onyx::onyx().primary,
            ThemeId::AbyssalBiolume.palette().accent_primary
        );

        set_active_theme_overrides(ThemeOverrides {
            palette_theme_id: Some(ThemeId::GeminiStarcat),
            ..ThemeOverrides::default()
        });
        assert_eq!(
            crate::onyx::onyx().primary,
            ThemeId::GeminiStarcat.palette().accent_primary
        );

        set_active_theme(prev_theme);
        set_active_theme_overrides(prev_ov);
    }

    #[test]
    fn p3r_stage_nine_cast_index_cycling_and_style_toggle() {
        let mut st = ThemeCenterState::new(
            ThemeId::P3rReload,
            ThemeOverrides {
                p3r_cast_id: Some("deepseek".to_string()),
                p3r_wallpaper_slug: Some("deepseek_s1".to_string()),
                ..ThemeOverrides::default()
            },
        );
        assert_eq!(st.p3r_selected_idx, 1);
        assert_eq!(st.p3r_style_filter, P3rWallpaperStyle::Portrait);

        // 外部切换 P3R 角色自动对齐 p3r_selected_idx 与画风
        st.sync_external_committed(
            ThemeId::P3rReload,
            ThemeOverrides {
                p3r_cast_id: Some("qwen".to_string()),
                p3r_wallpaper_slug: Some("qwen_s2".to_string()),
                ..ThemeOverrides::default()
            },
        );
        assert_eq!(st.p3r_selected_idx, 5);
        assert_eq!(st.p3r_style_filter, P3rWallpaperStyle::AllOut);

        // 正向 9 步完整循环回到原位
        let start = st.p3r_selected_idx;
        for step in 1..=P3R_CAST_THEMES.len() {
            let next = st.step_p3r_selected(1);
            assert_eq!(next, (start + step) % P3R_CAST_THEMES.len());
        }
        assert_eq!(st.p3r_selected_idx, start);

        // 反向环绕：0 -> 8 -> 7
        st.p3r_selected_idx = 0;
        assert_eq!(st.step_p3r_selected(-1), 8);
        assert_eq!(st.step_p3r_selected(-1), 7);

        // 双画风切换往返
        assert_eq!(st.toggle_p3r_style_filter(), P3rWallpaperStyle::Portrait);
        assert_eq!(st.toggle_p3r_style_filter(), P3rWallpaperStyle::AllOut);

        // 9 位角色展示名与英文副标全部零豆腐块
        for spec in &P3R_CAST_THEMES {
            let (zh, en) = p3r_cast_display_meta(spec);
            assert!(check_text_no_tofu_symbols(zh), "展示名含非法符号: {zh}");
            assert!(check_text_no_tofu_symbols(en), "英文副标含非法符号: {en}");
            assert!(check_text_no_tofu_symbols(spec.tagline));
            assert!(check_text_no_tofu_symbols(spec.arcana));
        }
    }

    #[test]
    fn p3r_stage_keyboard_arrows_enter_preserve_tab_navigation_headless() {
        let _guard = crate::theme::TEST_GLOBAL_THEME_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let prev_theme = active_theme();
        let prev_ov = active_theme_overrides();
        let ctx = egui::Context::default();
        let mut st = ThemeCenterState::new(ThemeId::P3rReload, ThemeOverrides::default());
        st.active_tab = ThemeCenterTab::Flagship11;
        apply_theme_with_overrides(&ctx, st.draft_theme, &st.draft_overrides);

        let send_key = |st: &mut ThemeCenterState, key: Key, t: f32| -> Option<ThemeCenterAction> {
            let mut raw = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1440.0, 900.0))),
                ..RawInput::default()
            };
            raw.events.push(Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            });
            let mut act = None;
            let _ = ctx.run(raw, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    act = render_theme_center(ui, st, None, t).action;
                });
            });
            act
        };

        // ArrowDown: 0 (gemini) -> 1 (deepseek)
        let a1 = send_key(&mut st, Key::ArrowDown, 1.0);
        assert_eq!(st.p3r_selected_idx, 1);
        assert!(st.p3r_slash_wipe_until.is_some());
        match a1 {
            Some(ThemeCenterAction::Preview { theme, overrides }) => {
                assert_eq!(theme, ThemeId::P3rReload);
                assert_eq!(overrides.p3r_cast_id.as_deref(), Some("deepseek"));
            }
            other => panic!("ArrowDown 应触发 Preview，实得: {other:?}"),
        }

        // ArrowUp x2: 1 -> 0 -> 8 (glm)
        let _ = send_key(&mut st, Key::ArrowUp, 1.2);
        assert_eq!(st.p3r_selected_idx, 0);
        let _ = send_key(&mut st, Key::ArrowUp, 1.4);
        assert_eq!(st.p3r_selected_idx, 8);
        assert_eq!(st.draft_overrides.p3r_cast_id.as_deref(), Some("glm"));

        // ArrowRight: AllOut -> Portrait。Tab 留给正常焦点遍历。
        assert_eq!(st.p3r_style_filter, P3rWallpaperStyle::AllOut);
        let a_tab = send_key(&mut st, Key::ArrowRight, 1.8);
        assert_eq!(st.p3r_style_filter, P3rWallpaperStyle::Portrait);
        assert!(matches!(a_tab, Some(ThemeCenterAction::Preview { .. })));

        // Enter: 应用并保存当前角色 (glm)
        let a_enter = send_key(&mut st, Key::Enter, 2.2);
        match a_enter {
            Some(ThemeCenterAction::ApplyAndSave { theme, overrides }) => {
                assert_eq!(theme, ThemeId::P3rReload);
                assert_eq!(overrides.p3r_cast_id.as_deref(), Some("glm"));
            }
            other => panic!("Enter 应触发 ApplyAndSave，实得: {other:?}"),
        }
        assert!(!st.is_previewing());
        assert_eq!(st.persisted_theme, ThemeId::P3rReload);
        assert_eq!(st.persisted_overrides.p3r_cast_id.as_deref(), Some("glm"));
        assert!(send_key(&mut st,Key::Tab,2.3).is_none());
        assert_eq!(st.p3r_style_filter,P3rWallpaperStyle::Portrait);
        st.appearance_layer=AppearanceLayer::Wallpaper;
        assert!(send_key(&mut st,Key::ArrowDown,2.4).is_none());
        assert_eq!(st.p3r_selected_idx,8);

        set_active_theme(prev_theme);
        set_active_theme_overrides(prev_ov);
    }

    #[test]
    fn p3r_stage_headless_renders_wide_1440_and_narrow_1024_without_panic() {
        let _guard = crate::theme::TEST_GLOBAL_THEME_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let prev_theme = active_theme();
        let prev_ov = active_theme_overrides();
        let ctx = egui::Context::default();

        // 覆盖宽屏 1440px（黄金双栏）、常规 1024px（黄金双栏）、极窄 760px（上下退让堆叠）
        let viewports = [vec2(1440.0, 900.0), vec2(1024.0, 768.0), vec2(760.0, 768.0)];

        for &vp in &viewports {
            for (cast_idx, style) in [
                (1usize, P3rWallpaperStyle::AllOut),   // 深色：DeepSeek 鲸禾
                (2usize, P3rWallpaperStyle::Portrait), // 高调浅色：ChatGPT 白龙前辈
                (5usize, P3rWallpaperStyle::AllOut),   // 高调浅色：Qwen 千问
            ] {
                let ov = ThemeOverrides {
                    p3r_cast_id: Some(P3R_CAST_THEMES[cast_idx].id.to_string()),
                    ..ThemeOverrides::default()
                };
                apply_theme_with_overrides(&ctx, ThemeId::P3rReload, &ov);
                let mut st = ThemeCenterState::new(ThemeId::P3rReload, ov);
                st.p3r_style_filter = style;
                st.p3r_slash_wipe_until = Some(2.15);

                for tab in [ThemeCenterTab::Flagship11, ThemeCenterTab::FiveAxisWorkshop] {
                    st.active_tab = tab;
                    let raw = RawInput {
                        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vp)),
                        ..RawInput::default()
                    };
                    let out = ctx.run(raw, |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            let res = render_theme_center(ui, &mut st, None, 2.0);
                            assert!(res.action.is_none());
                        });
                    });
                    assert!(
                        !out.shapes.is_empty(),
                        "视口 {:?} / 角色 {} / {:?} 下应产出有效图元",
                        vp,
                        cast_idx,
                        tab
                    );
                }
            }
        }

        set_active_theme(prev_theme);
        set_active_theme_overrides(prev_ov);
    }

    #[test]
    fn p1_18_custom_theme_key_survives_preview_revert_and_commit() {
        let mut st = ThemeCenterState::new(ThemeId::AbyssalBiolume, ThemeOverrides::default());
        let custom_key = ThemeKey::Custom("community-tide-atelier".to_string());
        st.sync_external_committed_key(
            custom_key.clone(),
            ThemeId::AbyssalBiolume,
            ThemeOverrides::default(),
        );
        assert_eq!(st.persisted_theme_key, custom_key);
        assert_eq!(
            st.active_remote_theme_id.as_deref(),
            Some("community-tide-atelier")
        );
        assert!(!st.is_previewing());

        // Enter builtin preview, then revert: custom identity MUST be restored intact
        st.enter_preview(ThemeId::HorizonPorcelain, ThemeOverrides::default());
        assert!(st.is_previewing());
        assert_eq!(
            st.active_theme_key(),
            &ThemeKey::Builtin(ThemeId::HorizonPorcelain)
        );

        let reverted = st
            .revert_preview_key()
            .expect("revert should restore custom key");
        assert_eq!(reverted.0, custom_key);
        assert_eq!(st.persisted_theme_key, custom_key);
        assert_eq!(st.draft_theme_key, custom_key);
        assert_eq!(
            st.active_remote_theme_id.as_deref(),
            Some("community-tide-atelier")
        );
        assert!(!st.is_previewing());

        // Preview another custom theme and commit
        let next_custom = ThemeKey::Custom("community-ink-pavilion".to_string());
        st.enter_preview_key(
            next_custom.clone(),
            ThemeId::NeoCeladonEditorial,
            ThemeOverrides::default(),
        );
        let (committed_key, committed_base, _) = st.commit_current_key();
        assert_eq!(committed_key, next_custom);
        assert_eq!(committed_base, ThemeId::NeoCeladonEditorial);
        assert_eq!(
            st.active_remote_theme_id.as_deref(),
            Some("community-ink-pavilion")
        );

        // P1-18 R3: From active Custom theme, directly clicking a builtin card to apply & save
        // MUST atomically sync both `persisted_theme` and `persisted_theme_key` (even if base_theme == tid!)
        let (saved_builtin, _) = st.select_builtin_and_commit(ThemeId::NeoCeladonEditorial);
        assert_eq!(saved_builtin, ThemeId::NeoCeladonEditorial);
        assert_eq!(st.persisted_theme, ThemeId::NeoCeladonEditorial);
        assert_eq!(
            st.persisted_theme_key,
            ThemeKey::Builtin(ThemeId::NeoCeladonEditorial)
        );
        assert_eq!(
            st.draft_theme_key,
            ThemeKey::Builtin(ThemeId::NeoCeladonEditorial)
        );
        assert_eq!(st.active_remote_theme_id, None);

        // P1-18 R4: From active Custom theme backed by `AbyssalBiolume`, previewing the SAME base
        // builtin theme `AbyssalBiolume` in Store MUST switch `draft_theme_key` to `Builtin(AbyssalBiolume)`.
        let custom_abyssal = ThemeKey::Custom("community-abyssal-remix".to_string());
        st.sync_external_committed_key(
            custom_abyssal.clone(),
            ThemeId::AbyssalBiolume,
            ThemeOverrides::default(),
        );
        st.enter_preview_key(
            ThemeKey::Builtin(ThemeId::AbyssalBiolume),
            ThemeId::AbyssalBiolume,
            ThemeOverrides::default(),
        );
        assert!(st.is_previewing());
        assert_eq!(
            st.draft_theme_key,
            ThemeKey::Builtin(ThemeId::AbyssalBiolume)
        );
        assert_eq!(st.active_remote_theme_id, None);
        let restored = st
            .revert_preview_key()
            .expect("revert restores custom_abyssal");
        assert_eq!(restored.0, custom_abyssal);
        assert_eq!(st.draft_theme_key, custom_abyssal);
    }

    #[test]
    fn v43_tactical_hud_export_import_roundtrip_and_store_workshop_mapping() {
        let mut st = ThemeCenterState::new(ThemeId::AbyssalBiolume, ThemeOverrides::default());
        let ov = ThemeOverrides {
            surface_style: Some(SurfaceStyleOverride::TacticalHud),
            ..ThemeOverrides::default()
        };
        st.enter_preview(ThemeId::EndfieldIndustrial, ov.clone());
        let exported = st.export_config_json();

        let mut target = ThemeCenterState::new(ThemeId::AbyssalBiolume, ThemeOverrides::default());
        let (imp_theme, imp_ov) = target
            .import_config_json(&exported)
            .expect("TacticalHud exported JSON must roundtrip cleanly");
        assert_eq!(imp_theme, ThemeId::EndfieldIndustrial);
        assert_eq!(imp_ov.surface_style, Some(SurfaceStyleOverride::TacticalHud));

        // 兼容 kebab-case 与 snake_case 表面工艺字段
        for raw_style in ["tactical-hud", "tacticalHud", "tactical_hud"] {
            let payload = format!(
                r#"{{"activeThemeId":"endfield-industrial","overrides":{{"surfaceStyle":"{raw_style}"}}}}"#
            );
            let (t, parsed_ov) = target
                .import_config_json(&payload)
                .unwrap_or_else(|e| panic!("surfaceStyle={raw_style} 应成功导入: {e}"));
            assert_eq!(t, ThemeId::EndfieldIndustrial);
            assert_eq!(
                parsed_ov.surface_style,
                Some(SurfaceStyleOverride::TacticalHud)
            );
        }

        // 商店目录映射：无显式 surfaceStyle 时，EndfieldIndustrial 默认回退 "tactical-hud"，标签 "tactical-hud" 也精确命中
        let builtin_item = serde_json::json!({
            "id": "endfield-industrial",
            "name": "终末纪元 · Endfield",
            "builtin": true
        });
        let entry = parse_store_theme_entry(&builtin_item, &[])
            .expect("EndfieldIndustrial store entry must parse");
        assert_eq!(entry.surface_style, "tactical-hud");

        let tagged_item = serde_json::json!({
            "id": "community-tactical-demo",
            "name": "Community Tactical",
            "tags": ["dark", "tactical-hud"]
        });
        let tagged_entry = parse_store_theme_entry(&tagged_item, &[])
            .expect("tagged tactical-hud store entry must parse");
        assert_eq!(tagged_entry.surface_style, "tactical-hud");

        // 工坊表面风格列表包含战术终端
        assert!(WORKSHOP_SURFACE_STYLES.contains(&("tactical-hud", "战术终端")));
        assert_eq!(ThemeCenterTab::Flagship11.label_zh(), "旗舰十六曜");
        assert!(ThemeCenterTab::Flagship11.subtitle_zh().contains("16 套原生旗舰"));
    }

    #[test]
    fn theme_center_ui_labels_have_no_legacy_day_names_or_tofu() {
        for &lbl in THEME_CENTER_UI_LABELS {
            assert!(
                !lbl.contains("十四曜")
                    && !lbl.contains("十二曜")
                    && !lbl.contains("八曜")
                    && !lbl.contains("七曜")
                    && !lbl.contains("11 曜"),
                "legacy day count label leaked into THEME_CENTER_UI_LABELS: {lbl}"
            );
            assert!(
                !lbl.chars().any(|c| c == '\u{FFFD}' || c == '\u{25A1}'),
                "tofu character leaked into THEME_CENTER_UI_LABELS: {lbl}"
            );
        }
    }
}
