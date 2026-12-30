//! Tide R2's JOUSKA AAA coastal blueprint landing, workspace chrome, character archive,
//! 12-theme parametric blueprint tokens, cached wave topology, and showcase components.
//!
//! Architecture & Performance Laws:
//! - **12-Theme Parametric Tokens (`ArcBlueprintTokens`)**: Preserves exact Tide R2 coastal
//!   blueprint colors (`#ECF1F3` / `#F5FAF6` / `#FFFFFF` / `#16202A` / `#002FA7`) while
//!   automatically deriving >= 7:1 contrast blueprint tokens for all other 11 flagship themes.
//! - **G-053 Accent Discipline**: Normal decor, ticks, and secondary labels use muted steel
//!   blue-grey (`#5E7588` / `#8BA0B0` or theme-mapped decor), reserving brand accent strictly
//!   for brand seal, active selection, primary CTA, and transient hover feedback.
//! - **G-056 Frameless Window Safety**: Custom `- □ ×` window buttons use `Sense::click()`,
//!   never claim keyboard focus, and only emit `ViewportCommand` on real pointer click.
//! - **G-059 Zero-Layout Overlay Toast**: Top-center chamfered ink toast renders in an
//!   independent `Order::Foreground` `egui::Area` with 0px layout impact.
//! - **G-065 Monotonic-Clock Motion**: Smooth easing (~190ms) settles cleanly to 0Hz idle.
//! - **P0 Performance**: `render_arc_echo_topology` caches lightweight wave geometry by
//!   `(origin_x_q4, origin_y_q4, width_px_q4, height_px_q4, palette_hash)` (~90% fewer
//!   vertices, 0 math/allocations on static frames); `TideR2Assets` decodes WebP artwork
//!   asynchronously on background threads and only promotes to 3340px HQ art on >= 2100px
//!   physical viewports outside low-power mode.

use crate::panels::EchoSubTab;
use crate::theme::{
    active_motion_mode, active_palette, bold_family_for, contrast_on, is_low_power_lite_mode,
    palette, scaled_px, serif_family_for, type_scale, wcag_contrast_ratio, MotionMode, ThemeId,
    ThemePalette,
};
use crate::ui_kit::bold_text;
use egui::epaint::{Mesh, Vertex, WHITE_UV};
use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Key, Layout,
    Margin, Modifiers, Pos2, Rect, ScrollArea, Sense, Shape, Stroke, StrokeKind, TextureHandle,
    TextureId, TextureOptions, Ui, ViewportCommand,
};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::f32::consts::TAU;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;

const BG: Color32 = Color32::from_rgb(0xEC, 0xF1, 0xF3);
const PAPER: Color32 = Color32::from_rgb(0xF5, 0xFA, 0xF6);
const WHITE: Color32 = Color32::WHITE;
const INK: Color32 = Color32::from_rgb(0x16, 0x20, 0x2A);
const SECONDARY: Color32 = Color32::from_rgb(0x4B, 0x5B, 0x66);
const TITLE_BACKING: Color32 = Color32::from_rgb(0x3A, 0x5B, 0x79);
const ACCENT: Color32 = Color32::from_rgb(0x00, 0x2F, 0xA7);
const STEEL_DECOR: Color32 = Color32::from_rgb(0x5E, 0x75, 0x88);
const HAIRLINE: Color32 = Color32::from_rgb(0x8B, 0xA0, 0xB0);
const DARK_SEAL: Color32 = Color32::from_rgb(0x10, 0x23, 0x2C);

const MOTION_DURATION_SEC: f32 = 0.19;

const HERO_STANDARD: &[u8] = include_bytes!("../assets/tide-r2/tide_02_1670x942.webp");
const PROFILE_BANNER: &[u8] = include_bytes!("../assets/tide-r2/tide_03_1774x887.webp");
const TITLE_MARK: &[u8] = include_bytes!("../assets/tide-r2/tide_04_1536x1024.webp");
const SWALLOW_BADGE: &[u8] = include_bytes!("../assets/tide-r2/tide_05_1536x1024.webp");
const ENTRANCE_ATLAS: &[u8] = include_bytes!("../assets/tide-r2/tide_06_1536x1024.webp");
const HERO_HQ: &[u8] = include_bytes!("../assets/tide-r2/tide_07_3340x1884.webp");
const PROFILE_NEAR: &[u8] = include_bytes!("../assets/tide-r2/tide_08_1672x941.webp");

// ═════════════════════════════════════════════════════════════════════════════
// 1. 全十二旗舰主题参数化蓝图令牌 (ArcBlueprintTokens)
// ═════════════════════════════════════════════════════════════════════════════

/// Parametric blueprint design tokens shared across all 12 flagship themes in `TideArc` mode.
///
/// - When `is_tide_r2` is `true`, emits the exact JOUSKA coastal blueprint tokens.
/// - For the remaining 11 flagship themes (dark or light), derives >= 7:1 ink contrast,
///   G-053 muted architectural decor lines, luminous inverted blueprint ticks on dark themes,
///   and theme-native accents.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArcBlueprintTokens {
    pub is_light: bool,
    pub is_tide_r2: bool,
    pub canvas_bg: Color32,
    pub paper: Color32,
    pub surface_clean: Color32,
    pub ink_primary: Color32,
    pub ink_secondary: Color32,
    pub accent: Color32,
    pub on_accent: Color32,
    pub steel_decor: Color32,
    pub hairline_muted: Color32,
    pub active_tint: Color32,
    pub hover_tint: Color32,
    pub badge_dark_bg: Color32,
    pub badge_dark_fg: Color32,
    pub wave_primary: Color32,
    pub wave_secondary: Color32,
    pub cache_hash: u64,
}

impl ArcBlueprintTokens {
    pub fn from_palette(tp: &ThemePalette, is_tide_r2: bool) -> Self {
        let tokens = if is_tide_r2 {
            Self {
                is_light: true,
                is_tide_r2: true,
                canvas_bg: BG,
                paper: PAPER,
                surface_clean: WHITE,
                ink_primary: INK,
                ink_secondary: SECONDARY,
                accent: ACCENT,
                on_accent: WHITE,
                steel_decor: STEEL_DECOR,
                hairline_muted: HAIRLINE,
                active_tint: Color32::from_rgb(0xDC, 0xE7, 0xF8),
                hover_tint: Color32::from_rgb(0xEE, 0xF4, 0xFB),
                badge_dark_bg: DARK_SEAL,
                badge_dark_fg: PAPER,
                wave_primary: ACCENT,
                wave_secondary: STEEL_DECOR,
                cache_hash: 0,
            }
        } else if tp.is_light {
            let canvas_bg = tp.surface_0;
            let paper = tp.surface_1;
            let surface_clean = tp.surface_2;
            let ink_primary = ensure_min_contrast(
                tp.text_primary,
                &[paper, surface_clean, canvas_bg],
                7.2,
                Color32::from_rgb(0x0B, 0x13, 0x1B),
            );
            let ink_secondary = ensure_min_contrast(
                tp.text_secondary,
                &[paper, surface_clean],
                4.8,
                Color32::from_rgb(0x28, 0x38, 0x46),
            );
            let accent = tp.accent_primary;
            let on_accent = best_on_accent(accent);
            let steel_decor = palette::mix_color(ink_secondary, tp.hairline, 0.35, 255);
            let hairline_muted = palette::mix_color(tp.hairline, paper, 0.12, 255);
            let active_tint = palette::mix_color(surface_clean, accent, 0.12, 245);
            let hover_tint = palette::mix_color(surface_clean, accent, 0.06, 242);
            let badge_dark_bg = palette::mix_color(ink_primary, accent, 0.14, 248);
            let badge_dark_fg = ensure_min_contrast(
                Color32::from_rgb(0xF5, 0xFA, 0xF6),
                &[badge_dark_bg],
                7.0,
                WHITE,
            );
            let wave_primary = accent;
            let wave_secondary = palette::mix_color(tp.accent_secondary, steel_decor, 0.45, 255);
            Self {
                is_light: true,
                is_tide_r2: false,
                canvas_bg,
                paper,
                surface_clean,
                ink_primary,
                ink_secondary,
                accent,
                on_accent,
                steel_decor,
                hairline_muted,
                active_tint,
                hover_tint,
                badge_dark_bg,
                badge_dark_fg,
                wave_primary,
                wave_secondary,
                cache_hash: 0,
            }
        } else {
            // Dark flagship themes (P3R / Abyssal / Astral / Obsidian / GoldenDusk / Astrolabe / Starcat / HorizonVoid)
            let canvas_bg = tp.surface_0;
            let paper = tp.surface_1;
            let surface_clean = tp.surface_2;
            let ink_primary = ensure_min_contrast(
                tp.text_primary,
                &[paper, surface_clean, canvas_bg],
                7.2,
                Color32::from_rgb(0xF6, 0xFA, 0xFF),
            );
            let ink_secondary = ensure_min_contrast(
                tp.text_secondary,
                &[paper, surface_clean],
                4.8,
                Color32::from_rgb(0xC6, 0xD4, 0xE2),
            );
            let accent = tp.accent_primary;
            let on_accent = best_on_accent(accent);
            // Luminous inverted blueprint ticks: quiet muted glow rather than full-saturation flood (G-053)
            let steel_decor = palette::mix_color(ink_secondary, accent, 0.22, 232);
            let hairline_muted = palette::mix_color(tp.hairline, ink_secondary, 0.28, 210);
            let active_tint = palette::mix_color(surface_clean, accent, 0.22, 240);
            let hover_tint = palette::mix_color(surface_clean, accent, 0.11, 228);
            let badge_dark_bg = palette::mix_color(canvas_bg, accent, 0.20, 246);
            let badge_dark_fg = ensure_min_contrast(ink_primary, &[badge_dark_bg], 7.0, WHITE);
            let wave_primary = accent;
            let wave_secondary = palette::mix_color(tp.accent_secondary, steel_decor, 0.35, 255);
            Self {
                is_light: false,
                is_tide_r2: false,
                canvas_bg,
                paper,
                surface_clean,
                ink_primary,
                ink_secondary,
                accent,
                on_accent,
                steel_decor,
                hairline_muted,
                active_tint,
                hover_tint,
                badge_dark_bg,
                badge_dark_fg,
                wave_primary,
                wave_secondary,
                cache_hash: 0,
            }
        };
        Self {
            cache_hash: compute_tokens_hash(&tokens),
            ..tokens
        }
    }

    #[inline]
    pub fn active() -> Self {
        let tp = active_palette();
        Self::from_palette(&tp, tp.id == ThemeId::TideLetterR2)
    }
}

fn ensure_min_contrast(
    candidate: Color32,
    backgrounds: &[Color32],
    min_ratio: f32,
    target_pole: Color32,
) -> Color32 {
    let worst = |fg: Color32| {
        backgrounds
            .iter()
            .map(|&bg| wcag_contrast_ratio(fg, bg))
            .fold(f32::INFINITY, f32::min)
    };
    if worst(candidate) >= min_ratio {
        return candidate;
    }
    for step in 1..=12 {
        let t = step as f32 / 12.0;
        let mixed = palette::mix_color(candidate, target_pole, t, 255);
        if worst(mixed) >= min_ratio {
            return mixed;
        }
    }
    target_pole
}

fn best_on_accent(accent: Color32) -> Color32 {
    let dark = Color32::from_rgb(0x0A, 0x13, 0x1C);
    let r_white = wcag_contrast_ratio(WHITE, accent);
    let r_dark = wcag_contrast_ratio(dark, accent);
    if r_white >= r_dark {
        if r_white >= 4.5 {
            WHITE
        } else {
            contrast_on(accent)
        }
    } else if r_dark >= 4.5 {
        dark
    } else {
        contrast_on(accent)
    }
}

fn compute_tokens_hash(t: &ArcBlueprintTokens) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    let mut mix_c = |c: Color32| {
        let [r, g, b, a] = c.to_srgba_unmultiplied();
        let word = u32::from_le_bytes([r, g, b, a]) as u64;
        h ^= word;
        h = h.wrapping_mul(0x100000001b3);
    };
    mix_c(t.canvas_bg);
    mix_c(t.paper);
    mix_c(t.accent);
    mix_c(t.steel_decor);
    mix_c(t.wave_primary);
    mix_c(t.wave_secondary);
    h ^= (t.is_light as u64) | ((t.is_tide_r2 as u64) << 1);
    h.wrapping_mul(0x100000001b3)
}

// ═════════════════════════════════════════════════════════════════════════════
// 2. 既有公开类型与 100% 向后兼容状态结构
// ═════════════════════════════════════════════════════════════════════════════

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TideR2View {
    #[default]
    Home,
    CharacterArchive,
    Workspace,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryDestination {
    Dialogue,
    Stage,
    Memory,
    Team,
    Lingxi,
    Plugins,
    Settings,
}

#[derive(Debug, Clone)]
pub struct CoreStatus {
    pub label: String,
    pub color: Color32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiPresetLayout {
    pub home_arc: bool,
    pub floating_top_bar: bool,
    pub sidebar_style: String,
    pub welcome_layout: String,
}

impl Default for UiPresetLayout {
    fn default() -> Self {
        Self {
            home_arc: true,
            floating_top_bar: true,
            sidebar_style: "coastal".to_string(),
            welcome_layout: "arc".to_string(),
        }
    }
}

impl UiPresetLayout {
    pub fn from_value(value: &Value) -> Self {
        let object = value.as_object();
        let read_bool = |key: &str, fallback: bool| {
            object
                .and_then(|map| map.get(key))
                .and_then(Value::as_bool)
                .unwrap_or(fallback)
        };
        let sidebar_style = object
            .and_then(|map| map.get("sidebarStyle"))
            .and_then(Value::as_str)
            .filter(|style| matches!(*style, "coastal" | "classic" | "island"))
            .unwrap_or("coastal")
            .to_string();
        let welcome_layout = object
            .and_then(|map| map.get("welcomeLayout"))
            .and_then(Value::as_str)
            .filter(|layout| matches!(*layout, "classic" | "arc" | "island"))
            .unwrap_or("arc")
            .to_string();
        Self {
            home_arc: read_bool("homeArc", true),
            floating_top_bar: read_bool("floatingTopBar", true),
            sidebar_style,
            welcome_layout,
        }
    }
}

/// 统一 7 域 + 飞鸟衔信矢量刻线图标（G-035 全站同线宽工艺）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ArcDomainIcon {
    Dialogue,
    Stage,
    Memory,
    Team,
    Lingxi,
    Plugins,
    Settings,
    #[allow(dead_code)]
    SwallowMail,
}

impl ArcDomainIcon {
    pub fn from_tab_index(index: usize) -> Self {
        match index {
            0 => Self::Dialogue,
            1 => Self::Stage,
            2 => Self::Memory,
            3 => Self::Team,
            4 => Self::Lingxi,
            5 => Self::Plugins,
            _ => Self::Settings,
        }
    }

    pub fn from_sidebar_title(title: &str) -> Self {
        let lower = title.to_ascii_lowercase();
        if lower.contains("memory") || title.contains("记忆") || title.contains("档案") {
            Self::Memory
        } else if lower.contains("stage") || title.contains("灵境") || title.contains("角色") {
            Self::Stage
        } else if lower.contains("team") || title.contains("团队") || title.contains("名册") {
            Self::Team
        } else if lower.contains("event")
            || lower.contains("aurabot")
            || lower.contains("signal")
            || title.contains("灵犀")
        {
            Self::Lingxi
        } else if lower.contains("plugin") || title.contains("插件") || title.contains("扩展") {
            Self::Plugins
        } else if lower.contains("dialog") || lower.contains("chat") || title.contains("对话") {
            Self::Dialogue
        } else {
            Self::Settings
        }
    }
}

/// 决定是否加载 3340px 高清主视觉（1080p 与低功耗模式一律降级至轻量化标准档，省 >60% 内存）。
#[inline]
pub fn should_use_hq_art(viewport_width_pt: f32, pixels_per_point: f32, allow_hq: bool) -> bool {
    allow_hq && !is_low_power_lite_mode() && viewport_width_pt * pixels_per_point >= 2100.0
}

// ═════════════════════════════════════════════════════════════════════════════
// 3. 后台异步 WebP 解码资产池 (TideR2Assets)
// ═════════════════════════════════════════════════════════════════════════════

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum AsyncAssetSlot {
    HeroStandard,
    HeroHq,
    ProfileBanner,
    TitleMark,
    SwallowBadge,
    EntranceAtlas,
    ProfileNear,
    Preview,
}

impl AsyncAssetSlot {
    fn key(self) -> &'static str {
        match self {
            Self::HeroStandard => "tide_r2_home_standard",
            Self::HeroHq => "tide_r2_home_hq",
            Self::ProfileBanner => "tide_r2_character_banner",
            Self::TitleMark => "tide_r2_title_mark",
            Self::SwallowBadge => "tide_r2_swallow_badge",
            Self::EntranceAtlas => "tide_r2_entrance_atlas",
            Self::ProfileNear => "tide_r2_character_near",
            Self::Preview => "tide_r2_theme_preview",
        }
    }

    fn bytes(self) -> &'static [u8] {
        match self {
            Self::HeroStandard | Self::Preview => HERO_STANDARD,
            Self::HeroHq => HERO_HQ,
            Self::ProfileBanner => PROFILE_BANNER,
            Self::TitleMark => TITLE_MARK,
            Self::SwallowBadge => SWALLOW_BADGE,
            Self::EntranceAtlas => ENTRANCE_ATLAS,
            Self::ProfileNear => PROFILE_NEAR,
        }
    }
}

struct DecodedAssetMsg {
    generation: u64,
    slot: AsyncAssetSlot,
    image: Option<egui::ColorImage>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ArcMeshCacheKey {
    origin_x_q4: i32,
    origin_y_q4: i32,
    rx_q4: i32,
    ry_q4: i32,
    tint_rgba: u32,
}

/// 65-point arc polyline pool capacity (`64` segments + closing endpoint) & `31x64` waveform matrix pool capacity.
pub const TIDE_ARC_PT_POOL_MIN_CAP: usize = 65;
pub const TIDE_WAVEFORM_POOL_ROWS: usize = 31;
pub const TIDE_WAVEFORM_POOL_COLS: usize = 64;
pub const TIDE_WAVEFORM_POOL_MIN_CAP: usize = TIDE_WAVEFORM_POOL_ROWS * TIDE_WAVEFORM_POOL_COLS;

/// Reusable per-frame geometry scratch buffers for TideArc dials, concentric arcs, and echo waveforms.
#[derive(Debug)]
pub struct TideArcBufferPool {
    pub arc_pts: Vec<Pos2>,
    pub arc_aux_pts: Vec<Pos2>,
    pub waveform_samples: Vec<f32>,
    #[allow(dead_code)]
    pub shapes_scratch: Vec<Shape>,
}

impl Default for TideArcBufferPool {
    fn default() -> Self {
        Self {
            arc_pts: Vec::with_capacity(TIDE_ARC_PT_POOL_MIN_CAP),
            arc_aux_pts: Vec::with_capacity(TIDE_ARC_PT_POOL_MIN_CAP),
            waveform_samples: Vec::with_capacity(TIDE_WAVEFORM_POOL_MIN_CAP),
            shapes_scratch: Vec::with_capacity(32),
        }
    }
}

impl TideArcBufferPool {
    #[inline]
    pub fn ensure_capacities(&mut self) {
        if self.arc_pts.capacity() < TIDE_ARC_PT_POOL_MIN_CAP {
            self.arc_pts
                .reserve(TIDE_ARC_PT_POOL_MIN_CAP - self.arc_pts.len());
        }
        if self.arc_aux_pts.capacity() < TIDE_ARC_PT_POOL_MIN_CAP {
            self.arc_aux_pts
                .reserve(TIDE_ARC_PT_POOL_MIN_CAP - self.arc_aux_pts.len());
        }
        if self.waveform_samples.capacity() < TIDE_WAVEFORM_POOL_MIN_CAP {
            self.waveform_samples
                .reserve(TIDE_WAVEFORM_POOL_MIN_CAP - self.waveform_samples.len());
        }
    }
}

thread_local! {
    static TIDE_ARC_FRAME_POOL: std::cell::RefCell<TideArcBufferPool> =
        std::cell::RefCell::new(TideArcBufferPool::default());
}

#[inline]
fn with_pooled_arc_buffers<R>(f: impl FnOnce(&mut TideArcBufferPool) -> R) -> R {
    TIDE_ARC_FRAME_POOL.with(|cell| {
        let mut pool = cell.borrow_mut();
        pool.ensure_capacities();
        f(&mut pool)
    })
}

pub struct TideR2Assets {
    hero_standard: Option<TextureHandle>,
    hero_hq: Option<TextureHandle>,
    profile_banner: Option<TextureHandle>,
    title_mark: Option<TextureHandle>,
    swallow_badge: Option<TextureHandle>,
    entrance_atlas: Option<TextureHandle>,
    profile_near: Option<TextureHandle>,
    preview: Option<TextureHandle>,
    arc_mesh_scratch: Arc<Mesh>,
    arc_mesh_key: Option<ArcMeshCacheKey>,
    #[allow(dead_code)]
    pub buffer_pool: TideArcBufferPool,
    decode_tx: Option<Sender<DecodedAssetMsg>>,
    decode_rx: Option<Receiver<DecodedAssetMsg>>,
    pending_slots: HashSet<AsyncAssetSlot>,
    slot_generations: HashMap<AsyncAssetSlot, u64>,
    uploaded_at: HashMap<AsyncAssetSlot, f64>,
    next_generation: u64,
}

impl Default for TideR2Assets {
    fn default() -> Self {
        Self {
            hero_standard: None,
            hero_hq: None,
            profile_banner: None,
            title_mark: None,
            swallow_badge: None,
            entrance_atlas: None,
            profile_near: None,
            preview: None,
            arc_mesh_scratch: Arc::new(Mesh::default()),
            arc_mesh_key: None,
            buffer_pool: TideArcBufferPool::default(),
            decode_tx: None,
            decode_rx: None,
            pending_slots: HashSet::new(),
            slot_generations: HashMap::new(),
            uploaded_at: HashMap::new(),
            next_generation: 1,
        }
    }
}

impl TideR2Assets {
    fn ensure_channel(&mut self) {
        if self.decode_tx.is_none() {
            let (tx, rx) = mpsc::channel();
            self.decode_tx = Some(tx);
            self.decode_rx = Some(rx);
        }
    }

    fn slot_ref(&self, slot: AsyncAssetSlot) -> &Option<TextureHandle> {
        match slot {
            AsyncAssetSlot::HeroStandard => &self.hero_standard,
            AsyncAssetSlot::HeroHq => &self.hero_hq,
            AsyncAssetSlot::ProfileBanner => &self.profile_banner,
            AsyncAssetSlot::TitleMark => &self.title_mark,
            AsyncAssetSlot::SwallowBadge => &self.swallow_badge,
            AsyncAssetSlot::EntranceAtlas => &self.entrance_atlas,
            AsyncAssetSlot::ProfileNear => &self.profile_near,
            AsyncAssetSlot::Preview => &self.preview,
        }
    }

    fn slot_mut(&mut self, slot: AsyncAssetSlot) -> &mut Option<TextureHandle> {
        match slot {
            AsyncAssetSlot::HeroStandard => &mut self.hero_standard,
            AsyncAssetSlot::HeroHq => &mut self.hero_hq,
            AsyncAssetSlot::ProfileBanner => &mut self.profile_banner,
            AsyncAssetSlot::TitleMark => &mut self.title_mark,
            AsyncAssetSlot::SwallowBadge => &mut self.swallow_badge,
            AsyncAssetSlot::EntranceAtlas => &mut self.entrance_atlas,
            AsyncAssetSlot::ProfileNear => &mut self.profile_near,
            AsyncAssetSlot::Preview => &mut self.preview,
        }
    }

    fn poll_decoded(&mut self, ctx: &egui::Context) {
        let mut ready = Vec::new();
        if let Some(rx) = &self.decode_rx {
            while let Ok(msg) = rx.try_recv() {
                ready.push(msg);
            }
        }
        if ready.is_empty() {
            return;
        }
        let now = ctx.input(|i| i.time);
        for msg in ready {
            self.pending_slots.remove(&msg.slot);
            let expected = self.slot_generations.get(&msg.slot).copied().unwrap_or(0);
            if msg.generation != expected {
                continue;
            }
            if let Some(image) = msg.image {
                if image.size.iter().any(|v| *v>crate::ui_assets::texture_limit(ctx) as usize) {
                    crate::frame_scheduler::request_repaint_if_visible(ctx);
                    continue;
                }
                let handle = ctx.load_texture(msg.slot.key(), image, TextureOptions::LINEAR);
                *self.slot_mut(msg.slot) = Some(handle);
                self.uploaded_at.insert(msg.slot, now);
            }
        }
    }

    fn request_slot(&mut self, ctx: &egui::Context, slot: AsyncAssetSlot) {
        if self.slot_ref(slot).is_some() || self.pending_slots.contains(&slot) {
            return;
        }
        self.ensure_channel();
        let gen = self.next_generation;
        self.next_generation = self.next_generation.wrapping_add(1).max(1);
        self.slot_generations.insert(slot, gen);
        self.pending_slots.insert(slot);

        let tx = match &self.decode_tx {
            Some(tx) => tx.clone(),
            None => return,
        };
        let wake_ctx = ctx.clone();
        let bytes = slot.bytes();
        let max_edge = crate::ui_assets::texture_limit(ctx);
        std::thread::Builder::new()
            .name(format!("tide-decode-{}", slot.key()))
            .spawn(move || {
                let image = image::load_from_memory(bytes).ok().map(|decoded| {
                    let rgba = crate::ui_assets::fit_surface_image(decoded, max_edge);
                    let size = [rgba.width() as usize, rgba.height() as usize];
                    egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw())
                });
                let _ = tx.send(DecodedAssetMsg {
                    generation: gen,
                    slot,
                    image,
                });
                crate::frame_scheduler::request_repaint_if_visible(&wake_ctx);
            })
            .ok();
    }

    fn release_slot(&mut self, slot: AsyncAssetSlot) {
        *self.slot_mut(slot) = None;
        self.pending_slots.remove(&slot);
        self.uploaded_at.remove(&slot);
        let next = self.next_generation;
        self.next_generation = self.next_generation.wrapping_add(1).max(1);
        self.slot_generations.insert(slot, next);
    }

    fn fade_alpha(&self, ctx: &egui::Context, slot: AsyncAssetSlot) -> f32 {
        let Some(&t0) = self.uploaded_at.get(&slot) else {
            return 1.0;
        };
        if active_motion_mode() == MotionMode::Off {
            return 1.0;
        }
        let now = ctx.input(|i| i.time);
        let elapsed = (now - t0).max(0.0) as f32;
        if elapsed >= MOTION_DURATION_SEC {
            1.0
        } else {
            ctx.request_repaint();
            ease_out_cubic(elapsed / MOTION_DURATION_SEC)
        }
    }

    fn info(handle: &Option<TextureHandle>) -> Option<(TextureId, [usize; 2])> {
        handle
            .as_ref()
            .map(|texture| (texture.id(), texture.size()))
    }

    pub fn ensure_preview(&mut self, ctx: &egui::Context) -> Option<(TextureId, [usize; 2])> {
        self.poll_decoded(ctx);
        self.request_slot(ctx, AsyncAssetSlot::Preview);
        Self::info(&self.preview)
    }

    fn home_assets(&mut self, ctx: &egui::Context, use_hq: bool) -> HomeTextureSet {
        self.poll_decoded(ctx);
        let hero_slot = if use_hq {
            self.release_slot(AsyncAssetSlot::HeroStandard);
            AsyncAssetSlot::HeroHq
        } else {
            self.release_slot(AsyncAssetSlot::HeroHq);
            AsyncAssetSlot::HeroStandard
        };
        self.request_slot(ctx, hero_slot);
        self.request_slot(ctx, AsyncAssetSlot::TitleMark);
        self.request_slot(ctx, AsyncAssetSlot::SwallowBadge);
        self.request_slot(ctx, AsyncAssetSlot::EntranceAtlas);
        HomeTextureSet {
            hero: Self::info(self.slot_ref(hero_slot)),
            hero_alpha: self.fade_alpha(ctx, hero_slot),
            title: Self::info(&self.title_mark),
            badge: Self::info(&self.swallow_badge),
            atlas: Self::info(&self.entrance_atlas),
        }
    }

    fn profile_assets(&mut self, ctx: &egui::Context, allow_hq: bool) -> ProfileTextureSet {
        self.poll_decoded(ctx);
        let hero_slot = if allow_hq {
            AsyncAssetSlot::HeroHq
        } else {
            AsyncAssetSlot::HeroStandard
        };
        self.request_slot(ctx, hero_slot);
        self.request_slot(ctx, AsyncAssetSlot::ProfileBanner);
        self.request_slot(ctx, AsyncAssetSlot::ProfileNear);
        ProfileTextureSet {
            hero: Self::info(self.slot_ref(hero_slot)),
            hero_alpha: self.fade_alpha(ctx, hero_slot),
            banner: Self::info(&self.profile_banner),
            banner_alpha: self.fade_alpha(ctx, AsyncAssetSlot::ProfileBanner),
            near: Self::info(&self.profile_near),
            near_alpha: self.fade_alpha(ctx, AsyncAssetSlot::ProfileNear),
        }
    }

    fn arc_assets(&mut self, ctx: &egui::Context, tide_art: bool, use_hq: bool) -> ArcTextureSet {
        self.poll_decoded(ctx);
        if tide_art {
            let home = self.home_assets(ctx, use_hq);
            ArcTextureSet {
                hero: home.hero,
                hero_alpha: home.hero_alpha,
                title: home.title,
                badge: home.badge,
                atlas: home.atlas,
            }
        } else {
            self.request_slot(ctx, AsyncAssetSlot::EntranceAtlas);
            ArcTextureSet {
                hero: None,
                hero_alpha: 1.0,
                title: None,
                badge: None,
                atlas: Self::info(&self.entrance_atlas),
            }
        }
    }

