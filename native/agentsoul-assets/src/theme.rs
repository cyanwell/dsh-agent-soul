//! OKLCH 3-variable (`base / accent / contrast`) theme generator,
//! 4 `ThemeArchetype` families, DesktopCanvas-3.7.0 10-slot semantic palette,
//! LG-002 single-layer glass contract, 3-font chord, and monotonic 4-beat motion.

use crate::apca::{
    nudge_oklch_for_apca, ApcaAuditEntry, ApcaAuditReport, ApcaRole, ApcaThreshold,
};
use crate::font_guard::AA_BUFAN_XINGJUE_SHA256;
use crate::manifest::DecorSlots;
use crate::oklch::{Oklch, Rgba8};
use serde::{Deserialize, Serialize};
use std::fmt;

/// The four canonical AgentSoul design-system archetypes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ThemeArchetype {
    /// Frameless open composition, right-exposed artwork, single-layer liquid glass.
    IonFrameless,
    /// High-contrast tactical telemetry (P3R / Endfield / Obsidian Prism).
    CharacterTactical,
    /// Deep-sea / astrolabe atmospheric glass with restrained rounding.
    AtmosphericGlass,
    /// Warm paper editorial reading column, zero blur, ink rules.
    EditorialPaper,
}

impl ThemeArchetype {
    pub const ALL: [ThemeArchetype; 4] = [
        ThemeArchetype::IonFrameless,
        ThemeArchetype::CharacterTactical,
        ThemeArchetype::AtmosphericGlass,
        ThemeArchetype::EditorialPaper,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            ThemeArchetype::IonFrameless => "IonFrameless",
            ThemeArchetype::CharacterTactical => "CharacterTactical",
            ThemeArchetype::AtmosphericGlass => "AtmosphericGlass",
            ThemeArchetype::EditorialPaper => "EditorialPaper",
        }
    }

    pub const fn display_name(self) -> &'static str {
        match self {
            ThemeArchetype::IonFrameless => "ION Frameless",
            ThemeArchetype::CharacterTactical => "Character Tactical",
            ThemeArchetype::AtmosphericGlass => "Atmospheric Glass",
            ThemeArchetype::EditorialPaper => "Editorial Paper",
        }
    }

    pub const fn default_use_chamfer(self) -> bool {
        matches!(
            self,
            ThemeArchetype::IonFrameless | ThemeArchetype::CharacterTactical
        )
    }

    pub const fn default_outer_blur_px(self) -> f32 {
        match self {
            ThemeArchetype::IonFrameless => 20.0,
            ThemeArchetype::CharacterTactical => 12.0,
            ThemeArchetype::AtmosphericGlass => 24.0,
            ThemeArchetype::EditorialPaper => 0.0,
        }
    }

    pub const fn default_refraction(self) -> f32 {
        match self {
            ThemeArchetype::IonFrameless => 0.05,
            ThemeArchetype::CharacterTactical => 0.02,
            ThemeArchetype::AtmosphericGlass => 0.06,
            ThemeArchetype::EditorialPaper => 0.0,
        }
    }

    pub const fn default_seed(self, mode: ColorMode) -> ThemeSeed {
        match (self, mode) {
            (ThemeArchetype::IonFrameless, ColorMode::Dark) => ThemeSeed {
                base: Oklch {
                    l: 0.16,
                    c: 0.045,
                    h: 258.0,
                },
                accent: Oklch {
                    l: 0.88,
                    c: 0.145,
                    h: 194.0,
                },
                contrast: 0.72,
            },
            (ThemeArchetype::IonFrameless, ColorMode::Light) => ThemeSeed {
                base: Oklch {
                    l: 0.965,
                    c: 0.015,
                    h: 252.0,
                },
                accent: Oklch {
                    l: 0.44,
                    c: 0.175,
                    h: 262.0,
                },
                contrast: 0.78,
            },
            (ThemeArchetype::CharacterTactical, ColorMode::Dark) => ThemeSeed {
                base: Oklch {
                    l: 0.15,
                    c: 0.055,
                    h: 266.0,
                },
                accent: Oklch {
                    l: 0.82,
                    c: 0.165,
                    h: 210.0,
                },
                contrast: 0.90,
            },
            (ThemeArchetype::CharacterTactical, ColorMode::Light) => ThemeSeed {
                base: Oklch {
                    l: 0.95,
                    c: 0.018,
                    h: 255.0,
                },
                accent: Oklch {
                    l: 0.42,
                    c: 0.19,
                    h: 18.0,
                },
                contrast: 0.92,
            },
            (ThemeArchetype::AtmosphericGlass, ColorMode::Dark) => ThemeSeed {
                base: Oklch {
                    l: 0.18,
                    c: 0.05,
                    h: 222.0,
                },
                accent: Oklch {
                    l: 0.83,
                    c: 0.13,
                    h: 175.0,
                },
                contrast: 0.68,
            },
            (ThemeArchetype::AtmosphericGlass, ColorMode::Light) => ThemeSeed {
                base: Oklch {
                    l: 0.96,
                    c: 0.02,
                    h: 220.0,
                },
                accent: Oklch {
                    l: 0.43,
                    c: 0.13,
                    h: 205.0,
                },
                contrast: 0.70,
            },
            (ThemeArchetype::EditorialPaper, ColorMode::Dark) => ThemeSeed {
                base: Oklch {
                    l: 0.21,
                    c: 0.028,
                    h: 182.0,
                },
                accent: Oklch {
                    l: 0.84,
                    c: 0.115,
                    h: 82.0,
                },
                contrast: 0.75,
            },
            (ThemeArchetype::EditorialPaper, ColorMode::Light) => ThemeSeed {
                base: Oklch {
                    l: 0.975,
                    c: 0.018,
                    h: 88.0,
                },
                accent: Oklch {
                    l: 0.42,
                    c: 0.105,
                    h: 175.0,
                },
                contrast: 0.82,
            },
        }
    }
}

