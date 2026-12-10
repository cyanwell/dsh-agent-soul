//! AgentSoulNative v2.6.0 旗舰四分页原生主题中心 (`theme_center.rs`)。
//!
//! 工业级旗舰原生 `egui` 主题工作台，顶部清晰 4 分页导航：
//! 1. **旗舰十一曜 (`Flagship11`)**：展示全部 11 套原生旗舰主题（原有 8 曜 + P3R Reload + Horizon Porcelain + Horizon Void）、
//!    高定标本卡、WCAG 2.1 对比度徽章、6 色票复制、JSON 导出导入、微缩桌面仿真预览与实时试穿；
//! 2. **在线社区商店 (`OnlineStore`)**：对接 Core `GET /api/themes/store` 拉取 `v4main/themes/registry.json`，
//!    支持拉取刷新、10 秒实时试穿（可 `Esc` 提前还原）、一键安装/卸载、按需下载 4K 扩展包（`externalAssetUrl`）及本地社区库管理；
//! 3. **五维深度工坊 (`FiveAxisWorkshop`)**：独立大视野五维混搭微调 + P3R 九角色 18x4K 超清壁纸速切面板（对角线斜切转场）+
//!    阅读降暗背景开关 (`reading_dim_backdrop`) + 实时情绪流光边框开关 (`mood_border_beam`) + Win32 桌面动态壁纸层挂载开关；
//! 4. **打包投稿与 PR 发布 (`PackageAndPr`)**：自定义 6 色调色工坊 + 实时 WCAG 2.1 AA 校验 + `.soultheme` 打包导入 +
//!    `.microrig` 活体校验台 + GitHub CLI (`gh`) 一键提 PR (`POST /api/github/theme-pr`) 与本地投稿包生成。

