//! APCA-W3 0.0.98G-4g contrast validator & automatic OKLCH `L` nudger.
//!
//! Enforces AgentSoul Constitution Rule 1:
//! - Body text:          `|Lc| >= 75`
//! - Muted/secondary:    `|Lc| >= 60`
//! - Large controls:     `|Lc| >= 45`

use crate::oklch::{Oklch, Rgba8};
use serde::{Deserialize, Serialize};

pub const APCA_BODY_MIN_LC: f64 = 75.0;
pub const APCA_MUTED_MIN_LC: f64 = 60.0;
pub const APCA_LARGE_CONTROL_MIN_LC: f64 = 45.0;

// APCA-W3 0.0.98G-4g constants
const MAIN_TRC: f64 = 2.4;
const S_R_CO: f64 = 0.212_672_9;
const S_G_CO: f64 = 0.715_152_2;
const S_B_CO: f64 = 0.072_175_0;

const NORM_BG: f64 = 0.56;
const NORM_TXT: f64 = 0.57;
const REV_TXT: f64 = 0.62;
const REV_BG: f64 = 0.65;

const BLK_THRS: f64 = 0.022;
const BLK_CLMP: f64 = 1.414;
const SCALE_BOW: f64 = 1.14;
const SCALE_WOB: f64 = 1.14;
const LO_BOW_OFFSET: f64 = 0.027;
const LO_WOB_OFFSET: f64 = 0.027;
const LO_CLIP: f64 = 0.1;
const DELTA_Y_MIN: f64 = 0.0005;

/// Semantic contrast tier for APCA validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApcaRole {
    Body,
    Muted,
    LargeControl,
}

impl ApcaRole {
    pub const fn min_abs_lc(self) -> f64 {
        match self {
            ApcaRole::Body => APCA_BODY_MIN_LC,
            ApcaRole::Muted => APCA_MUTED_MIN_LC,
            ApcaRole::LargeControl => APCA_LARGE_CONTROL_MIN_LC,
        }
    }
}

/// Configurable APCA threshold triple (never weaker than constitution floor).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApcaThreshold {
    pub body_lc: f64,
    pub muted_lc: f64,
    pub large_control_lc: f64,
}

impl Default for ApcaThreshold {
    fn default() -> Self {
        Self {
            body_lc: APCA_BODY_MIN_LC,
            muted_lc: APCA_MUTED_MIN_LC,
            large_control_lc: APCA_LARGE_CONTROL_MIN_LC,
        }
    }
}

/// Compute APCA relative luminance (`Y`) of an opaque sRGB color.
pub fn apca_luminance(c: Rgba8) -> f64 {
    let r = (c.r as f64 / 255.0).powf(MAIN_TRC);
    let g = (c.g as f64 / 255.0).powf(MAIN_TRC);
    let b = (c.b as f64 / 255.0).powf(MAIN_TRC);
    let mut y = S_R_CO * r + S_G_CO * g + S_B_CO * b;
    if y < BLK_THRS {
        y += (BLK_THRS - y).powf(BLK_CLMP);
    }
    y
}

/// Compute signed APCA-W3 `Lc` contrast (`txt` foreground against `bg` background).
///
/// Positive = dark text on light background (BoW).
/// Negative = light text on dark background (WoB).
pub fn apca_contrast(txt: Rgba8, bg: Rgba8) -> f64 {
    let fg = if txt.a < 255 {
        txt.composite_over(bg)
    } else {
        txt
    };
    let y_txt = apca_luminance(fg);
    let y_bg = apca_luminance(bg);

    if (y_bg - y_txt).abs() < DELTA_Y_MIN {
        return 0.0;
    }

    if y_bg > y_txt {
        // Dark text on light background (BoW)
        let sapc = (y_bg.powf(NORM_BG) - y_txt.powf(NORM_TXT)) * SCALE_BOW;
        if sapc < LO_CLIP {
            0.0
        } else {
            (sapc - LO_BOW_OFFSET) * 100.0
        }
    } else {
        // Light text on dark background (WoB)
        let sapc = (y_bg.powf(REV_BG) - y_txt.powf(REV_TXT)) * SCALE_WOB;
        if sapc > -LO_CLIP {
            0.0
        } else {
            (sapc + LO_WOB_OFFSET) * 100.0
        }
    }
}

/// Result of auto-nudging an OKLCH foreground color's lightness `L` to hit an APCA target.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NudgeOutcome {
    pub color: Rgba8,
    pub oklch: Oklch,
    pub lc: f64,
    pub original_l: f64,
    pub nudged: bool,
    pub satisfied: bool,
}

