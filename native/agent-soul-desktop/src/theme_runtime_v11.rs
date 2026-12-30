//! AgentSoul v4 Wave 9 — Zero-Recompile Dynamic Theme v1.1 Runtime (`theme_runtime_v11.rs`).
//!
//! Hardened native runtime module:
//! 1. **Dynamic Theme Identity (`ThemeKey` + `DynamicThemeRuntime`)**: resolves ANY valid
//!    community theme ID from Core's `ThemeSnapshot` or nullable `ThemeSnapshotRemoteDto`
//!    into a unified `ThemePalette`, `RuntimeSurface`, `RuntimeTypography`, `MotionMode`,
//!    sanitized SVG icons and scene slots.
//! 2. **Zero-Panic Runtime Local & Embedded Font Loader (P0-01 + P1-13 + P1-21)**:
//!    validates complete SFNT binary structure (no duplicate table tags, `head` magic
//!    `0x5F0F3CF5`, `unitsPerEm` in `16..=16384`, valid `maxp` version & `numGlyphs >= 1`,
//!    `hhea`/`hmtx`/`cmap`, `glyf+loca` or `CFF`, `<= 24 MiB`), then validates with
//!    `ttf_parser::Face::parse` AND `ab_glyph::FontRef::try_from_slice` (identical to
//!    `epaint 0.31.1`) purely via `Result` — ZERO `catch_unwind`, 100% panic-safe even
//!    under `[profile.release] panic = "abort"`. Enforces 1:1 role-to-env-var mapping
//!    and supports SHA-256 verified `embeddedFonts` + `Display` font family.
//! 3. **Strict Static SVG Subset Validator & Reserializer (P1-11)**: single-root `<svg>`
//!    balanced XML stack, Core-aligned icon attribute whitelist, duplicate attribute
//!    rejection, `xmlns` check, `<= 64 KiB`, `<= 256` nodes, depth `<= 16`, path commands
//!    `<= 4096`, valid `viewBox` (`1..=4096` or derived from `width`/`height`), and
//!    controlled reserialization.
//! 4. **Cross-End Parity Portrait Negative-Space Scene Framing (P1-20)**: supports both
//!    canonical v1.1 `{ asset, focalPoint: {x, y}, anchor: {x, y}, protectedRect, fill }`
//!    and legacy `{ image, focalPoint: [x, y], negativeSpaceFill }` + `#RGB/#RGBA/#RRGGBB/#RRGGBBAA/rgb()/rgba()`.
//!    Uses `anchor.x / anchor.y` for `contain` positioning (matching Web 1920x1080 `anchor.x=0.72 => 1022.4` exactly).

use crate::theme::{
    palette, BackdropMode, MotionMode, SurfaceStyleOverride, ThemeId, ThemeOverrides, ThemePalette,
};
use crate::ui_kit::IconKind;
use ab_glyph::{Font as AbGlyphFont, FontRef, ScaleFont};
use egui::{pos2, vec2, Color32, FontData, FontDefinitions, FontFamily, Rect};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

/// Maximum permitted local font binary size (24 MiB).
pub const MAX_LOCAL_FONT_BYTES: usize = 24 * 1024 * 1024;
/// Maximum permitted single SVG icon override size (64 KiB).
pub const MAX_SVG_ICON_BYTES: usize = 64 * 1024;
/// Maximum allowed SVG element count.
pub const MAX_SVG_NODES: usize = 256;
/// Maximum allowed SVG nesting depth.
pub const MAX_SVG_DEPTH: usize = 16;
/// Maximum allowed SVG `<path d="...">` command count across a single icon.
pub const MAX_SVG_PATH_COMMANDS: usize = 4096;
/// Dedicated egui named font family for theme display titles.
pub const FONT_FAMILY_DISPLAY: &str = "Display";

/// Optional shell guidance carried by `.soultheme` v1.2 manifests.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThemeManifestV12 {
    #[serde(default, alias = "shellProfile")]
    pub shell_profile: Option<String>,
    #[serde(default, alias = "uiPreset")]
    pub ui_preset: Option<Value>,
}

/// Normalized UI preset metadata carried by a v1.2 theme manifest.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeUiPreset {
    pub id: String,
    pub shell_profile: String,
    #[serde(default)]
    pub layout: Value,
}

pub fn theme_has_refactored_ui(theme_id: &str, runtime_shell_profile: Option<&str>) -> bool {
    let theme_id = theme_id.trim().to_ascii_lowercase();
    if theme_id == "tide-letter-r2" || theme_id == "tide-r2" {
        return true;
    }
    matches!(
        runtime_shell_profile.map(str::trim).map(str::to_ascii_lowercase).as_deref(),
        Some("tide-arc" | "astral-island" | "ion-star-tide")
    )
}

pub fn normalize_ui_preset(raw: &Value, shell_profile: Option<&str>) -> Option<RuntimeUiPreset> {
    let preset = raw.get("uiPreset").or_else(|| raw.get("ui_preset")).unwrap_or(raw);
    let object = preset.as_object();
    let raw_id = preset
        .as_str()
        .or_else(|| object.and_then(|map| map.get("id").or_else(|| map.get("preset"))).and_then(Value::as_str))
        .or(shell_profile)
        .or_else(|| object.and_then(|map| map.get("shellProfile").or_else(|| map.get("shell_profile"))).and_then(Value::as_str))?;
    let id = raw_id.trim().to_ascii_lowercase();
    if id.is_empty() || id.len() > 64 || !id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_') {
        return None;
    }
    let declared_profile = shell_profile
        .or_else(|| object.and_then(|map| map.get("shellProfile").or_else(|| map.get("shell_profile")).and_then(Value::as_str)));
    let normalized_profile = match declared_profile.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
        Some("classic") => "classic",
        Some("tide-arc") => "tide-arc",
        Some("astral-island" | "ion-star-tide") => "tide-arc",
        Some(_) => return None,
        None => match id.as_str() {
            "classic" => "classic",
            "tide-arc" | "astral-island" | "ion-star-tide" => "tide-arc",
            _ => return None,
        },
    };
    let raw_layout = object.and_then(|map| map.get("layout"));
    let layout_object = raw_layout.and_then(Value::as_object);
    if raw_layout.is_some_and(|value| !value.is_null() && !value.is_object()) {
        return None;
    }
    let bool_setting = |camel: &str, snake: &str, default: bool| -> Option<bool> {
        let value = layout_object.and_then(|map| map.get(camel).or_else(|| map.get(snake)));
        value.map_or(Some(default), Value::as_bool)
    };
    let home_arc = bool_setting("homeArc", "home_arc", normalized_profile == "tide-arc")?;
    let floating_top_bar = bool_setting(
        "floatingTopBar",
        "floating_top_bar",
        normalized_profile == "tide-arc",
    )?;
    let sidebar_style = layout_object
        .and_then(|map| map.get("sidebarStyle").or_else(|| map.get("sidebar_style")))
        .and_then(Value::as_str)
        .unwrap_or(match id.as_str() {
            "ion-star-tide" => "ion",
            _ if normalized_profile == "tide-arc" => "coastal",
            _ => "classic",
        })
        .trim()
        .to_ascii_lowercase();
    if !matches!(sidebar_style.as_str(), "coastal" | "classic" | "island" | "ion") {
        return None;
    }
    let welcome_layout = layout_object
        .and_then(|map| map.get("welcomeLayout").or_else(|| map.get("welcome_layout")))
        .and_then(Value::as_str)
        .unwrap_or(match id.as_str() {
            "ion-star-tide" => "ion",
            "astral-island" => "island",
            _ if normalized_profile == "tide-arc" => "arc",
            _ => "classic",
        })
        .trim()
        .to_ascii_lowercase();
    if !matches!(welcome_layout.as_str(), "classic" | "arc" | "island" | "ion") {
        return None;
    }
    let layout = serde_json::json!({
        "homeArc": home_arc,
        "floatingTopBar": floating_top_bar,
        "sidebarStyle": sidebar_style,
        "welcomeLayout": welcome_layout
    });
    Some(RuntimeUiPreset {
        id,
        shell_profile: normalized_profile.to_string(),
        layout,
    })
}

fn ensure_runtime_border_contrast(palette: &mut ThemePalette) {
    if crate::theme::wcag_contrast_ratio(palette.hairline, palette.surface_1) >= 1.65 {
        return;
    }
    let original = palette.hairline;
    let target = crate::theme::contrast_on(palette.surface_1);
    for step in 1..=100 {
        let candidate = crate::theme::palette::mix_color(
            original,
            target,
            step as f32 / 100.0,
            255,
        );
        if crate::theme::wcag_contrast_ratio(candidate, palette.surface_1) >= 1.65 {
            palette.hairline = candidate;
            palette.border_glass = candidate;
            return;
        }
    }
    palette.hairline = target;
    palette.border_glass = target;
}

/// Strictly whitelisted host environment variables that a theme manifest may hint.
pub const ALLOWED_FONT_ENV_VARS: [&str; 3] = [
    "AGENT_SOUL_DISPLAY_FONT",
    "AGENT_SOUL_BODY_FONT",
    "AGENT_SOUL_MONO_FONT",
];

// ── 1. Dynamic Theme Identity & Snapshot DTOs ───────────────────────────────

/// Unified runtime theme identity supporting both compiled builtin presets and
/// arbitrary zero-recompile community themes.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ThemeKey {
    Builtin(ThemeId),
    Custom(String),
}

impl ThemeKey {
    /// Parse an active theme ID strictly: exact builtin IDs map to `Builtin`,
    /// any other valid slug maps to `Custom(slug)` without silently collapsing to a builtin enum.
    pub fn parse(raw: &str) -> Result<Self, ThemeRuntimeError> {
        let trimmed = raw.trim().to_ascii_lowercase();
        if !is_valid_theme_id(&trimmed) {
            return Err(ThemeRuntimeError::InvalidThemeId(raw.to_string()));
        }
        for &builtin in &ThemeId::ALL {
            if builtin.as_str() == trimmed {
                return Ok(Self::Builtin(builtin));
            }
        }
        Ok(Self::Custom(trimmed))
    }

    pub fn as_str(&self) -> &str {
        match self {
            Self::Builtin(id) => id.as_str(),
            Self::Custom(id) => id.as_str(),
        }
    }

    pub fn is_custom(&self) -> bool {
        matches!(self, Self::Custom(_))
    }
}

/// Validates theme IDs matching `^[a-z0-9][a-z0-9_-]{0,63}$`.
pub fn is_valid_theme_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    if bytes.is_empty() || bytes.len() > 64 {
        return false;
    }
    if !bytes[0].is_ascii_lowercase() && !bytes[0].is_ascii_digit() {
        return false;
    }
    bytes
        .iter()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-' || *b == b'_')
}

/// Backwards-compatible snapshot DTO used by existing internal callers.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeSnapshot {
    #[serde(default)]
    pub revision: u64,
    #[serde(default)]
    pub digest: String,
    #[serde(alias = "active_theme_id")]
    pub active_theme_id: String,
    pub manifest: Value,
    #[serde(default)]
    pub overrides: Option<ThemeOverrides>,
}

/// Nullable remote overrides DTO matching Core's `/api/themes` and `/api/themes/runtime/:id` JSON.
/// Every field is `Option<...>` so JSON `null` values never fail deserialization and never
/// clobber a manifest's own `typography.scale` or `motion.defaultMode`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ThemeOverridesRemoteDto {
    pub palette_theme_id: Option<String>,
    pub backdrop_mode: Option<String>,
    #[serde(alias = "wallpaperOpacity")]
    pub backdrop_opacity: Option<f32>,
    pub surface_style: Option<String>,
    pub glass_blur_px: Option<u8>,
    pub motion_mode: Option<String>,
    pub font_scale: Option<f32>,
    pub sync_avatar_on_theme_change: Option<bool>,
    pub reading_dim_backdrop: Option<bool>,
    pub mood_border_beam: Option<bool>,
    pub p3r_wallpaper_slug: Option<String>,
    pub p3r_cast_id: Option<String>,
}

impl ThemeOverridesRemoteDto {
    /// Convert into concrete `ThemeOverrides` while filling unspecified fields from `base`.
    pub fn into_local_overrides(&self, base: &ThemeOverrides) -> ThemeOverrides {
        let mut out = base.clone();
        if let Some(ref pid) = self.palette_theme_id {
            if !pid.trim().is_empty() {
                out.palette_theme_id = Some(ThemeId::from_str_id(pid));
            }
        }
        if let Some(ref bm) = self.backdrop_mode {
            out.backdrop_mode = match bm.trim().to_ascii_lowercase().as_str() {
                "ambient" => BackdropMode::Ambient,
                "minimal" => BackdropMode::Minimal,
                "none" => BackdropMode::None,
                _ => BackdropMode::Image,
            };
        }
        if let Some(op) = self.backdrop_opacity {
            if op.is_finite() {
                out.backdrop_opacity = op.clamp(0.0, 1.0);
            }
        }
        if let Some(ref st) = self.surface_style {
            if !st.trim().is_empty() {
                out.surface_style = Some(parse_surface_style(st));
            }
        }
        if let Some(blur) = self.glass_blur_px {
            out.glass_blur_px = Some(blur.min(48));
        }
        if let Some(ref mo) = self.motion_mode {
            if !mo.trim().is_empty() {
                out.motion_mode = parse_motion_mode(mo);
            }
        }
        if let Some(fs) = self.font_scale {
            if fs.is_finite() {
                out.font_scale = clamp_font_scale(fs);
            }
        }
        if let Some(v) = self.sync_avatar_on_theme_change {
            out.sync_avatar_on_theme_change = v;
        }
        if let Some(v) = self.reading_dim_backdrop {
            out.reading_dim_backdrop = v;
        }
        if let Some(v) = self.mood_border_beam {
            out.mood_border_beam = v;
        }
        if let Some(ref slug) = self.p3r_wallpaper_slug {
            if !slug.trim().is_empty() {
                out.p3r_wallpaper_slug = Some(slug.clone());
            }
        }
        if let Some(ref cast) = self.p3r_cast_id {
            if !cast.trim().is_empty() {
                out.p3r_cast_id = Some(cast.clone());
            }
        }
        out.sanitized()
    }
}

/// Wire DTO directly matching Core's `agentsoul.theme-snapshot/v1` response.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeSnapshotRemoteDto {
    #[serde(default)]
    pub schema: Option<String>,
    #[serde(default)]
    pub revision: u64,
    #[serde(default)]
    pub digest: Option<String>,
    #[serde(default, alias = "manifest_digest")]
    pub manifest_digest: Option<String>,
    #[serde(default, alias = "asset_digest")]
    pub asset_digest: Option<String>,
    #[serde(alias = "active_theme_id")]
    pub active_theme_id: String,
    pub manifest: Value,
    #[serde(default)]
    pub overrides: Option<ThemeOverridesRemoteDto>,
    #[serde(default)]
    pub updated_at: Option<String>,
}

impl ThemeSnapshotRemoteDto {
    /// Compute effective cache digest incorporating snapshot digest, manifestDigest and assetDigest.
    pub fn effective_digest(&self) -> String {
        let base = self
            .digest
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                self.manifest_digest
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
            })
            .unwrap_or("");
        let asset = self.asset_digest.as_deref().unwrap_or("").trim();
        match (base.trim().is_empty(), asset.is_empty()) {
            (false, false) => format!("{}:{}", base.trim(), asset),
            (false, true) => base.trim().to_string(),
            (true, false) => format!("rev-{}-{}:{}", self.revision, self.active_theme_id, asset),
            (true, true) => format!("rev-{}-{}", self.revision, self.active_theme_id),
        }
    }
}

/// Unified surface geometry & material descriptor resolved from a v1/v1.1 manifest.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RuntimeSurface {
    pub style: SurfaceStyleOverride,
    pub radius_px: f32,
    pub glass_blur_px: f32,
    pub border_width_px: f32,
    pub chamfer_px: f32,
    pub chamfer_corners: [f32; 4],
    pub double_rim_inset_px: f32,
    pub noise_amount: f32,
    pub floating_island: bool,
}

impl Default for RuntimeSurface {
    fn default() -> Self {
        Self {
            style: SurfaceStyleOverride::Glass,
            radius_px: 14.0,
            glass_blur_px: 18.0,
            border_width_px: 1.0,
            chamfer_px: 0.0,
            chamfer_corners: [0.0; 4],
            double_rim_inset_px: 0.0,
            noise_amount: 0.03,
            floating_island: false,
        }
    }
}