/// Polarity mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ColorMode {
    Dark,
    Light,
}

/// Linear-style 3-variable theme seed (`base / accent / contrast`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ThemeSeed {
    pub base: Oklch,
    pub accent: Oklch,
    /// Global contrast tension in `[0.0, 1.0]`.
    pub contrast: f64,
}

/// DesktopCanvas-3.7.0 10-slot semantic palette contract.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesktopCanvasPalette {
    pub paper: String,
    pub text: String,
    pub muted: String,
    pub accent: String,
    pub on_accent: String,
    pub soft: String,
    pub line: String,
    pub warm: String,
    pub mark: String,
    pub overlay: String,
}

impl DesktopCanvasPalette {
    pub fn paper_rgba(&self) -> Option<Rgba8> {
        Rgba8::from_hex(&self.paper)
    }
    pub fn text_rgba(&self) -> Option<Rgba8> {
        Rgba8::from_hex(&self.text)
    }
    pub fn muted_rgba(&self) -> Option<Rgba8> {
        Rgba8::from_hex(&self.muted)
    }
    pub fn accent_rgba(&self) -> Option<Rgba8> {
        Rgba8::from_hex(&self.accent)
    }
    pub fn on_accent_rgba(&self) -> Option<Rgba8> {
        Rgba8::from_hex(&self.on_accent)
    }
    pub fn soft_rgba(&self) -> Option<Rgba8> {
        Rgba8::from_hex(&self.soft)
    }
    pub fn line_rgba(&self) -> Option<Rgba8> {
        Rgba8::from_hex(&self.line)
    }
    pub fn warm_rgba(&self) -> Option<Rgba8> {
        Rgba8::from_hex(&self.warm)
    }
    pub fn mark_rgba(&self) -> Option<Rgba8> {
        Rgba8::from_hex(&self.mark)
    }
    pub fn overlay_rgba(&self) -> Option<Rgba8> {
        Rgba8::from_hex(&self.overlay)
    }
}