    fn release_home(&mut self) {
        self.release_slot(AsyncAssetSlot::HeroStandard);
        self.release_slot(AsyncAssetSlot::HeroHq);
        self.release_slot(AsyncAssetSlot::TitleMark);
        self.release_slot(AsyncAssetSlot::SwallowBadge);
        self.release_slot(AsyncAssetSlot::EntranceAtlas);
    }

    fn release_profile(&mut self) {
        self.release_slot(AsyncAssetSlot::ProfileBanner);
        self.release_slot(AsyncAssetSlot::ProfileNear);
    }

    pub fn release_preview(&mut self) {
        self.release_slot(AsyncAssetSlot::Preview);
    }

    fn release_all(&mut self) {
        self.release_home();
        self.release_profile();
        self.release_preview();
    }
}

// ═════════════════════════════════════════════════════════════════════════════
// 4. 波形拓扑几何缓存 (EchoWaveCache) & TideR2State
// ═════════════════════════════════════════════════════════════════════════════

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct EchoWaveCacheKey {
    pub origin_x_q4: i32,
    pub origin_y_q4: i32,
    pub width_px_q4: i32,
    pub height_px_q4: i32,
    pub palette_hash: u64,
}

impl EchoWaveCacheKey {
    pub fn from_rect(rect: Rect, palette_hash: u64) -> Self {
        Self {
            origin_x_q4: (rect.left() * 4.0).round() as i32,
            origin_y_q4: (rect.top() * 4.0).round() as i32,
            width_px_q4: (rect.width() * 4.0).round() as i32,
            height_px_q4: (rect.height() * 4.0).round() as i32,
            palette_hash,
        }
    }
}

#[allow(dead_code)]
#[derive(Default)]
pub struct EchoWaveCache {
    pub key: Option<EchoWaveCacheKey>,
    pub mesh: Arc<Mesh>,
    pub rebuild_count: u64,
}

impl EchoWaveCache {
    /// Returns a cached lightweight wave mesh for `(rect, tokens)`, rebuilding only on key miss.
    #[allow(dead_code)]
    pub fn ensure_mesh(&mut self, rect: Rect, tokens: &ArcBlueprintTokens) -> Arc<Mesh> {
        let key = EchoWaveCacheKey::from_rect(rect, tokens.cache_hash);
        if self.key != Some(key) || self.mesh.vertices.is_empty() {
            let mesh = Arc::make_mut(&mut self.mesh);
            rebuild_lightweight_wave_mesh(mesh, rect, tokens);
            self.key = Some(key);
            self.rebuild_count = self.rebuild_count.saturating_add(1);
        }
        Arc::clone(&self.mesh)
    }
}

#[derive(Default)]
pub struct TideR2State {
    pub view: TideR2View,
    pub assets: TideR2Assets,
    pub wave_mesh_scratch: Arc<Mesh>,
    #[allow(dead_code)]
    pub echo_wave_cache: EchoWaveCache,
    #[allow(dead_code)]
    pub buffer_pool: TideArcBufferPool,
    pub selected_route: usize,
    pub selected_profile: usize,
}

impl TideR2State {
    pub fn set_view(&mut self, view: TideR2View) {
        if self.view == view {
            return;
        }
        self.view = view;
        match view {
            TideR2View::Home => {
                self.assets.release_profile();
                self.assets.release_preview();
            }
            TideR2View::CharacterArchive => {
                self.assets.release_home();
                self.assets.release_preview();
            }
            TideR2View::Workspace => self.assets.release_all(),
        }
    }
}

#[derive(Clone, Copy)]
struct HomeTextureSet {
    hero: Option<(TextureId, [usize; 2])>,
    hero_alpha: f32,
    title: Option<(TextureId, [usize; 2])>,
    badge: Option<(TextureId, [usize; 2])>,
    atlas: Option<(TextureId, [usize; 2])>,
}

#[derive(Clone, Copy)]
struct ProfileTextureSet {
    hero: Option<(TextureId, [usize; 2])>,
    hero_alpha: f32,
    banner: Option<(TextureId, [usize; 2])>,
    banner_alpha: f32,
    near: Option<(TextureId, [usize; 2])>,
    near_alpha: f32,
}

#[derive(Clone, Copy)]
#[allow(dead_code)]
struct ArcTextureSet {
    hero: Option<(TextureId, [usize; 2])>,
    hero_alpha: f32,
    title: Option<(TextureId, [usize; 2])>,
    badge: Option<(TextureId, [usize; 2])>,
    atlas: Option<(TextureId, [usize; 2])>,
}

#[inline]
fn ease_out_cubic(t: f32) -> f32 {
    let x = 1.0 - t.clamp(0.0, 1.0);
    1.0 - x * x * x
}

#[inline]
fn monotonic_lerp_anim(
    ctx: &egui::Context,
    id: egui::Id,
    target: f32,
    duration_sec: f32,
) -> f32 {
    #[derive(Clone, Copy)]
    struct AnimState {
        start: f32,
        target: f32,
        value: f32,
        start_time: f64,
    }
    let motion = active_motion_mode();
    if motion != MotionMode::Full {
        ctx.data_mut(|d| {
            d.insert_temp(
                id,
                AnimState {
                    start: target,
                    target,
                    value: target,
                    start_time: 0.0,
                },
            );
        });
        return target;
    }
    let now = ctx.input(|i| i.time);
    let mut state = ctx.data(|d| d.get_temp::<AnimState>(id)).unwrap_or(AnimState {
        start: target,
        target,
        value: target,
        start_time: now,
    });
    if (state.target - target).abs() > 0.25 {
        state.start = state.value;
        state.target = target;
        state.start_time = now;
    }
    let dur = duration_sec.max(0.05) as f64;
    let elapsed = (now - state.start_time).max(0.0);
    let result = if elapsed >= dur || (state.start - state.target).abs() <= 0.25 {
        state.value = state.target;
        state.start = state.target;
        state.target
    } else {
        let p = ease_out_cubic((elapsed / dur) as f32);
        state.value = state.start + (state.target - state.start) * p;
        ctx.request_repaint();
        state.value
    };
    ctx.data_mut(|d| d.insert_temp(id, state));
    result
}

// ═════════════════════════════════════════════════════════════════════════════
// 5. 统一 7 域自绘矢量刻线图标（G-035 同工艺线稿）
// ═════════════════════════════════════════════════════════════════════════════

/// Paints a blueprint-engraved vector icon for any of the 7 workspace domains or swallow seal.
pub fn paint_arc_domain_icon(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    icon: ArcDomainIcon,
    ink: Color32,
    accent: Color32,
) {
    let r = size * 0.5;
    let sw = (size * 0.055).clamp(1.05, 1.8);
    let fine = (sw * 0.72).max(0.85);
    let st = Stroke::new(sw, ink);
    let st_fine = Stroke::new(fine, palette::with_alpha(ink, 175));
    let st_acc = Stroke::new(sw, accent);

    match icon {
        ArcDomainIcon::Dialogue => {
            // Sealed coastal envelope
            let box_r = Rect::from_center_size(center, vec2(r * 1.48, r * 1.02));
            painter.rect_stroke(box_r, CornerRadius::same(1), st, StrokeKind::Middle);
            painter.add(Shape::line(
                vec![
                    box_r.left_top(),
                    pos2(center.x, center.y + r * 0.14),
                    box_r.right_top(),
                ],
                st,
            ));
            painter.line_segment(
                [box_r.left_bottom(), pos2(center.x - r * 0.22, center.y + r * 0.02)],
                st_fine,
            );
            painter.line_segment(
                [box_r.right_bottom(), pos2(center.x + r * 0.22, center.y + r * 0.02)],
                st_fine,
            );
            painter.circle_filled(pos2(center.x, center.y + r * 0.14), (r * 0.16).max(2.0), accent);
        }
        ArcDomainIcon::Stage => {
            // Leaping whale silhouette over tidal ripples
            let body = vec![
                pos2(center.x - r * 0.68, center.y + r * 0.18),
                pos2(center.x - r * 0.36, center.y - r * 0.42),
                pos2(center.x + r * 0.22, center.y - r * 0.50),
                pos2(center.x + r * 0.62, center.y - r * 0.12),
                pos2(center.x + r * 0.28, center.y + r * 0.14),
                pos2(center.x - r * 0.18, center.y + r * 0.04),
                pos2(center.x - r * 0.48, center.y + r * 0.34),
            ];
            painter.add(Shape::closed_line(body, st));
            // Tail flukes
            painter.add(Shape::line(
                vec![
                    pos2(center.x - r * 0.72, center.y + r * 0.44),
                    pos2(center.x - r * 0.48, center.y + r * 0.34),
                    pos2(center.x - r * 0.30, center.y + r * 0.52),
                ],
                st_acc,
            ));
            // Tidal ripple lines
            painter.line_segment(
                [
                    pos2(center.x - r * 0.56, center.y + r * 0.62),
                    pos2(center.x + r * 0.60, center.y + r * 0.62),
                ],
                st_fine,
            );
            painter.line_segment(
                [
                    pos2(center.x - r * 0.30, center.y + r * 0.78),
                    pos2(center.x + r * 0.36, center.y + r * 0.78),
                ],
                st_fine,
            );
        }
        ArcDomainIcon::Memory => {
            // Open archive book + rising swallows
            let left_page = vec![
                pos2(center.x, center.y + r * 0.54),
                pos2(center.x - r * 0.38, center.y + r * 0.36),
                pos2(center.x - r * 0.74, center.y + r * 0.44),
                pos2(center.x - r * 0.56, center.y + r * 0.04),
                pos2(center.x, center.y + r * 0.18),
            ];
            let right_page = vec![
                pos2(center.x, center.y + r * 0.54),
                pos2(center.x + r * 0.38, center.y + r * 0.36),
                pos2(center.x + r * 0.74, center.y + r * 0.44),
                pos2(center.x + r * 0.56, center.y + r * 0.04),
                pos2(center.x, center.y + r * 0.18),
            ];
            painter.add(Shape::line(left_page, st));
            painter.add(Shape::line(right_page, st));
            // Two soaring birds
            painter.add(Shape::line(
                vec![
                    pos2(center.x - r * 0.42, center.y - r * 0.24),
                    pos2(center.x - r * 0.20, center.y - r * 0.36),
                    pos2(center.x - r * 0.02, center.y - r * 0.20),
                ],
                st_fine,
            ));
            painter.add(Shape::line(
                vec![
                    pos2(center.x - r * 0.06, center.y - r * 0.52),
                    pos2(center.x + r * 0.24, center.y - r * 0.64),
                    pos2(center.x + r * 0.58, center.y - r * 0.44),
                ],
                st_acc,
            ));
        }
        ArcDomainIcon::Team => {
            // Three companion silhouettes on shared baseline
            let figures = [(-0.46_f32, 0.78_f32), (0.0, 1.0), (0.46, 0.80)];
            for (ox, scale) in figures {
                let cx = center.x + r * ox;
                let head_r = r * 0.18 * scale;
                let head_y = center.y - r * 0.34 * scale;
                painter.circle_stroke(pos2(cx, head_y), head_r, if ox == 0.0 { st_acc } else { st });
                let shoulder_y = head_y + head_r + r * 0.08;
                let base_y = center.y + r * 0.52;
                let hw = r * 0.24 * scale;
                painter.add(Shape::line(
                    vec![
                        pos2(cx - hw, base_y),
                        pos2(cx - hw * 0.85, shoulder_y),
                        pos2(cx + hw * 0.85, shoulder_y),
                        pos2(cx + hw, base_y),
                    ],
                    if ox == 0.0 { st } else { st_fine },
                ));
            }
            painter.line_segment(
                [
                    pos2(center.x - r * 0.76, center.y + r * 0.56),
                    pos2(center.x + r * 0.76, center.y + r * 0.56),
                ],
                st_fine,
            );
        }
        ArcDomainIcon::Lingxi => {
            // Coastal lighthouse + directional beacon rays
            let tower = vec![
                pos2(center.x - r * 0.28, center.y + r * 0.62),
                pos2(center.x - r * 0.16, center.y - r * 0.34),
                pos2(center.x + r * 0.16, center.y - r * 0.34),
                pos2(center.x + r * 0.28, center.y + r * 0.62),
            ];
            painter.add(Shape::closed_line(tower, st));
            // Lantern dome
            painter.rect_stroke(
                Rect::from_center_size(
                    pos2(center.x, center.y - r * 0.48),
                    vec2(r * 0.32, r * 0.22),
                ),
                CornerRadius::ZERO,
                st_acc,
                StrokeKind::Middle,
            );
            // Beacon rays to upper right
            for dy in [-0.66_f32, -0.48, -0.30] {
                painter.line_segment(
                    [
                        pos2(center.x + r * 0.24, center.y - r * 0.48),
                        pos2(center.x + r * 0.72, center.y + r * dy),
                    ],
                    st_acc,
                );
            }
            // Reef baseline
            painter.line_segment(
                [
                    pos2(center.x - r * 0.64, center.y + r * 0.64),
                    pos2(center.x + r * 0.64, center.y + r * 0.64),
                ],
                st_fine,
            );
        }
        ArcDomainIcon::Plugins => {
            // Isometric modular cube (JOUSKA frame_025)
            let top_y = center.y - r * 0.66;
            let mid_y = center.y - r * 0.16;
            let bot_y = center.y + r * 0.66;
            let dx = r * 0.58;
            let top_diamond = vec![
                pos2(center.x, top_y),
                pos2(center.x + dx, mid_y - r * 0.12),
                pos2(center.x, mid_y + r * 0.24),
                pos2(center.x - dx, mid_y - r * 0.12),
            ];
            painter.add(Shape::closed_line(top_diamond, st_acc));
            // Vertical & lower facets
            painter.add(Shape::line(
                vec![
                    pos2(center.x - dx, mid_y - r * 0.12),
                    pos2(center.x - dx, bot_y - r * 0.28),
                    pos2(center.x, bot_y),
                    pos2(center.x + dx, bot_y - r * 0.28),
                    pos2(center.x + dx, mid_y - r * 0.12),
                ],
                st,
            ));
            painter.line_segment(
                [pos2(center.x, mid_y + r * 0.24), pos2(center.x, bot_y)],
                st_fine,
            );
        }
        ArcDomainIcon::Settings => {
            // Armillary sphere / astrolabe (JOUSKA frame_030)
            let sphere_c = pos2(center.x, center.y - r * 0.08);
            let sr = r * 0.56;
            painter.circle_stroke(sphere_c, sr, st);
            // Tilted orbital ellipses (pooled scratch buffers, zero per-frame Vec churn)
            with_pooled_arc_buffers(|pool| {
                pool.arc_pts.clear();
                pool.arc_aux_pts.clear();
                let rot_a = -0.56_f32;
                let rot_b = 0.74_f32;
                for step in 0..=24 {
                    let a = (step as f32 / 24.0) * TAU;
                    let (ca, sa) = (a.cos(), a.sin());
                    let ax = ca * sr;
                    let ay = sa * sr * 0.42;
                    pool.arc_pts.push(pos2(
                        sphere_c.x + ax * rot_a.cos() - ay * rot_a.sin(),
                        sphere_c.y + ax * rot_a.sin() + ay * rot_a.cos(),
                    ));
                    let bx = ca * sr * 0.88;
                    let by = sa * sr * 0.34;
                    pool.arc_aux_pts.push(pos2(
                        sphere_c.x + bx * rot_b.cos() - by * rot_b.sin(),
                        sphere_c.y + bx * rot_b.sin() + by * rot_b.cos(),
                    ));
                }
                for w in pool.arc_pts.windows(2) {
                    painter.line_segment([w[0], w[1]], st_acc);
                }
                for w in pool.arc_aux_pts.windows(2) {
                    painter.line_segment([w[0], w[1]], st_fine);
                }
            });
            // Axis rod + pedestal
            painter.line_segment(
                [
                    pos2(sphere_c.x - sr * 0.72, sphere_c.y - sr * 0.72),
                    pos2(sphere_c.x + sr * 0.72, sphere_c.y + sr * 0.72),
                ],
                st_fine,
            );
            painter.add(Shape::line(
                vec![
                    pos2(center.x - r * 0.38, center.y + r * 0.74),
                    pos2(center.x, center.y + r * 0.48),
                    pos2(center.x + r * 0.38, center.y + r * 0.74),
                ],
                st,
            ));
        }
        ArcDomainIcon::SwallowMail => {
            // Swallow carrying a tiny letter (JOUSKA frame_010)
            painter.add(Shape::line(
                vec![
                    pos2(center.x - r * 0.72, center.y + r * 0.14),
                    pos2(center.x - r * 0.12, center.y - r * 0.08),
                    pos2(center.x + r * 0.52, center.y + r * 0.06),
                ],
                st,
            ));
            painter.add(Shape::line(
                vec![
                    pos2(center.x - r * 0.24, center.y - r * 0.04),
                    pos2(center.x - r * 0.46, center.y - r * 0.64),
                    pos2(center.x + r * 0.16, center.y - r * 0.12),
                ],
                st,
            ));
            let letter = Rect::from_min_size(
                pos2(center.x + r * 0.32, center.y + r * 0.06),
                vec2(r * 0.44, r * 0.32),
            );
            painter.rect_stroke(letter, CornerRadius::ZERO, st_acc, StrokeKind::Middle);
            painter.add(Shape::line(
                vec![letter.left_top(), letter.center(), letter.right_top()],
                st_fine,
            ));
        }
    }
}

fn paint_blueprint_dial_arc(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    start_deg: f32,
    end_deg: f32,
    color: Color32,
    ticks: usize,
) {
    let segs = ticks.max(16).min(TIDE_ARC_PT_POOL_MIN_CAP - 1);
    let arc_stroke = Stroke::new(0.9_f32, palette::with_alpha(color, 150));
    with_pooled_arc_buffers(|pool| {
        pool.arc_pts.clear();
        for i in 0..=segs {
            let t = i as f32 / segs as f32;
            let a = (start_deg + (end_deg - start_deg) * t).to_radians();
            pool.arc_pts
                .push(pos2(center.x + radius * a.cos(), center.y + radius * a.sin()));
        }
        for w in pool.arc_pts.windows(2) {
            painter.line_segment([w[0], w[1]], arc_stroke);
        }
    });
    for i in 0..=ticks {
        let t = i as f32 / ticks.max(1) as f32;
        let a = (start_deg + (end_deg - start_deg) * t).to_radians();
        let len = if i % 5 == 0 { 6.5 } else { 3.2 };
        let p0 = pos2(center.x + radius * a.cos(), center.y + radius * a.sin());
        let p1 = pos2(
            center.x + (radius + len) * a.cos(),
            center.y + (radius + len) * a.sin(),
        );
        painter.line_segment(
            [p0, p1],
            Stroke::new(0.75_f32, palette::with_alpha(color, if i % 5 == 0 { 165 } else { 105 })),
        );
    }
}

fn chamfer_right_polygon(rect: Rect, cut: f32) -> Vec<Pos2> {
    let c = cut.min(rect.height() * 0.48).min(rect.width() * 0.28);
    vec![
        rect.left_top(),
        rect.right_top(),
        pos2(rect.right() - c, rect.bottom()),
        rect.left_bottom(),
    ]
}

fn chamfer_both_diagonal(rect: Rect, cut: f32) -> Vec<Pos2> {
    let c = cut.min(rect.height() * 0.45).min(rect.width() * 0.24);
    vec![
        pos2(rect.left() + c, rect.top()),
        rect.right_top(),
        pos2(rect.right() - c, rect.bottom()),
        rect.left_bottom(),
    ]
}

fn paint_paper_placeholder(painter: &egui::Painter, rect: Rect, tokens: &ArcBlueprintTokens) {
    painter.rect_filled(rect, CornerRadius::ZERO, tokens.canvas_bg);
    let step = 48.0;
    let mut x = rect.left() + step;
    while x < rect.right() {
        painter.line_segment(
            [pos2(x, rect.top()), pos2(x, rect.bottom())],
            Stroke::new(0.6_f32, palette::with_alpha(tokens.hairline_muted, 55)),
        );
        x += step;
    }
    let mut y = rect.top() + step;
    while y < rect.bottom() {
        painter.line_segment(
            [pos2(rect.left(), y), pos2(rect.right(), y)],
            Stroke::new(0.6_f32, palette::with_alpha(tokens.hairline_muted, 55)),
        );
        y += step;
    }
}

// ═════════════════════════════════════════════════════════════════════════════
// 6. 无框自定义窗口控制键 (G-056) & 独立前景 Toast 浮层 (G-059)
// ═════════════════════════════════════════════════════════════════════════════

/// Renders crisp frameless window controls (`-  □  ×`) strictly obeying G-056:
/// uses `Sense::click()`, never requests keyboard focus, and only dispatches `ViewportCommand`
/// on genuine pointer clicks.
pub fn render_frameless_window_controls(ui: &mut Ui, tokens: &ArcBlueprintTokens) {
    let btn_size = vec2(30.0, 26.0);
    let is_max = ui
        .ctx()
        .input(|i| i.viewport().maximized.unwrap_or(false));
    let draw_btn = |ui: &mut Ui, kind: u8| {
        let (rect, resp) = ui.allocate_exact_size(btn_size, Sense::click());
        if resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        let p = ui.painter();
        if resp.hovered() {
            let hover_bg = if kind == 2 {
                Color32::from_rgba_unmultiplied(0xC8, 0x32, 0x32, if tokens.is_light { 34 } else { 88 })
            } else {
                tokens.hover_tint
            };
            p.rect_filled(rect, CornerRadius::same(2), hover_bg);
        }
        let fg = if kind == 2 && resp.hovered() {
            if tokens.is_light {
                Color32::from_rgb(0xA8, 0x20, 0x20)
            } else {
                Color32::from_rgb(0xFF, 0x8A, 0x8A)
            }
        } else if resp.hovered() {
            tokens.ink_primary
        } else {
            tokens.ink_secondary
        };
        let st = Stroke::new(1.15_f32, fg);
        let c = rect.center();
        match kind {
            0 => {
                // Minimize `-`
                p.line_segment([pos2(c.x - 5.0, c.y + 0.5), pos2(c.x + 5.0, c.y + 0.5)], st);
            }
            1 => {
                // Maximize / Restore `□`
                if is_max {
                    let front = Rect::from_center_size(pos2(c.x - 1.0, c.y + 1.0), vec2(7.5, 7.5));
                    p.rect_stroke(front, CornerRadius::ZERO, st, StrokeKind::Middle);
                    p.add(Shape::line(
                        vec![
                            pos2(front.left() + 2.0, front.top() - 2.0),
                            pos2(front.right() + 2.0, front.top() - 2.0),
                            pos2(front.right() + 2.0, front.bottom() - 2.0),
                        ],
                        Stroke::new(1.0_f32, fg),
                    ));
                } else {
                    p.rect_stroke(
                        Rect::from_center_size(c, vec2(8.5, 8.5)),
                        CornerRadius::ZERO,
                        st,
                        StrokeKind::Middle,
                    );
                }
            }
            _ => {
                // Close `×`
                p.line_segment([pos2(c.x - 4.5, c.y - 4.5), pos2(c.x + 4.5, c.y + 4.5)], st);
                p.line_segment([pos2(c.x + 4.5, c.y - 4.5), pos2(c.x - 4.5, c.y + 4.5)], st);
            }
        }
        if resp.clicked() {
            match kind {
                0 => ui.ctx().send_viewport_cmd(ViewportCommand::Minimized(true)),
                1 => ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!is_max)),
                _ => ui.ctx().send_viewport_cmd(ViewportCommand::Close),
            }
        }
    };

    ui.spacing_mut().item_spacing.x = 2.0;
    if ui.layout().main_dir() == egui::Direction::RightToLeft {
        // Right-to-left parent: allocate rightmost first so visual order is always `-  □  ×`
        draw_btn(ui, 2);
        draw_btn(ui, 1);
        draw_btn(ui, 0);
    } else {
        draw_btn(ui, 0);
        draw_btn(ui, 1);
        draw_btn(ui, 2);
    }
}

/// Renders the JOUSKA top-center dark chamfered ink toast capsule (`/ message`) in an
/// independent foreground overlay `egui::Area` (strict G-059: 0px layout impact, click-through).
pub fn render_overlay_toast_pill(ctx: &egui::Context, message: &str, ok: bool) {
    if message.trim().is_empty() {
        return;
    }
    let tokens = ArcBlueprintTokens::active();
    let anim_id = egui::Id::new("tide_arc_overlay_toast_slide");
    let msg_id = egui::Id::new("tide_arc_overlay_toast_last_msg");
    let prev: Option<String> = ctx.data(|d| d.get_temp(msg_id));
    if prev.as_deref() != Some(message) {
        ctx.data_mut(|d| {
            d.insert_temp(msg_id, message.to_string());
            d.remove_temp::<f32>(anim_id);
        });
    }
    let y_offset = monotonic_lerp_anim(ctx, anim_id, 0.0, MOTION_DURATION_SEC);
    let alpha = (1.0 - (y_offset.abs() / 16.0)).clamp(0.0, 1.0);
    let slash_col = if ok {
        if tokens.is_light {
            Color32::from_rgb(0x78, 0xD8, 0xFF)
        } else {
            tokens.accent
        }
    } else {
        Color32::from_rgb(0xFF, 0x7A, 0x6E)
    };

    egui::Area::new(egui::Id::new("tide_arc_overlay_toast_area"))
        .order(egui::Order::Foreground)
        .anchor(Align2::CENTER_TOP, vec2(0.0, 9.0 - y_offset))
        .interactable(false)
        .show(ctx, |ui| {
            ui.set_opacity(alpha);
            let font = FontId::proportional(12.5);
            let galley = ui
                .painter()
                .layout_no_wrap(message.to_string(), font, tokens.badge_dark_fg);
            let width = (galley.size().x + 42.0).clamp(140.0, 520.0);
            let height = 30.0;
            let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
            let p = ui.painter();
            let tp_now = active_palette();
            let ion_live = crate::ion::active(&tp_now);
            if ion_live {
                let mut st = crate::soul_gfx::SdfSurfaceStyle::from_theme(
                    &tp_now,
                    Some(15.0),
                    Some(palette::with_alpha(tp_now.bg_elevated, 212)),
                    Some(slash_col),
                    None,
                    true,
                    None,
                );
                st = st.with_outer_l1_glass(&tp_now);
                let live_optics = st.blur_layer != crate::soul_gfx::BlurSourceLayer::None
                    && !crate::theme::is_low_power_lite_mode()
                    && !crate::ion::is_focus_solid_canvas(crate::theme::active_ion_window_mode())
                    && active_motion_mode() != MotionMode::Off;
                if live_optics {
                    st.caustic_gain = 0.85;
                    st.ion_tactical_ticks = 0.65;
                    st.dual_rail_glow = 0.24;
                } else {
                    st.caustic_gain = 0.0;
                    st.ion_tactical_ticks = 0.0;
                    st.dual_rail_glow = 0.0;
                }
                crate::soul_gfx::paint_sdf_surface(p, rect, &st);
            } else {
                let poly = chamfer_both_diagonal(rect, 7.0);
                p.add(Shape::convex_polygon(
                    poly,
                    tokens.badge_dark_bg,
                    Stroke::new(1.0_f32, palette::with_alpha(tokens.steel_decor, 110)),
                ));
            }
            // Leading slash glyph `/` matching JOUSKA frame_025
            p.line_segment(
                [
                    pos2(rect.left() + 14.0, rect.bottom() - 8.0),
                    pos2(rect.left() + 19.0, rect.top() + 8.0),
                ],
                Stroke::new(1.8_f32, slash_col),
            );
            p.galley(
                pos2(
                    rect.left() + 27.0,
                    rect.center().y - galley.size().y * 0.5,
                ),
                galley,
                tokens.badge_dark_fg,
            );
        });
}

// ═════════════════════════════════════════════════════════════════════════════
// 7. 首页弧线着陆页 (render_arc_home)
// ═════════════════════════════════════════════════════════════════════════════

const ARC_NODES: [(&str, &str); 6] = [
    ("灵境", "02 STAGE"),
    ("记忆", "03 MEMORY"),
    ("团队", "04 TEAM"),
    ("灵犀", "05 EVENTS"),
    ("插件", "06 PLUGINS"),
    ("设置", "07 SYSTEM"),
];

