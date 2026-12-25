//! Design system primitives: `UiTheme` token bridge, 4px grid helpers,
//! density scale, monotonic 4-beat `MotionClock` (no `dt.min(25ms)` clamping!),
//! and honest 6-state `AsyncState<T>`.

use agentsoul_assets::{
    generate_theme_for_archetype, ColorMode, GeneratedTheme, MotionTokens, Rgba8, SurfaceTier,
    ThemeArchetype,
};
use gpui_kit::{rgb, rgba, Hsla};
use std::time::{Duration, Instant};

/// Snap any pixel dimension to the Constitution Rule 2 4px grid.
#[inline]
pub fn snap_to_grid_4px(px: f32) -> f32 {
    if px <= 0.0 {
        return 0.0;
    }
    ((px / 4.0).round() * 4.0).max(4.0)
}

/// Interactive density preset aligned with the 4px grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Density {
    Compact,
    Comfortable,
    Spacious,
}

impl Density {
    pub const ALL: [Density; 3] = [
        Density::Compact,
        Density::Comfortable,
        Density::Spacious,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Density::Compact => "Compact",
            Density::Comfortable => "Comfortable",
            Density::Spacious => "Spacious",
        }
    }

    pub const fn card_pad_px(self) -> f32 {
        match self {
            Density::Compact => 12.0,
            Density::Comfortable => 16.0,
            Density::Spacious => 24.0,
        }
    }

    pub const fn gap_px(self) -> f32 {
        match self {
            Density::Compact => 8.0,
            Density::Comfortable => 12.0,
            Density::Spacious => 16.0,
        }
    }
}

/// Four-beat semantic motion timings (Constitution Rule 8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MotionBeat {
    /// 120ms press/hover micro-feedback.
    Feedback,
    /// 320ms recall / prism wipe reveal.
    Recall,
    /// 420ms commit / curtain settle.
    Commit,
    /// 640ms single-shot starlight completion ring.
    Ring,
    /// 48ms error preemption.
    ErrorPreempt,
}

impl MotionBeat {
    pub const fn duration_ms(self, tokens: MotionTokens) -> u32 {
        match self {
            MotionBeat::Feedback => tokens.feedback_ms,
            MotionBeat::Recall => tokens.recall_ms,
            MotionBeat::Commit => tokens.commit_ms,
            MotionBeat::Ring => tokens.ring_ms,
            MotionBeat::ErrorPreempt => tokens.error_preempt_ms,
        }
    }
}

/// User/system motion preference.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MotionMode {
    Full,
    Reduced,
    Off,
}

impl MotionMode {
    pub const ALL: [MotionMode; 3] = [MotionMode::Full, MotionMode::Reduced, MotionMode::Off];

    pub const fn label(self) -> &'static str {
        match self {
            MotionMode::Full => "Full (4-Beat)",
            MotionMode::Reduced => "Reduced (90ms)",
            MotionMode::Off => "Off (0ms)",
        }
    }

    pub const fn effective_duration_ms(self, beat: MotionBeat, tokens: MotionTokens) -> u32 {
        match self {
            MotionMode::Full => beat.duration_ms(tokens),
            MotionMode::Reduced => tokens.reduced_fade_ms,
            MotionMode::Off => 0,
        }
    }
}

/// Monotonic wall-clock transition tracker (`G-049 / G-051`).
///
/// Computes progress strictly as `(now - started_at) / duration` so missed
/// frames skip directly ahead instead of turning a 320ms transition into slow-motion.
#[derive(Debug, Clone, Copy)]
pub struct MotionClock {
    started_at: Instant,
    duration: Duration,
}

impl MotionClock {
    pub fn start(now: Instant, beat: MotionBeat, mode: MotionMode, tokens: MotionTokens) -> Self {
        let ms = mode.effective_duration_ms(beat, tokens);
        Self {
            started_at: now,
            duration: Duration::from_millis(ms as u64),
        }
    }

    /// Progress clamped to `[0.0, 1.0]`. Never clamps individual frame `dt`.
    pub fn progress(&self, now: Instant) -> f32 {
        if self.duration.is_zero() {
            return 1.0;
        }
        let elapsed = now.saturating_duration_since(self.started_at);
        (elapsed.as_secs_f32() / self.duration.as_secs_f32()).clamp(0.0, 1.0)
    }

    /// Cubic ease-out curve for crisp desktop settles.
    pub fn eased(&self, now: Instant) -> f32 {
        let t = self.progress(now);
        let inv = 1.0 - t;
        1.0 - inv * inv * inv
    }

    /// Returns `true` once animation is done — callers must return to `0Hz` idle.
    pub fn is_complete(&self, now: Instant) -> bool {
        self.progress(now) >= 1.0
    }
}

/// Honest 6-state async data model (Constitution Rule 9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AsyncState<T> {
    Unloaded,
    Empty,
    TrueZero,
    Disconnected { reason: String },
    Cached { value: T, age_label: String },
    Ready(T),
}