use crate::live2d::Live2DTextureBank;
use crate::models::{MicroRigValidateResponse, ThemePackageResponse, ThemePreparePrResponse};
use crate::soul_gfx::{self, BlurSourceLayer, SdfSurfaceStyle};
use crate::theme::{
    active_palette, bold_family_for, effective_palette_for, normalize_p3r_cast_id,
    p3r_cast_palette, p3r_cast_spec, palette, scaled_px, serif_family_for, type_scale,
    wcag_contrast_ratio, BackdropMode, MotionMode, P3rCastThemeSpec, StageWidgetStyle,
    SurfaceStyleOverride, ThemeId, ThemeOverrides, ThemePalette, P3R_CAST_THEMES,
};
use crate::ui_assets::{
    compute_contain_rect, compute_cover_uv, paint_context_atlas_badge, paint_rounded_image,
    P3rWallpaperCatalog, P3rWallpaperEntry, P3rWallpaperStyle, TextureLruCache, V22AssetLocator,
    P3R_CHARACTER_SPECS,
};
use crate::ui_kit::{
    action_pill_button, bold_text, interactive_chip, mono_meta, paint_fading_hairline, paint_icon,
    paint_radial_glow, semantic_badge, toggle_pill_switch, IconKind,
};
use egui::{
    pos2, vec2, Align, Color32, CornerRadius, CursorIcon, FontId, Frame, Key, Layout, Margin,
    Modifiers, Painter, Rect, RichText, Sense, Shape, Stroke, StrokeKind, TextEdit, TextureId, Ui,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// 供 `--self-check` 零豆腐块审计的原生主题中心静态中文标签清单（严禁箭头/星形/Emoji 易乱码符号）。
#[allow(dead_code)]
pub(crate) const THEME_CENTER_UI_LABELS: &[&str] = &[
    "原生主题中心",
    "十一曜旗舰画廊 · 在线社区商店 · 五维深度工坊 · 投稿 PR",
    "旗舰十一曜",
    "在线社区商店",
    "五维深度工坊",
    "打包投稿与 PR",
    "全部主题 (11)",
    "深色静谧 (8)",
    "浅色书房 (3)",
    "角色与联动 (3)",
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
    "未匹配到符合条件的主题，可清空检索词查看全部十一曜旗舰。",
    "磨砂玻璃",
    "液态折射",
    "宣纸乌丝",
    "战术斜切",
    "手账书签",
    "极光双线",
    "纯色素面",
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
    "P3R 九角色 18x4K 超清壁纸速切",
    "16:9 总攻击风",
    "负空间立绘风",
    "前往商店按需下载 4K 壁纸包",
    "展开 P3R 壁纸速切面板",
    "收起 P3R 壁纸速切面板",
    "恢复默认背景",
    "P3R Reload 九姐妹独立主题 (9 套全量实装)",
    "一键换装",
    "深色战术",
    "浅色高调",
    "还原默认 P3R",
    "Style 2 总攻击 16:9",
    "Style 1 负空间立绘",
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
            Self::Flagship11 => "旗舰十一曜",
            Self::OnlineStore => "在线社区商店",
            Self::FiveAxisWorkshop => "五维深度工坊",
            Self::PackageAndPr => "打包投稿与 PR",
        }
    }

    pub fn subtitle_zh(self) -> &'static str {
        match self {
            Self::Flagship11 => "11 套原生旗舰 · 标本卡 · 实时试穿",
            Self::OnlineStore => "v4main 商店清单 · 一键安装卸载 · 4K 扩展包",
            Self::FiveAxisWorkshop => "五维混搭 · P3R 4K 壁纸 · 流光边框 · 动态桌面",
            Self::PackageAndPr => "调色工坊 · .soultheme · .microrig · gh 一键提 PR",
        }
    }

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
            Self::All => "全部主题 (11)",
            Self::Dark => "深色静谧 (8)",
            Self::Light => "浅色书房 (3)",
            Self::Character => "角色与联动 (3)",
        }
    }

    pub fn matches(self, theme: ThemeId) -> bool {
        match self {
            Self::All => true,
            Self::Dark => !theme.is_light(),
            Self::Light => theme.is_light(),
            Self::Character => matches!(
                theme,
                ThemeId::AbyssalBiolume | ThemeId::GeminiStarcat | ThemeId::P3rReload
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
            surface_style: if pal.use_chamfer {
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

fn parse_hex_color(raw: &str) -> Option<Color32> {
    let hex = raw.trim().trim_start_matches('#');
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
    pub filter: ThemeFilterTab,
    pub search_query: String,
    pub persisted_theme: ThemeId,
    pub persisted_overrides: ThemeOverrides,
    /// 进入试穿前记录的已持久化快照；按 `Esc` 或「取消并还原」时无痕回退至此状态。
    pub preview_snapshot: Option<(ThemeId, ThemeOverrides)>,
    pub draft_theme: ThemeId,
    pub draft_overrides: ThemeOverrides,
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

    // v2.6.0 四分页升级：在线社区商店 + P3R 4K 壁纸速切 + Win32 动态壁纸层挂载 + GitHub CLI PR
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
    /// 当前 P3R 4K 壁纸面板筛选画风（总攻击 16:9 / 负空间立绘）。
    pub p3r_style_filter: P3rWallpaperStyle,
    /// 当非 P3R 主题时允许用户主动展开 P3R 4K 壁纸面板。
    pub p3r_panel_force_open: bool,
    /// 切换 P3R 4K 壁纸时触发的对角线战术斜切转场截止时间戳（供本面板与外部舞台读取）。
    pub p3r_slash_wipe_until: Option<f32>,
}

impl Default for ThemeCenterState {
    fn default() -> Self {
        Self::new(ThemeId::default(), ThemeOverrides::default())
    }
}

/// 主题中心回传给 `main.rs` 的高内聚动作枚举（100% 兼容既有全部变体）。
#[derive(Debug, Clone, PartialEq)]
pub enum ThemeCenterAction {
    /// 实时热试穿：即时全局刷新主题与 5 轴覆写，不写入磁盘。
    Preview {
        theme: ThemeId,
        overrides: ThemeOverrides,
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
    FetchThemeStore { force_refresh: bool },
    /// 从商店一键安装社区主题（`POST /api/themes/store/install`）。
    InstallStoreTheme {
        id: String,
        raw_manifest: Option<Value>,
    },
    /// 安全卸载用户已安装的社区主题（`POST /api/themes/store/uninstall`）。
    UninstallStoreTheme(String),
    /// 按需下载并安全解压主题外置 4K 扩展包（`POST /api/themes/store/external-asset`）。
    DownloadExternalAsset { theme_id: String, url: String },
    /// 通过 GitHub CLI 一键提交主题 PR（`POST /api/github/theme-pr`）。
    SubmitThemePrViaGh {
        manifest: Value,
        title: String,
        notes: String,
    },
    /// 切换 Win32 桌面动态壁纸层挂载（`true` = 挂载至 WorkerW，`false` = 无损恢复普通窗口）。
    ToggleWallpaperMount(bool),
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
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExportedThemeCenterConfig {
    schema: String,
    theme: ThemeId,
    overrides: ThemeOverrides,
}

impl ThemeCenterState {
    pub fn new(theme: ThemeId, overrides: ThemeOverrides) -> Self {
        let clean = overrides.sanitized();
        Self {
            active_tab: ThemeCenterTab::Flagship11,
            filter: ThemeFilterTab::All,
            search_query: String::new(),
            persisted_theme: theme,
            persisted_overrides: clean.clone(),
            preview_snapshot: None,
            draft_theme: theme,
            draft_overrides: clean,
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
            p3r_style_filter: P3rWallpaperStyle::AllOut,
            p3r_panel_force_open: false,
            p3r_slash_wipe_until: None,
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

    /// 从 Core `GET /api/themes` 或导入/删除响应中的 `themes` 列表更新社区主题画廊。
    pub fn update_remote_themes_from_values(&mut self, themes: &[Value], active_id: Option<&str>) {
        self.remote_themes_loaded = true;
        if let Some(aid) = active_id {
            self.active_remote_theme_id = Some(aid.to_string());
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
        self.remote_themes = parsed;
    }

    /// 外部通道（顶栏切换 / `Ctrl+Shift+T` / 灵犀指令板）正式提交新主题时同步锚点。
    pub fn sync_external_committed(&mut self, theme: ThemeId, overrides: ThemeOverrides) {
        let clean = overrides.sanitized();
        self.persisted_theme = theme;
        self.persisted_overrides = clean.clone();
        self.draft_theme = theme;
        self.draft_overrides = clean;
        self.preview_snapshot = None;
        self.store_preview_until = None;
    }

    /// 当前是否处于未保存的实时试穿或五维微调预览态。
    pub fn is_previewing(&self) -> bool {
        self.preview_snapshot.is_some()
            || self.draft_theme != self.persisted_theme
            || self.draft_overrides != self.persisted_overrides
    }

    /// 进入或更新实时试穿态（首次偏离持久化状态时自动锁定回退快照）。
    pub fn enter_preview(&mut self, next_theme: ThemeId, next_overrides: ThemeOverrides) {
        let clean = next_overrides.sanitized();
        if self.preview_snapshot.is_none() {
            self.preview_snapshot = Some((self.persisted_theme, self.persisted_overrides.clone()));
        }
        self.draft_theme = next_theme;
        self.draft_overrides = clean;
        if self.draft_theme == self.persisted_theme
            && self.draft_overrides == self.persisted_overrides
        {
            self.preview_snapshot = None;
            self.store_preview_until = None;
        }
    }

    /// 将当前草稿正式提交为已持久化基线。
    pub fn commit_current(&mut self) -> (ThemeId, ThemeOverrides) {
        self.draft_overrides = self.draft_overrides.clone().sanitized();
        self.persisted_theme = self.draft_theme;
        self.persisted_overrides = self.draft_overrides.clone();
        self.preview_snapshot = None;
        self.store_preview_until = None;
        (self.persisted_theme, self.persisted_overrides.clone())
    }

    /// 还原试穿前快照并返回应恢复的 `(ThemeId, ThemeOverrides)`。
    pub fn revert_preview(&mut self) -> Option<(ThemeId, ThemeOverrides)> {
        self.store_preview_until = None;
        if !self.is_previewing() {
            return None;
        }
        let (orig_theme, orig_overrides) = self
            .preview_snapshot
            .take()
            .unwrap_or_else(|| (self.persisted_theme, self.persisted_overrides.clone()));
        let clean = orig_overrides.sanitized();
        self.persisted_theme = orig_theme;
        self.persisted_overrides = clean.clone();
        self.draft_theme = orig_theme;
        self.draft_overrides = clean.clone();
        Some((orig_theme, clean))
    }

    pub fn set_feedback(&mut self, message: impl Into<String>, is_ok: bool, elapsed: f32) {
        self.feedback = Some(ThemeCenterFeedback {
            message: message.into(),
            is_ok,
            until: elapsed + 4.2,
        });
    }

    /// 按当前筛选标签 + 搜索关键词过滤十一曜旗舰主题列表。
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
            schema: "agentsoul.theme-center/v1".to_string(),
            theme: self.draft_theme,
            overrides: self.draft_overrides.clone().sanitized(),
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
        if !has_theme_key && !has_overrides_key {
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
                if p.use_chamfer {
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
    ];
    if known.iter().any(|k| s.contains(k)) {
        if s.contains("horizon") && (s.contains("void") || s.contains("黑洞") || s.contains("事件"))
        {
            Ok(ThemeId::HorizonVoid)
        } else if s.contains("void") || s.contains("黑洞") {
            Ok(ThemeId::HorizonVoid)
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
    }
}

fn surface_craft_label(
    pal: &ThemePalette,
    override_style: Option<SurfaceStyleOverride>,
) -> &'static str {
    if let Some(st) = override_style {
        return surface_override_label(st);
    }
    if pal.use_chamfer && pal.double_border_inset > 0.5 {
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

/// 绘制统一 SDF 主题容器卡。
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
    let mut st =
        SdfSurfaceStyle::from_theme(tp, None, Some(fill), Some(accent), None, true, hover_pos);
    if tp.glass_refraction > 0.02 {
        st.blur_layer = BlurSourceLayer::L1StageBackdrop;
    }
    soul_gfx::paint_sdf_surface_into_slot(ui.painter(), slot, rect, &st);
}

/// 渲染原生旗舰四分页主题中心主面板。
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

    // 1. 顶部清晰 4 分页导航栏
    render_top_four_tab_nav(ui, state, &tp, &eff_pal, elapsed, &mut out);
    ui.add_space(10.0);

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
        let col = if is_ok {
            tp.semantic_ok
        } else {
            tp.semantic_err
        };
        Frame::NONE
            .fill(palette::mix_color(tp.surface_2, col, 0.14, 236))
            .stroke(Stroke::new(1.0_f32, palette::with_alpha(col, 170)))
            .corner_radius(CornerRadius::same(if tp.use_chamfer { 3 } else { 10 }))
            .inner_margin(Margin::symmetric(12, 7))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (ir, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                    paint_icon(
                        ui.painter(),
                        ir.center(),
                        13.0,
                        if is_ok {
                            IconKind::Check
                        } else {
                            IconKind::Warn
                        },
                        col,
                        elapsed,
                    );
                    ui.label(bold_text(msg, type_scale::CAPTION, tp.text_primary));
                });
            });
        ui.add_space(10.0);
    }

    // 3. 分页主内容区路由
    match state.active_tab {
        ThemeCenterTab::Flagship11 => {
            render_hero_specimen_card(ui, state, &tp, &eff_pal, &mut assets, elapsed, &mut out);
            ui.add_space(12.0);

            // 向后兼容：若测试或旧入口显式打开 customize_expanded / workshop_open，仍支持在当前页渲染
            if state.customize_expanded {
                render_five_axis_drawer(ui, state, &tp, elapsed, &mut out);
                ui.add_space(12.0);
            }
            if state.workshop_open {
                render_theme_workshop_drawer(ui, state, &tp, &eff_pal, elapsed, &mut out);
                ui.add_space(12.0);
            }

            render_filter_and_search_bar(ui, state, &tp, elapsed);
            ui.add_space(12.0);

            render_flagship_gallery_grid(ui, state, &tp, &mut assets, elapsed, &mut out);
            ui.add_space(14.0);
            render_p3r_nine_sisters_gallery_section(ui, state, &tp, &mut assets, elapsed, &mut out);
        }
        ThemeCenterTab::OnlineStore => {
            render_online_store_tab(ui, state, &tp, &eff_pal, elapsed, &mut out);
        }
        ThemeCenterTab::FiveAxisWorkshop => {
            render_five_axis_workshop_tab(ui, state, &tp, &eff_pal, &mut assets, elapsed, &mut out);
        }
        ThemeCenterTab::PackageAndPr => {
            render_package_and_pr_tab(ui, state, &tp, &eff_pal, elapsed, &mut out);
        }
    }

    // 4. P3R 4K 壁纸切换对角线斜切扫屏特效叠加层（280ms 瞬时动效，遵循 MotionMode）
    if let Some(wipe_until) = state.p3r_slash_wipe_until {
        const WIPE_DUR: f32 = 0.28;
        let remaining = wipe_until - elapsed;
        if remaining > 0.0 && crate::theme::active_motion_mode() != MotionMode::Off {
            let progress = (1.0 - remaining / WIPE_DUR).clamp(0.0, 1.0);
            let p3r_pal = if state.draft_theme == ThemeId::P3rReload {
                eff_pal
            } else {
                ThemeId::P3rReload.palette()
            };
            let clip_rect = ui.clip_rect();
            soul_gfx::paint_p3r_diagonal_wipe(
                ui.painter(),
                clip_rect,
                progress,
                p3r_pal.accent_primary,
                p3r_pal.decor_seal,
            );
            ui.ctx().request_repaint();
        } else if remaining <= 0.0 {
            state.p3r_slash_wipe_until = None;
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

    out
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
    themed_sdf_section(ui, tp, eff_pal.accent_primary, 12, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
            for tab in ThemeCenterTab::ALL {
                let active = state.active_tab == tab;
                let badge_suffix = match tab {
                    ThemeCenterTab::Flagship11 => format!("{} (11)", tab.label_zh()),
                    ThemeCenterTab::OnlineStore => {
                        if state.store_loaded && !state.store_themes.is_empty() {
                            format!("{} ({})", tab.label_zh(), state.store_themes.len())
                        } else {
                            tab.label_zh().to_string()
                        }
                    }
                    ThemeCenterTab::FiveAxisWorkshop => {
                        if ov_count > 0 {
                            format!("{} ({ov_count})", tab.label_zh())
                        } else {
                            tab.label_zh().to_string()
                        }
                    }
                    ThemeCenterTab::PackageAndPr => tab.label_zh().to_string(),
                };
                let accent = match tab {
                    ThemeCenterTab::Flagship11 => eff_pal.accent_primary,
                    ThemeCenterTab::OnlineStore => eff_pal.accent_secondary,
                    ThemeCenterTab::FiveAxisWorkshop => eff_pal.accent_highlight,
                    ThemeCenterTab::PackageAndPr => tp.semantic_ok,
                };
                if action_pill_button(ui, Some(tab.icon()), &badge_suffix, accent, active, elapsed)
                    .on_hover_text(tab.subtitle_zh())
                    .clicked()
                {
                    let prev_tab = state.active_tab;
                    state.active_tab = tab;
                    if tab == ThemeCenterTab::OnlineStore
                        && prev_tab != ThemeCenterTab::OnlineStore
                        && !state.store_loaded
                        && !state.store_busy
                        && out.action.is_none()
                    {
                        state.store_busy = true;
                        out.action = Some(ThemeCenterAction::FetchThemeStore {
                            force_refresh: false,
                        });
                    }
                }
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                if state.wallpaper_mounted {
                    semantic_badge(ui, tp, "动态壁纸层已挂载", tp.semantic_ok);
                }
                ui.label(
                    RichText::new(state.active_tab.subtitle_zh())
                        .size(scaled_px(type_scale::MICRO))
                        .color(tp.text_muted),
                );
            });
        });
    });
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
                semantic_badge(ui, tp, &format!("4K 壁纸: {slug}"), eff_pal.accent_primary);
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
                FontId::monospace(type_scale::MICRO),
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
        .on_hover_text("前往五维深度工坊（色板 / 材质 / 背景 / P3R 4K 壁纸 / 情绪流光 / 动态桌面）")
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
                    type_scale::MICRO,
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
                FontId::proportional(type_scale::MICRO),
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
                .size(type_scale::MICRO)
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
    let st = SdfSurfaceStyle::from_theme(
        tp,
        Some(if tp.use_chamfer { 0.0 } else { 12.0 }),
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
            state.draft_theme == ThemeId::P3rReload
                && state
                    .draft_overrides
                    .p3r_cast_id
                    .as_deref()
                    .is_some_and(|c| c == cast)
        } else {
            matched_native.is_some_and(|t| t == state.draft_theme)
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
                type_scale::MICRO,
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
                type_scale::MICRO,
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
                    type_scale::MICRO,
                    tp.text_muted,
                ));
            });
        });

        ui.add_space(6.0);
        ui.label(
            RichText::new(&entry.description)
                .size(scaled_px(type_scale::MICRO))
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
                                    .size(scaled_px(type_scale::MICRO))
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
            if action_pill_button(
                ui,
                Some(IconKind::EyeDejaVu),
                &preview_lbl,
                tp.accent_secondary,
                is_store_previewing,
                elapsed,
            )
            .on_hover_text("立即实时试穿 10 秒，到期自动还原或随时按 Esc 还原")
            .clicked()
            {
                let (preview_theme, preview_ov) = if let Some(cast_id) = matched_p3r_cast {
                    let mut ov = state.draft_overrides.clone();
                    ov.p3r_cast_id = Some(cast_id.to_string());
                    ov.backdrop_mode = BackdropMode::Image;
                    state.p3r_slash_wipe_until = Some(elapsed + 0.28);
                    (ThemeId::P3rReload, ov.sanitized())
                } else if let Some(tid) = matched_native {
                    (tid, state.draft_overrides.clone())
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
                    (base, ov)
                };
                state.enter_preview(preview_theme, preview_ov.clone());
                state.store_preview_until = Some(elapsed + 10.0);
                state.set_feedback(
                    format!("已开启「{}」10 秒实时试穿，按 Esc 可立即还原", entry.name),
                    true,
                    elapsed,
                );
                out.action = Some(ThemeCenterAction::Preview {
                    theme: preview_theme,
                    overrides: preview_ov,
                });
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
                        state.p3r_slash_wipe_until = Some(elapsed + 0.28);
                        out.action = Some(ThemeCenterAction::ActivateRemoteTheme(entry.id.clone()));
                    } else if let Some(tid) = matched_native {
                        state.draft_theme = tid;
                        let (saved_t, saved_ov) = state.commit_current();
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
                if action_pill_button(
                    ui,
                    Some(IconKind::Check),
                    if tid == state.persisted_theme && !state.is_previewing() {
                        "当前生效"
                    } else {
                        "立即应用"
                    },
                    tp.accent_primary,
                    tid != state.persisted_theme || state.is_previewing(),
                    elapsed,
                )
                .clicked()
                {
                    state.draft_theme = tid;
                    let (saved_t, saved_ov) = state.commit_current();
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
    let st = SdfSurfaceStyle::from_theme(
        tp,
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
}

// ═════════════════════════════════════════════════════════════════════════════
// Tab 3: 五维深度工坊 (FiveAxisWorkshop) + v2.6.0 专属高定开关 & P3R 4K 壁纸速切
// ═════════════════════════════════════════════════════════════════════════════

#[allow(clippy::too_many_arguments)]
fn render_five_axis_workshop_tab(
    ui: &mut Ui,
    state: &mut ThemeCenterState,
    tp: &ThemePalette,
    eff_pal: &ThemePalette,
    assets: &mut Option<ThemeCenterAssets<'_>>,
    elapsed: f32,
    out: &mut ThemeCenterOutput,
) {
    // 1. 完整大视野五维混搭微调面板（直接展开，无需折叠抽屉）
    render_five_axis_drawer(ui, state, tp, elapsed, out);
    ui.add_space(12.0);

    // 2. v2.6.0 三大专属高定开关（阅读降透明度 / 实时情绪流光边框 / Win32 动态壁纸层挂载）
    render_v26_exclusive_switches_card(ui, state, tp, eff_pal, elapsed, out);
    ui.add_space(12.0);

    // 3. P3R 九姐妹独立主题（9 套全量实装 + 18x4K 双画风秒切）
    render_p3r_nine_sisters_gallery_section(ui, state, tp, assets, elapsed, out);
    ui.add_space(12.0);

    // 4. P3R 九角色 18x4K 超清壁纸明细速切面板（P3R 主题自动展开，其他主题可主动点击展开）
    let show_p3r = state.draft_theme == ThemeId::P3rReload || state.p3r_panel_force_open;
    if show_p3r {
        render_p3r_wallpaper_switcher_panel(ui, state, tp, assets, elapsed, out);
    } else {
        themed_sdf_section(
            ui,
            tp,
            ThemeId::P3rReload.palette().accent_primary,
            13,
            |ui| {
                ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 5.0);
                let p3r_accent = ThemeId::P3rReload.palette().accent_primary;
                let (ir, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                paint_icon(
                    ui.painter(),
                    ir.center(),
                    14.5,
                    IconKind::Sparkles,
                    p3r_accent,
                    elapsed,
                );
                ui.label(bold_text(
                    "P3R 九角色 18x4K 超清壁纸速切",
                    type_scale::BODY,
                    tp.text_primary,
                ));
                ui.label(
                    RichText::new("切换至「午夜电青 · P3R Reload」时自动展开，也可现在主动展开浏览与预选。")
                        .size(scaled_px(type_scale::MICRO))
                        .color(tp.text_muted),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if action_pill_button(
                        ui,
                        Some(IconKind::Layers),
                        "展开 P3R 壁纸速切面板",
                        p3r_accent,
                        false,
                        elapsed,
                    )
                    .clicked()
                    {
                        state.p3r_panel_force_open = true;
                    }
                });
            });
            },
        );
    }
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
                        .size(scaled_px(type_scale::MICRO))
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
                        .size(scaled_px(type_scale::MICRO))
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
                        .size(scaled_px(type_scale::MICRO))
                        .color(tp.text_secondary),
                );
                if let Some(ref status_msg) = state.wallpaper_status_msg {
                    ui.add_space(3.0);
                    ui.label(mono_meta(
                        format!("挂载状态: {status_msg}"),
                        type_scale::MICRO,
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

fn render_p3r_wallpaper_switcher_panel(
    ui: &mut Ui,
    state: &mut ThemeCenterState,
    tp: &ThemePalette,
    assets: &mut Option<ThemeCenterAssets<'_>>,
    elapsed: f32,
    out: &mut ThemeCenterOutput,
) {
    let p3r_pal = ThemeId::P3rReload.palette();
    let p3r_cyan = p3r_pal.accent_primary;
    let p3r_crimson = p3r_pal.decor_seal;

    themed_sdf_section(ui, tp, p3r_cyan, 15, |ui| {
        // 顶栏：标题 + 画风切换 + 恢复默认
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 5.0);
            let (ir, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
            paint_icon(
                ui.painter(),
                ir.center(),
                15.0,
                IconKind::Sparkles,
                p3r_cyan,
                elapsed,
            );
            ui.label(bold_text(
                "P3R 九角色 18x4K 超清壁纸速切",
                type_scale::SUBTITLE,
                tp.text_primary,
            ));
            semantic_badge(ui, tp, "斜切转场 · 按需懒加载", p3r_cyan);
            if let Some(ref slug) = state.draft_overrides.p3r_wallpaper_slug {
                semantic_badge(ui, tp, &format!("当前: {slug}"), p3r_crimson);
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if state.draft_theme != ThemeId::P3rReload
                    && interactive_chip(ui, tp, "收起 P3R 壁纸速切面板", false, tp.text_secondary)
                        .clicked()
                {
                    state.p3r_panel_force_open = false;
                }
                if state.draft_overrides.p3r_wallpaper_slug.is_some()
                    && interactive_chip(ui, tp, "恢复默认背景", false, tp.semantic_warn).clicked()
                {
                    let mut next_ov = state.draft_overrides.clone();
                    next_ov.p3r_wallpaper_slug = None;
                    let clean = next_ov.sanitized();
                    state.enter_preview(state.draft_theme, clean.clone());
                    out.action = Some(ThemeCenterAction::Preview {
                        theme: state.draft_theme,
                        overrides: clean,
                    });
                }
            });
        });

        ui.add_space(8.0);

        // 画风切换胶囊
        let catalog_entries: Vec<P3rWallpaperEntry> = assets
            .as_ref()
            .and_then(|a| a.p3r_catalog)
            .map(|c| c.entries().to_vec())
            .unwrap_or_default();
        let allout_count = catalog_entries
            .iter()
            .filter(|e| e.style == P3rWallpaperStyle::AllOut)
            .count();
        let portrait_count = catalog_entries
            .iter()
            .filter(|e| e.style == P3rWallpaperStyle::Portrait)
            .count();

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(7.0, 5.0);
            let s2_lbl = if allout_count > 0 {
                format!("16:9 总攻击风 ({allout_count})")
            } else {
                "16:9 总攻击风".to_string()
            };
            let s1_lbl = if portrait_count > 0 {
                format!("负空间立绘风 ({portrait_count})")
            } else {
                "负空间立绘风".to_string()
            };
            if interactive_chip(
                ui,
                tp,
                &s2_lbl,
                state.p3r_style_filter == P3rWallpaperStyle::AllOut,
                p3r_cyan,
            )
            .clicked()
            {
                state.p3r_style_filter = P3rWallpaperStyle::AllOut;
            }
            if interactive_chip(
                ui,
                tp,
                &s1_lbl,
                state.p3r_style_filter == P3rWallpaperStyle::Portrait,
                p3r_crimson,
            )
            .clicked()
            {
                state.p3r_style_filter = P3rWallpaperStyle::Portrait;
            }
            if state.draft_theme != ThemeId::P3rReload {
                if interactive_chip(ui, tp, "切换到 P3R Reload 主题试穿", false, p3r_cyan).clicked()
                {
                    let ov = state.draft_overrides.clone();
                    state.enter_preview(ThemeId::P3rReload, ov.clone());
                    state.p3r_slash_wipe_until = Some(elapsed + 0.28);
                    out.action = Some(ThemeCenterAction::Preview {
                        theme: ThemeId::P3rReload,
                        overrides: ov,
                    });
                }
            }
        });

        ui.add_space(10.0);

        // 若本机尚未发现 4K 壁纸包：展示友好引导提示 + 一键前往商店按需下载，绝不报错
        if catalog_entries.is_empty() {
            Frame::NONE
                .fill(palette::mix_color(tp.surface_2, p3r_cyan, 0.07, 224))
                .stroke(Stroke::new(1.0_f32, palette::with_alpha(p3r_cyan, 155)))
                .corner_radius(tp.chip_radius())
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    ui.label(bold_text(
                        "本机尚未安装 P3R 九角色 18 张 4K 超清壁纸包",
                        type_scale::BODY,
                        tp.text_primary,
                    ));
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("壁纸包体积约 76 MB，采用按需外置分发以保持主仓库轻量。下载解压至 %USERPROFILE%\\AgentSoulData\\wallpapers\\p3r-4k 后即可在此秒切 9 位 AI 角色双画风 4K 壁纸。")
                            .size(scaled_px(type_scale::MICRO))
                            .color(tp.text_secondary),
                    );
                    ui.add_space(7.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(6.0, 5.0);
                        for spec in &P3R_CHARACTER_SPECS {
                            let c = Color32::from_rgb(
                                spec.accent_rgb[0],
                                spec.accent_rgb[1],
                                spec.accent_rgb[2],
                            );
                            semantic_badge(
                                ui,
                                tp,
                                &format!("0{} {}", spec.order, spec.short_name_zh),
                                c,
                            );
                        }
                    });
                    ui.add_space(9.0);
                    if action_pill_button(
                        ui,
                        Some(IconKind::FederationMesh),
                        "前往商店按需下载 4K 壁纸包",
                        p3r_cyan,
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
            return;
        }

        // 已发现本机壁纸：按选中画风展示 9 位角色卡片网格
        let filtered: Vec<P3rWallpaperEntry> = catalog_entries
            .into_iter()
            .filter(|e| e.style == state.p3r_style_filter)
            .collect();

        if filtered.is_empty() {
            ui.label(
                RichText::new(format!(
                    "当前画风「{}」下暂未扫描到壁纸文件，请切换另一画风查看。",
                    state.p3r_style_filter.label_zh()
                ))
                .size(scaled_px(type_scale::CAPTION))
                .color(tp.text_secondary),
            );
            return;
        }

        let avail_w = ui.available_width().max(300.0);
        let cols = if avail_w >= 860.0 {
            3usize
        } else if avail_w >= 540.0 {
            2usize
        } else {
            1usize
        };
        let gap = 10.0_f32;
        let card_w = ((avail_w - gap * (cols as f32 - 1.0)) / cols as f32).max(210.0);

        for row in filtered.chunks(cols) {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for entry in row {
                    ui.allocate_ui_with_layout(
                        vec2(card_w, 0.0),
                        Layout::top_down(Align::Min),
                        |ui| {
                            render_p3r_character_wallpaper_card(
                                ui, state, entry, tp, card_w, assets, elapsed, out,
                            );
                        },
                    );
                }
            });
            ui.add_space(10.0);
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn render_p3r_character_wallpaper_card(
    ui: &mut Ui,
    state: &mut ThemeCenterState,
    entry: &P3rWallpaperEntry,
    tp: &ThemePalette,
    card_w: f32,
    assets: &mut Option<ThemeCenterAssets<'_>>,
    elapsed: f32,
    out: &mut ThemeCenterOutput,
) {
    let char_accent = Color32::from_rgb(
        entry.accent_rgb[0],
        entry.accent_rgb[1],
        entry.accent_rgb[2],
    );
    let selected = state
        .draft_overrides
        .p3r_wallpaper_slug
        .as_deref()
        .is_some_and(|s| s.eq_ignore_ascii_case(&entry.slug));

    let slot = ui.painter().add(Shape::Noop);
    let inner = Frame::NONE.inner_margin(Margin::same(9)).show(ui, |ui| {
        let inner_w = (card_w - 18.0).max(180.0);
        ui.set_width(inner_w);

        let thumb_h = if entry.style == P3rWallpaperStyle::AllOut {
            94.0_f32
        } else {
            156.0_f32
        };
        let (rect, resp) = ui.allocate_exact_size(vec2(inner_w, thumb_h), Sense::click());
        if resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }

        if ui.is_rect_visible(rect) {
            let p = ui.painter();
            let cr = CornerRadius::same(if tp.use_chamfer { 2 } else { 8 });
            let card_bg = normalize_p3r_cast_id(entry.character_id)
                .and_then(p3r_cast_palette)
                .unwrap_or_else(|| ThemeId::P3rReload.palette())
                .surface_0;
            p.rect_filled(rect, cr, card_bg);

            let thumb = assets.as_mut().and_then(|a| {
                a.tex_cache
                    .load_p3r_wallpaper_thumbnail(ui.ctx(), entry, 360)
            });
            if let Some((tex_id, sz)) = thumb {
                let rounding = if tp.use_chamfer { 2.0 } else { 8.0 };
                if entry.style == P3rWallpaperStyle::Portrait {
                    // 负空间立绘（2:3 竖图）：完整 contain 居中呈现，100% 保留人物头冠与发丝绝不裁头，
                    // 两侧自然融入角色专属原画底色与轻量角色辉光
                    let clipped = p.with_clip_rect(rect);
                    paint_radial_glow(
                        &clipped,
                        pos2(rect.left() + rect.width() * 0.16, rect.center().y),
                        62.0,
                        char_accent,
                        34,
                    );
                    paint_radial_glow(
                        &clipped,
                        pos2(rect.right() - rect.width() * 0.16, rect.center().y),
                        62.0,
                        char_accent,
                        34,
                    );
                    let fit_rect = compute_contain_rect(rect, sz);
                    let full_uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                    paint_rounded_image(&clipped, fit_rect, tex_id, full_uv, 0.0, Color32::WHITE);
                } else {
                    let uv = compute_cover_uv(rect, sz, 0.5, 0.42);
                    paint_rounded_image(p, rect, tex_id, uv, rounding, Color32::WHITE);
                }
            } else {
                let clipped = p.with_clip_rect(rect);
                paint_radial_glow(
                    &clipped,
                    pos2(rect.left() + rect.width() * 0.3, rect.center().y),
                    64.0,
                    char_accent,
                    70,
                );
                paint_icon(
                    &clipped,
                    rect.center(),
                    28.0,
                    IconKind::Sparkles,
                    char_accent,
                    elapsed,
                );
            }

            // 战术斜切高光线 + 选中角标
            let cut = 10.0_f32;
            p.line_segment(
                [
                    pos2(rect.right() - cut, rect.top()),
                    pos2(rect.right(), rect.top() + cut),
                ],
                Stroke::new(2.0_f32, char_accent),
            );
            p.rect_stroke(
                rect,
                cr,
                Stroke::new(
                    if selected { 1.8_f32 } else { 0.9_f32 },
                    if selected {
                        char_accent
                    } else {
                        palette::with_alpha(char_accent, 118)
                    },
                ),
                StrokeKind::Inside,
            );
        }

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(mono_meta(
                format!("0{}", entry.character_order),
                type_scale::MICRO,
                char_accent,
            ));
            ui.label(bold_text(
                entry.character_name_zh,
                type_scale::CAPTION,
                tp.text_primary,
            ));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if selected {
                    semantic_badge(ui, tp, "已选中", char_accent);
                } else if entry.file_size_bytes > 0 {
                    ui.label(mono_meta(
                        format!("{:.1} MB", entry.file_size_bytes as f64 / (1024.0 * 1024.0)),
                        type_scale::MICRO,
                        tp.text_muted,
                    ));
                }
            });
        });

        if resp
            .on_hover_text(format!(
                "点击切换 4K 壁纸: {} ({})",
                entry.character_name_zh, entry.slug
            ))
            .clicked()
        {
            let mut next_ov = state.draft_overrides.clone();
            next_ov.p3r_wallpaper_slug = Some(entry.slug.clone());
            if let Some(cast_id) = normalize_p3r_cast_id(entry.character_id) {
                next_ov.p3r_cast_id = Some(cast_id.to_string());
            }
            next_ov.backdrop_mode = BackdropMode::Image;
            let clean = next_ov.sanitized();
            let target_theme = ThemeId::P3rReload;
            state.enter_preview(target_theme, clean.clone());
            state.p3r_slash_wipe_until = Some(elapsed + 0.28);
            state.set_feedback(
                format!(
                    "已切换 P3R 4K 壁纸: {} ({})",
                    entry.character_name_zh, entry.slug
                ),
                true,
                elapsed,
            );
            out.action = Some(ThemeCenterAction::Preview {
                theme: target_theme,
                overrides: clean,
            });
        }
    });

    let card_rect = inner.response.rect;
    let st = SdfSurfaceStyle::from_theme(
        tp,
        None,
        Some(palette::mix_color(
            tp.bg_card,
            char_accent,
            if selected { 0.11 } else { 0.03 },
            238,
        )),
        Some(char_accent),
        if selected { Some(char_accent) } else { None },
        selected,
        None,
    );
    soul_gfx::paint_sdf_surface_into_slot(ui.painter(), slot, card_rect, &st);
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