/// Font role supported by v1.1 `typography.localFontHints` and `typography.embeddedFonts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RuntimeFontRole {
    Display,
    Body,
    Mono,
}

impl RuntimeFontRole {
    pub fn font_family(self) -> FontFamily {
        match self {
            Self::Display => FontFamily::Name(FONT_FAMILY_DISPLAY.into()),
            Self::Body => FontFamily::Proportional,
            Self::Mono => FontFamily::Monospace,
        }
    }

    pub fn expected_env_var(self) -> &'static str {
        match self {
            Self::Display => "AGENT_SOUL_DISPLAY_FONT",
            Self::Body => "AGENT_SOUL_BODY_FONT",
            Self::Mono => "AGENT_SOUL_MONO_FONT",
        }
    }

    pub fn from_str_role(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "display" => Some(Self::Display),
            "body" => Some(Self::Body),
            "mono" | "monospace" => Some(Self::Mono),
            _ => None,
        }
    }
}

/// Declarative local font hint carried in a `.soultheme` v1.1 manifest (never contains host paths).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalFontHintSpec {
    pub role: RuntimeFontRole,
    pub env_var: Option<String>,
    #[serde(default)]
    pub fallback_stack: Vec<String>,
    #[serde(default)]
    pub license_notice: String,
    #[serde(default)]
    pub commercial_allowed: bool,
}

/// Declarative embedded font entry parsed from v1.1 `typography.embeddedFonts`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmbeddedFontSpec {
    pub id: String,
    pub role: RuntimeFontRole,
    pub source: String,
    pub format: String,
    #[serde(default)]
    pub sha256: String,
    #[serde(default)]
    pub license: String,
    #[serde(default)]
    pub license_file: Option<String>,
    #[serde(default)]
    pub license_notice: String,
    #[serde(default)]
    pub commercial_allowed: bool,
    #[serde(default)]
    pub redistribution_allowed: bool,
}

/// Resolved typography configuration for a runtime theme.
#[derive(Debug, Clone, PartialEq)]
pub struct RuntimeTypography {
    pub display_font: Option<String>,
    pub body_font: Option<String>,
    pub mono_font: Option<String>,
    pub scale: f32,
    pub local_font_hints: Vec<LocalFontHintSpec>,
    pub embedded_fonts: Vec<EmbeddedFontSpec>,
}

impl Default for RuntimeTypography {
    fn default() -> Self {
        Self {
            display_font: None,
            body_font: None,
            mono_font: None,
            scale: 1.0,
            local_font_hints: Vec::new(),
            embedded_fonts: Vec::new(),
        }
    }
}

impl RuntimeTypography {
    /// Returns the egui `FontFamily` bound to a typography role (P1-21: Display -> `"Display"`).
    pub fn font_family_for_role(role: RuntimeFontRole) -> FontFamily {
        role.font_family()
    }
}

/// Helper for upper-layer UI painters to consume the runtime `"Display"` family safely,
/// falling back to `Proportional` if `"Display"` has not been registered on `ctx`.
pub fn display_font_family(ctx: &egui::Context) -> FontFamily {
    let target = FontFamily::Name(FONT_FAMILY_DISPLAY.into());
    let has_display = ctx.fonts(|f| f.families().iter().any(|fam| fam == &target));
    if has_display {
        target
    } else {
        FontFamily::Proportional
    }
}

/// Standardized v1.1 illustration slots.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SceneSlotKind {
    Home,
    Profile,
    ThemePreview,
    AvatarBackdrop,
    AvatarFrame,
    Zen,
}

impl SceneSlotKind {
    pub fn from_key(raw: &str) -> Option<Self> {
        match raw.trim() {
            "home" => Some(Self::Home),
            "profile" => Some(Self::Profile),
            "themePreview" | "preview" => Some(Self::ThemePreview),
            "avatarBackdrop" => Some(Self::AvatarBackdrop),
            "avatarFrame" => Some(Self::AvatarFrame),
            "zen" => Some(Self::Zen),
            _ => None,
        }
    }
}

/// Scene framing fit mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SceneFitMode {
    Contain,
    Cover,
    #[default]
    SafeCover,
}

impl SceneFitMode {
    pub fn from_str_mode(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "contain" => Self::Contain,
            "cover" => Self::Cover,
            _ => Self::SafeCover,
        }
    }
}

/// Normalized `[0.0, 1.0]` point.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NormalizedPoint {
    pub x: f32,
    pub y: f32,
}

impl Default for NormalizedPoint {
    fn default() -> Self {
        Self { x: 0.5, y: 0.22 }
    }
}

/// Normalized `[0.0, 1.0]` protected subject rectangle (e.g. character head/upper torso).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NormalizedRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl NormalizedRect {
    /// Default vertical character head/upper-body protection band (matches spec Section 4.5).
    pub fn default_portrait_head() -> Self {
        Self {
            x: 0.22,
            y: 0.02,
            width: 0.56,
            height: 0.44,
        }
    }

    /// Strictly clamp coordinates and dimensions so `0 <= x <= 1`, `0 <= y <= 1`,
    /// `x + width <= 1.0`, and `y + height <= 1.0` (never exceeds unit bounds).
    pub fn clamped(self) -> Self {
        let mut x = clamp01(self.x, 0.22);
        let mut y = clamp01(self.y, 0.02);
        let raw_w = if self.width.is_finite() {
            self.width.clamp(0.01, 1.0)
        } else {
            0.56
        };
        let raw_h = if self.height.is_finite() {
            self.height.clamp(0.01, 1.0)
        } else {
            0.44
        };
        if x + raw_w > 1.0 {
            x = (1.0 - raw_w).max(0.0);
        }
        if y + raw_h > 1.0 {
            y = (1.0 - raw_h).max(0.0);
        }
        let width = raw_w.min((1.0 - x).max(0.0));
        let height = raw_h.min((1.0 - y).max(0.0));
        Self {
            x,
            y,
            width,
            height,
        }
    }
}

/// Resolved declarative scene illustration slot from manifest `sceneSlots`.
#[derive(Debug, Clone, PartialEq)]
pub struct SceneSlotSpec {
    pub asset: String,
    pub fit: SceneFitMode,
    pub focal_point: NormalizedPoint,
    pub protected_rect: NormalizedRect,
    pub anchor: NormalizedPoint,
    pub negative_space_fill: Color32,
    pub opacity: f32,
}

/// Complete resolved theme ready for immediate rendering without recompilation.
#[derive(Debug, Clone)]
pub struct ResolvedRuntimeTheme {
    pub key: ThemeKey,
    pub revision: u64,
    pub digest: String,
    pub display_name: String,
    pub shell_profile: Option<String>,
    pub ui_preset: Option<RuntimeUiPreset>,
    pub base_theme: ThemeId,
    pub palette: ThemePalette,
    pub surface: RuntimeSurface,
    pub typography: RuntimeTypography,
    pub motion: MotionMode,
    pub icons: HashMap<IconKind, String>,
    pub icon_asset_refs: HashMap<IconKind, String>,
    pub scenes: HashMap<SceneSlotKind, SceneSlotSpec>,
}

/// Runtime errors produced when applying invalid snapshots.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThemeRuntimeError {
    InvalidThemeId(String),
    InvalidManifest(&'static str),
}

/// Stateful zero-recompile dynamic theme runtime holding committed + preview snapshots,
/// local font loader state, and digest-invalidated SVG icon override cache.
#[derive(Debug)]
pub struct DynamicThemeRuntime {
    committed: Arc<ResolvedRuntimeTheme>,
    preview: Option<Arc<ResolvedRuntimeTheme>>,
    icon_registry: SvgIconOverrideRegistry,
    last_font_diagnostics: Vec<FontResolutionOutcome>,
}

impl Default for DynamicThemeRuntime {
    fn default() -> Self {
        Self::new(ThemeId::default())
    }
}

impl DynamicThemeRuntime {
    pub fn new(initial: ThemeId) -> Self {
        let pal = initial.palette();
        let resolved = ResolvedRuntimeTheme {
            key: ThemeKey::Builtin(initial),
            revision: 0,
            digest: format!("builtin:{}", initial.as_str()),
            display_name: initial.display_name().to_string(),
            shell_profile: None,
            ui_preset: None,
            base_theme: initial,
            palette: pal,
            surface: surface_from_palette(&pal),
            typography: RuntimeTypography::default(),
            motion: MotionMode::Full,
            icons: HashMap::new(),
            icon_asset_refs: HashMap::new(),
            scenes: HashMap::new(),
        };
        Self {
            committed: Arc::new(resolved),
            preview: None,
            icon_registry: SvgIconOverrideRegistry::default(),
            last_font_diagnostics: Vec::new(),
        }
    }

    /// Unified single entry point for applying ANY builtin or community `ThemeSnapshot`.
    pub fn apply_snapshot(
        &mut self,
        snapshot: &ThemeSnapshot,
    ) -> Result<Arc<ResolvedRuntimeTheme>, ThemeRuntimeError> {
        let resolved = Arc::new(resolve_theme_snapshot(snapshot)?);
        self.icon_registry
            .sync_from_manifest(&resolved.digest, &resolved.icons);
        self.committed = Arc::clone(&resolved);
        self.preview = None;
        Ok(resolved)
    }

    /// Apply Core's nullable wire DTO directly without losing `Option` semantics on overrides.
    pub fn apply_remote_snapshot(
        &mut self,
        dto: &ThemeSnapshotRemoteDto,
    ) -> Result<Arc<ResolvedRuntimeTheme>, ThemeRuntimeError> {
        let resolved = Arc::new(resolve_remote_theme_snapshot(dto)?);
        self.icon_registry
            .sync_from_manifest(&resolved.digest, &resolved.icons);
        self.committed = Arc::clone(&resolved);
        self.preview = None;
        Ok(resolved)
    }

    /// Enter live preview without mutating the committed snapshot.
    pub fn begin_preview(
        &mut self,
        snapshot: &ThemeSnapshot,
    ) -> Result<Arc<ResolvedRuntimeTheme>, ThemeRuntimeError> {
        let resolved = Arc::new(resolve_theme_snapshot(snapshot)?);
        self.icon_registry
            .sync_from_manifest(&resolved.digest, &resolved.icons);
        self.preview = Some(Arc::clone(&resolved));
        Ok(resolved)
    }

    /// Cancel active preview and restore committed snapshot & icon cache cleanly.
    pub fn cancel_preview(&mut self) {
        if self.preview.take().is_some() {
            self.icon_registry
                .sync_from_manifest(&self.committed.digest, &self.committed.icons);
        }
    }

    /// Commit current preview snapshot if present.
    pub fn commit_preview(&mut self) {
        if let Some(prev) = self.preview.take() {
            self.committed = prev;
        }
    }

    pub fn active(&self) -> &ResolvedRuntimeTheme {
        self.preview.as_deref().unwrap_or(self.committed.as_ref())
    }

    pub fn committed(&self) -> &ResolvedRuntimeTheme {
        self.committed.as_ref()
    }

    pub fn icon_registry(&self) -> &SvgIconOverrideRegistry {
        &self.icon_registry
    }

    pub fn last_font_diagnostics(&self) -> &[FontResolutionOutcome] {
        &self.last_font_diagnostics
    }

    /// Compute unified effective font scale (`0.85..=1.35`) without double multiplication:
    /// explicit user override takes precedence over manifest `typography.scale`.
    pub fn effective_font_scale(&self, user_override: Option<f32>) -> f32 {
        let raw = user_override
            .filter(|v| v.is_finite())
            .unwrap_or(self.active().typography.scale);
        clamp_font_scale(raw)
    }

    /// Resolve optional local font hints for the active theme using the provided env lookup.
    pub fn resolve_active_local_fonts_with<F>(&mut self, env_lookup: F) -> Vec<LoadedLocalFont>
    where
        F: Fn(&str) -> Option<String>,
    {
        let hints = &self.active().typography.local_font_hints;
        let (loaded, outcomes) = resolve_local_fonts_from_hints(hints, env_lookup);
        self.last_font_diagnostics = outcomes;
        loaded
    }

    /// Resolve local font hints from host environment and install into `egui::Context`
    /// while preserving existing CJK fallback chains; restores `base_fonts` cleanly when
    /// switching back to a builtin theme or when no custom fonts are active.
    pub fn resolve_and_install_active_fonts(
        &mut self,
        ctx: &egui::Context,
        base_fonts: &FontDefinitions,
    ) -> usize {
        self.resolve_and_install_active_fonts_with_dir(ctx, base_fonts, None)
    }

    /// Resolve local font hints (whitelisted env vars first) AND optional SHA-256 verified
    /// `embeddedFonts` inside a contained `theme_dir`, then install into `egui::Context`
    /// without restart/recompilation (P1-21).
    pub fn resolve_and_install_active_fonts_with_dir(
        &mut self,
        ctx: &egui::Context,
        base_fonts: &FontDefinitions,
        theme_dir: Option<&Path>,
    ) -> usize {
        let loaded = self.resolve_active_fonts_with_dir(|k| std::env::var(k).ok(), theme_dir);
        let count = loaded.len();
        install_runtime_fonts(ctx, base_fonts, &loaded);
        count
    }

    /// Pure resolution helper combining whitelisted host env hints + optional contained `embeddedFonts`
    /// (testable without requiring an active GPU/egui context).
    pub fn resolve_active_fonts_with_dir<F>(
        &mut self,
        env_lookup: F,
        theme_dir: Option<&Path>,
    ) -> Vec<LoadedLocalFont>
    where
        F: Fn(&str) -> Option<String>,
    {
        let hints = self.active().typography.local_font_hints.clone();
        let embedded = self.active().typography.embedded_fonts.clone();
        let (mut loaded, mut outcomes) = resolve_local_fonts_from_hints(&hints, env_lookup);

        if let Some(dir) = theme_dir {
            let loaded_roles: HashSet<RuntimeFontRole> = loaded.iter().map(|f| f.role).collect();
            for (idx, spec) in embedded.iter().enumerate() {
                if loaded_roles.contains(&spec.role) {
                    continue;
                }
                let key = format!("theme_embedded_{:?}_{}", spec.role, idx).to_ascii_lowercase();
                match load_verified_embedded_font_from_dir(dir, spec, key) {
                    Ok(font) => {
                        loaded.push(font);
                        outcomes.push(FontResolutionOutcome {
                            role: spec.role,
                            env_var: format!("embedded:{}", spec.source),
                            loaded: true,
                            fallback_reason: None,
                        });
                    }
                    Err(err) => {
                        outcomes.push(FontResolutionOutcome {
                            role: spec.role,
                            env_var: format!("embedded:{}", spec.source),
                            loaded: false,
                            fallback_reason: Some(format!("embedded font rejected ({err:?})")),
                        });
                    }
                }
            }
        }

        self.last_font_diagnostics = outcomes;
        loaded
    }

    /// Resolve a sanitized SVG icon override for `kind`, loading and caching relative
    /// `assets/icons/*.svg` references from a contained `theme_dir` on demand (P1-21).
    pub fn resolve_icon_svg_from_dir(
        &mut self,
        kind: IconKind,
        theme_dir: Option<&Path>,
    ) -> Option<String> {
        if let Some(cached) = self.icon_registry.get_sanitized_svg(kind) {
            return Some(cached.to_string());
        }
        let dir = theme_dir?;
        let rel = self.active().icon_asset_refs.get(&kind)?.clone();
        let resolved_path = resolve_contained_theme_asset(dir, &rel)?;
        let meta = std::fs::metadata(&resolved_path).ok()?;
        if meta.len() as usize > MAX_SVG_ICON_BYTES {
            return None;
        }
        let raw_svg = std::fs::read_to_string(&resolved_path).ok()?;
        let clean = sanitize_and_validate_svg(&raw_svg).ok()?;
        self.icon_registry.insert_sanitized(kind, clean.clone());
        Some(clean)
    }

    /// Resolve `sceneSlots[slot].asset` to a contained absolute file path inside `theme_dir`
    /// for safe texture loading on Desktop (P1-21). Rejects traversal, absolute paths, and escapes.
    pub fn resolve_scene_asset_path(
        &self,
        slot: SceneSlotKind,
        theme_dir: Option<&Path>,
    ) -> Option<PathBuf> {
        let dir = theme_dir?;
        let spec = self.active().scenes.get(&slot)?;
        resolve_contained_theme_asset(dir, &spec.asset)
    }
}