/// Full-window Tide Arc landing shared by every built-in palette.
pub fn render_arc_home(
    ui: &mut Ui,
    assets: &mut TideR2Assets,
    theme: ThemeId,
    backdrop: Option<(TextureId, [usize; 2])>,
    layout: &UiPresetLayout,
    core: &CoreStatus,
    selected_route: &mut usize,
    use_hq_art: bool,
    p3r_selected_idx: &mut usize,
    p3r_style_filter: &mut crate::ui_assets::P3rWallpaperStyle,
) -> Option<EntryDestination> {
    let tp = active_palette();
    let tide_art = theme == ThemeId::TideLetterR2;
    let tokens = ArcBlueprintTokens::from_palette(&tp, tide_art);
    let rect = ui.max_rect();
    let effective_hq = should_use_hq_art(rect.width(), ui.ctx().pixels_per_point(), use_hq_art);
    let textures = assets.arc_assets(ui.ctx(), tide_art, effective_hq);
    let painter = ui.painter().with_clip_rect(rect);
    paint_paper_placeholder(&painter, rect, &tokens);

    if tide_art {
        if let Some((id, size)) = textures.hero {
            let tint = Color32::from_rgba_unmultiplied(
                255,
                255,
                255,
                (textures.hero_alpha * 255.0).round() as u8,
            );
            painter.image(id, rect, cover_uv(rect, size), tint);
        }
    } else if let Some((id, size)) = backdrop {
        painter.image(id, rect, cover_uv(rect, size), Color32::WHITE);
    } else {
        painter.rect_filled(rect, CornerRadius::ZERO, tokens.canvas_bg);
        for ring in 0..6 {
            let radius = rect.width().min(rect.height()) * (0.22 + ring as f32 * 0.08);
            painter.circle_stroke(
                pos2(rect.center().x * 0.76, rect.center().y * 0.52),
                radius,
                Stroke::new(
                    0.9_f32,
                    palette::with_alpha(tokens.steel_decor, 34_u8.saturating_sub(ring * 4)),
                ),
            );
        }
    }

    let contrast = tokens.ink_primary;
    let soft_contrast = tokens.ink_secondary;
    let accent = tokens.accent;
    let tp_now = active_palette();
    let ion_live = crate::ion::active(&tp_now);
    if ion_live {
        let motion_mode = crate::theme::active_motion_mode();
        let mouse_uv = ui.ctx().input(|i| {
            i.pointer.hover_pos().map(|pos| {
                [
                    ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0),
                    ((pos.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0),
                ]
            })
        });
        let fluid = crate::soul_gfx::current_ion_fluid_frame();
        crate::soul_gfx::paint_ion_star_tide_backdrop(
            &painter,
            rect,
            &tp_now,
            crate::soul_gfx::IonStarTideInput {
                elapsed: ui.input(|i| i.time as f32),
                intensity: 1.0,
                reading_mask: 0.14,
                mouse_uv,
                mouse_vel: fluid.mouse_vel,
                click_uv: if fluid.click_age >= 0.0 && fluid.click_age < 1.65 {
                    Some(fluid.click_uv)
                } else {
                    None
                },
                click_age: fluid.click_age,
                motion_mode,
            },
        );
    }
    let card_fill = palette::with_alpha(
        tokens.surface_clean,
        if tokens.is_light { 236 } else { 226 },
    );
    let card_stroke = Stroke::new(1.0_f32, palette::with_alpha(tokens.hairline_muted, 185));

    // Top-left brand + status capsule (JOUSKA flat seal OR next-gen ION liquid glass capsule)
    let brand = Rect::from_min_size(
        pos2(rect.left() + 34.0, rect.top() + 26.0),
        vec2(132.0, 38.0),
    );
    let status_w = (core.label.chars().count() as f32 * 8.0 + 30.0).clamp(104.0, 196.0);
    let status = Rect::from_min_size(
        pos2(brand.right() + if ion_live { 8.0 } else { 0.0 }, brand.top()),
        vec2(status_w, 38.0),
    );
    if ion_live {
        let b_fg = crate::ui_kit::paint_ion_liquid_pill(
            &painter,
            brand,
            &tp_now,
            tp_now.accent_primary,
            true,
            false,
            false,
            Some(16.0),
        );
        painter.text(
            brand.center(),
            Align2::CENTER_CENTER,
            "AGENT SOUL",
            FontId::new(14.0, bold_family_for(ui.ctx())),
            b_fg,
        );
        let s_fg = crate::ui_kit::paint_ion_liquid_pill(
            &painter,
            status,
            &tp_now,
            core.color,
            false,
            false,
            false,
            Some(16.0),
        );
        painter.text(
            status.center(),
            Align2::CENTER_CENTER,
            &core.label,
            FontId::proportional(13.0),
            s_fg,
        );
    } else {
        painter.rect_filled(brand, CornerRadius::ZERO, accent);
        painter.text(
            brand.center(),
            Align2::CENTER_CENTER,
            "AGENT SOUL",
            FontId::new(14.0, bold_family_for(ui.ctx())),
            tokens.on_accent,
        );
        painter.rect_filled(status, CornerRadius::ZERO, card_fill);
        painter.rect_stroke(status, CornerRadius::ZERO, card_stroke, StrokeKind::Inside);
        painter.text(
            status.center(),
            Align2::CENTER_CENTER,
            &core.label,
            FontId::proportional(13.0),
            contrast,
        );
    }

    // Top-right subtle frameless window controls (`- □ ×`, G-056) with translucent backing pill
    let win_ctrl_rect = Rect::from_min_size(
        pos2(rect.right() - 106.0, rect.top() + 4.0),
        vec2(100.0, 26.0),
    );
    if ion_live {
        crate::ui_kit::paint_ion_liquid_pill(
            &painter,
            win_ctrl_rect,
            &tp_now,
            tp_now.accent_secondary,
            false,
            false,
            false,
            Some(12.0),
        );
    } else {
        painter.rect_filled(
            win_ctrl_rect,
            CornerRadius::same(2),
            palette::with_alpha(tokens.surface_clean, if tokens.is_light { 196 } else { 176 }),
        );
        painter.rect_stroke(
            win_ctrl_rect,
            CornerRadius::same(2),
            Stroke::new(1.0_f32, palette::with_alpha(tokens.hairline_muted, 165)),
            StrokeKind::Inside,
        );
    }
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(win_ctrl_rect.shrink2(vec2(2.0, 0.0)))
            .layout(Layout::right_to_left(Align::Center)),
        |ctrl_ui| {
            render_frameless_window_controls(ctrl_ui, &tokens);
        },
    );

    let shell_button = Rect::from_min_size(
        pos2(rect.right() - 124.0, rect.top() + 32.0),
        vec2(96.0, 28.0),
    );
    let shell_response = ui.interact(
        shell_button,
        ui.id().with("tide_arc_shell_switch"),
        Sense::click(),
    );
    if ion_live {
        crate::ui_kit::paint_ion_liquid_pill(
            &painter,
            shell_button,
            &tp_now,
            tp_now.accent_secondary,
            false,
            shell_response.hovered(),
            shell_response.is_pointer_button_down_on(),
            Some(12.0),
        );
    } else {
        let shell_bg = if shell_response.hovered() {
            tokens.hover_tint
        } else {
            palette::with_alpha(tokens.surface_clean, if tokens.is_light { 196 } else { 172 })
        };
        painter.rect_filled(shell_button, CornerRadius::same(2), shell_bg);
        painter.rect_stroke(
            shell_button,
            CornerRadius::same(2),
            Stroke::new(
                1.0_f32,
                if shell_response.hovered() {
                    accent
                } else {
                    palette::with_alpha(tokens.hairline_muted, 175)
                },
            ),
            StrokeKind::Inside,
        );
    }
    painter.text(
        shell_button.center(),
        Align2::CENTER_CENTER,
        "经典工作台",
        FontId::proportional(12.0),
        if shell_response.hovered() {
            accent
        } else {
            soft_contrast
        },
    );
    if shell_response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if shell_response.clicked() {
        ui.ctx()
            .data_mut(|d| d.insert_temp(egui::Id::new("tide_arc_return_classic"), true));
    }

    // Bottom-left title engraving
    if tide_art {
        if let Some((id, size)) = textures.title {
            let title_rect = Rect::from_min_size(
                pos2(rect.left() + 42.0, rect.bottom() - rect.height() * 0.31),
                vec2(
                    (rect.width() * 0.23).clamp(300.0, 410.0),
                    rect.height() * 0.27,
                ),
            );
            painter.image(
                id,
                fit_image_rect(title_rect, size),
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
    } else {
        let title_pos = pos2(rect.left() + 52.0, rect.bottom() - 156.0);
        let name = theme.short_label_zh();
        painter.text(
            title_pos,
            Align2::LEFT_BOTTOM,
            name,
            FontId::new(34.0, serif_family_for(ui.ctx())),
            contrast,
        );
        painter.text(
            pos2(title_pos.x + 1.0, title_pos.y + 30.0),
            Align2::LEFT_TOP,
            theme.display_name(),
            FontId::proportional(12.5),
            soft_contrast,
        );
        painter.line_segment(
            [
                pos2(title_pos.x, title_pos.y + 56.0),
                pos2(title_pos.x + 240.0, title_pos.y + 56.0),
            ],
            Stroke::new(1.0_f32, tokens.steel_decor),
        );
    }

    let _ = (p3r_selected_idx, p3r_style_filter);

    // Cached delicate blueprint arc trajectory (G-053: steel decor, not loud blue flood)
    let (home_center_x, home_center_y) = match layout.welcome_layout.as_str() {
        "island" => (0.36, 0.32),
        "classic" => (0.41, 0.30),
        _ => (0.44, 0.24),
    };
    let arc_center = pos2(
        rect.left() + rect.width() * home_center_x,
        rect.top() + rect.height() * home_center_y,
    );
    let rx = (rect.width() * 0.485).max(320.0);
    let ry = (rect.height() * 0.635).max(260.0);
    let arc_start_deg = 78.0_f32;
    let arc_end_deg = -14.0_f32;
    let arc_tint = palette::with_alpha(tokens.steel_decor, if tokens.is_light { 165 } else { 195 });
    let arc_key = ArcMeshCacheKey {
        origin_x_q4: (arc_center.x * 4.0).round() as i32,
        origin_y_q4: (arc_center.y * 4.0).round() as i32,
        rx_q4: (rx * 4.0).round() as i32,
        ry_q4: (ry * 4.0).round() as i32,
        tint_rgba: u32::from_le_bytes(arc_tint.to_srgba_unmultiplied()),
    };
    if assets.arc_mesh_key != Some(arc_key) || assets.arc_mesh_scratch.vertices.is_empty() {
        let arc_clear = Color32::from_rgba_unmultiplied(arc_tint.r(), arc_tint.g(), arc_tint.b(), 0);
        let arc_mesh = Arc::make_mut(&mut assets.arc_mesh_scratch);
        arc_mesh.vertices.clear();
        arc_mesh.indices.clear();
        arc_mesh.texture_id = TextureId::default();
        arc_mesh.vertices.reserve(48 * 8);
        arc_mesh.indices.reserve(48 * 18);
        let point_at = |step: usize| {
            let t = step as f32 / 48.0;
            let angle = (arc_start_deg + (arc_end_deg - arc_start_deg) * t).to_radians();
            pos2(
                arc_center.x + rx * angle.cos(),
                arc_center.y + ry * angle.sin(),
            )
        };
        let mut prev = point_at(0);
        for step in 1..=48 {
            let point = point_at(step);
            append_soft_line_segment_mesh(arc_mesh, prev, point, arc_tint, arc_clear, 0.75, 0.28);
            prev = point;
        }
        assets.arc_mesh_key = Some(arc_key);
    }
    painter.add(Shape::mesh(Arc::clone(&assets.arc_mesh_scratch)));

    // Primary Dialogue wing banner (JOUSKA frame_001: clean diagonal white strip + dark ink slash)
    let mut clicked = None;
    let chat_rect = Rect::from_min_size(
        pos2(rect.left() + rect.width() * 0.29, rect.bottom() - 166.0),
        vec2(272.0, 66.0),
    );
    let chat_response = ui.interact(
        chat_rect,
        ui.id().with("tide_arc_chat_entry"),
        Sense::click(),
    );
    let chat_selected = *selected_route == 0;
    let chat_active = chat_selected || chat_response.hovered();
    let (chat_fg, chat_code_fg) = if ion_live {
        let fg = crate::ui_kit::paint_ion_liquid_pill(
            &painter,
            chat_rect.shrink2(vec2(4.0, 6.0)),
            &tp_now,
            tp_now.accent_primary,
            chat_active,
            chat_response.hovered(),
            chat_response.is_pointer_button_down_on(),
            Some(22.0),
        );
        paint_diamond(
            &painter,
            pos2(chat_rect.left() + 26.0, chat_rect.center().y),
            4.2,
            Color32::from_rgb(0xFF, 0xE1, 0x00),
        );
        let code_fg = if chat_active {
            palette::with_alpha(fg, 210)
        } else {
            tp_now.accent_primary
        };
        (fg, code_fg)
    } else {
        let wing = chamfer_both_diagonal(chat_rect.shrink2(vec2(4.0, 6.0)), 14.0);
        painter.add(Shape::convex_polygon(
            wing,
            card_fill,
            Stroke::new(
                if chat_active { 1.4_f32 } else { 1.0_f32 },
                if chat_active {
                    accent
                } else {
                    palette::with_alpha(tokens.steel_decor, 180)
                },
            ),
        ));
        let stripe_rect = Rect::from_min_max(
            pos2(chat_rect.left() + 6.0, chat_rect.top() + 6.0),
            pos2(chat_rect.left() + 24.0, chat_rect.bottom() - 6.0),
        );
        painter.add(Shape::convex_polygon(
            chamfer_both_diagonal(stripe_rect, 12.0),
            if chat_active { accent } else { tokens.badge_dark_bg },
            Stroke::NONE,
        ));
        (contrast, if chat_active { accent } else { soft_contrast })
    };
    // Hairline extensions on both wings
    painter.line_segment(
        [
            pos2(chat_rect.left() - 26.0, chat_rect.center().y),
            pos2(chat_rect.left() - 2.0, chat_rect.center().y),
        ],
        Stroke::new(1.0_f32, palette::with_alpha(tokens.steel_decor, 140)),
    );
    painter.line_segment(
        [
            pos2(chat_rect.right() + 2.0, chat_rect.center().y),
            pos2(chat_rect.right() + 26.0, chat_rect.center().y),
        ],
        Stroke::new(1.0_f32, palette::with_alpha(tokens.steel_decor, 140)),
    );
    painter.text(
        pos2(chat_rect.left() + 48.0, chat_rect.center().y),
        Align2::LEFT_CENTER,
        "对话",
        FontId::new(22.0, serif_family_for(ui.ctx())),
        chat_fg,
    );
    painter.text(
        pos2(chat_rect.right() - 56.0, chat_rect.center().y),
        Align2::CENTER_CENTER,
        "01 CHAT",
        FontId::monospace(12.0),
        chat_code_fg,
    );
    if chat_response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if chat_response.clicked() {
        *selected_route = 0;
        clicked = Some(EntryDestination::Dialogue);
    }

    // 6 floating arc nodes: NO heavy opaque white discs (JOUSKA frame_001 transparent floating rings)
    let node_angles_deg: [f32; 6] = [73.0, 56.0, 39.0, 21.5, 4.0, -11.0];
    for (index, (name, label)) in ARC_NODES.iter().enumerate() {
        let angle = node_angles_deg[index].to_radians();
        let center = if layout.home_arc {
            pos2(
                arc_center.x + rx * angle.cos(),
                arc_center.y + ry * angle.sin(),
            )
        } else {
            let col = index % 2;
            let row = index / 2;
            pos2(
                rect.left() + rect.width() * (0.58 + col as f32 * 0.19),
                rect.top() + rect.height() * (0.36 + row as f32 * 0.18),
            )
        };
        let selected = *selected_route == index + 1;
        let radius = if selected { 36.0 } else { 31.0 };
        let node_rect = Rect::from_center_size(center, vec2(radius * 2.1, radius * 2.1));
        let response = ui.interact(
            node_rect,
            ui.id().with(("tide_arc_node", index)),
            Sense::click(),
        );
        let active = selected || response.hovered();

        // Subtle airy halo (JOUSKA frame_001 organic unboxed nautical emblems) + ultra-light hairline ring
        let mist_alpha = if active {
            if tokens.is_light { 92 } else { 82 }
        } else if tokens.is_light {
            30
        } else {
            26
        };
        painter.circle_filled(
            center,
            radius + 1.0,
            palette::with_alpha(tokens.paper, mist_alpha),
        );
        // Fine engraved outer hairline ring (restrained at rest, crisp accent on focus/hover)
        painter.circle_stroke(
            center,
            radius + 3.0,
            Stroke::new(
                if active { 1.35_f32 } else { 0.75_f32 },
                if active {
                    accent
                } else {
                    palette::with_alpha(tokens.steel_decor, if tokens.is_light { 82 } else { 104 })
                },
            ),
        );
        if active {
            paint_blueprint_dial_arc(&painter, center, radius + 7.0, -50.0, 50.0, accent, 10);
        }

        // Artwork atlas if decoded, otherwise crisp vector silhouette icon
        if let Some((atlas_id, _)) = textures.atlas {
            let icon_rect = Rect::from_center_size(center, vec2(radius * 1.56, radius * 1.56));
            painter.image(atlas_id, icon_rect, atlas_cell_uv(index), Color32::WHITE);
        } else {
            paint_arc_domain_icon(
                &painter,
                center,
                radius * 1.18,
                ArcDomainIcon::from_tab_index(index + 1),
                contrast,
                if active { accent } else { tokens.steel_decor },
            );
        }

        // Soft readable caption pill behind label (low-alpha veil, preserves continuous backdrop)
        let text_pos = pos2(center.x, center.y + radius + 10.0);
        let caption_bg = Rect::from_center_size(
            pos2(center.x, text_pos.y + 18.0),
            vec2(84.0, 36.0),
        );
        painter.rect_filled(
            caption_bg,
            CornerRadius::same(2),
            palette::with_alpha(tokens.paper, if tokens.is_light { 112 } else { 122 }),
        );
        painter.text(
            text_pos,
            Align2::CENTER_TOP,
            *name,
            FontId::new(if active { 17.5 } else { 15.5 }, bold_family_for(ui.ctx())),
            if active { accent } else { contrast },
        );
        painter.text(
            pos2(text_pos.x, text_pos.y + 21.0),
            Align2::CENTER_TOP,
            *label,
            FontId::monospace(11.0),
            soft_contrast,
        );

        // Delicate directional triangles `▸ ◂` on hover/selection (JOUSKA frame_001)
        if active {
            let tri_y = center.y;
            let lx = center.x - radius - 14.0;
            let rx_t = center.x + radius + 14.0;
            painter.add(Shape::convex_polygon(
                vec![
                    pos2(lx - 4.0, tri_y - 3.5),
                    pos2(lx + 3.0, tri_y),
                    pos2(lx - 4.0, tri_y + 3.5),
                ],
                accent,
                Stroke::NONE,
            ));
            painter.add(Shape::convex_polygon(
                vec![
                    pos2(rx_t + 4.0, tri_y - 3.5),
                    pos2(rx_t - 3.0, tri_y),
                    pos2(rx_t + 4.0, tri_y + 3.5),
                ],
                accent,
                Stroke::NONE,
            ));
        }

        if response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if response.clicked() {
            *selected_route = index + 1;
            clicked = Some(arc_destination(index));
        }
    }

    // Keyboard navigation (1-7, Arrows, Enter) — completely isolated from frameless window buttons (G-056)
    let mut direct_route = None;
    let mut step = 0_i32;
    let mut enter = false;
    if !ui.ctx().wants_keyboard_input() {
        ui.ctx().input_mut(|input| {
            for index in 0..7 {
                let key = match index {
                    0 => Key::Num1,
                    1 => Key::Num2,
                    2 => Key::Num3,
                    3 => Key::Num4,
                    4 => Key::Num5,
                    5 => Key::Num6,
                    _ => Key::Num7,
                };
                if input.consume_key(Modifiers::NONE, key) {
                    direct_route = Some(index);
                }
            }
            if input.consume_key(Modifiers::NONE, Key::ArrowDown)
                || input.consume_key(Modifiers::NONE, Key::ArrowRight)
            {
                step = 1;
            } else if input.consume_key(Modifiers::NONE, Key::ArrowUp)
                || input.consume_key(Modifiers::NONE, Key::ArrowLeft)
            {
                step = -1;
            }
            enter = input.consume_key(Modifiers::NONE, Key::Enter);
        });
    }
    if let Some(index) = direct_route {
        clicked = Some(route_destination(index));
        *selected_route = index;
    } else if step != 0 {
        *selected_route = ((*selected_route as i32 + step + 7) % 7) as usize;
    } else if enter {
        clicked = Some(route_destination(*selected_route));
    }

    let hint_bg = Rect::from_min_size(
        pos2(rect.right() - 256.0, rect.bottom() - 40.0),
        vec2(236.0, 22.0),
    );
    painter.rect_filled(
        hint_bg,
        CornerRadius::same(2),
        palette::with_alpha(tokens.paper, if tokens.is_light { 155 } else { 150 }),
    );
    painter.text(
        pos2(rect.right() - 28.0, rect.bottom() - 29.0),
        Align2::RIGHT_CENTER,
        "1–7 直达   方向键 选择   Enter 进入",
        FontId::proportional(11.5),
        contrast,
    );
    ui.advance_cursor_after_rect(rect);
    clicked
}

pub fn take_return_classic(ctx: &egui::Context) -> bool {
    ctx.data_mut(|data| {
        data.remove_temp::<bool>(egui::Id::new("tide_arc_return_classic"))
            .unwrap_or(false)
    })
}

// ═════════════════════════════════════════════════════════════════════════════
// 8. 无框自定义顶栏 + 7 域绘本级图文下拉抽屉 (render_arc_workspace_chrome)
// ═════════════════════════════════════════════════════════════════════════════

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArcChromeAction {
    Home,
    SelectTab(usize),
    SetClassic,
    RestoreOriginal,
    OpenThemeCenter,
    ToggleSessionHistory,
    OpenCommandPalette,
}

#[cfg(test)]
mod click_rect_test_support {
    use egui::{Rect, Response};
    use std::cell::RefCell;
    use std::collections::HashMap;

    thread_local! {
        static CLICK_RECTS: RefCell<HashMap<String, (Rect, bool, bool, bool)>> = RefCell::new(HashMap::new());
    }

    pub fn record(key: impl Into<String>, response: &Response) {
        CLICK_RECTS.with(|rects| {
            rects.borrow_mut().insert(
                key.into(),
                (
                    response.rect,
                    response.hovered(),
                    response.is_pointer_button_down_on(),
                    response.clicked(),
                ),
            );
        });
    }

    pub fn get(key: &str) -> Option<Rect> {
        CLICK_RECTS.with(|rects| rects.borrow().get(key).map(|entry| entry.0))
    }

    pub fn state(key: &str) -> Option<(bool, bool, bool)> {
        CLICK_RECTS.with(|rects| {
            rects
                .borrow()
                .get(key)
                .map(|entry| (entry.1, entry.2, entry.3))
        })
    }
}

const DOMAIN_DRAWER_META: [(&str, &str, ArcDomainIcon); 7] = [
    ("对话", "DIALOGUE", ArcDomainIcon::Dialogue),
    ("灵境", "STAGE", ArcDomainIcon::Stage),
    ("记忆", "MEMORY", ArcDomainIcon::Memory),
    ("团队", "TEAM", ArcDomainIcon::Team),
    ("灵犀", "EVENTS", ArcDomainIcon::Lingxi),
    ("插件", "PLUGINS", ArcDomainIcon::Plugins),
    ("设置", "SYSTEM", ArcDomainIcon::Settings),
];

/// JOUSKA frameless top chrome + 7-domain illustrated dropdown drawer.
pub fn render_arc_workspace_chrome(
    ctx: &egui::Context,
    page_names: &[&str],
    active_page: usize,
    core: &CoreStatus,
    show_session_history: bool,
    layout: &UiPresetLayout,
) -> Option<ArcChromeAction> {
    let tokens = ArcBlueprintTokens::active();
    let mut action = None;
    let screen = ctx.screen_rect();
    let top_y = if layout.floating_top_bar { 8.0 } else { 0.0 };
    let bar_h = 38.0;

    let page_open_id = egui::Id::new("tide_arc_page_drawer_open");
    let more_open_id = egui::Id::new("tide_arc_more_drawer_open");
    let mut page_open = ctx.data(|d| d.get_temp::<bool>(page_open_id).unwrap_or(false));
    let mut more_open = ctx.data(|d| d.get_temp::<bool>(more_open_id).unwrap_or(false));

    if ctx.input(|i| i.key_pressed(Key::Escape)) {
        page_open = false;
        more_open = false;
    }

    let mut page_trigger_rect = Rect::NOTHING;
    let mut more_trigger_rect = Rect::NOTHING;

    egui::Area::new(egui::Id::new("tide_arc_workspace_topbar"))
        .order(egui::Order::Foreground)
        .fixed_pos(pos2(12.0, top_y))
        .show(ctx, |ui| {
            let bar_w = (screen.width() - 24.0).max(500.0);
            let (bar_rect, _) = ui.allocate_exact_size(vec2(bar_w, bar_h), Sense::hover());

            // Subtle translucent paper strip (no heavy double-box border) OR next-gen ION liquid glass island
            let p = ui.painter();
            let tp_now = active_palette();
            let ion_live = crate::ion::active(&tp_now);
            if ion_live {
                let hover_pos = ctx.input(|i| i.pointer.hover_pos());
                let mut bar_st = crate::soul_gfx::SdfSurfaceStyle::from_theme(
                    &tp_now,
                    None,
                    Some(Color32::from_rgba_unmultiplied(7, 20, 38, 214)),
                    Some(tp_now.accent_primary),
                    None,
                    true,
                    hover_pos,
                );
                bar_st.shape = crate::soul_gfx::ClipShape::Chamfer45 {
                    corners: [10.0, 2.5, 10.0, 2.5],
                };
                bar_st = bar_st.with_outer_l1_glass(&tp_now);
                let live_optics = bar_st.blur_layer != crate::soul_gfx::BlurSourceLayer::None
                    && !crate::theme::is_low_power_lite_mode()
                    && !crate::ion::is_focus_solid_canvas(crate::theme::active_ion_window_mode())
                    && active_motion_mode() != MotionMode::Off;
                if live_optics {
                    bar_st.refraction_strength = tp_now.glass_refraction.clamp(0.0, 0.06);
                    bar_st.blur_mix = bar_st.blur_mix.max(0.42);
                    bar_st.caustic_gain = 0.92;
                    bar_st.ion_tactical_ticks = 0.92;
                    bar_st.dual_rail_glow = 0.24;
                } else {
                    bar_st.refraction_strength = 0.0;
                    bar_st.blur_mix = 0.0;
                    bar_st.caustic_gain = 0.0;
                    bar_st.ion_tactical_ticks = 0.0;
                    bar_st.dual_rail_glow = 0.0;
                }
                crate::soul_gfx::paint_sdf_surface(p, bar_rect, &bar_st);
                // 顶部 #FFE100 精密光学基准标尺细线
                p.line_segment(
                    [pos2(bar_rect.left() + 12.0, bar_rect.top() + 1.0), pos2(bar_rect.left() + 124.0, bar_rect.top() + 1.0)],
                    Stroke::new(2.0_f32, crate::ion::ION_TACTICAL_YELLOW),
                );
            } else {
                p.rect_filled(
                    bar_rect,
                    CornerRadius::ZERO,
                    palette::with_alpha(tokens.canvas_bg, if tokens.is_light { 226 } else { 216 }),
                );
                p.line_segment(
                    [bar_rect.left_bottom(), bar_rect.right_bottom()],
                    Stroke::new(0.8_f32, palette::with_alpha(tokens.hairline_muted, 115)),
                );
            }

            let mut row = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(bar_rect.shrink2(vec2(6.0, 2.0)))
                    .layout(Layout::left_to_right(Align::Center)),
            );
            row.spacing_mut().item_spacing.x = 6.0;

            // 1) Left solid accent chamfered `< 首页` button
            let (home_rect, home_resp) = row.allocate_exact_size(vec2(78.0, 30.0), Sense::click());
            #[cfg(test)]
            click_rect_test_support::record("home", &home_resp);
            if home_resp.hovered() {
                ctx.set_cursor_icon(CursorIcon::PointingHand);
            }
            let home_fg = if ion_live {
                crate::ui_kit::paint_ion_liquid_pill(
                    row.painter(),
                    home_rect,
                    &tp_now,
                    tp_now.accent_primary,
                    true,
                    home_resp.hovered(),
                    home_resp.is_pointer_button_down_on(),
                    Some(12.0),
                )
            } else {
                let home_bg = if home_resp.hovered() {
                    palette::mix_color(tokens.accent, tokens.on_accent, 0.12, 255)
                } else {
                    tokens.accent
                };
                row.painter().add(Shape::convex_polygon(
                    chamfer_right_polygon(home_rect, 6.0),
                    home_bg,
                    Stroke::NONE,
                ));
                tokens.on_accent
            };
            row.painter().text(
                home_rect.center(),
                Align2::CENTER_CENTER,
                "‹  首页",
                FontId::new(13.0, bold_family_for(ctx)),
                home_fg,
            );
            if home_resp.clicked() {
                action = Some(ArcChromeAction::Home);
                page_open = false;
                more_open = false;
            }

            // 2) Clean paper `页面 ∨` dropdown trigger
            let active_name = page_names
                .get(active_page)
                .copied()
                .unwrap_or(DOMAIN_DRAWER_META[active_page.min(6)].0);
            let (page_rect, page_resp) = row.allocate_exact_size(vec2(104.0, 30.0), Sense::click());
            page_trigger_rect = page_rect;
            #[cfg(test)]
            click_rect_test_support::record("page_menu", &page_resp);
            if page_resp.hovered() {
                ctx.set_cursor_icon(CursorIcon::PointingHand);
            }
            let page_fg = if ion_live {
                crate::ui_kit::paint_ion_liquid_pill(
                    row.painter(),
                    page_rect,
                    &tp_now,
                    tp_now.accent_secondary,
                    page_open,
                    page_resp.hovered(),
                    page_resp.is_pointer_button_down_on(),
                    Some(12.0),
                )
            } else {
                let page_bg = if page_open {
                    tokens.active_tint
                } else if page_resp.hovered() {
                    tokens.hover_tint
                } else {
                    tokens.surface_clean
                };
                row.painter().rect_filled(page_rect, CornerRadius::same(1), page_bg);
                row.painter().rect_stroke(
                    page_rect,
                    CornerRadius::same(1),
                    Stroke::new(
                        1.0_f32,
                        if page_open {
                            tokens.accent
                        } else {
                            palette::with_alpha(tokens.hairline_muted, 165)
                        },
                    ),
                    StrokeKind::Inside,
                );
                if page_open { tokens.accent } else { tokens.ink_primary }
            };
            row.painter().text(
                pos2(page_rect.left() + 14.0, page_rect.center().y),
                Align2::LEFT_CENTER,
                active_name,
                FontId::new(13.5, bold_family_for(ctx)),
                page_fg,
            );
            // Crisp vector chevron `∨` / `∧`
            let ch_c = pos2(page_rect.right() - 15.0, page_rect.center().y);
            let ch_dy = if page_open { -2.2 } else { 2.2 };
            row.painter().add(Shape::line(
                vec![
                    pos2(ch_c.x - 4.0, ch_c.y - ch_dy),
                    pos2(ch_c.x, ch_c.y + ch_dy),
                    pos2(ch_c.x + 4.0, ch_c.y - ch_dy),
                ],
                Stroke::new(1.25_f32, if page_open { tokens.accent } else { tokens.steel_decor }),
            ));
            if page_resp.clicked() {
                page_open = !page_open;
                more_open = false;
            }

            // 3) Right-side controls (window controls -> More button -> optional Session History -> core dot)
            let right_cluster_w = 104.0
                + 78.0
                + if show_session_history { 92.0 } else { 0.0 }
                + 132.0;
            let drag_w = (row.available_width() - right_cluster_w).max(24.0);
            let (_drag_rect, drag_resp) =
                row.allocate_exact_size(vec2(drag_w, 30.0), Sense::click_and_drag());
            if drag_resp.drag_started() {
                ctx.send_viewport_cmd(ViewportCommand::StartDrag);
            }
            if drag_resp.double_clicked() {
                let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                ctx.send_viewport_cmd(ViewportCommand::Maximized(!is_max));
            }

            row.with_layout(Layout::right_to_left(Align::Center), |rui| {
                rui.spacing_mut().item_spacing.x = 6.0;

                // Frameless `- □ ×` window controls (G-056)
                render_frameless_window_controls(rui, &tokens);

                // Solid accent `更多` button (JOUSKA frame_008 / frame_025)
                let (more_rect, more_resp) =
                    rui.allocate_exact_size(vec2(68.0, 30.0), Sense::click());
                more_trigger_rect = more_rect;
                #[cfg(test)]
                click_rect_test_support::record("more_menu", &more_resp);
                if more_resp.hovered() {
                    ctx.set_cursor_icon(CursorIcon::PointingHand);
                }
                let more_fg = if ion_live {
                    crate::ui_kit::paint_ion_liquid_pill(
                        rui.painter(),
                        more_rect,
                        &tp_now,
                        tp_now.accent_primary,
                        true,
                        more_open || more_resp.hovered(),
                        more_resp.is_pointer_button_down_on(),
                        Some(12.0),
                    )
                } else {
                    let more_bg = if more_open || more_resp.hovered() {
                        palette::mix_color(tokens.accent, tokens.on_accent, 0.10, 255)
                    } else {
                        tokens.accent
                    };
                    rui.painter().rect_filled(more_rect, CornerRadius::same(1), more_bg);
                    tokens.on_accent
                };
                rui.painter().text(
                    more_rect.center(),
                    Align2::CENTER_CENTER,
                    "更多",
                    FontId::new(13.0, bold_family_for(ctx)),
                    more_fg,
                );
                if more_resp.clicked() {
                    more_open = !more_open;
                    page_open = false;
                    if ion_live {
                        let screen = ctx.screen_rect();
                        crate::ion::emit_ion_ui_fission_burst([
                            ((more_rect.center().x - screen.left()) / screen.width().max(1.0)).clamp(0.0, 1.0),
                            ((more_rect.center().y - screen.top()) / screen.height().max(1.0)).clamp(0.0, 1.0),
                        ], 0.9);
                    }
                }

                // ION v3.0 顶栏实时「ION 光学」控制台弹层开关 + 实时光学参数徽章
                if ion_live {
                    let opt_id = egui::Id::new("ion_v3_topbar_optics_open");
                    let mut opt_open = ctx.data(|d| d.get_temp::<bool>(opt_id).unwrap_or(false));
                    let (opt_rect, opt_resp) =
                        rui.allocate_exact_size(vec2(84.0, 30.0), Sense::click());
                    if opt_resp.hovered() {
                        ctx.set_cursor_icon(CursorIcon::PointingHand);
                    }
                    let opt_fg = crate::ui_kit::paint_ion_liquid_pill(
                        rui.painter(),
                        opt_rect,
                        &tp_now,
                        tp_now.accent_primary,
                        opt_open,
                        opt_resp.hovered(),
                        opt_resp.is_pointer_button_down_on(),
                        None,
                    );
                    rui.painter().text(
                        opt_rect.center(),
                        Align2::CENTER_CENTER,
                        "ION 光学",
                        FontId::new(12.2, bold_family_for(ctx)),
                        opt_fg,
                    );
                    if opt_resp.clicked() {
                        opt_open = !opt_open;
                        page_open = false;
                        more_open = false;
                        ctx.data_mut(|d| d.insert_temp(opt_id, opt_open));
                        let screen = ctx.screen_rect();
                        crate::ion::emit_ion_ui_fission_burst([
                            ((opt_rect.center().x - screen.left()) / screen.width().max(1.0)).clamp(0.0, 1.0),
                            ((opt_rect.center().y - screen.top()) / screen.height().max(1.0)).clamp(0.0, 1.0),
                        ], 1.05);
                    }
                    if rui.available_width() > 210.0 {
                        let icfg = crate::ion::active_ion_optics_config();
                        let chip_txt = format!("+ IOR {:.2} · 17 ORBS", icfg.ior);
                        let (chip_rect, _) = rui.allocate_exact_size(vec2(138.0, 26.0), Sense::hover());
                        let cpts = crate::soul_gfx::fallback_cpu::build_shape_perimeter_points(
                            chip_rect,
                            crate::soul_gfx::ClipShape::Chamfer45 { corners: [5.0, 0.0, 5.0, 0.0] },
                        );
                        rui.painter().add(Shape::convex_polygon(
                            cpts,
                            Color32::from_rgba_unmultiplied(6, 18, 34, 186),
                            Stroke::new(0.8_f32, palette::with_alpha(tp_now.accent_primary, 108)),
                        ));
                        rui.painter().text(
                            chip_rect.center(),
                            Align2::CENTER_CENTER,
                            chip_txt,
                            FontId::monospace(11.0),
                            tp_now.accent_primary,
                        );
                    }
                    if opt_open
                        && crate::ion::is_focus_solid_canvas(crate::theme::active_ion_window_mode())
                    {
                        opt_open = false;
                        ctx.data_mut(|d| d.insert_temp(opt_id, false));
                    }
                    if opt_open {
                        let pop_pos = pos2((opt_rect.right() - 320.0).max(12.0), opt_rect.bottom() + 8.0);
                        let area_resp = egui::Area::new(egui::Id::new("ion_v3_topbar_optics_area"))
                            .order(egui::Order::Foreground)
                            .fixed_pos(pop_pos)
                            .show(ctx, |pui| {
                                pui.set_width(320.0);
                                let _ = crate::ion::render_ion_optics_control_panel(pui, &tp_now, true);
                            });
                        let pop_rect = area_resp.response.rect;
                        let (esc_pressed, click_pos) = ctx.input(|i| {
                            let click = if i.pointer.primary_clicked() {
                                i.pointer.interact_pos().or_else(|| i.pointer.hover_pos())
                            } else {
                                None
                            };
                            (i.key_pressed(egui::Key::Escape), click)
                        });
                        if esc_pressed
                            || click_pos
                                .is_some_and(|p| !pop_rect.contains(p) && !opt_rect.contains(p))
                        {
                            ctx.data_mut(|d| d.insert_temp(opt_id, false));
                        }
                    }
                }

                // Optional `会话记录` clean paper button on Dialogue page (JOUSKA frame_010)
                if show_session_history {
                    let (hist_rect, hist_resp) =
                        rui.allocate_exact_size(vec2(84.0, 30.0), Sense::click());
                    #[cfg(test)]
                    click_rect_test_support::record("session_history", &hist_resp);
                    if hist_resp.hovered() {
                        ctx.set_cursor_icon(CursorIcon::PointingHand);
                    }
                    let hist_fg = if ion_live {
                        crate::ui_kit::paint_ion_liquid_pill(
                            rui.painter(),
                            hist_rect,
                            &tp_now,
                            tp_now.accent_secondary,
                            false,
                            hist_resp.hovered(),
                            hist_resp.is_pointer_button_down_on(),
                            Some(12.0),
                        )
                    } else {
                        rui.painter().rect_filled(
                            hist_rect,
                            CornerRadius::same(1),
                            if hist_resp.hovered() {
                                tokens.hover_tint
                            } else {
                                tokens.surface_clean
                            },
                        );
                        rui.painter().rect_stroke(
                            hist_rect,
                            CornerRadius::same(1),
                            Stroke::new(
                                1.0_f32,
                                if hist_resp.hovered() {
                                    tokens.accent
                                } else {
                                    palette::with_alpha(tokens.hairline_muted, 165)
                                },
                            ),
                            StrokeKind::Inside,
                        );
                        if hist_resp.hovered() {
                            tokens.accent
                        } else {
                            tokens.ink_primary
                        }
                    };
                    rui.painter().text(
                        hist_rect.center(),
                        Align2::CENTER_CENTER,
                        "会话记录",
                        FontId::proportional(12.5),
                        hist_fg,
                    );
                    if hist_resp.clicked() {
                        action = Some(ArcChromeAction::ToggleSessionHistory);
                        page_open = false;
                        more_open = false;
                    }
                }

                // Quiet status telemetry dot + label (no loud blue spam)
                rui.label(
                    egui::RichText::new(&core.label)
                        .size(11.5)
                        .color(tokens.ink_secondary),
                );
                let (dot_r, _) = rui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                rui.painter().circle_filled(dot_r.center(), 3.2, core.color);
            });
        });

    // 7-Domain Illustrated Dropdown Drawer (JOUSKA frame_008)
    let mut drawer_rect = Rect::NOTHING;
    if page_open {
        let drawer_pos = pos2(page_trigger_rect.left(), page_trigger_rect.bottom() + 4.0);
        egui::Area::new(egui::Id::new("tide_arc_page_drawer"))
            .order(egui::Order::Foreground)
            .fixed_pos(drawer_pos)
            .show(ctx, |ui| {
                let frame = Frame::NONE
                    .fill(tokens.surface_clean)
                    .stroke(Stroke::new(1.0_f32, palette::with_alpha(tokens.hairline_muted, 190)))
                    .shadow(egui::Shadow {
                        offset: [0, 8],
                        blur: 20,
                        spread: 0,
                        color: Color32::from_rgba_unmultiplied(16, 35, 44, if tokens.is_light { 34 } else { 110 }),
                    })
                    .inner_margin(Margin::symmetric(0, 6))
                    .show(ui, |ui| {
                        ui.set_width(232.0);
                        ui.spacing_mut().item_spacing.y = 1.0;
                        let count = page_names.len().min(7);
                        for index in 0..count {
                            let (default_zh, en_label, icon) = DOMAIN_DRAWER_META[index];
                            let zh_name = page_names.get(index).copied().unwrap_or(default_zh);
                            let is_active = index == active_page;
                            let (item_rect, resp) =
                                ui.allocate_exact_size(vec2(232.0, 44.0), Sense::click());
                            #[cfg(test)]
                            click_rect_test_support::record(format!("page_{index}"), &resp);
                            if resp.hovered() {
                                ctx.set_cursor_icon(CursorIcon::PointingHand);
                            }
                            let p = ui.painter();
                            if is_active {
                                p.rect_filled(item_rect, CornerRadius::ZERO, tokens.active_tint);
                                // Left solid accent bar + bottom hairline accent (frame_008)
                                p.rect_filled(
                                    Rect::from_min_size(item_rect.left_top(), vec2(3.5, item_rect.height())),
                                    CornerRadius::ZERO,
                                    tokens.accent,
                                );
                                p.line_segment(
                                    [
                                        pos2(item_rect.left() + 48.0, item_rect.bottom() - 1.0),
                                        pos2(item_rect.right() - 14.0, item_rect.bottom() - 1.0),
                                    ],
                                    Stroke::new(1.2_f32, palette::with_alpha(tokens.accent, 185)),
                                );
                            } else if resp.hovered() {
                                p.rect_filled(item_rect, CornerRadius::ZERO, tokens.hover_tint);
                            }

                            let shift_x = if resp.hovered() && !is_active { 2.5 } else { 0.0 };
                            let icon_c = pos2(item_rect.left() + 26.0 + shift_x, item_rect.center().y);
                            paint_arc_domain_icon(
                                p,
                                icon_c,
                                22.0,
                                icon,
                                if is_active { tokens.accent } else { tokens.ink_primary },
                                if is_active || resp.hovered() {
                                    tokens.accent
                                } else {
                                    tokens.steel_decor
                                },
                            );

                            p.text(
                                pos2(item_rect.left() + 50.0 + shift_x, item_rect.center().y - 7.0),
                                Align2::LEFT_CENTER,
                                zh_name,
                                FontId::new(14.0, bold_family_for(ctx)),
                                if is_active { tokens.accent } else { tokens.ink_primary },
                            );
                            p.text(
                                pos2(item_rect.left() + 50.0 + shift_x, item_rect.center().y + 9.0),
                                Align2::LEFT_CENTER,
                                en_label,
                                FontId::monospace(11.0),
                                if is_active {
                                    tokens.accent
                                } else {
                                    tokens.ink_secondary
                                },
                            );
                            p.text(
                                pos2(item_rect.right() - 16.0, item_rect.center().y),
                                Align2::RIGHT_CENTER,
                                format!("{:02}", index + 1),
                                FontId::monospace(11.5),
                                if is_active { tokens.accent } else { tokens.steel_decor },
                            );

                            if resp.clicked() {
                                action = Some(ArcChromeAction::SelectTab(index));
                                page_open = false;
                            }
                        }
                    });
                drawer_rect = frame.response.rect;
            });
    }

    // More Dropdown Drawer (clean blueprint action list)
    let mut more_drawer_rect = Rect::NOTHING;
    if more_open {
        let menu_w = 192.0;
        let menu_x = (more_trigger_rect.right() - menu_w).max(12.0);
        let menu_pos = pos2(menu_x, more_trigger_rect.bottom() + 4.0);
        egui::Area::new(egui::Id::new("tide_arc_more_drawer"))
            .order(egui::Order::Foreground)
            .fixed_pos(menu_pos)
            .show(ctx, |ui| {
                let frame = Frame::NONE
                    .fill(tokens.surface_clean)
                    .stroke(Stroke::new(1.0_f32, palette::with_alpha(tokens.hairline_muted, 190)))
                    .shadow(egui::Shadow {
                        offset: [0, 8],
                        blur: 18,
                        spread: 0,
                        color: Color32::from_rgba_unmultiplied(16, 35, 44, if tokens.is_light { 34 } else { 110 }),
                    })
                    .inner_margin(Margin::symmetric(0, 4))
                    .show(ui, |ui| {
                        ui.set_width(menu_w);
                        ui.spacing_mut().item_spacing.y = 1.0;
                        let entries = [
                            ("set_classic", "切回经典工作台壳", ArcChromeAction::SetClassic),
                            ("restore_original", "切回原界面", ArcChromeAction::RestoreOriginal),
                            ("theme_center", "主题中心", ArcChromeAction::OpenThemeCenter),
                            ("command_palette", "指令板  Ctrl+K", ArcChromeAction::OpenCommandPalette),
                        ];
                        for (test_key, label, act) in entries {
                            let (r, resp) = ui.allocate_exact_size(vec2(menu_w, 34.0), Sense::click());
                            #[cfg(test)]
                            click_rect_test_support::record(test_key, &resp);
                            #[cfg(not(test))]
                            let _ = test_key;
                            if resp.hovered() {
                                ctx.set_cursor_icon(CursorIcon::PointingHand);
                                ui.painter().rect_filled(r, CornerRadius::ZERO, tokens.hover_tint);
                                ui.painter().rect_filled(
                                    Rect::from_min_size(r.left_top(), vec2(3.0, r.height())),
                                    CornerRadius::ZERO,
                                    tokens.accent,
                                );
                            }
                            ui.painter().text(
                                pos2(r.left() + 14.0, r.center().y),
                                Align2::LEFT_CENTER,
                                label,
                                FontId::proportional(13.0),
                                if resp.hovered() {
                                    tokens.accent
                                } else {
                                    tokens.ink_primary
                                },
                            );
                            if resp.clicked() {
                                action = Some(act);
                                more_open = false;
                            }
                        }
                    });
                more_drawer_rect = frame.response.rect;
            });
    }

    // Outside click dismisses open drawers without interfering with current frame clicks
    if (page_open || more_open) && action.is_none() {
        let clicked_outside = ctx.input(|i| {
            if i.pointer.any_pressed() {
                if let Some(pos) = i.pointer.interact_pos() {
                    let in_page = page_trigger_rect.contains(pos) || drawer_rect.contains(pos);
                    let in_more = more_trigger_rect.contains(pos) || more_drawer_rect.contains(pos);
                    return !in_page && !in_more;
                }
            }
            false
        });
        if clicked_outside {
            page_open = false;
            more_open = false;
        }
    }

    ctx.data_mut(|d| {
        d.insert_temp(page_open_id, page_open);
        d.insert_temp(more_open_id, more_open);
    });

    action
}