/// 原生十一曜主题自适应精密滑轨控件（替代原生 `egui::Slider`，全面遵循 11px 排印下限与切角/圆角骨相）。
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

    ui.label(mono_meta(readout, type_scale::MICRO, tp.text_primary));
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
                .size(type_scale::MICRO)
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

        // 轴 1：色板混搭（全部 11 曜）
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
            const ALL_SURFACES: [SurfaceStyleOverride; 7] = [
                SurfaceStyleOverride::Glass,
                SurfaceStyleOverride::LiquidGlass,
                SurfaceStyleOverride::Paper,
                SurfaceStyleOverride::Chamfer,
                SurfaceStyleOverride::Bookmark,
                SurfaceStyleOverride::DoubleRim,
                SurfaceStyleOverride::Solid,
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
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
            ui.label(
                RichText::new("玻璃模糊半径")
                    .size(type_scale::CAPTION)
                    .color(tp.text_secondary),
            );
            let default_blur_px = (state.draft_theme.palette().glass_refraction / 0.65 * 48.0)
                .round()
                .clamp(0.0, 48.0) as u8;
            let mut blur_f = ov.glass_blur_px.unwrap_or(default_blur_px) as f32;
            let blur_lbl = format!("{} px", blur_f.round() as u8);
            if themed_range_slider(
                ui,
                tp,
                &mut blur_f,
                0.0,
                48.0,
                1.0,
                &blur_lbl,
                tp.accent_secondary,
            ) {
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
    let st = SdfSurfaceStyle::from_theme(
        tp,
        Some(if tp.use_chamfer { 0.0 } else { 12.0 }),
        Some(tp.bg_glass_strong),
        Some(tp.accent_primary),
        None,
        false,
        None,
    );
    soul_gfx::paint_sdf_surface_into_slot(ui.painter(), slot, rect, &st);
}

fn render_flagship_gallery_grid(
    ui: &mut Ui,
    state: &mut ThemeCenterState,
    tp: &ThemePalette,
    assets: &mut Option<ThemeCenterAssets<'_>>,
    elapsed: f32,
    out: &mut ThemeCenterOutput,
) {
    let themes = state.filtered_themes();
    if themes.is_empty() {
        themed_sdf_section(ui, tp, tp.semantic_warn, 18, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("未匹配到符合条件的主题，可清空检索词查看全部十一曜旗舰。")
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

/// 按 P3R 角色 ID 与优先画风（Style 2 总攻击 16:9 / Style 1 负空间立绘）匹配本机 4K 壁纸条目，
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

/// P3R Reload 九姐妹独立主题专属 3 列画廊（9 套完整原生色板，含白龙前辈 & 千问高调浅色模式自动切换 + 双画风 4K 壁纸联动）。
fn render_p3r_nine_sisters_gallery_section(
    ui: &mut Ui,
    state: &mut ThemeCenterState,
    tp: &ThemePalette,
    assets: &mut Option<ThemeCenterAssets<'_>>,
    elapsed: f32,
    out: &mut ThemeCenterOutput,
) {
    let p3r_pal = ThemeId::P3rReload.palette();
    let p3r_cyan = p3r_pal.accent_primary;
    let p3r_crimson = p3r_pal.decor_seal;

    let catalog_owned: Option<Vec<P3rWallpaperEntry>> = assets
        .as_ref()
        .and_then(|a| a.p3r_catalog)
        .map(|c| c.entries().to_vec());
    let has_4k = catalog_owned.as_ref().is_some_and(|v| !v.is_empty());

    themed_sdf_section(ui, tp, p3r_cyan, 16, |ui| {
        // 顶栏：标题 + 双画风秒切胶囊 + 还原默认 P3R
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
            let (ir, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
            paint_icon(
                ui.painter(),
                ir.center(),
                16.0,
                IconKind::Sparkles,
                p3r_cyan,
                elapsed,
            );
            ui.label(bold_text(
                "P3R Reload 九姐妹独立主题 (9 套全量实装)",
                type_scale::SUBTITLE,
                tp.text_primary,
            ));
            semantic_badge(ui, tp, "7 深色 + 2 高调浅色", p3r_cyan);
            semantic_badge(ui, tp, "WCAG AA/AAA", tp.semantic_ok);
            if let Some(ref active_cast) = state.draft_overrides.p3r_cast_id {
                if state.draft_theme == ThemeId::P3rReload {
                    if let Some(spec) = p3r_cast_spec(active_cast) {
                        semantic_badge(
                            ui,
                            tp,
                            &format!("当前角色: {} {}", spec.num, spec.name_zh),
                            spec.accent_primary,
                        );
                    }
                }
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if state.draft_theme == ThemeId::P3rReload
                    && state.draft_overrides.p3r_cast_id.is_some()
                    && interactive_chip(ui, tp, "还原默认 P3R", false, tp.semantic_warn).clicked()
                {
                    let mut next_ov = state.draft_overrides.clone();
                    next_ov.p3r_cast_id = None;
                    next_ov.p3r_wallpaper_slug = None;
                    let clean = next_ov.sanitized();
                    state.enter_preview(ThemeId::P3rReload, clean.clone());
                    state.p3r_slash_wipe_until = Some(elapsed + 0.28);
                    out.action = Some(ThemeCenterAction::Preview {
                        theme: ThemeId::P3rReload,
                        overrides: clean,
                    });
                }
                if !has_4k {
                    if interactive_chip(
                        ui,
                        tp,
                        "前往商店按需下载 4K 壁纸包",
                        false,
                        p3r_cyan,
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
                }
            });
        });

        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(7.0, 5.0);
            ui.label(
                RichText::new("点选任意一位 AI 娘立刻全站变身专属色板（白龙前辈 / 千问自动切高调浅色模式）并联动匹配 4K 超清壁纸与对角线斜切转场。")
                    .size(scaled_px(type_scale::MICRO))
                    .color(tp.text_secondary),
            );
        });

        ui.add_space(8.0);
        // Style 2 总攻击 16:9 / Style 1 负空间立绘双画风秒切胶囊
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(7.0, 5.0);
            if interactive_chip(
                ui,
                tp,
                "Style 2 总攻击 16:9",
                state.p3r_style_filter == P3rWallpaperStyle::AllOut,
                p3r_cyan,
            )
            .on_hover_text("优先匹配 16:9 总攻击终结技画风 4K 壁纸")
            .clicked()
            {
                state.p3r_style_filter = P3rWallpaperStyle::AllOut;
                // 若当前已选中某位 P3R 角色，立即同步切换该角色的 Style 2 4K 壁纸
                if state.draft_theme == ThemeId::P3rReload {
                    if let Some(ref cid) = state.draft_overrides.p3r_cast_id.clone() {
                        let cat = assets.as_ref().and_then(|a| a.p3r_catalog);
                        if let Some(entry) =
                            find_p3r_wallpaper_for_cast(cat, cid, P3rWallpaperStyle::AllOut)
                        {
                            let mut next_ov = state.draft_overrides.clone();
                            next_ov.p3r_wallpaper_slug = Some(entry.slug.clone());
                            next_ov.backdrop_mode = BackdropMode::Image;
                            let clean = next_ov.sanitized();
                            state.enter_preview(ThemeId::P3rReload, clean.clone());
                            state.p3r_slash_wipe_until = Some(elapsed + 0.28);
                            out.action = Some(ThemeCenterAction::Preview {
                                theme: ThemeId::P3rReload,
                                overrides: clean,
                            });
                        }
                    }
                }
            }
            if interactive_chip(
                ui,
                tp,
                "Style 1 负空间立绘",
                state.p3r_style_filter == P3rWallpaperStyle::Portrait,
                p3r_crimson,
            )
            .on_hover_text("优先匹配负空间立绘丝网海报画风 4K 壁纸")
            .clicked()
            {
                state.p3r_style_filter = P3rWallpaperStyle::Portrait;
                if state.draft_theme == ThemeId::P3rReload {
                    if let Some(ref cid) = state.draft_overrides.p3r_cast_id.clone() {
                        let cat = assets.as_ref().and_then(|a| a.p3r_catalog);
                        if let Some(entry) =
                            find_p3r_wallpaper_for_cast(cat, cid, P3rWallpaperStyle::Portrait)
                        {
                            let mut next_ov = state.draft_overrides.clone();
                            next_ov.p3r_wallpaper_slug = Some(entry.slug.clone());
                            next_ov.backdrop_mode = BackdropMode::Image;
                            let clean = next_ov.sanitized();
                            state.enter_preview(ThemeId::P3rReload, clean.clone());
                            state.p3r_slash_wipe_until = Some(elapsed + 0.28);
                            out.action = Some(ThemeCenterAction::Preview {
                                theme: ThemeId::P3rReload,
                                overrides: clean,
                            });
                        }
                    }
                }
            }
        });

        ui.add_space(10.0);

        // 3 列九姐妹独立主题画廊网格
        let avail_w = ui.available_width().max(300.0);
        let cols = if avail_w >= 920.0 {
            3usize
        } else if avail_w >= 560.0 {
            2usize
        } else {
            1usize
        };
        let gap = 12.0_f32;
        let card_w = ((avail_w - gap * (cols as f32 - 1.0)) / cols as f32).max(230.0);

        for row in P3R_CAST_THEMES.chunks(cols) {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for spec in row {
                    ui.allocate_ui_with_layout(
                        vec2(card_w, 0.0),
                        Layout::top_down(Align::Min),
                        |ui| {
                            render_p3r_cast_theme_card(
                                ui, state, spec, card_w, assets, elapsed, out,
                            );
                        },
                    );
                }
            });
            ui.add_space(12.0);
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn render_p3r_cast_theme_card(
    ui: &mut Ui,
    state: &mut ThemeCenterState,
    spec: &P3rCastThemeSpec,
    card_w: f32,
    assets: &mut Option<ThemeCenterAssets<'_>>,
    elapsed: f32,
    out: &mut ThemeCenterOutput,
) {
    let cast_pal = p3r_cast_palette(spec.id).unwrap_or_else(|| ThemeId::P3rReload.palette());
    let is_persisted_cast = state.persisted_theme == ThemeId::P3rReload
        && state
            .persisted_overrides
            .p3r_cast_id
            .as_deref()
            .is_some_and(|c| c == spec.id);
    let is_draft_cast = state.draft_theme == ThemeId::P3rReload
        && state
            .draft_overrides
            .p3r_cast_id
            .as_deref()
            .is_some_and(|c| c == spec.id);
    let is_preview_target = state.is_previewing() && is_draft_cast;
    let is_active_now = !state.is_previewing() && is_persisted_cast;
    let is_highlighted = is_preview_target || is_active_now;

    let matched_wp: Option<P3rWallpaperEntry> = assets
        .as_ref()
        .and_then(|a| a.p3r_catalog)
        .and_then(|cat| find_p3r_wallpaper_for_cast(Some(cat), spec.id, state.p3r_style_filter))
        .cloned();
    let ratio = wcag_contrast_ratio(cast_pal.text_primary, cast_pal.surface_1);

    let card_slot = ui.painter().add(Shape::Noop);
    let inner = Frame::NONE.inner_margin(Margin::same(11)).show(ui, |ui| {
        let inner_w = (card_w - 22.0).max(200.0);
        ui.set_width(inner_w);

        // 1. 4K 专属缩略图（自动匹配当前 Style 2 总攻击 / Style 1 负空间立绘，缺图时绘制高定 P3R 斜切海报封面）
        let is_portrait_style = matched_wp
            .as_ref()
            .map(|e| e.style == P3rWallpaperStyle::Portrait)
            .unwrap_or(state.p3r_style_filter == P3rWallpaperStyle::Portrait);
        let thumb_h = if is_portrait_style {
            156.0_f32
        } else {
            98.0_f32
        };
        let (thumb_rect, thumb_resp) =
            ui.allocate_exact_size(vec2(inner_w, thumb_h), Sense::click());
        if thumb_resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if ui.is_rect_visible(thumb_rect) {
            let p = ui.painter();
            let clipped = p.with_clip_rect(thumb_rect);
            let cr = CornerRadius::same(2);
            clipped.rect_filled(thumb_rect, cr, cast_pal.surface_0);

            let tex = matched_wp.as_ref().and_then(|entry| {
                assets
                    .as_mut()
                    .and_then(|a| a.tex_cache.load_p3r_wallpaper_thumbnail(ui.ctx(), entry, 360))
            });
            if let Some((tex_id, sz)) = tex {
                if is_portrait_style {
                    // 负空间立绘（2:3 竖图）：完整 contain 居中绘制，绝不裁头，两侧融入角色专属底色与轻辉光
                    paint_radial_glow(
                        &clipped,
                        pos2(thumb_rect.left() + thumb_rect.width() * 0.16, thumb_rect.center().y),
                        58.0,
                        spec.accent_primary,
                        if cast_pal.is_light { 26 } else { 38 },
                    );
                    paint_radial_glow(
                        &clipped,
                        pos2(thumb_rect.right() - thumb_rect.width() * 0.16, thumb_rect.center().y),
                        58.0,
                        spec.accent_secondary,
                        if cast_pal.is_light { 22 } else { 32 },
                    );
                    let fit_rect = compute_contain_rect(thumb_rect, sz);
                    let full_uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                    paint_rounded_image(&clipped, fit_rect, tex_id, full_uv, 0.0, Color32::WHITE);
                } else {
                    let uv = compute_cover_uv(thumb_rect, sz, 0.5, 0.42);
                    paint_rounded_image(&clipped, thumb_rect, tex_id, uv, 2.0, Color32::WHITE);
                }
                // 左下轻量梯度遮罩确保序号与英文可读
                let strip = Rect::from_min_max(
                    pos2(thumb_rect.left(), thumb_rect.bottom() - 24.0),
                    thumb_rect.right_bottom(),
                );
                clipped.rect_filled(
                    strip,
                    CornerRadius::ZERO,
                    palette::with_alpha(cast_pal.surface_0, if cast_pal.is_light { 190 } else { 175 }),
                );
            } else {
                // 高定 P3R 丝网斜切矢量海报封面（未下载 4K 扩展包时依然惊艳）
                let slant = thumb_rect.height() * 0.42;
                let slash_poly = vec![
                    pos2(thumb_rect.left() + thumb_rect.width() * 0.56, thumb_rect.top()),
                    pos2(thumb_rect.right(), thumb_rect.top()),
                    pos2(thumb_rect.right(), thumb_rect.bottom()),
                    pos2(
                        thumb_rect.left() + thumb_rect.width() * 0.56 - slant,
                        thumb_rect.bottom(),
                    ),
                ];
                clipped.add(Shape::convex_polygon(
                    slash_poly,
                    palette::with_alpha(
                        spec.accent_primary,
                        if cast_pal.is_light { 42 } else { 58 },
                    ),
                    Stroke::NONE,
                ));
                let seal_band = vec![
                    pos2(thumb_rect.left() + thumb_rect.width() * 0.50, thumb_rect.top()),
                    pos2(thumb_rect.left() + thumb_rect.width() * 0.54, thumb_rect.top()),
                    pos2(
                        thumb_rect.left() + thumb_rect.width() * 0.54 - slant,
                        thumb_rect.bottom(),
                    ),
                    pos2(
                        thumb_rect.left() + thumb_rect.width() * 0.50 - slant,
                        thumb_rect.bottom(),
                    ),
                ];
                clipped.add(Shape::convex_polygon(
                    seal_band,
                    palette::with_alpha(spec.seal, 185),
                    Stroke::NONE,
                ));
                paint_radial_glow(
                    &clipped,
                    pos2(thumb_rect.left() + 42.0, thumb_rect.center().y),
                    56.0,
                    spec.accent_secondary,
                    if cast_pal.is_light { 44 } else { 62 },
                );
                clipped.text(
                    pos2(thumb_rect.left() + 14.0, thumb_rect.top() + 14.0),
                    egui::Align2::LEFT_TOP,
                    spec.num,
                    FontId::new(26.0, bold_family_for(ui.ctx())),
                    palette::with_alpha(cast_pal.accent_primary, 220),
                );
                clipped.text(
                    pos2(thumb_rect.left() + 14.0, thumb_rect.top() + 46.0),
                    egui::Align2::LEFT_TOP,
                    spec.en,
                    FontId::monospace(12.5),
                    cast_pal.text_secondary,
                );
            }

            // 右上斜切战术边线 + 左下编号角标
            clipped.line_segment(
                [
                    pos2(thumb_rect.right() - 12.0, thumb_rect.top()),
                    pos2(thumb_rect.right(), thumb_rect.top() + 12.0),
                ],
                Stroke::new(2.2_f32, spec.seal),
            );
            clipped.text(
                pos2(thumb_rect.left() + 8.0, thumb_rect.bottom() - 18.0),
                egui::Align2::LEFT_TOP,
                spec.arcana,
                FontId::monospace(11.0),
                cast_pal.text_primary,
            );
            clipped.rect_stroke(
                thumb_rect,
                cr,
                Stroke::new(
                    if is_highlighted { 1.8_f32 } else { 1.0_f32 },
                    if is_highlighted {
                        cast_pal.accent_primary
                    } else {
                        palette::with_alpha(cast_pal.accent_primary, 130)
                    },
                ),
                StrokeKind::Inside,
            );
        }

        // 点击缩略图快捷触发实时试穿 + 斜切转场
        if thumb_resp
            .on_hover_text(format!(
                "点击实时试穿 {} {} · {}",
                spec.num, spec.name_zh, spec.title_zh
            ))
            .clicked()
        {
            let mut next_ov = state.draft_overrides.clone();
            next_ov.p3r_cast_id = Some(spec.id.to_string());
            next_ov.palette_theme_id = None;
            if let Some(ref wp) = matched_wp {
                next_ov.p3r_wallpaper_slug = Some(wp.slug.clone());
                next_ov.backdrop_mode = BackdropMode::Image;
            }
            let clean = next_ov.sanitized();
            state.enter_preview(ThemeId::P3rReload, clean.clone());
            state.p3r_slash_wipe_until = Some(elapsed + 0.28);
            out.action = Some(ThemeCenterAction::Preview {
                theme: ThemeId::P3rReload,
                overrides: clean,
            });
        }

        ui.add_space(8.0);

        // 2. 角色编号 + 中文名 + 深色/浅色标签
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
            ui.label(mono_meta(spec.num, type_scale::MICRO, cast_pal.accent_primary));
            ui.label(
                RichText::new(format!("{} · {}", spec.name_zh, spec.title_zh))
                    .font(FontId::new(
                        type_scale::CAPTION + 0.5,
                        bold_family_for(ui.ctx()),
                    ))
                    .color(cast_pal.text_primary),
            );
            semantic_badge(
                ui,
                &cast_pal,
                if spec.is_light { "浅色高调" } else { "深色战术" },
                if spec.is_light {
                    cast_pal.accent_primary
                } else {
                    cast_pal.accent_secondary
                },
            );
        });

        ui.add_space(3.0);
        ui.label(
            RichText::new(spec.tagline)
                .size(type_scale::MICRO)
                .color(cast_pal.text_secondary),
        );

        ui.add_space(7.0);

        // 3. 5 色专属色带 + 对比度读数
        ui.horizontal(|ui| {
            let swatches = [
                spec.surface_0,
                spec.surface_1,
                spec.accent_primary,
                spec.accent_secondary,
                spec.seal,
            ];
            for col in swatches {
                let (sr, _) = ui.allocate_exact_size(vec2(18.0, 10.0), Sense::hover());
                ui.painter().rect_filled(sr, CornerRadius::same(1), col);
                ui.painter().rect_stroke(
                    sr,
                    CornerRadius::same(1),
                    Stroke::new(0.75_f32, palette::with_alpha(cast_pal.text_primary, 84)),
                    StrokeKind::Inside,
                );
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(mono_meta(
                    format!("{ratio:.1}:1"),
                    type_scale::MICRO,
                    cast_pal.semantic_ok,
                ));
            });
        });

        ui.add_space(8.0);
        let sep_y = ui.cursor().top();
        paint_fading_hairline(
            ui.painter(),
            ui.max_rect().left(),
            ui.max_rect().right(),
            sep_y,
            0.8,
            palette::with_alpha(cast_pal.hairline, 175),
        );
        ui.add_space(7.0);

        // 4. 操作按钮：实时试穿 + 一键换装 / 立即应用
        ui.horizontal(|ui| {
            if action_pill_button(
                ui,
                Some(IconKind::EyeDejaVu),
                if is_preview_target { "试穿中" } else { "实时试穿" },
                cast_pal.accent_secondary,
                is_preview_target,
                elapsed,
            )
            .clicked()
            {
                let mut next_ov = state.draft_overrides.clone();
                next_ov.p3r_cast_id = Some(spec.id.to_string());
                next_ov.palette_theme_id = None;
                if let Some(ref wp) = matched_wp {
                    next_ov.p3r_wallpaper_slug = Some(wp.slug.clone());
                    next_ov.backdrop_mode = BackdropMode::Image;
                }
                let clean = next_ov.sanitized();
                state.enter_preview(ThemeId::P3rReload, clean.clone());
                state.p3r_slash_wipe_until = Some(elapsed + 0.28);
                out.action = Some(ThemeCenterAction::Preview {
                    theme: ThemeId::P3rReload,
                    overrides: clean,
                });
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let apply_lbl = if is_active_now {
                    "当前生效"
                } else {
                    "一键换装"
                };
                if action_pill_button(
                    ui,
                    Some(IconKind::Check),
                    apply_lbl,
                    cast_pal.accent_primary,
                    !is_active_now,
                    elapsed,
                )
                .on_hover_text(format!(
                    "立即换装 {} {}（完整色板 + 匹配 4K 壁纸 + 斜切转场并保存）",
                    spec.num, spec.name_zh
                ))
                .clicked()
                {
                    let mut next_ov = state.draft_overrides.clone();
                    next_ov.p3r_cast_id = Some(spec.id.to_string());
                    next_ov.palette_theme_id = None;
                    if let Some(ref wp) = matched_wp {
                        next_ov.p3r_wallpaper_slug = Some(wp.slug.clone());
                        next_ov.backdrop_mode = BackdropMode::Image;
                    }
                    state.draft_theme = ThemeId::P3rReload;
                    state.draft_overrides = next_ov.sanitized();
                    let (saved_t, saved_ov) = state.commit_current();
                    state.p3r_slash_wipe_until = Some(elapsed + 0.28);
                    state.set_feedback(
                        format!(
                            "已一键换装 {} {} · {}",
                            spec.num, spec.name_zh, spec.title_zh
                        ),
                        true,
                        elapsed,
                    );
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
        .filter(|&m| card_rect.expand(36.0).contains(m));
    let mut card_st = SdfSurfaceStyle::from_theme(
        &cast_pal,
        None,
        Some(palette::mix_color(
            cast_pal.bg_card,
            cast_pal.accent_primary,
            if is_highlighted { 0.09 } else { 0.03 },
            246,
        )),
        Some(cast_pal.accent_primary),
        if is_highlighted {
            Some(cast_pal.accent_primary)
        } else {
            None
        },
        is_highlighted || hover_pos.is_some(),
        hover_pos,
    );
    if is_highlighted {
        card_st.border_width = card_st.border_width.max(1.5);
        card_st.border_color = palette::with_alpha(cast_pal.accent_primary, 232);
    }
    soul_gfx::paint_sdf_surface_into_slot(ui.painter(), card_slot, card_rect, &card_st);
    let clipped = ui.painter().with_clip_rect(card_rect);
    crate::soul_gfx::stage_widgets::paint_card_theme_ornament(&clipped, card_rect, &cast_pal, elapsed);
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
    let is_persisted = tid == state.persisted_theme;
    let is_preview_target = state.is_previewing() && tid == state.draft_theme;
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

        // 1. 顶部原生微缩桌面仿真预览区（98px 高）
        let mock_w = (card_w - 24.0).max(200.0);
        let mock_h = 98.0_f32;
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
            .on_hover_text(format!("点击实时试穿 {}", tid.display_name()))
            .clicked()
        {
            state.enter_preview(tid, state.draft_overrides.clone());
            if tid == ThemeId::P3rReload {
                state.p3r_slash_wipe_until = Some(elapsed + 0.28);
            }
            out.action = Some(ThemeCenterAction::Preview {
                theme: tid,
                overrides: state.draft_overrides.clone(),
            });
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
                type_scale::MICRO,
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
        ui.label(
            RichText::new(tid.subtitle())
                .size(type_scale::MICRO)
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
                    type_scale::MICRO,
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
            if action_pill_button(
                ui,
                Some(IconKind::EyeDejaVu),
                if is_preview_target {
                    "试穿中"
                } else {
                    "实时试穿"
                },
                pal.accent_secondary,
                is_preview_target,
                elapsed,
            )
            .clicked()
            {
                state.enter_preview(tid, state.draft_overrides.clone());
                if tid == ThemeId::P3rReload {
                    state.p3r_slash_wipe_until = Some(elapsed + 0.28);
                }
                out.action = Some(ThemeCenterAction::Preview {
                    theme: tid,
                    overrides: state.draft_overrides.clone(),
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
                    state.draft_theme = tid;
                    let (saved_t, saved_ov) = state.commit_current();
                    if tid == ThemeId::P3rReload {
                        state.p3r_slash_wipe_until = Some(elapsed + 0.28);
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
    let mut card_st = SdfSurfaceStyle::from_theme(
        &pal,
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
    if is_highlighted {
        card_st.border_width = card_st.border_width.max(1.5);
        card_st.border_color = palette::with_alpha(pal.accent_primary, 232);
    }
    soul_gfx::paint_sdf_surface_into_slot(ui.painter(), card_slot, card_rect, &card_st);
    let clipped = ui.painter().with_clip_rect(card_rect);
    crate::soul_gfx::stage_widgets::paint_card_theme_ornament(&clipped, card_rect, &pal, elapsed);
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
    let r = if pal.use_chamfer {
        0.0
    } else {
        pal.card_radius.clamp(4.0, 12.0)
    };
    let cr = CornerRadius::same(r as u8);

    // 1. 外轮廓与底色（Horizon 系列严禁叠任何照片底图，直接呈现纯正径向渐变 + V8 黑洞视界）
    if matches!(tid, ThemeId::HorizonVoid | ThemeId::HorizonPorcelain) {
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
    if tid == ThemeId::NeoCeladonEditorial {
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
            FontId::monospace(scaled_px(type_scale::MICRO)),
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
    let mut st = SdfSurfaceStyle::from_theme(
        tp,
        Some(if tp.use_chamfer { 0.0 } else { 12.0 }),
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
}

const WORKSHOP_SURFACE_STYLES: &[(&str, &str)] = &[
    ("glass", "磨砂玻璃"),
    ("liquid-glass", "液态折射"),
    ("paper", "宣纸乌丝"),
    ("chamfer", "战术斜切"),
    ("bookmark", "手账书签"),
    ("double-rim", "极光双线"),
    ("solid", "纯色素面"),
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

    themed_sdf_section(ui, tp, eff_pal.accent_highlight, 15, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(bold_text(
                "主题工坊 · 自定义与打包投稿",
                type_scale::TITLE,
                tp.text_primary,
            ));
            semantic_badge(ui, tp, "agentsoul.theme/v1", eff_pal.accent_highlight);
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
                            type_scale::MICRO,
                            if text_ok {
                                tp.semantic_ok
                            } else {
                                tp.semantic_err
                            },
                        ));
                        ui.label(mono_meta(
                            format!("次正文/卡片 {r_muted:.2}:1 (>=4.5)"),
                            type_scale::MICRO,
                            if muted_ok {
                                tp.semantic_ok
                            } else {
                                tp.semantic_warn
                            },
                        ));
                        ui.label(mono_meta(
                            format!("主强调/底色 {r_accent:.2}:1 (>=3.0)"),
                            type_scale::MICRO,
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
                    .size(scaled_px(type_scale::MICRO))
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
                            type_scale::MICRO,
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

        // 导入 .soultheme / .json 文件
        ui.add_space(10.0);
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
                                type_scale::MICRO,
                                tp.text_secondary,
                            ));
                        });
                        ui.add_space(3.0);
                        ui.label(mono_meta(
                            format!("路径: {}", pkg.file_path),
                            type_scale::MICRO,
                            tp.text_primary,
                        ));
                        let sha_short: String = pkg.sha256.chars().take(24).collect();
                        ui.horizontal_wrapped(|ui| {
                            ui.label(mono_meta(
                                format!("SHA256: {sha_short}..."),
                                type_scale::MICRO,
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
                                type_scale::MICRO,
                                tp.text_secondary,
                            ));
                        });
                        ui.add_space(3.0);
                        ui.label(mono_meta(
                            format!("导出目录: {}", pr.submission_dir),
                            type_scale::MICRO,
                            tp.text_primary,
                        ));
                        if !pr.gh_command.is_empty() {
                            ui.label(mono_meta(
                                format!("gh 命令: {}", pr.gh_command),
                                type_scale::MICRO,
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
                                type_scale::MICRO,
                                tp.text_primary,
                            ));
                        });
                        if !mr.poses.is_empty() {
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.label(mono_meta(
                                    "姿态清单:",
                                    type_scale::MICRO,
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
                            ui.label(mono_meta(ext_str, type_scale::MICRO, tp.text_secondary));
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
                        .size(scaled_px(type_scale::MICRO))
                        .color(tp.text_secondary),
                );
                ui.add(
                    TextEdit::singleline(hex)
                        .frame(false)
                        .font(FontId::monospace(scaled_px(type_scale::MICRO)))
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
                format!("社区与自制主题画廊 ({})", state.remote_themes.len()),
                type_scale::BODY,
                tp.text_primary,
            ));
            semantic_badge(ui, tp, "支持切换 · 二次编辑 · 删除", tp.accent_secondary);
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
                            type_scale::MICRO,
                            tp.text_muted,
                        ));
                        if is_active {
                            semantic_badge(ui, tp, "当前生效", tp.semantic_ok);
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if interactive_chip(ui, tp, "删除", false, tp.semantic_err)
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

        assert_eq!(st.filtered_themes().len(), 11);
        st.filter = ThemeFilterTab::Dark;
        assert_eq!(st.filtered_themes().len(), 8);
        st.filter = ThemeFilterTab::Light;
        assert_eq!(st.filtered_themes().len(), 3);
        st.filter = ThemeFilterTab::Character;
        assert_eq!(
            st.filtered_themes(),
            vec![
                ThemeId::AbyssalBiolume,
                ThemeId::GeminiStarcat,
                ThemeId::P3rReload,
            ]
        );

        st.filter = ThemeFilterTab::All;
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
        let exported = st.export_config_json();

        let mut target = ThemeCenterState::new(ThemeId::AbyssalBiolume, ThemeOverrides::default());
        let (imp_theme, imp_ov) = target
            .import_config_json(&exported)
            .expect("导出 JSON 应无损导入");
        assert_eq!(imp_theme, ThemeId::GoldenDuskStudy);
        assert_eq!(imp_ov, custom_ov);
        assert!(target.is_previewing());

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
                            "description": "18张 4K 原画壁纸包",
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
}