/// Resolve Core's nullable wire DTO (`ThemeSnapshotRemoteDto`) into `ResolvedRuntimeTheme`.
pub fn resolve_remote_theme_snapshot(
    dto: &ThemeSnapshotRemoteDto,
) -> Result<ResolvedRuntimeTheme, ThemeRuntimeError> {
    resolve_manifest_core(
        &dto.active_theme_id,
        dto.revision,
        &dto.effective_digest(),
        &dto.manifest,
        None,
        dto.overrides.as_ref(),
    )
}

/// Resolve any valid `ThemeSnapshot` (builtin or community) into a unified `ResolvedRuntimeTheme`.
pub fn resolve_theme_snapshot(
    snapshot: &ThemeSnapshot,
) -> Result<ResolvedRuntimeTheme, ThemeRuntimeError> {
    resolve_manifest_core(
        &snapshot.active_theme_id,
        snapshot.revision,
        &snapshot.digest,
        &snapshot.manifest,
        snapshot.overrides.as_ref(),
        None,
    )
}

fn resolve_manifest_core(
    active_theme_id: &str,
    revision: u64,
    raw_digest: &str,
    manifest_val: &Value,
    local_overrides: Option<&ThemeOverrides>,
    remote_overrides: Option<&ThemeOverridesRemoteDto>,
) -> Result<ResolvedRuntimeTheme, ThemeRuntimeError> {
    let key = ThemeKey::parse(active_theme_id)?;
    let manifest = manifest_val
        .as_object()
        .ok_or(ThemeRuntimeError::InvalidManifest(
            "manifest must be a JSON object",
        ))?;

    let token_root = manifest
        .get("tokens")
        .or_else(|| manifest.get("palette"))
        .unwrap_or(&Value::Null);
    let declared_scheme = manifest
        .get("colorScheme")
        .or_else(|| manifest_val.pointer("/meta/colorScheme"));
    let is_light = if let Some(value) = declared_scheme {
        match value
            .as_str()
            .map(str::trim)
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("light") => true,
            Some("dark") => false,
            _ => {
                return Err(ThemeRuntimeError::InvalidManifest(
                    "colorScheme must be light or dark",
                ));
            }
        }
    } else {
        let fallback_bg = match &key {
            ThemeKey::Builtin(id) => id.palette().surface_0,
            ThemeKey::Custom(_) if key.as_str().eq_ignore_ascii_case("tide-r2") => {
                crate::theme::tide_r2_palette().surface_0
            }
            ThemeKey::Custom(_) => ThemeId::AbyssalBiolume.palette().surface_0,
        };
        let background =
            pick_color(token_root, &["/surface/canvas", "/surface/void"]).unwrap_or(fallback_bg);
        crate::theme::wcag_relative_luminance(background) >= 0.5
    };

    let base_theme = match &key {
        ThemeKey::Builtin(id) => *id,
        ThemeKey::Custom(_) => {
            if is_light {
                ThemeId::NeoCeladonEditorial
            } else {
                ThemeId::AbyssalBiolume
            }
        }
    };

    let mut pal = if key.as_str().eq_ignore_ascii_case("tide-r2") {
        crate::theme::tide_r2_palette()
    } else {
        base_theme.palette()
    };
    pal.is_light = is_light;

    // Resolve semantic tokens from either v1.1 `tokens` or legacy `palette`
    if let Some(c) = pick_color(token_root, &["/surface/canvas", "/surface/void"]) {
        pal.surface_0 = c;
        pal.bg_void = c;
        pal.bg_deep = c;
    }
    if let Some(c) = pick_color(token_root, &["/surface/card", "/surface/elevated"]) {
        pal.surface_1 = c;
        pal.bg_card = c;
        pal.bg_elevated = c;
        pal.surface_2 = palette::mix_color(c, pal.surface_0, 0.25, 255);
        // Build the raised surface steps from the custom card color so inherited
        // surfaces do not retain the previous builtin theme's hue.
        pal.surface_3 = palette::mix_color(c, Color32::WHITE, 0.02, 255);
        pal.surface_4 = palette::mix_color(c, Color32::WHITE, 0.04, 255);
    }
    if let Some(c) = pick_color(token_root, &["/surface/input"]) {
        pal.bg_input = c;
    }
    if let Some(c) = pick_color(token_root, &["/text/primary"]) {
        pal.text_primary = c;
    }
    if let Some(c) = pick_color(token_root, &["/text/secondary", "/text/muted"]) {
        pal.text_secondary = c;
    }
    if let Some(c) = pick_color(token_root, &["/text/muted"]) {
        pal.text_muted = c;
    }
    if let Some(c) = pick_color(token_root, &["/accent/primary"]) {
        pal.accent_primary = c;
    }
    if let Some(c) = pick_color(token_root, &["/accent/secondary"]) {
        pal.accent_secondary = c;
    }
    if let Some(c) = pick_color(token_root, &["/accent/highlight"]) {
        pal.accent_highlight = c;
    }
    if let Some(c) = pick_color(token_root, &["/accent/warm"]) {
        pal.accent_warm = c;
    }
    if let Some(c) = pick_color(token_root, &["/border/default", "/border/subtle"]) {
        pal.hairline = c;
        pal.border_glass = c;
    }
    if let Some(c) = pick_color(token_root, &["/border/glow"]) {
        pal.border_glow = c;
    }
    if let Some(c) = pick_color(token_root, &["/semantic/ok"]) {
        pal.semantic_ok = c;
    }
    if let Some(c) = pick_color(token_root, &["/semantic/warn"]) {
        pal.semantic_warn = c;
    }
    if let Some(c) = pick_color(token_root, &["/semantic/err"]) {
        pal.semantic_err = c;
    }
    if let Some(c) = pick_color(token_root, &["/semantic/info"]) {
        pal.semantic_info = c;
    }

    // Resolve surface material & geometry
    let mut surface = surface_from_palette(&pal);
    if let Some(surf_obj) = manifest.get("surface").and_then(|v| v.as_object()) {
        if let Some(st_str) = surf_obj.get("style").and_then(|v| v.as_str()) {
            surface.style = parse_surface_style(st_str);
        }
        if let Some(v) = surf_obj.get("radiusPx").and_then(|v| v.as_f64()) {
            surface.radius_px = (v as f32).clamp(0.0, 36.0);
        }
        if let Some(v) = surf_obj.get("glassBlurPx").and_then(|v| v.as_f64()) {
            surface.glass_blur_px = (v as f32).clamp(0.0, 48.0);
        }
        if let Some(v) = surf_obj.get("borderWidthPx").and_then(|v| v.as_f64()) {
            surface.border_width_px = (v as f32).clamp(0.5, 4.0);
        }
        if let Some(v) = surf_obj.get("chamferPx").and_then(|v| v.as_f64()) {
            surface.chamfer_px = (v as f32).clamp(0.0, 24.0);
        }
        if let Some(arr) = surf_obj.get("chamferCorners").and_then(|v| v.as_array()) {
            if arr.len() == 4 {
                for (i, item) in arr.iter().enumerate() {
                    if let Some(c) = item.as_f64() {
                        surface.chamfer_corners[i] = (c as f32).clamp(0.0, 24.0);
                    }
                }
            }
        }
        if let Some(v) = surf_obj.get("doubleRimInsetPx").and_then(|v| v.as_f64()) {
            surface.double_rim_inset_px = (v as f32).clamp(0.0, 12.0);
        }
        if let Some(v) = surf_obj.get("noiseAmount").and_then(|v| v.as_f64()) {
            surface.noise_amount = (v as f32).clamp(0.0, 0.2);
        }
        if let Some(v) = surf_obj.get("floatingIsland").and_then(|v| v.as_bool()) {
            surface.floating_island = v;
        }
    }

    // Apply surface parameters back into ThemePalette so legacy painters match v1.1 geometry
    pal.card_radius = surface.radius_px;
    pal.border_width = surface.border_width_px;
    pal.use_chamfer = matches!(
        surface.style,
        SurfaceStyleOverride::Chamfer | SurfaceStyleOverride::TacticalHud
    );
    pal.chamfer_px = surface.chamfer_px;
    pal.chamfer_corners = surface.chamfer_corners;
    pal.double_border_inset = surface.double_rim_inset_px;
    pal.noise_amount = surface.noise_amount;
    pal.floating_island_chrome =
        surface.floating_island || surface.style == SurfaceStyleOverride::LiquidGlass;
    if matches!(
        surface.style,
        SurfaceStyleOverride::Solid | SurfaceStyleOverride::TacticalHud
    ) {
        pal.glass_refraction = 0.0;
        if surface.style == SurfaceStyleOverride::Solid {
            pal.bg_glass = pal.surface_1;
            pal.bg_glass_strong = pal.surface_1;
        }
    }

    // Resolve manifest's own motion & typography first
    let manifest_motion = manifest
        .get("motion")
        .and_then(|m| m.get("defaultMode"))
        .and_then(|v| v.as_str())
        .map(parse_motion_mode);
    let mut motion = manifest_motion.unwrap_or(MotionMode::Full);

    let manifest_has_scale = manifest
        .get("typography")
        .and_then(|t| t.get("scale"))
        .and_then(|v| v.as_f64())
        .is_some();
    let mut typography = parse_typography(manifest.get("typography"));

    // P1-19: Only explicit user overrides replace manifest's own fontScale / motionMode.
    if let Some(rov) = remote_overrides {
        if let Some(fs) = rov.font_scale {
            if fs.is_finite() {
                typography.scale = clamp_font_scale(fs);
            }
        }
        if let Some(ref mo) = rov.motion_mode {
            if !mo.trim().is_empty() {
                motion = parse_motion_mode(mo);
            }
        }
        if let Some(ref st) = rov.surface_style {
            if !st.trim().is_empty() {
                let parsed = parse_surface_style(st);
                surface.style = parsed;
                pal.use_chamfer = matches!(
                    parsed,
                    SurfaceStyleOverride::Chamfer | SurfaceStyleOverride::TacticalHud
                );
            }
        }
        if let Some(blur) = rov.glass_blur_px {
            surface.glass_blur_px = (blur as f32).clamp(0.0, 48.0);
        }
    } else if let Some(ov) = local_overrides {
        let clean = ov.clone().sanitized();
        if !manifest_has_scale || (clean.font_scale - 1.0).abs() > 1e-4 {
            typography.scale = clamp_font_scale(clean.font_scale);
        }
        if manifest_motion.is_none() || clean.motion_mode != MotionMode::Full {
            motion = clean.motion_mode;
        }
        if let Some(st) = clean.surface_style {
            surface.style = st;
            pal.use_chamfer = matches!(
                st,
                SurfaceStyleOverride::Chamfer | SurfaceStyleOverride::TacticalHud
            );
        }
        if let Some(blur) = clean.glass_blur_px {
            surface.glass_blur_px = (blur as f32).clamp(0.0, 48.0);
        }
    }

    // Resolve iconOverrides (inline SVG XML, base64 data URI, or relative `assets/icons/...svg`)
    let mut icons = HashMap::new();
    let mut icon_asset_refs = HashMap::new();
    if let Some(icon_map) = manifest.get("iconOverrides").and_then(|v| v.as_object()) {
        for (k, v) in icon_map {
            if let (Some(kind), Some(raw_ref)) = (icon_kind_from_str(k), v.as_str()) {
                let trimmed = raw_ref.trim();
                if let Some(svg_xml) = decode_svg_reference(trimmed) {
                    icons.insert(kind, svg_xml);
                } else if is_safe_relative_theme_asset_key(trimmed)
                    && trimmed.to_ascii_lowercase().ends_with(".svg")
                {
                    icon_asset_refs.insert(kind, trimmed.to_string());
                }
            }
        }
    }

    // Resolve sceneSlots (with `stageIllustrations` alias fallback)
    let mut scenes = HashMap::new();
    let slots_val = manifest
        .get("sceneSlots")
        .or_else(|| manifest.get("stageIllustrations"));
    if let Some(slot_map) = slots_val.and_then(|v| v.as_object()) {
        for (k, v) in slot_map {
            if let (Some(slot_kind), Some(spec)) = (
                SceneSlotKind::from_key(k),
                parse_scene_slot(v, pal.surface_0),
            ) {
                scenes.insert(slot_kind, spec);
            }
        }
    }

    let display_name = manifest
        .get("name")
        .and_then(|v| v.as_str())
        .or_else(|| manifest_val.pointer("/meta/name").and_then(|v| v.as_str()))
        .unwrap_or(key.as_str())
        .to_string();

    let metadata = serde_json::from_value::<ThemeManifestV12>(manifest_val.clone()).unwrap_or_default();
    let declared_shell = metadata
        .shell_profile
        .as_deref()
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .filter(|profile| matches!(profile.as_str(), "tide-arc" | "classic" | "astral-island" | "ion-star-tide"));
    let preset_raw = metadata.ui_preset.clone().unwrap_or(Value::Null);
    let ui_preset = normalize_ui_preset(&preset_raw, declared_shell.as_deref());
    let shell_profile = declared_shell.or_else(|| ui_preset.as_ref().map(|preset| preset.shell_profile.clone()));

    ensure_runtime_border_contrast(&mut pal);
    if crate::theme::verify_palette_wcag_compliance(key.as_str(), &pal).is_err() {
        return Err(ThemeRuntimeError::InvalidManifest(
            "palette contrast below WCAG",
        ));
    }

    let digest = if raw_digest.trim().is_empty() {
        format!("rev-{}-{}", revision, key.as_str())
    } else {
        raw_digest.trim().to_string()
    };

    Ok(ResolvedRuntimeTheme {
        key,
        revision,
        digest,
        display_name,
        shell_profile,
        ui_preset,
        base_theme,
        palette: pal,
        surface,
        typography,
        motion,
        icons,
        icon_asset_refs,
        scenes,
    })
}