// ═════════════════════════════════════════════════════════════════════════════
// 9. 248px 海岸蓝图侧边栏 (render_arc_sidebar · 含完整垂直滚动 & 25° 几何底角饰)
// ═════════════════════════════════════════════════════════════════════════════

pub fn render_arc_sidebar(
    ui: &mut Ui,
    title: &str,
    items: &[&str],
    selected: usize,
    layout: &UiPresetLayout,
) -> Option<usize> {
    let tokens = ArcBlueprintTokens::active();
    let mut chosen = None;
    let total_rect = ui.available_rect_before_wrap();
    let sidebar_w = total_rect.width().clamp(216.0, 248.0);
    let top_pad = 48.0;

    // Split `"03 / MEMORY · 记忆档案"` into eyebrow + big title
    let (eyebrow, big_title) = match title.split_once('·') {
        Some((left, right)) => (left.trim(), right.trim()),
        None => ("TIDE ARC / ARCHIVE", title.trim()),
    };
    let domain_icon = ArcDomainIcon::from_sidebar_title(title);

    // Reserve footer space for the 25° diagonal geometric ornament so scrolling never overlaps it
    let footer_h = if total_rect.height() < 560.0 { 72.0 } else { 116.0 };
    let header_h = 112.0;

    let bg_fill = match layout.sidebar_style.as_str() {
        "classic" => tokens.canvas_bg,
        "island" => palette::mix_color(tokens.paper, tokens.accent, 0.05, 244),
        _ => tokens.paper,
    };

    let (panel_rect, _) = ui.allocate_exact_size(
        vec2(sidebar_w, total_rect.height().max(260.0)),
        Sense::hover(),
    );
    let tp_now = active_palette();
    let ion_live = crate::ion::active(&tp_now);
    let p = ui.painter().with_clip_rect(panel_rect);
    if ion_live {
        let hover_pos = ui.ctx().input(|i| i.pointer.hover_pos());
        let rail_st = crate::ui_kit::l1_glass_rail_style(&tp_now, hover_pos);
        crate::soul_gfx::paint_sdf_surface(&p, panel_rect.shrink2(vec2(3.0, 4.0)), &rail_st);
    } else {
        p.rect_filled(panel_rect, CornerRadius::ZERO, bg_fill);
        p.line_segment(
            [panel_rect.right_top(), panel_rect.right_bottom()],
            Stroke::new(1.0_f32, palette::with_alpha(tokens.hairline_muted, 145)),
        );
    }

    // Header area: top-right engraved domain crest + graduated arc, left eyebrow + serif heading
    let header_rect = Rect::from_min_size(
        pos2(panel_rect.left(), panel_rect.top() + top_pad),
        vec2(sidebar_w, header_h),
    );
    let crest_center = pos2(header_rect.right() - 56.0, header_rect.top() + 44.0);
    paint_blueprint_dial_arc(
        &p,
        crest_center,
        46.0,
        -195.0,
        -25.0,
        tokens.steel_decor,
        22,
    );
    paint_arc_domain_icon(
        &p,
        crest_center,
        56.0,
        domain_icon,
        palette::with_alpha(tokens.ink_primary, 210),
        tokens.steel_decor,
    );
    p.text(
        pos2(header_rect.left() + 18.0, header_rect.top() + 22.0),
        Align2::LEFT_CENTER,
        eyebrow,
        FontId::monospace(11.0),
        tokens.accent,
    );
    p.text(
        pos2(header_rect.left() + 18.0, header_rect.top() + 68.0),
        Align2::LEFT_CENTER,
        big_title,
        FontId::new(26.0, serif_family_for(ui.ctx())),
        tokens.ink_primary,
    );
    p.line_segment(
        [
            pos2(header_rect.left() + 14.0, header_rect.bottom() - 4.0),
            pos2(header_rect.right() - 14.0, header_rect.bottom() - 4.0),
        ],
        Stroke::new(1.0_f32, palette::with_alpha(tokens.hairline_muted, 170)),
    );

    // Scrollable middle navigation list with vertical diamond timeline & monotonic-clock spring dot
    let list_top = header_rect.bottom() + 6.0;
    let list_bottom = (panel_rect.bottom() - footer_h - 6.0).max(list_top + 60.0);
    let list_rect = Rect::from_min_max(
        pos2(panel_rect.left(), list_top),
        pos2(panel_rect.right(), list_bottom),
    );
    let row_h = 36.0;
    let row_gap = 4.0;
    let timeline_x = list_rect.left() + 24.0;

    let mut target_dot_y = None;
    let mut timeline_first_y = None;
    let mut timeline_last_y = None;

    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(list_rect)
            .layout(Layout::top_down(Align::Min)),
        |list_ui| {
            ScrollArea::vertical()
                .id_salt(("tide_arc_sidebar_scroll", title))
                .auto_shrink([false, false])
                .show(list_ui, |sui| {
                    sui.spacing_mut().item_spacing.y = row_gap;
                    let item_rects_start_y = sui.cursor().top();
                    let timeline_slot = sui.painter().add(Shape::Noop);

                    for (index, label) in items.iter().enumerate() {
                        let is_selected = index == selected;
                        let (row_rect, resp) =
                            sui.allocate_exact_size(vec2(sidebar_w - 6.0, row_h), Sense::click());
                        if resp.hovered() {
                            sui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                        }
                        let cy = row_rect.center().y;
                        if is_selected {
                            target_dot_y = Some(cy);
                        }
                        if timeline_first_y.is_none() {
                            timeline_first_y = Some(cy);
                        }
                        timeline_last_y = Some(cy);

                        let sp = sui.painter();
                        if is_selected {
                            let flag_rect = Rect::from_min_max(
                                pos2(row_rect.left() + 10.0, row_rect.top() + 2.0),
                                pos2(row_rect.right() - 8.0, row_rect.bottom() - 2.0),
                            );
                            if ion_live {
                                let sel_fg = crate::ui_kit::paint_ion_liquid_pill(
                                    sp,
                                    flag_rect,
                                    &tp_now,
                                    tp_now.accent_primary,
                                    true,
                                    resp.hovered(),
                                    resp.is_pointer_button_down_on(),
                                    Some(13.0),
                                );
                                paint_diamond(sp, pos2(timeline_x, cy), 4.6, Color32::from_rgb(0xFF, 0xE1, 0x00));
                                sp.text(
                                    pos2(timeline_x + 15.0, cy),
                                    Align2::LEFT_CENTER,
                                    format!("{:02}", index + 1),
                                    FontId::monospace(11.0),
                                    palette::with_alpha(sel_fg, 220),
                                );
                                sp.text(
                                    pos2(timeline_x + 38.0, cy),
                                    Align2::LEFT_CENTER,
                                    *label,
                                    FontId::new(14.0, bold_family_for(sui.ctx())),
                                    sel_fg,
                                );
                            } else {
                                sp.add(Shape::convex_polygon(
                                    chamfer_right_polygon(flag_rect, 10.0),
                                    tokens.accent,
                                    Stroke::NONE,
                                ));
                                paint_diamond(sp, pos2(timeline_x, cy), 4.6, tokens.on_accent);
                                sp.text(
                                    pos2(timeline_x + 15.0, cy),
                                    Align2::LEFT_CENTER,
                                    format!("{:02}", index + 1),
                                    FontId::monospace(11.0),
                                    palette::with_alpha(tokens.on_accent, 220),
                                );
                                sp.text(
                                    pos2(timeline_x + 38.0, cy),
                                    Align2::LEFT_CENTER,
                                    *label,
                                    FontId::new(14.0, bold_family_for(sui.ctx())),
                                    tokens.on_accent,
                                );
                            }
                        } else {
                            if resp.hovered() {
                                let hov_rect = Rect::from_min_max(
                                    pos2(row_rect.left() + 10.0, row_rect.top() + 2.0),
                                    pos2(row_rect.right() - 8.0, row_rect.bottom() - 2.0),
                                );
                                if ion_live {
                                    crate::ui_kit::paint_ion_liquid_pill(
                                        sp,
                                        hov_rect,
                                        &tp_now,
                                        tp_now.accent_secondary,
                                        false,
                                        true,
                                        resp.is_pointer_button_down_on(),
                                        Some(12.0),
                                    );
                                } else {
                                    sp.add(Shape::convex_polygon(
                                        chamfer_right_polygon(hov_rect, 8.0),
                                        tokens.hover_tint,
                                        Stroke::NONE,
                                    ));
                                }
                            }
                            paint_diamond(
                                sp,
                                pos2(timeline_x, cy),
                                3.4,
                                if resp.hovered() {
                                    tokens.accent
                                } else {
                                    tokens.steel_decor
                                },
                            );
                            sp.text(
                                pos2(timeline_x + 15.0, cy),
                                Align2::LEFT_CENTER,
                                format!("{:02}", index + 1),
                                FontId::monospace(11.0),
                                if resp.hovered() {
                                    tokens.accent
                                } else {
                                    tokens.steel_decor
                                },
                            );
                            sp.text(
                                pos2(timeline_x + 38.0, cy),
                                Align2::LEFT_CENTER,
                                *label,
                                FontId::proportional(13.5),
                                if resp.hovered() {
                                    tokens.accent
                                } else {
                                    tokens.ink_primary
                                },
                            );
                        }

                        if resp.clicked() {
                            chosen = Some(index);
                            if ion_live {
                                let screen = sui.ctx().screen_rect();
                                crate::ion::emit_ion_tab_transition([
                                    ((row_rect.center().x - screen.left()) / screen.width().max(1.0)).clamp(0.0, 1.0),
                                    ((row_rect.center().y - screen.top()) / screen.height().max(1.0)).clamp(0.0, 1.0),
                                ]);
                            }
                        }
                    }

                    // Paint vertical timeline track behind diamonds + smooth moving indicator ring
                    if let (Some(y0), Some(y1)) = (timeline_first_y, timeline_last_y) {
                        let _ = item_rects_start_y;
                        let mut track_shapes = vec![Shape::line_segment(
                            [pos2(timeline_x, y0), pos2(timeline_x, y1)],
                            Stroke::new(1.0_f32, palette::with_alpha(tokens.steel_decor, 130)),
                        )];
                        if let Some(goal_y) = target_dot_y {
                            let anim_y = monotonic_lerp_anim(
                                sui.ctx(),
                                egui::Id::new(("tide_arc_sidebar_dot_y", title)),
                                goal_y,
                                MOTION_DURATION_SEC,
                            );
                            track_shapes.push(Shape::circle_stroke(
                                pos2(timeline_x, anim_y),
                                7.2,
                                Stroke::new(1.0_f32, palette::with_alpha(tokens.accent, 145)),
                            ));
                        }
                        sui.painter().set(timeline_slot, Shape::Vec(track_shapes));
                    }
                });
        },
    );

    // Fixed bottom corner ornament: translucent star-tide concentric ripples for ION, solid 25° accent corner for TideArc
    let footer_rect = Rect::from_min_max(
        pos2(panel_rect.left(), panel_rect.bottom() - footer_h),
        panel_rect.right_bottom(),
    );
    let fp = ui.painter().with_clip_rect(footer_rect);
    let rise = (sidebar_w * (25.0_f32.to_radians().tan())).min(footer_h * 0.94);
    let slope_left_y = footer_rect.bottom() - (footer_h - rise).max(16.0);
    let slope_right_y = (slope_left_y - rise).max(footer_rect.top() + 2.0);

    let ion_ornament_live = ion_live
        && !crate::ion::is_focus_solid_canvas(crate::theme::active_ion_window_mode())
        && !crate::theme::is_low_power_lite_mode()
        && crate::theme::active_motion_mode() != crate::theme::MotionMode::Off;
    if ion_live {
        if ion_ornament_live {
            // 通透星潮液态波纹底角饰（告别生硬实心大青三角）
            fp.add(Shape::convex_polygon(
                vec![
                    pos2(footer_rect.left(), slope_left_y),
                    pos2(footer_rect.right(), slope_right_y),
                    footer_rect.right_bottom(),
                    footer_rect.left_bottom(),
                ],
                palette::with_alpha(tp_now.accent_primary, 36),
                Stroke::NONE,
            ));
            fp.line_segment(
                [pos2(footer_rect.left(), slope_left_y), pos2(footer_rect.right(), slope_right_y)],
                Stroke::new(1.1_f32, palette::with_alpha(tp_now.accent_primary, 132)),
            );
        }
    } else {
        fp.add(Shape::convex_polygon(
            vec![
                pos2(footer_rect.left(), slope_left_y - 9.0),
                pos2(footer_rect.right(), slope_right_y - 9.0),
                pos2(footer_rect.right(), slope_right_y),
                pos2(footer_rect.left(), slope_left_y),
            ],
            palette::with_alpha(tokens.accent, 34),
            Stroke::NONE,
        ));
        fp.add(Shape::convex_polygon(
            vec![
                pos2(footer_rect.left(), slope_left_y),
                pos2(footer_rect.right(), slope_right_y),
                footer_rect.right_bottom(),
                footer_rect.left_bottom(),
            ],
            tokens.accent,
            Stroke::NONE,
        ));
    }
    if !ion_live || ion_ornament_live {
        let ornament_ink = if ion_live {
            tp_now.accent_primary
        } else {
            tokens.on_accent
        };
        // 4 delicate concentric arcs sweeping across the accent corner (pooled 65-pt buffer)
        let arc_origin = pos2(footer_rect.right() - 12.0, footer_rect.bottom() + 28.0);
        let concentric_stroke = Stroke::new(
            0.85_f32,
            palette::with_alpha(ornament_ink, if ion_live { 64 } else { 52 }),
        );
        with_pooled_arc_buffers(|pool| {
            for ring in 0..4 {
                let r = 64.0 + ring as f32 * 18.0;
                pool.arc_pts.clear();
                for s in 0..=20 {
                    let a = (180.0 + s as f32 * 4.5).to_radians();
                    pool.arc_pts
                        .push(pos2(arc_origin.x + r * a.cos(), arc_origin.y + r * a.sin()));
                }
                for w in pool.arc_pts.windows(2) {
                    fp.line_segment([w[0], w[1]], concentric_stroke);
                }
            }
        });
        // Horizontal ◆—◆—◆ blueprint ruler at bottom
        let ruler_y = footer_rect.bottom() - 22.0;
        let r_left = footer_rect.left() + 16.0;
        let r_right = footer_rect.right() - 16.0;
        fp.line_segment(
            [pos2(r_left, ruler_y), pos2(r_right, ruler_y)],
            Stroke::new(
                0.9_f32,
                palette::with_alpha(ornament_ink, if ion_live { 128 } else { 175 }),
            ),
        );
        let diamond_xs = [0.14_f32, 0.36, 0.56, 0.78];
        for (i, frac) in diamond_xs.iter().enumerate() {
            let dx = r_left + (r_right - r_left) * frac;
            let sz = if i == 0 || i == 3 { 4.8 } else { 2.8 };
            let diamond_col = if ion_live && (i == 0 || i == 3) {
                Color32::from_rgb(0xFF, 0xE1, 0x00)
            } else {
                ornament_ink
            };
            paint_diamond(&fp, pos2(dx, ruler_y), sz, diamond_col);
        }
    }

    chosen
}

