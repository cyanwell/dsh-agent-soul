// Auto-split domain module from models.rs — theme
#![allow(unused_imports, dead_code)]
use super::*;
use super::core::*;
use super::team::*;


// ═════════════════════════════════════════════════════════════════════════════
// v2.4 主题中心可选在线同步 DTO (/api/themes & POST /api/themes/active)
// ═════════════════════════════════════════════════════════════════════════════

/// 面向 7310 `/api/themes/active` 的 5 轴覆写传输对象（`surfaceStyle` 严格使用 kebab-case 对齐 `themes.mjs`）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeOverridesRemoteDto {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub palette_theme_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backdrop_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backdrop_opacity: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface_style: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_u8_lossy"
    )]
    pub glass_blur_px: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motion_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_scale: Option<f32>,
    #[serde(default = "default_true_theme_sync")]
    pub sync_avatar_on_theme_change: bool,
    #[serde(default, rename = "p3rCastId", skip_serializing_if = "Option::is_none")]
    pub p3r_cast_id: Option<String>,
    #[serde(
        default,
        rename = "p3rWallpaperSlug",
        skip_serializing_if = "Option::is_none"
    )]
    pub p3r_wallpaper_slug: Option<String>,
}


fn default_true_theme_sync() -> bool {
    true
}


/// Wave 9 P1-19：独立记录用户显式修改过的可空主题覆盖项，
/// 彻底与「上一主题的有效渲染值 `active_theme_overrides()`」解耦：
/// 未由用户显式修改的字段始终保持 `None`，切主题时绝不跨主题污染新主题 manifest 的 `fontScale`/`motion`，
/// 回写 Core `POST /api/themes/active` 时也不会把默认 `1.0`/`Full` 显式写死。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ExplicitUserThemeOverrides {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub palette_theme_id: Option<crate::theme::ThemeId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backdrop_mode: Option<crate::theme::BackdropMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backdrop_opacity: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface_style: Option<crate::theme::SurfaceStyleOverride>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glass_blur_px: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motion_mode: Option<crate::theme::MotionMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_scale: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sync_avatar_on_theme_change: Option<bool>,
    #[serde(default, rename = "p3rCastId", skip_serializing_if = "Option::is_none")]
    pub p3r_cast_id: Option<String>,
    #[serde(
        default,
        rename = "p3rWallpaperSlug",
        skip_serializing_if = "Option::is_none"
    )]
    pub p3r_wallpaper_slug: Option<String>,
}


#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeActiveSyncRequest {
    pub active_theme_id: String,
    pub overrides: ThemeOverridesRemoteDto,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_revision: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset_overrides: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sync_stage_mode: Option<bool>,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeRemoteState {
    #[serde(default)]
    pub active_theme_id: String,
    #[serde(default)]
    pub overrides: ThemeOverridesRemoteDto,
    #[serde(default)]
    pub updated_at: Option<String>,
    #[serde(default)]
    pub revision: u64,
    #[serde(default)]
    pub digest: Option<String>,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeActiveSyncResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub status_code: u16,
    #[serde(default)]
    pub conflict: bool,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub state: Option<ThemeRemoteState>,
    #[serde(default)]
    pub synced_avatar: Option<ThemeSyncedAvatarInfo>,
    #[serde(default)]
    pub active_theme: Option<Value>,
    #[serde(default)]
    pub snapshot: Option<Value>,
    #[serde(default)]
    pub themes: Vec<Value>,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemesCatalogResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub state: Option<ThemeRemoteState>,
    #[serde(default)]
    pub active_theme: Option<Value>,
    #[serde(default)]
    pub snapshot: Option<Value>,
    #[serde(default)]
    pub revision: u64,
    #[serde(default)]
    pub digest: Option<String>,
    #[serde(default)]
    pub themes: Vec<Value>,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemePackageResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub file_path: String,
    #[serde(default)]
    pub file_name: String,
    #[serde(default)]
    pub sha256: String,
    #[serde(default)]
    pub size_bytes: u64,
    #[serde(default)]
    pub max_pr_bytes: u64,
    #[serde(default)]
    pub pr_eligible: bool,
    #[serde(default)]
    pub pr_hint: Option<String>,
    #[serde(default)]
    pub wcag: Option<Value>,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
    #[serde(default)]
    pub details: Vec<String>,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeImportResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub theme: Option<Value>,
    #[serde(default)]
    pub wcag: Option<Value>,
    #[serde(default)]
    pub state: Option<ThemeRemoteState>,
    #[serde(default)]
    pub themes: Vec<Value>,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
    #[serde(default)]
    pub details: Vec<String>,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemePreparePrResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub submission_dir: String,
    #[serde(default)]
    pub theme_dir: String,
    #[serde(default)]
    pub pr_template_path: String,
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub size_bytes: u64,
    #[serde(default)]
    pub within_git_limit: bool,
    #[serde(default)]
    pub wcag: Option<Value>,
    #[serde(default)]
    pub pr_title: String,
    #[serde(default)]
    pub pr_body: String,
    #[serde(default)]
    pub github_pr_url: String,
    #[serde(default)]
    pub gh_command: String,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
    #[serde(default)]
    pub details: Vec<String>,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeDeleteResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub deleted: bool,
    #[serde(default)]
    pub themes: Vec<Value>,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
}
