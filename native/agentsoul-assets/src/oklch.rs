//! Perceptually uniform OKLCH color math (Björn Ottosson's Oklab matrices)
//! with gamut mapping and dark-surface halation chroma clamping.

use serde::{Deserialize, Serialize};
use std::fmt;

/// 8-bit sRGB color with straight alpha.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Rgba8 {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba8 {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    /// Parse `#RRGGBB` or `#RRGGBBAA` (case-insensitive).
    pub fn from_hex(s: &str) -> Option<Self> {
        let hex = s.trim().strip_prefix('#').unwrap_or(s.trim());
        match hex.len() {
            6 => {
                let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
                let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
                let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
                Some(Self::rgb(r, g, b))
            }
            8 => {
                let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
                let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
                let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
                let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
                Some(Self::rgba(r, g, b, a))
            }
            _ => None,
        }
    }

    /// Format as uppercase `#RRGGBB` (ignoring alpha).
    pub fn to_hex_rgb(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }

    /// Format as uppercase `#RRGGBBAA`.
    pub fn to_hex_rgba(self) -> String {
        format!("#{:02X}{:02X}{:02X}{:02X}", self.r, self.g, self.b, self.a)
    }

    /// Pack into `0xRRGGBB` u32.
    pub const fn to_u32_rgb(self) -> u32 {
        ((self.r as u32) << 16) | ((self.g as u32) << 8) | (self.b as u32)
    }

    /// Unpack from `0xRRGGBB` u32.
    pub const fn from_u32_rgb(v: u32) -> Self {
        Self::rgb(((v >> 16) & 0xFF) as u8, ((v >> 8) & 0xFF) as u8, (v & 0xFF) as u8)
    }

    /// Alpha-composite `self` over an opaque `bg`.
    pub fn composite_over(self, bg: Rgba8) -> Rgba8 {
        if self.a == 255 {
            return self;
        }
        let alpha = self.a as f64 / 255.0;
        let inv = 1.0 - alpha;
        let r = (self.r as f64 * alpha + bg.r as f64 * inv).round().clamp(0.0, 255.0) as u8;
        let g = (self.g as f64 * alpha + bg.g as f64 * inv).round().clamp(0.0, 255.0) as u8;
        let b = (self.b as f64 * alpha + bg.b as f64 * inv).round().clamp(0.0, 255.0) as u8;
        Rgba8::rgb(r, g, b)
    }

    pub fn with_alpha(self, a: u8) -> Self {
        Self { a, ..self }
    }

    /// Convert to linear sRGB `[0.0, 1.0]`.
    pub fn to_linear_rgb(self) -> [f64; 3] {
        [
            srgb_to_linear(self.r as f64 / 255.0),
            srgb_to_linear(self.g as f64 / 255.0),
            srgb_to_linear(self.b as f64 / 255.0),
        ]
    }

    pub fn to_oklab(self) -> Oklab {
        let [r, g, b] = self.to_linear_rgb();
        linear_rgb_to_oklab(r, g, b)
    }

    pub fn to_oklch(self) -> Oklch {
        self.to_oklab().to_oklch()
    }
}

impl fmt::Display for Rgba8 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.a == 255 {
            f.write_str(&self.to_hex_rgb())
        } else {
            f.write_str(&self.to_hex_rgba())
        }
    }
}

/// Oklab perceptual color coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Oklab {
    pub l: f64,
    pub a: f64,
    pub b: f64,
}

impl Oklab {
    pub const fn new(l: f64, a: f64, b: f64) -> Self {
        Self { l, a, b }
    }

    pub fn to_oklch(self) -> Oklch {
        let c = (self.a * self.a + self.b * self.b).sqrt();
        let mut h = self.b.atan2(self.a).to_degrees();
        if h < 0.0 {
            h += 360.0;
        }
        if c < 1e-6 {
            h = 0.0;
        }
        Oklch { l: self.l, c, h }
    }

    pub fn to_linear_rgb_unclamped(self) -> [f64; 3] {
        let l_ = self.l + 0.396_337_777_4 * self.a + 0.215_803_757_3 * self.b;
        let m_ = self.l - 0.105_561_345_8 * self.a - 0.063_854_172_8 * self.b;
        let s_ = self.l - 0.089_484_177_5 * self.a - 1.291_485_548_0 * self.b;

        let l = l_ * l_ * l_;
        let m = m_ * m_ * m_;
        let s = s_ * s_ * s_;

        [
            4.076_741_662_1 * l - 3.307_711_591_3 * m + 0.230_969_929_2 * s,
            -1.268_438_004_6 * l + 2.609_757_401_1 * m - 0.341_319_396_5 * s,
            -0.004_196_086_3 * l - 0.703_418_614_7 * m + 1.707_614_701_0 * s,
        ]
    }
}