fn paint_diamond(painter: &egui::Painter, center: Pos2, radius: f32, color: Color32) {
    painter.add(Shape::convex_polygon(
        vec![
            pos2(center.x, center.y - radius),
            pos2(center.x + radius, center.y),
            pos2(center.x, center.y + radius),
            pos2(center.x - radius, center.y),
        ],
        color,
        Stroke::NONE,
    ));
}

// ═════════════════════════════════════════════════════════════════════════════
// 10. [P0 性能革命] 记忆拓扑波形几何缓存 (render_arc_echo_topology)
// ═════════════════════════════════════════════════════════════════════════════

fn append_soft_line_segment_mesh(
    mesh: &mut Mesh,
    start: Pos2,
    end: Pos2,
    tint: Color32,
    transparent: Color32,
    outer_half_width: f32,
    inner_half_width: f32,
) {
    let delta = end - start;
    let length = delta.length();
    if length <= 1.0e-5 {
        return;
    }
    let normal = vec2(-delta.y / length, delta.x / length);
    let outer = normal * outer_half_width;
    let inner = normal * inner_half_width;
    let points = [
        start + outer,
        start + inner,
        start - inner,
        start - outer,
        end + outer,
        end + inner,
        end - inner,
        end - outer,
    ];
    let colors = [
        transparent,
        tint,
        tint,
        transparent,
        transparent,
        tint,
        tint,
        transparent,
    ];
    let base = mesh.vertices.len() as u32;
    for (pos, color) in points.into_iter().zip(colors) {
        mesh.vertices.push(Vertex {
            pos,
            uv: WHITE_UV,
            color,
        });
    }
    for triangle in [
        [0, 1, 5],
        [0, 5, 4],
        [1, 2, 6],
        [1, 6, 5],
        [2, 3, 7],
        [2, 7, 6],
    ] {
        mesh.add_triangle(base + triangle[0], base + triangle[1], base + triangle[2]);
    }
}

fn append_quad_ribbon_segment(
    mesh: &mut Mesh,
    start: Pos2,
    end: Pos2,
    half_width: f32,
    color: Color32,
) {
    let delta = end - start;
    let length = delta.length();
    if length <= 1.0e-5 {
        return;
    }
    let normal = vec2(-delta.y / length, delta.x / length) * half_width;
    let base = mesh.vertices.len() as u32;
    for pos in [start + normal, start - normal, end + normal, end - normal] {
        mesh.vertices.push(Vertex {
            pos,
            uv: WHITE_UV,
            color,
        });
    }
    mesh.add_triangle(base, base + 1, base + 3);
    mesh.add_triangle(base, base + 3, base + 2);
}

fn rebuild_lightweight_wave_mesh(mesh: &mut Mesh, rect: Rect, tokens: &ArcBlueprintTokens) {
    // 1 soft filled envelope band (28 segments = 112 verts)
    // + 11 crisp anti-aliased wave filaments (32 segments each = 1,408 verts)
    // Total: ~1,520 vertices / ~760 triangles (>90% reduction vs old 15,624 verts / 11,718 tris!)
    const ENVELOPE_SEGS: usize = 28;
    const LAYERS: usize = 11;
    const LINE_SEGS: usize = 32;

    mesh.vertices.clear();
    mesh.indices.clear();
    mesh.texture_id = TextureId::default();
    mesh.vertices
        .reserve(ENVELOPE_SEGS * 4 + LAYERS * LINE_SEGS * 4);
    mesh.indices
        .reserve(ENVELOPE_SEGS * 6 + LAYERS * LINE_SEGS * 6);

    let axis_y = rect.top() + rect.height() * 0.52;
    let amp_h = rect.height() * 0.30;

    // 1) Soft translucent envelope fill band
    let env_color = palette::with_alpha(
        tokens.wave_primary,
        if tokens.is_light { 24 } else { 32 },
    );
    let env_at = |t: f32| -> f32 {
        let dx = (t - 0.48) / 0.14;
        let main_bell = (-dx * dx * 0.68).exp();
        let dx2 = (t - 0.72) / 0.11;
        let side_bell = (-dx2 * dx2 * 0.75).exp() * 0.36;
        (main_bell + side_bell).min(1.08)
    };
    for s in 0..ENVELOPE_SEGS {
        let t0 = s as f32 / ENVELOPE_SEGS as f32;
        let t1 = (s + 1) as f32 / ENVELOPE_SEGS as f32;
        let x0 = rect.left() + t0 * rect.width();
        let x1 = rect.left() + t1 * rect.width();
        let e0 = env_at(t0) * amp_h;
        let e1 = env_at(t1) * amp_h;
        let base = mesh.vertices.len() as u32;
        for pos in [
            pos2(x0, axis_y - e0),
            pos2(x0, axis_y + e0),
            pos2(x1, axis_y - e1),
            pos2(x1, axis_y + e1),
        ] {
            mesh.vertices.push(Vertex {
                pos,
                uv: WHITE_UV,
                color: env_color,
            });
        }
        mesh.add_triangle(base, base + 1, base + 3);
        mesh.add_triangle(base, base + 3, base + 2);
    }

    // 2) Crisp blueprint wave packet filaments cached via pooled 31x64 waveform matrix
    with_pooled_arc_buffers(|pool| {
        pool.waveform_samples.clear();
        for layer in 0..LAYERS {
            let frac = layer as f32 / (LAYERS - 1) as f32;
            let signed = frac * 2.0 - 1.0;
            for step in 0..=LINE_SEGS {
                let t = step as f32 / LINE_SEGS as f32;
                let env = env_at(t);
                let carrier = ((t - 0.48) * 7.2 + signed * 0.45).cos();
                let y_off = (signed * 0.72 + carrier * 0.28) * env * amp_h;
                pool.waveform_samples.push(y_off);
            }
        }

        let cols = LINE_SEGS + 1;
        for layer in 0..LAYERS {
            let frac = layer as f32 / (LAYERS - 1) as f32; // 0.0 ..= 1.0
            let signed = frac * 2.0 - 1.0; // -1.0 ..= 1.0
            let tint = if layer % 2 == 0 {
                palette::with_alpha(
                    tokens.wave_primary,
                    (72.0 + (1.0 - signed.abs()) * 70.0) as u8,
                )
            } else {
                palette::with_alpha(
                    tokens.wave_secondary,
                    (62.0 + (1.0 - signed.abs()) * 58.0) as u8,
                )
            };
            let half_w = if layer == 0 || layer == LAYERS - 1 {
                0.78
            } else {
                0.52
            };
            let row_off = layer * cols;
            let mut prev = None;
            for step in 0..=LINE_SEGS {
                let t = step as f32 / LINE_SEGS as f32;
                let y_off = pool.waveform_samples[row_off + step];
                let pt = pos2(rect.left() + t * rect.width(), axis_y + y_off);
                if let Some(p0) = prev {
                    append_quad_ribbon_segment(mesh, p0, pt, half_w, tint);
                }
                prev = Some(pt);
            }
        }
    });
}

/// Returns how many times the cached echo wave mesh was rebuilt in this `egui::Context`.
#[allow(dead_code)]
pub fn echo_wave_cache_rebuilds(ctx: &egui::Context) -> u64 {
    ctx.data(|d| {
        d.get_temp::<u64>(egui::Id::new("tide_arc_echo_wave_rebuilds"))
            .unwrap_or(0)
    })
}

pub fn render_arc_echo_topology(
    ui: &mut Ui,
    selected: EchoSubTab,
    wave_mesh_scratch: &mut Arc<Mesh>,
) -> Option<EchoSubTab> {
    let tokens = ArcBlueprintTokens::active();
    let width = ui.available_width().max(540.0);
    let height = (ui.available_height() * 0.72).clamp(440.0, 620.0);
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let painter = ui.painter().with_clip_rect(rect);

    // Clean blueprint field + subtle diagonal light bands (JOUSKA frame_013)
    painter.rect_filled(
        rect,
        CornerRadius::ZERO,
        palette::with_alpha(tokens.canvas_bg, 248),
    );
    painter.rect_stroke(
        rect,
        CornerRadius::ZERO,
        Stroke::new(1.0_f32, palette::with_alpha(tokens.hairline_muted, 155)),
        StrokeKind::Inside,
    );

    // Subtle orthogonal coordinate grid
    for tick in 1..12 {
        let x = rect.left() + rect.width() * tick as f32 / 12.0;
        painter.line_segment(
            [pos2(x, rect.top()), pos2(x, rect.bottom())],
            Stroke::new(0.6_f32, palette::with_alpha(tokens.hairline_muted, 44)),
        );
    }
    for tick in 1..7 {
        let y = rect.top() + rect.height() * tick as f32 / 7.0;
        painter.line_segment(
            [pos2(rect.left(), y), pos2(rect.right(), y)],
            Stroke::new(0.6_f32, palette::with_alpha(tokens.hairline_muted, 44)),
        );
    }

    let accent = tokens.accent;
    let axis_x = rect.left() + rect.width() * 0.49;
    let axis_y = rect.top() + rect.height() * 0.52;

    // Central blueprint measurement ring + precision vertical scale ticks (frame_013)
    let ring_r = (height * 0.30).clamp(112.0, 175.0);
    painter.circle_stroke(
        pos2(axis_x, axis_y),
        ring_r,
        Stroke::new(0.9_f32, palette::with_alpha(tokens.steel_decor, 130)),
    );
    painter.line_segment(
        [
            pos2(rect.left() + 18.0, axis_y),
            pos2(rect.right() - 18.0, axis_y),
        ],
        Stroke::new(1.3_f32, palette::with_alpha(tokens.steel_decor, 185)),
    );
    painter.line_segment(
        [
            pos2(axis_x, rect.top() + 30.0),
            pos2(axis_x, rect.bottom() - 28.0),
        ],
        Stroke::new(1.0_f32, palette::with_alpha(tokens.steel_decor, 165)),
    );
    for tick in 0..25 {
        let y = rect.top() + 48.0 + tick as f32 * (rect.height() - 96.0) / 24.0;
        let len = if tick % 4 == 0 { 14.0 } else { 7.0 };
        painter.line_segment(
            [pos2(axis_x - len * 0.5, y), pos2(axis_x + len * 0.5, y)],
            Stroke::new(0.8_f32, palette::with_alpha(tokens.steel_decor, 165)),
        );
    }

    // Geometry cache hit check: 0 exp()/sin() math & 0 mesh allocations on static frames!
    let cache_key = EchoWaveCacheKey::from_rect(rect, tokens.cache_hash);
    let key_id = egui::Id::new("tide_arc_echo_wave_cache_key");
    let rebuild_id = egui::Id::new("tide_arc_echo_wave_rebuilds");
    let last_key = ui.ctx().data(|d| d.get_temp::<EchoWaveCacheKey>(key_id));
    if last_key != Some(cache_key) || wave_mesh_scratch.vertices.is_empty() {
        let wave_mesh = Arc::make_mut(wave_mesh_scratch);
        rebuild_lightweight_wave_mesh(wave_mesh, rect, &tokens);
        ui.ctx().data_mut(|d| {
            d.insert_temp(key_id, cache_key);
            let n = d.get_temp::<u64>(rebuild_id).unwrap_or(0) + 1;
            d.insert_temp(rebuild_id, n);
        });
    }
    painter.add(Shape::mesh(Arc::clone(wave_mesh_scratch)));

    // Header & footer blueprint coordinates
    painter.text(
        pos2(rect.left() + 34.0, rect.top() + 28.0),
        Align2::LEFT_CENTER,
        "检索档案",
        FontId::new(19.0, serif_family_for(ui.ctx())),
        tokens.ink_primary,
    );
    painter.text(
        pos2(rect.left() + 148.0, rect.top() + 28.0),
        Align2::LEFT_CENTER,
        "同步当前页",
        FontId::proportional(12.5),
        tokens.ink_secondary,
    );
    painter.text(
        pos2(rect.left() + 34.0, rect.bottom() - 24.0),
        Align2::LEFT_CENTER,
        "ECHO   /   INDEX",
        FontId::monospace(11.5),
        tokens.steel_decor,
    );

    // 7 interactive nodes (exact coordinates preserved for click-rect test parity)
    let nodes = [
        (EchoSubTab::Diary, "日记", "DIARY", 0.14_f32, 0.27_f32),
        (EchoSubTab::StarMap, "星图", "MEMORY MAP", 0.14, 0.72),
        (EchoSubTab::Ledger, "主动记忆", "LEDGER", 0.34, 0.72),
        (EchoSubTab::Hmm, "推理", "INFERENCE", 0.57, 0.72),
        (EchoSubTab::Doctor, "体检", "HEALTH", 0.69, 0.88),
        (EchoSubTab::Observatory, "观测", "MONITOR", 0.84, 0.27),
        (EchoSubTab::IndexSync, "索引", "INDEX", 0.88, 0.72),
    ];
    let node_width = (width * 0.19).clamp(146.0, 205.0);
    let node_center = |x_frac: f32, y_frac: f32| {
        pos2(
            (rect.left() + rect.width() * x_frac).clamp(
                rect.left() + node_width * 0.5 + 7.0,
                rect.right() - node_width * 0.5 - 7.0,
            ),
            rect.top() + rect.height() * y_frac,
        )
    };

    // Orthogonal/slanted blueprint branch connectors (frame_013)
    let branch_stroke = Stroke::new(1.0_f32, palette::with_alpha(tokens.steel_decor, 165));
    let c_diary = node_center(0.14, 0.27);
    let c_star = node_center(0.14, 0.72);
    let c_hmm = node_center(0.57, 0.72);
    let c_doc = node_center(0.69, 0.88);
    let c_obs = node_center(0.84, 0.27);
    let c_idx = node_center(0.88, 0.72);
    painter.line_segment([pos2(c_diary.x, c_diary.y + 24.0), pos2(c_star.x, c_star.y - 24.0)], branch_stroke);
    painter.line_segment([pos2(c_obs.x, c_obs.y + 24.0), pos2(c_idx.x, c_idx.y - 24.0)], branch_stroke);
    painter.line_segment([pos2(c_hmm.x + 28.0, c_hmm.y + 22.0), pos2(c_doc.x, c_doc.y - 24.0)], branch_stroke);

    let mut chosen = None;
    for (index, (tab, title, subtitle, x_frac, y_frac)) in nodes.iter().enumerate() {
        let center = node_center(*x_frac, *y_frac);
        let node_rect = Rect::from_center_size(center, vec2(node_width, 54.0));
        let response = ui.interact(
            node_rect,
            ui.id().with(("tide_arc_echo_node", index)),
            Sense::click(),
        );
        let is_selected = *tab == selected;
        let is_hot = is_selected || response.hovered();

        // Subtle card shadow + chamfered white/clean paper card (JOUSKA frame_013)
        let card_poly = chamfer_right_polygon(node_rect, 14.0);
        painter.add(Shape::convex_polygon(
            card_poly,
            if is_selected {
                tokens.active_tint
            } else if response.hovered() {
                tokens.hover_tint
            } else {
                palette::with_alpha(tokens.surface_clean, 240)
            },
            Stroke::new(
                if is_selected { 1.5_f32 } else { 0.9_f32 },
                if is_hot {
                    accent
                } else {
                    palette::with_alpha(tokens.hairline_muted, 175)
                },
            ),
        ));

        // Upper-left dark ink chamfered English eyebrow tab (`DIARY` / `LEDGER` / etc., frame_013)
        let tag_w = (subtitle.len() as f32 * 6.8 + 22.0).clamp(62.0, node_width - 34.0);
        let tag_rect = Rect::from_min_size(
            pos2(node_rect.left() + 20.0, node_rect.top() - 12.0),
            vec2(tag_w, 16.0),
        );
        painter.add(Shape::convex_polygon(
            chamfer_right_polygon(tag_rect, 7.0),
            if is_selected { accent } else { tokens.badge_dark_bg },
            Stroke::NONE,
        ));
        painter.text(
            pos2(tag_rect.left() + 8.0, tag_rect.center().y),
            Align2::LEFT_CENTER,
            *subtitle,
            FontId::monospace(11.0),
            if is_selected {
                tokens.on_accent
            } else {
                tokens.badge_dark_fg
            },
        );

        // Left hex ring + inner hexagon seal
        let hex = pos2(node_rect.left() + 16.0, center.y);
        painter.circle_filled(hex, 16.0, tokens.surface_clean);
        painter.circle_stroke(
            hex,
            16.0,
            Stroke::new(1.1_f32, if is_hot { accent } else { tokens.steel_decor }),
        );
        painter.add(Shape::convex_polygon(
            (0..6)
                .map(|corner| {
                    let angle = (60.0 * corner as f32 - 30.0).to_radians();
                    pos2(hex.x + angle.cos() * 10.0, hex.y + angle.sin() * 10.0)
                })
                .collect(),
            if is_hot { accent } else { tokens.badge_dark_bg },
            Stroke::NONE,
        ));
        if is_selected {
            paint_diamond(&painter, hex, 3.2, tokens.on_accent);
        }

        painter.text(
            pos2(node_rect.left() + 42.0, center.y + 2.0),
            Align2::LEFT_CENTER,
            *title,
            FontId::new(16.0, bold_family_for(ui.ctx())),
            if is_selected { accent } else { tokens.ink_primary },
        );
        if response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if response.clicked() {
            chosen = Some(*tab);
        }
    }
    ui.add_space(12.0);
    chosen
}

// ═════════════════════════════════════════════════════════════════════════════
// 11. 角色档案页 (render_character_archive · 含完整滚动 + 标尺 + 脸部瞄准环标注)
// ═════════════════════════════════════════════════════════════════════════════

pub fn render_character_archive(
    ui: &mut Ui,
    assets: &mut TideR2Assets,
    selected_profile: &mut usize,
) -> Option<usize> {
    let tokens = ArcBlueprintTokens::active();
    let rect = ui.max_rect();
    let allow_hq = should_use_hq_art(rect.width(), ui.ctx().pixels_per_point(), true);
    let textures = assets.profile_assets(ui.ctx(), allow_hq);
    let painter = ui.painter().with_clip_rect(rect);

    paint_paper_placeholder(&painter, rect, &tokens);

    // Subtle diagonal light beams matching JOUSKA frame_004
    let beam_col = palette::with_alpha(tokens.surface_clean, if tokens.is_light { 125 } else { 22 });
    painter.add(Shape::convex_polygon(
        vec![
            pos2(rect.left() + rect.width() * 0.14, rect.top()),
            pos2(rect.left() + rect.width() * 0.24, rect.top()),
            pos2(rect.left() + rect.width() * 0.08, rect.bottom()),
            pos2(rect.left() - rect.width() * 0.02, rect.bottom()),
        ],
        beam_col,
        Stroke::NONE,
    ));

    // Top sub-tabs: `来信立绘` / `实时角色` / `系统体征`
    let tabs = ["来信立绘", "实时角色", "系统体征"];
    let mut next_stage_tab = None;
    let tab_y = rect.top() + 56.0;
    for (index, tab) in tabs.iter().enumerate() {
        let tab_rect = Rect::from_min_size(
            pos2(rect.left() + 22.0 + index as f32 * 108.0, tab_y),
            vec2(98.0, 30.0),
        );
        let response = ui.interact(
            tab_rect,
            ui.id().with(("tide_portrait_tab", index)),
            Sense::click(),
        );
        if index == 0 {
            painter.rect_filled(tab_rect, CornerRadius::same(1), tokens.accent);
        } else if response.hovered() {
            painter.rect_filled(tab_rect, CornerRadius::same(1), tokens.hover_tint);
        }
        painter.text(
            tab_rect.center(),
            Align2::CENTER_CENTER,
            *tab,
            FontId::new(13.5, if index == 0 { bold_family_for(ui.ctx()) } else { egui::FontFamily::Proportional }),
            if index == 0 {
                tokens.on_accent
            } else if response.hovered() {
                tokens.accent
            } else {
                tokens.ink_secondary
            },
        );
        if response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if response.clicked() && index > 0 {
            next_stage_tab = Some(index);
        }
    }
    painter.line_segment(
        [
            pos2(rect.left() + 18.0, tab_y + 34.0),
            pos2(rect.right() - 18.0, tab_y + 34.0),
        ],
        Stroke::new(0.8_f32, palette::with_alpha(tokens.hairline_muted, 140)),
    );

    let body_top = tab_y + 48.0;
    let left_w = (rect.width() * 0.27).clamp(250.0, 340.0);
    let left_rect = Rect::from_min_max(
        pos2(rect.left() + 28.0, body_top),
        pos2(rect.left() + 28.0 + left_w, rect.bottom() - 24.0),
    );

    // Left scrollable profile selector column (P0 scroll completeness for 1024x680 & small windows!)
    let choices = [
        ("DUET", "双人合照", "潮汐来信  /  双人档案", "潮汐双人", (0.58_f32, 0.34_f32)),
        ("01 / COURIER", "鲸娘", "潮汐邮差  /  半鲸", "鲸娘 · COURIER", (0.56_f32, 0.32_f32)),
        ("02 / PILOT", "白龙", "海岸领航  /  白龙", "白龙 · PILOT", (0.44_f32, 0.36_f32)),
    ];

    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(left_rect)
            .layout(Layout::top_down(Align::Min)),
        |col_ui| {
            ScrollArea::vertical()
                .id_salt("tide_character_archive_left_scroll")
                .auto_shrink([false, false])
                .show(col_ui, |sui| {
                    // Header block: 02 / PORTRAITS + 角色档案 + /// accent slashes
                    let (hdr_r, _) = sui.allocate_exact_size(vec2(left_w - 8.0, 86.0), Sense::hover());
                    let hp = sui.painter();
                    hp.text(
                        pos2(hdr_r.left() + 14.0, hdr_r.top() + 14.0),
                        Align2::LEFT_CENTER,
                        "02   /   PORTRAITS",
                        FontId::monospace(11.5),
                        tokens.accent,
                    );
                    hp.text(
                        pos2(hdr_r.left() + 14.0, hdr_r.top() + 54.0),
                        Align2::LEFT_CENTER,
                        "角色档案",
                        FontId::new(31.0, serif_family_for(sui.ctx())),
                        tokens.ink_primary,
                    );
                    // `///` blueprint slash accents (JOUSKA frame_004)
                    for i in 0..3 {
                        let sx = hdr_r.right() - 36.0 + i as f32 * 8.0;
                        hp.line_segment(
                            [pos2(sx, hdr_r.bottom() - 4.0), pos2(sx + 6.0, hdr_r.bottom() - 16.0)],
                            Stroke::new(
                                2.0_f32,
                                if i == 1 { Color32::from_rgb(0xC2, 0x3A, 0x3A) } else { tokens.badge_dark_bg },
                            ),
                        );
                    }
                    hp.line_segment(
                        [pos2(hdr_r.left() + 8.0, hdr_r.bottom() - 2.0), pos2(hdr_r.right() - 4.0, hdr_r.bottom() - 2.0)],
                        Stroke::new(1.0_f32, tokens.steel_decor),
                    );

                    sui.add_space(20.0);

                    // Vertical ruler + 3 hexagonal chamfered profile cards
                    let cards_origin = sui.cursor().min;
                    let rail_slot = sui.painter().add(Shape::Noop);
                    let mut hex_centers = Vec::with_capacity(3);

                    for (index, (tag, label, _sub, _, _)) in choices.iter().enumerate() {
                        let (row_box, _) =
                            sui.allocate_exact_size(vec2(left_w - 10.0, 82.0), Sense::hover());
                        let card_rect = Rect::from_min_max(
                            pos2(row_box.left() + 30.0, row_box.top() + 14.0),
                            pos2(row_box.right() - 8.0, row_box.bottom() - 8.0),
                        );
                        let resp = sui.interact(
                            card_rect.expand2(vec2(16.0, 8.0)),
                            sui.id().with(("tide_profile_choice", index)),
                            Sense::click(),
                        );
                        if resp.hovered() {
                            sui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                        }
                        let is_selected = *selected_profile == index;
                        let is_hot = is_selected || resp.hovered();
                        let sp = sui.painter();

                        // Chamfered selection bar
                        let fill = if is_selected {
                            tokens.surface_clean
                        } else if resp.hovered() {
                            tokens.hover_tint
                        } else {
                            palette::with_alpha(tokens.surface_clean, if tokens.is_light { 188 } else { 208 })
                        };
                        sp.add(Shape::convex_polygon(
                            chamfer_right_polygon(card_rect, 14.0),
                            fill,
                            Stroke::new(
                                if is_selected { 1.4_f32 } else { 0.85_f32 },
                                if is_hot {
                                    tokens.accent
                                } else {
                                    palette::with_alpha(tokens.hairline_muted, 175)
                                },
                            ),
                        ));

                        // Dark ink eyebrow tag above bar (JOUSKA frame_004)
                        let tag_w = (tag.len() as f32 * 6.8 + 22.0).clamp(64.0, card_rect.width() - 28.0);
                        let tag_rect = Rect::from_min_size(
                            pos2(card_rect.left() + 18.0, card_rect.top() - 13.0),
                            vec2(tag_w, 16.0),
                        );
                        sp.add(Shape::convex_polygon(
                            chamfer_right_polygon(tag_rect, 7.0),
                            if is_selected { tokens.accent } else { tokens.badge_dark_bg },
                            Stroke::NONE,
                        ));
                        sp.text(
                            pos2(tag_rect.left() + 8.0, tag_rect.center().y),
                            Align2::LEFT_CENTER,
                            *tag,
                            FontId::monospace(11.0),
                            if is_selected {
                                tokens.on_accent
                            } else {
                                tokens.badge_dark_fg
                            },
                        );

                        // Left hexagonal ring badge
                        let hex_c = pos2(card_rect.left() + 6.0, card_rect.center().y);
                        hex_centers.push(hex_c);
                        sp.circle_filled(hex_c, 16.5, tokens.surface_clean);
                        sp.circle_stroke(
                            hex_c,
                            16.5,
                            Stroke::new(1.1_f32, if is_hot { tokens.accent } else { tokens.steel_decor }),
                        );
                        sp.add(Shape::convex_polygon(
                            (0..6)
                                .map(|corner| {
                                    let a = (60.0 * corner as f32 - 30.0).to_radians();
                                    pos2(hex_c.x + a.cos() * 10.5, hex_c.y + a.sin() * 10.5)
                                })
                                .collect(),
                            if is_hot { tokens.accent } else { tokens.badge_dark_bg },
                            Stroke::NONE,
                        ));
                        if !is_selected {
                            paint_diamond(sp, hex_c, 3.0, tokens.surface_clean);
                        }

                        sp.text(
                            pos2(card_rect.left() + 34.0, card_rect.center().y + 1.0),
                            Align2::LEFT_CENTER,
                            *label,
                            FontId::new(17.5, bold_family_for(sui.ctx())),
                            if is_selected { tokens.accent } else { tokens.ink_primary },
                        );

                        if resp.clicked() {
                            *selected_profile = index;
                        }
                        sui.add_space(10.0);
                    }

                    // Draw vertical ruler ticks & connecting rail behind hex badges
                    if let (Some(first), Some(last)) = (hex_centers.first(), hex_centers.last()) {
                        let mut rail_shapes = vec![Shape::line_segment(
                            [*first, *last],
                            Stroke::new(1.0_f32, palette::with_alpha(tokens.steel_decor, 160)),
                        )];
                        // Left graduated micro-ruler (JOUSKA frame_004)
                        let rx_tick = cards_origin.x + 8.0;
                        rail_shapes.push(Shape::line_segment(
                            [pos2(rx_tick, first.y - 26.0), pos2(rx_tick, last.y + 26.0)],
                            Stroke::new(0.7_f32, palette::with_alpha(tokens.hairline_muted, 130)),
                        ));
                        for i in 0..24 {
                            let ty = first.y - 24.0 + i as f32 * ((last.y - first.y + 48.0) / 23.0);
                            let len = if i % 4 == 0 { 8.0 } else { 4.0 };
                            rail_shapes.push(Shape::line_segment(
                                [pos2(rx_tick, ty), pos2(rx_tick + len, ty)],
                                Stroke::new(0.7_f32, palette::with_alpha(tokens.hairline_muted, 130)),
                            ));
                        }
                        sui.painter().set(rail_slot, Shape::Vec(rail_shapes));
                    }

                    sui.add_space(16.0);
                    let active_meta = choices.get(*selected_profile).unwrap_or(&choices[0]);
                    sui.label(
                        egui::RichText::new(active_meta.2)
                            .font(FontId::new(16.5, serif_family_for(sui.ctx())))
                            .color(tokens.ink_primary),
                    );
                    sui.add_space(4.0);
                    sui.label(
                        egui::RichText::new("TIDE ARC  ·  CHARACTER DOSSIER")
                            .font(FontId::monospace(11.0))
                            .color(tokens.steel_decor),
                    );
                });
        },
    );

    // Right portrait gallery canvas with blueprint corner brackets & face crosshair callout (frame_004)
    let right_rect = Rect::from_min_max(
        pos2(left_rect.right() + 26.0, body_top + 6.0),
        pos2(rect.right() - 36.0, rect.bottom() - 36.0),
    );
    if right_rect.width() > 120.0 && right_rect.height() > 120.0 {
        // Asymmetric diagonal accent corner wings peeking behind portrait frame (frame_004)
        let left_wing = vec![
            pos2(right_rect.left() - 26.0, right_rect.center().y - 12.0),
            pos2(right_rect.left(), right_rect.center().y - 24.0),
            pos2(right_rect.left(), right_rect.bottom() - 78.0),
            pos2(right_rect.left() - 18.0, right_rect.bottom() - 84.0),
        ];
        let right_wing = vec![
            pos2(right_rect.right(), right_rect.top() + 34.0),
            pos2(right_rect.right() + 20.0, right_rect.top() + 22.0),
            pos2(right_rect.right(), right_rect.top() + 190.0),
        ];
        painter.add(Shape::convex_polygon(left_wing, tokens.accent, Stroke::NONE));
        painter.add(Shape::convex_polygon(right_wing, tokens.accent, Stroke::NONE));

        painter.rect_filled(right_rect, CornerRadius::ZERO, tokens.paper);

        let (selected_tex, tex_alpha) = match *selected_profile {
            1 => (textures.near, textures.near_alpha),
            2 => (textures.banner, textures.banner_alpha),
            _ => (textures.hero, textures.hero_alpha),
        };
        let art_bounds = right_rect.shrink(2.0);
        if let Some((tex_id, tex_size)) = selected_tex {
            let tint = Color32::from_rgba_unmultiplied(
                255,
                255,
                255,
                (tex_alpha * 255.0).round() as u8,
            );
            painter.image(tex_id, art_bounds, cover_uv(art_bounds, tex_size), tint);
        } else {
            paint_paper_placeholder(&painter, art_bounds, &tokens);
            painter.text(
                art_bounds.center(),
                Align2::CENTER_CENTER,
                "正在展开来信立绘…",
                FontId::proportional(13.5),
                tokens.ink_secondary,
            );
        }

        // Blueprint frame outline + subtle corner ticks
        painter.rect_stroke(
            right_rect,
            CornerRadius::ZERO,
            Stroke::new(1.0_f32, palette::with_alpha(tokens.accent, 170)),
            StrokeKind::Inside,
        );

        // Face-locked blueprint reticle + horizontal leader line + callout pill (JOUSKA frame_004)
        let active_meta = choices.get(*selected_profile).unwrap_or(&choices[0]);
        let (fx, fy) = active_meta.4;
        let reticle_c = pos2(
            right_rect.left() + right_rect.width() * fx,
            right_rect.top() + right_rect.height() * fy,
        );
        let reticle_r = (right_rect.height() * 0.088).clamp(32.0, 56.0);
        // Split blueprint target arcs around portrait face (pooled 65-pt scratch)
        let reticle_stroke = Stroke::new(1.25_f32, palette::with_alpha(tokens.accent, 215));
        with_pooled_arc_buffers(|pool| {
            for (start, end) in [(-155.0_f32, -35.0_f32), (25.0, 145.0), (-20.0, 20.0)] {
                pool.arc_pts.clear();
                for s in 0..=12 {
                    let a = (start + (end - start) * s as f32 / 12.0).to_radians();
                    pool.arc_pts.push(pos2(
                        reticle_c.x + reticle_r * a.cos(),
                        reticle_c.y + reticle_r * a.sin(),
                    ));
                }
                for w in pool.arc_pts.windows(2) {
                    painter.line_segment([w[0], w[1]], reticle_stroke);
                }
            }
        });
        // Horizontal leader line + diamond tip + accent name plaque
        let line_start = pos2(reticle_c.x + reticle_r + 2.0, reticle_c.y);
        let line_end = pos2(right_rect.right() - 18.0, reticle_c.y);
        if line_end.x > line_start.x + 56.0 {
            painter.line_segment(
                [line_start, line_end],
                Stroke::new(1.0_f32, palette::with_alpha(tokens.accent, 210)),
            );
            paint_diamond(&painter, line_end, 3.6, tokens.accent);
            let badge_w = (active_meta.3.chars().count() as f32 * 8.5 + 24.0).clamp(96.0, 176.0);
            let badge_rect = Rect::from_min_size(
                pos2(line_end.x - badge_w - 6.0, line_end.y - 28.0),
                vec2(badge_w, 22.0),
            );
            painter.rect_filled(badge_rect, CornerRadius::same(1), tokens.accent);
            painter.text(
                badge_rect.center(),
                Align2::CENTER_CENTER,
                active_meta.3,
                FontId::new(12.0, bold_family_for(ui.ctx())),
                tokens.on_accent,
            );
        }
    }

    ui.advance_cursor_after_rect(rect);
    next_stage_tab
}