/// Automatically nudge `fg.l` away from `bg` until `|Lc| >= min_abs_lc`.
///
/// Preserves hue and reduces chroma slightly only when necessary to stay in gamut.
pub fn nudge_oklch_for_apca(fg: Oklch, bg: Rgba8, min_abs_lc: f64) -> NudgeOutcome {
    let initial = fg.to_srgb();
    let initial_lc = apca_contrast(initial, bg);
    if initial_lc.abs() >= min_abs_lc {
        return NudgeOutcome {
            color: initial,
            oklch: fg,
            lc: initial_lc,
            original_l: fg.l,
            nudged: false,
            satisfied: true,
        };
    }

    let bg_l = bg.to_oklch().l;
    let go_lighter = bg_l < 0.56;
    let step = if go_lighter { 0.008 } else { -0.008 };

    let mut best_l = fg.l;
    let mut best_color = initial;
    let mut best_lc = initial_lc;

    let mut cur_l = fg.l;
    for _ in 0..140 {
        cur_l = (cur_l + step).clamp(0.0, 1.0);
        let candidate_oklch = fg.with_l(cur_l).clamp_halation(go_lighter);
        let candidate = candidate_oklch.to_srgb();
        let lc = apca_contrast(candidate, bg);
        if lc.abs() > best_lc.abs() {
            best_l = cur_l;
            best_color = candidate;
            best_lc = lc;
        }
        if lc.abs() >= min_abs_lc {
            return NudgeOutcome {
                color: candidate,
                oklch: candidate_oklch,
                lc,
                original_l: fg.l,
                nudged: true,
                satisfied: true,
            };
        }
        if cur_l <= 0.0 || cur_l >= 1.0 {
            break;
        }
    }

    // Fallback: try opposite direction if primary direction could not satisfy target.
    let alt_lighter = !go_lighter;
    let alt_step = if alt_lighter { 0.008 } else { -0.008 };
    let mut alt_l = fg.l;
    for _ in 0..140 {
        alt_l = (alt_l + alt_step).clamp(0.0, 1.0);
        let candidate_oklch = fg.with_l(alt_l).clamp_halation(alt_lighter);
        let candidate = candidate_oklch.to_srgb();
        let lc = apca_contrast(candidate, bg);
        if lc.abs() > best_lc.abs() {
            best_l = alt_l;
            best_color = candidate;
            best_lc = lc;
        }
        if lc.abs() >= min_abs_lc {
            return NudgeOutcome {
                color: candidate,
                oklch: candidate_oklch,
                lc,
                original_l: fg.l,
                nudged: true,
                satisfied: true,
            };
        }
        if alt_l <= 0.0 || alt_l >= 1.0 {
            break;
        }
    }

    NudgeOutcome {
        color: best_color,
        oklch: fg.with_l(best_l),
        lc: best_lc,
        original_l: fg.l,
        nudged: true,
        satisfied: false,
    }
}

/// One measured foreground-vs-background pair in a theme audit report.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApcaAuditEntry {
    pub pair: String,
    pub role: ApcaRole,
    pub fg_hex: String,
    pub bg_hex: String,
    pub lc: f64,
    pub min_abs_lc: f64,
    pub passed: bool,
    pub nudged_from_l: Option<f64>,
}

/// Full APCA audit summary for a generated theme.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApcaAuditReport {
    pub passed: bool,
    pub entries: Vec<ApcaAuditEntry>,
}

impl ApcaAuditReport {
    pub fn failures(&self) -> Vec<&ApcaAuditEntry> {
        self.entries.iter().filter(|e| !e.passed).collect()
    }
}

/// Validate an arbitrary set of `(pair_name, role, fg, bg)` tuples against APCA thresholds.
pub fn validate_theme_apca(
    pairs: &[(&str, ApcaRole, Rgba8, Rgba8)],
    thresholds: ApcaThreshold,
) -> ApcaAuditReport {
    let entries: Vec<ApcaAuditEntry> = pairs
        .iter()
        .map(|(pair, role, fg, bg)| {
            let min_abs_lc = match role {
                ApcaRole::Body => thresholds.body_lc,
                ApcaRole::Muted => thresholds.muted_lc,
                ApcaRole::LargeControl => thresholds.large_control_lc,
            };
            let lc = apca_contrast(*fg, *bg);
            ApcaAuditEntry {
                pair: (*pair).to_string(),
                role: *role,
                fg_hex: fg.to_hex_rgb(),
                bg_hex: bg.to_hex_rgb(),
                lc,
                min_abs_lc,
                passed: lc.abs() >= min_abs_lc,
                nudged_from_l: None,
            }
        })
        .collect();
    let passed = entries.iter().all(|e| e.passed);
    ApcaAuditReport { passed, entries }
}