/// LG-002 glass surface tier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SurfaceTier {
    /// Outer shell — allowed single-layer L1 backdrop blur.
    OuterShell,
    /// Floating top island / composer chrome — allowed L1 backdrop blur.
    FloatingChrome,
    /// Focal permission modal overlay — allowed L1 backdrop blur.
    ModalOverlay,
    /// Embedded cards & panels — MUST have `blur_mix = 0.0` & high-alpha backing.
    EmbeddedRelief,
}

impl SurfaceTier {
    pub const fn allows_blur(self) -> bool {
        !matches!(self, SurfaceTier::EmbeddedRelief)
    }

    pub const fn blur_mix(self) -> f32 {
        match self {
            SurfaceTier::EmbeddedRelief => 0.0,
            _ => 1.0,
        }
    }
}

/// Anti-banding screen-space grain hard cap (~2/255, absorbed from JOUSKA 4.6.1).
pub const NOISE_AMOUNT_MAX: f32 = 0.0078;

/// Optional surface style override matching `contracts/theme-tokens-ssot.json` & JOUSKA 4.6.1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SurfaceStyleOverride {
    Glass,
    LiquidGlass,
    Paper,
    Chamfer,
    Bookmark,
    DoubleRim,
    Solid,
    TacticalHud,
}

/// Per-corner chamfer sizes (`tl, tr, br, bl`) in px.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ChamferCorners {
    pub tl: f32,
    pub tr: f32,
    pub br: f32,
    pub bl: f32,
}

impl ChamferCorners {
    pub const fn uniform(px: f32) -> Self {
        Self {
            tl: px,
            tr: px,
            br: px,
            bl: px,
        }
    }
}

/// Surface & LG-002 glass parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SurfaceTokens {
    /// Five surface elevation hex values (`surface_0`..=`surface_4`).
    pub tiers: [String; 5],
    pub outer_shell_blur_px: f32,
    /// Clamped to `<= 0.06` to avoid ST-LG-1 face-warping ripples.
    pub refraction: f32,
    /// Rec.709 Vibrancy boost: `1.16x` light / `1.42x` dark (1.0 for paper).
    pub saturate: f32,
    /// Anti-banding micro-grain clamped to `<= 0.0078`.
    pub noise_amount: f32,
    /// Inset distance for double-rim inner bevel in px.
    pub double_rim_inset_px: f32,
    /// Floating island top chrome flag.
    pub floating_island: bool,
    /// Optional explicit surface style override (`doubleRim`, `tacticalHud`, etc.).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style_override: Option<SurfaceStyleOverride>,
    /// `>= 196` dark, `>= 228` light.
    pub embedded_relief_alpha_min: u8,
    /// Enforced `0.0` per LG-002.
    pub embedded_blur_mix: f32,
}

/// Strict 4px grid & mutually exclusive shape grammar (`use_chamfer`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RadiiTokens {
    pub none: f32,
    pub xs: f32,
    pub sm: f32,
    pub md: f32,
    pub lg: f32,
    pub xl: f32,
    pub capsule: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GeometryTokens {
    pub grid_unit_px: u8,
    pub use_chamfer: bool,
    pub chamfer_size_px: f32,
    pub chamfer_corners: ChamferCorners,
    pub radii_px: RadiiTokens,
}

/// 3-font physical chord with 12px hard readability floor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypographyTokens {
    pub ui_font_family: String,
    pub body_font_family: String,
    pub mono_font_family: String,
    pub ui_size_px: f32,
    pub body_size_px: f32,
    pub buffer_size_px: f32,
    pub min_readable_size_px: f32,
    pub body_line_height: f32,
    pub reading_measure_ch: u16,
}

impl Default for TypographyTokens {
    fn default() -> Self {
        Self {
            ui_font_family: "Segoe UI".to_string(),
            body_font_family: "Segoe UI".to_string(),
            mono_font_family: "Cascadia Mono".to_string(),
            ui_size_px: 13.0,
            body_size_px: 14.0,
            buffer_size_px: 12.5,
            min_readable_size_px: 12.0,
            body_line_height: 1.85,
            reading_measure_ch: 68,
        }
    }
}