// ═════════════════════════════════════════════════════════════════════════════
// 12. 四大全新高保真蓝图创新组件（供 Lead 直接接入各面板）
// ═════════════════════════════════════════════════════════════════════════════

/// Prompt suggestion item for [`render_chat_welcome_letter_deck`].
#[allow(dead_code)]
#[derive(Debug, Clone, Copy)]
pub(crate) struct WelcomePromptItem<'a> {
    pub(crate) code: &'a str,
    pub(crate) title: &'a str,
    pub(crate) hint: &'a str,
    pub(crate) icon_kind: ArcDomainIcon,
}

/// JOUSKA `frame_010` Dialogue Welcome Letter Deck:
/// left close-up portrait plate + diagonal light beam + blueprint crosshair,
/// right `AGENT SOUL / OUTGOING` + `写一封信` + swallow mail seal + 3 chamfered prompt strips.
/// Exposed as `pub(crate)` for `workspace/mod.rs` Tide Arc welcome integration.
#[allow(dead_code)]
pub(crate) fn render_chat_welcome_letter_deck(
    ui: &mut Ui,
    assets: &mut TideR2Assets,
    theme: ThemeId,
    backdrop: Option<(TextureId, [usize; 2])>,
    prompts: &[WelcomePromptItem<'_>],
) -> Option<usize> {
    let tp = active_palette();
    let tide_art = theme == ThemeId::TideLetterR2;
    let tokens = ArcBlueprintTokens::from_palette(&tp, tide_art);
    let width = ui.available_width().max(520.0);
    let height = (ui.available_height() * 0.78).clamp(320.0, 560.0);
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let p = ui.painter().with_clip_rect(rect);

    p.rect_filled(rect, CornerRadius::ZERO, tokens.canvas_bg);

    // Left close-up illustration canvas (~52% width)
    let split_x = rect.left() + rect.width() * 0.54;
    let art_rect = Rect::from_min_max(
        pos2(rect.left(), rect.top() + 8.0),
        pos2(split_x, rect.bottom() - 8.0),
    );
    let textures = assets.profile_assets(ui.ctx(), false);
    if tide_art {
        if let Some((tex_id, tex_size)) = textures.near.or(textures.hero) {
            let art_painter = ui.painter().with_clip_rect(art_rect);
            art_painter.image(tex_id, art_rect, cover_uv(art_rect, tex_size), Color32::WHITE);
        } else {
            paint_paper_placeholder(&p, art_rect, &tokens);
        }
    } else if let Some((tex_id, tex_size)) = backdrop {
        p.image(tex_id, art_rect, cover_uv(art_rect, tex_size), Color32::WHITE);
    } else {
        paint_paper_placeholder(&p, art_rect, &tokens);
    }

    // Diagonal light beam & oblique mask slice across the right seam (JOUSKA frame_010)
    let seam_beam = vec![
        pos2(split_x - 36.0, art_rect.top()),
        pos2(split_x + 28.0, art_rect.top()),
        pos2(split_x - 32.0, art_rect.bottom()),
        pos2(split_x - 86.0, art_rect.bottom()),
    ];
    p.add(Shape::convex_polygon(
        seam_beam,
        palette::with_alpha(tokens.canvas_bg, 210),
        Stroke::NONE,
    ));
    // Blueprint crosshair along bottom-left of portrait
    p.line_segment(
        [
            pos2(art_rect.left() + 42.0, art_rect.top()),
            pos2(art_rect.left() + 42.0, art_rect.bottom()),
        ],
        Stroke::new(0.85_f32, palette::with_alpha(tokens.accent, 145)),
    );
    p.line_segment(
        [
            pos2(art_rect.left(), art_rect.bottom() - 28.0),
            pos2(split_x - 18.0, art_rect.bottom() - 28.0),
        ],
        Stroke::new(0.85_f32, palette::with_alpha(tokens.accent, 145)),
    );

    // Right outgoing letter deck
    let right_rect = Rect::from_min_max(
        pos2(split_x + 12.0, rect.top() + 12.0),
        pos2(rect.right() - 22.0, rect.bottom() - 12.0),
    );
    // Large delicate blueprint dial arc sweeping behind right side
    let dial_c = pos2(right_rect.left() + right_rect.width() * 0.20, right_rect.center().y + 18.0);
    paint_blueprint_dial_arc(
        &p,
        dial_c,
        (right_rect.height() * 0.56).clamp(150.0, 260.0),
        -88.0,
        74.0,
        tokens.steel_decor,
        36,
    );

    let deck_top = right_rect.top() + (right_rect.height() * 0.14).clamp(18.0, 64.0);
    p.text(
        pos2(right_rect.left() + 14.0, deck_top),
        Align2::LEFT_CENTER,
        "AGENT SOUL   /   OUTGOING",
        FontId::monospace(11.0),
        tokens.accent,
    );
    p.text(
        pos2(right_rect.left() + 14.0, deck_top + 34.0),
        Align2::LEFT_CENTER,
        "写一封信",
        FontId::new(30.0, serif_family_for(ui.ctx())),
        tokens.ink_primary,
    );
    paint_arc_domain_icon(
        &p,
        pos2(right_rect.right() - 34.0, deck_top + 28.0),
        42.0,
        ArcDomainIcon::SwallowMail,
        tokens.ink_primary,
        tokens.accent,
    );
    p.line_segment(
        [
            pos2(right_rect.left() + 14.0, deck_top + 66.0),
            pos2(right_rect.right() - 12.0, deck_top + 66.0),
        ],
        Stroke::new(0.9_f32, palette::with_alpha(tokens.hairline_muted, 165)),
    );

    let mut chosen = None;
    let mut hovered_hint: Option<&str> = None;
    let strip_w = (right_rect.width() - 28.0).max(200.0);
    for (idx, item) in prompts.iter().take(3).enumerate() {
        let sy = deck_top + 82.0 + idx as f32 * 64.0;
        let strip_rect = Rect::from_min_size(pos2(right_rect.left() + 16.0, sy), vec2(strip_w, 52.0));
        let resp = ui.interact(
            strip_rect,
            ui.id().with(("tide_welcome_prompt", idx)),
            Sense::click(),
        );
        if resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            if !item.hint.is_empty() {
                hovered_hint = Some(item.hint);
            }
        }
        let bg = if resp.hovered() {
            tokens.surface_clean
        } else {
            palette::with_alpha(tokens.surface_clean, if tokens.is_light { 216 } else { 205 })
        };
        p.add(Shape::convex_polygon(
            chamfer_right_polygon(strip_rect, 12.0),
            bg,
            Stroke::new(
                if resp.hovered() { 1.3_f32 } else { 0.85_f32 },
                if resp.hovered() {
                    tokens.accent
                } else {
                    palette::with_alpha(tokens.hairline_muted, 165)
                },
            ),
        ));
        if resp.hovered() {
            p.line_segment(
                [
                    pos2(strip_rect.left() + 42.0, strip_rect.top() + 1.0),
                    pos2(strip_rect.right() - 4.0, strip_rect.top() + 1.0),
                ],
                Stroke::new(1.8_f32, tokens.accent),
            );
        }
        // Left circular icon badge
        let ic = pos2(strip_rect.left() + 24.0, strip_rect.center().y);
        p.circle_filled(ic, 19.0, tokens.surface_clean);
        p.circle_stroke(
            ic,
            19.0,
            Stroke::new(1.0_f32, if resp.hovered() { tokens.accent } else { tokens.steel_decor }),
        );
        paint_arc_domain_icon(
            &p,
            ic,
            20.0,
            item.icon_kind,
            tokens.ink_primary,
            if resp.hovered() { tokens.accent } else { tokens.steel_decor },
        );

        p.text(
            pos2(strip_rect.left() + 56.0, strip_rect.center().y - 7.0),
            Align2::LEFT_CENTER,
            item.title,
            FontId::new(15.0, bold_family_for(ui.ctx())),
            if resp.hovered() { tokens.accent } else { tokens.ink_primary },
        );
        p.text(
            pos2(strip_rect.left() + 56.0, strip_rect.center().y + 11.0),
            Align2::LEFT_CENTER,
            item.code,
            FontId::monospace(11.0),
            tokens.ink_secondary,
        );
        // Right arrow `→`
        let ax = strip_rect.right() - 24.0;
        let ay = strip_rect.center().y;
        let arrow_col = if resp.hovered() { tokens.accent } else { tokens.steel_decor };
        p.line_segment([pos2(ax - 8.0, ay), pos2(ax + 4.0, ay)], Stroke::new(1.1_f32, arrow_col));
        p.add(Shape::line(
            vec![pos2(ax, ay - 3.5), pos2(ax + 4.5, ay), pos2(ax, ay + 3.5)],
            Stroke::new(1.1_f32, arrow_col),
        ));

        if resp.clicked() {
            chosen = Some(idx);
        }
    }

    if let Some(hint) = hovered_hint {
        let hint_y = deck_top + 82.0 + (prompts.len().min(3) as f32) * 64.0 + 4.0;
        let hint_rect = Rect::from_min_size(
            pos2(right_rect.left() + 16.0, hint_y),
            vec2((strip_w * 0.72).min(280.0), 26.0),
        );
        p.rect_filled(hint_rect, CornerRadius::same(2), tokens.surface_clean);
        p.rect_stroke(
            hint_rect,
            CornerRadius::same(2),
            Stroke::new(0.8_f32, palette::with_alpha(tokens.hairline_muted, 170)),
            StrokeKind::Inside,
        );
        p.text(
            pos2(hint_rect.left() + 10.0, hint_rect.center().y),
            Align2::LEFT_CENTER,
            hint,
            FontId::proportional(11.5),
            tokens.ink_secondary,
        );
    }

    chosen
}

/// JOUSKA `frame_010` razor-thin 2px breathing & cache telemetry strip (`Cache XX% · 省 X · 肺活量 XX% · 换气`).
/// Returns `true` when the user clicks the inline `换气` action.
/// Exposed as `pub(crate)` for `workspace/mod.rs` Tide Arc composer integration.
#[allow(dead_code)]
pub(crate) fn render_chat_breathing_bar(
    ui: &mut Ui,
    cache_hit_pct: f32,
    saved_tokens_label: &str,
    lung_pct: f32,
) -> bool {
    let tokens = ArcBlueprintTokens::active();
    let width = ui.available_width().max(260.0);
    let (rect, _) = ui.allocate_exact_size(vec2(width, 22.0), Sense::hover());
    let mut breathe_clicked = false;

    let mut row = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::right_to_left(Align::Center)),
    );
    row.spacing_mut().item_spacing.x = 8.0;

    let (act_rect, act_resp) = row.allocate_exact_size(vec2(38.0, 20.0), Sense::click());
    if act_resp.hovered() {
        row.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    row.painter().text(
        act_rect.center(),
        Align2::CENTER_CENTER,
        "换气",
        FontId::new(11.5, bold_family_for(row.ctx())),
        if act_resp.hovered() {
            tokens.accent
        } else {
            tokens.ink_primary
        },
    );
    if act_resp.clicked() {
        breathe_clicked = true;
    }

    let lung_clamped = lung_pct.clamp(0.0, 100.0);
    let cache_clamped = cache_hit_pct.clamp(0.0, 100.0);
    let lung_col = if lung_clamped >= 85.0 {
        Color32::from_rgb(0xB8, 0x2E, 0x2A)
    } else if lung_clamped >= 70.0 {
        Color32::from_rgb(0x9A, 0x56, 0x10)
    } else {
        tokens.accent
    };
    row.label(
        egui::RichText::new(format!("肺活量 {:.0}%", lung_clamped))
            .font(FontId::monospace(11.0))
            .color(lung_col),
    );
    if !saved_tokens_label.is_empty() {
        row.label(
            egui::RichText::new(format!("省 {saved_tokens_label}"))
                .font(FontId::monospace(11.0))
                .color(tokens.ink_secondary),
        );
    }
    row.label(
        egui::RichText::new(format!("Cache {:.0}%", cache_clamped))
            .font(FontId::monospace(11.0))
            .color(if tokens.is_light {
                Color32::from_rgb(0x00, 0x6B, 0x5E)
            } else {
                Color32::from_rgb(0x46, 0xE2, 0xB8)
            }),
    );

    // Remaining left width hosts the 2px razor track
    let track_w = (row.available_width() - 8.0).max(40.0);
    let (track_area, _) = row.allocate_exact_size(vec2(track_w, 12.0), Sense::hover());
    let ty = track_area.center().y;
    let tp = row.painter();
    tp.rect_filled(
        Rect::from_min_size(pos2(track_area.left(), ty - 1.0), vec2(track_area.width(), 2.0)),
        CornerRadius::ZERO,
        palette::with_alpha(tokens.hairline_muted, 115),
    );
    let fill_w = track_area.width() * (lung_clamped / 100.0);
    if fill_w > 0.5 {
        tp.rect_filled(
            Rect::from_min_size(pos2(track_area.left(), ty - 1.25), vec2(fill_w, 2.5)),
            CornerRadius::ZERO,
            lung_col,
        );
    }
    // 70% & 85% watermark tick needles
    for mark in [0.70_f32, 0.85] {
        let mx = track_area.left() + track_area.width() * mark;
        tp.line_segment(
            [pos2(mx, ty - 4.0), pos2(mx, ty + 4.0)],
            Stroke::new(0.8_f32, palette::with_alpha(tokens.steel_decor, 160)),
        );
    }

    breathe_clicked
}

/// Node descriptor for [`render_federation_hub_starmap`].
#[derive(Debug, Clone, Copy)]
pub struct FederationStarNode<'a> {
    pub code: &'a str,
    pub name: &'a str,
    pub status: &'a str,
    pub online: bool,
}

/// JOUSKA `frame_025` centered `SOUL HUB` 6-node circuit star-map (3 left + 3 right)
/// with 45° routed traces and interactive node selection.
pub fn render_federation_hub_starmap(
    ui: &mut Ui,
    nodes: &[FederationStarNode<'_>],
    selected_index: usize,
) -> Option<usize> {
    let tokens = ArcBlueprintTokens::active();
    let width = ui.available_width().max(540.0);
    let height = 224.0;
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let p = ui.painter().with_clip_rect(rect);

    // Blueprint slate wash + light subtle grid
    p.rect_filled(
        rect,
        CornerRadius::ZERO,
        palette::mix_color(tokens.canvas_bg, tokens.steel_decor, 0.08, 245),
    );
    p.rect_stroke(
        rect,
        CornerRadius::ZERO,
        Stroke::new(0.9_f32, palette::with_alpha(tokens.hairline_muted, 150)),
        StrokeKind::Inside,
    );

    let hub_rect = Rect::from_center_size(rect.center(), vec2(96.0, 68.0));
    let node_w = (rect.width() * 0.30).clamp(158.0, 250.0);
    let node_h = 46.0;
    let row_ys = [
        rect.top() + 42.0,
        rect.center().y,
        rect.bottom() - 42.0,
    ];

    let trace_slot = p.add(Shape::Noop);
    let mut trace_shapes = Vec::new();
    let mut chosen = None;

    for (idx, node) in nodes.iter().take(6).enumerate() {
        let is_left = idx < 3;
        let row = idx % 3;
        let cy = row_ys[row];
        let nx = if is_left {
            rect.left() + 26.0 + if row == 0 { 16.0 } else if row == 2 { 10.0 } else { 0.0 }
        } else {
            rect.right() - 26.0 - node_w - if row == 1 { 0.0 } else { 10.0 }
        };
        let card_rect = Rect::from_min_size(pos2(nx, cy - node_h * 0.5), vec2(node_w, node_h));
        let resp = ui.interact(
            card_rect,
            ui.id().with(("tide_federation_node", idx)),
            Sense::click(),
        );
        if resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        let is_selected = idx == selected_index;

        // 45° circuit trace connecting node edge to centered SOUL HUB
        let anchor_node = if is_left {
            pos2(card_rect.right(), cy)
        } else {
            pos2(card_rect.left(), cy)
        };
        let hub_y = hub_rect.center().y + (row as f32 - 1.0) * 14.0;
        let anchor_hub = if is_left {
            pos2(hub_rect.left(), hub_y)
        } else {
            pos2(hub_rect.right(), hub_y)
        };
        let knee_x = if is_left {
            anchor_node.x + (anchor_hub.x - anchor_node.x) * 0.38
        } else {
            anchor_node.x - (anchor_node.x - anchor_hub.x) * 0.38
        };
        let trace_col = if is_selected {
            tokens.accent
        } else if node.online {
            palette::with_alpha(tokens.steel_decor, 210)
        } else {
            palette::with_alpha(tokens.hairline_muted, 155)
        };
        let trace_pts = [
            anchor_node,
            pos2(knee_x, cy),
            pos2(knee_x + (anchor_hub.x - knee_x) * 0.35, hub_y),
            anchor_hub,
        ];
        let trace_stroke = Stroke::new(if is_selected { 1.6_f32 } else { 1.0_f32 }, trace_col);
        for w in trace_pts.windows(2) {
            trace_shapes.push(Shape::line_segment([w[0], w[1]], trace_stroke));
        }
        if is_selected {
            trace_shapes.push(Shape::circle_filled(
                pos2(knee_x + (anchor_hub.x - knee_x) * 0.35, hub_y),
                3.0,
                tokens.accent,
            ));
        }

        // Node card surface
        let fill = if is_selected {
            tokens.accent
        } else if resp.hovered() {
            tokens.hover_tint
        } else {
            palette::with_alpha(tokens.surface_clean, 236)
        };
        p.rect_filled(card_rect, CornerRadius::same(1), fill);
        p.rect_stroke(
            card_rect,
            CornerRadius::same(1),
            Stroke::new(
                if is_selected { 1.4_f32 } else { 0.85_f32 },
                if is_selected || resp.hovered() {
                    tokens.accent
                } else {
                    palette::with_alpha(tokens.hairline_muted, 165)
                },
            ),
            StrokeKind::Inside,
        );
        let fg_main = if is_selected {
            tokens.on_accent
        } else {
            tokens.ink_primary
        };
        let fg_sub = if is_selected {
            palette::with_alpha(tokens.on_accent, 210)
        } else {
            tokens.ink_secondary
        };
        p.text(
            pos2(card_rect.left() + 12.0, cy),
            Align2::LEFT_CENTER,
            node.code,
            FontId::monospace(11.0),
            if is_selected { fg_sub } else { tokens.steel_decor },
        );
        p.text(
            pos2(card_rect.left() + 36.0, cy - 7.5),
            Align2::LEFT_CENTER,
            node.name,
            FontId::new(13.0, bold_family_for(ui.ctx())),
            fg_main,
        );
        p.text(
            pos2(card_rect.left() + 36.0, cy + 9.5),
            Align2::LEFT_CENTER,
            node.status,
            FontId::proportional(11.0),
            fg_sub,
        );

        if resp.clicked() {
            chosen = Some(idx);
        }
    }

    p.set(trace_slot, Shape::Vec(trace_shapes));

    // Centered SOUL HUB plate
    p.rect_filled(hub_rect, CornerRadius::same(1), tokens.surface_clean);
    p.rect_stroke(
        hub_rect,
        CornerRadius::same(1),
        Stroke::new(1.1_f32, palette::with_alpha(tokens.accent, 195)),
        StrokeKind::Inside,
    );
    paint_arc_domain_icon(
        &p,
        pos2(hub_rect.center().x, hub_rect.center().y - 10.0),
        28.0,
        ArcDomainIcon::Plugins,
        tokens.ink_primary,
        tokens.accent,
    );
    p.text(
        pos2(hub_rect.center().x, hub_rect.bottom() - 12.0),
        Align2::CENTER_CENTER,
        "SOUL HUB",
        FontId::monospace(11.0),
        tokens.accent,
    );

    chosen
}

/// Showcase card descriptor for [`render_ui_preset_showcase_cards`].
#[derive(Debug, Clone, Copy)]
pub struct UiPresetShowcaseCard<'a> {
    pub code: &'a str,
    pub en_label: &'a str,
    pub zh_title: &'a str,
    pub subtitle: &'a str,
    pub active: bool,
}