/// Cylindrical Oklab color (`l` in `0..=1`, `c` in `0..=0.4`, `h` in `0..360`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Oklch {
    pub l: f64,
    pub c: f64,
    pub h: f64,
}

impl Oklch {
    pub fn new(l: f64, c: f64, h: f64) -> Self {
        Self {
            l: l.clamp(0.0, 1.0),
            c: c.clamp(0.0, 0.4),
            h: h.rem_euclid(360.0),
        }
    }

    pub fn with_l(self, l: f64) -> Self {
        Self {
            l: l.clamp(0.0, 1.0),
            ..self
        }
    }

    pub fn with_c(self, c: f64) -> Self {
        Self {
            c: c.clamp(0.0, 0.4),
            ..self
        }
    }

    pub fn rotate_h(self, delta_deg: f64) -> Self {
        Self {
            h: (self.h + delta_deg).rem_euclid(360.0),
            ..self
        }
    }

    /// Reduce chroma on dark surfaces to prevent neon halation across all lightness bands.
    pub fn clamp_halation(self, on_dark_surface: bool) -> Self {
        if on_dark_surface && self.l < 0.38 {
            Self {
                c: self.c.min(0.11),
                ..self
            }
        } else if on_dark_surface {
            Self {
                c: self.c.min(0.19),
                ..self
            }
        } else {
            self
        }
    }

    pub fn to_oklab(self) -> Oklab {
        let rad = self.h.to_radians();
        Oklab {
            l: self.l,
            a: self.c * rad.cos(),
            b: self.c * rad.sin(),
        }
    }

    /// Convert to in-gamut sRGB `Rgba8` via binary search on chroma `c`
    /// while preserving perceptual lightness `l` and hue `h`.
    pub fn to_srgb(self) -> Rgba8 {
        self.to_srgb_with_alpha(255)
    }

    pub fn to_srgb_with_alpha(self, alpha: u8) -> Rgba8 {
        let l = self.l.clamp(0.0, 1.0);
        if l <= 0.0 {
            return Rgba8::rgba(0, 0, 0, alpha);
        }
        if l >= 1.0 {
            return Rgba8::rgba(255, 255, 255, alpha);
        }

        let probe = Oklch::new(l, self.c, self.h);
        let lin = probe.to_oklab().to_linear_rgb_unclamped();
        if in_srgb_gamut(lin) {
            return linear_rgb_to_rgba8(lin, alpha);
        }

        // Binary-search largest chroma inside the sRGB gamut cube.
        let mut lo = 0.0_f64;
        let mut hi = self.c.clamp(0.0, 0.4);
        for _ in 0..18 {
            let mid = 0.5 * (lo + hi);
            let test = Oklch::new(l, mid, self.h).to_oklab().to_linear_rgb_unclamped();
            if in_srgb_gamut(test) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        let clamped = Oklch::new(l, lo, self.h).to_oklab().to_linear_rgb_unclamped();
        linear_rgb_to_rgba8(clamped, alpha)
    }
}

fn srgb_to_linear(c: f64) -> f64 {
    if c <= 0.040_45 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(c: f64) -> f64 {
    let x = c.clamp(0.0, 1.0);
    if x <= 0.003_130_8 {
        12.92 * x
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
    }
}

fn linear_rgb_to_oklab(r: f64, g: f64, b: f64) -> Oklab {
    let l = 0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b;
    let m = 0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b;
    let s = 0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b;

    let l_ = l.cbrt();
    let m_ = m.cbrt();
    let s_ = s.cbrt();

    Oklab {
        l: 0.210_454_255_3 * l_ + 0.793_617_785_0 * m_ - 0.004_072_046_8 * s_,
        a: 1.977_998_495_1 * l_ - 2.428_592_205_0 * m_ + 0.450_593_709_9 * s_,
        b: 0.025_904_037_1 * l_ + 0.782_771_766_2 * m_ - 0.808_675_766_0 * s_,
    }
}

fn in_srgb_gamut(lin: [f64; 3]) -> bool {
    let eps = 1e-4;
    lin.iter().all(|&v| (-eps..=1.0 + eps).contains(&v))
}

fn linear_rgb_to_rgba8(lin: [f64; 3], alpha: u8) -> Rgba8 {
    let r = (linear_to_srgb(lin[0]) * 255.0).round().clamp(0.0, 255.0) as u8;
    let g = (linear_to_srgb(lin[1]) * 255.0).round().clamp(0.0, 255.0) as u8;
    let b = (linear_to_srgb(lin[2]) * 255.0).round().clamp(0.0, 255.0) as u8;
    Rgba8::rgba(r, g, b, alpha)
}