/// Monotonic 4-beat motion timings aligned with `contracts/theme-tokens-ssot.json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MotionTokens {
    pub feedback_ms: u32,
    pub recall_ms: u32,
    pub commit_ms: u32,
    pub concurrent_cap_ms: u32,
    pub ring_ms: u32,
    pub error_preempt_ms: u32,
    pub reduced_fade_ms: u32,
    pub idle_hz: u32,
}

impl Default for MotionTokens {
    fn default() -> Self {
        Self {
            feedback_ms: 120,
            recall_ms: 320,
            commit_ms: 420,
            concurrent_cap_ms: 580,
            ring_ms: 640,
            error_preempt_ms: 48,
            reduced_fade_ms: 90,
            idle_hz: 0,
        }
    }
}

/// Font guard policy serialized alongside generated theme tokens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FontPolicyTokens {
    pub block_variable_fonts: bool,
    pub blocked_sha256: Vec<String>,
    pub allow_absolute_paths: bool,
}

impl Default for FontPolicyTokens {
    fn default() -> Self {
        Self {
            block_variable_fonts: true,
            blocked_sha256: vec![AA_BUFAN_XINGJUE_SHA256.to_string()],
            allow_absolute_paths: false,
        }
    }
}

/// Complete schema-valid generated theme token document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GeneratedTheme {
    pub schema_version: String,
    pub id: String,
    pub label: String,
    pub archetype: ThemeArchetype,
    pub mode: ColorMode,
    pub seed: ThemeSeed,
    pub palette: DesktopCanvasPalette,
    pub surface: SurfaceTokens,
    pub geometry: GeometryTokens,
    pub typography: TypographyTokens,
    pub motion: MotionTokens,
    pub apca_thresholds: ApcaThreshold,
    pub decor_slots: DecorSlots,
    pub font_policy: FontPolicyTokens,
    #[serde(skip)]
    pub apca_report: ApcaAuditReport,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ThemeError {
    ApcaFailed(Vec<ApcaAuditEntry>),
}

impl fmt::Display for ThemeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ThemeError::ApcaFailed(fails) => {
                write!(f, "APCA contrast validation failed for {} pair(s):", fails.len())?;
                for e in fails {
                    write!(
                        f,
                        " [{} {} on {} => Lc {:.1} < {:.1}]",
                        e.pair, e.fg_hex, e.bg_hex, e.lc.abs(), e.min_abs_lc
                    )?;
                }
                Ok(())
            }
        }
    }
}

impl std::error::Error for ThemeError {}