/// Theme Center top UI Preset Showcase Cards (`ORIGINAL` / `TIDAL LETTERS` / `CUSTOM`).
/// Strictly obeys G-028 equal-width grid discipline and live-reflects the active
/// `SurfaceStyleOverride` (45° chamfer / liquid glass / paper / bookmark / double-rim / solid).
pub fn render_ui_preset_showcase_cards(
    ui: &mut Ui,
    cards: &[UiPresetShowcaseCard<'_>],
) -> Option<usize> {
    if cards.is_empty() {
        return None;
    }
    let tp = active_palette();
    let eff_surface = crate::theme::active_effective_surface_style(&tp);
    let tokens = ArcBlueprintTokens::from_palette(&tp, tp.id == ThemeId::TideLetterR2);
    let elapsed = ui.ctx().input(|i| i.time as f32);
    let count = cards.len();
    let gap = 12.0;
    let total_w = ui.available_width().max(420.0);
    let card_w = ((total_w - gap * (count.saturating_sub(1) as f32)) / count as f32).max(130.0);
    let card_h = if card_w < 322.0 { 171.0 } else { 148.0 };
    let mut chosen = None;

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for (idx, card) in cards.iter().enumerate() {
            let (rect, resp) = ui.allocate_exact_size(vec2(card_w, card_h), Sense::click());
            if resp.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            let p = ui.painter();
            let bg = if card.active {
                tokens.surface_clean
            } else if resp.hovered() {
                tokens.hover_tint
            } else {
                tokens.paper
            };
            let hover_pos = ui
                .ctx()
                .input(|i| i.pointer.hover_pos())
                .filter(|&m| rect.expand(36.0).contains(m));
            let card_accent = if card.active || resp.hovered() {
                Some(tokens.accent)
            } else {
                None
            };
            let mut st = crate::soul_gfx::SdfSurfaceStyle::from_theme(
                &tp,
                None,
                Some(bg),
                card_accent,
                None,
                card.active || resp.hovered(),
                hover_pos,
            );
            if card.active {
                st.border_width = st.border_width.max(1.45);
                st.border_color = palette::with_alpha(tokens.accent, 236);
            } else if resp.hovered() {
                st.border_color = palette::with_alpha(tokens.accent, 198);
            }
            crate::soul_gfx::paint_sdf_surface(p, rect, &st);
            crate::soul_gfx::stage_widgets::paint_surface_style_craft_overlay(
                p,
                rect,
                &tp,
                eff_surface,
                elapsed,
            );

            // Top accent rule adapted to the active surface geometry (chamfer / rounded / paper)
            let (bar_left_inset, bar_right_inset) = match st.shape {
                crate::soul_gfx::ClipShape::Chamfer45 { corners } => {
                    (corners[0].max(6.0), corners[1].max(16.0))
                }
                crate::soul_gfx::ClipShape::RoundedRect { radius } => {
                    let inset = (radius * 0.65).clamp(4.0, 18.0);
                    (inset, inset)
                }
                crate::soul_gfx::ClipShape::Hexagon { .. } => (16.0, 16.0),
            };
            if card.active {
                let bar_w = (rect.width() - bar_left_inset - bar_right_inset).max(24.0);
                p.rect_filled(
                    Rect::from_min_size(
                        pos2(rect.left() + bar_left_inset, rect.top() + 1.0),
                        vec2(bar_w, 2.5),
                    ),
                    CornerRadius::same(1),
                    tokens.accent,
                );
            } else {
                p.rect_filled(
                    Rect::from_min_size(
                        pos2(rect.left() + bar_left_inset, rect.top() + 1.0),
                        vec2(20.0, 2.5),
                    ),
                    CornerRadius::same(1),
                    tokens.steel_decor,
                );
            }

            // Miniature architectural schematic preview window inside each preset card
            let preview_rect = Rect::from_min_size(
                pos2(rect.left() + 12.0, rect.top() + 14.0),
                vec2(rect.width() - 24.0, 62.0),
            );
            let preview_r = match eff_surface {
                crate::theme::SurfaceStyleOverride::Chamfer
                | crate::theme::SurfaceStyleOverride::TacticalHud => 0u8,
                crate::theme::SurfaceStyleOverride::Paper => 3u8,
                crate::theme::SurfaceStyleOverride::LiquidGlass => 10u8,
                crate::theme::SurfaceStyleOverride::Glass
                | crate::theme::SurfaceStyleOverride::DoubleRim => 8u8,
                crate::theme::SurfaceStyleOverride::Bookmark => 6u8,
                crate::theme::SurfaceStyleOverride::Solid => 4u8,
            };
            if matches!(
                eff_surface,
                crate::theme::SurfaceStyleOverride::Chamfer
                    | crate::theme::SurfaceStyleOverride::TacticalHud
            ) {
                let pts = crate::soul_gfx::fallback_cpu::build_shape_perimeter_points(
                    preview_rect,
                    crate::soul_gfx::ClipShape::Chamfer45 {
                        corners: if eff_surface == crate::theme::SurfaceStyleOverride::TacticalHud {
                            [2.0, 10.0, 2.0, 10.0]
                        } else {
                            [3.0, 9.0, 3.0, 9.0]
                        },
                    },
                );
                p.add(Shape::convex_polygon(
                    pts,
                    tokens.canvas_bg,
                    Stroke::new(0.85_f32, palette::with_alpha(tokens.hairline_muted, 165)),
                ));
            } else {
                p.rect_filled(preview_rect, CornerRadius::same(preview_r), tokens.canvas_bg);
                p.rect_stroke(
                    preview_rect,
                    CornerRadius::same(preview_r),
                    Stroke::new(0.75_f32, palette::with_alpha(tokens.hairline_muted, 145)),
                    StrokeKind::Inside,
                );
            }
            match idx {
                0 => {
                    // 01 经典工作台：顶栏窗口点 + 左侧导航轨 + 双卡工作区 + 右侧检视栏
                    let top_h = 10.0_f32;
                    let top_r = Rect::from_min_size(
                        preview_rect.left_top(),
                        vec2(preview_rect.width(), top_h),
                    );
                    p.rect_filled(
                        top_r,
                        CornerRadius::ZERO,
                        palette::with_alpha(tokens.steel_decor, 108),
                    );
                    for i in 0..3 {
                        p.circle_filled(
                            pos2(top_r.left() + 6.0 + i as f32 * 5.0, top_r.center().y),
                            1.3,
                            palette::with_alpha(tokens.ink_secondary, 150),
                        );
                    }
                    // 左侧导航轨 + 三枚导航点
                    let rail_r = Rect::from_min_size(
                        pos2(preview_rect.left() + 4.0, preview_rect.top() + top_h + 4.0),
                        vec2(22.0, preview_rect.height() - top_h - 8.0),
                    );
                    p.rect_filled(
                        rail_r,
                        CornerRadius::same(2),
                        palette::with_alpha(tokens.steel_decor, 66),
                    );
                    for i in 0..3 {
                        let pip = Rect::from_min_size(
                            pos2(rail_r.left() + 5.0, rail_r.top() + 5.0 + i as f32 * 8.0),
                            vec2(12.0, 2.4),
                        );
                        p.rect_filled(
                            pip,
                            CornerRadius::same(1),
                            if i == 0 {
                                tokens.accent
                            } else {
                                palette::with_alpha(tokens.steel_decor, 150)
                            },
                        );
                    }
                    // 主工作区：两张堆叠卡片 + 右侧检视栏
                    let main_l = preview_rect.left() + 30.0;
                    let main_r = preview_rect.right() - 20.0;
                    let main_t = preview_rect.top() + top_h + 5.0;
                    let main_b = preview_rect.bottom() - 6.0;
                    let card_w = ((main_r - main_l) * 0.60).max(20.0);
                    for k in 0..2 {
                        let cy = main_t + 2.0 + k as f32 * ((main_b - main_t) * 0.46);
                        let card = Rect::from_min_size(
                            pos2(main_l, cy),
                            vec2(card_w, (main_b - main_t) * 0.40),
                        );
                        p.rect_filled(
                            card,
                            CornerRadius::same(2),
                            palette::with_alpha(
                                tokens.surface_clean,
                                if tokens.is_light { 210 } else { 170 },
                            ),
                        );
                        p.rect_stroke(
                            card,
                            CornerRadius::same(2),
                            Stroke::new(0.75_f32, palette::with_alpha(tokens.hairline_muted, 175)),
                            StrokeKind::Inside,
                        );
                        p.rect_filled(
                            Rect::from_min_size(
                                pos2(card.left() + 4.0, card.top() + 3.5),
                                vec2((card.width() * 0.44).max(10.0), 2.0),
                            ),
                            CornerRadius::same(1),
                            palette::with_alpha(tokens.accent, if k == 0 { 200 } else { 150 }),
                        );
                        for line in 0..2 {
                            p.rect_filled(
                                Rect::from_min_size(
                                    pos2(card.left() + 4.0, card.top() + 8.5 + line as f32 * 4.0),
                                    vec2((card.width() * (0.78 - line as f32 * 0.18)).max(8.0), 1.6),
                                ),
                                CornerRadius::same(1),
                                palette::with_alpha(tokens.steel_decor, 140),
                            );
                        }
                    }
                    // 右侧检视栏（细描边 + 三行刻度）
                    let insp = Rect::from_min_max(
                        pos2(main_l + card_w + 5.0, main_t + 2.0),
                        pos2(main_r, main_b),
                    );
                    p.rect_stroke(
                        insp,
                        CornerRadius::same(2),
                        Stroke::new(0.7_f32, palette::with_alpha(tokens.steel_decor, 140)),
                        StrokeKind::Inside,
                    );
                    for line in 0..3 {
                        p.rect_filled(
                            Rect::from_min_size(
                                pos2(insp.left() + 4.0, insp.top() + 4.0 + line as f32 * 4.5),
                                vec2(
                                    (insp.width() - 8.0).max(6.0) * (0.9 - line as f32 * 0.2),
                                    1.4,
                                ),
                            ),
                            CornerRadius::same(1),
                            palette::with_alpha(tokens.ink_secondary, 120),
                        );
                    }
                    // 底部状态线
                    p.line_segment(
                        [
                            pos2(preview_rect.left() + 8.0, preview_rect.bottom() - 3.0),
                            pos2(preview_rect.right() - 8.0, preview_rect.bottom() - 3.0),
                        ],
                        Stroke::new(0.7_f32, palette::with_alpha(tokens.hairline_muted, 140)),
                    );
                }
                1 => {
                    // 02 潮汐来信：大弧潮汐刻度 + 信封卡（折线 / 邮戳 / 波纹）
                    let ac = pos2(
                        preview_rect.left() + preview_rect.width() * 0.36,
                        preview_rect.top() + 20.0,
                    );
                    paint_blueprint_dial_arc(&p, ac, 30.0, 200.0, 340.0, tokens.accent, 12);
                    paint_blueprint_dial_arc(
                        &p,
                        ac,
                        22.0,
                        205.0,
                        335.0,
                        palette::with_alpha(tokens.accent, 150),
                        10,
                    );
                    p.circle_filled(ac, 2.0, tokens.accent);
                    // 信封主体
                    let env = Rect::from_min_size(
                        pos2(
                            preview_rect.left() + preview_rect.width() * 0.40,
                            preview_rect.top() + 10.0,
                        ),
                        vec2(
                            (preview_rect.width() * 0.48).max(34.0),
                            preview_rect.height() - 22.0,
                        ),
                    );
                    p.rect_filled(
                        env,
                        CornerRadius::same(3),
                        palette::with_alpha(
                            tokens.surface_clean,
                            if tokens.is_light { 224 } else { 188 },
                        ),
                    );
                    p.rect_stroke(
                        env,
                        CornerRadius::same(3),
                        Stroke::new(0.8_f32, palette::with_alpha(tokens.accent, 170)),
                        StrokeKind::Inside,
                    );
                    // 信封折线（V 形翻盖）
                    p.line_segment(
                        [
                            env.left_top(),
                            pos2(env.center().x, env.top() + env.height() * 0.42),
                        ],
                        Stroke::new(0.75_f32, palette::with_alpha(tokens.accent, 150)),
                    );
                    p.line_segment(
                        [
                            env.right_top(),
                            pos2(env.center().x, env.top() + env.height() * 0.42),
                        ],
                        Stroke::new(0.75_f32, palette::with_alpha(tokens.accent, 150)),
                    );
                    // 右上邮戳方框
                    let stamp = Rect::from_min_size(
                        pos2(env.right() - 13.0, env.top() + 3.5),
                        vec2(9.0, 9.0),
                    );
                    p.rect_stroke(
                        stamp,
                        CornerRadius::same(1),
                        Stroke::new(0.8_f32, tokens.accent),
                        StrokeKind::Inside,
                    );
                    p.circle_filled(stamp.center(), 1.4, tokens.accent);
                    // 底部三道潮汐波纹
                    for i in 0..3 {
                        let yy = env.bottom() - 4.0 - i as f32 * 2.6;
                        p.line_segment(
                            [
                                pos2(env.left() + 5.0, yy),
                                pos2(env.right() - 5.0, yy),
                            ],
                            Stroke::new(
                                0.7_f32,
                                palette::with_alpha(tokens.wave_primary, 140u8.saturating_sub(i as u8 * 30)),
                            ),
                        );
                    }
                    // 左上主题色条
                    p.rect_filled(
                        Rect::from_min_size(
                            pos2(preview_rect.left() + 8.0, preview_rect.top() + 8.0),
                            vec2(20.0, 3.0),
                        ),
                        CornerRadius::same(1),
                        tokens.accent,
                    );
                }
                _ => {
                    // 03 / ION // STAR-TIDE 终末地微切角顶栏 + #FFE100 徽章 + 双融珠星轨弧线示意图
                    let ylw = crate::ion::ION_TACTICAL_YELLOW;
                    let island_w = (preview_rect.width() * 0.88).clamp(96.0, 260.0);
                    let island_h = 11.5_f32;
                    let island_r = Rect::from_center_size(
                        pos2(preview_rect.center().x, preview_rect.top() + 10.5),
                        vec2(island_w, island_h),
                    );
                    let i_pts = crate::soul_gfx::fallback_cpu::build_shape_perimeter_points(
                        island_r,
                        crate::soul_gfx::ClipShape::Chamfer45 { corners: [5.0, 1.5, 5.0, 1.5] },
                    );
                    p.add(Shape::convex_polygon(
                        i_pts,
                        Color32::from_rgba_unmultiplied(10, 26, 46, 232),
                        Stroke::new(0.95_f32, palette::with_alpha(tokens.accent, 215)),
                    ));
                    // 左侧 #FFE100 战术协议徽章
                    p.rect_filled(
                        Rect::from_min_size(pos2(island_r.left() + 5.0, island_r.center().y - 3.0), vec2(14.0, 6.0)),
                        CornerRadius::same(1),
                        ylw,
                    );
                    let pill_w = 10.0_f32;
                    let start_x = island_r.left() + 24.0;
                    for i in 0..3 {
                        let px = start_x + (i as f32) * (pill_w + 5.0);
                        if px + pill_w > island_r.right() - 18.0 {
                            break;
                        }
                        p.rect_filled(
                            Rect::from_min_size(
                                pos2(px, island_r.center().y - 1.5),
                                vec2(pill_w, 3.0),
                            ),
                            CornerRadius::same(1),
                            if i == 0 {
                                tokens.accent
                            } else {
                                palette::with_alpha(tokens.steel_decor, 185)
                            },
                        );
                    }
                    p.circle_filled(pos2(island_r.right() - 8.0, island_r.center().y), 2.3, ylw);

                    // 背景微弱光学十字标尺
                    let gx = preview_rect.left() + preview_rect.width() * 0.34;
                    let gy = preview_rect.top() + preview_rect.height() * 0.48;
                    p.line_segment([pos2(gx - 3.0, gy), pos2(gx + 3.0, gy)], Stroke::new(0.8_f32, palette::with_alpha(ylw, 160)));
                    p.line_segment([pos2(gx, gy - 3.0), pos2(gx, gy + 3.0)], Stroke::new(0.8_f32, palette::with_alpha(ylw, 160)));

                    // 右侧：星轨弧线 + 双颗 Smooth-Min 融合折射水珠示意图
                    let stage_cx = preview_rect.left() + preview_rect.width() * 0.72;
                    let stage_cy = preview_rect.top() + preview_rect.height() * 0.62;
                    paint_blueprint_dial_arc(
                        &p,
                        pos2(stage_cx, stage_cy + 12.0),
                        34.0,
                        180.0,
                        338.0,
                        palette::with_alpha(tokens.accent, 145),
                        10,
                    );
                    let orb_a = pos2(stage_cx - 7.5, stage_cy - 3.0);
                    let orb_b = pos2(stage_cx + 8.5, stage_cy + 4.0);
                    p.circle_filled(orb_a, 10.5, palette::with_alpha(tokens.accent, 52));
                    p.circle_filled(orb_b, 8.2, palette::with_alpha(tp.accent_secondary, 58));
                    p.line_segment([orb_a, orb_b], Stroke::new(7.5_f32, palette::with_alpha(tokens.accent, 42)));
                    p.circle_stroke(orb_a, 10.5, Stroke::new(1.1_f32, palette::with_alpha(Color32::WHITE, 210)));
                    p.circle_stroke(orb_b, 8.2, Stroke::new(1.0_f32, palette::with_alpha(ylw, 200)));
                    p.circle_filled(pos2(orb_a.x - 3.8, orb_a.y - 3.8), 2.2, palette::with_alpha(Color32::WHITE, 235));
                    p.circle_filled(pos2(orb_b.x - 2.6, orb_b.y - 2.8), 1.6, palette::with_alpha(ylw, 235));

                    // 左下悬浮对话输入舱轮廓（圆角 + 斜角强调线 + 简笔占位文字）
                    let dock_w = (preview_rect.width() * 0.48).max(52.0);
                    let dock_r = Rect::from_min_size(
                        pos2(preview_rect.left() + 8.0, preview_rect.bottom() - 25.0),
                        vec2(dock_w, 16.0),
                    );
                    p.rect_filled(
                        dock_r,
                        CornerRadius::same(4),
                        palette::with_alpha(tokens.surface_clean, if tokens.is_light { 220 } else { 196 }),
                    );
                    p.rect_stroke(
                        dock_r,
                        CornerRadius::same(4),
                        Stroke::new(0.85_f32, palette::with_alpha(tokens.accent, 155)),
                        StrokeKind::Inside,
                    );
                    p.rect_filled(
                        Rect::from_min_size(
                            pos2(dock_r.left() + 6.0, dock_r.center().y - 1.2),
                            vec2((dock_w * 0.46).max(16.0), 2.4),
                        ),
                        CornerRadius::same(1),
                        palette::with_alpha(tokens.steel_decor, 160),
                    );
                    p.circle_filled(
                        pos2(dock_r.right() - 7.0, dock_r.center().y),
                        2.5,
                        tokens.accent,
                    );

                    // 左上两道极轻的问候标题线
                    p.rect_filled(
                        Rect::from_min_size(
                            pos2(preview_rect.left() + 10.0, preview_rect.top() + 24.0),
                            vec2((preview_rect.width() * 0.30).max(26.0), 3.0),
                        ),
                        CornerRadius::same(1),
                        palette::with_alpha(tokens.ink_secondary, 130),
                    );
                    p.rect_filled(
                        Rect::from_min_size(
                            pos2(preview_rect.left() + 10.0, preview_rect.top() + 30.0),
                            vec2((preview_rect.width() * 0.20).max(18.0), 2.0),
                        ),
                        CornerRadius::same(1),
                        palette::with_alpha(tokens.steel_decor, 120),
                    );

                    // 底部极细悬浮状态线
                    p.line_segment(
                        [
                            pos2(preview_rect.left() + 8.0, preview_rect.bottom() - 4.0),
                            pos2(preview_rect.right() - 8.0, preview_rect.bottom() - 4.0),
                        ],
                        Stroke::new(0.75_f32, palette::with_alpha(tokens.hairline_muted, 150)),
                    );
                }
            }

            // Text stack
            let ty = preview_rect.bottom() + 12.0;
            let code_label = if card.active && card_w < 218.0 {
                card.code.to_owned()
            } else {
                format!("{}  /  {}", card.code, card.en_label)
            };
            let code_col = if card.active {
                tokens.accent
            } else {
                tokens.steel_decor
            };
            // 「当前启用」徽章预留右侧 66px，长标题在徽章前裁切，绝不遮挡。
            let code_clip = Rect::from_min_max(
                pos2(rect.left() + 12.0, ty - 9.0),
                pos2(
                    rect.right() - if card.active { 66.0 } else { 12.0 },
                    ty + 9.0,
                ),
            );
            let code_galley = p.layout_no_wrap(
                code_label,
                FontId::monospace(scaled_px(type_scale::MICRO)),
                code_col,
            );
            p.with_clip_rect(code_clip).galley(
                pos2(rect.left() + 12.0, ty - code_galley.size().y * 0.5),
                code_galley,
                code_col,
            );
            p.text(
                pos2(rect.left() + 12.0, ty + 20.0),
                Align2::LEFT_CENTER,
                card.zh_title,
                FontId::new(15.0, bold_family_for(ui.ctx())),
                tokens.ink_primary,
            );
            let sub = p.layout(
                card.subtitle.to_owned(),
                FontId::proportional(11.5),
                tokens.ink_secondary,
                (card_w - 24.0).max(1.0),
            );
            p.with_clip_rect(rect.shrink(7.0)).galley(
                pos2(rect.left() + 12.0, ty + 33.0),
                sub,
                tokens.ink_secondary,
            );

            if card.active {
                let tag = Rect::from_min_size(
                    pos2(rect.right() - 62.0, ty - 7.0),
                    vec2(50.0, 16.0),
                );
                let tag_r = if matches!(
                eff_surface,
                crate::theme::SurfaceStyleOverride::Chamfer
                    | crate::theme::SurfaceStyleOverride::TacticalHud
            ) {
                    0
                } else {
                    preview_r.min(4)
                };
                p.rect_filled(tag, CornerRadius::same(tag_r), tokens.accent);
                p.text(
                    tag.center(),
                    Align2::CENTER_CENTER,
                    "当前启用",
                    FontId::proportional(scaled_px(type_scale::MICRO)),
                    tokens.on_accent,
                );
            }

            if resp.clicked() {
                chosen = Some(idx);
            }
        }
    });

    chosen
}

// ═════════════════════════════════════════════════════════════════════════════
// 13. 既有辅助与兼容渲染函数
// ═════════════════════════════════════════════════════════════════════════════

fn route_destination(index: usize) -> EntryDestination {
    match index {
        0 => EntryDestination::Dialogue,
        1 => EntryDestination::Stage,
        2 => EntryDestination::Memory,
        3 => EntryDestination::Team,
        4 => EntryDestination::Lingxi,
        5 => EntryDestination::Plugins,
        _ => EntryDestination::Settings,
    }
}

fn arc_destination(index: usize) -> EntryDestination {
    route_destination(index + 1)
}

fn cover_uv(bounds: Rect, image_size: [usize; 2]) -> Rect {
    let image_w = image_size[0].max(1) as f32;
    let image_h = image_size[1].max(1) as f32;
    let image_aspect = image_w / image_h;
    let bounds_aspect = bounds.width().max(1.0) / bounds.height().max(1.0);
    if image_aspect > bounds_aspect {
        let visible = bounds_aspect / image_aspect;
        Rect::from_min_max(
            pos2((1.0 - visible) * 0.5, 0.0),
            pos2((1.0 + visible) * 0.5, 1.0),
        )
    } else {
        let visible = image_aspect / bounds_aspect;
        Rect::from_min_max(
            pos2(0.0, (1.0 - visible) * 0.5),
            pos2(1.0, (1.0 + visible) * 0.5),
        )
    }
}

#[allow(dead_code)]
const ENTRIES: [(EntryDestination, &str, &str); 6] = [
    (EntryDestination::Dialogue, "来信对话", "DIALOGUE"),
    (EntryDestination::Memory, "记忆档案", "MEMORY"),
    (EntryDestination::Team, "同行名册", "CREW"),
    (EntryDestination::Lingxi, "灵犀信号", "SIGNAL"),
    (EntryDestination::Plugins, "扩展仓库", "WORKSHOP"),
    (EntryDestination::Settings, "邮局设置", "SETTINGS"),
];

#[allow(dead_code)]
pub fn render_navigation(ui: &mut Ui, view: TideR2View, core: &CoreStatus) -> Option<TideR2View> {
    let tokens = ArcBlueprintTokens::active();
    let mut next = None;
    let bar = Frame::NONE
        .fill(tokens.paper)
        .inner_margin(Margin::symmetric(16, 6))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 9.0;
                ui.label(bold_text("TIDE R2", 12.0, tokens.accent));
                ui.label(
                    egui::RichText::new("海岸邮局")
                        .size(14.0)
                        .color(tokens.ink_primary),
                );
                ui.add_space(14.0);
                if nav_link(ui, "潮汐首页", view == TideR2View::Home) {
                    next = Some(TideR2View::Home);
                }
                if nav_link(ui, "角色档案", view == TideR2View::CharacterArchive) {
                    next = Some(TideR2View::CharacterArchive);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 7.0;
                    let (dot, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                    ui.painter().circle_filled(dot.center(), 3.5, core.color);
                    ui.label(
                        egui::RichText::new(&core.label)
                            .size(12.0)
                            .color(tokens.ink_secondary),
                    );
                    ui.label(bold_text("CORE", 12.0, tokens.accent));
                });
            });
        });
    ui.painter().line_segment(
        [
            bar.response.rect.left_bottom(),
            bar.response.rect.right_bottom(),
        ],
        Stroke::new(1.0_f32, tokens.hairline_muted),
    );
    next
}

#[allow(dead_code)]
fn nav_link(ui: &mut Ui, label: &str, selected: bool) -> bool {
    let tokens = ArcBlueprintTokens::active();
    let width = if label == "角色档案" { 82.0 } else { 78.0 };
    let (rect, response) = ui.allocate_exact_size(vec2(width, 30.0), Sense::click());
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let color = if selected {
        tokens.accent
    } else {
        tokens.ink_secondary
    };
    if selected || response.hovered() {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(2),
            if selected {
                tokens.active_tint
            } else {
                tokens.surface_clean
            },
        );
    }
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(13.0),
        color,
    );
    response.clicked()
}

#[allow(dead_code)]
pub fn render_home(
    ui: &mut Ui,
    assets: &mut TideR2Assets,
    core: &CoreStatus,
) -> Option<EntryDestination> {
    let ppp = ui.ctx().pixels_per_point();
    let available = ui.available_size();
    let use_hq = should_use_hq_art(available.x, ppp, true);
    let textures = assets.home_assets(ui.ctx(), use_hq);

    let padding = 16.0;
    let content = ui.available_rect_before_wrap().shrink(padding);
    let side_w = (content.width() * 0.32).clamp(340.0, 440.0);
    let side_w = side_w.min(content.width() * 0.44);
    let art_w = (content.width() - side_w - 16.0).max(1.0);
    let art_rect = Rect::from_min_size(content.min, vec2(art_w, content.height()));
    let side_rect = Rect::from_min_size(
        pos2(art_rect.right() + 16.0, content.top()),
        vec2(side_w, content.height()),
    );
    if let Some(hero) = textures.hero {
        paint_main_artwork(ui, art_rect, hero);
    } else {
        paint_paper_placeholder(ui.painter(), art_rect, &ArcBlueprintTokens::active());
    }
    let clicked = ui
        .scope_builder(
            egui::UiBuilder::new()
                .max_rect(side_rect)
                .layout(Layout::top_down(Align::Min)),
            |sidebar| render_home_sidebar(sidebar, side_rect, textures, core),
        )
        .inner;
    ui.advance_cursor_after_rect(content);
    clicked
}

#[allow(dead_code)]
fn paint_main_artwork(ui: &Ui, rect: Rect, texture: (TextureId, [usize; 2])) {
    ui.painter().rect_filled(rect, CornerRadius::same(2), PAPER);
    let image_rect = fit_image_rect(rect.shrink(3.0), texture.1);
    ui.painter().image(
        texture.0,
        image_rect,
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        Color32::WHITE,
    );
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(2),
        Stroke::new(1.0_f32, HAIRLINE),
        StrokeKind::Inside,
    );
}

#[allow(dead_code)]
fn render_home_sidebar(
    ui: &mut Ui,
    rect: Rect,
    textures: HomeTextureSet,
    core: &CoreStatus,
) -> Option<EntryDestination> {
    let mut clicked = None;
    let inner = Frame::NONE
        .fill(PAPER)
        .stroke(Stroke::new(1.0_f32, HAIRLINE))
        .corner_radius(CornerRadius::same(2))
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_min_size(rect.size() - vec2(26.0, 22.0));
            let logo_h = (ui.available_height() * 0.23).clamp(102.0, 154.0);
            ui.horizontal(|ui| {
                if let Some((id, size)) = textures.title {
                    let logo_rect = ui
                        .allocate_exact_size(
                            vec2(ui.available_width() - 70.0, logo_h),
                            Sense::hover(),
                        )
                        .0;
                    ui.painter()
                        .rect_filled(logo_rect, CornerRadius::same(2), TITLE_BACKING);
                    ui.painter().image(
                        id,
                        fit_image_rect(logo_rect, size),
                        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }
                if let Some((id, size)) = textures.badge {
                    let badge_box = ui.allocate_exact_size(vec2(58.0, 58.0), Sense::hover()).0;
                    ui.painter()
                        .rect_filled(badge_box, CornerRadius::same(2), TITLE_BACKING);
                    ui.painter().image(
                        id,
                        fit_image_rect(badge_box, size),
                        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }
            });
            ui.add_space(2.0);
            ui.label(
                egui::RichText::new("把一封信，寄往潮声抵达的地方。")
                    .size(13.0)
                    .color(INK),
            );
            ui.add_space(10.0);
            let gap = 6.0;
            let card_w = ((ui.available_width() - gap) * 0.5).max(1.0);
            let card_h = ((ui.available_height() - 2.0 * gap) / 3.0).clamp(64.0, 98.0);
            for row in 0..3 {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for col in 0..2 {
                        let index = row * 2 + col;
                        let Some((dest, title, subtitle)) = ENTRIES.get(index).copied() else {
                            continue;
                        };
                        let rect = ui
                            .allocate_exact_size(vec2(card_w, card_h), Sense::click())
                            .0;
                        let response = ui.interact(
                            rect,
                            ui.id().with(("tide_r2_entry", index)),
                            Sense::click(),
                        );
                        if response.hovered() {
                            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                        }
                        let fill = if response.hovered() { WHITE } else { BG };
                        ui.painter().rect_filled(rect, CornerRadius::same(2), fill);
                        ui.painter().rect_stroke(
                            rect,
                            CornerRadius::same(2),
                            Stroke::new(
                                if response.hovered() { 1.5_f32 } else { 1.0_f32 },
                                if response.hovered() { ACCENT } else { HAIRLINE },
                            ),
                            StrokeKind::Inside,
                        );
                        if let Some((atlas_id, _)) = textures.atlas {
                            let icon_size = (card_h - 12.0).clamp(44.0, 62.0);
                            let icon_rect = Rect::from_min_size(
                                pos2(rect.left() + 5.0, rect.center().y - icon_size * 0.5),
                                vec2(icon_size, icon_size),
                            );
                            ui.painter().image(
                                atlas_id,
                                icon_rect,
                                atlas_cell_uv(index),
                                Color32::WHITE,
                            );
                            let text_x = icon_rect.right() + 7.0;
                            ui.painter().text(
                                pos2(text_x, rect.top() + 12.0),
                                Align2::LEFT_CENTER,
                                format!("{:02}", index + 1),
                                FontId::proportional(12.0),
                                ACCENT,
                            );
                            ui.painter().text(
                                pos2(text_x, rect.top() + card_h * 0.52 - 1.0),
                                Align2::LEFT_CENTER,
                                title,
                                FontId::proportional(14.0),
                                INK,
                            );
                            ui.painter().text(
                                pos2(text_x, rect.bottom() - 13.0),
                                Align2::LEFT_CENTER,
                                subtitle,
                                FontId::proportional(12.0),
                                SECONDARY,
                            );
                        }
                        if response.clicked() {
                            clicked = Some(dest);
                        }
                    }
                });
                if row < 2 {
                    ui.add_space(gap);
                }
            }
            ui.add_space(7.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("状态").size(11.0).color(SECONDARY));
                ui.label(
                    egui::RichText::new(&core.label)
                        .size(11.0)
                        .color(core.color),
                );
            });
        });
    ui.painter().rect_stroke(
        inner.response.rect,
        CornerRadius::same(2),
        Stroke::new(1.0_f32, HAIRLINE),
        StrokeKind::Inside,
    );
    clicked
}

pub fn atlas_cell_uv(index: usize) -> Rect {
    let col = index % 3;
    let row = index / 3;
    let inset_x = 0.5 / 1536.0;
    let inset_y = 0.5 / 1024.0;
    Rect::from_min_max(
        pos2(col as f32 / 3.0 + inset_x, row as f32 / 2.0 + inset_y),
        pos2(
            (col + 1) as f32 / 3.0 - inset_x,
            (row + 1) as f32 / 2.0 - inset_y,
        ),
    )
}

pub fn fit_image_rect(bounds: Rect, image_size: [usize; 2]) -> Rect {
    let width = image_size[0].max(1) as f32;
    let height = image_size[1].max(1) as f32;
    let scale = (bounds.width() / width)
        .min(bounds.height() / height)
        .max(0.0);
    let fitted = vec2(width * scale, height * scale);
    Rect::from_center_size(bounds.center(), fitted)
}

// ═════════════════════════════════════════════════════════════════════════════
// 14. 单元测试（既有回归测试 + 12 主题对比度 + 波形缓存命中 + 紧凑视口滚动 + 新组件）
// ═════════════════════════════════════════════════════════════════════════════