// ── 2. Zero-Panic Runtime Local & Embedded Font Loader (P0-01 + P1-13 + P1-21)

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FontBinaryFormat {
    TrueType,
    OpenType,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FontLoadError {
    EmptyFile,
    ExceedsSizeCap {
        actual: usize,
        max: usize,
    },
    InvalidMagicBytes,
    TruncatedHeader,
    CorruptTableDirectory,
    DuplicateTableTag([u8; 4]),
    MissingRequiredTable(&'static str),
    InvalidHeadMagic,
    InvalidUnitsPerEm(u16),
    InvalidMetricsTable,
    TtfParserRejected(String),
    AbGlyphRejected(String),
    EpaintParseRejected(String),
    Sha256Mismatch,
    UnsafeAssetPath,
    EnvVarNotWhitelisted(String),
    EnvVarRoleMismatch {
        role: RuntimeFontRole,
        env_var: String,
    },
    IoError(String),
}

#[derive(Debug, Clone)]
pub struct LoadedLocalFont {
    pub key: String,
    pub role: RuntimeFontRole,
    pub format: FontBinaryFormat,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontResolutionOutcome {
    pub role: RuntimeFontRole,
    pub env_var: String,
    pub loaded: bool,
    pub fallback_reason: Option<String>,
}

#[inline]
pub fn is_allowed_font_env_var(name: &str) -> bool {
    ALLOWED_FONT_ENV_VARS.contains(&name.trim())
}

#[inline]
pub fn is_env_var_valid_for_role(role: RuntimeFontRole, name: &str) -> bool {
    role.expected_env_var() == name.trim()
}

#[inline]
pub fn clamp_font_scale(scale: f32) -> f32 {
    if scale.is_finite() {
        scale.clamp(0.85, 1.35)
    } else {
        1.0
    }
}

fn read_be_u16(bytes: &[u8], off: usize) -> Option<u16> {
    let slice = bytes.get(off..off.checked_add(2)?)?;
    Some(u16::from_be_bytes([slice[0], slice[1]]))
}

fn read_be_u32(bytes: &[u8], off: usize) -> Option<u32> {
    let slice = bytes.get(off..off.checked_add(4)?)?;
    Some(u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

/// Strictly validate SFNT font bytes BEFORE handing them to `egui` / `epaint` (P0-01).
///
/// Three-stage zero-panic validation (ZERO `catch_unwind` — 100% safe under `[profile.release] panic = "abort"`):
/// 1. Strict SFNT table directory guard: rejects empty/oversized (`> 24 MiB`), invalid magic,
///    duplicate table tags, out-of-bounds table ranges, invalid `head` magic (`0x5F0F3CF5`),
///    out-of-range `unitsPerEm`, invalid `maxp` version (`0x00005000` / `0x00010000`),
///    `hhea`/`hmtx`/`cmap` bounds, and missing `glyf+loca` (TTF) or `CFF`/`CFF2` (OTF).
/// 2. `ttf_parser::Face::parse(bytes, 0)`: validates full OpenType/TrueType table structure,
///    `face.units_per_em() > 0`, and `face.number_of_glyphs() >= 1`.
/// 3. `ab_glyph::FontRef::try_from_slice(bytes)` (the EXACT parser used internally by `epaint 0.31.1`):
///    verifies `units_per_em` and scaled glyph advance measurement for representative Latin/CJK chars (`'A'`, `'中'`).
pub fn validate_sfnt_font_bytes(bytes: &[u8]) -> Result<FontBinaryFormat, FontLoadError> {
    if bytes.is_empty() {
        return Err(FontLoadError::EmptyFile);
    }
    if bytes.len() > MAX_LOCAL_FONT_BYTES {
        return Err(FontLoadError::ExceedsSizeCap {
            actual: bytes.len(),
            max: MAX_LOCAL_FONT_BYTES,
        });
    }
    if bytes.len() < 12 {
        return Err(if bytes.len() < 4 {
            FontLoadError::InvalidMagicBytes
        } else {
            FontLoadError::TruncatedHeader
        });
    }

    let format = match &bytes[0..4] {
        [0x00, 0x01, 0x00, 0x00] | b"true" => FontBinaryFormat::TrueType,
        b"OTTO" => FontBinaryFormat::OpenType,
        _ => return Err(FontLoadError::InvalidMagicBytes),
    };

    let num_tables = read_be_u16(bytes, 4).ok_or(FontLoadError::TruncatedHeader)? as usize;
    if num_tables == 0 || num_tables > 256 {
        return Err(FontLoadError::CorruptTableDirectory);
    }
    let dir_end = 12usize
        .checked_add(
            num_tables
                .checked_mul(16)
                .ok_or(FontLoadError::CorruptTableDirectory)?,
        )
        .ok_or(FontLoadError::CorruptTableDirectory)?;
    if dir_end > bytes.len() {
        return Err(FontLoadError::CorruptTableDirectory);
    }

    let mut tables: HashMap<[u8; 4], (usize, usize)> = HashMap::with_capacity(num_tables);
    for i in 0..num_tables {
        let rec = 12 + i * 16;
        let tag = [bytes[rec], bytes[rec + 1], bytes[rec + 2], bytes[rec + 3]];
        let offset =
            read_be_u32(bytes, rec + 8).ok_or(FontLoadError::CorruptTableDirectory)? as usize;
        let length =
            read_be_u32(bytes, rec + 12).ok_or(FontLoadError::CorruptTableDirectory)? as usize;
        let end = offset
            .checked_add(length)
            .ok_or(FontLoadError::CorruptTableDirectory)?;
        if offset < dir_end || end > bytes.len() {
            return Err(FontLoadError::CorruptTableDirectory);
        }
        // Reject duplicate SFNT table tags so later malformed records cannot shadow valid tables
        if tables.insert(tag, (offset, length)).is_some() {
            return Err(FontLoadError::DuplicateTableTag(tag));
        }
    }

    // Required SFNT core tables
    let &(head_off, head_len) = tables
        .get(b"head")
        .ok_or(FontLoadError::MissingRequiredTable("head"))?;
    if head_len < 54 {
        return Err(FontLoadError::CorruptTableDirectory);
    }
    let head_magic = read_be_u32(bytes, head_off + 12).ok_or(FontLoadError::InvalidHeadMagic)?;
    if head_magic != 0x5F0F_3CF5 {
        return Err(FontLoadError::InvalidHeadMagic);
    }
    let units_per_em =
        read_be_u16(bytes, head_off + 18).ok_or(FontLoadError::InvalidUnitsPerEm(0))?;
    if !(16..=16384).contains(&units_per_em) {
        return Err(FontLoadError::InvalidUnitsPerEm(units_per_em));
    }
    let index_to_loc_fmt =
        read_be_u16(bytes, head_off + 50).ok_or(FontLoadError::CorruptTableDirectory)?;

    let &(maxp_off, maxp_len) = tables
        .get(b"maxp")
        .ok_or(FontLoadError::MissingRequiredTable("maxp"))?;
    if maxp_len < 6 {
        return Err(FontLoadError::InvalidMetricsTable);
    }
    let maxp_version = read_be_u32(bytes, maxp_off).ok_or(FontLoadError::InvalidMetricsTable)?;
    match maxp_version {
        0x0000_5000 => {}
        0x0001_0000 => {
            if maxp_len < 32 {
                return Err(FontLoadError::InvalidMetricsTable);
            }
        }
        _ => return Err(FontLoadError::InvalidMetricsTable),
    }
    let num_glyphs =
        read_be_u16(bytes, maxp_off + 4).ok_or(FontLoadError::InvalidMetricsTable)? as usize;
    if num_glyphs == 0 {
        return Err(FontLoadError::InvalidMetricsTable);
    }

    let &(hhea_off, hhea_len) = tables
        .get(b"hhea")
        .ok_or(FontLoadError::MissingRequiredTable("hhea"))?;
    if hhea_len < 36 {
        return Err(FontLoadError::InvalidMetricsTable);
    }
    let num_h_metrics =
        read_be_u16(bytes, hhea_off + 34).ok_or(FontLoadError::InvalidMetricsTable)? as usize;
    if num_h_metrics == 0 || num_h_metrics > num_glyphs {
        return Err(FontLoadError::InvalidMetricsTable);
    }

    let &(_hmtx_off, hmtx_len) = tables
        .get(b"hmtx")
        .ok_or(FontLoadError::MissingRequiredTable("hmtx"))?;
    let min_hmtx_len = num_h_metrics * 4 + (num_glyphs - num_h_metrics) * 2;
    if hmtx_len < min_hmtx_len {
        return Err(FontLoadError::InvalidMetricsTable);
    }

    let &(cmap_off, cmap_len) = tables
        .get(b"cmap")
        .ok_or(FontLoadError::MissingRequiredTable("cmap"))?;
    if cmap_len < 4 {
        return Err(FontLoadError::CorruptTableDirectory);
    }
    let cmap_subtables =
        read_be_u16(bytes, cmap_off + 2).ok_or(FontLoadError::CorruptTableDirectory)? as usize;
    if cmap_subtables == 0 || 4 + cmap_subtables * 8 > cmap_len {
        return Err(FontLoadError::CorruptTableDirectory);
    }

    // Format-specific outline tables
    match format {
        FontBinaryFormat::TrueType => {
            if !tables.contains_key(b"glyf") {
                return Err(FontLoadError::MissingRequiredTable("glyf"));
            }
            let &(_loca_off, loca_len) = tables
                .get(b"loca")
                .ok_or(FontLoadError::MissingRequiredTable("loca"))?;
            let min_loca = match index_to_loc_fmt {
                0 => (num_glyphs + 1) * 2,
                1 => (num_glyphs + 1) * 4,
                _ => return Err(FontLoadError::CorruptTableDirectory),
            };
            if loca_len < min_loca {
                return Err(FontLoadError::CorruptTableDirectory);
            }
        }
        FontBinaryFormat::OpenType => {
            if !tables.contains_key(b"CFF ") && !tables.contains_key(b"CFF2") {
                return Err(FontLoadError::MissingRequiredTable("CFF"));
            }
        }
    }

    // Stage 2: Result-based `ttf-parser` structural validation (zero panic)
    let face = ttf_parser::Face::parse(bytes, 0)
        .map_err(|e| FontLoadError::TtfParserRejected(format!("{e:?}")))?;
    if face.units_per_em() == 0 {
        return Err(FontLoadError::InvalidUnitsPerEm(0));
    }
    if face.number_of_glyphs() == 0 {
        return Err(FontLoadError::InvalidMetricsTable);
    }

    // Stage 3: Result-based `ab_glyph::FontRef` validation (identical to `epaint 0.31.1`)
    let font_ref = FontRef::try_from_slice(bytes)
        .map_err(|e| FontLoadError::AbGlyphRejected(format!("{e:?}")))?;
    let upem = font_ref
        .units_per_em()
        .ok_or_else(|| FontLoadError::AbGlyphRejected("missing units_per_em".to_string()))?;
    if !upem.is_finite() || upem <= 0.0 {
        return Err(FontLoadError::AbGlyphRejected(
            "non-positive units_per_em".to_string(),
        ));
    }
    let scaled = font_ref.as_scaled(16.0_f32);
    for ch in ['A', '中'] {
        let gid = font_ref.glyph_id(ch);
        let adv = scaled.h_advance(gid);
        if !adv.is_finite() || adv < 0.0 {
            return Err(FontLoadError::AbGlyphRejected(format!(
                "invalid glyph advance for {ch:?}"
            )));
        }
    }

    Ok(format)
}

/// Verify whether a relative manifest asset path is strictly contained (`assets/...`,
/// no `..`, no leading `/`, no drive letters, no backslashes, depth <= 4).
pub fn is_safe_relative_theme_asset_key(rel: &str) -> bool {
    let trimmed = rel.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('/')
        || trimmed.starts_with('\\')
        || trimmed.contains('\\')
        || trimmed.contains(':')
        || trimmed.contains('\0')
    {
        return false;
    }
    let parts: Vec<&str> = trimmed.split('/').collect();
    if parts.is_empty() || parts.len() > 4 {
        return false;
    }
    if parts[0] != "assets" {
        return false;
    }
    for seg in &parts {
        if seg.is_empty() || *seg == "." || *seg == ".." {
            return false;
        }
    }
    true
}

/// Safely resolve a relative asset key (`assets/...`) inside `theme_dir`, blocking
/// path traversal and symlink escapes outside the canonicalized `theme_dir`.
pub fn resolve_contained_theme_asset(theme_dir: &Path, rel_key: &str) -> Option<PathBuf> {
    if !is_safe_relative_theme_asset_key(rel_key) {
        return None;
    }
    let canonical_root = std::fs::canonicalize(theme_dir).ok()?;
    let mut joined = canonical_root.clone();
    for comp in Path::new(rel_key.trim()).components() {
        match comp {
            Component::Normal(seg) => joined.push(seg),
            _ => return None,
        }
    }
    let canonical_file = std::fs::canonicalize(&joined).ok()?;
    if !canonical_file.starts_with(&canonical_root) || !canonical_file.is_file() {
        return None;
    }
    Some(canonical_file)
}

/// Pure-Rust zero-dependency SHA-256 hex digest (lowercase 64-char hex) for embedded font verification.
pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = Vec::with_capacity(data.len() + 72);
    msg.extend_from_slice(data);
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut out = String::with_capacity(64);
    for word in h {
        use std::fmt::Write;
        let _ = write!(&mut out, "{word:08x}");
    }
    out
}

/// Safely load an `EmbeddedFontSpec` from a contained `theme_dir`:
/// verifies path containment, file size cap, SHA-256 digest (when declared), and zero-panic SFNT parsing.
pub fn load_verified_embedded_font_from_dir(
    theme_dir: &Path,
    spec: &EmbeddedFontSpec,
    key: String,
) -> Result<LoadedLocalFont, FontLoadError> {
    let resolved = resolve_contained_theme_asset(theme_dir, &spec.source)
        .ok_or(FontLoadError::UnsafeAssetPath)?;
    let meta = std::fs::metadata(&resolved).map_err(|e| FontLoadError::IoError(e.to_string()))?;
    let len = meta.len() as usize;
    if len == 0 {
        return Err(FontLoadError::EmptyFile);
    }
    if len > MAX_LOCAL_FONT_BYTES {
        return Err(FontLoadError::ExceedsSizeCap {
            actual: len,
            max: MAX_LOCAL_FONT_BYTES,
        });
    }
    let bytes = std::fs::read(&resolved).map_err(|e| FontLoadError::IoError(e.to_string()))?;
    let expected_sha = spec.sha256.trim().to_ascii_lowercase();
    if expected_sha.len() != 64
        || !expected_sha.bytes().all(|b| b.is_ascii_hexdigit())
        || sha256_hex(&bytes) != expected_sha
    {
        return Err(FontLoadError::Sha256Mismatch);
    }
    let format = validate_sfnt_font_bytes(&bytes)?;
    Ok(LoadedLocalFont {
        key,
        role: spec.role,
        format,
        bytes,
    })
}

/// Safely read and validate a single local font file from disk without panicking.
pub fn load_verified_local_font_file(
    path: &Path,
    role: RuntimeFontRole,
    key: String,
) -> Result<LoadedLocalFont, FontLoadError> {
    let meta = std::fs::metadata(path).map_err(|e| FontLoadError::IoError(e.to_string()))?;
    let len = meta.len() as usize;
    if len == 0 {
        return Err(FontLoadError::EmptyFile);
    }
    if len > MAX_LOCAL_FONT_BYTES {
        return Err(FontLoadError::ExceedsSizeCap {
            actual: len,
            max: MAX_LOCAL_FONT_BYTES,
        });
    }
    let bytes = std::fs::read(path).map_err(|e| FontLoadError::IoError(e.to_string()))?;
    let format = validate_sfnt_font_bytes(&bytes)?;
    Ok(LoadedLocalFont {
        key,
        role,
        format,
        bytes,
    })
}

/// Resolve all whitelisted `localFontHints` via `env_lookup` with strict 1:1 role-to-env mapping.
/// Missing, mismatched, non-whitelisted, oversized, or corrupt files gracefully fall back to system fonts.
pub fn resolve_local_fonts_from_hints<F>(
    hints: &[LocalFontHintSpec],
    env_lookup: F,
) -> (Vec<LoadedLocalFont>, Vec<FontResolutionOutcome>)
where
    F: Fn(&str) -> Option<String>,
{
    let mut loaded = Vec::new();
    let mut outcomes = Vec::new();

    for (idx, hint) in hints.iter().enumerate() {
        let Some(ref env_var) = hint.env_var else {
            continue;
        };
        let env_clean = env_var.trim();
        if !is_allowed_font_env_var(env_clean) {
            outcomes.push(FontResolutionOutcome {
                role: hint.role,
                env_var: env_clean.to_string(),
                loaded: false,
                fallback_reason: Some("env var not in host whitelist; using system font".into()),
            });
            continue;
        }
        if !is_env_var_valid_for_role(hint.role, env_clean) {
            outcomes.push(FontResolutionOutcome {
                role: hint.role,
                env_var: env_clean.to_string(),
                loaded: false,
                fallback_reason: Some(format!(
                    "env var {} does not match role {:?} (expected {}); using system font",
                    env_clean,
                    hint.role,
                    hint.role.expected_env_var()
                )),
            });
            continue;
        }
        let Some(raw_path) = env_lookup(env_clean) else {
            outcomes.push(FontResolutionOutcome {
                role: hint.role,
                env_var: env_clean.to_string(),
                loaded: false,
                fallback_reason: Some("env var unset; using system fallback font".into()),
            });
            continue;
        };
        let trimmed_path = raw_path.trim();
        if trimmed_path.is_empty() {
            outcomes.push(FontResolutionOutcome {
                role: hint.role,
                env_var: env_clean.to_string(),
                loaded: false,
                fallback_reason: Some("env var empty; using system fallback font".into()),
            });
            continue;
        }
        let key = format!("theme_local_{:?}_{}", hint.role, idx).to_ascii_lowercase();
        match load_verified_local_font_file(Path::new(trimmed_path), hint.role, key) {
            Ok(font) => {
                loaded.push(font);
                outcomes.push(FontResolutionOutcome {
                    role: hint.role,
                    env_var: env_clean.to_string(),
                    loaded: true,
                    fallback_reason: None,
                });
            }
            Err(err) => {
                outcomes.push(FontResolutionOutcome {
                    role: hint.role,
                    env_var: env_clean.to_string(),
                    loaded: false,
                    fallback_reason: Some(format!("fallback to system font ({err:?})")),
                });
            }
        }
    }

    (loaded, outcomes)
}

/// Produce an updated `egui::FontDefinitions` from a reliable base CJK font set,
/// prepending ONLY verified runtime local fonts while keeping all system fallback chains intact.
/// If any font fails final validation, it is skipped and `base` remains uncorrupted.
pub fn apply_loaded_fonts_to_definitions(
    base: &FontDefinitions,
    loaded: &[LoadedLocalFont],
) -> FontDefinitions {
    let mut defs = base.clone();

    // Ensure `Display` family exists and inherits the Proportional fallback chain
    let prop_fallback = defs
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    for family_name in [crate::theme::FONT_FAMILY_BOLD, crate::theme::FONT_FAMILY_SERIF, FONT_FAMILY_DISPLAY] {
        let chain = defs.families.entry(FontFamily::Name(family_name.into())).or_default();
        if chain.is_empty() { *chain = prop_fallback.clone(); }
    }

    for face in loaded {
        if validate_sfnt_font_bytes(&face.bytes).is_err() {
            continue;
        }
        defs.font_data.insert(
            face.key.clone(),
            Arc::new(FontData::from_owned(face.bytes.clone())),
        );
        let chain = defs.families.entry(face.role.font_family()).or_default();
        if !chain.contains(&face.key) {
            chain.insert(0, face.key.clone());
        }
    }

    defs
}

/// Install verified runtime fonts onto `egui::Context` immediately without restart/recompilation.
pub fn install_runtime_fonts(
    ctx: &egui::Context,
    base: &FontDefinitions,
    loaded: &[LoadedLocalFont],
) {
    let defs = apply_loaded_fonts_to_definitions(base, loaded);
    ctx.set_fonts(defs);
    ctx.request_repaint();
}

// ── 3. Strict Static SVG Subset Validator & Reserializer (P1-11) ────────────

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SvgValidationError {
    Empty,
    TooLarge { actual: usize, max: usize },
    ForbiddenConstruct(&'static str),
    InvalidRoot,
    MultipleRoots,
    UnbalancedTag,
    DisallowedTag(String),
    DisallowedAttribute(String),
    DuplicateAttribute(String),
    InvalidAttributeValue(&'static str),
    DepthExceeded(usize),
    NodeBudgetExceeded(usize),
    PathCommandBudgetExceeded(usize),
    InvalidViewBox,
}

/// Deterministic cache key for rasterized or vectorized SVG icon overrides.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct IconCacheKey {
    pub theme_digest: String,
    pub asset_hash: u64,
    pub kind: IconKind,
    pub physical_size: u16,
    pub tint_rgba: [u8; 4],
}

#[derive(Debug, Clone)]
struct SanitizedIconEntry {
    svg: String,
    asset_hash: u64,
}

/// Digest-scoped registry storing validated static SVG overrides per `IconKind`.
/// Automatically invalidates all cached entries whenever `ThemeSnapshot.digest` changes.
#[derive(Debug, Default)]
pub struct SvgIconOverrideRegistry {
    theme_digest: String,
    entries: HashMap<IconKind, SanitizedIconEntry>,
    generation: u64,
}

impl SvgIconOverrideRegistry {
    pub fn theme_digest(&self) -> &str {
        &self.theme_digest
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Synchronize registry with the active theme's digest and icon map.
    /// If `theme_digest` changed, drops all stale entries and increments cache generation.
    pub fn sync_from_manifest(
        &mut self,
        theme_digest: &str,
        raw_overrides: &HashMap<IconKind, String>,
    ) -> usize {
        if self.theme_digest == theme_digest && !theme_digest.is_empty() {
            return self.entries.len();
        }
        self.entries.clear();
        self.theme_digest = theme_digest.to_string();
        self.generation = self.generation.wrapping_add(1);

        for (&kind, raw_svg) in raw_overrides {
            if let Ok(clean) = sanitize_and_validate_svg(raw_svg) {
                let hash = fnv1a_64(clean.as_bytes());
                self.entries.insert(
                    kind,
                    SanitizedIconEntry {
                        svg: clean,
                        asset_hash: hash,
                    },
                );
            }
        }
        self.entries.len()
    }

    /// Returns sanitized reserialized SVG markup for `kind`, or `None` to fall back to native `paint_icon()`.
    pub fn get_sanitized_svg(&self, kind: IconKind) -> Option<&str> {
        self.entries.get(&kind).map(|e| e.svg.as_str())
    }

    /// Build a versioned texture cache key for `kind`, or `None` when native fallback applies.
    pub fn cache_key(
        &self,
        kind: IconKind,
        physical_size: u16,
        tint: Color32,
    ) -> Option<IconCacheKey> {
        let entry = self.entries.get(&kind)?;
        Some(IconCacheKey {
            theme_digest: self.theme_digest.clone(),
            asset_hash: entry.asset_hash,
            kind,
            physical_size: physical_size.clamp(16, 256),
            tint_rgba: tint.to_srgba_unmultiplied(),
        })
    }

    /// Insert an already-sanitized SVG into the current digest scope (used for on-demand dir asset loading).
    pub fn insert_sanitized(&mut self, kind: IconKind, clean_svg: String) {
        let hash = fnv1a_64(clean_svg.as_bytes());
        self.entries.insert(
            kind,
            SanitizedIconEntry {
                svg: clean_svg,
                asset_hash: hash,
            },
        );
    }

    pub fn override_count(&self) -> usize {
        self.entries.len()
    }
}

#[derive(Debug)]
struct SafeSvgNode {
    tag: String,
    attrs: BTreeMap<String, String>,
    children: Vec<SafeSvgNode>,
}

const SVG_ALLOWED_TAGS: &[&str] = &[
    "svg", "g", "path", "rect", "circle", "ellipse", "line", "polyline", "polygon",
];

const SVG_ALLOWED_ATTRS: &[&str] = &[
    "viewbox",
    "width",
    "height",
    "xmlns",
    "fill",
    "stroke",
    "stroke-width",
    "stroke-linecap",
    "stroke-linejoin",
    "stroke-miterlimit",
    "stroke-dasharray",
    "stroke-dashoffset",
    "stroke-opacity",
    "fill-opacity",
    "fill-rule",
    "clip-rule",
    "opacity",
    "transform",
    "preserveaspectratio",
    "color",
    "d",
    "cx",
    "cy",
    "r",
    "rx",
    "ry",
    "x",
    "y",
    "x1",
    "y1",
    "x2",
    "y2",
    "points",
    "id",
    "role",
    "aria-label",
    "aria-hidden",
    "focusable",
];

/// Validate static safe SVG subset matching Wave 9 Section 4.4 rules and reserialize from a clean AST.
pub fn sanitize_and_validate_svg(raw: &str) -> Result<String, SvgValidationError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(SvgValidationError::Empty);
    }
    if trimmed.len() > MAX_SVG_ICON_BYTES {
        return Err(SvgValidationError::TooLarge {
            actual: trimmed.len(),
            max: MAX_SVG_ICON_BYTES,
        });
    }

    let lower = trimmed.to_ascii_lowercase();
    for &(needle, label) in &[
        ("<!doctype", "DOCTYPE"),
        ("<!entity", "ENTITY"),
        ("<![cdata[", "CDATA"),
        ("<script", "<script>"),
        ("<foreignobject", "<foreignObject>"),
        ("<image", "<image>"),
        ("<style", "<style>"),
        ("<animate", "<animate*>"),
        ("javascript:", "javascript:"),
        ("vbscript:", "vbscript:"),
        ("data:", "data:"),
        ("xlink:href", "xlink:href"),
    ] {
        if lower.contains(needle) {
            return Err(SvgValidationError::ForbiddenConstruct(label));
        }
    }

    let mut stack: Vec<SafeSvgNode> = Vec::new();
    let mut root: Option<SafeSvgNode> = None;
    let mut node_count = 0usize;
    let mut total_path_cmds = 0usize;

    let bytes = trimmed.as_bytes();
    let mut idx = 0usize;

    while idx < bytes.len() {
        // Skip whitespace outside tags
        while idx < bytes.len() && bytes[idx].is_ascii_whitespace() {
            idx += 1;
        }
        if idx >= bytes.len() {
            break;
        }
        if bytes[idx] != b'<' {
            // Static vector icons must not carry arbitrary text content
            return Err(SvgValidationError::ForbiddenConstruct("raw text node"));
        }

        // Handle XML comments <!-- ... -->
        if trimmed[idx..].starts_with("<!--") {
            let Some(end_off) = trimmed[idx + 4..].find("-->") else {
                return Err(SvgValidationError::UnbalancedTag);
            };
            idx += 4 + end_off + 3;
            continue;
        }
        // Handle XML declaration <?xml ... ?>
        if trimmed[idx..].starts_with("<?xml") {
            let Some(end_off) = trimmed[idx + 5..].find("?>") else {
                return Err(SvgValidationError::UnbalancedTag);
            };
            idx += 5 + end_off + 2;
            continue;
        }
        if trimmed[idx..].starts_with("<?") || trimmed[idx..].starts_with("<!") {
            return Err(SvgValidationError::ForbiddenConstruct(
                "processing/doctype instruction",
            ));
        }

        let Some(gt_rel) = find_tag_close(&trimmed[idx + 1..]) else {
            return Err(SvgValidationError::UnbalancedTag);
        };
        let inside = trimmed[idx + 1..idx + 1 + gt_rel].trim();
        idx += 1 + gt_rel + 1;

        if inside.is_empty() {
            return Err(SvgValidationError::UnbalancedTag);
        }

        if let Some(close_part) = inside.strip_prefix('/') {
            let close_tag = close_part.trim().to_ascii_lowercase();
            let Some(top) = stack.pop() else {
                return Err(SvgValidationError::UnbalancedTag);
            };
            if top.tag != close_tag {
                return Err(SvgValidationError::UnbalancedTag);
            }
            if let Some(parent) = stack.last_mut() {
                parent.children.push(top);
            } else {
                if root.is_some() {
                    return Err(SvgValidationError::MultipleRoots);
                }
                root = Some(top);
            }
            continue;
        }

        if root.is_some() && stack.is_empty() {
            return Err(SvgValidationError::MultipleRoots);
        }

        let (body, self_closing) = match inside.strip_suffix('/') {
            Some(stripped) => (stripped.trim(), true),
            None => (inside, false),
        };

        let name_end = body
            .find(|c: char| c.is_ascii_whitespace())
            .unwrap_or(body.len());
        let tag_name = body[..name_end].to_ascii_lowercase();
        let attr_str = body[name_end..].trim();

        if !SVG_ALLOWED_TAGS.contains(&tag_name.as_str()) {
            return Err(SvgValidationError::DisallowedTag(tag_name));
        }

        if stack.is_empty() && root.is_none() && tag_name != "svg" {
            return Err(SvgValidationError::InvalidRoot);
        }

        node_count += 1;
        if node_count > MAX_SVG_NODES {
            return Err(SvgValidationError::NodeBudgetExceeded(node_count));
        }

        let next_depth = stack.len() + 1;
        if next_depth > MAX_SVG_DEPTH {
            return Err(SvgValidationError::DepthExceeded(next_depth));
        }

        let attrs = parse_and_validate_svg_attrs(&tag_name, attr_str, &mut total_path_cmds)?;
        let node = SafeSvgNode {
            tag: tag_name,
            attrs,
            children: Vec::new(),
        };

        if self_closing {
            if let Some(parent) = stack.last_mut() {
                parent.children.push(node);
            } else {
                if root.is_some() {
                    return Err(SvgValidationError::MultipleRoots);
                }
                root = Some(node);
            }
        } else {
            stack.push(node);
        }
    }

    if !stack.is_empty() {
        return Err(SvgValidationError::UnbalancedTag);
    }
    let Some(mut root_node) = root else {
        return Err(SvgValidationError::InvalidRoot);
    };
    if root_node.tag != "svg" {
        return Err(SvgValidationError::InvalidRoot);
    }

    // Ensure canonical xmlns and valid viewBox (1..=4096)
    root_node
        .attrs
        .entry("xmlns".to_string())
        .or_insert_with(|| "http://www.w3.org/2000/svg".to_string());
    if let Some(vb) = root_node.attrs.get("viewBox") {
        validate_viewbox(vb)?;
    } else {
        // Allow explicit width & height within 1..=4096 to synthesize viewBox, otherwise reject
        let w = root_node
            .attrs
            .get("width")
            .and_then(|s| parse_svg_positive_dim(s));
        let h = root_node
            .attrs
            .get("height")
            .and_then(|s| parse_svg_positive_dim(s));
        match (w, h) {
            (Some(wv), Some(hv)) => {
                root_node
                    .attrs
                    .insert("viewBox".to_string(), format!("0 0 {wv} {hv}"));
            }
            _ => return Err(SvgValidationError::InvalidViewBox),
        }
    }

    let mut out = String::new();
    serialize_svg_node(&root_node, &mut out);
    Ok(out)
}

fn find_tag_close(s: &str) -> Option<usize> {
    let mut quote: Option<u8> = None;
    for (i, b) in s.bytes().enumerate() {
        match quote {
            Some(q) if b == q => quote = None,
            None if b == b'"' || b == b'\'' => quote = Some(b),
            None if b == b'>' => return Some(i),
            _ => {}
        }
    }
    None
}

fn canonical_svg_attr_name(lower: &str) -> String {
    match lower {
        "viewbox" => "viewBox".to_string(),
        "preserveaspectratio" => "preserveAspectRatio".to_string(),
        _ => lower.to_string(),
    }
}

fn parse_and_validate_svg_attrs(
    tag: &str,
    raw: &str,
    total_path_cmds: &mut usize,
) -> Result<BTreeMap<String, String>, SvgValidationError> {
    let mut map = BTreeMap::new();
    let mut seen = HashSet::new();
    let bytes = raw.as_bytes();
    let mut i = 0usize;

    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let name_start = i;
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'=' {
            i += 1;
        }
        let attr_raw = &raw[name_start..i];
        let attr_lower = attr_raw.to_ascii_lowercase();
        if attr_lower.is_empty() {
            return Err(SvgValidationError::DisallowedAttribute(String::new()));
        }
        if attr_lower.starts_with("on") || attr_lower == "href" || attr_lower == "xlink:href" {
            return Err(SvgValidationError::DisallowedAttribute(attr_lower));
        }
        if !SVG_ALLOWED_ATTRS.contains(&attr_lower.as_str()) {
            return Err(SvgValidationError::DisallowedAttribute(attr_lower));
        }
        if !seen.insert(attr_lower.clone()) {
            return Err(SvgValidationError::DuplicateAttribute(attr_lower));
        }

        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            return Err(SvgValidationError::InvalidAttributeValue("missing ="));
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || (bytes[i] != b'"' && bytes[i] != b'\'') {
            return Err(SvgValidationError::InvalidAttributeValue("unquoted value"));
        }
        let quote = bytes[i];
        i += 1;
        let val_start = i;
        while i < bytes.len() && bytes[i] != quote {
            i += 1;
        }
        if i >= bytes.len() {
            return Err(SvgValidationError::InvalidAttributeValue("unclosed quote"));
        }
        let val = raw[val_start..i].trim();
        i += 1;

        let val_lower = val.to_ascii_lowercase();
        if val_lower.contains("url(")
            || val_lower.contains("javascript:")
            || val_lower.contains("expression(")
            || val_lower.contains("http://") && attr_lower != "xmlns"
            || val_lower.contains("https://")
        {
            return Err(SvgValidationError::InvalidAttributeValue(
                "unsafe attribute value",
            ));
        }

        if attr_lower == "xmlns" && val != "http://www.w3.org/2000/svg" {
            return Err(SvgValidationError::InvalidAttributeValue(
                "unsupported xmlns",
            ));
        }
        if attr_lower == "viewbox" {
            validate_viewbox(val)?;
        }
        if attr_lower == "transform" && !is_safe_svg_transform(val) {
            return Err(SvgValidationError::InvalidAttributeValue(
                "unsafe transform",
            ));
        }
        if attr_lower == "d" && tag == "path" {
            let cmds = count_svg_path_commands(val);
            *total_path_cmds += cmds;
            if *total_path_cmds > MAX_SVG_PATH_COMMANDS {
                return Err(SvgValidationError::PathCommandBudgetExceeded(
                    *total_path_cmds,
                ));
            }
        }

        map.insert(canonical_svg_attr_name(&attr_lower), val.to_string());
    }

    Ok(map)
}

fn validate_viewbox(val: &str) -> Result<(), SvgValidationError> {
    let parts: Vec<f32> = val
        .split(|c: char| c.is_ascii_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .map(|s| s.parse::<f32>())
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| SvgValidationError::InvalidViewBox)?;
    if parts.len() != 4 || parts.iter().any(|n| !n.is_finite()) {
        return Err(SvgValidationError::InvalidViewBox);
    }
    let w = parts[2];
    let h = parts[3];
    if !(1.0..=4096.0).contains(&w) || !(1.0..=4096.0).contains(&h) {
        return Err(SvgValidationError::InvalidViewBox);
    }
    Ok(())
}

/// P1-11: Strict decimal-only SVG dimension parser matching Core `^\d+(?:\.\d+)?(?:px)?$`.
/// Accepts `24`, `24px`, `24.5`, `24.5px` within `1..=4096`; rejects uppercase `24PX` and scientific `2.4e1`.
fn parse_svg_positive_dim(val: &str) -> Option<f32> {
    let trimmed = val.trim();
    let num_part = trimmed.strip_suffix("px").unwrap_or(trimmed);
    if num_part.is_empty() {
        return None;
    }
    let mut dot_count = 0usize;
    let bytes = num_part.as_bytes();
    if !bytes[0].is_ascii_digit() || !bytes[bytes.len() - 1].is_ascii_digit() {
        return None;
    }
    for &b in bytes {
        if b == b'.' {
            dot_count += 1;
            if dot_count > 1 {
                return None;
            }
        } else if !b.is_ascii_digit() {
            return None;
        }
    }
    let n: f32 = num_part.parse().ok()?;
    if n.is_finite() && (1.0..=4096.0).contains(&n) {
        Some(n)
    } else {
        None
    }
}

fn count_svg_path_commands(d: &str) -> usize {
    d.bytes()
        .filter(|b| {
            matches!(
                b,
                b'M' | b'm'
                    | b'L'
                    | b'l'
                    | b'H'
                    | b'h'
                    | b'V'
                    | b'v'
                    | b'C'
                    | b'c'
                    | b'S'
                    | b's'
                    | b'Q'
                    | b'q'
                    | b'T'
                    | b't'
                    | b'A'
                    | b'a'
                    | b'Z'
                    | b'z'
            )
        })
        .count()
}

fn is_safe_svg_transform(val: &str) -> bool {
    let mut rest = val.trim();
    if rest.is_empty() {
        return true;
    }
    while !rest.is_empty() {
        let Some(open) = rest.find('(') else {
            return false;
        };
        let fname = rest[..open].trim();
        if !matches!(
            fname,
            "translate" | "scale" | "rotate" | "matrix" | "skewX" | "skewY"
        ) {
            return false;
        }
        let after_open = &rest[open + 1..];
        let Some(close) = after_open.find(')') else {
            return false;
        };
        let args = &after_open[..close];
        if !args.bytes().all(|b| {
            b.is_ascii_digit()
                || matches!(b, b'.' | b'-' | b'+' | b',' | b' ' | b'\t' | b'e' | b'E')
        }) {
            return false;
        }
        rest = after_open[close + 1..]
            .trim_start_matches(|c: char| c.is_ascii_whitespace() || c == ',');
    }
    true
}

fn escape_xml_attr(val: &str) -> String {
    let mut out = String::with_capacity(val.len());
    for ch in val.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
    out
}

fn serialize_svg_node(node: &SafeSvgNode, out: &mut String) {
    out.push('<');
    out.push_str(&node.tag);
    for (k, v) in &node.attrs {
        out.push(' ');
        out.push_str(k);
        out.push_str("=\"");
        out.push_str(&escape_xml_attr(v));
        out.push('"');
    }
    if node.children.is_empty() {
        out.push_str("/>");
    } else {
        out.push('>');
        for ch in &node.children {
            serialize_svg_node(ch, out);
        }
        out.push_str("</");
        out.push_str(&node.tag);
        out.push('>');
    }
}

/// Decode either raw `<svg ...>` XML or a `data:image/svg+xml;base64,...` Data URI into UTF-8 SVG text.
pub fn decode_svg_reference(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.starts_with('<') {
        return Some(trimmed.to_string());
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("data:image/svg+xml") {
        if let Some(idx) = trimmed.find(";base64,") {
            let b64 = &trimmed[idx + ";base64,".len()..];
            use base64::Engine as _;
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(b64.trim())
                .ok()?;
            return String::from_utf8(bytes).ok();
        }
    }
    None
}

// ── 4. Cross-End Parity Portrait Negative-Space Scene Framing (P1-20) ───────

/// Output of `compute_scene_slot_rect`: exact draw bounds, texture UV window,
/// solid negative-space canvas fill, effective fit mode, and head-safety flag.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SceneFramingResult {
    pub draw_rect: Rect,
    pub uv_rect: Rect,
    pub fill_color: Color32,
    pub resolved_fit: SceneFitMode,
    pub head_protected: bool,
    pub has_negative_space: bool,
}

/// Backwards-compatible 6-arg entry point (defaults `anchor` to `{ x: 0.5, y: 0.5 }`).
pub fn compute_scene_slot_rect(
    viewport: Rect,
    image_size: [u32; 2],
    focal_point: NormalizedPoint,
    fit: SceneFitMode,
    protected_rect: Option<NormalizedRect>,
    negative_space_fill: Color32,
) -> SceneFramingResult {
    compute_scene_slot_rect_with_anchor(
        viewport,
        image_size,
        focal_point,
        NormalizedPoint { x: 0.5, y: 0.5 },
        fit,
        protected_rect,
        negative_space_fill,
    )
}

/// Direct helper consuming a parsed `SceneSlotSpec` (uses `spec.anchor` + `spec.focal_point`).
pub fn compute_scene_slot_rect_for_spec(
    viewport: Rect,
    image_size: [u32; 2],
    spec: &SceneSlotSpec,
) -> SceneFramingResult {
    compute_scene_slot_rect_with_anchor(
        viewport,
        image_size,
        spec.focal_point,
        spec.anchor,
        spec.fit,
        Some(spec.protected_rect),
        spec.negative_space_fill,
    )
}

/// Pure framing math matching Wave 9 Section 4.5 & Web `computeNegativeSpaceFraming` identically.
/// Uses `anchor.x / anchor.y` for `contain` positioning so 1920x1080 with 2:3 portrait and
/// `anchor.x = 0.72` produces `draw_rect.left() == 1022.4` on both Web and Native.
pub fn compute_scene_slot_rect_with_anchor(
    viewport: Rect,
    image_size: [u32; 2],
    focal_point: NormalizedPoint,
    anchor: NormalizedPoint,
    fit: SceneFitMode,
    protected_rect: Option<NormalizedRect>,
    negative_space_fill: Color32,
) -> SceneFramingResult {
    let vw = viewport.width().max(1.0);
    let vh = viewport.height().max(1.0);
    let iw = image_size[0].max(1) as f32;
    let ih = image_size[1].max(1) as f32;

    let fx = clamp01(focal_point.x, 0.5);
    let fy = clamp01(focal_point.y, 0.22);
    let ax = clamp01(anchor.x, 0.5);
    let ay = clamp01(anchor.y, 0.5);

    let prot = protected_rect
        .unwrap_or_else(NormalizedRect::default_portrait_head)
        .clamped();
    let prot_right = (prot.x + prot.width).min(1.0);
    let prot_bottom = (prot.y + prot.height).min(1.0);

    let contain_scale = (vw / iw).min(vh / ih);
    let cover_scale = (vw / iw).max(vh / ih);

    let build_contain = || -> SceneFramingResult {
        let draw_w = (iw * contain_scale).min(vw);
        let draw_h = (ih * contain_scale).min(vh);
        let raw_x = viewport.left() + vw * ax - draw_w * 0.5;
        let raw_y = viewport.top() + vh * ay - draw_h * 0.5;
        let x0 = raw_x.clamp(
            viewport.left(),
            (viewport.right() - draw_w).max(viewport.left()),
        );
        let y0 = raw_y.clamp(
            viewport.top(),
            (viewport.bottom() - draw_h).max(viewport.top()),
        );
        let draw_rect = Rect::from_min_size(pos2(x0, y0), vec2(draw_w, draw_h));
        SceneFramingResult {
            draw_rect,
            uv_rect: Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            fill_color: negative_space_fill,
            resolved_fit: SceneFitMode::Contain,
            head_protected: true,
            has_negative_space: draw_w < vw - 0.5 || draw_h < vh - 0.5,
        }
    };

    if fit == SceneFitMode::Contain {
        return build_contain();
    }

    let vis_u = (vw / (iw * cover_scale)).min(1.0);
    let vis_v = (vh / (ih * cover_scale)).min(1.0);

    let mut u0 = (fx - vis_u * 0.5).clamp(0.0, (1.0 - vis_u).max(0.0));
    let mut v0 = (fy - vis_v * 0.5).clamp(0.0, (1.0 - vis_v).max(0.0));

    let eps = 1e-6_f32;
    let can_fit_protected =
        (prot_right - prot.x) <= vis_u + eps && (prot_bottom - prot.y) <= vis_v + eps;
    let portrait_on_widescreen_severe_crop = ih > iw && vw > vh && vis_v < 0.72;

    if fit == SceneFitMode::SafeCover {
        if !can_fit_protected || portrait_on_widescreen_severe_crop {
            return build_contain();
        }
        if u0 > prot.x {
            u0 = prot.x;
        }
        if u0 + vis_u < prot_right {
            u0 = (prot_right - vis_u).max(0.0);
        }
        if v0 > prot.y {
            v0 = prot.y;
        }
        if v0 + vis_v < prot_bottom {
            v0 = (prot_bottom - vis_v).max(0.0);
        }
        let head_visible = u0 <= prot.x + 1e-5
            && u0 + vis_u >= prot_right - 1e-5
            && v0 <= prot.y + 1e-5
            && v0 + vis_v >= prot_bottom - 1e-5;
        if !head_visible {
            return build_contain();
        }
        return SceneFramingResult {
            draw_rect: viewport,
            uv_rect: Rect::from_min_max(pos2(u0, v0), pos2(u0 + vis_u, v0 + vis_v)),
            fill_color: negative_space_fill,
            resolved_fit: SceneFitMode::SafeCover,
            head_protected: true,
            has_negative_space: false,
        };
    }

    let head_visible = u0 <= prot.x + 1e-5
        && u0 + vis_u >= prot_right - 1e-5
        && v0 <= prot.y + 1e-5
        && v0 + vis_v >= prot_bottom - 1e-5;

    SceneFramingResult {
        draw_rect: viewport,
        uv_rect: Rect::from_min_max(pos2(u0, v0), pos2(u0 + vis_u, v0 + vis_v)),
        fill_color: negative_space_fill,
        resolved_fit: SceneFitMode::Cover,
        head_protected: head_visible,
        has_negative_space: false,
    }
}

// ── Internal Parsing Helpers ────────────────────────────────────────────────

fn clamp01(v: f32, fallback: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        fallback
    }
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn surface_from_palette(pal: &ThemePalette) -> RuntimeSurface {
    let style = if pal.id == ThemeId::EndfieldIndustrial {
        SurfaceStyleOverride::TacticalHud
    } else if pal.use_chamfer {
        SurfaceStyleOverride::Chamfer
    } else if pal.floating_island_chrome {
        SurfaceStyleOverride::LiquidGlass
    } else if pal.double_border_inset > 0.5 {
        SurfaceStyleOverride::DoubleRim
    } else if pal.is_light && pal.border_width < 0.8 {
        SurfaceStyleOverride::Paper
    } else {
        SurfaceStyleOverride::Glass
    };
    RuntimeSurface {
        style,
        radius_px: pal.card_radius.clamp(0.0, 36.0),
        glass_blur_px: if pal.is_light { 6.0 } else { 18.0 },
        border_width_px: pal.border_width.clamp(0.5, 4.0),
        chamfer_px: pal.chamfer_px.clamp(0.0, 24.0),
        chamfer_corners: pal.chamfer_corners,
        double_rim_inset_px: pal.double_border_inset.clamp(0.0, 12.0),
        noise_amount: pal.noise_amount.clamp(0.0, 0.2),
        floating_island: pal.floating_island_chrome,
    }
}

fn parse_surface_style(raw: &str) -> SurfaceStyleOverride {
    match raw.trim().to_ascii_lowercase().as_str() {
        "liquid-glass" | "liquidglass" => SurfaceStyleOverride::LiquidGlass,
        "paper" => SurfaceStyleOverride::Paper,
        "chamfer" => SurfaceStyleOverride::Chamfer,
        "bookmark" => SurfaceStyleOverride::Bookmark,
        "double-rim" | "doublerim" => SurfaceStyleOverride::DoubleRim,
        "solid" => SurfaceStyleOverride::Solid,
        "tactical-hud" | "tactical_hud" | "tacticalhud" => SurfaceStyleOverride::TacticalHud,
        _ => SurfaceStyleOverride::Glass,
    }
}

fn parse_motion_mode(raw: &str) -> MotionMode {
    match raw.trim().to_ascii_lowercase().as_str() {
        "reduced" => MotionMode::Reduced,
        "off" | "zen" => MotionMode::Off,
        _ => MotionMode::Full,
    }
}

/// Unified color parser supporting `#RGB`, `#RGBA`, `#RRGGBB`, `#RRGGBBAA`, `rgb(...)`, and `rgba(...)`.
#[cfg(test)]
#[test]
    fn color_parser_rejects_non_ascii_hex_without_panicking() { assert!(parse_color_str("#é00000").is_none()); }
pub fn parse_color_str(raw: &str) -> Option<Color32> {
    let s = raw.trim();
    if let Some(hex) = s.strip_prefix('#') {
        if !hex.is_ascii() { return None; }
        return match hex.len() {
            6 => {
                let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
                let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
                let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
                Some(Color32::from_rgb(r, g, b))
            }
            8 => {
                let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
                let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
                let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
                let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
                Some(Color32::from_rgba_unmultiplied(r, g, b, a))
            }
            3 => {
                let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
                let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
                let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
                Some(Color32::from_rgb(r, g, b))
            }
            4 => {
                let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
                let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
                let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
                let a = u8::from_str_radix(&hex[3..4], 16).ok()? * 17;
                Some(Color32::from_rgba_unmultiplied(r, g, b, a))
            }
            _ => None,
        };
    }

    let lower = s.to_ascii_lowercase();
    let inner = lower
        .strip_prefix("rgba(")
        .or_else(|| lower.strip_prefix("rgb("))
        .and_then(|rest| rest.strip_suffix(')'))?;
    let parts: Vec<&str> = inner
        .split(|c: char| c == ',' || c == '/' || c.is_ascii_whitespace())
        .filter(|p| !p.is_empty())
        .collect();
    if parts.len() != 3 && parts.len() != 4 {
        return None;
    }
    let r: f32 = parts[0].parse().ok()?;
    let g: f32 = parts[1].parse().ok()?;
    let b: f32 = parts[2].parse().ok()?;
    let a: f32 = if parts.len() == 4 {
        parts[3].parse().ok()?
    } else {
        1.0
    };
    if ![r, g, b, a].iter().all(|v| v.is_finite())
        || !(0.0..=255.0).contains(&r)
        || !(0.0..=255.0).contains(&g)
        || !(0.0..=255.0).contains(&b)
        || !(0.0..=1.0).contains(&a)
    {
        return None;
    }
    Some(Color32::from_rgba_unmultiplied(
        r.round() as u8,
        g.round() as u8,
        b.round() as u8,
        (a * 255.0).round() as u8,
    ))
}

fn pick_color(root: &Value, pointers: &[&str]) -> Option<Color32> {
    for ptr in pointers {
        if let Some(c) = root
            .pointer(ptr)
            .and_then(|v| v.as_str())
            .and_then(parse_color_str)
        {
            return Some(c);
        }
    }
    None
}

fn parse_typography(val: Option<&Value>) -> RuntimeTypography {
    let mut out = RuntimeTypography::default();
    let Some(obj) = val.and_then(|v| v.as_object()) else {
        return out;
    };
    out.display_font = obj
        .get("displayFont")
        .or_else(|| obj.get("display"))
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    out.body_font = obj
        .get("bodyFont")
        .or_else(|| obj.get("sans"))
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    out.mono_font = obj
        .get("monoFont")
        .or_else(|| obj.get("mono"))
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    if let Some(scale) = obj.get("scale").and_then(|v| v.as_f64()) {
        out.scale = clamp_font_scale(scale as f32);
    }
    if let Some(hints) = obj.get("localFontHints").and_then(|v| v.as_array()) {
        for item in hints {
            let Some(hobj) = item.as_object() else {
                continue;
            };
            let Some(role) = hobj
                .get("role")
                .and_then(|v| v.as_str())
                .and_then(RuntimeFontRole::from_str_role)
            else {
                continue;
            };
            let env_var = hobj
                .get("envVar")
                .and_then(|v| v.as_str())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            let fallback_stack = hobj
                .get("fallbackStack")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(|s| s.to_string()))
                        .collect()
                })
                .unwrap_or_default();
            let license_notice = hobj
                .get("licenseNotice")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let commercial_allowed = hobj
                .get("commercialAllowed")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            out.local_font_hints.push(LocalFontHintSpec {
                role,
                env_var,
                fallback_stack,
                license_notice,
                commercial_allowed,
            });
        }
    }
    if let Some(embedded) = obj.get("embeddedFonts").and_then(|v| v.as_array()) {
        for item in embedded {
            let Some(eobj) = item.as_object() else {
                continue;
            };
            let Some(role) = eobj
                .get("role")
                .and_then(|v| v.as_str())
                .and_then(RuntimeFontRole::from_str_role)
            else {
                continue;
            };
            let Some(source) = eobj
                .get("source")
                .and_then(|v| v.as_str())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            let id = eobj
                .get("id")
                .and_then(|v| v.as_str())
                .unwrap_or("embedded-font")
                .trim()
                .to_string();
            let format = eobj
                .get("format")
                .and_then(|v| v.as_str())
                .unwrap_or("ttf")
                .trim()
                .to_ascii_lowercase();
            let sha256 = eobj
                .get("sha256")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let license = eobj
                .get("license")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let license_file = eobj
                .get("licenseFile")
                .and_then(|v| v.as_str())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            let license_notice = eobj
                .get("licenseNotice")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let commercial_allowed = eobj
                .get("commercialAllowed")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let redistribution_allowed = eobj
                .get("redistributionAllowed")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            out.embedded_fonts.push(EmbeddedFontSpec {
                id,
                role,
                source,
                format,
                sha256,
                license,
                license_file,
                license_notice,
                commercial_allowed,
                redistribution_allowed,
            });
        }
    }
    out
}

