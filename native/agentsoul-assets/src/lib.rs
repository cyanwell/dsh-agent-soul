//! `agentsoul-assets`: pure-Rust, zero-WebView design token engine,
//! OKLCH 3-variable theme generator, APCA ($L^c$) contrast validator with
//! automatic $L$ nudging, DesktopCanvas-3.7.0 10-slot/5-slot manifest contract,
//! and font license / `fvar` variable-font guard.

pub mod apca;
pub mod font_guard;
pub mod manifest;
pub mod oklch;
pub mod svg_guard;
pub mod theme;

pub use apca::{
    apca_contrast, apca_luminance, nudge_oklch_for_apca, validate_theme_apca, ApcaAuditEntry,
    ApcaAuditReport, ApcaRole, ApcaThreshold, NudgeOutcome, APCA_BODY_MIN_LC,
    APCA_LARGE_CONTROL_MIN_LC, APCA_MUTED_MIN_LC,
};
pub use font_guard::{
    check_font_bytes, check_font_filename, check_local_font_hint, sha256_hex_upper,
    FontGuardError, FontGuardErrorCode, FontInspection, AA_BUFAN_XINGJUE_SHA256,
};
pub use manifest::{
    default_manifest, AssetManifest, DecorRole, DecorSlots, EventSoundRole, ManifestError,
    ModuleCardSpec, ThemeManifestEntry, DESKTOP_CANVAS_DECOR_ROLES,
    DESKTOP_CANVAS_PALETTE_SLOTS,
};
pub use oklch::{Oklab, Oklch, Rgba8};
pub use svg_guard::{validate_svg_safe, SvgGuardError};
pub use theme::{
    generate_theme, generate_theme_for_archetype, ChamferCorners, ColorMode, DesktopCanvasPalette,
    GeneratedTheme, GeometryTokens, MotionTokens, SurfaceStyleOverride, SurfaceTier, SurfaceTokens,
    ThemeArchetype, ThemeError, ThemeSeed, TypographyTokens, NOISE_AMOUNT_MAX,
};

/// Embedded declarative JSON Schema (`tokens.schema.json`).
pub const TOKENS_SCHEMA_JSON: &str = include_str!("../tokens.schema.json");

/// Parse the embedded `tokens.schema.json` document into a `serde_json::Value`.
pub fn tokens_schema_value() -> Result<serde_json::Value, serde_json::Error> {
    serde_json::from_str(TOKENS_SCHEMA_JSON)
}