/// Generate a complete, APCA-validated theme from a 3-variable OKLCH `ThemeSeed`.
///
/// If initial luminance values fail APCA thresholds (`body >= 75`, `muted >= 60`,
/// `large_control >= 45`), foreground `L` is automatically nudged.
pub fn generate_theme(
    id: impl Into<String>,
    label: impl Into<String>,
    archetype: ThemeArchetype,
    mode: ColorMode,
    seed: ThemeSeed,
) -> Result<GeneratedTheme, ThemeError> {
    let id = id.into();
    let label = label.into();
    let contrast = seed.contrast.clamp(0.0, 1.0);
    let thresholds = ApcaThreshold::default();

    // Derive 5-step surface elevation ramp from `seed.base`.
    let base_h = seed.base.h;
    let base_c = seed.base.c.clamp(0.0, 0.08);
    let (paper_l, step_dir, alpha_min, overlay_rgba) = match mode {
        ColorMode::Dark => (
            seed.base.l.clamp(0.11, 0.24),
            1.0_f64,
            196_u8,
            Oklch::new(0.09, base_c * 0.8, base_h).to_srgb_with_alpha(220),
        ),
        ColorMode::Light => (
            seed.base.l.clamp(0.91, 0.99),
            -1.0_f64,
            228_u8,
            Oklch::new(0.22, base_c * 0.9, base_h).to_srgb_with_alpha(206),
        ),
    };

    let step = 0.032 + 0.018 * contrast;
    let s0 = Oklch::new(paper_l - step_dir * step * 0.7, base_c * 0.9, base_h).to_srgb();
    let s1 = Oklch::new(paper_l, base_c, base_h).to_srgb();
    let s2 = Oklch::new(paper_l + step_dir * step, base_c * 1.05, base_h).to_srgb();
    let s3 = Oklch::new(paper_l + step_dir * step * 2.0, base_c * 1.1, base_h).to_srgb();
    let s4 = Oklch::new(paper_l + step_dir * step * 3.0, base_c * 1.15, base_h).to_srgb();

    let paper = s1;
    let soft = s2;
    let line = Oklch::new(
        paper_l + step_dir * (0.14 + 0.08 * contrast),
        base_c * 0.9,
        base_h,
    )
    .to_srgb();

    // Derive body text, muted text, accent, onAccent, warm, and mark with auto-nudging.
    let body_init = match mode {
        ColorMode::Dark => Oklch::new(0.92 + 0.04 * contrast, (base_c * 0.35).min(0.02), base_h),
        ColorMode::Light => Oklch::new(0.22 - 0.06 * contrast, (base_c * 0.5).min(0.03), base_h),
    };
    let muted_init = match mode {
        ColorMode::Dark => Oklch::new(0.73 + 0.05 * contrast, (base_c * 0.45).min(0.03), base_h),
        ColorMode::Light => Oklch::new(0.42 - 0.04 * contrast, (base_c * 0.5).min(0.03), base_h),
    };

    let body_out = nudge_oklch_for_apca(body_init, paper, thresholds.body_lc);
    let body_soft_out = nudge_oklch_for_apca(body_out.oklch, soft, thresholds.body_lc);
    let muted_out = nudge_oklch_for_apca(muted_init, paper, thresholds.muted_lc);

    let accent_init = seed.accent.clamp_halation(mode == ColorMode::Dark);
    let accent_out = nudge_oklch_for_apca(accent_init, paper, thresholds.large_control_lc);
    let mut accent_oklch = accent_out.oklch;
    let mut accent_rgb = accent_out.color;

    // Pick crisp foreground on top of accent (`onAccent`) targeting body-grade |Lc| >= 75.
    // Mid-tone accents (around L ~ 0.62..0.74) fall in the APCA dead zone where neither
    // pure black nor pure white reaches |Lc| >= 75; nudge accent lightness out of the dead zone.
    let pick_on_accent = |acc: Rgba8, hue: f64| {
        let dark_fg = nudge_oklch_for_apca(Oklch::new(0.12, 0.015, hue), acc, thresholds.body_lc);
        let light_fg = nudge_oklch_for_apca(Oklch::new(0.99, 0.005, hue), acc, thresholds.body_lc);
        if dark_fg.satisfied && (!light_fg.satisfied || dark_fg.lc.abs() >= light_fg.lc.abs()) {
            dark_fg
        } else if light_fg.satisfied {
            light_fg
        } else if dark_fg.lc.abs() >= light_fg.lc.abs() {
            dark_fg
        } else {
            light_fg
        }
    };

    let mut on_accent_out = pick_on_accent(accent_rgb, accent_oklch.h);
    let mut accent_nudged = accent_out.nudged;
    if !on_accent_out.satisfied {
        let step = if mode == ColorMode::Dark { 0.015 } else { -0.015 };
        for _ in 0..40 {
            let next_l = (accent_oklch.l + step).clamp(0.0, 1.0);
            let candidate_oklch = accent_oklch.with_l(next_l).clamp_halation(mode == ColorMode::Dark);
            let candidate_rgb = candidate_oklch.to_srgb();
            let candidate_lc = crate::apca::apca_contrast(candidate_rgb, paper).abs();
            let candidate_on = pick_on_accent(candidate_rgb, candidate_oklch.h);
            accent_oklch = candidate_oklch;
            accent_rgb = candidate_rgb;
            on_accent_out = candidate_on;
            accent_nudged = true;
            if candidate_on.satisfied && candidate_lc >= thresholds.large_control_lc {
                break;
            }
            if next_l <= 0.0 || next_l >= 1.0 {
                break;
            }
        }
    }
    let accent_final_lc = crate::apca::apca_contrast(accent_rgb, paper);
    let on_accent_seed = Oklch::new(
        if accent_rgb.to_oklch().l > 0.62 { 0.12 } else { 0.99 },
        0.01,
        accent_oklch.h,
    );

    let warm_init = Oklch::new(
        if mode == ColorMode::Dark { 0.80 } else { 0.46 },
        0.135,
        (seed.accent.h + 150.0).rem_euclid(360.0),
    );
    let warm_out = nudge_oklch_for_apca(warm_init, paper, thresholds.large_control_lc);

    let mark = Oklch::new(
        if mode == ColorMode::Dark {
            paper_l + 0.12
        } else {
            paper_l - 0.06
        },
        (seed.accent.c * 0.35).min(0.05),
        seed.accent.h,
    )
    .to_srgb();

    let entries = vec![
        ApcaAuditEntry {
            pair: "text/paper".to_string(),
            role: ApcaRole::Body,
            fg_hex: body_soft_out.color.to_hex_rgb(),
            bg_hex: paper.to_hex_rgb(),
            lc: crate::apca::apca_contrast(body_soft_out.color, paper),
            min_abs_lc: thresholds.body_lc,
            passed: crate::apca::apca_contrast(body_soft_out.color, paper).abs() >= thresholds.body_lc,
            nudged_from_l: (body_out.nudged || body_soft_out.nudged).then_some(body_init.l),
        },
        ApcaAuditEntry {
            pair: "text/soft".to_string(),
            role: ApcaRole::Body,
            fg_hex: body_soft_out.color.to_hex_rgb(),
            bg_hex: soft.to_hex_rgb(),
            lc: body_soft_out.lc,
            min_abs_lc: thresholds.body_lc,
            passed: body_soft_out.satisfied,
            nudged_from_l: body_soft_out.nudged.then_some(body_out.oklch.l),
        },
        ApcaAuditEntry {
            pair: "muted/paper".to_string(),
            role: ApcaRole::Muted,
            fg_hex: muted_out.color.to_hex_rgb(),
            bg_hex: paper.to_hex_rgb(),
            lc: muted_out.lc,
            min_abs_lc: thresholds.muted_lc,
            passed: muted_out.satisfied,
            nudged_from_l: muted_out.nudged.then_some(muted_init.l),
        },
        ApcaAuditEntry {
            pair: "accent/paper".to_string(),
            role: ApcaRole::LargeControl,
            fg_hex: accent_rgb.to_hex_rgb(),
            bg_hex: paper.to_hex_rgb(),
            lc: accent_final_lc,
            min_abs_lc: thresholds.large_control_lc,
            passed: accent_final_lc.abs() >= thresholds.large_control_lc,
            nudged_from_l: accent_nudged.then_some(accent_init.l),
        },
        ApcaAuditEntry {
            pair: "onAccent/accent".to_string(),
            role: ApcaRole::Body,
            fg_hex: on_accent_out.color.to_hex_rgb(),
            bg_hex: accent_rgb.to_hex_rgb(),
            lc: on_accent_out.lc,
            min_abs_lc: thresholds.body_lc,
            passed: on_accent_out.satisfied,
            nudged_from_l: on_accent_out.nudged.then_some(on_accent_seed.l),
        },
        ApcaAuditEntry {
            pair: "warm/paper".to_string(),
            role: ApcaRole::LargeControl,
            fg_hex: warm_out.color.to_hex_rgb(),
            bg_hex: paper.to_hex_rgb(),
            lc: warm_out.lc,
            min_abs_lc: thresholds.large_control_lc,
            passed: warm_out.satisfied,
            nudged_from_l: warm_out.nudged.then_some(warm_init.l),
        },
    ];

    let report = ApcaAuditReport {
        passed: entries.iter().all(|e| e.passed),
        entries,
    };

    if !report.passed {
        return Err(ThemeError::ApcaFailed(
            report.failures().into_iter().cloned().collect(),
        ));
    }

    let palette = DesktopCanvasPalette {
        paper: paper.to_hex_rgb(),
        text: body_soft_out.color.to_hex_rgb(),
        muted: muted_out.color.to_hex_rgb(),
        accent: accent_rgb.to_hex_rgb(),
        on_accent: on_accent_out.color.to_hex_rgb(),
        soft: soft.to_hex_rgb(),
        line: line.to_hex_rgb(),
        warm: warm_out.color.to_hex_rgb(),
        mark: mark.to_hex_rgb(),
        overlay: overlay_rgba.to_hex_rgba(),
    };

    let use_chamfer = archetype.default_use_chamfer();
    let chamfer_size_px = if use_chamfer { 10.0 } else { 0.0 };
    let geometry = GeometryTokens {
        grid_unit_px: 4,
        use_chamfer,
        chamfer_size_px,
        chamfer_corners: ChamferCorners::uniform(chamfer_size_px),
        radii_px: RadiiTokens {
            none: 0.0,
            xs: 4.0,
            sm: 6.0,
            md: 8.0,
            lg: 10.0,
            xl: 12.0,
            capsule: 999.0,
        },
    };

    let surface = SurfaceTokens {
        tiers: [
            s0.to_hex_rgb(),
            s1.to_hex_rgb(),
            s2.to_hex_rgb(),
            s3.to_hex_rgb(),
            s4.to_hex_rgb(),
        ],
        outer_shell_blur_px: archetype.default_outer_blur_px(),
        refraction: archetype.default_refraction().min(0.06),
        saturate: if archetype == ThemeArchetype::EditorialPaper {
            1.0
        } else if mode == ColorMode::Light {
            1.16
        } else {
            1.42
        },
        noise_amount: match archetype {
            ThemeArchetype::EditorialPaper => NOISE_AMOUNT_MAX,
            ThemeArchetype::CharacterTactical => 0.004,
            _ => 0.006,
        },
        double_rim_inset_px: match archetype {
            ThemeArchetype::IonFrameless | ThemeArchetype::AtmosphericGlass => 1.5,
            _ => 0.0,
        },
        floating_island: matches!(
            archetype,
            ThemeArchetype::IonFrameless | ThemeArchetype::AtmosphericGlass
        ),
        style_override: Some(match archetype {
            ThemeArchetype::IonFrameless => SurfaceStyleOverride::DoubleRim,
            ThemeArchetype::CharacterTactical => SurfaceStyleOverride::TacticalHud,
            ThemeArchetype::AtmosphericGlass => SurfaceStyleOverride::LiquidGlass,
            ThemeArchetype::EditorialPaper => SurfaceStyleOverride::Paper,
        }),
        embedded_relief_alpha_min: alpha_min,
        embedded_blur_mix: 0.0, // LG-002 enforced
    };

    let decor_slots = DecorSlots::for_theme_id(&id);

    Ok(GeneratedTheme {
        schema_version: "1.0.0".to_string(),
        id,
        label,
        archetype,
        mode,
        seed,
        palette,
        surface,
        geometry,
        typography: TypographyTokens::default(),
        motion: MotionTokens::default(),
        apca_thresholds: thresholds,
        decor_slots,
        font_policy: FontPolicyTokens::default(),
        apca_report: report,
    })
}

/// Convenience constructor using the archetype's canonical seed for `mode`.
pub fn generate_theme_for_archetype(
    archetype: ThemeArchetype,
    mode: ColorMode,
) -> Result<GeneratedTheme, ThemeError> {
    let suffix = match mode {
        ColorMode::Dark => "dark",
        ColorMode::Light => "light",
    };
    let id = match archetype {
        ThemeArchetype::IonFrameless => format!("ion-frameless-{suffix}"),
        ThemeArchetype::CharacterTactical => format!("character-tactical-{suffix}"),
        ThemeArchetype::AtmosphericGlass => format!("atmospheric-glass-{suffix}"),
        ThemeArchetype::EditorialPaper => format!("editorial-paper-{suffix}"),
    };
    let label = format!("{} ({})", archetype.display_name(), suffix);
    generate_theme(id, label, archetype, mode, archetype.default_seed(mode))
}
