//! WGSL / optical shader parameter blueprint absorbed from JOUSKA 4.6.1
//! (for future GPUI custom shader / StageSurface rendering pipelines).
//!
//! Keeps all optical constants bounded per LG-002 and ST-LG-1:
//! - Outer `24pt` refraction clamped to `[0.0, 0.06] * 0.25`
//! - Rec.709 Vibrancy: `1.16x` (light) / `1.42x` (dark)
//! - Anti-banding grain cap: `0.0078` (~ `2/255`)
//! - Arithmetic `TacticalHud` grid: `24pt` dots + `48pt` crosshair ticks

use agentsoul_assets::ColorMode;

pub const REFRACTION_HARD_CAP: f32 = 0.06;
pub const REFRACTION_BEND_FACTOR: f32 = 0.25;
pub const NOISE_GRAIN_HARD_CAP: f32 = 0.0078;
pub const FROST_CLAMP_MAX: f32 = 0.62;
pub const HUD_MINOR_GRID_PT: f32 = 24.0;
pub const HUD_MAJOR_GRID_PT: f32 = 48.0;

pub const PHOTON_RING_DARK_CYAN: u32 = 0x7AEBFF;
pub const PHOTON_RING_DARK_AMBER: u32 = 0xFFB870;
pub const PHOTON_RING_LIGHT_COBALT: u32 = 0x1D5BFF;

/// Rec.709 Vibrancy saturation boost by color mode.
#[inline]
pub const fn vibrancy_saturation_boost(mode: ColorMode) -> f32 {
    match mode {
        ColorMode::Light => 1.16,
        ColorMode::Dark => 1.42,
    }
}

/// Outer-edge RGB chromatic dispersion factor (`lens * lens * factor`).
#[inline]
pub const fn edge_dispersion_factor(mode: ColorMode) -> f32 {
    match mode {
        ColorMode::Light => 0.0008,
        ColorMode::Dark => 0.0016,
    }
}

/// Compute `u_ion_frost` scattering weight (`scatter / (1.0 + 2.4 * blur_luma)`),
/// keeping dark glass rich without washing out bright highlights.
#[inline]
pub fn compute_ion_frost(u_ion_frost: f32, edge_factor: f32, blur_luma: f32) -> f32 {
    let edge = edge_factor.clamp(0.0, 1.0);
    let scatter = 0.06 + (0.16 - 0.06) * edge;
    let luma = blur_luma.max(0.0);
    (u_ion_frost.max(0.0) * scatter / (1.0 + 2.4 * luma)).clamp(0.0, FROST_CLAMP_MAX)
}

/// Compute 2-band 135-degree specular glass gloss.
#[inline]
pub fn compute_glass_gloss(u_glass_gloss: f32, nx: f32, ny: f32, mode: ColorMode) -> f32 {
    let diag = ((nx + ny) * 0.5).clamp(0.0, 1.0);
    let smooth = {
        let t = ((diag - 0.65) / 0.35).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let polarity_gain = match mode {
        ColorMode::Dark => 0.90,
        ColorMode::Light => 0.55,
    };
    (0.085 * (1.0 - diag).powf(2.2) + 0.018 * smooth) * u_glass_gloss.max(0.0) * polarity_gain
}