fn parse_normalized_point(val: Option<&Value>, default_pt: NormalizedPoint) -> NormalizedPoint {
    let Some(v) = val else {
        return default_pt;
    };
    if let Some(obj) = v.as_object() {
        let x = obj
            .get("x")
            .and_then(|n| n.as_f64())
            .map(|n| clamp01(n as f32, default_pt.x))
            .unwrap_or(default_pt.x);
        let y = obj
            .get("y")
            .and_then(|n| n.as_f64())
            .map(|n| clamp01(n as f32, default_pt.y))
            .unwrap_or(default_pt.y);
        return NormalizedPoint { x, y };
    }
    if let Some(arr) = v.as_array() {
        if arr.len() >= 2 {
            let x = arr[0]
                .as_f64()
                .map(|n| clamp01(n as f32, default_pt.x))
                .unwrap_or(default_pt.x);
            let y = arr[1]
                .as_f64()
                .map(|n| clamp01(n as f32, default_pt.y))
                .unwrap_or(default_pt.y);
            return NormalizedPoint { x, y };
        }
    }
    default_pt
}

fn parse_scene_slot(val: &Value, fallback_fill: Color32) -> Option<SceneSlotSpec> {
    let obj = val.as_object()?;
    let asset = obj
        .get("asset")
        .or_else(|| obj.get("image"))
        .and_then(|v| v.as_str())?
        .trim()
        .to_string();
    if asset.is_empty() {
        return None;
    }
    let fit = obj
        .get("fit")
        .and_then(|v| v.as_str())
        .map(SceneFitMode::from_str_mode)
        .unwrap_or(SceneFitMode::SafeCover);
    let focal_point = parse_normalized_point(obj.get("focalPoint"), NormalizedPoint::default());
    let anchor = parse_normalized_point(obj.get("anchor"), NormalizedPoint { x: 0.5, y: 0.5 });

    let prot_val = obj
        .get("protectedRect")
        .or_else(|| obj.get("protectedRegion"));
    let protected_rect = if let Some(pr) = prot_val.and_then(|v| v.as_object()) {
        NormalizedRect {
            x: pr.get("x").and_then(|v| v.as_f64()).unwrap_or(0.22) as f32,
            y: pr.get("y").and_then(|v| v.as_f64()).unwrap_or(0.02) as f32,
            width: pr
                .get("width")
                .or_else(|| pr.get("w"))
                .and_then(|v| v.as_f64())
                .unwrap_or(0.56) as f32,
            height: pr
                .get("height")
                .or_else(|| pr.get("h"))
                .and_then(|v| v.as_f64())
                .unwrap_or(0.44) as f32,
        }
        .clamped()
    } else {
        NormalizedRect::default_portrait_head()
    };

    let negative_space_fill = val
        .pointer("/fill/color")
        .or_else(|| obj.get("negativeSpaceFill"))
        .and_then(|v| v.as_str())
        .and_then(parse_color_str)
        .unwrap_or(fallback_fill);
    let opacity = obj
        .get("opacity")
        .and_then(|v| v.as_f64())
        .map(|o| (o as f32).clamp(0.0, 1.0))
        .unwrap_or(0.9);

    Some(SceneSlotSpec {
        asset,
        fit,
        focal_point,
        protected_rect,
        anchor,
        negative_space_fill,
        opacity,
    })
}