impl<T> AsyncState<T> {
    pub const fn state_label(&self) -> &'static str {
        match self {
            AsyncState::Unloaded => "未加载",
            AsyncState::Empty => "空",
            AsyncState::TrueZero => "有效真零 (0)",
            AsyncState::Disconnected { .. } => "已断连",
            AsyncState::Cached { .. } => "缓存快照",
            AsyncState::Ready(_) => "正常实时",
        }
    }

    /// Constitution Rule 9: render a `1px` dashed baseline instead of fake waves/bars
    /// when there is no live/measured non-zero sample.
    pub const fn requires_dashed_baseline(&self) -> bool {
        matches!(
            self,
            AsyncState::Unloaded
                | AsyncState::Empty
                | AsyncState::TrueZero
                | AsyncState::Disconnected { .. }
        )
    }
}

/// Resolved GPUI color & geometry tokens derived solely from `agentsoul-assets`.
#[derive(Debug, Clone)]
pub struct UiTheme {
    pub source: GeneratedTheme,
    pub surface_0: Hsla,
    pub surface_1: Hsla,
    pub surface_2: Hsla,
    pub surface_3: Hsla,
    pub surface_4: Hsla,
    pub paper: Hsla,
    pub text: Hsla,
    pub muted: Hsla,
    pub accent: Hsla,
    pub on_accent: Hsla,
    pub soft: Hsla,
    pub line: Hsla,
    pub warm: Hsla,
    pub mark: Hsla,
    pub overlay: Hsla,
    pub embedded_card_bg: Hsla,
    pub floating_chrome_bg: Hsla,
    pub ok: Hsla,
    pub warn: Hsla,
    pub danger: Hsla,
}

impl UiTheme {
    pub fn from_archetype(archetype: ThemeArchetype, mode: ColorMode) -> Self {
        let source = generate_theme_for_archetype(archetype, mode)
            .expect("built-in ThemeArchetype seeds must pass APCA validation");
        Self::from_generated(source)
    }

    pub fn from_generated(source: GeneratedTheme) -> Self {
        let parse_hsla = |hex: &str, fallback: u32| -> Hsla {
            let c = Rgba8::from_hex(hex).unwrap_or_else(|| Rgba8::from_u32_rgb(fallback));
            rgba_to_hsla(c)
        };

        let paper_raw =
            Rgba8::from_hex(&source.palette.paper).unwrap_or_else(|| Rgba8::rgb(18, 24, 38));
        let soft_raw =
            Rgba8::from_hex(&source.palette.soft).unwrap_or_else(|| Rgba8::rgb(28, 36, 54));

        // LG-002: embedded cards use high-alpha relief (>= 196 dark / >= 228 light), blur_mix = 0.0.
        let relief_alpha = source.surface.embedded_relief_alpha_min;
        let chrome_alpha = if source.mode == ColorMode::Dark {
            212
        } else {
            234
        };

        let (ok, warn, danger) = match source.mode {
            ColorMode::Dark => (rgb(0x34E89E).into(), rgb(0xFFCC80).into(), rgb(0xFF8A9B).into()),
            ColorMode::Light => (rgb(0x0D7A56).into(), rgb(0xB45309).into(), rgb(0xBE123C).into()),
        };

        Self {
            surface_0: parse_hsla(&source.surface.tiers[0], 0x0A1020),
            surface_1: parse_hsla(&source.surface.tiers[1], 0x10182C),
            surface_2: parse_hsla(&source.surface.tiers[2], 0x17223B),
            surface_3: parse_hsla(&source.surface.tiers[3], 0x1F2E4D),
            surface_4: parse_hsla(&source.surface.tiers[4], 0x283A60),
            paper: parse_hsla(&source.palette.paper, 0x10182C),
            text: parse_hsla(&source.palette.text, 0xEFF8FF),
            muted: parse_hsla(&source.palette.muted, 0x9FB4CC),
            accent: parse_hsla(&source.palette.accent, 0x55F4F1),
            on_accent: parse_hsla(&source.palette.on_accent, 0x0B1526),
            soft: parse_hsla(&source.palette.soft, 0x17223B),
            line: parse_hsla(&source.palette.line, 0x354968),
            warm: parse_hsla(&source.palette.warm, 0xFFCC80),
            mark: parse_hsla(&source.palette.mark, 0x1D3B4A),
            overlay: parse_hsla(&source.palette.overlay, 0x081020DD),
            embedded_card_bg: rgba_to_hsla(soft_raw.with_alpha(relief_alpha)),
            floating_chrome_bg: rgba_to_hsla(paper_raw.with_alpha(chrome_alpha)),
            ok,
            warn,
            danger,
            source,
        }
    }

    /// Enforce LG-002: only L1 outer shells may advertise backdrop blur.
    pub fn effective_blur_px(&self, tier: SurfaceTier, de_decorated: bool) -> f32 {
        if de_decorated || !tier.allows_blur() {
            0.0
        } else {
            self.source.surface.outer_shell_blur_px
        }
    }

    /// Single source of truth for corner radius vs chamfer syntax.
    pub fn use_chamfer(&self) -> bool {
        self.source.geometry.use_chamfer
    }
}

fn rgba_to_hsla(c: Rgba8) -> Hsla {
    let packed = ((c.r as u32) << 24) | ((c.g as u32) << 16) | ((c.b as u32) << 8) | (c.a as u32);
    rgba(packed).into()
}