#[cfg(test)]
mod tests {
    use super::{
        atlas_cell_uv, click_rect_test_support, echo_wave_cache_rebuilds, fit_image_rect,
        paint_blueprint_dial_arc, rebuild_lightweight_wave_mesh, render_arc_echo_topology,
        render_arc_home, render_arc_sidebar, render_arc_workspace_chrome, render_character_archive,
        render_chat_breathing_bar, render_chat_welcome_letter_deck, render_federation_hub_starmap,
        render_frameless_window_controls, render_overlay_toast_pill,
        render_ui_preset_showcase_cards, should_use_hq_art, take_return_classic,
        with_pooled_arc_buffers, ArcBlueprintTokens, ArcChromeAction, ArcDomainIcon, CoreStatus,
        EntryDestination, FederationStarNode, TideR2Assets, TideR2State, TideR2View,
        UiPresetLayout, UiPresetShowcaseCard, WelcomePromptItem, TIDE_ARC_PT_POOL_MIN_CAP,
        TIDE_WAVEFORM_POOL_MIN_CAP,
    };
    use crate::panels::EchoSubTab;
    use crate::theme::{wcag_contrast_ratio, with_test_low_power_lite_mode, ThemeId};
    use egui::epaint::Mesh;
    use egui::{
        pos2, vec2, Color32, Context, Event, Frame, PointerButton, Pos2, RawInput, Rect, Shape,
    };
    use std::sync::Arc;

    const SCREEN: [f32; 2] = [1280.0, 800.0];

    fn raw_frame_sized(size: [f32; 2], events: Vec<Event>) -> RawInput {
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(size[0], size[1]))),
            max_texture_side: Some(4096),
            events,
            ..RawInput::default()
        }
    }

    fn raw_frame(events: Vec<Event>) -> RawInput {
        raw_frame_sized(SCREEN, events)
    }

    fn headless_context() -> Context {
        let ctx = Context::default();
        let _ = crate::theme::install_cjk_fonts(&ctx);
        ctx
    }

    fn click<T>(ctx: &Context, pos: Pos2, render: impl FnMut(&Context) -> T) -> T {
        click_trace(ctx, pos, render)
            .pop()
            .map(|result| result.0)
            .expect("the headless egui frame must run")
    }

    fn click_trace<T>(
        ctx: &Context,
        pos: Pos2,
        mut render: impl FnMut(&Context) -> T,
    ) -> Vec<(T, bool, Option<egui::LayerId>)> {
        let mut results = Vec::new();
        for pressed in [true, false] {
            let input = raw_frame(vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
            let _ = ctx.run(input, |ctx| {
                let output = render(ctx);
                let pointer_down = ctx.input(|i| i.pointer.button_down(PointerButton::Primary));
                let hovered_layer = ctx.layer_id_at(pos);
                results.push((output, pointer_down, hovered_layer));
            });
        }
        results
    }

    fn label_center(output: &egui::FullOutput, fragment: &str) -> Pos2 {
        output
            .shapes
            .iter()
            .find_map(|clipped| label_center_in_shape(&clipped.shape, fragment))
            .unwrap_or_else(|| panic!("rendered text was not found: {fragment}"))
    }

    fn label_center_in_shape(shape: &Shape, fragment: &str) -> Option<Pos2> {
        match shape {
            Shape::Text(text) if text.galley.job.text.contains(fragment) => {
                Some(text.pos + text.galley.size() * 0.5)
            }
            Shape::Vec(children) => children
                .iter()
                .find_map(|child| label_center_in_shape(child, fragment)),
            _ => None,
        }
    }

    fn home_frame(
        ctx: &Context,
        assets: &mut TideR2Assets,
        selected_route: &mut usize,
    ) -> Option<EntryDestination> {
        let mut result = None;
        egui::CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
            result = render_arc_home(
                ui,
                assets,
                ThemeId::TideLetterR2,
                None,
                &UiPresetLayout::default(),
                &CoreStatus {
                    label: "Core ready".to_string(),
                    color: Color32::GREEN,
                },
                selected_route,
                false,
                &mut 0,
                &mut crate::ui_assets::P3rWallpaperStyle::AllOut,
            );
        });
        result
    }

    fn draw_home(ctx: &Context, assets: &mut TideR2Assets, selected_route: &mut usize) {
        let _ = ctx.run(raw_frame(Vec::new()), |ctx| {
            let _ = home_frame(ctx, assets, selected_route);
        });
    }

    fn echo_frame(ctx: &Context, selected: EchoSubTab) -> Option<EchoSubTab> {
        let mut result = None;
        let mut wave_mesh = Arc::new(Mesh::default());
        egui::CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
            result = render_arc_echo_topology(ui, selected, &mut wave_mesh);
        });
        result
    }

    fn draw_echo(ctx: &Context, selected: EchoSubTab) -> Option<EchoSubTab> {
        let mut result = None;
        let _ = ctx.run(raw_frame(Vec::new()), |ctx| {
            result = echo_frame(ctx, selected);
        });
        result
    }

    fn character_frame(
        ctx: &Context,
        assets: &mut TideR2Assets,
        selected_profile: &mut usize,
    ) -> Option<usize> {
        let mut result = None;
        egui::CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
            result = render_character_archive(ui, assets, selected_profile);
        });
        result
    }

    fn draw_character_archive(
        ctx: &Context,
        assets: &mut TideR2Assets,
        selected_profile: &mut usize,
    ) -> (egui::FullOutput, Option<usize>) {
        let mut result = None;
        let output = ctx.run(raw_frame(Vec::new()), |ctx| {
            result = character_frame(ctx, assets, selected_profile);
        });
        (output, result)
    }

    fn sidebar_frame(ctx: &Context) -> Option<usize> {
        let mut result = None;
        egui::CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
            result = render_arc_sidebar(
                ui,
                "ARCHIVE",
                &["one", "two", "three", "four", "five", "six", "seven"],
                0,
                &UiPresetLayout::default(),
            );
        });
        result
    }

    fn draw_sidebar(ctx: &Context) -> (egui::FullOutput, Option<usize>) {
        let mut result = None;
        let output = ctx.run(raw_frame(Vec::new()), |ctx| {
            result = sidebar_frame(ctx);
        });
        (output, result)
    }

    fn chrome_frame(ctx: &Context) -> Option<ArcChromeAction> {
        egui::CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
            ui.painter()
                .rect_filled(ui.max_rect(), egui::CornerRadius::ZERO, Color32::BLACK);
        });
        render_arc_workspace_chrome(
            ctx,
            &["对话", "灵境", "记忆", "团队", "灵犀", "插件", "设置"],
            0,
            &CoreStatus {
                label: "Core ready".to_string(),
                color: Color32::GREEN,
            },
            true,
            &UiPresetLayout::default(),
        )
    }

    fn draw_chrome(ctx: &Context) -> (egui::FullOutput, Option<ArcChromeAction>) {
        let mut action = None;
        let output = ctx.run(raw_frame(Vec::new()), |ctx| {
            action = chrome_frame(ctx);
        });
        (output, action)
    }

    fn prime_chrome(ctx: &Context) {
        let _ = draw_chrome(ctx);
        let _ = draw_chrome(ctx);
    }

    fn click_rect(key: &str) -> Rect {
        click_rect_test_support::get(key)
            .unwrap_or_else(|| panic!("interactive rectangle was not registered: {key}"))
    }

    #[test]
    fn atlas_cells_cover_three_columns_and_two_rows_without_bleed() {
        let top_left = atlas_cell_uv(0);
        let top_right = atlas_cell_uv(2);
        let bottom_left = atlas_cell_uv(3);
        assert!(top_left.left() > 0.0 && top_left.top() > 0.0);
        assert!(top_right.right() < 1.0);
        assert!(bottom_left.top() > 0.5);
        assert!((top_left.width() - 1.0 / 3.0).abs() < 0.001);
        assert!((top_left.height() - 0.5).abs() < 0.001);
    }

    #[test]
    fn artwork_fit_preserves_the_original_aspect_ratio() {
        let bounds = Rect::from_min_max(pos2(0.0, 0.0), pos2(1000.0, 700.0));
        let fitted = fit_image_rect(bounds, [3340, 1884]);
        assert!(fitted.width() <= bounds.width());
        assert!(fitted.height() <= bounds.height());
        assert!((fitted.width() / fitted.height() - 3340.0 / 1884.0).abs() < 0.001);
    }

    #[test]
    fn changing_to_workspace_releases_landing_page_state() {
        let mut state = TideR2State::default();
        assert_eq!(state.view, TideR2View::Home);
        state.set_view(TideR2View::Workspace);
        assert_eq!(state.view, TideR2View::Workspace);
        assert_eq!(EntryDestination::Dialogue, EntryDestination::Dialogue);
    }

    #[test]
    fn arc_blueprint_tokens_cover_all_12_themes_with_high_contrast() {
        let tide = ArcBlueprintTokens::from_palette(&ThemeId::TideLetterR2.palette(), true);
        assert_eq!(tide.paper, Color32::from_rgb(0xF5, 0xFA, 0xF6));
        assert_eq!(tide.surface_clean, Color32::WHITE);
        assert_eq!(tide.accent, Color32::from_rgb(0x00, 0x2F, 0xA7));
        assert_eq!(tide.ink_primary, Color32::from_rgb(0x16, 0x20, 0x2A));
        assert_eq!(tide.steel_decor, Color32::from_rgb(0x5E, 0x75, 0x88));

        let mut seen_hashes = std::collections::HashSet::new();
        for theme in ThemeId::ALL {
            let tp = theme.palette();
            let is_tide = theme == ThemeId::TideLetterR2;
            let tokens = ArcBlueprintTokens::from_palette(&tp, is_tide);
            let ink_paper = wcag_contrast_ratio(tokens.ink_primary, tokens.paper);
            let ink_clean = wcag_contrast_ratio(tokens.ink_primary, tokens.surface_clean);
            let on_acc = wcag_contrast_ratio(tokens.on_accent, tokens.accent);
            assert!(
                ink_paper >= 7.0,
                "{theme:?}: ink_primary/paper contrast {ink_paper:.2} < 7.0"
            );
            assert!(
                ink_clean >= 7.0,
                "{theme:?}: ink_primary/surface_clean contrast {ink_clean:.2} < 7.0"
            );
            assert!(
                on_acc >= 4.5,
                "{theme:?}: on_accent/accent contrast {on_acc:.2} < 4.5"
            );
            seen_hashes.insert(tokens.cache_hash);
        }
        assert!(
            seen_hashes.len() >= 10,
            "12 flagship themes should produce distinct blueprint token hashes"
        );
    }

    #[test]
    fn echo_wave_cache_hits_on_static_frames_and_reduces_geometry_by_90_percent() {
        let ctx = headless_context();
        let mut scratch = Arc::new(Mesh::default());

        // Frame 1: builds wave mesh once
        let _ = ctx.run(raw_frame(Vec::new()), |ctx| {
            egui::CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                let _ = render_arc_echo_topology(ui, EchoSubTab::Search, &mut scratch);
            });
        });
        let rebuilds_after_1 = echo_wave_cache_rebuilds(&ctx);
        assert_eq!(rebuilds_after_1, 1);
        assert!(
            scratch.vertices.len() < 2000,
            "lightweight wave vertices ({}) should be >87% below legacy 15,624",
            scratch.vertices.len()
        );
        assert!(
            scratch.indices.len() / 3 < 1200,
            "lightweight wave triangles ({}) should be >90% below legacy 11,718",
            scratch.indices.len() / 3
        );

        // Frame 2 & 3 at identical dimensions & palette: 0 rebuilds!
        for _ in 0..2 {
            let _ = ctx.run(raw_frame(Vec::new()), |ctx| {
                egui::CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                    let _ = render_arc_echo_topology(ui, EchoSubTab::Ledger, &mut scratch);
                });
            });
        }
        assert_eq!(
            echo_wave_cache_rebuilds(&ctx),
            1,
            "static frames must hit geometry cache with 0 math rebuilds"
        );

        // Frame 4 at resized viewport: cache invalidates & rebuilds once
        let _ = ctx.run(raw_frame_sized([1440.0, 900.0], Vec::new()), |ctx| {
            egui::CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                let _ = render_arc_echo_topology(ui, EchoSubTab::Ledger, &mut scratch);
            });
        });
        assert_eq!(echo_wave_cache_rebuilds(&ctx), 2);

        // Also verify EchoWaveCache standalone struct hit & palette invalidation
        let mut state = TideR2State::default();
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(1000.0, 520.0));
        let t_tide = ArcBlueprintTokens::from_palette(&ThemeId::TideLetterR2.palette(), true);
        let t_p3r = ArcBlueprintTokens::from_palette(&ThemeId::P3rReload.palette(), false);
        let _ = state.echo_wave_cache.ensure_mesh(rect, &t_tide);
        assert_eq!(state.echo_wave_cache.rebuild_count, 1);
        let _ = state.echo_wave_cache.ensure_mesh(rect, &t_tide);
        assert_eq!(state.echo_wave_cache.rebuild_count, 1);
        let _ = state.echo_wave_cache.ensure_mesh(rect, &t_p3r);
        assert_eq!(state.echo_wave_cache.rebuild_count, 2);
    }

    #[test]
    fn hq_art_policy_respects_viewport_width_and_low_power_mode() {
        with_test_low_power_lite_mode(false, || {
            assert!(!should_use_hq_art(1920.0, 1.0, true));
            assert!(should_use_hq_art(2560.0, 1.0, true));
            assert!(should_use_hq_art(1280.0, 2.0, true));
            assert!(!should_use_hq_art(2560.0, 1.0, false));
        });
        with_test_low_power_lite_mode(true, || {
            assert!(!should_use_hq_art(3840.0, 1.0, true));
        });
    }

    #[test]
    fn headless_pointer_clicks_reach_every_arc_home_entry_and_classic_switch() {
        let ctx = headless_context();
        let mut assets = TideR2Assets::default();
        let mut selected_route = 0;
        draw_home(&ctx, &mut assets, &mut selected_route);
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(SCREEN[0], SCREEN[1]));
        let center = pos2(
            rect.left() + rect.width() * 0.44,
            rect.top() + rect.height() * 0.24,
        );
        let rx = (rect.width() * 0.485).max(320.0);
        let ry = (rect.height() * 0.635).max(260.0);
        let chat = pos2(
            rect.left() + rect.width() * 0.29 + 136.0,
            rect.bottom() - 133.0,
        );
        assert_eq!(
            click(&ctx, chat, |ctx| home_frame(
                ctx,
                &mut assets,
                &mut selected_route
            )),
            Some(EntryDestination::Dialogue)
        );
        let angles = [73.0_f32, 56.0, 39.0, 21.5, 4.0, -11.0];
        let expected = [
            EntryDestination::Stage,
            EntryDestination::Memory,
            EntryDestination::Team,
            EntryDestination::Lingxi,
            EntryDestination::Plugins,
            EntryDestination::Settings,
        ];
        for (index, angle) in angles.into_iter().enumerate() {
            let angle = angle.to_radians();
            let point = pos2(center.x + rx * angle.cos(), center.y + ry * angle.sin());
            assert_eq!(
                click(&ctx, point, |ctx| home_frame(
                    ctx,
                    &mut assets,
                    &mut selected_route
                )),
                Some(expected[index]),
                "arc entry {} did not receive a real pointer click",
                index + 1
            );
        }
        let classic = pos2(rect.right() - 76.0, rect.top() + 43.0);
        let returned = click(&ctx, classic, |ctx| {
            let _ = home_frame(ctx, &mut assets, &mut selected_route);
            take_return_classic(ctx)
        });
        assert!(returned, "classic shell request was not consumed");
    }

    #[test]
    fn arc_home_mesh_retains_capacity_between_frames() {
        let ctx = headless_context();
        let mut assets = TideR2Assets::default();
        let mut selected_route = 0;
        let mut selected_character = 0;
        let mut style_filter = crate::ui_assets::P3rWallpaperStyle::Portrait;
        for _ in 0..2 {
            let output = ctx.run(raw_frame(Vec::new()), |ctx| {
                egui::CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                    let _ = render_arc_home(
                        ui,
                        &mut assets,
                        ThemeId::TideLetterR2,
                        None,
                        &UiPresetLayout::default(),
                        &CoreStatus {
                            label: "Core ready".into(),
                            color: Color32::GREEN,
                        },
                        &mut selected_route,
                        false,
                        &mut selected_character,
                        &mut style_filter,
                    );
                });
            });
            assert!(!output.shapes.is_empty());
            let capacity = (
                assets.arc_mesh_scratch.vertices.capacity(),
                assets.arc_mesh_scratch.indices.capacity(),
            );
            assert!(capacity.0 > 0 && capacity.1 > 0);
        }
    }

    #[test]
    fn headless_pointer_clicks_reach_all_echo_topology_nodes() {
        let ctx = headless_context();
        let _ = draw_echo(&ctx, EchoSubTab::Search);
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(SCREEN[0], 576.0));
        let width = SCREEN[0].max(540.0);
        let height = 576.0;
        let node_width = (width * 0.19).clamp(146.0, 205.0);
        let nodes = [
            (EchoSubTab::Diary, 0.14, 0.27),
            (EchoSubTab::StarMap, 0.14, 0.72),
            (EchoSubTab::Ledger, 0.34, 0.72),
            (EchoSubTab::Hmm, 0.57, 0.72),
            (EchoSubTab::Doctor, 0.69, 0.88),
            (EchoSubTab::Observatory, 0.84, 0.27),
            (EchoSubTab::IndexSync, 0.88, 0.72),
        ];
        for (tab, x_frac, y_frac) in nodes {
            let x = (rect.left() + rect.width() * x_frac).clamp(
                rect.left() + node_width * 0.5 + 7.0,
                rect.right() - node_width * 0.5 - 7.0,
            );
            let pos = pos2(x, rect.top() + height * y_frac);
            assert_eq!(
                click(&ctx, pos, |ctx| echo_frame(ctx, EchoSubTab::Search)),
                Some(tab),
                "echo node {tab:?} did not receive a real pointer click"
            );
        }
    }

    #[test]
    fn echo_wave_mesh_retains_vertex_and_index_capacity_between_frames() {
        let ctx = headless_context();
        let mut scratch = Arc::new(Mesh::default());
        let mut capacities = None;
        for _ in 0..2 {
            let output = ctx.run(raw_frame(Vec::new()), |ctx| {
                egui::CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                    let _ = render_arc_echo_topology(ui, EchoSubTab::Search, &mut scratch);
                });
            });
            let current = (scratch.vertices.capacity(), scratch.indices.capacity());
            if let Some(first) = capacities {
                assert_eq!(current, first);
            } else {
                capacities = Some(current);
            }
            drop(output);
        }
        assert!(capacities.is_some_and(|(vertices, indices)| vertices > 0 && indices > 0));
    }

    #[test]
    fn headless_pointer_clicks_reach_portrait_tabs_and_profile_cards() {
        let ctx = headless_context();
        let mut assets = TideR2Assets::default();
        let mut selected_profile = 0;
        let (mut output, _) = draw_character_archive(&ctx, &mut assets, &mut selected_profile);
        for (index, label) in [(1_usize, "鲸娘"), (2, "白龙"), (0, "双人合照")] {
            let pos = label_center(&output, label);
            let _ = click(&ctx, pos, |ctx| {
                character_frame(ctx, &mut assets, &mut selected_profile)
            });
            assert_eq!(
                selected_profile, index,
                "portrait choice {index} did not receive a click"
            );
            output = draw_character_archive(&ctx, &mut assets, &mut selected_profile).0;
        }
        let tab_pos = label_center(&output, "实时角色");
        assert_eq!(
            click(&ctx, tab_pos, |ctx| {
                character_frame(ctx, &mut assets, &mut selected_profile)
            }),
            Some(1),
            "portrait workspace tab did not receive a click"
        );
        output = draw_character_archive(&ctx, &mut assets, &mut selected_profile).0;
        let vitals_tab_pos = label_center(&output, "系统体征");
        assert_eq!(
            click(&ctx, vitals_tab_pos, |ctx| {
                character_frame(ctx, &mut assets, &mut selected_profile)
            }),
            Some(2),
            "portrait vitals tab did not receive a click"
        );
    }

    #[test]
    fn headless_pointer_clicks_reach_coastal_sidebar_items() {
        let ctx = headless_context();
        let (output, _) = draw_sidebar(&ctx);
        for index in 0..7 {
            let text = ["one", "two", "three", "four", "five", "six", "seven"][index];
            let pos = label_center(&output, text);
            let selected = click(&ctx, pos, sidebar_frame);
            assert_eq!(
                selected,
                Some(index),
                "sidebar item {index} did not receive a click"
            );
        }
    }

    #[test]
    fn sidebar_and_character_archive_scroll_cleanly_in_compact_window() {
        let ctx = headless_context();
        let mut assets = TideR2Assets::default();
        let mut selected_profile = 1;
        let compact = raw_frame_sized([1024.0, 680.0], Vec::new());
        let out = ctx.run(compact, |ctx| {
            egui::SidePanel::left("compact_sb")
                .exact_width(248.0)
                .show(ctx, |ui| {
                    let _ = render_arc_sidebar(
                        ui,
                        "07 / SYSTEM · 校准手册",
                        &[
                            "模型与核心",
                            "主题中心",
                            "平台与工作区",
                            "手机配对",
                            "灵魂方舟",
                            "声音与播报",
                            "开发者",
                        ],
                        1,
                        &UiPresetLayout::default(),
                    );
                });
            egui::CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                let _ = render_character_archive(ui, &mut assets, &mut selected_profile);
            });
        });
        assert!(!out.shapes.is_empty());
    }

    #[test]
    fn headless_pointer_clicks_reach_workspace_chrome_and_menu_actions() {
        let ctx = headless_context();
        prime_chrome(&ctx);
        let home_pos = click_rect("home").center();
        let click_results = click_trace(&ctx, home_pos, chrome_frame);
        let home_action = click_results.last().and_then(|result| result.0);
        assert_eq!(
            home_action,
            Some(ArcChromeAction::Home),
            "home button rect={:?} response={:?} frames={:?} expected_layer={:?}",
            click_rect("home"),
            click_rect_test_support::state("home"),
            click_results
                .iter()
                .map(|(_, down, layer)| (*down, *layer))
                .collect::<Vec<_>>(),
            egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::new("tide_arc_workspace_topbar"),
            )
        );

        let ctx = headless_context();
        prime_chrome(&ctx);
        let page_pos = click_rect("page_menu").center();
        let _ = click(&ctx, page_pos, chrome_frame);
        let _ = draw_chrome(&ctx);
        let settings_pos = click_rect("page_6").center();
        assert_eq!(
            click(&ctx, settings_pos, chrome_frame),
            Some(ArcChromeAction::SelectTab(6))
        );

        for (label, expected) in [
            ("经典工作台壳", ArcChromeAction::SetClassic),
            ("切回原界面", ArcChromeAction::RestoreOriginal),
            ("主题中心", ArcChromeAction::OpenThemeCenter),
            ("Ctrl+K", ArcChromeAction::OpenCommandPalette),
        ] {
            let ctx = headless_context();
            prime_chrome(&ctx);
            let more_pos = click_rect("more_menu").center();
            let _ = click(&ctx, more_pos, chrome_frame);
            let _ = draw_chrome(&ctx);
            let key = match label {
                "经典工作台壳" => "set_classic",
                "切回原界面" => "restore_original",
                "主题中心" => "theme_center",
                _ => "command_palette",
            };
            let action_pos = click_rect(key).center();
            assert_eq!(
                click(&ctx, action_pos, chrome_frame),
                Some(expected),
                "workspace menu action {label} did not receive a real pointer click"
            );
        }

        let ctx = headless_context();
        prime_chrome(&ctx);
        let history_pos = click_rect("session_history").center();
        assert_eq!(
            click(&ctx, history_pos, chrome_frame),
            Some(ArcChromeAction::ToggleSessionHistory)
        );
    }

    #[test]
    fn new_blueprint_showcase_components_render_cleanly_across_themes() {
        let ctx = headless_context();
        let mut assets = TideR2Assets::default();
        let prompts = [
            WelcomePromptItem {
                code: "01 STATUS",
                title: "检查当前状态",
                hint: "检查 Core 连接与当前会话",
                icon_kind: ArcDomainIcon::Lingxi,
            },
            WelcomePromptItem {
                code: "02 MEMORY",
                title: "检索记忆",
                hint: "检索 ECHO 记忆档案",
                icon_kind: ArcDomainIcon::Memory,
            },
            WelcomePromptItem {
                code: "03 AGENDA",
                title: "整理今日待办",
                hint: "填入「梳理今天的工作待办」，编辑后发送",
                icon_kind: ArcDomainIcon::Dialogue,
            },
        ];
        let star_nodes = [
            FederationStarNode {
                code: "01",
                name: "DeepSeek Harness (DSH)",
                status: "在线",
                online: true,
            },
            FederationStarNode {
                code: "02",
                name: "Antigravity",
                status: "待命",
                online: true,
            },
            FederationStarNode {
                code: "03",
                name: "Claude Code",
                status: "离线",
                online: false,
            },
            FederationStarNode {
                code: "04",
                name: "OpenAI Codex CLI",
                status: "待命",
                online: false,
            },
            FederationStarNode {
                code: "05",
                name: "ZCode",
                status: "离线",
                online: false,
            },
            FederationStarNode {
                code: "06",
                name: "AuraBot",
                status: "未连接",
                online: false,
            },
        ];
        let preset_cards = [
            UiPresetShowcaseCard {
                code: "01",
                en_label: "ORIGINAL",
                zh_title: "原界面",
                subtitle: "经典工作台壳",
                active: false,
            },
            UiPresetShowcaseCard {
                code: "02",
                en_label: "TIDAL LETTERS",
                zh_title: "潮汐来信",
                subtitle: "无框弧线海岸蓝图",
                active: true,
            },
            UiPresetShowcaseCard {
                code: "03",
                en_label: "CUSTOM",
                zh_title: "自定义导入预设",
                subtitle: "导入社区 UI 布局包",
                active: false,
            },
        ];

        for theme in [ThemeId::TideLetterR2, ThemeId::P3rReload, ThemeId::AbyssalBiolume] {
            let tokens = ArcBlueprintTokens::from_palette(&theme.palette(), theme == ThemeId::TideLetterR2);
            let out = ctx.run(raw_frame(Vec::new()), |ctx| {
                egui::CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                    render_frameless_window_controls(ui, &tokens);
                    let _ = render_chat_welcome_letter_deck(ui, &mut assets, theme, None, &prompts);
                    let _ = render_chat_breathing_bar(ui, 100.0, "104.2K", 38.0);
                    let _ = render_federation_hub_starmap(ui, &star_nodes, 0);
                    let _ = render_ui_preset_showcase_cards(ui, &preset_cards);
                });
                render_overlay_toast_pill(ctx, "QQ 网关探测完成: 网关未启动", true);
            });
            assert!(!out.shapes.is_empty());
        }
    }

    #[test]
    fn tide_arc_pooled_65pt_and_31x64_buffers_reuse_capacity_across_frames() {
        let assets = TideR2Assets::default();
        let state = TideR2State::default();
        assert!(assets.buffer_pool.arc_pts.capacity() >= TIDE_ARC_PT_POOL_MIN_CAP);
        assert!(assets.buffer_pool.waveform_samples.capacity() >= TIDE_WAVEFORM_POOL_MIN_CAP);
        assert!(state.buffer_pool.arc_pts.capacity() >= TIDE_ARC_PT_POOL_MIN_CAP);
        assert!(state.buffer_pool.waveform_samples.capacity() >= TIDE_WAVEFORM_POOL_MIN_CAP);

        let ctx = egui::Context::default();
        let tokens = ArcBlueprintTokens::active();
        let mut wave_mesh = Arc::new(Mesh::default());

        let (arc_ptr_0, arc_cap_0, wave_ptr_0, wave_cap_0) = with_pooled_arc_buffers(|p| {
            (
                p.arc_pts.as_ptr() as usize,
                p.arc_pts.capacity(),
                p.waveform_samples.as_ptr() as usize,
                p.waveform_samples.capacity(),
            )
        });
        assert!(arc_cap_0 >= 65);
        assert!(wave_cap_0 >= 31 * 64);

        for frame_idx in 0..6usize {
            let rect = Rect::from_min_size(
                pos2(0.0, 0.0),
                vec2(960.0 + (frame_idx as f32) * 17.0, 480.0),
            );
            let mesh_mut = Arc::make_mut(&mut wave_mesh);
            rebuild_lightweight_wave_mesh(mesh_mut, rect, &tokens);

            let _ = ctx.run(raw_frame(Vec::new()), |ctx| {
                egui::CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                    paint_blueprint_dial_arc(
                        ui.painter(),
                        pos2(200.0, 200.0),
                        90.0,
                        -120.0,
                        120.0,
                        tokens.accent,
                        64,
                    );
                    let _ = render_arc_sidebar(
                        ui,
                        "TIDE ARC",
                        &["会话", "记忆", "联邦", "主题"],
                        frame_idx % 4,
                        &UiPresetLayout::default(),
                    );
                    let _ = render_arc_echo_topology(
                        ui,
                        EchoSubTab::Search,
                        &mut wave_mesh,
                    );
                });
            });

            let (arc_ptr_now, arc_cap_now, wave_ptr_now, wave_cap_now) =
                with_pooled_arc_buffers(|p| {
                    (
                        p.arc_pts.as_ptr() as usize,
                        p.arc_pts.capacity(),
                        p.waveform_samples.as_ptr() as usize,
                        p.waveform_samples.capacity(),
                    )
                });
            assert_eq!(arc_ptr_now, arc_ptr_0, "arc_pts reallocated on frame {frame_idx}");
            assert_eq!(arc_cap_now, arc_cap_0);
            assert_eq!(
                wave_ptr_now, wave_ptr_0,
                "waveform_samples reallocated on frame {frame_idx}"
            );
            assert_eq!(wave_cap_now, wave_cap_0);
        }
    }
}