pub fn icon_kind_from_str(name: &str) -> Option<IconKind> {
    match name.trim() {
        "BrandOrb" => Some(IconKind::BrandOrb),
        "Galaxy" => Some(IconKind::Galaxy),
        "Butterfly" => Some(IconKind::Butterfly),
        "VitalPulse" => Some(IconKind::VitalPulse),
        "SearchEcho" => Some(IconKind::SearchEcho),
        "InkLedger" => Some(IconKind::InkLedger),
        "PluginCube" => Some(IconKind::PluginCube),
        "DualCoreShield" => Some(IconKind::DualCoreShield),
        "FederationMesh" => Some(IconKind::FederationMesh),
        "RefreshSync" => Some(IconKind::RefreshSync),
        "Sparkles" => Some(IconKind::Sparkles),
        "Check" => Some(IconKind::Check),
        "Warn" => Some(IconKind::Warn),
        "Error" => Some(IconKind::Error),
        "Play" => Some(IconKind::Play),
        "Close" => Some(IconKind::Close),
        "ChevronRight" => Some(IconKind::ChevronRight),
        "Lock" => Some(IconKind::Lock),
        "Layers" => Some(IconKind::Layers),
        "Whale" => Some(IconKind::Whale),
        "ArkShield" => Some(IconKind::ArkShield),
        "EyeDejaVu" => Some(IconKind::EyeDejaVu),
        "CommitteeGroup" => Some(IconKind::CommitteeGroup),
        "MoonGlass" => Some(IconKind::MoonGlass),
        "CeladonLeaf" => Some(IconKind::CeladonLeaf),
        "VoiceWave" => Some(IconKind::VoiceWave),
        "FloatingPet" => Some(IconKind::FloatingPet),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn builtin_valid_ttf_bytes() -> Vec<u8> {
        let defs = FontDefinitions::default();
        defs.font_data
            .values()
            .find_map(|fd| {
                let bytes = fd.font.as_ref();
                if bytes.len() >= 12
                    && (&bytes[0..4] == [0x00, 0x01, 0x00, 0x00] || &bytes[0..4] == b"OTTO")
                {
                    Some(bytes.to_vec())
                } else {
                    None
                }
            })
            .expect("egui default fonts must include at least one valid TTF/OTF")
    }

    #[test]
    fn v12_ui_preset_normalizes_shell_layout_and_refactored_detection() {
        let preset = normalize_ui_preset(
            &json!({
                "id": "ASTRAL-ISLAND",
                "layout": {
                    "home_arc": true,
                    "floatingTopBar": true,
                    "sidebar_style": "island",
                    "welcome_layout": "island"
                }
            }),
            None,
        )
        .expect("known UI preset with a valid layout should normalize");
        assert_eq!(preset.id, "astral-island");
        assert_eq!(preset.shell_profile, "tide-arc");
        assert_eq!(preset.layout["homeArc"], true);
        assert_eq!(preset.layout["sidebarStyle"], "island");
        assert_eq!(preset.layout["welcomeLayout"], "island");
        assert!(theme_has_refactored_ui("tide-letter-r2", None));
        assert!(theme_has_refactored_ui("community-theme", Some("tide-arc")));
        assert!(theme_has_refactored_ui("community-theme", Some("astral-island")));
        assert!(!theme_has_refactored_ui("community-theme", Some("classic")));
        assert!(normalize_ui_preset(
            &json!({ "id": "custom-ui", "layout": { "sidebarStyle": "unknown" } }),
            Some("tide-arc")
        )
        .is_none());

        let snapshot = ThemeSnapshot {
            revision: 1,
            digest: "ui-preset-test".to_string(),
            active_theme_id: "community-ui-preset".to_string(),
            manifest: json!({
                "colorScheme": "dark",
                "tokens": {},
                "uiPreset": {
                    "id": "tide-arc",
                    "layout": { "homeArc": true, "floatingTopBar": true, "sidebarStyle": "coastal", "welcomeLayout": "arc" }
                }
            }),
            overrides: None,
        };
        let resolved = resolve_theme_snapshot(&snapshot).expect("v1.2 UI preset resolves");
        assert_eq!(resolved.shell_profile.as_deref(), Some("tide-arc"));
        assert_eq!(resolved.ui_preset.as_ref().map(|value| value.id.as_str()), Some("tide-arc"));
        assert_eq!(resolved.ui_preset.unwrap().layout["floatingTopBar"], true);
    }

    #[test]
    fn tide_r2_custom_theme_uses_desktop_palette_and_wcag_contract() {
        let snapshot = ThemeSnapshot {
            revision: 1,
            digest: "tide-r2-test".to_string(),
            active_theme_id: "tide-r2".to_string(),
            manifest: json!({ "colorScheme": "light", "tokens": {}, "surface": {} }),
            overrides: None,
        };
        let resolved = resolve_theme_snapshot(&snapshot).expect("Tide R2 snapshot resolves");
        assert_eq!(resolved.key, ThemeKey::Custom("tide-r2".to_string()));
        assert_eq!(
            resolved.palette.accent_primary,
            crate::theme::tide_r2_palette().accent_primary
        );
        assert_eq!(resolved.palette.double_border_inset, 0.0);
        assert!(crate::theme::verify_palette_wcag_compliance("tide-r2", &resolved.palette).is_ok());
    }

    #[test]
    fn p1_02_rejects_low_contrast_custom_manifest_palette() {
        let snapshot = ThemeSnapshot {
            revision: 1,
            digest: "low-contrast".to_string(),
            active_theme_id: "community-low-contrast".to_string(),
            manifest: json!({
                "colorScheme": "light",
                "tokens": {
                    "surface": { "canvas": "#FFFFFF", "card": "#FFFFFF" },
                    "text": { "primary": "#FFFFFF", "secondary": "#FFFFFF", "muted": "#FFFFFF" }
                }
            }),
            overrides: None,
        };
        assert!(matches!(
            resolve_theme_snapshot(&snapshot),
            Err(ThemeRuntimeError::InvalidManifest(
                "palette contrast below WCAG"
            ))
        ));
    }

    #[test]
    fn p1_02_infers_light_semantics_from_bright_canvas_without_color_scheme() {
        let snapshot = ThemeSnapshot {
            revision: 1,
            digest: "inferred-light".to_string(),
            active_theme_id: "community-inferred-light".to_string(),
            manifest: json!({
                "tokens": {
                    "surface": { "canvas": "#FFFFFF", "card": "#FFFFFF" },
                    "text": { "primary": "#0B1012", "secondary": "#344054" }
                }
            }),
            overrides: None,
        };
        let resolved = resolve_theme_snapshot(&snapshot).expect("bright canvas resolves as light");
        assert!(resolved.palette.is_light);
    }

    #[test]
    fn p0_01_six_byte_fake_fonts_must_fail_and_real_font_succeeds_safely() {
        // Former 6-byte fake samples MUST be rejected before reaching epaint!
        let fake_six_ttf = [0x00, 0x01, 0x00, 0x00, 0x00, 0x0C];
        let fake_six_otf = *b"OTTO\x00\x0C";
        let bad_magic = *b"NOTF\x00\x00\x00\x00\x00\x00\x00\x00";

        assert!(validate_sfnt_font_bytes(&fake_six_ttf).is_err());
        assert!(validate_sfnt_font_bytes(&fake_six_otf).is_err());
        assert_eq!(
            validate_sfnt_font_bytes(&bad_magic),
            Err(FontLoadError::InvalidMagicBytes)
        );
        assert_eq!(validate_sfnt_font_bytes(&[]), Err(FontLoadError::EmptyFile));

        // Oversized buffer rejected
        let oversized = vec![0x00_u8; MAX_LOCAL_FONT_BYTES + 1];
        assert!(matches!(
            validate_sfnt_font_bytes(&oversized),
            Err(FontLoadError::ExceedsSizeCap { .. })
        ));

        // Real valid TTF from egui default font pack passes both SFNT parser and epaint probe
        let real_bytes = builtin_valid_ttf_bytes();
        assert!(validate_sfnt_font_bytes(&real_bytes).is_ok());

        // Corrupting `head` magic (0x5F0F3CF5) or truncating a real font must be rejected without panic
        let truncated = &real_bytes[..real_bytes.len() / 2];
        assert!(validate_sfnt_font_bytes(truncated).is_err());

        // Write real valid font & corrupt font to temp files and test end-to-end hint resolution
        let tmp_dir = std::env::temp_dir().join("as_w9_font_p0_01_test");
        let _ = std::fs::create_dir_all(&tmp_dir);
        let good_path = tmp_dir.join("valid_display.ttf");
        let bad_path = tmp_dir.join("corrupt_body.ttf");
        std::fs::write(&good_path, &real_bytes).expect("write valid ttf");
        std::fs::write(&bad_path, &fake_six_ttf).expect("write corrupt 6-byte ttf");

        let hints = vec![
            LocalFontHintSpec {
                role: RuntimeFontRole::Display,
                env_var: Some("AGENT_SOUL_DISPLAY_FONT".to_string()),
                fallback_stack: vec!["Serif".to_string()],
                license_notice: "Local only".to_string(),
                commercial_allowed: false,
            },
            LocalFontHintSpec {
                role: RuntimeFontRole::Body,
                env_var: Some("AGENT_SOUL_BODY_FONT".to_string()),
                fallback_stack: vec!["system-ui".to_string()],
                license_notice: "Corrupt font fallback test".to_string(),
                commercial_allowed: false,
            },
            // P1-13: Role-env mismatch (Mono trying to read DISPLAY env var) must be rejected
            LocalFontHintSpec {
                role: RuntimeFontRole::Mono,
                env_var: Some("AGENT_SOUL_DISPLAY_FONT".to_string()),
                fallback_stack: vec!["monospace".to_string()],
                license_notice: "Role mismatch test".to_string(),
                commercial_allowed: false,
            },
        ];

        let good_str = good_path.to_string_lossy().to_string();
        let bad_str = bad_path.to_string_lossy().to_string();
        let (loaded, outcomes) = resolve_local_fonts_from_hints(&hints, |var| match var {
            "AGENT_SOUL_DISPLAY_FONT" => Some(good_str.clone()),
            "AGENT_SOUL_BODY_FONT" => Some(bad_str.clone()),
            _ => None,
        });

        let _ = std::fs::remove_file(&good_path);
        let _ = std::fs::remove_file(&bad_path);

        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].role, RuntimeFontRole::Display);
        assert!(outcomes[0].loaded);
        assert!(!outcomes[1].loaded, "corrupt 6-byte font must fall back");
        assert!(!outcomes[2].loaded, "role/env mismatch must be rejected");

        let defs = apply_loaded_fonts_to_definitions(&FontDefinitions::default(), &loaded);
        let display_chain = defs
            .families
            .get(&FontFamily::Name(FONT_FAMILY_DISPLAY.into()))
            .expect("Display family registered");
        assert_eq!(display_chain.first(), Some(&loaded[0].key));
        for family in [
            FontFamily::Name(crate::theme::FONT_FAMILY_BOLD.into()),
            FontFamily::Name(crate::theme::FONT_FAMILY_SERIF.into()),
            FontFamily::Name(FONT_FAMILY_DISPLAY.into()),
        ] {
            assert!(defs.families.get(&family).is_some_and(|chain| !chain.is_empty()));
        }
    }

    #[test]
    fn p1_16_and_p1_19_remote_snapshot_with_null_overrides_preserves_manifest_scale_and_motion() {
        // Real Core `/api/themes` snapshot shape with explicit `null` override fields
        let raw_json = json!({
            "schema": "agentsoul.theme-snapshot/v1",
            "revision": 12,
            "digest": "snap-digest-abc",
            "manifestDigest": "manifest-digest-xyz",
            "assetDigest": "asset-digest-999",
            "activeThemeId": "community-tide-atelier",
            "manifest": {
                "schema": "agentsoul.theme/v1.1",
                "id": "community-tide-atelier",
                "name": "Tide Atelier",
                "colorScheme": "dark",
                "tokens": {
                    "surface": { "canvas": "#0B1628", "card": "rgba(19, 35, 62, 0.92)" },
                    "text": { "primary": "#F0F6FF", "secondary": "#B2C5E8" },
                    "accent": { "primary": "#5CC8FF", "secondary": "#9B87FF" },
                    "border": { "default": "#4B6994" }
                },
                "surface": { "style": "solid", "radiusPx": 10 },
                "motion": { "defaultMode": "reduced" },
                "typography": {
                    "displayFont": "local-display",
                    "scale": 1.15,
                    "embeddedFonts": [
                        {
                            "id": "open-display",
                            "role": "display",
                            "source": "assets/fonts/open-display.ttf",
                            "format": "ttf",
                            "sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                            "license": "OFL-1.1",
                            "licenseFile": "assets/licenses/open-display.txt",
                            "commercialAllowed": true,
                            "redistributionAllowed": true
                        }
                    ]
                }
            },
            "overrides": {
                "paletteThemeId": null,
                "backdropMode": null,
                "backdropOpacity": null,
                "surfaceStyle": null,
                "glassBlurPx": null,
                "motionMode": null,
                "fontScale": null
            }
        });

        let dto: ThemeSnapshotRemoteDto =
            serde_json::from_value(raw_json).expect("nullable remote DTO deserializes");
        let mut rt = DynamicThemeRuntime::default();
        let resolved = rt
            .apply_remote_snapshot(&dto)
            .expect("remote snapshot resolves");

        assert_eq!(
            resolved.key,
            ThemeKey::Custom("community-tide-atelier".to_string())
        );
        assert_eq!(resolved.revision, 12);
        assert_eq!(resolved.digest, "snap-digest-abc:asset-digest-999");
        assert!((resolved.typography.scale - 1.15).abs() < 1e-4);
        assert_eq!(resolved.motion, MotionMode::Reduced);
        assert_eq!(resolved.surface.style, SurfaceStyleOverride::Solid);
        assert_eq!(resolved.typography.embedded_fonts.len(), 1);
        assert_eq!(resolved.typography.embedded_fonts[0].license, "OFL-1.1");
        assert_eq!(
            RuntimeTypography::font_family_for_role(RuntimeFontRole::Display),
            FontFamily::Name(FONT_FAMILY_DISPLAY.into())
        );

        // Legacy ThemeSnapshot with default ThemeOverrides must ALSO preserve manifest scale/motion
        let legacy_snap = ThemeSnapshot {
            revision: 13,
            digest: "legacy-13".to_string(),
            active_theme_id: "community-tide-atelier".to_string(),
            manifest: dto.manifest.clone(),
            overrides: Some(ThemeOverrides::default()),
        };
        let res_legacy = rt
            .apply_snapshot(&legacy_snap)
            .expect("legacy snapshot resolves");
        assert!((res_legacy.typography.scale - 1.15).abs() < 1e-4);
        assert_eq!(res_legacy.motion, MotionMode::Reduced);
    }

    #[test]
    fn p1_11_svg_strict_validator_enforces_whitelist_bounds_and_reserializes() {
        let safe =
            r#"<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="8" fill="currentColor"/></svg>"#;
        let out = sanitize_and_validate_svg(safe).expect("valid static svg passes");
        assert!(out.contains("xmlns=\"http://www.w3.org/2000/svg\""));
        assert!(out.contains("viewBox=\"0 0 24 24\""));

        // Reject XSS / disallowed attributes / duplicate attrs / unbalanced / invalid viewBox / multiple roots
        assert!(sanitize_and_validate_svg(
            r#"<svg viewBox="0 0 24 24"><script>alert(1)</script></svg>"#
        )
        .is_err());
        assert!(sanitize_and_validate_svg(
            r#"<svg viewBox="0 0 24 24" onclick="evil()"><circle cx="1" cy="1" r="1"/></svg>"#
        )
        .is_err());
        assert!(sanitize_and_validate_svg(
            r#"<svg viewBox="0 0 24 24" data-x="1"><circle cx="1" cy="1" r="1"/></svg>"#
        )
        .is_err());
        assert!(sanitize_and_validate_svg(
            r#"<svg viewBox="0 0 24 24" fill="red" fill="blue"></svg>"#
        )
        .is_err());
        assert!(sanitize_and_validate_svg(
            r#"<svg viewBox="0 0 0 24"><circle cx="1" cy="1" r="1"/></svg>"#
        )
        .is_err());
        assert!(sanitize_and_validate_svg(
            r#"<svg viewBox="0 0 24 24"><g><circle cx="1" cy="1" r="1"/></svg>"#
        )
        .is_err());
        assert!(sanitize_and_validate_svg(
            r#"<svg viewBox="0 0 24 24"/><svg viewBox="0 0 24 24"/>"#
        )
        .is_err());
    }

    #[test]
    fn p1_20_shared_vector_widescreen_anchor_072_matches_web_1022_4_and_clamps_protected_rect() {
        // Shared cross-end parity vector: 1920x1080 viewport, 2:3 vertical portrait (1000x1500),
        // focalPoint = (0.5, 0.24), anchor = (0.72, 0.5) => drawW = 720, left = 1920*0.72 - 360 = 1022.4
        let viewport = Rect::from_min_size(pos2(0.0, 0.0), vec2(1920.0, 1080.0));
        let neg_fill = parse_color_str("#123B65").expect("hex parsed");
        let res = compute_scene_slot_rect_with_anchor(
            viewport,
            [1000, 1500],
            NormalizedPoint { x: 0.5, y: 0.24 },
            NormalizedPoint { x: 0.72, y: 0.5 },
            SceneFitMode::SafeCover,
            Some(NormalizedRect::default_portrait_head()),
            neg_fill,
        );

        assert!(res.head_protected);
        assert_eq!(res.resolved_fit, SceneFitMode::Contain);
        assert_eq!(res.fill_color, neg_fill);
        assert!(res.has_negative_space);
        assert!((res.draw_rect.width() - 720.0).abs() < 1e-3);
        assert!((res.draw_rect.height() - 1080.0).abs() < 1e-3);
        assert!(
            (res.draw_rect.left() - 1022.4).abs() < 1e-2,
            "expected left=1022.4, got {}",
            res.draw_rect.left()
        );

        // Legacy scene slot parsing: `image`, array `focalPoint: [0.5, 0.24]`, `negativeSpaceFill`, `preview` slot
        let legacy_slot = json!({
            "image": "assets/scenes/home.webp",
            "fit": "safe-cover",
            "focalPoint": [0.5, 0.24],
            "anchor": [0.72, 0.5],
            "negativeSpaceFill": "#123"
        });
        assert_eq!(
            SceneSlotKind::from_key("preview"),
            Some(SceneSlotKind::ThemePreview)
        );
        let parsed = parse_scene_slot(&legacy_slot, Color32::BLACK).expect("legacy slot parsed");
        assert!((parsed.anchor.x - 0.72).abs() < 1e-4);
        assert_eq!(
            parsed.negative_space_fill,
            Color32::from_rgb(0x11, 0x22, 0x33)
        );

        // NormalizedRect clamping near x=0.99 must never exceed 1.0
        let edge_rect = NormalizedRect {
            x: 0.99,
            y: 0.98,
            width: 0.20,
            height: 0.25,
        }
        .clamped();
        assert!(edge_rect.x + edge_rect.width <= 1.0 + 1e-6);
        assert!(edge_rect.y + edge_rect.height <= 1.0 + 1e-6);
    }

    #[test]
    fn p0_01_r2_duplicate_table_tag_and_corrupt_maxp_version_rejected_without_panic() {
        let real_bytes = builtin_valid_ttf_bytes();
        let num_tables = read_be_u16(&real_bytes, 4).expect("numTables") as usize;
        assert!(num_tables >= 2);

        // 1. Corrupt `maxp` table version to invalid 0x00020000 -> must return Err with ZERO panic
        let mut corrupt_maxp = real_bytes.clone();
        let mut found_maxp = false;
        for i in 0..num_tables {
            let rec = 12 + i * 16;
            if &corrupt_maxp[rec..rec + 4] == b"maxp" {
                let off = read_be_u32(&corrupt_maxp, rec + 8).expect("maxp off") as usize;
                corrupt_maxp[off..off + 4].copy_from_slice(&0x0002_0000_u32.to_be_bytes());
                found_maxp = true;
                break;
            }
        }
        assert!(found_maxp, "builtin ttf must have maxp table");
        assert!(
            validate_sfnt_font_bytes(&corrupt_maxp).is_err(),
            "corrupt maxp version must fail cleanly without panic"
        );

        // 2. Inject duplicate table tag (copy table 0's tag onto table 1) -> DuplicateTableTag error
        let mut dup_tag = real_bytes.clone();
        let tag0 = [dup_tag[12], dup_tag[13], dup_tag[14], dup_tag[15]];
        dup_tag[28..32].copy_from_slice(&tag0);
        assert_eq!(
            validate_sfnt_font_bytes(&dup_tag),
            Err(FontLoadError::DuplicateTableTag(tag0))
        );
    }

    #[test]
    fn p1_11_r2_core_aligned_svg_whitelist_and_width_height_viewbox_derivation() {
        let aligned = r#"<svg width="24" height="24" preserveAspectRatio="xMidYMid meet" role="img" aria-label="galaxy" focusable="false" id="ico-g" color="currentColor"><path d="M2 12 L22 12" stroke="currentColor" stroke-miterlimit="4"/></svg>"#;
        let clean = sanitize_and_validate_svg(aligned).expect("core-aligned icon attrs pass");
        assert!(clean.contains("viewBox=\"0 0 24 24\""));
        assert!(clean.contains("preserveAspectRatio=\"xMidYMid meet\""));
        assert!(clean.contains("stroke-miterlimit=\"4\""));
        assert!(clean.contains("aria-label=\"galaxy\""));
        assert!(clean.contains("focusable=\"false\""));

        // Missing BOTH viewBox and width/height must fail
        assert_eq!(
            sanitize_and_validate_svg(r#"<svg><circle cx="12" cy="12" r="8"/></svg>"#),
            Err(SvgValidationError::InvalidViewBox)
        );

        // P1-11 strict decimal + lowercase `px` parity with Core/Web:
        // Accept `24`, `24px`, `24.5`, `24.5px`; reject uppercase `24PX` and scientific `2.4e1`
        assert!(sanitize_and_validate_svg(
            r#"<svg width="24px" height="24.5px"><circle cx="12" cy="12" r="8"/></svg>"#
        )
        .is_ok());
        assert_eq!(
            sanitize_and_validate_svg(
                r#"<svg width="24PX" height="24px"><circle cx="12" cy="12" r="8"/></svg>"#
            ),
            Err(SvgValidationError::InvalidViewBox)
        );
        assert_eq!(
            sanitize_and_validate_svg(
                r#"<svg width="2.4e1" height="24"><circle cx="12" cy="12" r="8"/></svg>"#
            ),
            Err(SvgValidationError::InvalidViewBox)
        );
    }

    #[test]
    fn p1_21_r2_contained_dir_loads_embedded_fonts_icons_and_scene_assets_safely() {
        let real_bytes = builtin_valid_ttf_bytes();
        let real_sha = sha256_hex(&real_bytes);
        assert_eq!(real_sha.len(), 64);

        let tmp_dir = std::env::temp_dir().join("as_w9_r2_p1_21_dir_test");
        let _ = std::fs::remove_dir_all(&tmp_dir);
        std::fs::create_dir_all(tmp_dir.join("assets/fonts")).expect("create fonts dir");
        std::fs::create_dir_all(tmp_dir.join("assets/icons")).expect("create icons dir");
        std::fs::create_dir_all(tmp_dir.join("assets/scenes")).expect("create scenes dir");

        std::fs::write(tmp_dir.join("assets/fonts/display.ttf"), &real_bytes)
            .expect("write embedded font");
        std::fs::write(
            tmp_dir.join("assets/icons/galaxy.svg"),
            r#"<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="9" fill="currentColor"/></svg>"#,
        )
        .expect("write icon svg");
        std::fs::write(tmp_dir.join("assets/scenes/home.webp"), b"RIFF0000WEBP")
            .expect("write scene stub");

        let manifest = json!({
            "schema": "agentsoul.theme/v1.1",
            "id": "community-dir-assets",
            "name": "Dir Assets Test",
            "colorScheme": "dark",
            "tokens": {
                "surface": { "canvas": "#0A1220", "card": "#132238" },
                "text": { "primary": "#F2F7FF" },
                "border": { "default": "#4B6994" }
            },
            "typography": {
                "embeddedFonts": [
                    {
                        "id": "open-display",
                        "role": "display",
                        "source": "assets/fonts/display.ttf",
                        "format": "ttf",
                        "sha256": real_sha,
                        "license": "OFL-1.1",
                        "commercialAllowed": true,
                        "redistributionAllowed": true
                    },
                    {
                        "id": "bad-sha-body",
                        "role": "body",
                        "source": "assets/fonts/display.ttf",
                        "format": "ttf",
                        "sha256": "0000000000000000000000000000000000000000000000000000000000000000",
                        "license": "OFL-1.1",
                        "commercialAllowed": true,
                        "redistributionAllowed": true
                    }
                ]
            },
            "iconOverrides": {
                "Galaxy": "assets/icons/galaxy.svg",
                "BrandOrb": "../escape.svg"
            },
            "sceneSlots": {
                "home": {
                    "asset": "assets/scenes/home.webp",
                    "fit": "safe-cover",
                    "focalPoint": { "x": 0.5, "y": 0.22 },
                    "anchor": { "x": 0.72, "y": 0.5 },
                    "fill": { "mode": "solid", "color": "#0A1220" }
                },
                "profile": {
                    "asset": "../../outside.webp",
                    "fit": "contain"
                }
            }
        });

        let snap = ThemeSnapshot {
            revision: 1,
            digest: "dir-test-1".to_string(),
            active_theme_id: "community-dir-assets".to_string(),
            manifest,
            overrides: None,
        };

        let mut rt = DynamicThemeRuntime::default();
        rt.apply_snapshot(&snap).expect("apply snapshot");

        // Embedded font: matching SHA-256 loads; mismatched SHA-256 rejected cleanly
        let loaded = rt.resolve_active_fonts_with_dir(|_| None, Some(&tmp_dir));
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].role, RuntimeFontRole::Display);
        assert_eq!(rt.last_font_diagnostics().len(), 2);
        assert!(rt.last_font_diagnostics()[0].loaded);
        assert!(!rt.last_font_diagnostics()[1].loaded);

        // Relative SVG icon loaded & sanitized; traversal rejected
        let svg = rt
            .resolve_icon_svg_from_dir(IconKind::Galaxy, Some(&tmp_dir))
            .expect("galaxy svg loaded from theme_dir");
        assert!(svg.contains("viewBox=\"0 0 24 24\""));
        assert!(rt
            .resolve_icon_svg_from_dir(IconKind::BrandOrb, Some(&tmp_dir))
            .is_none());

        // Scene slot path resolved safely; traversal rejected
        let scene_path = rt
            .resolve_scene_asset_path(SceneSlotKind::Home, Some(&tmp_dir))
            .expect("home scene resolved");
        assert!(scene_path.ends_with(Path::new("assets/scenes/home.webp")));
        assert!(rt
            .resolve_scene_asset_path(SceneSlotKind::Profile, Some(&tmp_dir))
            .is_none());

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }
}
